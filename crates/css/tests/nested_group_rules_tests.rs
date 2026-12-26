//! A conditional rule nested in a style rule (CSS nesting): `a { @media (x) { color: red } }` is `@media (x) { a { color: red } }`.
//! Tailwind 4 writes its breakpoint variants this way (`.lg\:hidden { @media (width >= 64rem) { display: none } }`).
use bare_css::parser::{AtBody, Rule, parse_stylesheet, parse_stylesheet_lazy};

/// The rules as text: `sel{name:value;}` and `@name prelude{...}`.
fn show(rules: &[Rule<'_>]) -> String {
    rules
        .iter()
        .map(|r| match r {
            Rule::Style(s) => {
                let d: String = s.declarations().iter().map(|d| format!("{}:{};", d.name, d.value)).collect();
                let own = format!("{}{{{d}}}", s.prelude);
                s.nested.as_ref().map_or(own.clone(), |n| format!("{own} {}", show(&n.rules)))
            }
            Rule::At(a) => match &a.body {
                AtBody::Rules(inner) => format!("@{} {}{{{}}}", a.name, a.prelude, show(inner)),
                _ => format!("@{} {};", a.name, a.prelude),
            },
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn both(css: &str) -> String {
    let eager = show(&parse_stylesheet(css));
    assert_eq!(eager, show(&parse_stylesheet_lazy(css)), "lazy and eager differ for {css}");
    eager
}

#[test]
fn a_media_rule_in_a_style_rule_applies_to_the_parent_selector() {
    assert_eq!(
        both(r".lg\:hidden { @media (width >= 64rem) { display: none; } }"),
        r".lg\:hidden{} @media (width >= 64rem){.lg\:hidden{display:none;}}"
    );
}

#[test]
fn the_declarations_around_the_nested_rule_stay_on_the_parent() {
    assert_eq!(
        both(".c { display: block; @media (min-width: 1024px) { display: none } color: red } .d { margin: 0 }"),
        ".c{display:block;} @media (min-width: 1024px){.c{display:none;}} .c{color:red;} .d{margin:0;}"
    );
}

#[test]
fn nested_conditions_nest_and_keep_the_parent_selector() {
    assert_eq!(
        both("@layer utilities { a, b { @supports (display: grid) { @media (hover) { color: red } } } }"),
        "@layer utilities{a, b{} @supports (display: grid){@media (hover){a, b{color:red;}}}}"
    );
}

#[test]
fn other_at_rules_in_a_style_rule_are_still_skipped() {
    assert_eq!(both(".x { @foo { color: red } color: blue }"), ".x{color:blue;}");
}

#[test]
fn a_nested_style_rule_and_the_media_rule_after_it_apply() {
    assert_eq!(
        both(".e { &:hover { color: red } @media (width >= 64rem) { display: none } margin: 0 }"),
        ".e{} .e:hover{color:red;} @media (width >= 64rem){.e{display:none;}} .e{margin:0;}"
    );
}
