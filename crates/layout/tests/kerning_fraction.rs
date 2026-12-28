//! Chrome rounds the advance of a letter to a whole font unit, and keeps the fraction of the kerning of a variable font.

use bare_layout::face_tables::FaceTables;

fn inter(coords: &[([u8; 4], f32)]) -> FaceTables {
    let bytes = std::fs::read(format!("{}/tests/fonts/Inter-var-subset.ttf", env!("CARGO_MANIFEST_DIR"))).unwrap();
    FaceTables::new(bytes.into(), coords).unwrap()
}

#[test]
fn the_kerning_of_a_moved_font_has_a_fraction_and_the_advances_do_not() {
    let f = inter(&[(*b"wght", 650.0), (*b"opsz", 18.0)]);
    assert_eq!(f.upem(), 2048 * 32);
    for c in "AVToysgeh".chars() {
        assert_eq!(f.shaped_width(&c.to_string()) % 32, 0, "{c}");
    }
    let pairs = ["AV", "To", "Te", "ys", "sh", "ge", "AT", "Yo"];
    assert!(pairs.iter().any(|p| f.shaped_width(p) % 32 != 0));
    for p in pairs {
        assert_eq!(f.table_width(p).unwrap_or(f.shaped_width(p)), f.shaped_width(p), "{p}");
    }
}

#[test]
fn a_font_at_its_default_place_counts_in_its_own_units() {
    assert_eq!(inter(&[]).upem(), 2048);
}
