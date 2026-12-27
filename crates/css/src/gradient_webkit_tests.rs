//! `-webkit-linear-gradient()`: the side is where the line starts, and the angle goes from the right, against the clock.

use crate::gradient::{Form, Gradient};
use crate::grid::Grid;
use crate::values::{Side, Value, parse_declaration};

fn read(value: &str) -> Option<Gradient> {
    let (mut side, mut out) = (Side::default(), Vec::new());
    parse_declaration("background-image", value, false, &mut side, &mut out);
    match out.first()?.value {
        Value::Grid(i) => match &side.grids[i as usize] {
            Grid::Gradient(g) => Some((**g).clone()),
            other => panic!("{other:?}"),
        },
        _ => None,
    }
}

#[test]
fn the_direction_of_the_old_form() {
    let form = |dir: &str| read(&format!("-webkit-linear-gradient({dir}red, blue)")).unwrap().form;
    assert_eq!(form(""), Form::Linear(180.0));
    assert_eq!(form("top, "), Form::Linear(180.0));
    assert_eq!(form("left, "), Form::Linear(90.0));
    assert_eq!(form("315deg, "), Form::Linear(-225.0));
    assert_eq!(form("0, "), Form::Linear(90.0));
    assert_eq!(form("top left, "), Form::Corner { right: true, bottom: true });
    assert!(read("-webkit-repeating-linear-gradient(top, red, blue 9px)").unwrap().repeating);
    assert_eq!(read("-webkit-linear-gradient(to top, red, blue)"), None);
}
