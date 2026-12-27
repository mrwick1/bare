//! The table path equals the shaper on every word of the test text, for static and variable fonts, at the default and at other
//! weights. The fonts are subsets of OFL fonts (`tests/fonts/README.md`).

use bare_layout::face_tables::{Coords, FaceTables, FontError};
use std::sync::Arc;

const TEXT: &str = include_str!("fonts/text.txt");

fn font(name: &str) -> Arc<[u8]> {
    std::fs::read(format!("{}/tests/fonts/{name}-subset.ttf", env!("CARGO_MANIFEST_DIR"))).unwrap().into()
}

/// (font, coordinates): static and variable, the default instance and others.
fn instances() -> Vec<(&'static str, Vec<([u8; 4], f32)>)> {
    vec![
        ("Lato-Regular", vec![]),
        ("Inter-var", vec![]),
        ("Inter-var", vec![(*b"wght", 700.0)]),
        ("Inter-var", vec![(*b"wght", 300.0), (*b"opsz", 32.0)]),
        ("Roboto-Regular", vec![]),
        ("Roboto-Regular", vec![(*b"wght", 700.0)]),
        ("Roboto-Regular", vec![(*b"wght", 400.0), (*b"wdth", 75.0)]),
        ("FiraCode-var", vec![]),
        ("FiraCode-var", vec![(*b"wght", 700.0)]),
    ]
}

fn make(name: &str, coords: Coords) -> FaceTables {
    FaceTables::new(font(name), coords).unwrap()
}

fn words() -> impl Iterator<Item = &'static str> {
    TEXT.split_whitespace()
}

#[test]
fn the_table_path_equals_the_shaper_on_every_word() {
    for (name, coords) in instances() {
        let f = make(name, &coords);
        let (mut table, mut total) = (0, 0);
        for w in words() {
            total += 1;
            if let Some(t) = f.table_width(w) {
                table += 1;
                assert_eq!(t, f.shaped_width(w), "{name} {coords:?} {w:?}");
            }
            assert_eq!(f.word_width(w), f.shaped_width(w), "{name} {coords:?} {w:?}: word_width");
        }
        eprintln!("{name} {coords:?}: {} of {total} words on the table path, {} letters, space_kern {}", table, f.table_letters(), f.space_kern());
        if f.table_letters() > 0 {
            assert!(table * 10 > total * 6, "{name} {coords:?}: only {table} of {total} words on the table path");
        }
    }
}

#[test]
fn the_table_path_equals_the_shaper_on_every_pair_and_triple() {
    for (name, coords) in instances() {
        let f = make(name, &coords);
        let chars: Vec<char> = (0x20u8..0x7f).map(char::from).chain("éÉñüßçØÅœ’“–".chars()).collect();
        for &a in &chars {
            for &b in &chars {
                let w = format!("{a}{b}");
                if let Some(t) = f.table_width(&w) {
                    assert_eq!(t, f.shaped_width(&w), "{name} {coords:?} {w:?}");
                }
            }
        }
        // Triples: each pair with a third letter from a small set that has the common kerning and ligature partners.
        for &a in &chars {
            for &b in "AVoTfi l.".chars().collect::<Vec<_>>().iter() {
                for &c in "AVofi l,y".chars().collect::<Vec<_>>().iter() {
                    let w = format!("{a}{b}{c}");
                    if let Some(t) = f.table_width(&w) {
                        assert_eq!(t, f.shaped_width(&w), "{name} {coords:?} {w:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_unit_of_a_word_sums_to_the_width_of_the_paragraph() {
    for (name, coords) in instances() {
        let f = make(name, &coords);
        let space = f.units(f.shaped_width(" "));
        for line in TEXT.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let base = line.as_ptr() as usize;
            let spans: Vec<(usize, usize)> = line.split_whitespace().map(|w| (w.as_ptr() as usize - base, w.as_ptr() as usize - base + w.len())).collect();
            let mut sum: i64 = 0;
            for (i, &(s, e)) in spans.iter().enumerate() {
                sum += f.unit_width(line, s..e) as i64;
                if let Some(&(next, _)) = spans.get(i + 1) {
                    sum += space as i64 * line[e..next].chars().count() as i64;
                }
            }
            let whole = f.units(f.shaped_width(line)) as i64;
            // Each word rounds once, and the spaces round once each: at most half a unit for each.
            let slack = spans.len() as i64 + 1;
            assert!((sum - whole).abs() <= slack, "{name} {coords:?}: sum {sum}, whole {whole}, in {line:?}");
        }
    }
}

#[test]
fn a_face_that_loses_letters_to_the_analysis_shapes_every_word() {
    let f = make("FiraCode-var", &[]);
    assert_eq!(f.table_letters(), 0);
    assert_eq!(f.table_width("hello"), None);
    assert_eq!(f.word_width("hello"), f.shaped_width("hello"));
    assert!(make("Inter-var", &[]).table_letters() > 250);
}

#[test]
fn a_variable_instance_has_its_own_widths_and_its_own_cache() {
    let regular = make("Inter-var", &[]);
    let bold = make("Inter-var", &[(*b"wght", 800.0)]);
    assert_ne!(regular.id(), bold.id());
    for w in ["Hello", "Привет", "Привет мир, это проверка"] {
        assert!(bold.word_width(w) > regular.word_width(w), "{w}");
        // The second call reads the cache and gives the same number.
        assert_eq!(bold.word_width(w), bold.shaped_width(w));
        assert_eq!(regular.word_width(w), regular.shaped_width(w));
    }
}

#[test]
fn a_long_word_is_not_cached_and_still_right() {
    let f = make("Inter-var", &[]);
    let long = "Привет".repeat(20);
    assert_eq!(f.word_width(&long), f.shaped_width(&long));
    let long = "Hello".repeat(40);
    assert_eq!(f.word_width(&long), f.table_width(&long).unwrap());
    assert_eq!(f.word_width(&long), f.shaped_width(&long));
}

#[test]
fn units_round_once() {
    let f = make("Inter-var", &[]);
    assert_eq!(f.upem(), 2048);
    assert_eq!(f.units(2048), 1000 * bare_layout::font::FINE);
    // A unit of the font is a whole number of units here: a sum of letters has no rounding.
    assert_eq!(f.units(1), 125);
    assert_eq!(f.units(2), 250);
    assert_eq!(f.units(-5), 0);
}

#[test]
fn a_broken_font_gives_an_error() {
    assert!(matches!(FaceTables::new(Arc::from(&[][..]), &[]), Err(FontError(_))));
    assert!(FaceTables::new(Arc::from(&b"not a font at all"[..]), &[]).is_err());
    let good = font("Lato-Regular");
    for cut in [4, 12, 100, 1000, good.len() / 2, good.len() - 1] {
        // A cut file may still parse, but never panics.
        if let Ok(f) = FaceTables::new(good[..cut].into(), &[]) {
            f.word_width("Hello World");
        }
    }
}

#[test]
fn a_damaged_font_never_panics() {
    // Deterministic damage: change a few bytes in the tables that the shaper reads, many times.
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for name in ["Lato-Regular", "Inter-var"] {
        let good = font(name);
        for _ in 0..150 {
            let mut bad = good.to_vec();
            for _ in 0..8 {
                let at = (next() as usize) % bad.len().min(4096 * 8);
                bad[at] = next() as u8;
            }
            // Damage in the table directory, the head of each table and the layout tables.
            if let Ok(f) = FaceTables::new(bad.into(), &[(*b"wght", 600.0)]) {
                for w in ["Hello", "AVATAR", "office", "Привет", "x"] {
                    f.word_width(w);
                    f.shaped_width(w);
                }
            }
        }
    }
}

#[test]
fn the_glyph_list_has_the_width_of_the_shaper_and_the_ligatures_of_the_font() {
    use bare_layout::face_tables::PlacedGlyph;
    for (name, coords) in instances() {
        let f = make(name, &coords);
        let mut out = Vec::new();
        for line in TEXT.lines().filter(|l| !l.trim().is_empty()) {
            out.clear();
            let advance = f.glyphs(line, &mut out).unwrap();
            assert_eq!(advance, f.shaped_width(line), "{name} {coords:?}: {line:?}");
            assert!(out.windows(2).all(|p| p[0].cluster <= p[1].cluster), "{name}: clusters go up");
            assert!(out.iter().all(|g| (g.cluster as usize) < line.len()));
        }
    }
    // Lato joins `fi` into one glyph, and kerns `AV`.
    let lato = make("Lato-Regular", &[]);
    let (mut fi, mut ab, mut av) = (vec![], vec![], vec![]);
    lato.glyphs("fi", &mut fi).unwrap();
    lato.glyphs("fa", &mut ab).unwrap();
    lato.glyphs("AV", &mut av).unwrap();
    assert_eq!(fi.len(), 1);
    assert_eq!(ab.len(), 2);
    assert_eq!(ab[1].cluster, 1);
    let a = lato.shaped_width("A");
    assert!(av[1].x < a, "AV is kerned: V at {} but A is {a} wide", av[1].x);
    // The list appends, so a caller can build one list for a line.
    lato.glyphs("fa", &mut fi).unwrap();
    assert_eq!(fi.len(), 3);
    assert_eq!(fi[1], PlacedGlyph { ..ab[0] });
}

#[test]
fn a_run_of_another_script_is_shaped_with_the_plan_of_its_script() {
    let f = make("Inter-var", &[]);
    let mut out = Vec::new();
    let advance = f.glyphs("Привет мир", &mut out).unwrap();
    assert_eq!(out.len(), 10);
    assert_eq!(advance, f.shaped_width("Привет мир"));
    assert!(out.iter().all(|g| g.id != 0), "Inter has the Cyrillic letters");
}

#[test]
fn an_instance_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>(_: &T) {}
    let f = Arc::new(make("Lato-Regular", &[]));
    shared(&f);
    let g = f.clone();
    let w = std::thread::spawn(move || g.word_width("Hello world")).join().unwrap();
    assert_eq!(w, f.word_width("Hello world"));
}
