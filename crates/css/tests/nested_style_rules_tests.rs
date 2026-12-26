//! A style rule nested in a style rule (CSS nesting): the selector that it gets, and the style that it gives.
use bare_css::parser::{Rule, parse_stylesheet, parse_stylesheet_lazy};

/// The selector and the declarations of each rule, in page order.
fn show(rules: &[Rule<'_>], out: &mut Vec<String>) {
    for r in rules {
        let Rule::Style(s) = r else { continue };
        let d: Vec<_> = s.declarations().iter().map(|d| format!("{}:{}", d.name, d.value)).collect();
        out.push(format!("{}{{{}}}", s.prelude, d.join(";")));
        if let Some(n) = &s.nested {
            show(&n.rules, out);
        }
    }
}

fn flat(css: &str) -> String {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    show(&parse_stylesheet(css), &mut a);
    show(&parse_stylesheet_lazy(css), &mut b);
    assert_eq!(a, b);
    a.join(" ")
}

#[test]
fn the_ampersand_is_the_parent() {
    assert_eq!(flat(".a { &:hover { top: 0 } &.b { top: 1px } .c & { top: 2px } }"), ".a{} .a:hover{top:0} .a.b{top:1px} .c :is(.a){top:2px}");
    assert_eq!(flat(".a, #b { & > p { top: 0 } }"), ".a, #b{} :is(.a, #b) > p{top:0}");
    assert_eq!(flat(".a { &-b { top: 0 } }"), ".a{} :is(.a)-b{top:0}");
}

#[test]
fn a_selector_with_no_ampersand_is_inside_the_parent() {
    assert_eq!(flat(".a { .b, > p { top: 0 } h1 { top: 1px } }"), ".a{} .a .b,.a > p{top:0} .a h1{top:1px}");
}

#[test]
fn a_type_with_a_pseudo_class_is_a_rule_and_a_bad_declaration_is_not() {
    assert_eq!(flat(".a { a:hover { top: 0 } color:red; b c; left: 0 }"), ".a{} .a a:hover{top:0} .a{color:red;left:0}");
    assert_eq!(flat(".a { --x: { top: 0 }; left: 0 }"), ".a{--x:{ top: 0 };left:0}");
}

#[test]
fn the_length_of_a_nested_selector_has_a_limit() {
    let css = format!(".a {{ {} top: 0 {} }} .z {{ top: 0 }}", "& & {".repeat(30), "}".repeat(30));
    let out = flat(&css);
    assert!(out.len() < 200_000 && out.ends_with(".z{top:0}"));
}
