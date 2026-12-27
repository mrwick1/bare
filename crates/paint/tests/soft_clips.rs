//! Shapes in a clip with soft edges, against Chrome 159. Skia fills a small shape in another way when such a clip is in the raster tile.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The red part of 26 pixels from `x` on, in the rows `ys`.
fn rows<const N: usize>(body: &str, x: u32, ys: [u32; N]) -> [Vec<u32>; N] {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'>{body}"));
    let mut rules = RuleSet::new((240.0, 280.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (240.0, 280.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 240, 280);
    ys.map(|y| (x..x + 26).map(|x| c.pixel(x, y) >> 16 & 255).collect())
}

/// A clip with a side 0.3 px from a whole pixel: coverage under 8 is nothing, and over 247 is all.
#[test]
fn a_clip_off_the_pixels_leaves_out_the_faint_edges() {
    let html = r##"<div style="position:absolute;left:60px;top:20px;width:30px;height:30px;clip-path:inset(.3px)"><svg viewBox="0 0 30 30" style="position:absolute;left:0px;top:0px;width:30px;height:30px"><path d="M2 14C2 4 12 1 15 6C18 1 28 4 27 14C26 22 18 26 15 29C11 25 3 22 2 14Z" fill="#246"/></svg></div>"##;
    assert_eq!(rows(html, 60, [24]), [
        vec![255, 255, 255, 255, 255, 255, 210, 98, 34, 34, 34, 34, 34, 96, 242, 237, 91, 34, 34, 34, 34, 34, 113, 229, 255, 255],
    ]);
}

/// 0.1 px from a whole pixel is less than 1/8.
#[test]
fn a_clip_near_the_pixels_changes_nothing() {
    let html = r##"<div style="position:absolute;left:100px;top:20px;width:30px;height:30px;clip-path:inset(.1px)"><svg viewBox="0 0 30 30" style="position:absolute;left:0px;top:0px;width:30px;height:30px"><path d="M2 14C2 4 12 1 15 6C18 1 28 4 27 14C26 22 18 26 15 29C11 25 3 22 2 14Z" fill="#246"/></svg></div>"##;
    assert_eq!(rows(html, 100, [24]), [
        vec![255, 255, 255, 255, 255, 255, 210, 98, 35, 34, 34, 34, 34, 96, 242, 237, 91, 34, 34, 34, 34, 39, 113, 229, 255, 255],
    ]);
}

/// The region starts 10% of the shape above it. That is under the control points of the curves, so Skia cuts these there.
#[test]
fn the_region_of_a_mask_cuts_the_curves() {
    let html = r##"<svg viewBox="0 0 30 30" style="position:absolute;left:140px;top:20px;width:28px;height:28px"><mask id="a"><rect width="30" height="30" fill="#fff"/></mask><g mask="url(#a)"><path d="M2 14C2 4 12 1 15 6C18 1 28 4 27 14C26 22 18 26 15 29C11 25 3 22 2 14Z" fill="#246"/></g></svg>"##;
    assert_eq!(rows(html, 140, [23, 24]), [
        vec![255, 255, 255, 255, 255, 255, 255, 240, 197, 155, 173, 218, 255, 255, 255, 255, 217, 171, 159, 204, 247, 255, 255, 255, 255, 255],
        vec![255, 255, 255, 255, 255, 255, 124, 34, 34, 34, 34, 34, 86, 236, 231, 79, 34, 34, 34, 34, 42, 157, 255, 255, 255, 255],
    ]);
}

/// 14.6 units are 13.6 px: the region ends at 14.
#[test]
fn the_region_of_a_mask_ends_at_a_whole_pixel() {
    let html = r##"<svg viewBox="0 0 30 30" style="position:absolute;left:180px;top:20px;width:28px;height:28px"><mask id="b" maskUnits="userSpaceOnUse" x="0" y="0" width="14.6" height="29.5"><rect width="30" height="30" fill="#fff"/></mask><g mask="url(#b)"><path d="M2 14C2 4 12 1 15 6C18 1 28 4 27 14C26 22 18 26 15 29C11 25 3 22 2 14Z" fill="#246"/></g></svg>"##;
    assert_eq!(rows(html, 180, [26, 30]), [
        vec![255, 255, 255, 237, 58, 34, 34, 34, 34, 34, 34, 34, 34, 34, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        vec![255, 255, 66, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
    ]);
}

/// The box is a clip, and the ring is a square with a hole that is drawn in it.
#[test]
fn a_ring_inside_a_round_box() {
    let html = r##"<div style="position:absolute;left:20px;top:60px;width:60px;height:30px;border-radius:15px;box-shadow:inset 0 0 0 1px #246"></div>"##;
    assert_eq!(rows(html, 20, [60, 61, 62]), [
        vec![255, 255, 255, 255, 255, 255, 255, 255, 255, 239, 178, 118, 82, 60, 42, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34],
        vec![255, 255, 255, 255, 255, 255, 255, 243, 131, 37, 89, 154, 204, 224, 248, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        vec![255, 255, 255, 255, 255, 254, 171, 53, 125, 236, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
    ]);
}

/// The raster tile ends at 254.
#[test]
fn a_rectangle_that_a_tile_cuts_keeps_its_sides() {
    let html = r##"<svg viewBox="0 0 30 30" style="position:absolute;left:20px;top:240px;width:30px;height:30px"><path d="M4 4H9.3V20.6H4Z" fill="#246"/></svg>"##;
    assert_eq!(rows(html, 20, [254, 255, 260]), [
        vec![255, 255, 255, 255, 34, 34, 34, 34, 34, 189, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        vec![255, 255, 255, 255, 34, 34, 34, 34, 34, 189, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
        vec![255, 255, 255, 255, 122, 122, 122, 122, 122, 216, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255],
    ]);
}
