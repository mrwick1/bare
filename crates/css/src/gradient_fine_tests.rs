//! The colors of the stops before their rounding to bytes, as Chrome 159 mixes them.

use crate::parser::parse_declarations;
use crate::values::{Side, parse_declaration};

/// The first stop of a gradient from `color` to red: red, green, blue and alpha of 0 to 1. `None` when the bytes are exact.
fn first(color: &str) -> Option<[f32; 4]> {
    let (mut side, mut out) = (Side::default(), Vec::new());
    for d in parse_declarations(&format!("background-image: linear-gradient({color}, red)")) {
        parse_declaration(&d.name, d.value, false, &mut side, &mut out);
    }
    match &side.grids[..] {
        [crate::grid::Grid::Gradient(g)] => g.stops[0].fine,
        g => panic!("{color}: {g:?}"),
    }
}

fn near(color: &str, want: [f32; 4]) {
    let got = first(color).unwrap_or_else(|| panic!("{color} has bytes"));
    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4), "{color}: {got:?}");
}

#[test]
fn a_function_keeps_its_fractions() {
    near("rgb(10.5 0 0)", [10.5 / 255.0, 0.0, 0.0, 1.0]);
    near("hsl(210 50% 33%)", [0.165, 0.33, 0.495, 1.0]);
    near("color(srgb 0.1234 0.5 1)", [0.1234, 0.5, 1.0, 1.0]);
}

#[test]
fn the_alpha_is_a_byte_only_with_commas() {
    near("rgb(10.5, 0, 0, 0.33)", [10.5 / 255.0, 0.0, 0.0, 84.0 / 255.0]);
    near("rgb(10.5 0 0 / 0.33)", [10.5 / 255.0, 0.0, 0.0, 0.33]);
    near("hsl(0 0% 0% / 0.33)", [0.0, 0.0, 0.0, 0.33]);
    near("rgb(from black r g b / 0.33)", [0.0, 0.0, 0.0, 0.33]);
}

#[test]
fn whole_bytes_need_no_fractions() {
    for color in ["#123456", "teal", "rgb(1, 2, 3)", "rgb(0, 0, 0, 0.33)", "currentcolor"] {
        assert_eq!(first(color), None, "{color}");
    }
}
