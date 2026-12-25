//! `isolation: isolate` makes a stacking context: a child with a negative `z-index` paints over the backgrounds of the ancestors of the box.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

const W: u32 = 200;
const H: u32 = 100;

fn render(html: &str) -> bare_paint::canvas::Canvas<'static> {
    let mut doc = tree::parse(html);
    let viewport = (W as f32, H as f32);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    capture(&doc, &styles, &layout, W, H)
}

/// A grey wrapper, a box with `style` in it, and a blue child of the box with `z-index: -1`. The pixel in the middle of the box.
fn middle(style: &str) -> u32 {
    render(&format!(
        "<style>body {{ margin: 0 }} .w {{ background: #eee; padding: 4px }} .b {{ position: relative; height: 50px }} \
         .b > i {{ position: absolute; inset: 0; z-index: -1; background: #00f }}</style><div class=w><div class=b style='{style}'><i></i></div></div>"
    ))
    .pixel(100, 30)
}

#[test]
fn an_isolated_box_keeps_a_negative_child_over_the_ancestors() {
    const BLUE: u32 = 0xff00_00ff;
    assert_eq!(middle("z-index: 0"), BLUE, "a z-index makes a context");
    assert_eq!(middle("isolation: isolate"), BLUE, "isolation makes a context too");
    assert_ne!(middle(""), BLUE, "no context: the child goes behind the grey wrapper");
    assert_ne!(middle("isolation: auto"), BLUE, "auto makes no context");
    // A box that is not positioned makes a context with isolation too. Its child is relative here.
    let rel = |style: &str| {
        render(&format!(
            "<style>body {{ margin: 0 }} .w {{ background: #eee; padding: 4px }} i {{ display: block; position: relative; height: 50px; z-index: -1; background: #00f }}</style>\
             <div class=w><div style='{style}'><i></i></div></div>"
        ))
        .pixel(100, 30)
    };
    assert_eq!(rel("isolation: isolate"), BLUE);
    assert_ne!(rel(""), BLUE);
}
