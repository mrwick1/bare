//! The width of a run of text goes up to the next 1/64 px, as in Chrome 159.
use bare_layout::font::lu_up;

#[test]
fn a_little_more_than_the_grid_counts() {
    // "989 points" of Hacker News, in Arial of 9.328125 px: 9,451 units of 1/2048 em.
    let w = 9451.0 * 9.328125 / 2048.0;
    assert_eq!(lu_up(w) * 64.0, 2756.0);
    assert_eq!(lu_up(100.25 + w) * 64.0, 6416.0 + 2756.0);
}

#[test]
fn the_error_of_a_sum_does_not_count() {
    for on in [43.046875f32, 134.203125, 1279.984375, 20000.5] {
        let above = f32::from_bits(on.to_bits() + 1);
        assert_eq!((lu_up(on), lu_up(above)), (on, on));
    }
}
