//! The choice among `@font-face` faces (`FontSet`). The table ran in Chrome 159 (headless, own profile, 2026-12-26): a page made the
//! faces with `new FontFace('A', url, descriptors)`, called `document.fonts.load(font, text)` and wrote the position of each face
//! that it returned. A `load` gives every face of the best candidate whose range holds a character of the text.
//!
//! Left out on purpose: two candidates with the same distance. Chrome keeps its candidates in a hash map, so the winner there does not
//! follow the order of the sheets. `FontSet` takes the later rule (a hypothesis).
use crate::cascade::{Origin, RuleSet};
use crate::families::Name;
use crate::font_face::{FontFace, Style};
use crate::font_set::{covers, FontSet, Request, State};
use bare_html::tree;

fn set_of(css: &str) -> FontSet {
    let mut doc = tree::parse("<p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, css, Origin::Author);
    FontSet::new(rules.font_faces())
}

fn names(list: &str) -> Vec<Name> {
    list.split(',').map(|n| n.trim().trim_matches('\'')).map(|n| Name { text: n.into(), generic: n == "serif" || n == "monospace" }).collect()
}

/// What `FontFaceSet.load(font, text)` gives: the faces of the best candidate of each family that hold a character of `text`.
fn load(set: &FontSet, families: &str, req: &Request, text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for n in names(families).iter().filter(|n| !n.generic) {
        out.extend(set.group(&n.text, req).into_iter().filter(|&i| text.chars().any(|c| covers(&set.face(i).unwrap().face, c))));
    }
    out
}

type Case = (&'static [&'static str], (f32, Style, f32), &'static str, &'static str, &'static [u16]);

#[test]
fn the_choice_follows_chrome() {
    for (n, (faces, (weight, style, stretch), families, text, want)) in CASES.iter().enumerate() {
        let mut css = String::new();
        for (i, d) in faces.iter().enumerate() {
            let body: Vec<String> = d.split(';').map(|p| if p.starts_with("unicode-range") { p.to_string() } else { format!("font-{p}") }).collect();
            css += &format!("@font-face{{font-family:A;src:url(f.ttf?{i});{}}}", body.join(";"));
        }
        let set = set_of(&css);
        assert_eq!(set.len(), faces.len(), "case {n}");
        let got = load(&set, families, &Request { weight: *weight, style: *style, stretch: *stretch }, text);
        assert_eq!(&got[..], *want, "case {n}: {faces:?} {weight} {style:?} {stretch} {families} {text:?}");
    }
}

#[test]
fn a_page_with_no_face_has_an_empty_set() {
    let set = set_of("p{color:red}");
    assert!(set.is_empty());
    assert!(set.group("A", &Request { weight: 400.0, style: Style::Normal, stretch: 100.0 }).is_empty());
}

#[test]
fn the_last_face_that_holds_a_character_draws_it() {
    // Checked in Chrome 159 with two files: the last rule of equal faces drew the text, in both orders.
    let set = set_of("@font-face{font-family:A;src:url(a.ttf)}@font-face{font-family:A;src:url(b.ttf)}@font-face{font-family:A;src:url(c.ttf);unicode-range:U+61}");
    let req = Request { weight: 400.0, style: Style::Normal, stretch: 100.0 };
    assert_eq!(set.face_for(&names("A"), &req, 'a'), Some(2));
    assert_eq!(set.face_for(&names("A"), &req, 'b'), Some(1));
}

#[test]
fn a_character_goes_to_the_next_family_and_then_to_the_built_in_face() {
    let set = set_of("@font-face{font-family:A;src:url(a.ttf);unicode-range:U+0-7F}@font-face{font-family:B;src:url(b.ttf)}");
    let req = Request { weight: 400.0, style: Style::Normal, stretch: 100.0 };
    let list = names("A, B, serif");
    assert_eq!(set.face_for(&list, &req, 'a'), Some(0));
    assert_eq!(set.face_for(&list, &req, '\u{e9}'), Some(1));
    // A generic name ends the search: the built-in face draws.
    assert_eq!(set.face_for(&names("serif, A"), &req, 'a'), None);
    assert_eq!(set.face_for(&names("C, A"), &req, 'a'), Some(0));
    assert_eq!(set.face_for(&names("A, serif"), &req, '\u{4e00}'), None);
}

#[test]
fn a_face_ends_once_and_the_version_moves_once() {
    let mut set = set_of("@font-face{font-family:A;src:url(a.ttf)}");
    assert_eq!(set.version, 0);
    set.set_state(0, State::Loading);
    assert_eq!(set.version, 0);
    set.set_state(0, State::Failed);
    assert_eq!(set.version, 1);
    set.set_state(0, State::Failed);
    assert_eq!(set.version, 1);
}

#[test]
fn the_size_of_the_types() {
    // Recorded in docs/internal/progress/2026-12-26-web-fonts-loader.md.
    eprintln!("FontSet {} WebFace {} FontFace {} State {}", std::mem::size_of::<FontSet>(), std::mem::size_of::<crate::font_set::WebFace>(), std::mem::size_of::<FontFace>(), std::mem::size_of::<State>());
    assert!(std::mem::size_of::<FontSet>() <= 80);
}

const CASES: &[Case] = &[
    (&["weight:400", "weight:700"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:400", "weight:700"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:400", "weight:700"], (600.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:400", "weight:700"], (500.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:400", "weight:700"], (300.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:400", "weight:700"], (900.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:300", "weight:600"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:300", "weight:600"], (500.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:300", "weight:600"], (450.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:200", "weight:300", "weight:900"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:100 500", "weight:600 900"], (550.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:100 500", "weight:600 900"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:100 500", "weight:700"], (600.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:450", "weight:600"], (500.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:450", "weight:600"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:450", "weight:600"], (300.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:450", "weight:600"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:normal", "style:italic"], (400.0, Style::Italic, 100.0), "A", "a", &[1]),
    (&["style:normal", "style:italic"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["style:normal", "style:italic"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[1]),
    (&["style:normal", "style:oblique 10deg"], (400.0, Style::Italic, 100.0), "A", "a", &[1]),
    (&["style:italic", "style:oblique 10deg"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:italic", "style:oblique 10deg"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[0]),
    (&["style:normal", "style:italic"], (400.0, Style::Oblique(20.0, 20.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 5deg", "style:oblique 20deg"], (400.0, Style::Oblique(12.0, 12.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 5deg", "style:oblique 20deg"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 5deg", "style:oblique 20deg"], (400.0, Style::Oblique(8.0, 8.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 5deg", "style:oblique 20deg"], (400.0, Style::Oblique(3.0, 3.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 5deg", "style:oblique 20deg"], (400.0, Style::Oblique(30.0, 30.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 5deg", "style:oblique 20deg"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["style:oblique 5deg 25deg"], (400.0, Style::Oblique(15.0, 15.0), 100.0), "A", "a", &[0]),
    (&["stretch:100%", "stretch:75%", "stretch:125%"], (400.0, Style::Normal, 75.0), "A", "a", &[1]),
    (&["stretch:100%", "stretch:75%", "stretch:125%"], (400.0, Style::Normal, 125.0), "A", "a", &[2]),
    (&["stretch:100%", "stretch:75%", "stretch:125%"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["stretch:60%", "stretch:80%"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["stretch:60%", "stretch:80%"], (400.0, Style::Normal, 125.0), "A", "a", &[1]),
    (&["stretch:110%", "stretch:150%"], (400.0, Style::Normal, 87.5), "A", "a", &[0]),
    (&["stretch:50% 100%", "stretch:110% 200%"], (400.0, Style::Normal, 125.0), "A", "a", &[1]),
    (&["stretch:75%;weight:700", "stretch:100%;weight:400"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:italic;weight:700", "style:normal;weight:400"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:italic;weight:700", "style:normal;weight:700"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:italic;weight:700", "style:normal;weight:700"], (400.0, Style::Italic, 100.0), "A", "a", &[0]),
    (&["style:italic;weight:400", "style:normal;weight:700"], (700.0, Style::Italic, 100.0), "A", "a", &[0]),
    (&["style:italic;weight:400", "style:normal;weight:700"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["unicode-range:U+0-7F", "unicode-range:U+80-FF"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["unicode-range:U+0-7F", "unicode-range:U+80-FF"], (400.0, Style::Normal, 100.0), "A", "\u{e9}", &[1]),
    (&["unicode-range:U+0-7F", "unicode-range:U+80-FF"], (400.0, Style::Normal, 100.0), "A", "a\u{e9}", &[0, 1]),
    (&["unicode-range:U+0-7F", "unicode-range:U+80-FF"], (400.0, Style::Normal, 100.0), "A", "\u{4e00}", &[]),
    (&["unicode-range:U+0-7F", "unicode-range:U+80-FF"], (400.0, Style::Normal, 100.0), "A", "", &[]),
    (&["unicode-range:U+0-7F", "unicode-range:U+0-FF"], (400.0, Style::Normal, 100.0), "A", "a", &[0, 1]),
    (&["unicode-range:U+4??", "unicode-range:U+0-7F"], (400.0, Style::Normal, 100.0), "A", "\u{410}", &[0]),
    (&["unicode-range:U+41-5A", "unicode-range:U+61-7A;weight:700"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["unicode-range:U+41-5A", "unicode-range:U+61-7A;weight:700"], (700.0, Style::Normal, 100.0), "A", "A", &[]),
    (&["unicode-range:U+41-5A;weight:700", "unicode-range:U+61-7A;weight:400"], (400.0, Style::Normal, 100.0), "A", "A", &[]),
    (&["unicode-range:U+41-5A;weight:700", "unicode-range:U+61-7A;weight:400"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["unicode-range:U+41-5A;weight:700", "unicode-range:U+61-7A;weight:400"], (700.0, Style::Normal, 100.0), "A", "Aa", &[0]),
    (&["weight:400", "weight:400"], (400.0, Style::Normal, 100.0), "A", "a", &[0, 1]),
    (&["weight:400", "weight:400;unicode-range:U+0-7F"], (400.0, Style::Normal, 100.0), "A", "a", &[0, 1]),
    (&["weight:400"], (400.0, Style::Normal, 100.0), "a", "a", &[0]),
    (&["weight:400"], (400.0, Style::Normal, 100.0), "'A'", "a", &[0]),
    (&["weight:400"], (400.0, Style::Normal, 100.0), "B, A", "a", &[0]),
    (&["weight:400"], (400.0, Style::Normal, 100.0), "B", "a", &[]),
    (&["weight:400"], (400.0, Style::Normal, 100.0), "serif", "a", &[]),
    (&["weight:300 500", "weight:100 450"], (600.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:300 500", "weight:350 450"], (600.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:200 400", "weight:600 800"], (500.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:400", "weight:500"], (450.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:400", "weight:500"], (500.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:700", "weight:500"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:700", "weight:600"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:700", "weight:600"], (300.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:600", "weight:800"], (700.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:300", "weight:200"], (350.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:300", "weight:200"], (200.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:oblique 10deg", "style:oblique 20deg"], (400.0, Style::Oblique(15.0, 15.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 20deg", "style:oblique 10deg"], (400.0, Style::Oblique(15.0, 15.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 10deg", "style:oblique 30deg"], (400.0, Style::Oblique(20.0, 20.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 5deg", "style:oblique 8deg"], (400.0, Style::Oblique(6.0, 6.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 2deg", "style:oblique 8deg"], (400.0, Style::Oblique(5.0, 5.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 2deg", "style:oblique 8deg"], (400.0, Style::Oblique(1.0, 1.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 2deg", "style:oblique 8deg"], (400.0, Style::Oblique(12.0, 12.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 12deg", "style:oblique 40deg"], (400.0, Style::Oblique(11.0, 11.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 12deg", "style:oblique 40deg"], (400.0, Style::Oblique(5.0, 5.0), 100.0), "A", "a", &[0]),
    (&["style:oblique -10deg", "style:oblique 10deg"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[1]),
    (&["style:oblique -10deg 5deg", "style:italic"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["style:oblique 20deg", "style:italic"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:oblique 20deg", "style:normal"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[0]),
    (&["style:italic", "style:normal"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[0]),
    (&["stretch:90%", "stretch:110%"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["stretch:90%", "stretch:110%"], (400.0, Style::Normal, 112.5), "A", "a", &[1]),
    (&["stretch:80%", "stretch:120%"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:100", "weight:340"], (300.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:340", "weight:100"], (300.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:200", "weight:420"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:300", "weight:480"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:100", "weight:600"], (550.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:540", "weight:900"], (600.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:300", "weight:900"], (600.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["weight:410", "weight:700"], (450.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:300", "weight:520"], (450.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:430", "weight:520"], (450.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:300", "weight:520"], (480.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["weight:100", "weight:490"], (430.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["stretch:60%", "stretch:105%"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["stretch:105%", "stretch:60%"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["stretch:90%", "stretch:101%"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["stretch:50%", "stretch:130%"], (400.0, Style::Normal, 125.0), "A", "a", &[1]),
    (&["stretch:124%", "stretch:200%"], (400.0, Style::Normal, 125.0), "A", "a", &[1]),
    (&["stretch:60%", "stretch:126%"], (400.0, Style::Normal, 125.0), "A", "a", &[1]),
    (&["style:oblique 2deg", "style:oblique 9deg"], (400.0, Style::Oblique(5.0, 5.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 5deg", "style:oblique 15deg"], (400.0, Style::Oblique(10.0, 10.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 15deg"], (400.0, Style::Oblique(10.0, 10.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 5deg", "style:oblique 13deg"], (400.0, Style::Oblique(10.0, 10.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 9deg", "style:oblique 40deg"], (400.0, Style::Oblique(12.0, 12.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(12.0, 12.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(11.0, 11.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 16deg"], (400.0, Style::Oblique(10.0, 10.0), 100.0), "A", "a", &[0]),
    (&["style:normal", "style:oblique 3deg"], (400.0, Style::Oblique(2.0, 2.0), 100.0), "A", "a", &[0]),
    (&["style:normal", "style:oblique 12deg"], (400.0, Style::Oblique(2.0, 2.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 8deg", "style:italic"], (400.0, Style::Normal, 100.0), "A", "a", &[0]),
    (&["style:oblique 16deg", "style:italic"], (400.0, Style::Normal, 100.0), "A", "a", &[1]),
    (&["style:oblique 12deg", "style:italic"], (400.0, Style::Italic, 100.0), "A", "a", &[1]),
    (&["style:oblique 16deg", "style:normal"], (400.0, Style::Italic, 100.0), "A", "a", &[0]),
    (&["style:oblique 16deg", "style:normal"], (400.0, Style::Oblique(2.0, 2.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(12.0, 12.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(13.0, 13.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(13.0, 13.0), 100.0), "A", "a", &[0]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[1]),
    (&["style:oblique 3deg", "style:oblique 18deg"], (400.0, Style::Oblique(14.0, 14.0), 100.0), "A", "a", &[1]),
];
