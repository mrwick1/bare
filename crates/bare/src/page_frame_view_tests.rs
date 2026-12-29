//! A driver that looks at an iframe again and again: the frame of the child is kept between two calls of `in_frame`, and it is always the one of a new layout.

use crate::eng_new::Peek;
use crate::page::Page;
use std::time::{Duration, Instant};

const KID: &str = "<!doctype html><style>.off{display:none}.wide{width:90px;padding:3px}</style><p id=a>one</p><div id=b><b>two</b> <i>three</i></div><ul id=l><li>x<li>y</ul>";

fn open(html: &str) -> Page {
    let url: String = html.bytes().map(|b| format!("%{b:02x}")).collect();
    Page::open(&format!("data:text/html;charset=utf-8,{url}"), (600, 400)).unwrap()
}

fn page(frames: usize) -> Page {
    let mut p = open(&format!("<!doctype html>{}", format!("<iframe width=200 height=150 srcdoc=\"{KID}\"></iframe>").repeat(frames)));
    let end = Instant::now() + Duration::from_secs(20);
    while p.loading() || (0..frames).any(|id| p.in_frame(id as u32, |f| f.browser().is_some_and(|b| b.loaded())) != Some(true)) {
        assert!(Instant::now() < end, "the frames did not load");
        p.tick();
    }
    p
}

/// Run `code` in the frame `id`, then look at it: the layout must be the one of a page that is laid out from nothing. Gives the new layouts of the look.
fn look(p: &mut Page, id: u32, code: &str) -> usize {
    p.in_frame(id, |f| {
        let b = f.browser().unwrap();
        b.run_script(&format!("try {{ {code} }} catch (e) {{}}")).unwrap();
        f.touched();
    })
    .expect("a frame");
    p.in_frame(id, |f| {
        let got = format!("{:?}", f.frame_now().expect("a frame").layout.fragments);
        let made = f.renders - f.kept;
        let new = format!("{:?}", f.browser().unwrap().render().unwrap().layout.fragments);
        assert_eq!(got, new, "after {code}");
        made as usize
    })
    .expect("a frame")
}

#[test]
fn a_look_at_a_frame_that_did_not_change_makes_no_layout() {
    let mut p = page(1);
    look(&mut p, 0, "1");
    for _ in 0..5 {
        assert_eq!(p.in_frame(0, |f| (f.frame_now().is_some(), f.renders)), Some((true, 0)));
    }
    assert_eq!(look(&mut p, 0, "a.firstChild.data = 'one and more'"), 0, "a change of a text updates the kept layout");
}

#[test]
fn the_kept_layout_of_a_frame_is_the_one_of_a_new_layout() {
    let code = [
        "a.className = 'off'", "a.className = 'wide'", "a.className = ''", "a.firstChild.data += ' z'", "a.firstChild.data = 'one'", "l.append(document.createElement('li'))", "l.lastChild.textContent = 'long text in a row that wraps'",
        "l.children.length > 3 && l.lastChild.remove()", "document.styleSheets[0].insertRule('li { margin: 2px }', 0)", "document.styleSheets[0].cssRules.length > 2 && document.styleSheets[0].deleteRule(0)", "b.style.width = '50px'", "b.style.width = ''",
        "b.innerHTML = '<b>two</b> <i>three</i><p>four</p>'", "b.attachShadow({mode: 'open'}).innerHTML = '<p>in</p><slot></slot>'", "document.body.append(l)", "document.body.prepend(l)", "document.body.innerHTML = document.body.innerHTML", "1",
    ];
    let mut p = page(6);
    let mut seed = 3u64;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for step in 0..600 {
        // Six frames: more than the page keeps.
        let id = if step < 300 { step / 60 } else { next(6) } as u32;
        look(&mut p, id, code[next(code.len())]);
        if step % 50 == 49 {
            p.browser().unwrap().run_script(&format!("var f = document.querySelectorAll('iframe')[{}]; f.width = {}", next(6), 150 + next(4) * 20)).unwrap();
            p.touched();
            p.tick();
            p.frame_now();
        }
        assert!(p.views.len() <= 4);
    }
}

#[test]
fn a_new_document_in_the_frame_gets_a_new_layout() {
    let mut p = page(1);
    look(&mut p, 0, "1");
    p.browser().unwrap().run_script("document.querySelector('iframe').srcdoc = '<h1 id=n>new</h1>'").unwrap();
    p.touched();
    let end = Instant::now() + Duration::from_secs(20);
    while p.in_frame(0, |f| f.query_all("#n").is_ok_and(|v| v.len() == 1)) != Some(true) {
        assert!(Instant::now() < end, "the new document did not load");
        p.tick();
    }
    look(&mut p, 0, "1");
}

#[test]
fn a_frame_in_a_frame_keeps_its_layout() {
    let mut p = open("<!doctype html><iframe srcdoc=\"<iframe srcdoc='<p>deep</p>'></iframe>\"></iframe>");
    let end = Instant::now() + Duration::from_secs(20);
    // The layout of the frame between is never asked for.
    let deep = |p: &mut Page| p.in_frame(0, |f| f.in_frame(0, |g| (g.query_all("p").is_ok_and(|v| v.len() == 1) && g.frame_now().is_some(), g.renders))).flatten();
    while !deep(&mut p).is_some_and(|(loaded, _)| loaded) {
        assert!(Instant::now() < end, "the inner frame did not load");
        p.tick();
    }
    assert_eq!(deep(&mut p), Some((true, 0)));
}
