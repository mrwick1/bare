//! The macOS backend: one `NSWindow` whose layer shows up to three `IOSurface` buffers in turn. Apple silicon only.
//!
//! AppKit runs the loop (`[NSApp run]`), and an observer of the run loop does our work each time the loop is about to sleep (`round`): the
//! events, `App::tick` and one draw, as in `wayland.rs`. The observer runs in the "common" modes, so a page also draws and its timers run
//! while a person drags the window or its edge, when AppKit is in a loop of its own.
//!
//! Frame lifecycle (the rules are in `redraw.rs` and `slots.rs`):
//!
//! 1. The program draws into the memory of the free surface, and the surface becomes the `contents` of the layer. No copy is made.
//! 2. `CADisplayLink` stands for the frame callback of Wayland. It runs only while a frame waits for the screen, so an idle window has no
//!    timer and uses no CPU.
//! 3. A surface stays busy while the layer shows it or the window server reads it (`IOSurfaceIsInUse`).
//! 4. The free surface goes `IDLE` after the last frame.
//!
//! The rows of a surface start at a multiple of `ROW` pixels: Core Animation draws nothing for another stride (measured, macOS 27.2). The
//! program draws with no gap between the rows, so for another width the rows move to their places after the draw.
//!
//! AppKit is opened at run time, by `Window::open`: `bare-mcp` and `bare-drive` link this crate and have no window. AppKit wants the main
//! thread, so `Window::open` fails on another one.
//!
//! Not here: a text input method (IME) and dead keys.

use crate::clipboard::ReadJob;
use crate::input::{Cursor, Event, button_bit};
use crate::redraw::{Redraw, device_size, next_size};
use crate::slots::{Pick, Slots};
use crate::{App, Config, Control, Error, Stats, mac};
use bare_os::dl::Lib;
use bare_os::framework::{CoreFoundation, Owned, P};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::num::NonZeroU32;
use std::ptr::null;
use std::time::{Duration, Instant};

/// An idle window drops its free buffer after this time with no frame.
const IDLE: Duration = Duration::from_secs(1);
/// The window server still reads the last surface when the screen shows the next one. With two, an animation gets every second frame of the
/// screen (60 of 120, measured). The third one is made only when two are in use, and it goes when the window is idle.
const COUNT: usize = 3;
/// A row of a surface starts at a multiple of this many pixels (16 bytes).
const ROW: usize = 4;
/// CSS pixels for one line of a mouse wheel (`kScrollbarPixelsPerCocoaTick` of Chrome). A trackpad gives pixels.
const LINE_PX: f64 = 40.0;
/// The next fire date of a timer that waits for nothing.
const NEVER: f64 = 1e11;

type Id = P;
type Sel = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point(f64, f64);

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect(f64, f64, f64, f64);

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_msgSendSuper();
    fn objc_allocateClassPair(parent: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(class: Id, sel: Sel, f: *const c_void, types: *const c_char) -> bool;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

/// Send a message: `msg![object, c"selector:", argument => type; result type]`. A message to `nil` does nothing.
macro_rules! msg {
    ($to:expr, $sel:literal $(, $arg:expr => $t:ty)*; $r:ty) => {{
        let f: unsafe extern "C" fn(Id, Sel $(, $t)*) -> $r = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f($to, sel_registerName($sel.as_ptr()) $(, $arg)*)
    }};
}

bare_os::framework!(Loop, "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", {
    fn CFRunLoopGetMain() -> P;
    fn CFRunLoopWakeUp(P);
    fn CFRunLoopAddSource(P, P, P);
    fn CFRunLoopAddTimer(P, P, P);
    fn CFRunLoopAddObserver(P, P, P);
    fn CFRunLoopSourceCreate(P, isize, *const SourceContext) -> P;
    fn CFRunLoopSourceSignal(P);
    fn CFRunLoopTimerCreate(P, f64, f64, u64, isize, unsafe extern "C" fn(P, *mut c_void), P) -> P;
    fn CFRunLoopTimerSetNextFireDate(P, f64);
    fn CFRunLoopObserverCreate(P, u64, u8, isize, unsafe extern "C" fn(P, u64, *mut c_void), P) -> P;
    fn CFAbsoluteTimeGetCurrent() -> f64;
} {
    kCFRunLoopCommonModes;
});

bare_os::framework!(Surfaces, "/System/Library/Frameworks/IOSurface.framework/IOSurface", {
    fn IOSurfaceCreate(P) -> P;
    fn IOSurfaceLock(P, u32, *mut u32) -> i32;
    fn IOSurfaceUnlock(P, u32, *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(P) -> *mut u32;
    fn IOSurfaceIsInUse(P) -> u8;
} {
    kIOSurfaceWidth;
    kIOSurfaceHeight;
    kIOSurfaceBytesPerElement;
    kIOSurfaceBytesPerRow;
    kIOSurfacePixelFormat;
});

/// `CFRunLoopSourceContext`, version 0.
#[repr(C)]
struct SourceContext {
    version: isize,
    info: *mut c_void,
    unused: [usize; 7],
    perform: unsafe extern "C" fn(*mut c_void),
}

/// A handle that wakes the loop from another thread and asks for a new frame.
#[derive(Clone)]
pub struct Waker {
    /// The run-loop source. It is never released, so a waker may outlive the window.
    source: P,
}

// SAFETY: `CFRunLoopSourceSignal` and `CFRunLoopWakeUp` may be called from any thread.
unsafe impl Send for Waker {}
unsafe impl Sync for Waker {}

impl Waker {
    /// Ask for a frame. A call while a wake is waiting costs nothing and adds nothing.
    pub fn wake(&self) {
        if let Some(l) = Loop::get() {
            // SAFETY: the source and the main run loop live as long as the process.
            unsafe {
                (l.CFRunLoopSourceSignal)(self.source);
                (l.CFRunLoopWakeUp)((l.CFRunLoopGetMain)());
            }
        }
    }
}

struct State {
    cf: &'static CoreFoundation,
    lp: &'static Loop,
    ios: &'static Surfaces,
    app: Id,
    window: Id,
    view: Id,
    layer: Id,
    link: Id,
    link_on: bool,
    timer: P,
    pending: Vec<Event>,
    cursor: Cursor,
    slots: Slots<COUNT>,
    bufs: [Option<Owned>; COUNT],
    /// The slot that the layer shows.
    front: Option<usize>,
    redraw: Redraw,
    /// The size of the last frame that the program was asked for, in buffer pixels, and its scale in 120ths.
    drawn: (u32, u32),
    drawn_scale: u32,
    shown: Option<(u32, u32)>,
    drawn_at: Option<Instant>,
    want: (u32, u32),
    scale: u32,
    exit: bool,
    error: Option<String>,
    stats: Stats,
    woke: Instant,
}

thread_local! {
    /// The window of the main thread. The callbacks of AppKit find it here.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The program, while `run` is on the stack.
    static APP: Cell<Option<*mut dyn App>> = const { Cell::new(None) };
}

/// Run `f` on the state. `None` with no window, or when a message that the state itself sends comes back to us.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// An open window.
pub struct Window {
    waker: Waker,
    /// AppKit objects belong to the main thread.
    _main: std::marker::PhantomData<*const ()>,
}

impl Drop for Window {
    fn drop(&mut self) {
        let Some(s) = STATE.take() else { return };
        // SAFETY: the objects live, and no callback finds the state any more.
        unsafe {
            msg![s.link, c"invalidate"; ()];
            msg![s.layer, c"setContents:", null() => Id; ()];
            msg![s.window, c"orderOut:", null() => Id; ()];
        }
    }
}

impl Window {
    /// Open a window. It must be the main thread, and one window at a time.
    pub fn open(config: &Config) -> Result<Window, Error> {
        let fail = |what: &str| Error(format!("macOS: {what}"));
        // SAFETY: a plain query.
        if unsafe { pthread_main_np() } == 0 {
            return Err(fail("a window opens on the main thread only"));
        }
        if STATE.with(|s| s.borrow().is_some()) {
            return Err(fail("one window at a time"));
        }
        for name in ["AppKit", "QuartzCore"] {
            Lib::open(&format!("/System/Library/Frameworks/{name}.framework/{name}")).ok_or_else(|| fail(name))?;
        }
        let (Some(cf), Some(lp), Some(ios)) = (CoreFoundation::get(), Loop::get(), Surfaces::get()) else { return Err(fail("CoreFoundation or IOSurface")) };
        // SAFETY: each message has the types of its declaration in the headers of AppKit, and this is the main thread. The objects that `alloc`
        // or `retain` gave are never released: the window lives as long as the program.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let (app_class, view_class) = classes();
            let app = msg![app_class, c"sharedApplication"; Id];
            if app.is_null() {
                return Err(fail("no connection to the window server"));
            }
            msg![app, c"setActivationPolicy:", 0 => isize; bool];
            let at = Rect(0.0, 0.0, config.size.0 as f64, config.size.1 as f64);
            // Titled, closable, miniaturizable and resizable; buffered.
            let window = msg![msg![class(c"NSWindow"), c"alloc"; Id], c"initWithContentRect:styleMask:backing:defer:", at => Rect, 15 => usize, 2 => usize, false => bool; Id];
            let view = msg![msg![view_class, c"alloc"; Id], c"initWithFrame:", at => Rect; Id];
            let layer = msg![msg![class(c"CALayer"), c"layer"; Id], c"retain"; Id];
            // The alpha of the pixels is ignored. A surface of the old size stays at the top left until the next frame, and is not stretched.
            msg![layer, c"setOpaque:", true => bool; ()];
            let gravity = cf.string("topLeft").ok_or_else(|| fail("a string"))?;
            msg![layer, c"setContentsGravity:", gravity.get() => Id; ()];
            msg![view, c"setLayer:", layer => Id; ()];
            msg![view, c"setWantsLayer:", true => bool; ()];
            // Entered and exited, moved, in the key window, all of the visible part.
            let area = msg![msg![class(c"NSTrackingArea"), c"alloc"; Id], c"initWithRect:options:owner:userInfo:", at => Rect, 0x223 => usize, view => Id, null() => Id; Id];
            msg![view, c"addTrackingArea:", area => Id; ()];
            msg![window, c"setReleasedWhenClosed:", false => bool; ()];
            // The pixels are sRGB. Without this, a wide-gamut screen shows them too saturated.
            msg![window, c"setColorSpace:", msg![class(c"NSColorSpace"), c"sRGBColorSpace"; Id] => Id; ()];
            msg![window, c"setContentView:", view => Id; ()];
            msg![window, c"setDelegate:", view => Id; ()];
            msg![app, c"setDelegate:", view => Id; ()];
            msg![window, c"makeFirstResponder:", view => Id; bool];
            msg![window, c"center"; ()];
            menu(cf, app);

            let link = msg![msg![view, c"displayLinkWithTarget:selector:", view => Id, sel_registerName(c"bareFrame:".as_ptr()) => Sel; Id], c"retain"; Id];
            msg![link, c"setPaused:", true => bool; ()];
            msg![link, c"addToRunLoop:forMode:", msg![class(c"NSRunLoop"), c"mainRunLoop"; Id] => Id, lp.kCFRunLoopCommonModes => Id; ()];
            let main = (lp.CFRunLoopGetMain)();
            let context = SourceContext { version: 0, info: std::ptr::null_mut(), unused: [0; 7], perform: on_wake };
            let source = (lp.CFRunLoopSourceCreate)(null(), 0, &context);
            (lp.CFRunLoopAddSource)(main, source, lp.kCFRunLoopCommonModes);
            let timer = (lp.CFRunLoopTimerCreate)(null(), NEVER, NEVER, 0, 0, on_timer, null());
            (lp.CFRunLoopAddTimer)(main, timer, lp.kCFRunLoopCommonModes);
            static OBSERVER: std::sync::Once = std::sync::Once::new();
            // Before the loop waits (0x20) and after (0x40). Core Animation commits in an observer of a later order, so the frame goes out in this round.
            OBSERVER.call_once(|| (lp.CFRunLoopAddObserver)(main, (lp.CFRunLoopObserverCreate)(null(), 0x60, 1, 0, on_loop, null()), lp.kCFRunLoopCommonModes));

            let state = State {
                cf,
                lp,
                ios,
                app,
                window,
                view,
                layer,
                link,
                link_on: false,
                timer,
                pending: Vec::new(),
                cursor: Cursor::Default,
                slots: Slots::default(),
                bufs: [None, None, None],
                front: None,
                redraw: Redraw::default(),
                drawn: (0, 0),
                drawn_scale: 120,
                shown: None,
                drawn_at: None,
                want: config.size,
                scale: 120,
                exit: false,
                error: None,
                stats: Stats::default(),
                woke: Instant::now(),
            };
            state.set_title(&config.title);
            STATE.set(Some(state));
            objc_autoreleasePoolPop(pool);
            Ok(Window { waker: Waker { source }, _main: std::marker::PhantomData })
        }
    }

    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Show the window and run until it closes. The thread sleeps in the run loop between events.
    pub fn run(self, app: &mut dyn App) -> Result<Stats, Error> {
        let Some((ns_app, window)) = with(|s| (s.app, s.window)) else { return Err(Error("macOS: no window".into())) };
        with(State::measure);
        sync_size(app);
        // SAFETY: only the lifetime changes. `round` uses the pointer only while `run` is on the stack: it is taken away below.
        APP.set(Some(unsafe { std::mem::transmute::<*mut dyn App, *mut (dyn App + 'static)>(app) }));
        // SAFETY: messages of AppKit, on the main thread.
        unsafe {
            msg![window, c"makeKeyAndOrderFront:", null() => Id; ()];
            msg![ns_app, c"activateIgnoringOtherApps:", true => bool; ()];
            // `round` ends this when the window closes.
            msg![ns_app, c"run"; ()];
        }
        APP.set(None);
        match with(|s| (s.error.take(), s.stats)) {
            Some((None, stats)) => Ok(stats),
            Some((Some(e), _)) => Err(Error(e)),
            None => Err(Error("macOS: the window is gone".into())),
        }
    }
}

unsafe extern "C" fn on_wake(_: *mut c_void) {
    with(|s| s.redraw.request());
}

/// The timer only ends the sleep of the loop. `round` does the work that is due.
unsafe extern "C" fn on_timer(_: P, _: *mut c_void) {}

unsafe extern "C" fn on_loop(_: P, activity: u64, _: *mut c_void) {
    if activity == 0x40 {
        with(|s| {
            s.stats.wakeups += 1;
            s.woke = Instant::now();
        });
    } else if let Some(app) = APP.take() {
        // `APP` is empty during the round, so a loop inside a loop does no second round.
        // SAFETY: the pointer is set only while `run` holds the program, and a pool around our work frees what the messages made.
        unsafe {
            let pool = objc_autoreleasePoolPush();
            round(&mut *app);
            objc_autoreleasePoolPop(pool);
        }
        APP.set(Some(app));
    }
}

/// One round: the events, the timers and one draw. Then set the timer for the next work.
fn round(app: &mut dyn App) {
    with(|s| {
        s.measure();
        s.drop_idle(Instant::now());
    });
    for ev in with(|s| std::mem::take(&mut s.pending)).unwrap_or_default() {
        let mut ctl = Control::default();
        app.event(ev, &mut ctl);
        with(|s| s.obey(ctl));
    }
    let mut ctl = Control::default();
    let next = app.tick(&mut ctl);
    with(|s| s.obey(ctl));
    draw(app);
    let busy = with(|s| s.woke.elapsed()).unwrap_or_default();
    app.round(busy);
    with(|s| s.sleep(next));
}

/// Tell the app the buffer size and the scale when either changed since it last heard. Gives the buffer size.
fn sync_size(app: &mut dyn App) -> (u32, u32) {
    let (size, scale, new_size, new_scale) = with(|s| {
        let size = device_size(s.want, s.scale);
        let new = (size, s.scale, size != s.drawn, s.scale != s.drawn_scale);
        (s.drawn, s.drawn_scale) = (size, s.scale);
        // SAFETY: a message to a live layer.
        unsafe { msg![s.layer, c"setContentsScale:", s.scale as f64 / 120.0 => f64; ()] };
        new
    })
    .unwrap_or_default();
    if new_scale {
        app.scale(scale as f32 / 120.0);
    }
    if new_size || new_scale {
        app.resize(size.0, size.1);
    }
    size
}

fn draw(app: &mut dyn App) {
    let ready = with(|s| {
        s.release();
        s.redraw.should_draw(s.slots.any_free())
    });
    if ready != Some(true) {
        return;
    }
    let size = sync_size(app);
    with(|s| {
        let i = match s.slots.pick(size) {
            Pick::Reuse(i) => i,
            Pick::Recreate(i) => {
                s.bufs[i] = None;
                let Some(buf) = s.surface(size) else {
                    s.error = Some(format!("macOS: no surface of {} by {}", size.0, size.1));
                    s.exit = true;
                    return;
                };
                s.bufs[i] = Some(buf);
                s.slots.made(i, size);
                s.stats.buffers_made += 1;
                i
            }
            Pick::Wait => unreachable!("`should_draw` checked that a slot is free"),
        };
        let surface = s.bufs[i].as_ref().expect("the slot has a buffer").get();
        let (w, h) = (size.0 as usize, size.1 as usize);
        let stride = w.next_multiple_of(ROW);
        let mut ctl = Control::default();
        // SAFETY: the surface has `stride * h` pixels (`surface`), nothing else reads or writes it until the unlock, and any 4 bytes are a `u32`.
        // A little-endian `0xAARRGGBB` is the memory order of the `BGRA` format.
        let shows = unsafe {
            (s.ios.IOSurfaceLock)(surface, 0, std::ptr::null_mut());
            let px = std::slice::from_raw_parts_mut((s.ios.IOSurfaceGetBaseAddress)(surface), stride * h);
            let drew = app.frame(&mut ctl, &mut px[..w * h]);
            let shows = drew || s.shown != Some(size);
            if !drew && shows {
                px.fill(0xffff_ffff);
            } else if drew && stride != w {
                // From the last row, so that no row is written over before it moved.
                for y in (1..h).rev() {
                    px.copy_within(y * w..(y + 1) * w, y * stride);
                }
            }
            (s.ios.IOSurfaceUnlock)(surface, 0, std::ptr::null_mut());
            shows
        };
        s.exit |= ctl.close;
        if !shows {
            s.redraw.kept();
            return;
        }
        // SAFETY: messages to live objects. With no actions, the layer does not fade from the old frame to the new one.
        unsafe {
            let ca = class(c"CATransaction");
            msg![ca, c"begin"; ()];
            msg![ca, c"setDisableActions:", true => bool; ()];
            msg![s.layer, c"setContents:", surface => Id; ()];
            msg![ca, c"commit"; ()];
        }
        s.slots.attached(i);
        s.front = Some(i);
        s.shown = Some(size);
        s.drawn_at = Some(Instant::now());
        s.redraw.drawn();
        s.stats.frames += 1;
        s.set_link(true);
        if ctl.redraw {
            s.redraw.request();
        }
    });
}

impl State {
    /// Read the size of the view and the scale of its screen.
    fn measure(&mut self) {
        // SAFETY: messages to live objects.
        let (b, scale) = unsafe { (msg![self.view, c"bounds"; Rect], msg![self.window, c"backingScaleFactor"; f64]) };
        let side = |v: f64| NonZeroU32::new(v as u32);
        self.want = next_size((side(b.2), side(b.3)), self.want);
        self.scale = (scale * 120.0) as u32;
        let new = device_size(self.want, self.scale) != self.drawn || self.scale != self.drawn_scale;
        self.stats.configures += u64::from(new);
        self.redraw.configure(new);
    }

    /// Free the surfaces that neither the layer nor the window server uses now.
    fn release(&mut self) {
        for i in 0..COUNT {
            // SAFETY: a query on a live surface.
            if self.front != Some(i) && self.bufs[i].as_ref().is_some_and(|b| unsafe { (self.ios.IOSurfaceIsInUse)(b.get()) } == 0) {
                self.slots.released(i);
            }
        }
    }

    fn surface(&self, (w, h): (u32, u32)) -> Option<Owned> {
        let (w, h, ios) = (w as usize, h as usize, self.ios);
        let row = w.next_multiple_of(ROW) * 4;
        // SAFETY: the keys and the numbers are live objects, and the caller owns the new surface.
        unsafe {
            let n = |v: usize| msg![class(c"NSNumber"), c"numberWithUnsignedLongLong:", v as u64 => u64; Id];
            let of = [(ios.kIOSurfaceWidth, n(w)), (ios.kIOSurfaceHeight, n(h)), (ios.kIOSurfaceBytesPerElement, n(4)), (ios.kIOSurfaceBytesPerRow, n(row)), (ios.kIOSurfacePixelFormat, n(u32::from_be_bytes(*b"BGRA") as usize))];
            Owned::new((ios.IOSurfaceCreate)(self.cf.dictionary(&of)?.get()))
        }
    }

    fn idle_at(&self) -> Option<Instant> {
        self.drawn_at.map(|t| t + IDLE)
    }

    /// Drop the free buffer of an idle window: the next frame makes a new one.
    fn drop_idle(&mut self, now: Instant) {
        if self.idle_at().is_some_and(|t| t <= now) {
            self.release();
            while let Some(i) = self.slots.free_made() {
                self.bufs[i] = None;
                self.slots.dropped(i);
            }
            self.drawn_at = None;
        }
    }

    fn set_link(&mut self, on: bool) {
        if on != self.link_on {
            self.link_on = on;
            // SAFETY: a message to the live display link.
            unsafe { msg![self.link, c"setPaused:", !on => bool; ()] };
        }
    }

    /// The loop goes to sleep: until an event, a wake, the next work of the app or the drop of the free buffer.
    fn sleep(&mut self, next: Option<Instant>) {
        if self.exit {
            // `stop:` ends `run` after the next event, so send one.
            // SAFETY: messages to live objects, with the types of the headers.
            unsafe {
                msg![self.app, c"stop:", null() => Id; ()];
                let ev = msg![class(c"NSEvent"), c"otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:",
                    15 => usize, Point(0.0, 0.0) => Point, 0 => usize, 0.0 => f64, 0 => isize, null() => Id, 0 => i16, 0 => isize, 0 => isize; Id];
                msg![self.app, c"postEvent:atStart:", ev => Id, true => bool; ()];
            }
            return;
        }
        // A frame waits for a surface: the display link looks again when the screen shows the next one.
        if self.redraw.should_draw(true) {
            self.set_link(true);
        }
        let now = Instant::now();
        // An answer of the clipboard that `obey` queued is due now.
        let due = if self.pending.is_empty() { [next, self.idle_at()].into_iter().flatten().min() } else { Some(now) };
        // SAFETY: calls on the live timer.
        unsafe {
            let at = due.map_or(NEVER, |t| (self.lp.CFAbsoluteTimeGetCurrent)() + t.saturating_duration_since(now).as_secs_f64());
            (self.lp.CFRunLoopTimerSetNextFireDate)(self.timer, at);
        }
    }

    fn set_title(&self, title: &str) {
        if let Some(t) = self.cf.string(title) {
            // SAFETY: the window copies the string.
            unsafe { msg![self.window, c"setTitle:", t.get() => Id; ()] };
        }
    }

    /// Do what the app asked for in a call.
    fn obey(&mut self, ctl: Control) {
        if ctl.redraw {
            self.redraw.request();
        }
        self.exit |= ctl.close;
        if let Some(c) = ctl.cursor.filter(|c| *c != self.cursor) {
            self.cursor = c;
            // SAFETY: a message to live objects. AppKit asks `reset_cursor` later.
            unsafe { msg![self.window, c"invalidateCursorRectsForView:", self.view => Id; ()] };
        }
        if let Some(title) = ctl.title {
            self.set_title(&title);
        }
        if let Some(show) = ctl.buttons {
            // SAFETY: messages to live objects. Style 1 << 15: the view goes under the title bar, which AppKit then does not draw. Buttons 0 to 2.
            unsafe {
                msg![self.window, c"setStyleMask:", 15 | 1 << 15 | msg![self.window, c"styleMask"; usize] => usize; ()];
                msg![self.window, c"setTitlebarAppearsTransparent:", true => bool; ()];
                msg![self.window, c"setTitleVisibility:", 1 => isize; ()];
                for b in 0..3 {
                    msg![msg![self.window, c"standardWindowButton:", b => usize; Id], c"setHidden:", !show => bool; ()];
                }
            }
        }
        if ctl.drag {
            // SAFETY: messages to live objects. AppKit wants the event of the press: a press of the left button (1), or the first move after it (6).
            unsafe {
                let ev = msg![self.app, c"currentEvent"; Id];
                match (msg![ev, c"type"; usize], ev.is_null()) {
                    (1, false) if msg![ev, c"clickCount"; isize] == 2 => msg![self.window, c"performZoom:", null() => Id; ()],
                    (1 | 6, false) => msg![self.window, c"performWindowDragWithEvent:", ev => Id; ()],
                    _ => {}
                }
            }
        }
        if let Some(data) = ctl.set_clipboard {
            self.copy(&data);
        }
        if let Some(groups) = ctl.read_clipboard {
            self.paste(&groups);
        }
    }

    fn copy(&self, data: &[(String, std::sync::Arc<[u8]>)]) {
        if data.is_empty() {
            return;
        }
        // SAFETY: the pasteboard copies the bytes and the names.
        unsafe {
            let board = msg![class(c"NSPasteboard"), c"generalPasteboard"; Id];
            msg![board, c"clearContents"; isize];
            for (mime, bytes) in data {
                let Some(name) = uti(mime).and_then(|u| self.cf.string(u)) else { continue };
                let d = msg![class(c"NSData"), c"dataWithBytes:length:", bytes.as_ptr() => *const u8, bytes.len() => usize; Id];
                msg![board, c"setData:forType:", d => Id, name.get() => Id; bool];
            }
        }
    }

    /// Read the pasteboard for `Control::read_clipboard`. The answer is one `Event::Clipboard`, queued in `pending`.
    fn paste(&mut self, groups: &[Vec<String>]) {
        let want: Vec<Vec<&str>> = groups.iter().map(|g| g.iter().map(String::as_str).collect()).collect();
        let want: Vec<&[&str]> = want.iter().map(Vec::as_slice).collect();
        // SAFETY: the pasteboard gives live strings and data, which are copied here.
        let items = unsafe {
            let board = msg![class(c"NSPasteboard"), c"generalPasteboard"; Id];
            let types: Vec<String> = self.cf.items(msg![board, c"types"; Id]).into_iter().filter_map(|t| self.cf.text(t)).collect();
            let offered: Vec<String> = want.iter().copied().flatten().filter(|m| uti(m).is_some_and(|u| types.iter().any(|t| t == u))).map(|m| m.to_string()).collect();
            let mut job = ReadJob::new(&offered, &want);
            while let Some(mime) = job.next() {
                let Some(name) = uti(&mime).and_then(|u| self.cf.string(u)) else { continue };
                let d = msg![board, c"dataForType:", name.get() => Id; Id];
                if !d.is_null() {
                    job.push(&mime, self.cf.bytes(d));
                }
            }
            job.items()
        };
        self.pending.push(Event::Clipboard { items });
    }

    /// Queue a wheel event. A trackpad sends more of them than there are frames, so those that wait add up.
    fn wheel(&mut self, ev: Event) {
        if let (Some(Event::Wheel { x, y, dx, dy, mods }), Event::Wheel { x: x2, y: y2, dx: dx2, dy: dy2, mods: m2 }) = (self.pending.last_mut(), &ev)
            && *mods == *m2
        {
            (*x, *y, *dx, *dy) = (*x2, *y2, *dx + dx2, *dy + dy2);
            return;
        }
        self.pending.push(ev);
    }
}

/// The type of the pasteboard for a MIME type.
fn uti(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "text/plain" | "text/plain;charset=utf-8" => "public.utf8-plain-text",
        "text/html" => "public.html",
        "image/png" => "public.png",
        "image/jpeg" => "public.jpeg",
        "image/gif" => "com.compuserve.gif",
        "image/webp" => "org.webmproject.webp",
        _ => return None,
    })
}

fn class(name: &CStr) -> Id {
    // SAFETY: a query with a C string.
    unsafe { objc_getClass(name.as_ptr()) }
}

/// The menu bar: hide, quit, minimize and full screen, with their usual keys.
///
/// # Safety
/// The main thread, with the live application.
unsafe fn menu(cf: &CoreFoundation, app: Id) {
    const ITEMS: [(&str, &[(&str, &CStr, &str, usize)]); 2] = [
        ("Bare", &[("Hide Bare", c"hide:", "h", 1 << 20), ("Quit Bare", c"terminate:", "q", 1 << 20)]),
        ("Window", &[("Minimize", c"performMiniaturize:", "m", 1 << 20), ("Full Screen", c"toggleFullScreen:", "f", 1 << 20 | 1 << 18)]),
    ];
    // SAFETY: the messages have the types of the headers, and the menus keep their items.
    unsafe {
        let new = |title: &str| Some(msg![msg![class(c"NSMenu"), c"alloc"; Id], c"initWithTitle:", cf.string(title)?.get() => Id; Id]);
        let build = || {
            let bar = new("")?;
            for (title, items) in ITEMS {
                let sub = new(title)?;
                for (title, action, key, mods) in items {
                    let item = msg![sub, c"addItemWithTitle:action:keyEquivalent:", cf.string(title)?.get() => Id, sel_registerName(action.as_ptr()) => Sel, cf.string(key)?.get() => Id; Id];
                    msg![item, c"setKeyEquivalentModifierMask:", *mods => usize; ()];
                }
                let empty = cf.string("")?;
                let top = msg![bar, c"addItemWithTitle:action:keyEquivalent:", empty.get() => Id, null() => Sel, empty.get() => Id; Id];
                msg![top, c"setSubmenu:", sub => Id; ()];
            }
            msg![app, c"setMainMenu:", bar => Id; ()];
            Some(())
        };
        build();
    }
}

/// The classes `BareApplication` and `BareView`, made once. The view is also the delegate of the window and of the application.
///
/// # Safety
/// The main thread, with AppKit open.
unsafe fn classes() -> (Id, Id) {
    // SAFETY: each function has the arguments of its type string, and a class is registered once.
    unsafe {
        let make = |name: &CStr, parent: &CStr, methods: &[(&CStr, *const c_void, &CStr)]| {
            let old = class(name);
            if !old.is_null() {
                return old;
            }
            let c = objc_allocateClassPair(class(parent), name.as_ptr(), 0);
            for (sel, f, types) in methods {
                class_addMethod(c, sel_registerName(sel.as_ptr()), *f, types.as_ptr());
            }
            objc_registerClassPair(c);
            c
        };
        let (event, yes) = (c"v@:@", c"B@:");
        let app = make(c"BareApplication", c"NSApplication", &[(c"sendEvent:", send_event as *const c_void, event)]);
        let mut methods: Vec<(&CStr, *const c_void, &CStr)> = vec![
            (c"isFlipped", say_yes as *const c_void, yes),
            (c"acceptsFirstResponder", say_yes as *const c_void, yes),
            (c"windowShouldClose:", should_close as *const c_void, c"B@:@"),
            (c"applicationShouldTerminate:", should_terminate as *const c_void, c"Q@:@"),
            (c"resetCursorRects", reset_cursor as *const c_void, c"v@:"),
            (c"bareFrame:", on_frame as *const c_void, event),
            (c"mouseExited:", on_leave as *const c_void, event),
            (c"scrollWheel:", on_scroll as *const c_void, event),
        ];
        methods.extend([c"mouseDown:", c"rightMouseDown:", c"otherMouseDown:", c"mouseUp:", c"rightMouseUp:", c"otherMouseUp:"].map(|s| (s, on_button as *const c_void, event)));
        methods.extend([c"mouseEntered:", c"mouseMoved:", c"mouseDragged:", c"rightMouseDragged:", c"otherMouseDragged:"].map(|s| (s, on_move as *const c_void, event)));
        methods.extend([c"keyDown:", c"keyUp:", c"flagsChanged:"].map(|s| (s, on_key as *const c_void, event)));
        (app, make(c"BareView", c"NSView", &methods))
    }
}

const KEY_DOWN: usize = 10;
const KEY_UP: usize = 11;
const FLAGS_CHANGED: usize = 12;

/// The key code of Tab.
const TAB: u16 = 48;

/// AppKit gives the window no key-up while Command is held, and keeps Ctrl+Tab for its own focus order: send both on.
unsafe extern "C" fn send_event(this: Id, sel: Sel, ev: Id) {
    #[repr(C)]
    struct Super(Id, Id);
    // SAFETY: `ev` is a live event, and the parent class has this method.
    unsafe {
        let (kind, window) = (msg![ev, c"type"; usize], msg![ev, c"window"; Id]);
        if kind == KEY_UP && mac::mods_of(msg![ev, c"modifierFlags"; usize]).meta {
            return msg![window, c"sendEvent:", ev => Id; ()];
        }
        if kind == KEY_DOWN && msg![ev, c"keyCode"; u16] == TAB && mac::mods_of(msg![ev, c"modifierFlags"; usize]).ctrl {
            return msg![msg![window, c"firstResponder"; Id], c"keyDown:", ev => Id; ()];
        }
        let f: unsafe extern "C" fn(*const Super, Sel, Id) = std::mem::transmute(objc_msgSendSuper as unsafe extern "C" fn());
        f(&Super(this, class(c"NSApplication")), sel, ev);
    }
}

unsafe extern "C" fn say_yes(_: Id, _: Sel) -> bool {
    true
}

/// The close button. The program ends its loop first (it saves its tabs), so AppKit closes nothing.
unsafe extern "C" fn should_close(_: Id, _: Sel, _: Id) -> bool {
    with(|s| s.exit = true);
    false
}

/// Quit, as the close button. AppKit would end the process at once.
unsafe extern "C" fn should_terminate(_: Id, _: Sel, _: Id) -> usize {
    with(|s| s.exit = true);
    0
}

unsafe extern "C" fn reset_cursor(this: Id, _: Sel) {
    let name = match with(|s| s.cursor).unwrap_or_default() {
        Cursor::Default => return,
        Cursor::Pointer => c"pointingHandCursor",
        Cursor::Text => c"IBeamCursor",
    };
    // SAFETY: messages to live objects.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let cursor = f(class(c"NSCursor"), sel_registerName(name.as_ptr()));
        msg![this, c"addCursorRect:cursor:", msg![this, c"bounds"; Rect] => Rect, cursor => Id; ()];
    }
}

/// The screen shows the last frame.
unsafe extern "C" fn on_frame(_: Id, _: Sel, _: Id) {
    with(|s| {
        s.redraw.frame_done();
        s.release();
        // The round that follows starts it again when it draws or still waits for a surface.
        if !s.redraw.should_draw(true) {
            s.set_link(false);
        }
    });
}

/// The position of an event in the view, from its top left corner, in points (CSS pixels).
unsafe fn place(view: Id, ev: Id) -> (f64, f64) {
    // SAFETY: the callers give a live view and a live event.
    let p = unsafe { msg![view, c"convertPoint:fromView:", msg![ev, c"locationInWindow"; Point] => Point, null() => Id; Point] };
    (p.0, p.1)
}

/// The modifiers of an event.
unsafe fn mods(ev: Id) -> crate::Mods {
    // SAFETY: the callers give a live event.
    mac::mods_of(unsafe { msg![ev, c"modifierFlags"; usize] })
}

unsafe extern "C" fn on_move(this: Id, _: Sel, ev: Id) {
    // SAFETY: AppKit gives a live event. The mask of the held buttons has the bits of the DOM.
    unsafe {
        let ((x, y), mods, buttons) = (place(this, ev), mods(ev), msg![class(c"NSEvent"), c"pressedMouseButtons"; usize] as u16);
        with(|s| s.pending.push(Event::PointerMove { x, y, buttons, mods }));
    }
}

unsafe extern "C" fn on_leave(_: Id, _: Sel, _: Id) {
    with(|s| s.pending.push(Event::PointerLeave));
}

unsafe extern "C" fn on_button(this: Id, _: Sel, ev: Id) {
    // SAFETY: AppKit gives a live event.
    unsafe {
        let ((x, y), mods, kind) = (place(this, ev), mods(ev), msg![ev, c"type"; usize]);
        let button = match msg![ev, c"buttonNumber"; isize] {
            0 => 0,
            1 => 2,
            2 => 1,
            n @ (3 | 4) => n as u8,
            _ => return,
        };
        // Down: left 1, right 3, other 25. The mask can lag behind the event, so set the bit of this button.
        let (pressed, bit) = (matches!(kind, 1 | 3 | 25), button_bit(button));
        let held = msg![class(c"NSEvent"), c"pressedMouseButtons"; usize] as u16;
        let buttons = if pressed { held | bit } else { held & !bit };
        with(|s| s.pending.push(Event::PointerButton { x, y, button, buttons, pressed, mods }));
    }
}

unsafe extern "C" fn on_scroll(this: Id, _: Sel, ev: Id) {
    // SAFETY: AppKit gives a live event. Its deltas move the content, and the ones of the DOM move the view.
    unsafe {
        let px = if msg![ev, c"hasPreciseScrollingDeltas"; bool] { -1.0 } else { -LINE_PX };
        let (dx, dy) = (msg![ev, c"scrollingDeltaX"; f64] * px, msg![ev, c"scrollingDeltaY"; f64] * px);
        let ((x, y), mods) = (place(this, ev), mods(ev));
        if dx != 0.0 || dy != 0.0 {
            with(|s| s.wheel(Event::Wheel { x, y, dx, dy, mods }));
        }
    }
}

unsafe extern "C" fn on_key(_: Id, _: Sel, ev: Id) {
    // SAFETY: AppKit gives a live event. A change of the modifiers has no characters, and AppKit throws when it is asked for them.
    unsafe {
        let (kind, vk, flags) = (msg![ev, c"type"; usize], msg![ev, c"keyCode"; u16], msg![ev, c"modifierFlags"; usize]);
        let (code, mods) = (mac::code_of(vk), mac::mods_of(flags));
        if kind == FLAGS_CHANGED {
            let Some(bit) = mac::modifier_bit(vk) else { return };
            let ev = Event::Key { key: mac::key_of(code, ""), code, pressed: flags & bit != 0, repeat: false, text: None, mods };
            with(|s| s.pending.push(ev));
            return;
        }
        let pressed = kind == KEY_DOWN;
        let repeat = pressed && msg![ev, c"isARepeat"; bool];
        // With Control or Command, the key is the letter and types nothing. Option types.
        let chars = if mods.ctrl || mods.meta { msg![ev, c"charactersIgnoringModifiers"; Id] } else { msg![ev, c"characters"; Id] };
        with(|s| {
            let key = mac::key_of(code, &s.cf.text(chars).unwrap_or_default());
            let text = (pressed && !mods.ctrl && !mods.meta && key.chars().count() == 1).then(|| key.clone());
            s.pending.push(Event::Key { key, code, pressed, repeat, text, mods });
        });
    }
}
