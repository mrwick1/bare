//! A click on a button that sits inside a link follows the link when the button has no activation behavior of its own. Chrome 2026-12-26
//! (`element.click()` on each case): a `button` of type button, a submit or reset button with no form, an `input type=button` and a `span`
//! inside a button all follow the link. A checkbox, a disabled button, a submit button with a form owner (it submits, the link stays) and a
//! click that a listener cancels do not. A button inside a `summary` or a `label` is unchanged. Wellfound's "Continue with Google" is a
//! `button type=button` inside an `a`.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::page::{Page, Source};
use bare_html::tree;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

/// (name, markup with the target at `#t`, hash after the click, submits after the click)
const CASES: &[(&str, &str, &str, u32)] = &[
    ("button", "<a href='#x'><button id=t type=button>B</button></a>", "#x", 0),
    ("submit, no form", "<a href='#x'><button id=t type=submit>B</button></a>", "#x", 0),
    ("auto type, no form", "<a href='#x'><button id=t>B</button></a>", "#x", 0),
    ("reset, no form", "<a href='#x'><button id=t type=reset>B</button></a>", "#x", 0),
    ("input button", "<a href='#x'><input id=t type=button value=B></a>", "#x", 0),
    ("span in button", "<a href='#x'><button type=button><span id=t>S</span></button></a>", "#x", 0),
    ("checkbox", "<a href='#x'><input id=t type=checkbox></a>", "", 0),
    ("disabled button", "<a href='#x'><button id=t type=button disabled>B</button></a>", "", 0),
    ("submit with a form", "<form action='#form' method=get><a href='#x'><button id=t type=submit>B</button></a></form>", "", 1),
    ("canceled", "<a href='#x'><button id=t type=button onclick='event.preventDefault()'>B</button></a>", "", 0),
    ("in a summary", "<details><summary><button id=t type=button>B</button></summary></details>", "", 0),
    ("in a label", "<label><button id=t type=button>B</button><input type=checkbox></label>", "", 0),
];

const COUNT: &str = "window.sub = 0; document.addEventListener('submit', function (e) { sub++; e.preventDefault() });";

fn page(body: &str) -> Browser {
    let mut b = Browser::new(tree::parse(&format!("<!doctype html><body>{body}</body>")), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 400.0).expect("viewport");
    b.set_document_url("http://localhost/events.html").expect("url");
    b.run_script(COUNT).expect("script");
    b
}

fn in_window(b: Browser) -> Page {
    Page::new(Source::Browser(Box::new(b.into())), (400, 400))
}

fn state(b: &mut Browser) -> (String, u32) {
    let v = b.run_script("location.hash + '|' + sub").unwrap();
    let s = b.it.display(v);
    let (h, n) = s.split_once('|').unwrap();
    (h.to_string(), n.parse().unwrap())
}

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

/// `element.click()` of a script.
#[test]
fn a_script_click_follows_the_link_around_a_button_as_chrome_does() {
    big(|| {
        for &(name, html, hash, subs) in CASES {
            let mut b = page(html);
            b.run_script("document.getElementById('t').click()").unwrap();
            assert_eq!(state(&mut b), (hash.to_string(), subs), "{name}");
        }
    });
}

/// The driver's click (`act click`, `click` of a step file): `Page::click` moves the pointer and presses the button of the window.
#[test]
fn a_driver_click_follows_the_link_around_a_button_as_chrome_does() {
    big(|| {
        for &(name, html, hash, subs) in CASES {
            let mut p = in_window(page(html));
            let h = p.query_all("#t").unwrap()[0];
            let _ = p.click(h);
            let b = p.browser().unwrap();
            assert_eq!(state(b), (hash.to_string(), subs), "{name}");
        }
    });
}

/// The click of the window at a point (a recorded or a pointer click).
#[test]
fn a_window_click_follows_the_link_around_a_button_as_chrome_does() {
    big(|| {
        for &(name, html, hash, subs) in CASES {
            let mut p = in_window(page(html));
            let h = p.query_all("#t").unwrap()[0];
            let (x, y) = p.actionable(h).unwrap_or((10.0, 10.0));
            for pressed in [true, false] {
                p.handle(bare_window::Event::PointerButton { x, y, button: 0, buttons: u16::from(pressed), pressed, mods: bare_window::Mods { shift: false, ctrl: false, alt: false, meta: false } });
            }
            let b = p.browser().unwrap();
            assert_eq!(state(b), (hash.to_string(), subs), "{name}");
        }
    });
}
