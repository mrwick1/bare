use crate::color::Color;
use crate::gradient::{Form, Gradient, Size};
use crate::grid::Grid;
use crate::values::{Property, Side, Value, parse_declaration};

fn read(name: &str, value: &str) -> Option<Gradient> {
    let (mut side, mut out) = (Side::default(), Vec::new());
    if !parse_declaration(name, value, false, &mut side, &mut out) {
        return None;
    }
    let image = out.iter().find(|d| d.property == Property::BackgroundImage).expect("an image");
    match image.value {
        Value::Grid(i) => match &side.grids[i as usize] {
            Grid::Gradient(g) => Some((**g).clone()),
            other => panic!("{other:?}"),
        },
        _ => None,
    }
}

fn image(value: &str) -> Option<Gradient> {
    read("background-image", value)
}

/// Each stop as (pixels, percent, red).
fn places(g: &Gradient) -> Vec<(Option<(f32, f32)>, u8)> {
    g.stops.iter().map(|s| (s.at.map(|l| (l.px(), l.pct())), s.color.map_or(0, |c| c.r))).collect()
}

#[test]
fn hard_stops_with_two_places() {
    let g = image("repeating-linear-gradient(90deg, red 0 10px, blue 10px 20px)").unwrap();
    assert_eq!((g.form, g.repeating), (Form::Linear(90.0), true));
    assert_eq!(places(&g), [(Some((0.0, 0.0)), 255), (Some((10.0, 0.0)), 255), (Some((10.0, 0.0)), 0), (Some((20.0, 0.0)), 0)]);
    assert_eq!(read("background", "repeating-linear-gradient(90deg, red 0 10px, blue 10px 20px)"), Some(g));
}

#[test]
fn directions() {
    let form = |v: &str| image(v).unwrap().form;
    assert_eq!(form("linear-gradient(red, blue)"), Form::Linear(180.0));
    assert_eq!(form("linear-gradient(to right, red, blue)"), Form::Linear(90.0));
    assert_eq!(form("linear-gradient(to top left, red, blue)"), Form::Corner { right: false, bottom: false });
    assert_eq!(form("linear-gradient(.25turn, red, blue)"), Form::Linear(90.0));
    assert_eq!(form("linear-gradient(to right in oklab, red, blue)"), Form::Linear(90.0));
    assert_eq!(form("linear-gradient(in oklch longer hue, red, blue)"), Form::Linear(180.0));
}

#[test]
fn radial_and_conic() {
    let radial = |v: &str| match image(v).unwrap().form {
        Form::Radial { circle, size, at } => (circle, size, at.map(|l| l.pct())),
        other => panic!("{other:?}"),
    };
    assert_eq!(radial("radial-gradient(red, blue)"), (false, Size::FarthestCorner, [50.0, 50.0]));
    assert_eq!(radial("radial-gradient(circle closest-side at top left, red, blue)"), (true, Size::ClosestSide, [0.0, 0.0]));
    assert!(matches!(radial("radial-gradient(20px at 10% 20%, red, blue)"), (true, Size::Circle(r), [10.0, 20.0]) if r.px() == 20.0));
    let g = image("conic-gradient(from 90deg at left, red 0 90deg, blue 50% 1turn)").unwrap();
    assert!(matches!(g.form, Form::Conic { from: 90.0, .. }));
    assert_eq!(places(&g), [(Some((0.0, 0.0)), 255), (Some((0.0, 25.0)), 255), (Some((0.0, 50.0)), 0), (Some((0.0, 100.0)), 0)]);
}

#[test]
fn colors_hints_and_calc() {
    let g = image("linear-gradient(currentcolor, 30%, rgb(9 0 0 / 50%) calc(100% - 4px), #010000)").unwrap();
    assert_eq!(g.stops[0].color, None);
    assert!(g.stops[1].hint);
    assert_eq!(g.stops[2].color, Some(Color { r: 9, g: 0, b: 0, a: 128 }));
    assert_eq!(g.stops[2].at.map(|l| (l.px(), l.pct())), Some((-4.0, 100.0)));
    assert_eq!(g.stops[3].color.unwrap().r, 1);
}

#[test]
fn what_we_cannot_draw_is_none() {
    for value in [
        "linear-gradient(red)",
        "linear-gradient(90deg, red, 10%)",
        "linear-gradient(red 10deg, blue)",
        "linear-gradient(red min(10px, 5%), blue)",
        "radial-gradient(circle 10%, red, blue)",
        "conic-gradient(red 10px, blue)",
        "-webkit-linear-gradient(top, red, blue)",
        "image-set(a.png 1x)",
        "linear-gradient(red, rgb(1, 2), blue)",
    ] {
        assert_eq!(image(value), None, "{value}");
    }
}

#[test]
fn a_mask_can_be_a_gradient() {
    for name in ["mask-image", "mask"] {
        let (mut side, mut out) = (Side::default(), Vec::new());
        assert!(parse_declaration(name, "linear-gradient(red, blue)", false, &mut side, &mut out));
        assert!(out.iter().any(|d| d.property == Property::MaskImage && matches!(d.value, Value::Grid(_))), "{name}");
    }
}

#[test]
fn the_box_keeps_grid_small() {
    assert!(std::mem::size_of::<Grid>() <= 64, "{}", std::mem::size_of::<Grid>());
}

/// A host keeps its picture when two cascades are `Same`. A `:hover` that only changes a gradient (or a shadow) has to be seen.
#[test]
fn a_new_cascade_with_another_gradient_is_a_paint_change() {
    use crate::cascade::{Change, Origin, RuleSet};
    let style = |css: &str| {
        let mut doc = bare_html::tree::parse("<div>a</div>");
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, css, Origin::Author);
        rules.compute(&doc)
    };
    for (a, b) in [
        ("background-image: linear-gradient(red, blue)", "background-image: linear-gradient(blue, red)"),
        ("box-shadow: 0 0 1px red", "box-shadow: 0 0 1px blue"),
    ] {
        let (before, same, after) = (style(&format!("div {{ {a} }}")), style(&format!("div {{ {a} }}")), style(&format!("div {{ {b} }}")));
        assert_eq!((before.change(&same), before.change(&after)), (Change::Same, Change::Paint), "{a}");
    }
}

#[test]
fn a_negative_radius_is_not_read() {
    for value in ["radial-gradient(-10% 20%, red, blue)", "radial-gradient(20px -5%, red, blue)", "radial-gradient(-4px, red, blue)"] {
        assert_eq!(image(value), None, "{value}");
    }
    // A sum with both signs is known only at the size of the box.
    assert!(image("radial-gradient(calc(50% - 10px) 20%, red, blue)").is_some());
}

#[test]
fn a_gradient_keeps_the_color_space_of_its_mix() {
    use color::{ColorSpaceTag as Space, HueDirection as Hue};
    let mix = |v: &str| image(v).expect(v).mix;
    assert_eq!(mix("linear-gradient(red, blue)"), None);
    assert_eq!(mix("linear-gradient(in srgb, red, blue)"), None);
    assert_eq!(mix("linear-gradient(to right in oklab, red, blue)"), Some((Space::Oklab, Hue::Shorter)));
    assert_eq!(mix("linear-gradient(in oklch longer hue, red, blue)"), Some((Space::Oklch, Hue::Longer)));
    // A modern color makes Oklab the default.
    assert_eq!(mix("linear-gradient(oklch(0.7 0.1 20), blue)"), Some((Space::Oklab, Hue::Shorter)));
    assert_eq!(mix("linear-gradient(in srgb, oklch(0.7 0.1 20), blue)"), None);
    for bad in ["in, red, blue", "in oklab longer hue, red, blue", "in oklch longer, red, blue", "in nothing, red, blue"] {
        assert_eq!(image(&format!("linear-gradient({bad})")), None, "{bad}");
    }
}
