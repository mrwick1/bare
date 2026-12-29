//! A `:has()` in the arguments of another is an error, as in Chrome: the rule is dropped, and it does not make each change restyle the page.

use crate::has_names_tests::partial;
use crate::selector::parse_selector_list;
use bare_html::tree::parse;

#[test]
fn a_has_in_a_has_is_an_error() {
    let mut doc = parse("<p>");
    for bad in ["div:has(p:has(b))", "div:has(> p:has(b))", "div:has(p, i:has(b))", "div:has(:not(p:has(b)))", "a, div:has(p:has(b))", "[role]:has(:has(b))"] {
        assert!(parse_selector_list(bad, &mut doc).is_none(), "{bad}");
    }
    for good in ["div:has(p):has(b)", "div:not(:has(p)):has(b)", "div:is(:has(p), :has(b))", "div:has(p) > a:has(b)", "div:has(p), a:has(b)"] {
        assert!(parse_selector_list(good, &mut doc).is_some(), "{good}");
    }
}

/// The style sheet of a video player on cnn.com has such a rule. A frame of an animation then restyled the page.
#[test]
fn a_rule_with_a_has_in_a_has_does_not_restyle_the_page_for_each_change() {
    let css = "body:has(.y) p { color: red } body:has([role=x]:has(.z)) p { color: blue }";
    assert!(partial(css, |d, t| d.set_image(t, None)));
    assert!(partial(css, |d, t| d.set_attr(t, "style", "top: 1px")));
}
