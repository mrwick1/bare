//! `@font-face` rules become faces. The cases ran in Chrome 159 (headless `--dump-dom`, 2026-12-26): a rule that gave a `FontFace` in
//! `document.fonts` has a face here, and the values are what `FontFace.weight` and the others gave.
use crate::cascade::{Origin, RuleSet};
use crate::font_face::{Display, FontFace, Source, Style};
use bare_html::tree;

fn faces_of(sheets: &[(&str, bool)]) -> Vec<FontFace> {
    let mut doc = tree::parse("<div id=h></div>");
    let host = doc.children(doc.children(doc.root()).next().unwrap()).last().and_then(|b| doc.children(b).next()).unwrap();
    let root = doc.attach_shadow(host, true);
    let mut rules = RuleSet::new((800.0, 600.0));
    for &(text, shadow) in sheets {
        if shadow {
            rules.add_scoped(&mut doc, text, Origin::Author, None, root);
        } else {
            rules.add(&mut doc, text, Origin::Author);
        }
    }
    rules.font_faces().to_vec()
}

fn one(body: &str) -> Option<FontFace> {
    let mut f = faces_of(&[(&format!("@font-face{{{body}}}"), false)]);
    assert!(f.len() <= 1);
    f.pop()
}

fn with_src(extra: &str) -> Option<FontFace> {
    one(&format!("font-family:A;src:url(a.ttf);{extra}"))
}

#[test]
fn a_face_needs_a_family_and_a_source() {
    let f = one("font-family:A;src:url(a.woff2)").unwrap();
    assert_eq!(&*f.family, "A");
    assert_eq!(f.sources[..], [Source::Url { url: "a.woff2".into(), format: None, tech: None }]);
    assert_eq!((f.style, f.weight, f.stretch, &*f.ranges, f.display), (Style::Normal, (400.0, 400.0), (100.0, 100.0), &[(0, 0x10FFFF)][..], Display::Auto));
    assert_eq!((f.ascent, f.descent, f.line_gap, f.size_adjust), (None, None, None, 100.0));
    for bad in ["font-family:A", "src:url(a.ttf)", "font-family:A;src:", "font-family:A;src:url(a.ttf)!important", "font-family:A;src:url(a.ttf) format(bogus)", "font-family:A;src:bogus"] {
        assert_eq!(one(bad), None, "{bad}");
    }
}

#[test]
fn the_family_is_one_name() {
    assert_eq!(&*one("font-family:'A B';src:url(a.ttf)").unwrap().family, "A B");
    assert_eq!(&*one("font-family:A B;src:url(a.ttf)").unwrap().family, "A B");
    assert_eq!(&*one("font-family:'serif';src:url(a.ttf)").unwrap().family, "serif");
    for bad in ["serif", "A,B", "inherit"] {
        assert_eq!(one(&format!("font-family:{bad};src:url(a.ttf)")), None, "{bad}");
    }
    assert_eq!(&*one("font-family:A;src:url(a.ttf);font-family:B").unwrap().family, "B", "the last good one wins");
    assert_eq!(&*one("font-family:A;src:url(a.ttf);font-family:B,C").unwrap().family, "A", "a bad one is ignored");
}

#[test]
fn sources_keep_their_order_and_drop_the_bad_ones() {
    let f = one("font-family:'A B';src:url(a.woff2) format('woff2'), url(a.ttf) format(truetype)").unwrap();
    assert_eq!(
        f.sources[..],
        [Source::Url { url: "a.woff2".into(), format: Some("woff2".into()), tech: None }, Source::Url { url: "a.ttf".into(), format: Some("truetype".into()), tech: None }]
    );
    let f = one("font-family:A;src:local(Foo), local('Bar Baz'), url('a b.ttf')").unwrap();
    assert_eq!(f.sources[..], [Source::Local("Foo".into()), Source::Local("Bar Baz".into()), Source::Url { url: "a b.ttf".into(), format: None, tech: None }]);
    assert_eq!(one("font-family:A;src:bogus, url(a.ttf)").unwrap().sources.len(), 1);
    assert_eq!(&*one("font-family:A;src:url(a.ttf);src:bogus").unwrap().sources, &[Source::Url { url: "a.ttf".into(), format: None, tech: None }]);
    let f = one("font-family:A;src:url(a.ttf) format(WOFF2) tech(variations)").unwrap();
    assert_eq!(f.sources[..], [Source::Url { url: "a.ttf".into(), format: Some("woff2".into()), tech: Some("variations".into()) }]);
    let f = one("font-family:A;src:url(a.ttf) tech(color-COLRv1, features-opentype)").unwrap();
    assert_eq!(f.sources[..], [Source::Url { url: "a.ttf".into(), format: None, tech: Some("color-colrv1,features-opentype".into()) }]);
    assert_eq!(with_src("src:url(b.ttf) tech(bogus)").unwrap().sources.len(), 1, "a bad later src is ignored");
}

#[test]
fn weight_style_and_stretch() {
    for (v, want) in [("700", Some((700.0, 700.0))), ("bold", Some((700.0, 700.0))), ("100 900", Some((100.0, 900.0))), ("900 100", Some((900.0, 100.0))), ("350.5", Some((350.5, 350.5))), ("0", None), ("1001", None), ("bolder", None)] {
        assert_eq!(with_src(&format!("font-weight:{v}")).unwrap().weight, want.unwrap_or((400.0, 400.0)), "weight {v}");
    }
    for (v, want) in [("italic", Style::Italic), ("oblique", Style::Oblique(14.0, 14.0)), ("oblique 10deg", Style::Oblique(10.0, 10.0)), ("oblique 10deg 20deg", Style::Oblique(10.0, 20.0)), ("oblique 91deg", Style::Normal)] {
        assert_eq!(with_src(&format!("font-style:{v}")).unwrap().style, want, "style {v}");
    }
    for (v, want) in [("condensed", (75.0, 75.0)), ("75% 125%", (75.0, 125.0)), ("ultra-expanded", (200.0, 200.0)), ("0%", (0.0, 0.0))] {
        assert_eq!(with_src(&format!("font-stretch:{v}")).unwrap().stretch, want, "stretch {v}");
    }
}

#[test]
fn unicode_ranges() {
    let all = vec![(0, 0x10FFFF)];
    for (v, want) in [
        ("U+0-7F", vec![(0, 0x7F)]),
        ("U+4??, u+1f600-1f64f, U+25", vec![(0x400, 0x4FF), (0x1F600, 0x1F64F), (0x25, 0x25)]),
        ("U+110000", all.clone()),
        ("U+5-1", all.clone()),
        ("U+0-7F x", all.clone()),
    ] {
        assert_eq!(&*with_src(&format!("unicode-range:{v}")).unwrap().ranges, &want[..], "{v}");
    }
}

#[test]
fn display_and_metrics() {
    assert_eq!(with_src("font-display:swap").unwrap().display, Display::Swap);
    assert_eq!(with_src("font-display:bogus").unwrap().display, Display::Auto);
    let f = with_src("ascent-override:90%;descent-override:20%;line-gap-override:normal;size-adjust:110%").unwrap();
    assert_eq!((f.ascent, f.descent, f.line_gap, f.size_adjust), (Some(90.0), Some(20.0), None, 110.0));
    assert_eq!(with_src("ascent-override:-5%").unwrap().ascent, None);
    assert_eq!(with_src("size-adjust:0%").unwrap().size_adjust, 0.0);
}

#[test]
fn faces_keep_the_order_of_the_sheets_and_nest_in_conditions() {
    let f = faces_of(&[("@font-face{font-family:A;src:url(a)} @media screen{@font-face{font-family:B;src:url(b)}} @media print{@font-face{font-family:P;src:url(p)}} @layer x{@font-face{font-family:L;src:url(l)}}", false), ("@font-face{font-family:C;src:url(c)}", false)]);
    assert_eq!(f.iter().map(|f| &*f.family).collect::<Vec<_>>(), ["A", "B", "L", "C"]);
    assert_eq!((f[0].sheet, f[3].sheet), (0, 1));
}

/// Chrome 159: a `@font-face` in the sheet of a shadow tree is ignored. The face does not work in that tree or in the page, and `document.fonts` has
/// only the face of the page sheet (a text of 4 letters was 72.25 px with the shadow face, and 126.98 px with the page face, in both trees).
#[test]
fn a_shadow_sheet_adds_no_face() {
    let f = faces_of(&[("@font-face{font-family:Sh;src:url(f.ttf)}", true), ("@font-face{font-family:Dc;src:url(f.ttf)}", false)]);
    assert_eq!(f.iter().map(|f| &*f.family).collect::<Vec<_>>(), ["Dc"]);
}
