//! A read after an edit that moves a box lays out only the changed part (`Dom::layout_shared`, `bare_layout::layout_kept`). Each test compares what
//! the page reads with what a new layout gives.

use crate::browser_layout_damage_tests::{BODY, CSS, KINDS, LIB, bitmap, edit, fresh, js, layouts, page, rng, same};
use crate::page::Page;

/// How many fragments the last layout copied from the one before it. `None`: it kept nothing.
pub(crate) fn reused(p: &mut Page) -> Option<usize> {
    let b = p.browser().unwrap();
    let shared = b.dom.geometry.shared.borrow();
    shared.as_ref()?.lay.layout.kept.as_ref().map(|k| k.reused())
}

pub(crate) fn rows(n: usize, css: &str) -> Page {
    let list: String = (0..n).map(|i| format!("<div class=r id=r{i}>row {i} <span>text</span></div>")).collect();
    page(&format!("<!doctype html><style>body {{ margin: 0 }} {css}</style><div id=u>{list}</div>"))
}

const READ: &str = "[].map.call(document.querySelectorAll('*'), function (e) { var r = e.getBoundingClientRect(); return [e.id, r.x, r.y, r.width, r.height].join() }).join(' ')";

/// Make the edits one by one, with a read after each. Each read must be what a new layout of the same page gives.
pub(crate) fn steps(mut make: impl FnMut() -> Page, edits: &[&str]) -> Page {
    let (mut kept, mut twin) = (make(), make());
    js(&mut kept, READ);
    for e in edits {
        js(&mut kept, &format!("(function () {{ {e} }})()"));
        js(&mut twin, &format!("(function () {{ {e} }})()"));
        fresh(&mut twin);
        assert_eq!(js(&mut kept, READ), js(&mut twin, READ), "after {e}");
    }
    kept
}

#[test]
fn a_read_after_a_text_edit_uses_the_rest_of_the_last_layout() {
    let mut p = steps(|| rows(200, ""), &["r7.firstChild.nodeValue = 'one'", "r7.firstChild.nodeValue = 'two '.repeat(60)", "r9.style.height = '50px'", "r3.remove()"]);
    let n = reused(&mut p).expect("the layout keeps its results");
    assert!(n > 500, "only {n} fragments come from the last layout");
}

/// A page that never changes keeps no second copy of its fragments.
#[test]
fn a_page_that_is_read_once_keeps_nothing() {
    let mut p = rows(50, "");
    js(&mut p, READ);
    assert_eq!(reused(&mut p), None);
}

#[test]
fn many_edits_before_one_read_make_one_layout() {
    let mut p = steps(|| rows(100, ""), &["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"]);
    let before = layouts(&mut p);
    js(&mut p, "(function () { for (var i = 0; i < 40; i++) { document.getElementById('r' + i).style.width = i + 'px'; getComputedStyle(r1).color } })()");
    js(&mut p, "u.offsetHeight");
    assert_eq!(layouts(&mut p) - before, 1);
    let got = js(&mut p, READ);
    fresh(&mut p);
    assert_eq!(got, js(&mut p, READ));
}

/// More changes than the log holds: the whole page is laid out again.
#[test]
fn more_edits_than_the_log_holds() {
    let mut p = steps(|| rows(60, ""), &["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"]);
    js(&mut p, "(function () { for (var i = 0; i < 5000; i++) { r5.firstChild.nodeValue = 'word '.repeat(i % 90); if (i % 500 == 0) getComputedStyle(r1).color } })()");
    let got = js(&mut p, READ);
    fresh(&mut p);
    assert_eq!(got, js(&mut p, READ));
}

/// Changes that move a box outside the changed one and its ancestors.
#[test]
fn a_change_that_reaches_a_box_far_from_it() {
    let warm = ["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"];
    for (css, edits) in [
        // The numbers of the rows after it get wider.
        ("#u { counter-reset: n } .r::before { counter-increment: n; content: counter(n) }", &["r0.style.counterReset = 'n 100000'", "r2.style.counterIncrement = 'n 9999'"][..]),
        (".r::before { content: open-quote } .r.x::before { content: none }", &["r0.className = 'r x'", "r0.className = 'r'"]),
        (".r::before { content: attr(data-x); display: block }", &["r5.dataset.x = 'word '.repeat(90)", "r5.dataset.x = ''"]),
        // The first letter and the first line go to the next row.
        ("#u::first-letter { font-size: 60px }", &["r0.remove()", "r1.textContent = ''", "r2.style.display = 'none'"]),
        ("#u::first-line { font-size: 60px }", &["r0.remove()", "r1.textContent = ''", "r2.style.display = 'none'"]),
        (".r { display: list-item; list-style: decimal inside }", &["r0.remove()", "u.insertBefore(document.createElement('div'), r1).className = 'r'", "r4.setAttribute('value', '100000')"]),
        // A float hangs out of its row, and margins go through an empty one.
        ("#fl { float: left; width: 90px; height: 70px }", &["r2.innerHTML = '<div id=fl></div>x'", "fl.style.height = '10px'", "fl.remove()"]),
        (".r { margin: 10px 0 }", &["r2.textContent = ''", "r2.style.marginBottom = '40px'", "r3.style.marginTop = '-30px'"]),
        // The containing block of an absolute box comes and goes.
        ("#r3 span { position: absolute; right: 0; bottom: 0 }", &["u.style.position = 'relative'", "r9.style.height = '90px'", "u.style.position = ''", "r3.style.position = 'relative'"]),
        ("html, body, #u { height: 100% } .r { height: 5% }", &["u.style.height = '900px'", "u.style.height = 'auto'"]),
        ("body { overflow: auto }", &["u.style.width = '3000px'", "u.style.width = ''", "[].slice.call(u.children, 5).forEach(function (e) { e.remove() })"]),
    ] {
        let all: Vec<&str> = warm.iter().chain(edits).copied().collect();
        steps(|| rows(40, css), &all);
    }
}

/// The edit names one element, and a rule moves the box of another one.
#[test]
fn a_rule_moves_a_box_that_the_edit_does_not_name() {
    let warm = ["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"];
    for (css, edits) in [
        (".x + .r { height: 50px }", &["r3.className = 'r x'", "r3.className = 'r'"][..]),
        (".x ~ .r span { display: block; height: 60px }", &["r3.className = 'r x'", "r3.className = 'r'"]),
        ("#u.x { font-size: 40px } #u.x #r9 span { padding: 20px; display: block }", &["u.className = 'x'", "u.className = ''"]),
        (".r:has(.y) { width: 90px }", &["r3.lastChild.className = 'y'", "r3.lastChild.className = ''"]),
    ] {
        let all: Vec<&str> = warm.iter().chain(edits).copied().collect();
        steps(|| rows(40, css), &all);
    }
}

/// A picture that arrives gives a list marker its size, and nothing names the item. An edit of another item must not hide it.
#[test]
fn a_list_picture_that_arrives_with_another_edit() {
    let mut p = rows(20, ".r { display: list-item; list-style: url(kept.png) inside }");
    js(&mut p, READ);
    for t in ["a", "b"] {
        js(&mut p, &format!("r1.firstChild.nodeValue = '{t}'"));
        js(&mut p, READ);
    }
    assert!(reused(&mut p).is_some_and(|n| n > 0));
    p.browser().unwrap().document().borrow_mut().set_css_image(bare_css::urls::intern("kept.png"), bitmap(40, 30));
    js(&mut p, "r1.firstChild.nodeValue = 'c'");
    let got = js(&mut p, READ);
    fresh(&mut p);
    assert_eq!(got, js(&mut p, READ));
}

/// A slot takes other nodes, and a shadow tree changes: the boxes are in the flat tree.
#[test]
fn a_change_in_a_shadow_tree() {
    let make = || {
        let mut p = page("<!doctype html><div id=u><div id=h><p id=a slot=x>light a</p><p id=b>light b</p></div><div id=o>after</div><div id=o2>more <b>text</b></div></div>");
        js(&mut p, "h.attachShadow({ mode: 'open' }).innerHTML = '<div><slot name=x></slot></div><p id=in>in</p><slot></slot>'");
        p
    };
    steps(make, &["o.textContent = 'x'", "o.textContent = 'y'", "h.shadowRoot.getElementById('in').textContent = 'word '.repeat(80)", "a.slot = ''", "b.slot = 'x'", "b.textContent = 'word '.repeat(90)", "a.remove()"]);
}

/// The page of the random test without its counters, which turn the kept results off.
fn random(seed: u64, count: usize) -> (usize, usize) {
    let make = || {
        let css = CSS.replace("counter(n) '. '", "'1. '");
        let mut p = page(&format!("<!doctype html><style>{css}</style>{BODY}"));
        p.browser().unwrap().run_script(LIB).expect("lib");
        js(&mut p, "S()");
        p
    };
    let (mut kept, mut twin, mut next) = (make(), make(), rng(seed));
    let mut hits = 0;
    for step in 0..count {
        // Every second edit is one that moves a box in place: a class, a style, a text, a new node.
        let op = if step % 2 == 0 { [2, 4, 7, 8, 7, 9][next(6) as usize] } else { (step as u64 / 2 + seed) % KINDS };
        let (i, k) = (next(1000), next(1000));
        fresh(&mut twin);
        edit(&mut kept, op, i, k);
        edit(&mut twin, op, i, k);
        if !same(&mut kept, &mut twin, &format!("seed {seed} step {step}: E({op}, {i}, {k})")) {
            return (step, hits);
        }
        // The size reads of `S` share one layout.
        hits += usize::from(reused(&mut kept).is_some_and(|n| n > 0));
    }
    (count, hits)
}

#[test]
fn random_edits_that_move_boxes() {
    let (_, hits) = random(3, 40);
    assert!(hits >= 5, "only {hits} layouts used a kept result: the test does not reach the path that it is for");
}

/// The same for the seeds that `KEPT_SEEDS` gives, from `KEPT_FROM`, to run by hand.
#[test]
fn random_edits_that_move_boxes_for_many_seeds() {
    let var = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let Some(seeds) = var("KEPT_SEEDS") else { return };
    let from = var("KEPT_FROM").unwrap_or(100);
    let (mut steps, mut hits) = (0, 0);
    for seed in from..from + seeds {
        let (s, h) = random(seed, 60);
        (steps, hits) = (steps + s, hits + h);
    }
    println!("{seeds} seeds from {from}: {steps} edits, {hits} layouts with kept results");
}
