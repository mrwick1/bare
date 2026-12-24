//! `translate` with `calc()` in a list of two or three parts, as Tailwind v4 writes it (`translate: calc(var(--spacing) * 5) 0`).
use crate::values::{parse_declaration, Length, Property, Side, Value};

fn translate(value: &str) -> Vec<(Property, Value)> {
    let mut out = Vec::new();
    parse_declaration("translate", value, false, &mut Side::default(), &mut out);
    out.into_iter().map(|d| (d.property, d.value)).collect()
}

#[test]
fn a_calc_part_in_a_list_is_good() {
    let x = translate("calc(4px*5)")[0];
    let zero = (Property::TranslateY, Value::Length(Length::Px(0.0)));
    for v in ["calc(4px*5) 0", "calc(4px * 5) 0", "calc( 4px * 5 )  0px", "calc(4px * 5) 0 0"] {
        assert_eq!(translate(v), vec![x, zero], "{v}");
    }
    let y = translate("calc(2px * 5)")[0].1;
    assert_eq!(translate("0 calc(2px * 5)"), vec![(Property::TranslateX, Value::Length(Length::Px(0.0))), (Property::TranslateY, y)]);
    let mixed = translate("calc(1px + 2%) calc(3px + 4%)");
    assert_eq!(mixed.len(), 2);
    assert!(matches!(mixed[0].1, Value::Length(Length::Calc(_))) && matches!(mixed[1].1, Value::Length(Length::Calc(_))), "{mixed:?}");
}

#[test]
fn a_bad_list_is_still_not_good() {
    for v in ["calc(4px*5) 0 0 0", "calc(4px*5) red", "rotate(4deg) 0"] {
        assert!(translate(v).is_empty(), "{v}");
    }
}
