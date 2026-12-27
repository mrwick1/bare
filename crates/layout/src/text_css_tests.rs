//! The text properties of the Baseline set: case, small capitals, indent, justify, balance, tabs, markers, `::first-letter`, `::first-line`.

use crate::block::tests::{dump, rect, run};
use crate::fragment::{Fragment, Kind};
use bare_html::dom::NodeData;

/// The text fragments: the text, x, y and width.
fn texts(html: &str, css: &str) -> Vec<(String, f32, f32, f32)> {
    let (doc, layout) = run(html, css);
    layout.fragments.iter().filter_map(|f| match (f.kind, doc.data(f.node)) {
        (Kind::Text { start, end }, NodeData::Text(span)) => Some((doc.text(*span)[start as usize..end as usize].trim_end().to_string(), f.rect.x, f.rect.y, f.rect.w)),
        _ => None,
    }).collect()
}

fn marker(html: &str, css: &str) -> Fragment {
    *run(html, css).1.fragments.iter().find(|f| matches!(f.kind, Kind::Marker { .. })).expect("a marker")
}

const SANS: &str = "body { font: 16px/20px sans-serif }";

#[test]
fn text_transform_is_measured_in_the_letters_that_are_shown() {
    let css = |t: &str| format!("{SANS} #a {{ display: inline-block; text-transform: {t} }}");
    let w = |text: &str, t: &str| rect(&format!("<div><span id=a>{text}</span></div>"), &css(t), "a").w;
    assert_eq!(w("illicit mail", "uppercase"), w("ILLICIT MAIL", "none"));
    assert_eq!(w("WIDE Words", "lowercase"), w("wide words", "none"));
    assert_eq!(w("in it", "capitalize"), w("In It", "none"));
    assert!(w("illicit", "uppercase") > w("illicit", "none"));
}

#[test]
fn small_capitals_are_seven_tenths_of_the_size() {
    let css = "body { font: 20px/20px monospace } #a { display: inline-block; font-variant-caps: small-caps }";
    // One capital of 12 px and two small ones of 8.4 px.
    assert!((rect("<div><span id=a>Abc</span></div>", css, "a").w - 28.8).abs() < 0.1);
}

#[test]
fn indent_moves_the_first_line_only() {
    let css = "body { margin: 0; font: 10px/10px monospace } p { margin: 0; width: 50px; text-indent: 12px }";
    let t = texts("<p>aaaa bbbb cccc</p>", css);
    assert_eq!(t.iter().map(|t| t.1).collect::<Vec<_>>(), [12.0, 0.0, 0.0], "{t:?}");
    let t = texts("<p style='text-indent: 12px hanging'>aaaa bbbb cccc</p>", css);
    assert_eq!(t.iter().map(|t| t.1).collect::<Vec<_>>(), [0.0, 12.0, 12.0], "{t:?}");
}

#[test]
fn justify_fills_all_lines_but_the_last() {
    let css = "body { margin: 0; font: 10px/10px monospace } p { margin: 0; width: 70px; text-align: justify }";
    // `aa bb cc` is 48 px and `dd` does not fit: two gaps share the 22 px that are left.
    let t = texts("<p>aa bb cc dddd ee</p>", css);
    let at: Vec<(String, f32)> = t.iter().map(|t| (t.0.clone(), (t.1 * 10.0).round() / 10.0)).collect();
    assert_eq!(at, [("aa".into(), 0.0), ("bb".into(), 29.0), ("cc".into(), 58.0), ("dddd ee".into(), 0.0)]);
    let t = texts("<p style='text-align-last: right'>aa bb cc dddd ee</p>", css);
    assert_eq!((t[3].1 * 10.0).round() / 10.0, 28.0);
}

#[test]
fn balance_makes_the_lines_even_and_keeps_their_number() {
    let css = "body { margin: 0; font: 10px/10px monospace } p { margin: 0; width: 120px }";
    let html = |s: &str| format!("<p style='text-wrap: {s}'>aaaa bbbb cccc dddd ee</p>");
    let (plain, even) = (texts(&html("wrap"), css), texts(&html("balance"), css));
    assert_eq!(plain.len(), 2);
    assert_eq!(even.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["aaaa bbbb", "cccc dddd ee"]);
}

#[test]
fn a_tab_goes_to_the_stop_that_tab_size_gives() {
    let css = "pre { margin: 0; font: 10px/10px monospace; tab-size: 4; display: inline-block }";
    let w = |html: &str| (rect(html, css, "a").w * 10.0).round() / 10.0;
    assert_eq!((w("<pre id=a>a\tb</pre>"), w("<pre id=a style='tab-size: 50px'>a\tb</pre>")), (30.0, 56.0));
}

#[test]
fn markers_have_their_style_their_place_and_their_text() {
    let css = "body { margin: 0; font: 10px/10px monospace } ol { margin: 0; padding: 0 0 0 50px }";
    let out = marker("<ol start=4 style='list-style: upper-roman'><li>x</li></ol>", css);
    // `IV. ` is four letters of 6 px, at the left of the content.
    assert_eq!((out.rect.x, out.rect.w), (26.0, 24.0));
    let inside = marker("<ol style='list-style: inside'><li>x</li></ol>", css);
    // A disc starts 1 px before the content, as in Chrome.
    assert_eq!(inside.rect.x, 49.0);
    assert_eq!(texts("<ol style='list-style: inside'><li>x</li></ol>", css)[0].1, 65.0);
    let big = marker("<ol><li>x</li></ol>", &format!("{css} li::marker {{ font-size: 20px; content: '* ' }}"));
    assert_eq!(big.rect.w, 24.0);
    assert!(!dump("<ol><li>x</li></ol>", &format!("{css} li::marker {{ content: none }}")).contains("marker"));
}

#[test]
fn counters_number_the_boxes_in_tree_order() {
    let css = "body { counter-reset: s } h2 { counter-increment: s; counter-reset: t } h2::before { content: counter(s) '. ' }
        h3 { counter-increment: t } h3::before { content: counter(s) '.' counter(t, lower-alpha) ' ' }";
    let t: Vec<String> = texts("<h2>A</h2><h3>B</h3><h3>C</h3><h2>D</h2><h3>E</h3>", css).into_iter().map(|t| t.0).collect();
    assert_eq!(t, ["1.", "A", "1.a", "B", "1.b", "C", "2.", "D", "2.a", "E"]);
    let css = "ol { counter-reset: i; list-style: none } li { counter-increment: i } li::before { content: counters(i, '.') ' ' }";
    let t: Vec<String> = texts("<ol><li>a<ol><li>b</li><li>c</li></ol></li><li>d</li></ol>", css).into_iter().map(|t| t.0).collect();
    assert_eq!(t, ["1", "a", "1.1", "b", "1.2", "c", "2", "d"]);
}

#[test]
fn quotes_nest() {
    let t: Vec<String> = texts("<q>a<q>b</q></q>", "q::before { content: open-quote } q::after { content: close-quote } q { quotes: '<' '>' '(' ')' }").into_iter().map(|t| t.0).collect();
    assert_eq!(t, ["<", "a", "(", "b", ")", ">"]);
}

#[test]
fn the_first_letter_and_the_first_line_have_their_size() {
    let css = "body { margin: 0; font: 10px/10px monospace } p { margin: 0; width: 60px }";
    let t = texts("<p>\u{201c}Abc def ghi</p>", &format!("{css} p::first-letter {{ font-size: 20px }}"));
    // The mark before the letter goes with it: two letters of 12 px.
    assert_eq!((t[0].0.as_str(), t[0].3), ("\u{201c}A", 24.0), "{t:?}");
    assert_eq!((t[1].0.as_str(), t[1].1), ("bc def", 24.0), "{t:?}");
    // As a float: the lines go around it.
    let t = texts("<p>Abc def ghi</p>", &format!("{css} p::first-letter {{ font-size: 20px; line-height: 20px; float: left }}"));
    assert_eq!((t[0].0.as_str(), t[1].1, t[2].1), ("A", 12.0, 12.0), "{t:?}");
    let t = texts("<p>aa bb cc dd</p>", &format!("{css} p::first-line {{ font-size: 20px }}"));
    assert_eq!(t.iter().map(|t| (t.0.as_str(), (t.3 * 10.0).round() / 10.0)).collect::<Vec<_>>(), [("aa bb", 60.0), ("cc dd", 30.0)]);
}
