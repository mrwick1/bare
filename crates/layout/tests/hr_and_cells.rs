//! `<hr>` with its attributes, and `min-width` and `max-width` on the cells of a table, as in Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_css::values::Property;
use bare_html::dom::{Document, NodeId};

fn all(doc: &Document, tag: &str) -> Vec<NodeId> {
    let (mut out, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(n) = stack.pop() {
        if doc.is_html(n, tag) {
            out.push(n);
        }
        let at = stack.len();
        stack.extend(doc.children(n));
        stack[at..].reverse();
    }
    out
}

fn rects(html: &str, tag: &str) -> Vec<[f32; 4]> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:10px'>{html}"));
    let mut rules = RuleSet::new((1280.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (1280.0, 600.0));
    layout.fragments.iter().filter(|f| doc.is_html(f.node, tag)).map(|f| [f.rect.x, f.rect.y, f.rect.w, f.rect.h]).collect()
}

#[test]
fn the_attributes_of_a_rule() {
    let r = rects("<hr><hr size=5><hr size=1><hr width=50%><hr width=100 align=right><hr width=100 align=left>", "hr");
    let shape: Vec<_> = r.iter().map(|r| (r[0], r[2], r[3])).collect();
    assert_eq!(shape, [(10.0, 1260.0, 2.0), (10.0, 1260.0, 5.0), (10.0, 1260.0, 1.0), (324.0, 632.0, 2.0), (1168.0, 102.0, 2.0), (10.0, 102.0, 2.0)]);
}

#[test]
fn a_rule_is_gray_and_goes_beside_a_float() {
    let r = rects("<div style='float:left;width:50px;height:40px'></div><hr>", "hr");
    assert_eq!((r[0][0], r[0][2]), (60.0, 1210.0));
    let mut doc = bare_html::tree::parse("<!doctype html><hr><hr color=red>");
    let mut rules = RuleSet::new((1280.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let first = styles.style(all(&doc, "hr")[0]).expect("a style");
    assert_eq!(first.color(Property::TextColor), bare_css::color::Color { r: 128, g: 128, b: 128, a: 255 });
}

#[test]
fn cells_keep_their_limits() {
    let r = rects("<table style='font:16px sans-serif'><tr><td style='max-width:30px'>wide words here<td style='min-width:100px;width:20px'>b<td style='min-width:20%;width:8px'></table>", "td");
    assert_eq!(r.iter().map(|r| r[2]).collect::<Vec<_>>(), [32.0, 102.0, 10.0]);
}
