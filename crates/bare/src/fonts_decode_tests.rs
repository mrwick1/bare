//! Decode and check of font files (`fonts::decode`): the three kinds of file, and files that are not good. None of them may panic.
use crate::fonts::{decode, supported, MAX_FILE};

const TTF: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.ttf");
const WOFF: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.woff");
const WOFF2: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.woff2");

fn glyphs(font: &[u8]) -> (u16, Option<ttf_parser::GlyphId>) {
    let f = ttf_parser::Face::parse(font, 0).expect("a font");
    (f.number_of_glyphs(), f.glyph_index('a'))
}

#[test]
fn ttf_woff_and_woff2_give_the_same_font() {
    let want = glyphs(TTF);
    assert!(want.1.is_some());
    for (name, raw) in [("ttf", TTF), ("woff", WOFF), ("woff2", WOFF2)] {
        let font = decode(raw).unwrap_or_else(|| panic!("{name} decodes"));
        assert_eq!(glyphs(&font), want, "{name}");
    }
}

#[test]
fn a_file_that_is_not_a_font_fails() {
    for raw in [&b""[..], b"wOF2", b"wOFF", b"\0\x01\0\0", b"OTTO", b"<html>not a font</html>", b"ttcf\0\x01\0\0\0\0\0\0", &[0u8; 4096]] {
        assert!(decode(raw).is_none(), "{raw:?}");
    }
}

#[test]
fn a_font_with_no_cmap_or_no_outlines_fails() {
    // The checks read the table directory only: rename the table in the directory (the tags start at byte 12, 16 bytes for each table).
    for tag in [b"cmap", b"hmtx", b"glyf"] {
        let mut raw = TTF.to_vec();
        let at = (0..u16::from_be_bytes([raw[4], raw[5]]) as usize).map(|i| 12 + 16 * i).find(|&at| &raw[at..at + 4] == tag).expect("the table is there");
        raw[at] = b'x';
        assert!(decode(&raw).is_none(), "{}", String::from_utf8_lossy(tag));
    }
}

#[test]
fn a_header_that_says_too_much_is_not_decoded() {
    for (mut raw, name) in [(WOFF.to_vec(), "woff"), (WOFF2.to_vec(), "woff2")] {
        raw[16..20].copy_from_slice(&((MAX_FILE as u32) + 1).to_be_bytes());
        assert!(decode(&raw).is_none(), "{name}");
    }
}

#[test]
fn a_woff_table_that_says_it_is_huge_fails_before_it_allocates() {
    // Found by the fuzz target: a table of a WOFF 1 file says 3.7 GB, and `wuff` reserved that much before it inflated a byte.
    // The first table entry is at byte 44: tag, offset, compressed length, original length, checksum.
    let mut raw = WOFF.to_vec();
    let at = 44 + 12;
    for entry in 0..u16::from_be_bytes([raw[12], raw[13]]) as usize {
        let o = at + 20 * entry;
        if u32::from_be_bytes(raw[o - 4..o].try_into().unwrap()) < u32::from_be_bytes(raw[o..o + 4].try_into().unwrap()) {
            raw[o..o + 4].copy_from_slice(&0xF000_0000u32.to_be_bytes());
        }
    }
    assert!(decode(&raw).is_none());
}

#[test]
fn a_file_over_the_limit_fails() {
    let mut raw = TTF.to_vec();
    raw.resize(MAX_FILE + 1, 0);
    assert!(decode(&raw).is_none());
}

#[test]
fn broken_files_never_panic() {
    // A fixed pseudo-random walk over the three files: change, cut and stretch them. The result is a font or `None`, never a panic.
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for round in 0..1500 {
        let base = [TTF, WOFF, WOFF2][round % 3];
        let mut raw = base.to_vec();
        for _ in 0..1 + next() % 4 {
            let at = next() as usize % raw.len();
            raw[at] = next() as u8;
        }
        match next() % 4 {
            0 => raw.truncate(next() as usize % raw.len()),
            1 => raw.extend((0..next() % 64).map(|_| next() as u8)),
            _ => {}
        }
        let _ = decode(&raw);
    }
}

#[test]
fn format_and_tech_decide_what_is_skipped() {
    for f in ["woff2", "woff", "truetype", "opentype", "woff2-variations", "truetype-variations"] {
        assert!(supported(Some(f), None), "{f}");
    }
    for f in ["embedded-opentype", "svg", "collection"] {
        assert!(!supported(Some(f), None), "{f}");
    }
    assert!(supported(None, None));
    assert!(supported(Some("woff2"), Some("variations,features-opentype")));
    for t in ["color-colrv1", "features-aat", "palettes", "variations,color-svg"] {
        assert!(!supported(None, Some(t)), "{t}");
    }
}
