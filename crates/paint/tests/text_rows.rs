//! The row of a text at a part of a pixel. Chrome rounds the place of the box around the text (or of the line) and keeps the text at its distance
//! from it. The steps here are those of Chrome 159 on a page with the same boxes.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The first row where `is` holds for the blue part of a pixel, with the page `top` pixels down.
fn row(top: f32, html: &str, is: impl Fn(u32) -> bool) -> u32 {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;font:16px/23.2px sans-serif'><div style='position:absolute;top:{top}px'>{html}</div>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    (0..60).find(|&y| (0..60).any(|x| is(c.pixel(x, y) & 255))).expect("ink")
}

fn steps() -> impl Iterator<Item = f32> {
    (0..64).map(|i| i as f32 / 64.0)
}

#[test]
fn a_raised_text_moves_with_the_box_that_draws_its_background() {
    let tag = "<span style='vertical-align:middle;font-size:10.56px;background:#fff0a0'>HHH</span>";
    let gaps: Vec<u32> = steps().map(|t| row(t, tag, |b| b < 90) - row(t, tag, |b| b < 200)).collect();
    assert!(gaps.iter().all(|g| *g == gaps[0]), "{gaps:?}");
}

#[test]
fn a_text_next_to_a_raised_box_moves_with_the_line() {
    // The empty inline-block makes the line higher by a part of a pixel. The text goes one row down with the line, at a half.
    let line = "HHH<span style='display:inline-block;height:30.3px;vertical-align:3.4px'></span>";
    let rows: Vec<u32> = steps().map(|t| row(t, line, |b| b < 120)).collect();
    let first = rows[0];
    assert!(rows.iter().enumerate().all(|(i, r)| *r == first + u32::from(i >= 32)), "{rows:?}");
}

/// `layout_kept` takes the lines of a block that did not change from the last layout.
#[test]
fn the_lines_of_a_kept_block_stay() {
    let mut doc = bare_html::tree::parse("<!doctype html><p>x<sup>2</sup> y</p><div>z</div>");
    let mut rules = RuleSet::new((200.0, 200.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let first = bare_layout::layout_kept(&doc, &styles, (200.0, 200.0), u64::MAX, None, None);
    assert!(!first.lines.is_empty());
    let clean = vec![false; doc.len()];
    let next = bare_layout::layout_kept(&doc, &styles, (200.0, 200.0), u64::MAX, first.kept, Some(&clean));
    assert_eq!(first.lines, next.lines);
}
