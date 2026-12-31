//! The Mac window on the real window server, with events that this test posts to its own process. It opens a real window for some seconds,
//! so it runs only when asked: `BARE_WINDOW_LIVE=1 cargo test -p bare-window --test cocoa_live`. It writes the clipboard, and then
//! puts back the text that was there. It does not put back an image.

fn main() {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if std::env::var_os("BARE_WINDOW_LIVE").is_some() {
        return live::run();
    }
    eprintln!("skipped: set BARE_WINDOW_LIVE=1 on a Mac to open a real window");
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod live {
    use bare_os::framework::{CoreFoundation, P};
    use bare_window::{App, Config, Control, Event, Mods, Window, clipboard};
    use std::ffi::{CStr, c_char};
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::ptr::null;
    use std::time::{Duration, Instant};

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> P;
        fn sel_registerName(name: *const c_char) -> P;
        fn objc_msgSend();
    }

    macro_rules! msg {
        ($to:expr, $sel:literal $(, $arg:expr => $t:ty)*; $r:ty) => {{
            let f: unsafe extern "C" fn(P, P $(, $t)*) -> $r = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            f($to, sel_registerName($sel.as_ptr()) $(, $arg)*)
        }};
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point(f64, f64);
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size(f64, f64);

    fn class(name: &CStr) -> P {
        unsafe { objc_getClass(name.as_ptr()) }
    }

    fn app() -> P {
        unsafe { msg![class(c"NSApplication"), c"sharedApplication"; P] }
    }

    fn window() -> P {
        unsafe { msg![msg![app(), c"windows"; P], c"firstObject"; P] }
    }

    fn pointer() -> (f64, f64) {
        let p = unsafe { msg![class(c"NSEvent"), c"mouseLocation"; Point] };
        (p.0, p.1)
    }

    fn key(kind: usize, chars: &str, vk: u16, flags: usize) {
        let s = CoreFoundation::get().unwrap().string(chars).unwrap();
        unsafe {
            let ev = msg![class(c"NSEvent"), c"keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:",
                kind => usize, Point(0.0, 0.0) => Point, flags => usize, 0.0 => f64, msg![window(), c"windowNumber"; isize] => isize, null() => P, s.get() => P, s.get() => P, false => bool, vk => u16; P];
            msg![app(), c"postEvent:atStart:", ev => P, false => bool; ()];
        }
    }

    fn mouse(kind: usize, x: f64, y: f64) {
        unsafe {
            let ev = msg![class(c"NSEvent"), c"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
                kind => usize, Point(x, y) => Point, 0 => usize, 0.0 => f64, msg![window(), c"windowNumber"; isize] => isize, null() => P, 0 => isize, 1 => isize, 1.0 => f32; P];
            msg![app(), c"postEvent:atStart:", ev => P, false => bool; ()];
        }
    }

    #[derive(Default)]
    struct Probe {
        start: Option<Instant>,
        step: usize,
        frames: usize,
        rounds: usize,
        scale: f32,
        sizes: Vec<(u32, u32)>,
        events: Vec<Event>,
        /// The rounds before the quiet time, and the animation: its frames and its start.
        quiet: usize,
        quiet_rounds: Option<usize>,
        pointer: (f64, f64),
        spin: Option<(usize, Instant)>,
        fps: f64,
        top_is_ours: bool,
        key_window: bool,
    }

    const STEP: Duration = Duration::from_millis(400);

    impl App for Probe {
        fn resize(&mut self, w: u32, h: u32) {
            self.sizes.push((w, h));
        }
        fn scale(&mut self, s: f32) {
            self.scale = s;
        }
        fn frame(&mut self, ctl: &mut Control, out: &mut [u32]) -> bool {
            let (w, h) = *self.sizes.last().unwrap();
            assert_eq!(out.len(), (w * h) as usize, "no gap between the rows, for any width");
            out.fill(0x0030_6090);
            self.frames += 1;
            if let Some((n, _)) = &mut self.spin {
                *n += 1;
                ctl.redraw();
            }
            true
        }
        fn event(&mut self, ev: Event, _: &mut Control) {
            self.events.push(ev);
        }
        fn tick(&mut self, ctl: &mut Control) -> Option<Instant> {
            self.rounds += 1;
            let now = Instant::now();
            let start = *self.start.get_or_insert(now);
            let at = |step: usize| start + STEP * (step as u32 + 1);
            while now >= at(self.step) {
                match self.step {
                    0 => {
                        key(10, "a", 0, 0);
                        key(11, "a", 0, 0);
                        key(10, "c", 8, 1 << 20);
                        // AppKit drops a key-up with Command, so `send_event` passes it on.
                        key(11, "c", 8, 1 << 20);
                        key(10, "\t", 48, 1 << 18);
                        // From the bottom left corner of the window, which has its title above the view.
                        mouse(1, 30.0, 200.0);
                        mouse(2, 30.0, 200.0);
                    }
                    1 => {
                        ctl.set_clipboard(vec![("text/plain".into(), "héllo".as_bytes().into()), ("text/html".into(), "<b>héllo</b>".as_bytes().into())]);
                        ctl.read_clipboard(&[clipboard::TEXT, clipboard::IMAGE]);
                        ctl.set_title("Bare window test: a new title".into());
                        // The view goes under the title bar, and still gets the clicks there: 10 points under the top.
                        ctl.title_buttons(false);
                    }
                    6 => {
                        // The view that AppKit finds 10 points under the top, and whether the window can get a click now.
                        unsafe {
                            let view = msg![window(), c"contentView"; P];
                            self.top_is_ours = msg![msg![view, c"superview"; P], c"hitTest:", Point(200.0, 201.0) => Point; P] == view;
                            self.key_window = msg![window(), c"isKeyWindow"; bool];
                        }
                        mouse(1, 200.0, 201.0);
                        mouse(2, 200.0, 201.0);
                    }
                    // 333 points are 666 pixels: the rows of the surface need a gap.
                    2 => unsafe { msg![window(), c"setContentSize:", Size(333.0, 211.0) => Size; ()] },
                    3 => {
                        self.spin = Some((0, now));
                        ctl.redraw();
                    }
                    5 => {
                        let (n, from) = self.spin.take().unwrap();
                        self.fps = n as f64 / from.elapsed().as_secs_f64();
                    }
                    // The free buffer goes one second after the last frame. After that the window sleeps.
                    9 => (self.quiet, self.pointer) = (self.rounds, pointer()),
                    14 => {
                        // A person who moves the pointer wakes the window, so that run says nothing about its sleep.
                        self.quiet_rounds = (self.pointer == pointer()).then(|| self.rounds - self.quiet);
                        // The close button.
                        unsafe { msg![window(), c"performClose:", null() => P; ()] };
                    }
                    _ => {}
                }
                self.step += 1;
            }
            // Steps 10 to 13 have nothing to do.
            Some(at(if self.step == 10 { 14 } else { self.step }))
        }
    }

    pub fn run() {
        let other = std::thread::spawn(|| Window::open(&Config { title: String::new(), app_id: String::new(), size: (10, 10) }).map(|_| ()).unwrap_err().0).join().unwrap();
        assert!(other.contains("main thread"), "{other}");

        let w = Window::open(&Config { title: "Bare window test".into(), app_id: "bare-test".into(), size: (400, 300) }).expect("a window");
        let waker = w.waker();
        let mut p = Probe::default();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            waker.wake();
        });
        let before = Command::new("pbpaste").output().unwrap().stdout;
        let stats = w.run(&mut p).expect("the window runs and closes");
        let mut copy = Command::new("pbcopy").stdin(Stdio::piped()).spawn().unwrap();
        copy.stdin.take().unwrap().write_all(&before).unwrap();
        copy.wait().unwrap();

        let s = p.scale.max(1.0);
        eprintln!("{stats:?}, scale {s}, {:.0} frames each second, rounds in 2 quiet seconds {:?}, sizes {:?}", p.fps, p.quiet_rounds, p.sizes);
        assert_eq!(p.sizes, [(400.0, 300.0), (333.0, 211.0)].map(|(w, h): (f32, f32)| ((w * s) as u32, (h * s) as u32)));
        assert!(p.fps > 50.0, "an animation follows the screen: {}", p.fps);
        assert!(p.quiet_rounds.is_none_or(|n| n <= 10), "an idle window sleeps: {:?} rounds", p.quiet_rounds);
        assert!(stats.buffers_made <= 6, "{stats:?}");

        let none = Mods::default();
        let cmd = Mods { meta: true, ..none };
        let keys: Vec<_> = p.events.iter().filter_map(|e| match e { Event::Key { key, code, pressed, text, mods, .. } => Some((key.as_str(), *code, *pressed, text.as_deref(), *mods)), _ => None }).collect();
        assert_eq!(keys, [
            ("a", "KeyA", true, Some("a"), none),
            ("a", "KeyA", false, None, none),
            ("c", "KeyC", true, None, cmd),
            ("c", "KeyC", false, None, cmd),
            ("Tab", "Tab", true, None, Mods { ctrl: true, ..none }),
        ]);
        let clicks: Vec<_> = p.events.iter().filter_map(|e| match e { Event::PointerButton { x, y, button, buttons, pressed, .. } => Some((*x, *y, *button, *buttons, *pressed)), _ => None }).collect();
        assert!(p.top_is_ours, "the place of the title bar belongs to the view");
        // A locked Mac has no key window, and AppKit gives a click to a key window only.
        let want = if p.key_window { 4 } else { 0 };
        assert_eq!(clicks[..], [(30.0, 100.0, 0, 1, true), (30.0, 100.0, 0, 0, false), (200.0, 10.0, 0, 1, true), (200.0, 10.0, 0, 0, false)][..want], "from the top left corner of the view");
        let pasted = p.events.iter().find_map(|e| match e { Event::Clipboard { items } => Some(items.clone()), _ => None });
        assert_eq!(pasted, Some(vec![("text/plain;charset=utf-8".to_string(), "héllo".as_bytes().to_vec())]));
        eprintln!("cocoa_live: ok{}", if p.key_window { "" } else { ", but the clicks are not tested: no key window (is the Mac locked?)" });
    }
}
