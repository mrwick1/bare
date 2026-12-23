//! Long chains of combinators: a failed search tells how far back the matcher goes (`Walk`). The answers must stay the ones of full backtracking.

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

#[test]
fn a_child_step_that_fails_tries_the_next_ancestor() {
    // The nearest `.b` has no `.a` parent; the outer `.b` has one.
    let html = "<div class=a><div class=b><div class=b><p id=t class=c></p></div></div></div>";
    assert_eq!(find(html, ".a > .b .c"), ["t"]);
    assert_eq!(find(html, ".x > .b .c"), Vec::<String>::new());
}

#[test]
fn a_sibling_step_that_fails_tries_the_next_ancestor() {
    // The `.c` in the first `.b` has no `.a` before it; the outer `.b` has a `.a` before it.
    let html = "<div><i class=a></i><div class=b><div class=b><p id=t class=c></p></div></div></div>";
    assert_eq!(find(html, ".a ~ .b .c"), ["t"]);
    assert_eq!(find(html, ".a + .b .c"), ["t"]);
    assert_eq!(find(html, ".x ~ .b .c"), Vec::<String>::new());
}

#[test]
fn a_later_sibling_step_tries_each_sibling() {
    let html = "<div><i class=a></i><i class=b></i><i class=d></i><i class=b></i><p id=t class=c></p></div>";
    assert_eq!(find(html, ".a ~ .b ~ .c"), ["t"]);
    assert_eq!(find(html, ".a + .b ~ .c"), ["t"]);
    assert_eq!(find(html, ".d + .b + .c"), ["t"]);
    assert_eq!(find(html, ".a + .b + .c"), Vec::<String>::new());
}

#[test]
fn a_child_step_under_a_sibling_step() {
    // `.a > .b ~ .c`: the `.b` before `.c` must have an `.a` parent. Here only the outer chain has one.
    let html = "<section class=a><i class=b></i><div><i class=b></i><p id=t class=c></p></div><p id=u class=c></p></section>";
    assert_eq!(find(html, ".a > .b ~ .c"), ["u"]);
    assert_eq!(find(html, ".a .b ~ .c"), ["t", "u"]);
}

#[test]
fn a_long_descendant_chain_matches() {
    let deep = format!("{}<span id=t></span>{}", "<div>".repeat(40), "</div>".repeat(40));
    assert_eq!(find(&deep, "div div div div div div div div span"), ["t"]);
    assert_eq!(find(&deep, "p div div div div div div div span"), Vec::<String>::new());
}
