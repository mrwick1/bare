//! A window page asks for no frame when a task changed nothing (`Page::changed`): the frame that it would draw is the one on screen. A missed
//! input shows a stale picture, so each input that `paint_at` reads gets a case that changes only it, and a generated run checks the
//! picture on screen against a frame made from nothing after each step.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::{App, Control, Event, Mods};
use std::time::Duration;

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const W: usize = 400;
const H: usize = 300;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(W as f32, H as f32).unwrap();
    b.set_document_url("http://localhost/p").unwrap();
    Page::new(Source::Browser(Box::new(b.into())), (W as u32, H as u32))
}

/// The frame of the window, as the window asks for it.
fn show(p: &mut Page) -> Vec<u32> {
    let mut out = vec![0; p.viewport().0 as usize * p.viewport().1 as usize];
    assert!(p.frame(&mut Control::default(), &mut out));
    out
}

/// Run `js` as a task of the page (a timer), and tick until it ran. Gives whether the page asks for a frame then.
fn task(p: &mut Page, js: &str) {
    p.browser().unwrap().run_script(&format!("setTimeout(function () {{ {js} }}, 0)")).unwrap();
    for _ in 0..1000 {
        if p.tick().0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the task did not run: {js}");
}

fn asks(p: &mut Page) -> bool {
    let mut ctl = Control::default();
    App::tick(p, &mut ctl);
    format!("{ctl:?}").contains("redraw: true")
}

#[test]
fn a_task_that_changes_nothing_asks_for_no_frame() {
    big(|| {
        let mut p = page("<body style='margin:0'><div style='width:50px;height:50px;background:red'></div><p>text</p><input value=abc>");
        p.browser().unwrap().run_script("var n = 0; function f() { n++; setTimeout(f, 1) } f()").unwrap();
        show(&mut p);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(2));
            // The task of the timer runs, and the picture stays: no frame.
            assert!(!asks(&mut p), "a task that changed nothing asked for a frame");
        }
        assert!(p.browser().unwrap().script_true("n > 3").unwrap(), "the loop did not run");
    });
}

#[test]
fn a_page_that_was_never_drawn_asks_for_a_frame() {
    big(|| {
        let mut p = page("<p>text</p>");
        assert!(p.changed());
        show(&mut p);
        assert!(!p.changed());
    });
}

/// (name, page, a script that runs before the first frame, a task that changes only one input of the paint)
const CASES: &[(&str, &str, &str, &str)] = &[
    ("text", "<p id=t>one</p>", "", "t.firstChild.data = 'two'"),
    ("style", "<div id=t style='width:50px;height:50px;background:red'></div>", "", "t.style.background = 'blue'"),
    ("structure", "<div id=t></div>", "", "var d = document.createElement('div'); d.style.cssText = 'width:50px;height:50px;background:green'; t.appendChild(d)"),
    ("page scroll", "<div style='height:2000px;background:linear-gradient(red,blue)'></div>", "", "window.scrollTo(0, 120)"),
    ("inner scroll", "<div id=t style='width:200px;height:100px;overflow:auto'><div style='height:1000px;background:linear-gradient(red,blue)'></div></div>", "", "t.scrollTop = 90"),
    ("field text", "<input id=t value=abc>", "", "t.value = 'abcdef'"),
    ("field text past the box", "<input id=t style='width:60px' value=abc>", "t.focus(); t.setSelectionRange(3, 3)", "t.value = 'abcdefghijklmnopqrstuvwxyz'; t.setSelectionRange(26, 26)"),
    ("caret", "<input id=t value=abcdef>", "t.focus(); t.setSelectionRange(1, 1)", "t.setSelectionRange(4, 4)"),
    ("selection", "<input id=t value=abcdef>", "t.focus(); t.setSelectionRange(1, 1)", "t.setSelectionRange(1, 4)"),
    ("textarea text", "<textarea id=t>x</textarea>", "", "t.value = 'one\\ntwo\\nthree'"),
    ("textarea caret", "<textarea id=t>one\ntwo\nthree</textarea>", "t.focus(); t.setSelectionRange(0, 0)", "t.setSelectionRange(5, 5)"),
    ("focus", "<input id=t value=abc>", "", "t.focus()"),
    ("focus rule", "<style>#t:focus { background: #0c0 }</style><button id=t>go</button>", "", "t.focus()"),
    ("blur", "<style>#t:focus { background: #0c0 }</style><button id=t>go</button>", "t.focus()", "t.blur()"),
    ("focus-visible rule", "<style>#t:focus-visible { background: #0c0 }</style><button id=t>go</button>", "", "t.focus()"),
    ("checkbox", "<input id=t type=checkbox>", "", "t.checked = true"),
    ("radio", "<input id=t type=radio>", "", "t.checked = true"),
    ("select", "<select id=t><option>aaa<option>bbb</select>", "", "t.selectedIndex = 1"),
    ("details", "<details id=t><summary>s</summary><p style='height:80px;background:#0a0'>body</p></details>", "", "t.open = true"),
    ("dialog", "<dialog id=t>hi</dialog>", "", "t.showModal()"),
    ("canvas", "<canvas id=t width=50 height=50></canvas>", "", "var c = t.getContext('2d'); c.fillStyle = 'red'; c.fillRect(0, 0, 50, 50)"),
    ("canvas of the same size", "<canvas id=t width=50 height=50></canvas>", "var c = t.getContext('2d'); c.fillStyle = 'red'; c.fillRect(0, 0, 50, 50)", "var c = t.getContext('2d'); c.fillStyle = 'blue'; c.fillRect(0, 0, 50, 50)"),
    ("canvas of a new size", "<canvas id=t width=50 height=50></canvas>", "var c = t.getContext('2d'); c.fillRect(0, 0, 50, 50)", "t.width = 80; t.getContext('2d').fillRect(0, 0, 80, 50)"),
    ("display", "<div id=t style='width:50px;height:50px;background:red'></div><p>after</p>", "", "t.style.display = 'none'"),
    ("class rule", "<style>.on { background: #0c0 }</style><div id=t style='width:50px;height:50px'></div>", "", "t.className = 'on'"),
    ("sheet", "<style id=t>div { background: red }</style><div style='width:50px;height:50px'></div>", "", "t.textContent = 'div { background: blue }'"),
];

#[test]
fn a_task_that_changes_one_input_asks_for_a_frame_that_equals_a_fresh_one() {
    let mut failed = Vec::new();
    for &(name, html, setup, js) in CASES {
        let (html, setup, js) = (format!("<!doctype html><body style='margin:0'>{html}"), setup.to_string(), js.to_string());
        let ok = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let mut p = page(&html);
            p.browser().unwrap().run_script(&format!("var t = document.getElementById('t'); {setup}")).unwrap();
            p.touched();
            let before = show(&mut p);
            assert!(!p.changed(), "{name}: the frame that was drawn is not the page");
            task(&mut p, &js);
            // What a frame made from nothing shows now is what the window must show.
            let want = p.paint_fresh().0;
            assert!(want != before, "{name}: the task did not change the picture (a wrong case)");
            assert!(p.changed(), "{name}: the task changed the picture, and the page asks for no frame");
            let after = show(&mut p);
            assert!(after == want, "{name}: the frame differs from a frame made from nothing");
            assert!(!p.changed(), "{name}: the frame that was drawn is not the page");
        }).unwrap().join().is_ok();
        if !ok {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "failed cases: {failed:?}");
}

#[test]
fn hover_focus_and_size_ask_for_a_frame() {
    big(|| {
        let html = "<!doctype html><style>#t { width: 100px; height: 100px; background: #eee } #t:hover { background: #c00 }</style><body style='margin:0'><div id=t></div>";
        let mut p = page(html);
        let before = show(&mut p);
        let h = p.handle(Event::PointerMove { x: 10.0, y: 10.0, buttons: 0, mods: NO });
        assert!(h.redraw, "a pointer over a :hover rule asks for a frame");
        let hovered = p.browser().unwrap().script_true("document.querySelector('#t:hover') !== null").unwrap();
        let want = p.paint_fresh().0;
        assert!(want != before, "hover: a frame made from nothing does not show it (hovered: {hovered})");
        assert!(p.changed());
        let after = show(&mut p);
        assert!(after != before, "the hover did not change the picture");
        assert!(after == p.paint_fresh().0, "the hover frame differs from a fresh one");
        p.handle(Event::PointerMove { x: 300.0, y: 250.0, buttons: 0, mods: NO });
        assert!(p.changed());
        assert!(show(&mut p) == before);
        // A new size and a new scale are inputs too.
        p.resize(300, 200);
        assert!(p.changed());
        let small = show(&mut p);
        assert_eq!(small.len(), 300 * 200);
        assert!(!p.changed());
        p.scale(2.0);
        p.resize(300, 200);
        assert!(p.changed());
    });
}

#[test]
fn an_animation_and_a_transition_ask_for_a_frame_while_they_move() {
    big(|| {
        let html = "<!doctype html><style>@keyframes a { from { background: #f00 } to { background: #00f } } #t { width: 50px; height: 50px; animation: a 300ms linear infinite } \
            #u { width: 50px; height: 50px; background: #f00; transition: background 300ms linear }</style><body style='margin:0'><div id=t></div><div id=u></div>";
        let mut p = page(html);
        p.moving = true;
        let first = show(&mut p);
        task(&mut p, "document.getElementById('u').style.background = '#00f'");
        std::thread::sleep(Duration::from_millis(60));
        assert!(p.changed(), "an animation and a transition move the picture");
        assert!(show(&mut p) != first);
    });
}

struct Rng(u64);

impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

const SEQUENCE_PAGE: &str = "<!doctype html><style>body { margin: 0 } #h { width: 100px; height: 40px; background: #eee } #h:hover { background: #c00 } #sc { width: 150px; height: 60px; overflow: auto } button:focus { outline: 2px solid #00f }</style>\
    <div id=h></div><p id=p>text</p><input id=i value=hello><textarea id=ta>a</textarea>\
    <input id=c type=checkbox><select id=s><option>a<option>b<option>c</select>\
    <div id=sc><div style='height:400px;background:linear-gradient(#f00,#00f)'></div></div>\
    <canvas id=cv width=40 height=40></canvas><div id=box style='width:30px;height:30px;background:#0a0'></div><button id=b>b</button><div style='height:1500px'></div>";

fn op(k: u64, kind: u64) -> String {
    match kind {
        0 => "0".into(),
        1 => format!("p.firstChild.data = 'n{k}'"),
        2 => format!("i.value = 'v{k}'"),
        3 => format!("i.focus(); i.setSelectionRange({0}, {0})", k % 4),
        4 => "ta.value += 'x\\n'".into(),
        5 => "c.checked = !c.checked".into(),
        6 => format!("s.selectedIndex = {}", k % 3),
        7 => format!("sc.scrollTop = {}", (k * 37) % 300),
        8 => format!("var x = cv.getContext('2d'); x.fillStyle = 'rgb({},0,0)'; x.fillRect(0, 0, 40, 40)", k * 40 % 256),
        9 => format!("box.style.background = '{}'", if k % 2 == 0 { "red" } else { "green" }),
        10 => format!("box.style.width = '{}px'", 20 + k % 30),
        11 => format!("window.scrollTo(0, {})", (k * 53) % 700),
        12 => "b.focus()".into(),
        13 => "document.activeElement.blur()".into(),
        14 => format!("box.style.display = '{}'", if k % 2 == 0 { "none" } else { "block" }),
        _ => format!("ta.focus(); ta.setSelectionRange({0}, {0})", k % 3),
    }
}

#[test]
fn the_picture_on_screen_is_a_fresh_one_after_random_changes_and_ticks() {
    for seed in 1..=4u64 {
        big(move || {
            let mut p = page(SEQUENCE_PAGE);
            p.browser().unwrap().run_script("var h = document.getElementById('h'), p = document.getElementById('p'), i = document.getElementById('i'), ta = document.getElementById('ta'), c = document.getElementById('c'), s = document.getElementById('s'), sc = document.getElementById('sc'), cv = document.getElementById('cv'), box = document.getElementById('box'), b = document.getElementById('b');").unwrap();
            let mut rng = Rng(seed);
            let mut screen = show(&mut p);
            for k in 0..120 {
                let what = rng.next(5);
                let label = match what {
                    0 | 1 => {
                        let kind = rng.next(16);
                        task(&mut p, &op(k, kind));
                        format!("step {k}: {}", op(k, kind))
                    }
                    2 => {
                        let (x, y) = (rng.next(400) as f64, rng.next(300) as f64);
                        let h = p.handle(Event::PointerMove { x, y, buttons: 0, mods: NO });
                        if h.redraw {
                            screen = show(&mut p);
                        }
                        format!("step {k}: pointer {x},{y}")
                    }
                    _ => {
                        p.tick();
                        format!("step {k}: tick")
                    }
                };
                if p.changed() {
                    screen = show(&mut p);
                }
                let fresh = p.paint_fresh().0;
                assert!(screen == fresh, "seed {seed}, {label}: the picture on screen differs from a frame made from nothing");
            }
        });
    }
}
