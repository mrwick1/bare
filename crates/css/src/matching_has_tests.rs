//! `:has()`: relative selectors with a space, `>`, `+` and `~` first, in a list, under `:not()`, and with the specificity of the most
//! specific argument.

use crate::matching::matches;
use crate::selector::parse_selector_list;
use bare_html::dom::Atom;
use bare_html::tree::parse;

fn find(html: &str, selector: &str) -> Vec<String> {
    let mut doc = parse(html);
    let list = parse_selector_list(selector, &mut doc).unwrap_or_else(|| panic!("{selector} did not parse"));
    let mut found = Vec::new();
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        let kids: Vec<_> = doc.children(id).collect();
        stack.extend(kids.into_iter().rev());
        if let Some(i) = doc.attr(id, Atom::ID)
            && list.iter().any(|s| matches(&doc, id, s))
        {
            found.push(i.to_string());
        }
    }
    found
}

const PAGE: &str = r#"<div id=a><p id=p1><b id=b1></b></p><i id=i1 data-tid=ic></i></div><div id=c><span id=s1 data-tid=ic>x</span></div><p id=p2></p><em id=e1></em>"#;

#[test]
fn relative_selectors() {
    assert_eq!(find(PAGE, "div:has(b)"), ["a"]);
    assert_eq!(find(PAGE, "div:has(> b)"), Vec::<String>::new());
    assert_eq!(find(PAGE, "div:has(> p > b)"), ["a"]);
    assert_eq!(find(PAGE, "div:has(p b)"), ["a"]);
    assert_eq!(find(PAGE, "p:has(+ i)"), ["p1"]);
    assert_eq!(find(PAGE, "div:has(~ em)"), ["a", "c"]);
    assert_eq!(find(PAGE, "div:has(+ p, b)"), ["a", "c"]);
    // The leftmost compound of the argument is below the element: `div` is not inside `#a`.
    assert_eq!(find(PAGE, "#a:has(div b)"), Vec::<String>::new());
}

#[test]
fn the_rule_that_teams_uses() {
    let sel = r#"div:has([data-tid="ic"]:empty):not(:has([data-tid="eh"]))"#;
    assert_eq!(find(PAGE, sel), ["a"]);
    assert_eq!(find(PAGE, r#"div:has([data-tid="ic"]:not(:empty))"#), ["c"]);
}

#[test]
fn specificity_is_the_most_specific_argument() {
    let mut doc = parse("<p>");
    let s = parse_selector_list("p:has(#x, .y)", &mut doc).unwrap();
    assert_eq!(s[0].specificity, 1 << 20 | 1);
}
