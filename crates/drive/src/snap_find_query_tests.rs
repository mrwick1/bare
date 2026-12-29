//! A find by a phrase reads the text of the page a fixed number of times, not once for each control, and its answer says for each control
//! what it said when each was read alone.

use crate::locate::{Locator, READS};
use crate::snap::{ANY_CONTROL, Refs, find};
use bare::page::Page;
use std::time::{Duration, Instant};

fn page(html: &str) -> Page {
    let url: String = html.bytes().map(|b| format!("%{b:02x}")).collect();
    let mut p = Page::open(&format!("data:text/html;charset=utf-8,{url}"), (300, 200)).expect("a page");
    let end = Instant::now() + Duration::from_secs(20);
    while p.loading() || !p.browser().is_some_and(|b| b.loaded()) {
        assert!(Instant::now() < end, "the page did not load");
        p.tick();
    }
    p
}

fn ask(p: &mut Page, query: &str) -> String {
    let found = find(p, &mut Refs::default(), &Locator::Css(ANY_CONTROL.into()), None, None, 6_000, Some((query, [1.0, 2.0, 3.0])));
    found.unwrap_or_else(|_| panic!("the find fails")).0
}

/// The elements that a find reads the text of, on a page with `n` cards that hold two controls each.
fn reads(open: &str, close: &str, n: usize) -> usize {
    let cards: String = (0..n).map(|i| format!("{open}<a href=/{i}>Order {i}</a> <span>for {i}</span> <button>Edit</button>{close}")).collect();
    let mut p = page(&format!("<!doctype html><main><h1>Orders</h1>{cards}</main>"));
    READS.with(|r| r.set(0));
    let out = ask(&mut p, "open order 7");
    assert!(out.starts_with(&format!("{} match(es) for controls, showing top 5", 2 * n)), "{out}");
    assert!(out.contains("link \"Order 7\""), "{out}");
    READS.with(|r| r.get())
}

#[test]
fn a_find_by_a_phrase_does_not_read_the_page_for_each_control() {
    for (open, close) in [("<div>", "</div>"), ("<li>", "</li>"), ("<section><h2>Card</h2>", "</section>"), ("<table><tr><td>", "</table>")] {
        let (small, big) = (reads(open, close, 20), reads(open, close, 200));
        assert!(big < small * 12, "{open}: {small} elements for 20 cards, {big} for 200");
    }
}

#[test]
fn controls_with_the_same_ancestors_keep_their_own_place_and_context() {
    let mut p = page(
        "<!doctype html><nav aria-label=Site><a href=/a>Save</a></nav><main>Body\
         <form aria-label=Address><button title='Keep it'>Save</button></form>\
         <ul><li>Red <button>Save</button><button>Drop</button></li><li>Blue <button>Save</button></li></ul></main>",
    );
    let out = ask(&mut p, "save blue");
    assert!(out.contains("button \"Save\" (context=\"Blue Save\")"), "{out}");
    assert!(out.contains("button \"Save\" (context=\"Red Save Drop\")"), "{out}");
    assert!(out.contains("context=\"Keep it\"") || out.contains("context=\"Keep it | Save\""), "{out}");
    let between = out.lines().find(|l| l.starts_with("ambiguous between"));
    if let Some(l) = between {
        assert!(l.contains("in listitem \"Blue Save\""), "{l}");
    }
    let first = out.lines().nth(1).unwrap();
    assert!(first.contains("Blue Save"), "{out}");
}
