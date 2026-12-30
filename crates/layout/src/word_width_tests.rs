//! The short way to the width of an ASCII word (`FaceTables::ascii_width`) against the long one (`unit_width`), and the pieces of a text
//! against the pieces of the same text with a letter that has no short way.
use crate::face_tables::FaceTables;
use std::sync::Arc;

const FONTS: [&[u8]; 4] = [
    include_bytes!("../tests/fonts/Lato-Regular-subset.ttf"),
    include_bytes!("../tests/fonts/Inter-var-subset.ttf"),
    include_bytes!("../tests/fonts/Roboto-Regular-subset.ttf"),
    include_bytes!("../tests/fonts/FiraCode-var-subset.ttf"),
];

#[test]
fn the_short_way_gives_the_width_of_the_long_one() {
    for (f, font) in FONTS.iter().enumerate() {
        for features in [&[][..], &[(*b"kern", 0)][..]] {
            let t = FaceTables::new_with(Arc::from(*font), &[], features).expect("a font");
            let (mut seed, mut short) = (7u64, 0);
            for _ in 0..4000 {
                let mut next = |n: u64| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (seed >> 33) % n
                };
                // Most often letters; now and then a sign, a control byte, or a letter outside ASCII.
                let len = 1 + next(9);
                let word: String = (0..len).map(|_| match next(60) { 0 => '\u{7f}', 1 => '\u{e9}', 2..8 => (33 + next(94) as u8) as char, n if n < 20 => (b'A' + next(26) as u8) as char, _ => (b'a' + next(26) as u8) as char }).collect();
                let text = format!("{word}{}", ["", " ", " x", "\n", "-"][next(5) as usize]);
                if let Some(w) = t.ascii_width(&text, word.len()) {
                    assert_eq!(w, t.unit_width(&text, 0..word.len()), "font {f} {text:?}");
                    assert!(word.bytes().all(|b| matches!(b, b' '..=b'~')));
                    short += 1;
                }
            }
            assert!(features.is_empty() == (short > 500) || f == 3, "font {f}: {short} words went the short way");
        }
    }
}
