//! The limit on the steps of the font analysis (`face_analysis.rs`).

use crate::face_analysis::{MAX_WORK, analyse};

#[test]
fn a_font_that_needs_too_many_steps_has_no_table_path() {
    let face = ttf_parser::Face::parse(include_bytes!("../tests/fonts/Inter-var-subset.ttf"), 0).unwrap();
    assert!(analyse(&face, 2, MAX_WORK).dropped_letters <= 2);
    let cut = analyse(&face, 2, 1000);
    assert_eq!(cut.dropped_letters, usize::MAX);
    assert!(cut.space_kern, "not known, so the spaces are measured");
}
