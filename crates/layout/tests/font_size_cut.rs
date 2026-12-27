//! The size of the letters, from the widths of 1000 letters in Chrome 159.

use bare_layout::font::cut;

#[test]
fn a_size_is_cut_to_a_hundredth_and_then_to_the_grid() {
    // The size, and what Chrome has in 1/64 px.
    for (size, chrome) in [(16.0, 1024.0), (18.0, 1152.0), (18.72, 1197.0), (18.7236, 1198.0), (18.734_375, 1198.0), (18.75, 1200.0), (15.2, 972.0), (14.4, 921.0), (13.6, 870.0), (8.156_25, 521.0), (8.015_625, 512.0)] {
        assert_eq!(cut(size) * 64.0, chrome, "{size}");
    }
}
