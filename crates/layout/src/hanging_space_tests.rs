//! The space at the end of a line that does not wrap. The widths are what Chrome 159 gives (2026-12-27).

use crate::block::tests::rect;

#[test]
fn a_collapsed_space_at_the_end_of_a_nowrap_line_has_no_width() {
    let css = "div { float:left } i { display:inline-block; width:30px; height:30px }";
    for (style, wide) in [("nowrap", 30.0), ("normal", 30.0)] {
        for html in ["<div id=x><i></i> </div>", "<div id=x><i></i>\n<b> </b></div>", "<div id=x><b><i></i> </b></div>"] {
            assert_eq!(rect(html, &format!("{css} div {{ white-space:{style} }}"), "x").w, wide, "{style} {html}");
        }
    }
    let inner = rect("<div id=x><i></i> <i></i> </div>", &format!("{css} div {{ white-space:nowrap }}"), "x").w;
    assert!(inner > 60.0, "the space between them stays: {inner}");
    // The items of a flex line have the same widths, with fractions in the letters too.
    let flex = "a { white-space:nowrap; font-size:20px } i { display:inline-block; width:30px; height:30px }";
    for html in ["<div style='display:flex'><a id=x><i></i> </a></div>", "<div style='display:flex'><a id=x> <i></i> <span> </span></a></div>"] {
        let r = rect(html, flex, "x");
        assert_eq!(r.w, 30.0, "{html}");
        assert!(r.h < 50.0, "one line: {html} {}", r.h);
    }
    let kept = rect("<div id=x><i></i> </div>", &format!("{css} div {{ white-space:pre }}"), "x").w;
    assert!(kept > 30.0, "`pre` keeps it: {kept}");
}
