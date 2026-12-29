use super::*;

fn want(weight: f32, italic: bool) -> Want {
    Want { weight, stretch: 100.0, italic }
}

/// The file name and the number of a face.
fn face(f: Option<Found>) -> (String, u32) {
    let f = f.expect("a font");
    (f.path.file_name().unwrap().to_string_lossy().into_owned(), f.index)
}

#[test]
fn the_generic_families_of_macos_are_installed() {
    for g in ["serif", "sans-serif", "monospace", "system-ui", "cursive", "fantasy", "math", "emoji"] {
        assert!(find(generic(g).unwrap(), want(400.0, false)).is_some(), "{g}");
    }
}

#[test]
fn a_style_picks_its_own_face() {
    let faces = [(400.0, false), (400.0, true), (700.0, false), (700.0, true)].map(|(w, i)| {
        let f = find("Helvetica", want(w, i)).unwrap();
        assert_eq!((f.weight, f.italic), (w, i));
        f.index
    });
    assert!((1..4).all(|i| !faces[..i].contains(&faces[i])), "{faces:?}");
    assert_eq!(face(find("arial", want(700.0, false))).0, "Arial Bold.ttf");
    // Arial has no 600: the next heavier one.
    assert_eq!(face(find("Arial", want(600.0, false))).0, "Arial Bold.ttf");
    assert_eq!(face(find("Arial", want(500.0, false))).0, "Arial.ttf");
}

#[test]
fn a_name_that_no_font_has_finds_nothing() {
    for n in ["Segoe UI", "Roboto", "no such font", "", ".AppleSystemUIFont"] {
        assert_eq!(find(n, want(400.0, false)), None, "{n}");
        assert_eq!(by_name(n), None, "{n}");
    }
}

#[test]
fn a_postscript_name_and_a_full_name_find_a_face() {
    assert_eq!(face(find("HelveticaNeue-Light", want(400.0, false))).0, "HelveticaNeue.ttc");
    assert_eq!(by_name("Arial-BoldMT"), by_name("Arial Bold"));
    assert_eq!(face(by_name("Arial-BoldMT")).0, "Arial Bold.ttf");
}

#[test]
fn letters_of_many_scripts_have_a_font() {
    for c in ['日', '한', '中', 'ع', 'മ', 'ก', 'א', 'Ж', '→'] {
        assert!(for_char(c, false).is_some(), "{c}");
    }
    assert_eq!(face(for_char('😀', true)).0, "Apple Color Emoji.ttc");
    assert_eq!(for_char('a', true), None);
}

#[test]
fn weights_go_in_the_order_of_css() {
    let pick = |w: f32, of: &[f32]| of.iter().copied().min_by(|a, b| weight_distance(w, *a).total_cmp(&weight_distance(w, *b))).unwrap();
    assert_eq!(pick(400.0, &[300.0, 500.0, 700.0]), 500.0);
    assert_eq!(pick(450.0, &[400.0, 600.0]), 400.0);
    assert_eq!(pick(350.0, &[400.0, 200.0]), 200.0);
    assert_eq!(pick(600.0, &[500.0, 900.0]), 900.0);
}
