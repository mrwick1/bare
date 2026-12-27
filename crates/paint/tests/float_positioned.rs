//! A positioned box inside a float must paint in the ancestor stacking context, over an earlier
//! absolutely-positioned sibling. The float does not make a stacking context, so its positioned
//! descendants belong to the context of the float's ancestor (CSS 2.1, Appendix E). This is the
//! Gmail toolbar: a `::before` of the toolbar covered the "Labels" button, which sits in a float.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

const W: u32 = 200;
const H: u32 = 100;

fn render(html: &str) -> bare_paint::canvas::Canvas<'static> {
    let mut doc = tree::parse(html);
    let viewport = (W as f32, H as f32);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    bare_css::generated::sync(&mut doc, &styles);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    capture(&doc, &styles, &layout, W, H)
}

const LIME: u32 = 0xff00_ff00;

/// A red absolute overlay fills the stacking root, before a float that holds a lime relative box.
/// The lime box is positioned, so it paints over the red overlay (both positioned, tree order).
#[test]
fn a_positioned_box_in_a_float_paints_over_an_earlier_absolute_sibling() {
    let px = render(
        "<style>body{margin:0} \
         .r{position:relative;height:60px} \
         .o{position:absolute;inset:0;background:#f00} \
         .f{float:left} \
         .b{position:relative;width:60px;height:60px;background:#0f0}</style>\
         <div class=r><div class=o></div><div class=f><div class=b></div></div></div>",
    )
    .pixel(30, 30);
    assert_eq!(px, LIME, "the positioned box in the float must cover the earlier overlay");
}

/// Control: the same tree without the float already paints the lime box over the overlay.
#[test]
fn a_positioned_box_with_no_float_paints_over_an_earlier_absolute_sibling() {
    let px = render(
        "<style>body{margin:0} \
         .r{position:relative;height:60px} \
         .o{position:absolute;inset:0;background:#f00} \
         .b{position:relative;width:60px;height:60px;background:#0f0}</style>\
         <div class=r><div class=o></div><div class=b></div></div>",
    )
    .pixel(30, 30);
    assert_eq!(px, LIME, "the positioned box must cover the earlier overlay");
}

/// The Gmail toolbar shape: the lime box sits under a chain of `z-index: auto` relative boxes, none of
/// them a stacking context. It still paints over the root's absolute overlay (its `::before`).
#[test]
fn a_positioned_box_under_a_relative_chain_paints_over_an_earlier_absolute_sibling() {
    let px = render(
        "<style>body{margin:0} \
         .r{position:relative;height:60px} \
         .o{position:absolute;inset:0;background:#f00} \
         .m{position:relative} \
         .b{position:relative;width:60px;height:60px;background:#0f0}</style>\
         <div class=r><div class=o></div><div class=m><div class=m><div class=b></div></div></div></div>",
    )
    .pixel(30, 30);
    assert_eq!(px, LIME, "the positioned box under a relative chain must cover the overlay");
}

/// The exact Gmail toolbar chain: a `z-index: 3` toolbar with an absolute `::before` overlay, a float
/// inside it, then a `z-index: auto` relative box, then the "Labels" button as a `z-index: 0` stacking
/// context. The button must still paint over the `::before`, which is an earlier positioned sibling in
/// the toolbar's stacking context.
#[test]
fn a_zero_index_button_in_a_float_paints_over_the_toolbar_before() {
    let px = render(
        "<style>body{margin:0} \
         .t{position:relative;z-index:3;height:60px} \
         .t::before{content:\"\";position:absolute;inset:0;background:#f00} \
         .f{float:left} \
         .m{position:relative} \
         .b{position:relative;z-index:0;width:60px;height:60px;background:#0f0}</style>\
         <div class=t><div class=f><div class=m><div class=b></div></div></div></div>",
    )
    .pixel(30, 30);
    assert_eq!(px, LIME, "the z-index:0 button in the float must cover the toolbar ::before");
}

/// The Gmail toolbar uses flex layout. The floated child of a flex container is a flex item.
#[test]
fn a_button_in_nested_flex_items_paints_over_the_toolbar_before() {
    let canvas = render(
        "<style>body{margin:0} #t,.row{display:flex} #t{position:relative;z-index:3} \
         #t::before{content:'';position:absolute;inset:0;background:red} \
         .f{float:left} .group,#button{display:inline-flex;position:relative} \
         #button,.asa{z-index:0} .asa,#asb{position:relative} \
         #asb{width:20px;height:20px;background:lime}</style>\
         <div id=t><div class=row><div class=f><div><div class=row><div class=group>\
         <div id=button><div class=asa><div id=asb></div></div></div></div></div></div></div></div></div>",
    );
    assert_eq!(canvas.pixel(10, 10), LIME);
}

/// A later positioned sibling stays over a bubbled-up positioned descendant of an earlier relative box.
/// The lime sibling comes after the relative wrapper in tree order, so it paints last.
#[test]
fn a_later_sibling_stays_over_a_bubbled_descendant() {
    let px = render(
        "<style>body{margin:0} \
         .r{position:relative;height:60px} \
         .m{position:relative} \
         .red{position:relative;width:60px;height:60px;background:#f00} \
         .b{position:absolute;left:0;top:0;width:60px;height:60px;background:#0f0}</style>\
         <div class=r><div class=m><div class=red></div></div><div class=b></div></div>",
    )
    .pixel(30, 30);
    assert_eq!(px, LIME, "the later absolute sibling must stay over the earlier relative box");
}
