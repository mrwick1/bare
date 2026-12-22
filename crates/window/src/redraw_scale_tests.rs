//! The buffer size of a window on a HiDPI output (`redraw::device_size`).

use crate::redraw::{MAX_SIDE, device_size};

#[test]
fn scale_one_keeps_the_logical_size() {
    assert_eq!(device_size((1280, 800), 120), (1280, 800));
}

#[test]
fn scale_two_doubles_each_side() {
    assert_eq!(device_size((1280, 800), 240), (2560, 1600));
}

#[test]
fn a_fractional_scale_rounds_half_away_from_zero() {
    // wp_fractional_scale_v1: the buffer is the logical size times scale / 120, rounded half away from zero.
    assert_eq!(device_size((1280, 720), 180), (1920, 1080));
    assert_eq!(device_size((101, 3), 150), (126, 4));
}

#[test]
fn a_side_stays_inside_the_limits() {
    assert_eq!(device_size((1, 1), 60), (1, 1));
    assert_eq!(device_size((8000, 10), 360), (MAX_SIDE, 30));
}
