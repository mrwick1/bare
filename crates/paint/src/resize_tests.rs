//! Pictures at another size, against the pixels of Chrome.
use crate::resize::{level, resize};

#[test]
fn a_picture_is_halved_while_it_stays_large_enough() {
    assert_eq!([level((100, 100), (50, 50)), level((100, 100), (51, 50)), level((101, 101), (51, 51)), level((100, 100), (25, 25)), level((100, 100), (300, 300))], [1, 0, 1, 2, 0]);
}

#[test]
fn half_is_the_average_and_the_color_goes_with_its_alpha() {
    assert_eq!(resize(&[0xffff_0000, 0], (2, 1), (1, 1)), [0x7f7f_0000]);
    assert_eq!(resize(&[0xff00_0000, 0xffff_ffff, 0xffff_ffff, 0xff00_0000], (2, 2), (1, 1)), [0xff7f_7f7f]);
}

#[test]
fn a_larger_picture_mixes_its_neighbors() {
    // The middle of the first pixel of four is 1/4 of a pixel left of the first middle: the edge pixel alone.
    assert_eq!(resize(&[0xff00_0000, 0xffff_ffff], (2, 1), (4, 1)), [0xff00_0000, 0xff3f_3f3f, 0xffbf_bfbf, 0xffff_ffff]);
}
