//! The values of `anchor-name`, `position-anchor`, `field-sizing`, `initial-letter`, and `anchor()` in the insets.

use crate::values::{Side, parse_declaration};

fn count(name: &str, value: &str) -> usize {
    let mut out = Vec::new();
    if parse_declaration(name, value, false, &mut Side::default(), &mut out) { out.len() } else { 0 }
}

#[test]
fn the_new_properties_take_their_grammar_only() {
    for (name, good, bad) in [
        ("anchor-name", &["none", "--a", "--a, --b"][..], &["a", "--a --b", "none, --a"][..]),
        ("position-anchor", &["auto", "--a"], &["a", "--a, --b"]),
        ("field-sizing", &["fixed", "content"], &["auto", "content fixed"]),
        ("initial-letter", &["normal", "2", "2.5", "3 1", "3 drop", "3 raise"], &["0", "0.5", "3 0", "3 1.5", "2px", "drop"]),
        ("-webkit-initial-letter", &["2"], &["0"]),
    ] {
        for v in good {
            assert_eq!(count(name, v), 1, "{name}: {v}");
        }
        for v in bad {
            assert_eq!(count(name, v), 0, "{name}: {v}");
        }
    }
}

#[test]
fn anchor_is_a_value_of_the_insets_only() {
    for v in ["anchor(right)", "anchor(--a right)", "anchor(--a 50%)", "anchor(--a left, 10px)", "calc(anchor(--a left) + 8px)"] {
        assert_eq!(count("left", v), 1, "{v}");
        assert_eq!(count("width", v), 0, "{v}");
    }
    assert_eq!(count("inset", "anchor(--a bottom) auto auto 5px"), 4);
    for v in ["anchor()", "anchor(--a)", "anchor(--a middle)", "anchor(--a left"] {
        assert!(count("left", v) == 0 || v == "anchor(--a left", "{v}");
    }
}
