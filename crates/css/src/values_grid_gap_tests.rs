//! `grid-gap`, `grid-row-gap` and `grid-column-gap`: the legacy names of `gap`, `row-gap` and `column-gap`.
use crate::values::{parse_declaration, Declared, Side};

fn parse(name: &str, value: &str) -> Option<Vec<Declared>> {
    let mut out = Vec::new();
    parse_declaration(name, value, false, &mut Side::default(), &mut out).then_some(out)
}

#[test]
fn the_legacy_names_are_the_gap_properties() {
    for (old, new, value) in [("grid-gap", "gap", "1.25rem"), ("grid-gap", "gap", "10px 5%"), ("grid-row-gap", "row-gap", "12px"), ("grid-column-gap", "column-gap", "normal")] {
        assert!(parse(old, value).is_some(), "{old}: {value}");
        assert_eq!(parse(old, value), parse(new, value), "{old}: {value}");
    }
}

#[test]
fn a_bad_value_and_other_grid_names_are_not_good() {
    assert_eq!(parse("grid-gap", "red"), None);
    assert_eq!(parse("grid-flow-gap", "1px"), None);
}
