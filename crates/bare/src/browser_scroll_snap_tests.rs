//! Tests of `browser_scroll_snap`: where a scroll ends, and the frames of a smooth one.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str, body: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>body{{margin:0}}{css}</style></head><body>{body}</body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

const LIST: &str = "<div id=c><p id=p0></p><p id=p1></p><p id=p2></p><p id=p3></p></div>";
/// Four boxes of 100 px in a view of 100 px, along x.
const ROW: &str = "#c{display:flex;width:100px;height:50px;overflow:auto;scrollbar-width:none;scroll-snap-type:x mandatory}p{flex:none;margin:0;width:100px;height:50px;scroll-snap-align:start}";

fn to(b: &mut Browser, call: &str) -> String {
    js(b, &format!("var c = document.getElementById('c'); {call}; c.scrollLeft + ',' + c.scrollTop"))
}

#[test]
fn a_mandatory_container_ends_at_a_box() {
    let mut b = page(ROW, LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 130"), "100,0");
    assert_eq!(to(&mut b, "c.scrollTo(260, 0)"), "300,0");
    // A step has a direction: it does not go back to where it was.
    assert_eq!(to(&mut b, "c.scrollBy(-20, 0)"), "200,0");
    assert_eq!(to(&mut b, "c.scrollTo({left: 0})"), "0,0");
}

#[test]
fn a_near_container_snaps_only_near_a_box() {
    let mut b = page(&ROW.replace("mandatory", "proximity"), LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 120"), "100,0");
    assert_eq!(to(&mut b, "c.scrollLeft = 150"), "150,0");
}

#[test]
fn center_end_and_padding_move_the_places() {
    let mut b = page(&format!("{ROW}#c{{width:200px}}p{{scroll-snap-align:center}}"), LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 40"), "50,0");
    let mut b = page(&format!("{ROW}#c{{width:200px}}p{{scroll-snap-align:end}}"), LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 120"), "100,0");
    let mut b = page(&format!("{ROW}#c{{width:150px;scroll-padding-left:10%}}p{{scroll-margin-left:5px}}"), LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 120"), "80,0");
    // With the padding a box is larger than the view: its far edge is a place too.
    let mut b = page(&format!("{ROW}#c{{scroll-padding:10%}}"), LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 120"), "110,0");
    assert_eq!(to(&mut b, "c.scrollLeft = 80"), "90,0");
}

#[test]
fn a_box_with_stop_always_is_not_passed() {
    let mut b = page(&format!("{ROW}#p1{{scroll-snap-stop:always}}"), LIST);
    assert_eq!(to(&mut b, "c.scrollBy(300, 0)"), "100,0");
    assert_eq!(to(&mut b, "c.scrollBy(300, 0)"), "300,0");
}

#[test]
fn a_box_larger_than_the_view_scrolls_freely() {
    let mut b = page(&format!("{ROW}#p1{{width:400px}}"), LIST);
    assert_eq!(to(&mut b, "c.scrollLeft = 230"), "230,0");
}

#[test]
fn a_box_of_an_inner_container_does_not_count() {
    let mut b = page(&format!("{ROW}#i{{overflow:auto;flex:none;width:350px;height:50px}}#i p{{width:30px}}"), "<div id=c><div id=i><p></p><p></p></div><p></p></div>");
    assert_eq!(to(&mut b, "c.scrollLeft = 40"), "350,0");
}

#[test]
fn scroll_into_view_reads_the_margin_and_the_padding() {
    let mut b = page("html{scroll-padding-top:60px}div{height:1000px}#t{scroll-margin-top:15px;height:10px}", "<div></div><p id=t></p><div></div><div></div>");
    let top = js(&mut b, "document.getElementById('t').scrollIntoView(); document.getElementById('t').getBoundingClientRect().top");
    assert_eq!(top, "75");
}

#[test]
fn the_page_snaps_too() {
    let mut b = page("html{scroll-snap-type:y mandatory}section{height:100vh;scroll-snap-align:start}", "<section></section><section></section><section></section>");
    assert_eq!(js(&mut b, "scrollTo(0, innerHeight * 0.7); scrollY === innerHeight"), "true");
}

#[test]
fn a_smooth_scroll_moves_over_time_only_in_a_window() {
    let css = "#c{height:100px;overflow:auto;scroll-behavior:smooth}p{margin:0;height:400px}";
    let mut b = page(css, LIST);
    assert_eq!(to(&mut b, "c.scrollTop = 900"), "0,900", "no window: at once");
    let mut b = page(css, LIST);
    b.motion_step(true);
    assert_eq!(to(&mut b, "c.scrollTop = 900"), "0,0");
    let mut last = 0.0;
    while b.motion_step(true) {
        let now: f64 = js(&mut b, "c.scrollTop").parse().unwrap();
        assert!(now >= last, "{now} after {last}");
        last = now;
        b.advance_time(16.0, 100).unwrap();
        assert!(b.now() < 3000.0, "it never ends");
    }
    assert_eq!(last, 900.0);
    assert_eq!(to(&mut b, "c.scrollTo({top: 0, behavior: 'instant'})"), "0,0");
}
