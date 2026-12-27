//! `calc()` and its family in the values that are lists: shadows, dashes and origins.

use crate::grid::{Dash, Grid, Origin, Shadow};
use crate::parser::parse_declarations;
use crate::values::{Length, Side, parse_declaration};

fn read(css: &str) -> Option<Grid> {
    let (mut side, mut out) = (Side::default(), Vec::new());
    for d in parse_declarations(css) {
        parse_declaration(&d.name, d.value, false, &mut side, &mut out);
    }
    let mut grid = side.grids.pop()?;
    // `em` is 10px and `vw` is 8px here.
    grid.map_lengths(&mut |l| match l {
        Length::Calc(i) => crate::calc::compute_declared(i, &|l| [l.to_px(10.0, 16.0, (800.0, 600.0, 0.0, 0.0, 0.5, 0.5, 1.2)), l.pct()]),
        l => l,
    });
    Some(grid)
}

fn shadow(css: &str) -> Option<[Length; 4]> {
    match read(&format!("box-shadow: {css}"))? {
        Grid::Shadows(l) => l.first().map(|&Shadow { x, y, blur, spread, .. }| [x, y, blur, spread]),
        _ => None,
    }
}

#[test]
fn a_shadow_with_mixed_units() {
    let px = Length::Px;
    assert_eq!(shadow("0 0 0 calc(1em + 1vw) red"), Some([px(0.0), px(0.0), px(0.0), px(18.0)]));
    assert_eq!(shadow("calc(1em - 1vw) min(1em, 1vw) max(3px, 1vw) clamp(1px, 2vw, 1em)"), Some([px(2.0), px(8.0), px(8.0), px(10.0)]));
    // A blur below 0 is 0, and a percent is not good.
    assert_eq!(shadow("1px 1px calc(1vw - 1em)"), Some([px(1.0), px(1.0), px(0.0), px(0.0)]));
    assert_eq!(shadow("1px 1px calc(1px + 1%)"), None);
}

#[test]
fn an_origin_and_a_dash() {
    let Some(Grid::Origin(Origin([Length::Calc(x), y, _]))) = read("transform-origin: calc(1em + 50%) calc(2 * 1vw)") else { panic!() };
    assert_eq!((crate::calc::listed_at(x, 200.0), y), (110.0, Length::Vw(2.0)));
    assert_eq!(crate::calc::listed_text(x), "calc(50% + 10px)");
    assert_eq!(read("stroke-dasharray: calc(1em + 1vw) 2px"), Some(Grid::Dash(Dash(vec![Length::Px(18.0), Length::Px(2.0)]))));
}
