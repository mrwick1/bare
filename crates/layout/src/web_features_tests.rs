//! The features and the variation axes that a style sets on a web face. The widths are what Chrome 159 gave for the same text with the fonts of
//! `tests/fonts` (`getBoundingClientRect` of an `inline-block`, 2026-12-27).

use crate::block::tests::{find, run_in};
use crate::web;
use bare_css::cascade::{Origin, RuleSet};
use bare_css::font_set::{FontSet, State};
use std::rc::Rc;
use std::sync::Arc;

const FACES: &str = "@font-face{font-family:Lato;src:url(l.ttf)}@font-face{font-family:InterV;src:url(i.ttf);font-weight:100 900}";

/// (style, text, width)
const CASES: &[(&str, &str, f32)] = &[
    ("font:16px InterV;font-feature-settings:\"tnum\"", "1,111.17", 70.797),
    ("font:16px InterV;font-variant-numeric:tabular-nums", "1,111.17", 70.797),
    ("font:16px InterV;font-feature-settings:\"cv11\",\"ss01\" 1", "apalia 1234", 87.203),
    ("font:20px Lato;font-feature-settings:\"liga\" off", "fi fl office", 83.656),
    ("font:20px Lato;font-variant-ligatures:no-common-ligatures", "fi fl office", 83.656),
    ("font:20px Lato;letter-spacing:1px;font-feature-settings:\"liga\"", "fi fl office", 90.281),
    ("font:20px Lato;letter-spacing:1px;font-variant-ligatures:common-ligatures", "fi fl office", 95.656),
    ("font:20px Lato;font-kerning:none", "AVATAR Wilfred To", 178.172),
    ("font:20px Lato;font-feature-settings:\"kern\" 0", "AVATAR Wilfred To", 178.172),
    ("font:20px Lato;font-feature-settings:\"kern\",\"liga\" 1", "AVATAR office", 127.453),
    ("font:20px Lato;font-feature-settings:\"zzzz\"", "AVATAR office", 127.453),
    ("font:20px InterV;font-variation-settings:\"wght\" 800", "Hamburgefonstiv", 171.141),
    ("font:900 20px InterV;font-variation-settings:\"wght\" 300,\"opsz\" 32", "Hamburgefonstiv", 146.109),
    ("font:32px InterV;font-optical-sizing:none", "Hamburgefonstiv", 260.188),
    ("font:16px InterV;font-variant-numeric:diagonal-fractions tabular-nums", "1/2 11", 38.438),
];

#[test]
fn features_and_axes_give_the_widths_of_chrome() {
    let mut doc = bare_html::tree::parse("<p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, FACES, Origin::Author);
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(&include_bytes!("../tests/fonts/Lato-Regular-subset.ttf")[..])));
    set.set_state(1, State::Loaded(Arc::from(&include_bytes!("../tests/fonts/Inter-var-subset.ttf")[..])));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let mut bad = Vec::new();
    for &(style, text, want) in CASES {
        let (doc, layout) = run_in(&format!("<span id=x style='display:inline-block;white-space:nowrap;{style}'>{text}</span>"), FACES, "");
        let x = find(&doc, "x");
        let w = layout.fragments.iter().find(|f| f.node == x).expect("a fragment").rect.w;
        if (w - want).abs() > 0.1 {
            bad.push(format!("{style}: {w}, Chrome {want}"));
        }
    }
    web::install(None);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
