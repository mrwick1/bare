//! The first layout of a long page starts with the vertical bar. The page is the same as with the way that a short page takes: the full width first,
//! then the bar when the content needs it.

use crate::browser_layout_damage_tests::{js, layouts, page};
use crate::page::Page;

/// `n` paragraphs, and what the page says of its width, its height and its scroll range.
fn read(css: &str, n: usize, more: &str) -> (Page, String) {
    let list = "<p>some words</p>".repeat(n);
    let mut p = page(&format!("<!doctype html><style>body {{ margin: 0 }} {css}</style><div id=u>{list}</div>{more}"));
    let got = js(&mut p, "(function () { var d = document.documentElement; return [d.clientWidth, d.clientHeight, d.scrollWidth, d.scrollHeight, u.offsetWidth].join() })()");
    (p, got)
}

#[test]
fn a_long_page_is_laid_out_once() {
    let (mut p, long) = read("", 600, "");
    assert_eq!(layouts(&mut p), 1);
    // The page of 600 paragraphs is over the count of nodes for the guess, and this one is not: it has the same width.
    let (mut p, short) = read("", 200, "");
    assert_eq!(layouts(&mut p), 2);
    assert_eq!(long.split(',').next(), short.split(',').next());
    assert_ne!(long.split(',').next(), read("", 1, "").1.split(',').next(), "one paragraph needs no bar");
}

/// The nodes say "long", and the content needs no bar, or only at the smaller width: the answer is the one of the full width.
#[test]
fn a_page_with_many_nodes_that_fits_has_no_bar() {
    let full = read("", 1, "").1;
    let full = full.split(',').next().unwrap();
    for css in ["p { display: none }", "#u { height: 40px; overflow: auto }", "#u { position: fixed; inset: 0; overflow: auto }", "p { float: left; width: 1px; height: 1px; margin: 0; overflow: hidden }", "html { overflow: hidden }", "body { overflow: clip }"] {
        let (_, got) = read(css, 600, "");
        assert_eq!(got.split(',').next().unwrap(), full, "{css}: {got}");
    }
    // As high as the window at the full width, and higher with a bar.
    let (_, got) = read("p { display: none } #w { height: 100vh } @container (width < 1px) { }", 600, "<div id=w></div>");
    assert_eq!(got.split(',').next().unwrap(), full);
}

#[test]
fn a_wide_and_long_page_has_both_bars() {
    let (long, short) = (read("#u { width: 9000px }", 600, "").1, read("#u { width: 9000px }", 200, "").1);
    let two = |s: &str| s.split(',').take(3).map(String::from).collect::<Vec<_>>();
    assert_eq!(two(&long), two(&short));
}

/// The page gets short after its first layout: its bar goes.
#[test]
fn the_bar_goes_with_the_content() {
    let (mut p, long) = read("", 600, "");
    let short = js(&mut p, "[u.textContent = 'x', document.documentElement.clientWidth][1]");
    assert_ne!(long.split(',').next().unwrap(), short);
    assert_eq!(short, read("", 1, "").1.split(',').next().unwrap());
}
