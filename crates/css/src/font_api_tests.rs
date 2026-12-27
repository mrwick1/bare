//! What the script API of fonts needs from the CSS side: one descriptor at a time (`FontFace` constructor and setters), the text of a
//! descriptor (the getters), faces that a script makes (slots after the rule faces), and the `font` shorthand of `check()` and `load()`.
//! The expected values ran in Chrome 159 (headless, own profile, 2026-12-27).
use crate::families::Name;
use crate::font_face::{self, describe, set, FontFace, Style};
use crate::font_set::{query, FontSet, Request, State};

fn face() -> FontFace {
    let mut f = font_face::blank();
    assert!(set(&mut f, "font-family", "A"));
    assert!(set(&mut f, "src", "url(a.ttf)"));
    f
}

#[test]
fn a_descriptor_that_is_good_changes_the_face() {
    let mut f = face();
    assert!(set(&mut f, "font-weight", "bold"));
    assert_eq!(f.weight, (700.0, 700.0));
    assert!(set(&mut f, "font-style", "oblique 10deg 20deg"));
    assert_eq!(f.style, Style::Oblique(10.0, 20.0));
    assert!(set(&mut f, "font-stretch", "condensed"));
    assert_eq!(f.stretch, (75.0, 75.0));
    assert!(set(&mut f, "unicode-range", "u+25-ff, U+4??"));
    assert_eq!(&*f.ranges, &[(0x25, 0xff), (0x400, 0x4ff)]);
    assert!(set(&mut f, "size-adjust", "120%"));
    assert_eq!(f.size_adjust, 120.0);
}

#[test]
fn a_descriptor_that_is_not_good_changes_nothing() {
    let mut f = face();
    let before = f.clone();
    for (n, v) in [("font-weight", "bogus"), ("font-weight", "1500"), ("unicode-range", "zzz"), ("font-display", "x"), ("size-adjust", "-5%"), ("src", "bogus"), ("font-family", "serif"), ("no-such", "1")] {
        assert!(!set(&mut f, n, v), "{n}: {v}");
    }
    assert_eq!(f, before);
}

#[test]
fn the_text_of_a_descriptor_is_what_chrome_gives() {
    let mut f = font_face::blank();
    for (n, v) in [("font-weight", "700"), ("font-style", "italic"), ("font-stretch", "75% 125%"), ("unicode-range", "U+0-7F, U+4??"), ("font-display", "swap"), ("ascent-override", "80%"), ("size-adjust", "90%")] {
        assert!(set(&mut f, n, v));
    }
    let d = |n| describe(&f, n);
    assert_eq!((d("style"), d("weight"), d("stretch")), ("italic".into(), "700".into(), "75% 125%".into()));
    assert_eq!(d("unicodeRange"), "U+0-7F, U+400-4FF");
    assert_eq!((d("display"), d("ascentOverride"), d("descentOverride"), d("sizeAdjust")), ("swap".into(), "80%".into(), "normal".into(), "90%".into()));
    let f = font_face::blank();
    assert_eq!((describe(&f, "weight"), describe(&f, "style"), describe(&f, "stretch"), describe(&f, "unicodeRange")), ("normal".into(), "normal".into(), "normal".into(), "U+0-10FFFF".into()));
    assert_eq!((describe(&f, "display"), describe(&f, "sizeAdjust")), ("auto".into(), "100%".into()));
}

fn set_with_script_faces() -> FontSet {
    let mut s = FontSet::new(&[face()]);
    let mut b = face();
    set(&mut b, "font-family", "B");
    assert_eq!(s.push_script(b, State::Unloaded), Some(1));
    s
}

fn req() -> Request {
    Request { weight: 400.0, style: Style::Normal, stretch: 100.0 }
}

#[test]
fn a_script_face_matches_only_after_it_is_made_a_member() {
    let mut s = set_with_script_faces();
    let v = s.version;
    assert!(s.group("B", &req()).is_empty());
    s.set_member(1, true);
    assert_eq!(s.group("B", &req()), vec![1]);
    assert!(s.version > v, "a layout must see the face");
    s.set_member(1, false);
    assert!(s.group("B", &req()).is_empty());
    assert_eq!(s.rules(), 1);
}

#[test]
fn members_match_in_the_order_they_were_added() {
    let mut s = set_with_script_faces();
    let mut c = face();
    set(&mut c, "font-family", "B");
    let c = s.push_script(c, State::Unloaded).unwrap();
    s.set_member(c, true);
    s.set_member(1, true);
    // The same candidate twice: the later one of the list wins, so `1` (added last) is the one that draws.
    let list = [Name { text: "B".into(), generic: false }];
    assert_eq!(s.face_for(&list, &req(), 'a'), Some(1));
}

#[test]
fn new_descriptors_of_a_member_change_its_family() {
    let mut s = set_with_script_faces();
    s.set_member(1, true);
    let mut f = s.face(1).unwrap().face.clone();
    set(&mut f, "font-family", "C");
    s.replace(1, f);
    assert!(s.group("B", &req()).is_empty());
    assert_eq!(s.group("C", &req()), vec![1]);
}

#[test]
fn the_font_shorthand_of_check_and_load() {
    let (r, names) = query("italic bold 12px/2 \"A B\", serif").unwrap();
    assert_eq!((r.weight, r.style, r.stretch), (700.0, Style::Italic, 100.0));
    assert_eq!(names.iter().map(|n| (&*n.text, n.generic)).collect::<Vec<_>>(), vec![("A B", false), ("serif", true)]);
    let (r, _) = query("20px X").unwrap();
    assert_eq!((r.weight, r.style), (400.0, Style::Normal));
    for bad in ["bogus", "20px ", "", "12px inherit", "bold"] {
        assert!(query(bad).is_none(), "{bad}");
    }
}

#[test]
fn matching_takes_the_faces_that_hold_a_letter_of_the_text() {
    let mut f = face();
    set(&mut f, "unicode-range", "U+0-7F");
    let s = FontSet::new(&[f]);
    let list = [Name { text: "A".into(), generic: false }];
    assert_eq!(s.matching(&list, &req(), "abc"), vec![0]);
    assert_eq!(s.matching(&list, &req(), "\u{d15}"), Vec::<u16>::new());
    // No text: the space.
    assert_eq!(s.matching(&list, &req(), ""), vec![0]);
}
