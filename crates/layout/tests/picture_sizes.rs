//! The sizes of pictures, as Chrome 159 gives them: a side that comes from the other one is cut to 1/64 px, and a width that is not the picture's
//! own goes through the height and back. An SVG file with only a `viewBox` is as wide as its room.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::dom::{Document, NodeId, Own, Pixels};

fn all(doc: &Document, tag: &str) -> Vec<NodeId> {
    let (mut out, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(n) = stack.pop() {
        if doc.is_html(n, tag) {
            out.push(n);
        }
        let at = stack.len();
        stack.extend(doc.children(n));
        stack[at..].reverse();
    }
    out
}

fn size(own: (f32, f32, f32), html: &str, css: &str) -> (f32, f32) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'>{}", html.replace("IMG", &format!("<img style='vertical-align:top;{css}'>"))));
    let img = all(&doc, "img")[0];
    let (w, h) = (own.0.max(1.0) as u32, own.1.max(1.0) as u32);
    let own = Own { w: own.0, h: own.1, ratio: own.2 };
    doc.set_image(img, Some((w, h, Pixels::vector((w, h), own, "".into(), |_, _, _| Vec::new()))));
    let mut rules = RuleSet::new((1265.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (1265.0, 600.0));
    let f = layout.fragments.iter().find(|f| f.node == img).expect("a box");
    (f.rect.w, f.rect.h)
}

const LOGO: (f32, f32, f32) = (65.812, 58.0, 65.812 / 58.0);
const RATIO: (f32, f32, f32) = (0.0, 0.0, 65.812 / 58.0);

#[test]
fn a_side_is_cut_to_a_64th() {
    let raster = (66.0, 58.0, 66.0 / 58.0);
    assert_eq!(size(raster, "<div style='width:65px'>IMG</div>", "max-width:100%"), (64.984375, 57.109375));
    assert_eq!(size(raster, "<div style='width:101px'>IMG</div>", "max-width:100%"), (66.0, 58.0));
    assert_eq!(size(raster, "<div style='width:101px'>IMG</div>", "width:100%"), (101.0, 88.75));
    assert_eq!(size(raster, "IMG", "max-height:33px"), (37.546875, 33.0));
    assert_eq!(size(raster, "IMG", "max-height:33px;max-width:37px"), (36.96875, 32.5));
    assert_eq!(size(raster, "IMG", "min-width:701px"), (701.0, 616.015625));
    assert_eq!(size(raster, "<div style='width:101.3px'>IMG</div>", "width:100%;aspect-ratio:16/9"), (101.296875, 56.96875));
}

#[test]
fn the_size_of_a_file_is_not_rounded() {
    assert_eq!(size(LOGO, "IMG", ""), (65.796875, 58.0));
    assert_eq!(size(LOGO, "<div style='width:65px'>IMG</div>", "max-width:100%"), (64.984375, 57.28125));
}

#[test]
fn a_file_with_only_a_ratio_fills_its_room() {
    assert_eq!(size(RATIO, "<div style='width:200px'>IMG</div>", ""), (199.984375, 176.25));
    assert_eq!(size(RATIO, "<div style='width:200px;display:flex'>IMG</div>", ""), (200.0, 176.25));
    assert_eq!(size(RATIO, "<div style='width:200px'>IMG</div>", "max-height:20px"), (22.6875, 20.0));
    assert_eq!(size(RATIO, "<div style='float:left'>IMG</div>", ""), (0.0, 0.0));
}

#[test]
fn a_file_with_no_ratio_has_two_sides_of_its_own() {
    let free = (300.0, 150.0, 0.0);
    assert_eq!(size(free, "<div style='width:200px'>IMG</div>", "max-width:100px"), (100.0, 150.0));
    assert_eq!(size(free, "<div style='width:200px'>IMG</div>", "height:20px"), (300.0, 20.0));
    assert_eq!(size(free, "<div style='width:200px'>IMG</div>", "width:60px"), (60.0, 150.0));
}

#[test]
fn an_svg_in_an_svg_has_no_box() {
    let mut doc = bare_html::tree::parse("<!doctype html><svg width=60 height=60><svg x=10><path d='M0 0h40v40z'/></svg></svg>");
    let mut rules = bare_css::cascade::RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, bare_css::cascade::UA_CSS, bare_css::cascade::Origin::UserAgent);
    rules.add(&mut doc, "svg{display:block}", bare_css::cascade::Origin::Author);
    let styles = rules.compute(&doc);
    let svg = doc.find_atom("svg");
    let layout = bare_layout::layout(&doc, &styles, (800.0, 600.0));
    let n = layout.fragments.iter().filter(|f| matches!(*doc.data(f.node), bare_html::dom::NodeData::Element { name, .. } if Some(name) == svg)).count();
    assert_eq!(n, 1);
}
