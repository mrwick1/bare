//! Where a line may break in a word. Chrome 159 gave the places: each text was in a box 1 px wide.
use crate::font::Face;
use crate::text::{Flow, Piece, Transform, WhiteSpace, pieces};
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

fn parts(text: &str, wrap: bool) -> String {
    let ws = WhiteSpace { collapse: true, newlines: false, wrap };
    pieces(text, ws, Transform::None, Face::Sans, &mut Flow::new())
        .map(|p| match p {
            Piece::Word { start, end, .. } => text[start as usize..end as usize].to_string(),
            Piece::Part { start, end, .. } => format!("{}|", &text[start as usize..end as usize]),
            _ => " ".to_string(),
        })
        .collect()
}

#[test]
fn a_line_breaks_where_chrome_breaks_it() {
    for want in [
        "memory-|efficient", "a-|-|b", "a-|1", "1-|2", "x -|y", "-|-|foo", "foo-|-|bar", "-1-|2", "a|\u{2014}|b", "a\u{2013}|b",
        "https://a.b/c/d", "a/b", "a?|b", "a!b", "a.b", "(a)|(b)", "a\u{2026}|b", "a-", "e-|mail.", "a\u{2010}|b", "a-|(b)", "a)-|b", "50%-60", "2020-|01-|02",
        "a\u{200b}|b", "x-|\u{e9}", "\u{e9}-|x", "\u{e9}-|\u{e9}", "a?|1", "@a-|b", "\"a\"-|\"b\"", "a -|b", "\u{4e2d}|\u{6587}|\u{5b57}", "foo(bar)", "$1", "a$b", "a\\b",
        "a\u{2019}b", "\u{201c}a\u{201d}\u{2014}\u{201c}b\u{201d}", "a-\u{2013}|b", "a!-|b", "word?|-|word", "ab-/cd", "a/-|b", "1/2", "caf\u{e9}s \u{43c}\u{438}\u{440}",
    ] {
        assert_eq!(parts(&want.replace('|', ""), true), want);
        assert_eq!(parts(&want.replace('|', ""), false), want.replace('|', ""), "nowrap");
    }
}

#[test]
fn a_line_breaks_between_two_nodes_and_in_the_smallest_width() {
    let mut doc = parse("<p style='width:60px'>memory-<b style='padding:0 4px'>efficient</b></p><p id=f style='float:left;width:min-content'>line-<i>height-</i>of</p><p style='width:60px'>super<wbr>calif</p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body, p { margin: 0; font: 13px monospace }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = crate::layout(&doc, &styles, (800.0, 600.0));
    let at = |text: &str| {
        let f = layout.fragments.iter().find(|f| matches!(doc.data(f.node), bare_html::dom::NodeData::Text(s) if doc.text(*s) == text)).unwrap();
        (f.rect.x, f.rect.y)
    };
    let line = at("efficient").1 - at("memory-").1;
    assert!(line > 10.0, "a new line: {line}");
    assert_eq!(at("efficient").0, 4.0, "the padding goes with it");
    assert!(at("line-").1 < at("height-").1 && at("height-").1 < at("of").1);
    assert!(at("super").1 < at("calif").1, "a `wbr`");
    let f = crate::block::tests::find(&doc, "f");
    let w = layout.fragments.iter().find(|x| x.node == f).unwrap().rect.w;
    assert!((w - 7.0 * 7.8).abs() < 0.1, "as wide as `height-`: {w}");
}
