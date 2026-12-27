//! The advance of a color picture is the one of the picture, with no rounding to font units (Chrome 159).

use bare_layout::face_tables::FaceTables;

#[test]
fn the_advance_of_a_picture_is_exact() {
    // The font is not in the repository: a machine without it does not run this test.
    let Ok(bytes) = std::fs::read("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf") else { return };
    let f = FaceTables::new(bytes.into(), &[]).unwrap();
    // The pictures of Noto Color Emoji are 136 pixels wide for an em of 109.
    assert_eq!(f.shaped_width("\u{1f680}") as u32 * 109, f.upem() * 136);
}
