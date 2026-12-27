//! An inline box on more than one line is cut at the ends of the lines (`box-decoration-break: slice`): no edge and no round corner there.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_css::values::Property;
use bare_layout::fragment::{Fragment, Kind as FragmentKind};

/// The colors of the page at the corners of each piece of the `<u>`: left top, right top.
fn corners(style: &str) -> Vec<[u32; 2]> {
    let html = format!("<!doctype html><body style='margin:4px;font:16px/30px sans-serif;width:60px'><u style='text-decoration:none;color:transparent;background:#00f;{style}'>one two three four</u>");
    let mut doc = bare_html::tree::parse(&html);
    let mut rules = RuleSet::new((120.0, 160.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (120.0, 160.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 120, 160);
    let blue = |f: &&Fragment| f.kind == FragmentKind::Box && styles.style(f.node).is_some_and(|s| s.color(Property::BackgroundColor).b == 255);
    let pieces = layout.fragments.iter().filter(blue);
    let at = |x: f32, y: f32| c.pixel(x as u32, y as u32) & 0xff_ffff;
    pieces.map(|f| [at(f.rect.x.round(), f.rect.y.round()), at((f.rect.x + f.rect.w).round() - 1.0, f.rect.y.round())]).collect()
}

const BLUE: u32 = 0xff;

#[test]
fn only_the_ends_of_the_box_are_round() {
    let all = corners("border-radius:8px");
    assert!(all.len() > 2, "{all:x?}");
    let (first, last) = (all[0], all[all.len() - 1]);
    assert!(first[0] != BLUE && last[1] != BLUE, "{all:x?}");
    assert!(first[1] == BLUE && last[0] == BLUE, "{all:x?}");
    assert!(all[1..all.len() - 1].iter().all(|p| *p == [BLUE; 2]), "{all:x?}");
}

#[test]
fn a_cut_has_no_border() {
    let all = corners("border:solid red;border-width:0 3px");
    let n = all.len();
    let red = 0xff_0000;
    assert!(all.iter().enumerate().all(|(i, p)| (p[0] == red) == (i == 0) && (p[1] == red) == (i == n - 1)), "{all:x?}");
}
