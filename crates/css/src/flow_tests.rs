use crate::cascade::{Origin, RuleSet, UA_CSS};
use crate::flow::Flow;
use crate::values::{Length, Property, Value};
use Property::*;

fn px(css: &str, p: Property) -> f32 {
    let mut doc = bare_html::tree::parse("<p>x</p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, css, Origin::Author);
    let styles = rules.compute(&doc);
    let mut n = doc.root();
    while let Some(c) = doc.children(n).last() && styles.style(c).is_some() {
        n = c;
    }
    match styles.style(n).unwrap().get(p) {
        Value::Length(Length::Px(x)) => x,
        v => panic!("{v:?}"),
    }
}

#[test]
fn logical_names_follow_the_flow() {
    let css = |mode: &str| format!("p {{ writing-mode: {mode}; margin-block-start: 1px; margin-inline-start: 2px; margin-block-end: 3px; margin-inline-end: 4px; inline-size: 50px; border-start-start-radius: 9px }}");
    for (mode, sides, corner) in [
        ("horizontal-tb", [1.0, 4.0, 3.0, 2.0], BorderTopLeftRadius),
        ("vertical-rl", [2.0, 1.0, 4.0, 3.0], BorderTopRightRadius),
        ("vertical-lr", [2.0, 3.0, 4.0, 1.0], BorderTopLeftRadius),
        ("sideways-lr", [4.0, 3.0, 2.0, 1.0], BorderBottomLeftRadius),
        ("vertical-rl; direction: rtl", [4.0, 1.0, 2.0, 3.0], BorderBottomRightRadius),
    ] {
        let css = css(mode);
        assert_eq!([MarginTop, MarginRight, MarginBottom, MarginLeft].map(|p| px(&css, p)), sides, "{mode}");
        assert_eq!(px(&css, corner), 9.0, "{mode}");
        assert_eq!(px(&css, if mode == "horizontal-tb" { Width } else { Height }), 50.0, "{mode}");
    }
    // A physical name stays, and the margins of the browser are logical.
    let css = "p { writing-mode: vertical-rl; padding-left: 5px; margin-left: var(--x); --x: 6px }";
    assert_eq!([PaddingLeft, MarginLeft, MarginRight, MarginTop].map(|p| px(css, p)), [5.0, 6.0, 16.0, 0.0]);
}

#[test]
fn back_undoes_page() {
    for f in [Flow::Rl, Flow::Lr, Flow::Up, Flow::RlBack, Flow::LrBack, Flow::UpBack] {
        for p in [MarginTop, PaddingRight, Left, Width, MaxHeight, OverflowX, BorderTopRightRadius, BorderBottomLeftRadius, TextColor] {
            assert_eq!(f.back(f.page(p)), p, "{f:?} {p:?}");
        }
    }
}
