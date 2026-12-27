//! The raster tiles of the page and of a surface.
use crate::canvas::IRect;
use crate::gradient::Nest;

#[test]
fn a_small_surface_is_one_tile() {
    let of = |w: i32, h: i32| Nest::surface(IRect { x0: 40, y0: 7, x1: 40 + w, y1: 7 + h });
    assert_eq!((of(208, 392).x, of(208, 392).y), (-40, -7));
    assert_eq!([254, 255, 391].map(|p| of(208, 392).tile(p)), [0; 3]);
    assert_eq!([510, 511, 1021].map(|p| of(200, 2000).tile(p)), [0, 510, 1020]);
    assert_eq!([254, 255, 509].map(|p| of(600, 600).tile(p)), [0, 254, 508]);
    assert_eq!([254, 255].map(|p| Nest::PAGE.tile(p)), [0, 254]);
}
