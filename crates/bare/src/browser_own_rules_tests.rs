//! A `style` with a shorthand that has a `var()` stays with the rules of the document (`RuleSet::set_inline_inputs`), and the font loader keeps a
//! weak link to the same rules. A second such write after a frame ended the page (resend.com).

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};

const PAGE: &str = "<!doctype html><style>@font-face{font-family:L;src:url(/l.ttf)}:root{--a:3px;--b:7px}p{font-family:L}</style><p id=p>x</p><p id=q>x</p>";

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().expect("a document");
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn steps() {
    let s = serve(|path| if path == "/" { Reply::new(200, Some("text/html"), PAGE) } else { Reply::new(404, Some("text/plain"), "no") });
    let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 100)).unwrap();
    let _ = p.wait_load(std::time::Duration::from_secs(5));
    let sizes = "[p,q].map(e=>getComputedStyle(e).paddingLeft)+''";
    p.frame_now();
    for (set, want) in [("p.style.padding='var(--a)';p.style.paddingTop='1px'", "3px,0px"), ("q.style.padding='var(--b)';q.style.paddingTop='1px'", "3px,7px"), ("p.style.padding='var(--b)';p.style.paddingTop='1px'", "7px,7px"), ("p.removeAttribute('style')", "0px,7px")] {
        js(&mut p, set);
        // With a read before the frame, and with none.
        p.frame_now();
        assert_eq!(js(&mut p, sizes), want, "{set}");
        p.frame_now();
        js(&mut p, &format!("{set};{sizes}"));
        assert_eq!(js(&mut p, sizes), want, "{set}");
        p.frame_now();
    }
}

#[test]
fn a_second_retained_style_after_a_frame_keeps_the_page() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(steps).unwrap().join().unwrap();
}
