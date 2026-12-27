//! The soft edges of SVG shapes with a gradient. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_paint::canvas::Canvas;

fn draw(shape: &str) -> Canvas<'static> {
    let mut doc = bare_html::tree::parse(&format!(
        "<!doctype html><body style='margin:0'><svg style='position:absolute;left:0;top:0' width=100 height=100><defs>
        <linearGradient id=a gradientUnits=userSpaceOnUse x1=0 y1=0 x2=20 y2=0><stop stop-color=#000 /><stop offset=1 stop-color=#00f /></linearGradient>
        <linearGradient id=b x1=0 y1=0 x2=1 y2=1><stop stop-color=#e40 /><stop offset=1 stop-color=#04e /></linearGradient></defs>{shape}</svg>"
    ));
    let mut rules = RuleSet::new((100.0, 100.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (100.0, 100.0));
    bare_paint::capture(&doc, &styles, &layout, 100, 100)
}

fn near(c: &Canvas, at: impl Iterator<Item = (u32, u32)>, want: &[u32]) {
    for ((x, y), &want) in at.zip(want) {
        let is = c.pixel(x, y) & 0xff_ffff;
        assert!([16, 8, 0].iter().all(|k| (is >> k & 255).abs_diff(want >> k & 255) <= 2), "{x} {y}: {is:06x}, Chrome has {want:06x}");
    }
}

#[test]
fn a_filled_path() {
    let c = draw("<path d='M2 2L18 7L5 17Z' fill='url(#a)'/>");
    near(&c, (2..15).map(|x| (x, 10)), &[0xffffff, 0xb7b7c4, 0x000039, 0x000047, 0x000052, 0x000060, 0x00006c, 0x00007a, 0x000085, 0x000093, 0x0303a0, 0x8787d8, 0xfefeff]);
}

#[test]
fn a_stroked_circle() {
    let c = draw("<circle cx=40 cy=40 r=30.3 fill=none stroke-width=6 stroke='url(#b)'/>");
    near(&c, (6..14).map(|x| (x, 40)), &[0xedcfcc, 0xb64439, 0xb3443a, 0xb2443c, 0xb0443e, 0xae4441, 0xc17372, 0xffffff]);
}

#[test]
fn a_rectangle_at_half_a_pixel() {
    let c = draw("<rect x=5.5 y=5.3 width=50 height=40 fill='url(#b)'/>");
    near(&c, [4, 5, 6, 54, 55, 56].into_iter().map(|x| (x, 20)), &[0xffffff, 0xe0a196, 0xbe442f, 0x4c44a2, 0xa4a1d2, 0xffffff]);
    near(&c, [4, 5, 6, 44, 45, 46].into_iter().map(|y| (30, y)), &[0xffffff, 0xc97c76, 0xaf443f, 0x3e44b0, 0xc4c7e8, 0xffffff]);
}

#[test]
fn a_stop_keeps_its_opacity_as_it_is() {
    // .1 of 255 is 25.5: not cut to 26 before the color is mixed.
    let c = draw("<linearGradient id=o><stop stop-opacity=.1 /><stop offset=1 stop-opacity=.1 /></linearGradient><rect width=50 height=50 fill='url(#o)'/>");
    assert_eq!(c.pixel(20, 20) & 0xff_ffff, 0xe6_e6e6);
}
