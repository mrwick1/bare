//! CSS Syntax 3: the end of the input closes every open block. Chrome's `querySelectorAll('a[href*="x"')` therefore matches like
//! `a[href*="x"]`. Pages rely on it (OFS-134).

use crate::selector::{Mode, parse_selector_list, parse_selector_list_in};
use bare_html::dom::Document;

fn same(open: &str, closed: &str) {
    let mut doc = Document::new();
    let a = parse_selector_list(open, &mut doc).unwrap_or_else(|| panic!("{open} did not parse"));
    let b = parse_selector_list(closed, &mut doc).unwrap();
    assert_eq!(format!("{a:?}"), format!("{b:?}"), "{open}");
}

#[test]
fn a_script_selector_closes_open_blocks_at_the_end() {
    same(r#"a[href*="signup.html""#, r#"a[href*="signup.html"]"#);
    same("a[href", "a[href]");
    same(r#"[data-x="a"#, r#"[data-x="a"]"#);
    same("a:not(.x", "a:not(.x)");
    same("a:not([b", "a:not([b])");
    same(":is(a, b", ":is(a, b)");
    same("li:nth-child(2n+1", "li:nth-child(2n+1)");
}

#[test]
fn a_stray_close_is_still_an_error() {
    for text in ["a[href]]", "a)", "a[href)", "a:not(.x]"] {
        assert!(parse_selector_list(text, &mut Document::new()).is_none(), "{text}");
    }
}

#[test]
fn a_style_sheet_prelude_is_not_closed() {
    for text in ["a[href", "[a", ":not(a", ":nth-child(2n+1"] {
        assert!(parse_selector_list_in(text, &mut Document::new(), Mode::Document).is_none(), "{text}");
    }
}
