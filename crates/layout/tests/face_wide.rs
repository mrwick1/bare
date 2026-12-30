//! The widths of Chinese, Japanese and Korean text with no shaper equal the ones of the shaper.

use bare_layout::face_tables::FaceTables;
use std::sync::Arc;

const LETTERS: &str = "日本語文章東京大学国会社見高速人間一二三四五六七八九十々漢字仮名あいうえおかがきぎくしじすただちっつてでとはばぱへべぺほやゃゆゅよょらりるれろわをんアイウェオカガタダテトパフプャヤラリルレロヴー、。「」『』（）！？：；，．・한국어글자가나다라\u{3099}\u{309a}ATVoy 1,";

fn check(name: &str, t: &FaceTables, letters: &[char], words: usize) {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..words {
        let len = 1 + rnd(6);
        let word: String = (0..len).map(|_| letters[rnd(letters.len())]).collect();
        assert_eq!(t.word_width(&word), t.shaped_width(&word), "{name}: {word}");
        let scale = t.scale(13.3);
        if let Some(run) = t.table_run(&word, &scale) {
            let (mut out, mut sum, mut from) = (vec![], 0, 0);
            let end = t.glyphs(&word, &mut out).unwrap();
            for to in out.iter().skip(1).map(|g| g.x).chain([end]) {
                sum += scale.advance(to - from);
                from = to;
            }
            assert_eq!(run, sum, "{name}: run {word}");
        }
    }
}

#[test]
fn random_words_are_as_wide_as_the_shaper_says() {
    let file: Arc<[u8]> = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fonts/NotoSansJP-Regular-subset.ttf")).unwrap().into();
    let t = FaceTables::new(file, &[]).unwrap();
    check("Noto", &t, &LETTERS.chars().collect::<Vec<_>>(), 20_000);
    // The font kerns this pair: it goes to the shaper.
    assert_ne!(t.word_width("あて"), t.word_width("あ") + t.word_width("て"));
}

/// Each installed font with letters of these scripts (`cargo test -- --ignored`).
#[test]
#[ignore]
fn random_words_in_the_installed_fonts() {
    let mut letters: Vec<char> = LETTERS.chars().collect();
    letters.extend((0x4e00..0x9fff).step_by(7).chain((0xac00..0xd7a3).step_by(11)).chain(0x3001..0x3100).chain(0xff01..0xff61).filter_map(char::from_u32));
    let list = std::process::Command::new("fc-list").args([":", "file"]).output().unwrap();
    for f in String::from_utf8_lossy(&list.stdout).lines().map(|l| l.trim_end_matches([':', ' '])) {
        let Ok(file) = std::fs::read(f) else { continue };
        let Ok(t) = FaceTables::installed(file.leak(), 0, &[], &[]) else { continue };
        if t.has('人') || t.has('の') || t.has('가') {
            eprintln!("{f}");
            check(f, &t, &letters, 5_000);
        }
    }
}
