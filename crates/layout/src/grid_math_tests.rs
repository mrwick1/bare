//! `calc()`, `min()`, `max()` and `clamp()` in track lists.

use crate::block::tests::rect;

/// The width of the first column, in a grid of 400px with a font of 10px.
fn first(columns: &str) -> f32 {
    let css = format!("body {{ margin: 0 }} #g {{ display: grid; width: 400px; font-size: 10px; grid-template-columns: {columns} }}");
    rect("<div id=g><div id=a></div><div id=b></div></div>", &css, "a").w
}

#[test]
fn a_calculation_is_the_size_of_a_track() {
    for (columns, width) in [
        ("calc(20px * 2) 1fr", 40.0),
        ("calc(1em + 5px) 1fr", 15.0),
        ("calc(25% + 1em) 1fr", 110.0),
        ("calc(100% / 4) 1fr", 100.0),
        ("max(2em, 30px) 1fr", 30.0),
        ("clamp(1em, 50%, 120px) 1fr", 120.0),
        ("minmax(calc(1em + 20px), max-content) 1fr", 30.0),
        // Not below 0.
        ("calc(1em - 30px) 1fr", 0.0),
    ] {
        assert_eq!(first(columns), width, "{columns}");
    }
}

#[test]
fn a_repeat_counts_a_calculation() {
    // Two tracks of 200px, and one of 400px when the least width does not fit.
    assert_eq!(first("repeat(auto-fill, minmax(min(100%, 150px), 1fr))"), 200.0);
    assert_eq!(first("repeat(auto-fill, minmax(min(100%, 900px), 1fr))"), 400.0);
    assert_eq!(first("repeat(calc(2 * 2), 1fr)"), 100.0);
}
