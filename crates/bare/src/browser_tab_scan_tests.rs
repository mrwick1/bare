//! Tab and Shift+Tab: the key gives the same element as the list of `Dom::tab_order` (the reference), on random documents and on the
//! edge cases, and it does not build that list when no positive `tabindex` exists.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::{Event, Mods};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const SHIFT: Mods = Mods { shift: true, ..NO };

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn page(html: &str, max_steps: u64) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 400.0).expect("viewport");
    b.set_document_url("http://localhost/tab.html").expect("url");
    Page::new(Source::Browser(Box::new(b.into())), (400, 400))
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn tab(p: &mut Page, m: Mods) {
    for pressed in [true, false] {
        p.handle(Event::Key { key: "Tab".into(), code: "Tab", pressed, repeat: false, text: None, mods: m });
    }
}

/// The id of the focused element ("" for none).
fn active(p: &mut Page) -> String {
    js(p, "document.activeElement && document.activeElement !== document.body && document.activeElement !== document.documentElement ? document.activeElement.id : ''")
}

/// The ids of `Dom::tab_order`, the list that the key used before it scanned.
fn order(p: &mut Page) -> Vec<String> {
    let b = p.browser().unwrap();
    let list = b.tab_order().unwrap();
    let all = b.run_script("[...document.querySelectorAll('[id]')].map(e => e.id).join(',')").unwrap();
    let mut ids = Vec::new();
    for id in b.it.display(all).split(',').filter(|s| !s.is_empty()) {
        ids.push((b.query(&format!("[id=\"{id}\"]")).unwrap().unwrap(), id.to_string()));
    }
    list.iter().map(|n| ids.iter().find(|(m, _)| m == n).map_or_else(|| "?".into(), |p| p.1.clone())).collect()
}

/// What the old key gave: the neighbour of the focused element in the list, or an end of it.
fn expect(list: &[String], from: &str, back: bool) -> String {
    if list.is_empty() {
        return from.to_string();
    }
    let at = list.iter().position(|x| x == from);
    match (at, back) {
        (Some(i), false) => list[(i + 1) % list.len()].clone(),
        (Some(i), true) => list[(i + list.len() - 1) % list.len()].clone(),
        (None, false) => list[0].clone(),
        (None, true) => list[list.len() - 1].clone(),
    }
}

/// Press the key from each element of `ids` (focused by a script) and compare with the list.
fn check(p: &mut Page, ids: &[String], what: &str) {
    let list = order(p);
    for back in [false, true] {
        for from in ids.iter().map(String::as_str).chain([""]) {
            if from.is_empty() {
                js(p, "document.activeElement && document.activeElement.blur()");
            } else {
                js(p, &format!("var e = document.getElementById('{from}'); e && e.focus()"));
            }
            let from = active(p);
            let want = expect(&list, &from, back);
            tab(p, if back { SHIFT } else { NO });
            let got = active(p);
            assert_eq!(got, want, "{what}: from {from:?} back {back}, list {list:?}");
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

const KINDS: &[&str] = &[
    "a href=#", "a", "button", "button disabled", "input", "input type=hidden", "input type=checkbox", "input type=radio name=r", "input type=radio name=r checked",
    "input disabled", "select", "textarea", "textarea disabled", "summary", "div tabindex=0", "div tabindex=-1", "div tabindex=abc", "div tabindex=+3", "div tabindex=\" 0 \"",
    "div contenteditable", "div contenteditable=true", "div contenteditable=false", "div contenteditable=plaintext-only", "span", "p", "div hidden", "div inert", "iframe",
    "details", "details open", "fieldset", "fieldset disabled", "dialog open", "dialog", "label", "ul", "li", "section", "div tabindex=2", "a href=# hidden", "button inert",
];

/// A random tree of `n` elements: each one goes inside a random earlier container or at the top. Ids are `e0`, `e1`, ...
fn random_body(rng: &mut Rng, n: usize, positive: bool) -> String {
    let mut parent = vec![usize::MAX; n];
    let mut kind = vec![0; n];
    for i in 0..n {
        loop {
            kind[i] = rng.next(KINDS.len());
            if positive || !KINDS[kind[i]].contains("tabindex=2") {
                break;
            }
        }
        parent[i] = if i == 0 || rng.next(3) == 0 { usize::MAX } else { rng.next(i) };
    }
    fn emit(i: usize, kind: &[usize], parent: &[usize], out: &mut String) {
        let tag = KINDS[kind[i]];
        let name = tag.split(' ').next().unwrap();
        let void = matches!(name, "input");
        out.push_str(&format!("<{tag} id=e{i}>"));
        if !void {
            if name == "fieldset" {
                out.push_str("<legend>l</legend>");
            }
            if name == "details" {
                out.push_str(&format!("<summary id=s{i}>sum</summary>"));
            }
            out.push_str("t");
            for j in 0..parent.len() {
                if parent[j] == i {
                    emit(j, kind, parent, out);
                }
            }
            out.push_str(&format!("</{name}>"));
        }
    }
    let mut out = String::new();
    for i in 0..n {
        if parent[i] == usize::MAX {
            emit(i, &kind, &parent, &mut out);
        }
    }
    out
}

/// A page of the random body. The parser can copy an element (a misnested `a`) with its id: each id is made unique, and the list of them is given.
fn random_page(rng: &mut Rng, n: usize, positive: bool) -> (Page, Vec<String>) {
    let mut p = page(&format!("<!doctype html><body>{}", random_body(rng, n, positive)), 50_000_000);
    let all = js(&mut p, "[...document.querySelectorAll('[id]')].map((e, i) => e.id = 'n' + i).join(',')");
    (p, all.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect())
}

#[test]
fn random_documents_without_a_positive_tabindex() {
    big(|| {
        let mut rng = Rng(7);
        for round in 0..60 {
            let n = 8 + rng.next(14);
            let (mut p, ids) = random_page(&mut rng, n, false);
            check(&mut p, &ids, &format!("round {round}"));
        }
    });
}

#[test]
fn random_documents_with_a_positive_tabindex() {
    big(|| {
        let mut rng = Rng(11);
        for round in 0..20 {
            let n = 8 + rng.next(10);
            let (mut p, ids) = random_page(&mut rng, n, true);
            check(&mut p, &ids, &format!("round {round}"));
        }
    });
}

/// The state changes after the page loaded: the focused element is removed, hidden, disabled; a positive `tabindex` is set and removed.
#[test]
fn edits_between_presses() {
    big(|| {
        let html = "<!doctype html><body><button id=a>a</button><input id=b><a id=c href=#>c</a><div id=d tabindex=0>d</div><button id=e>e</button>";
        for back in [false, true] {
            let m = if back { SHIFT } else { NO };
            for edit in [
                "b.remove()",
                "b.hidden = true",
                "b.disabled = true",
                "b.setAttribute('tabindex', '-1')",
                "b.removeAttribute('type'); b.setAttribute('inert', '')",
                "c.removeAttribute('href')",
                "b.setAttribute('tabindex', '1')",
                "e.setAttribute('tabindex', '5'); e.removeAttribute('tabindex')",
                "a.setAttribute('tabindex', '2'); a.setAttribute('tabindex', '0')",
                "b.parentNode.insertBefore(document.createElement('button'), b); b.previousSibling.id = 'n'",
            ] {
                let mut p = page(html, 50_000_000);
                js(&mut p, "document.getElementById('b').focus()");
                js(&mut p, &format!("var [a,b,c,d,e] = 'abcde'.split('').map(i => document.getElementById(i)); {edit}"));
                let list = order(&mut p);
                let from = active(&mut p);
                let want = expect(&list, &from, back);
                tab(&mut p, m);
                assert_eq!(active(&mut p), want, "{edit}: back {back}, list {list:?}");
            }
        }
    });
}

#[test]
fn shadow_roots_slots_and_frames() {
    big(|| {
        let html = "<!doctype html><body><button id=a>a</button><div id=host><input id=l1><span id=l2 tabindex=0>x</span></div><iframe id=f srcdoc='<input>'></iframe><button id=z>z</button>";
        let mut p = page(html, 50_000_000);
        js(&mut p, "var r = host.attachShadow({mode: 'open'}); r.innerHTML = '<input id=s1><slot></slot><button id=s2>b</button>'; 1");
        let mut seen = Vec::new();
        for _ in 0..8 {
            tab(&mut p, NO);
            seen.push(active(&mut p));
        }
        for _ in 0..4 {
            tab(&mut p, SHIFT);
            seen.push(active(&mut p));
        }
        assert_eq!(seen, ["a", "host", "l1", "l2", "host", "z", "a", "host", "a", "z", "host", "l2"]);
    });
}

#[test]
fn walks_and_wraps() {
    big(|| {
        let mut p = page("<!doctype html><body><p id=x>x</p><button id=a>a</button><div><input id=b></div><a id=n>no href</a><button id=c>c</button><p>y</p>", 50_000_000);
        let mut seen = Vec::new();
        for _ in 0..5 {
            tab(&mut p, NO);
            seen.push(active(&mut p));
        }
        assert_eq!(seen, ["a", "b", "c", "a", "b"]);
        let mut back = Vec::new();
        for _ in 0..4 {
            tab(&mut p, SHIFT);
            back.push(active(&mut p));
        }
        assert_eq!(back, ["a", "c", "b", "a"]);
        js(&mut p, "document.activeElement.blur()");
        tab(&mut p, SHIFT);
        assert_eq!(active(&mut p), "c");
    });
}

/// A key press looks at the elements up to the next stop, not at the whole page: 6,000 buttons do not use the step budget of a script.
#[test]
fn a_press_does_not_walk_the_page() {
    big(|| {
        let rows: String = (0..6000).map(|i| format!("<div><span>{i}</span><button id=b{i}>x</button></div>")).collect();
        let mut p = page(&format!("<!doctype html><body>{rows}"), 20_000);
        for i in 0..3 {
            tab(&mut p, NO);
            assert_eq!(active(&mut p), format!("b{i}"));
        }
        tab(&mut p, SHIFT);
        assert_eq!(active(&mut p), "b1");
    });
}

/// The flag that lets the key scan: it moves only for a positive `tabindex`, and it stays.
#[test]
fn the_flag_follows_a_positive_tabindex() {
    big(|| {
        let mut p = page("<!doctype html><body><div id=a tabindex=0></div><div id=b tabindex=-1></div><div id=c tabindex=x></div><div id=d tabindex=' 0 '></div>", 50_000_000);
        let flag = |p: &mut Page| p.browser().unwrap().dom.doc.borrow().has_positive_tabindex();
        assert!(!flag(&mut p));
        js(&mut p, "a.tabindex = 0; b.setAttribute('tabindex', '-5'); c.setAttribute('tabindex', '0x1'); 1");
        assert!(!flag(&mut p));
        js(&mut p, "d.setAttribute('tabindex', ' +3 '); 1");
        assert!(flag(&mut p));
        js(&mut p, "d.removeAttribute('tabindex'); 1");
        assert!(flag(&mut p));
        let mut q = page("<!doctype html><body><div tabindex=1></div>", 50_000_000);
        assert!(flag(&mut q));
        let mut r = page("<!doctype html><body><div id=x></div>", 50_000_000);
        js(&mut r, "document.body.appendChild(document.createElement('p')).setAttribute('tabindex', '2'); 1");
        assert!(flag(&mut r));
        let mut t = page("<!doctype html><body><div id=x></div>", 50_000_000);
        js(&mut t, "var c = document.createElement('p'); c.setAttribute('tabindex', '2'); document.body.appendChild(c.cloneNode()); 1");
        assert!(flag(&mut t));
    });
}
