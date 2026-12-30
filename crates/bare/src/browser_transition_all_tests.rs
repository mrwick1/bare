//! `transition: all`: only the properties that changed start a transition, also the second half of a `transform` and a value with a `calc()`.

use crate::browser::*;
use crate::eng_new::Peek;

#[test]
fn all_starts_what_changed() {
    let page = "<!doctype html><style>div { position: relative; left: 0; width: 100px; transition: all .1s } #c { transition: opacity 2s, all .1s }</style><div id=a></div><div id=b></div><div id=c></div>";
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    let mut step = |src: &str| {
        b.run_script(src).expect("no limit");
        b.advance_time(200.0, 1000).expect("no limit");
        let v = b.run_script("var s = log.sort().join(' '); log.length = 0; s").expect("no limit");
        b.it.display(v)
    };
    step("var log = [], $ = i => document.getElementById(i); for (const i of 'abc') $(i).addEventListener('transitionrun', e => log.push(i + ':' + e.propertyName)); document.body.offsetWidth");
    assert_eq!(step("$('a').style.opacity = .5; $('b').style.transform = 'translateY(9px)'"), "a:opacity b:transform");
    assert_eq!(step("$('a').style.transform = 'translate(3px, 4px)'; $('b').style.left = '7px'"), "a:transform b:left");
    assert_eq!(step("$('a').style.marginTop = '3px'; $('b').style.width = 'calc(50% + 1px)'; $('c').style.opacity = 0"), "a:margin-top b:width c:opacity");
    // Nothing that shows changed.
    assert_eq!(step("$('a').title = 'x'; $('b').style.cursor = 'pointer'; $('c').className = 'n'"), "");
    // It goes on from a running one, and a stop of it is seen.
    assert_eq!(step("$('a').style.opacity = 1; $('c').style.opacity = 1; $('c').style.left = '1px'"), "a:opacity c:left c:opacity");
}

#[test]
fn a_move_down_starts_a_transition_of_transform() {
    let page = "<!doctype html><style>div { transition: transform .1s } #b { transition: all .1s }</style><div id=a></div><div id=b></div>";
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    let mut step = |src: &str| {
        b.run_script(src).expect("no limit");
        b.advance_time(50.0, 1000).expect("no limit");
        let v = b.run_script("var s = log.sort().join(' ') + ' ' + half('a') + half('b'); log.length = 0; s").expect("no limit");
        b.it.display(v)
    };
    step("var log = [], $ = i => document.getElementById(i), half = i => { var y = +getComputedStyle($(i)).transform.split(',')[5].slice(0, -1); return y > 0 && y < 9 ? 'y' : 'n' };
        for (const i of 'ab') { $(i).style.transform = 'translateY(1px)'; for (const t of ['run', 'cancel']) $(i).addEventListener('transition' + t, e => log.push(i + t)) } document.body.offsetWidth");
    // The first move ends.
    step("");
    step("");
    assert_eq!(step("log.length = 0; for (const i of 'ab') $(i).style.transform = 'translateY(9px)'"), "arun brun yy");
    // Back while it runs.
    assert_eq!(step("for (const i of 'ab') $(i).style.transform = 'translateY(1px)'"), "acancel arun bcancel brun yy");
}

/// Many transitions that end at one time: one style of the page for all, and the last values show.
#[test]
fn transitions_that_end_together_style_the_page_once() {
    let page = format!("<!doctype html><style>i {{ transition: all .1s; opacity: 1 }} .a {{ opacity: 0; margin-left: 5px }}</style>{}", "<i>x</i>".repeat(200));
    let mut b = Browser::new(bare_html::tree::parse(&page), Default::default(), Default::default(), Default::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b.run_script("var all = [...document.querySelectorAll('i')], n = 0, seen = ''; all[0].offsetWidth; addEventListener('transitionend', e => { n++; if (n === 1 || n === 400) seen += getComputedStyle(all[199]).opacity + getComputedStyle(all[199]).marginLeft + ' ' }); all.forEach(e => e.className = 'a')").expect("no limit");
    let before = b.computed_stats().restyles;
    b.advance_time(150.0, 100_000).expect("no limit");
    let v = b.run_script("n + ' ' + seen").expect("no limit");
    assert_eq!(b.it.display(v), "400 05px 05px ");
    let ran = b.computed_stats().restyles - before;
    assert!(ran < 40, "{ran} restyles");
}
