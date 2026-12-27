//! Color functions with math or with an origin color. The numbers come from Chrome 159.

use crate::color::Color;
use crate::values::{Side, Value, parse_declaration};

fn parsed(text: &str) -> Option<[u8; 4]> {
    let (mut side, mut out) = (Side::default(), Vec::new());
    parse_declaration("color", text, false, &mut side, &mut out);
    match out.first()?.value {
        Value::Color(Color { r, g, b, a }) => Some([r, g, b, a]),
        _ => None,
    }
}

#[test]
fn the_channels_of_an_origin_color() {
    for (text, want) in [
        ("rgb(from red r g calc(b + 400))", [255, 0, 255, 255]),
        ("oklch(from red l c calc(h + 180))", [0, 169, 219, 255]),
        ("hsl(from #2563eb h s calc(l + 20))", [130, 166, 244, 255]),
        ("rgb(from #2563eb r g b / 50%)", [37, 99, 235, 128]),
        ("RGB(FROM #2563eb R G B / 0)", [37, 99, 235, 0]),
        ("color(from red srgb g r b)", [0, 255, 0, 255]),
        ("lab(from #2563eb l calc(a * 2) b)", [108, 82, 235, 255]),
        ("oklab(from #2563eb calc(l * 1.2) a b)", [69, 135, 255, 255]),
        ("rgb(from color-mix(in srgb, red, blue) r g b)", [128, 0, 128, 255]),
        ("hwb(from #2563eb h 20% b)", [51, 109, 235, 255]),
        ("rgb(from rgb(1 2 3 / .5) b g r / alpha)", [3, 2, 1, 128]),
        ("oklch(from #2563eb calc(l - .1) c h)", [4, 66, 200, 255]),
        ("rgb(from rgb(from red g r b) r g b)", [0, 255, 0, 255]),
    ] {
        let got = parsed(text).unwrap_or_else(|| panic!("{text}"));
        assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1), "{text}: {got:?}, not {want:?}");
    }
}

#[test]
fn math_in_a_color() {
    assert_eq!(parsed("rgb(calc(10 * 5) 20 30)"), Some([50, 20, 30, 255]));
    assert_eq!(parsed("rgb(calc(10 * 5), 20, 30, calc(1 / 4))"), Some([50, 20, 30, 64]));
    assert_eq!(parsed("rgb(clamp(0, 300, 200) min(20, 30) max(1, 2, 3))"), Some([200, 20, 3, 255]));
    assert_eq!(parsed("hsl(calc(60deg * 2) 100% 25% / calc(50% + 50%))"), Some([0, 128, 0, 255]));
}

#[test]
fn what_is_not_a_color() {
    for text in ["rgb(from red r g)", "rgb(from red r g b b)", "rgb(from red l c h)", "rgb(from red, r, g, b)", "rgb(from)", "rgb(from red)", "rgb(calc(1 +) 2 3)", "rgb(calc(1 2) 2 3)", "rgb(r g calc(b))", "rgb(calc(1), 2 3)", "hsl(from red 10% s l)", "color(from red hsl h s l)"] {
        assert_eq!(parsed(text), None, "{text}");
    }
    assert_eq!(parsed(&format!("rgb({}1{} 2 3)", "calc(".repeat(5000), ")".repeat(5000))), None);
}
