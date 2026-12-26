//! `revert-layer`: the declarations of its layer go, and the next one in the cascade wins (CSS Cascade 5, 7.3.2).

use super::*;
use bare_html::tree::parse;

fn get(body: &str, css: &str, p: Property) -> Value {
    let mut doc = parse(body);
    let mut rules = RuleSet::new((1000.0, 500.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, css, Origin::Author);
    let st = rules.compute(&doc);
    let mut found = None;
    walk(&doc, false, |n| {
        if doc.attr(n, Atom::ID) == Some("p") {
            found = Some(n);
        }
    });
    let style = st.style(found.unwrap()).expect("#p has a style");
    if p.is_picture() { style.picture(p) } else { style.get(p) }
}

const P: &str = "<p id=p class='a b'>x</p>";

fn color(css: &str) -> Value {
    get(P, css, Property::TextColor)
}

fn rgb(r: u8, g: u8, b: u8) -> Value {
    Value::Color(Color { r, g, b, a: 255 })
}

const RED: (u8, u8, u8) = (255, 0, 0);
fn red() -> Value {
    rgb(RED.0, RED.1, RED.2)
}

/// The login page of LinkedIn (#1427).
#[test]
fn an_earlier_layer_shows_an_element_that_this_layer_hides() {
    let css = "@layer atoms, over; @layer atoms { .a { display: grid } } @layer over { .a { display: none } @media (width >= 576px) { .b { display: revert-layer } } }";
    assert_eq!(get(P, css, Property::Display), Value::Keyword(Keyword::Grid));
}

#[test]
fn it_goes_back_to_the_layer_before() {
    // The rules of the same layer go too, whatever their specificity and order.
    assert_eq!(color("@layer a { p { color: red } } @layer b { p { color: blue } .a { color: revert-layer } }"), red());
    // Two layers in a row.
    assert_eq!(color("@layer a { p { color: red } } @layer b { p { color: revert-layer } } @layer c { p { color: revert-layer } }"), red());
    // No layer goes back to the last layer, and a sub-layer is a layer of its own.
    assert_eq!(color("@layer a { p { color: red } } p { color: blue } .a { color: revert-layer }"), red());
    assert_eq!(color("@layer a { @layer x { p { color: red } } p { color: revert-layer } }"), red());
    // A declaration that loses does nothing.
    assert_eq!(color("@layer a { p { color: revert-layer } } p { color: red }"), red());
}

#[test]
fn with_no_author_rule_left_the_browser_sheet_or_the_default_wins() {
    assert_eq!(get(P, "@layer a { p { display: none } .a { display: revert-layer } }", Property::Display), Value::Keyword(Keyword::Block));
    assert_eq!(get("<div style='color: red'><p id=p>x</p></div>", "p { color: revert-layer }", Property::TextColor), red());
    assert_eq!(get(P, "p { width: revert-layer }", Property::Width), Value::Keyword(Keyword::Auto));
}

#[test]
fn a_var_can_give_it() {
    let css = "@layer a { p { color: red } } @layer b { p { color: var(--none, revert-layer) } }";
    assert_eq!(color(css), red());
    let css = "@layer a { p { --c: red; color: var(--c) } } @layer b { p { color: revert-layer } }";
    assert_eq!(color(css), red());
}

#[test]
fn the_style_attribute_goes_back_to_the_rules() {
    assert_eq!(get("<p id=p style='color: blue; color: revert-layer'>x</p>", "p { color: red }", Property::TextColor), red());
}

#[test]
fn important_removes_the_normal_rules_of_its_layer_too() {
    assert_eq!(color("@layer a { p { color: red } } @layer b { p { color: blue } .a { color: revert-layer !important } }"), red());
    assert_eq!(color("@layer a { p { color: revert-layer !important } } @layer b { p { color: red !important } }"), red());
}

#[test]
fn shorthands_logical_sides_and_picture_properties() {
    let px = |x| Value::Length(Length::Px(x));
    let css = "@layer a { p { margin: 3px } } @layer b { p { margin: 9px } .a { margin: revert-layer } }";
    assert_eq!(get(P, css, Property::MarginLeft), px(3.0));
    let css = "p { direction: rtl } @layer a { p { padding-inline-end: 3px } } @layer b { p { padding-inline-end: 9px } .a { padding-inline-end: revert-layer } }";
    assert_eq!(get(P, css, Property::PaddingLeft), px(3.0));
    let css = "@layer a { p { grid-template-columns: 7px } } @layer b { p { grid-template-columns: none } .a { grid-template-columns: revert-layer } }";
    assert!(matches!(get(P, css, Property::GridTemplateColumns), Value::Grid(_)));
    let picture = *Property::ALL.iter().find(|p| p.name() == "background-repeat").unwrap();
    assert!(picture.is_picture());
    let css = "@layer a { p { background-repeat: no-repeat } } @layer b { p { background-repeat: repeat-x } .a { background-repeat: revert-layer } }";
    assert_eq!(get(P, css, picture), get(P, "p { background-repeat: no-repeat }", picture));
}
