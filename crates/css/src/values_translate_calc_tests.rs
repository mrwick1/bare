//! `translate` with `calc()` in a list of two or three parts, as Tailwind v4 writes it (`translate: calc(var(--spacing) * 5) 0`).
use crate::grid::Grid;
use crate::rare::Atom;
use crate::values::{Length, Property, Side, Value, parse_declaration};

/// The parts of the value, or nothing for a value that is not good.
fn translate(value: &str) -> Vec<Atom> {
    let (mut out, mut side) = (Vec::new(), Side::default());
    parse_declaration("translate", value, false, &mut side, &mut out);
    match out[..] {
        [] => Vec::new(),
        [d] => {
            assert_eq!(d.property, Property::Translate);
            match d.value {
                Value::Grid(i) => match &side.grids[i as usize] {
                    Grid::Rare(r) => r.0.clone(),
                    g => panic!("{g:?}"),
                },
                Value::Length(Length::Calc(i)) => vec![Atom::Calc(vec![side.calcs[i as usize]])],
                Value::Length(l) => vec![Atom::Len(l)],
                v => panic!("{v:?}"),
            }
        }
        _ => panic!("{out:?}"),
    }
}

#[test]
fn a_calc_part_in_a_list_is_good() {
    let px = |x: f32| Atom::Len(Length::Px(x));
    assert_eq!(translate("calc(4px*5)"), [px(20.0)]);
    for v in ["calc(4px*5) 0", "calc(4px * 5) 0", "calc( 4px * 5 )  0px", "calc(4px * 5) 0 0"] {
        let l = translate(v);
        assert_eq!((l[0].px(0.0), l[1].px(0.0)), (Some(20.0), Some(0.0)), "{v}");
    }
    assert_eq!(translate("0 calc(2px * 5)")[1].px(0.0), Some(10.0));
    let mixed = translate("calc(1px + 2%) calc(3px + 4%)");
    assert_eq!((mixed[0].px(100.0), mixed[1].px(100.0)), (Some(3.0), Some(7.0)));
}

#[test]
fn a_bad_list_is_still_not_good() {
    for v in ["calc(4px*5) 0 0 0", "calc(4px*5) red", "rotate(4deg) 0"] {
        assert!(translate(v).is_empty(), "{v}");
    }
}
