//! The width of a run is the sum of its advances, each one rounded to 1/65536 px, up to the next 1/64 px. The widths are from Chrome 159.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_layout::face_tables::FaceTables;
use bare_layout::web;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("fonts/Lato-Regular-subset.ttf");

/// The width of `text` in an inline box with this style.
fn width(style: &str, text: &str) -> f32 {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><style>@font-face {{ font-family: P; src: url(x) }} body {{ margin: 0; font: 16px P; white-space: nowrap }} span {{ background: red; {style} }}</style><div><span>{text}</span></div>"));
    let viewport = (1280.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(t) = source {
            rules.add(&mut doc, &t, Origin::Author);
        }
    }
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(LATO)));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    web::install(None);
    layout.fragments.iter().find(|f| doc.is_html(f.node, "span")).expect("the box").rect.w
}

#[test]
fn a_run_ends_where_its_rounded_advances_end() {
    assert_eq!(width("font-size: 28px", &"m".repeat(12)), 276.359375);
    assert_eq!(width("font-size: 10.25px", &"u".repeat(18)), 102.875);
    assert_eq!(width("font-size: 25.75px", &"n".repeat(58)), 833.390625);
}

#[test]
fn the_letters_count_after_text_transform() {
    assert_eq!(width("font-size: 28px; text-transform: lowercase", &"M".repeat(12)), 276.359375);
}

#[test]
fn the_tables_give_the_sum_that_the_shaper_gives() {
    let dir = format!("{}/tests/fonts", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(format!("{dir}/text.txt")).unwrap();
    let (mut told, mut lines) = (0, 0);
    for (file, coords) in [("Lato-Regular-subset.ttf", vec![]), ("Roboto-Regular-subset.ttf", vec![]), ("Inter-var-subset.ttf", vec![(*b"wght", 650.0)])] {
        let f = FaceTables::new(std::fs::read(format!("{dir}/{file}")).unwrap().into(), &coords).unwrap();
        let scale = f.scale(17.3);
        for line in text.lines() {
            lines += 1;
            let Some(sum) = f.table_run(line, &scale) else { continue };
            let mut out = Vec::new();
            let end = f.glyphs(line, &mut out).unwrap();
            let steps = out.iter().map(|g| g.x).skip(1).chain([end]).zip(&out).map(|(to, g)| scale.advance(to - g.x));
            assert_eq!(sum, steps.sum::<i64>(), "{file}: {line}");
            told += 1;
        }
    }
    assert!(told * 3 > lines, "{told} of {lines} lines come from the tables");
}

#[test]
fn a_long_run_at_a_rounded_scale() {
    assert_eq!(width("font-size: 13.5px", &"m".repeat(100)), 1110.40625);
    assert_eq!(width("font-size: 13.5px; letter-spacing: -.35px", &"m".repeat(12)), 129.0625);
}
