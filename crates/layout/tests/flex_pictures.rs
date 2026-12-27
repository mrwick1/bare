//! Pictures as flex items, with the numbers of Chrome 159: each side goes through the other one, and each step cuts to 1/64 px.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::dom::{Own, Pixels};

const RATIO: Own = Own { w: 0.0, h: 0.0, ratio: 1000.0 / 997.517 };
const FILE: Own = Own { w: 40.3, h: 20.7, ratio: 40.3 / 20.7 };

/// The left edge and the size of a picture in a flex container of 300 px at 4 px.
fn item(own: Own, container: &str, css: &str) -> (f32, f32, f32) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:4px'><div style='display:flex;width:300px;{container}'><img style='{css}'></div>"));
    let (mut img, mut stack) = (None, vec![doc.root()]);
    while let Some(n) = stack.pop() {
        if doc.is_html(n, "img") {
            img = Some(n);
        }
        stack.extend(doc.children(n));
    }
    let img = img.expect("a picture");
    doc.set_image(img, Some((41, 21, Pixels::vector((41, 21), own, "".into(), |_, _, _| Vec::new()))));
    let mut rules = RuleSet::new((1280.0, 900.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (1280.0, 900.0));
    let r = layout.fragments.iter().find(|f| f.node == img).expect("a box").rect;
    (r.x, r.w, r.h)
}

const COLUMN: &str = "flex-direction:column;align-items:center";
const ROW: &str = "align-items:center";

#[test]
fn a_column_item_with_only_a_ratio_has_a_size() {
    assert_eq!(item(RATIO, COLUMN, ""), (4.0, 299.984375, 299.25));
    assert_eq!(item(RATIO, COLUMN, "max-width:50%"), (79.0, 149.984375, 149.625));
    assert_eq!(item(RATIO, "flex-direction:column", "max-height:50px;margin:auto"), (128.9375, 50.109375, 50.0));
    assert_eq!(item(RATIO, "flex-direction:column", "max-height:50px"), (4.0, 300.0, 50.0));
}

#[test]
fn the_width_of_a_column_item_comes_from_its_height() {
    assert_eq!(item(FILE, COLUMN, ""), (133.859375, 40.265625, 20.6875));
    assert_eq!(item(FILE, COLUMN, "max-width:33px"), (137.515625, 32.96875, 16.9375));
    assert_eq!(item(FILE, COLUMN, "height:33px"), (121.875, 64.234375, 33.0));
}

#[test]
fn the_height_of_a_row_item_comes_from_its_width() {
    assert_eq!(item(FILE, ROW, ""), (4.0, 40.265625, 20.671875));
    assert_eq!(item(FILE, ROW, "max-width:33px"), (4.0, 33.0, 16.9375));
    assert_eq!(item(FILE, ROW, "max-height:13px"), (4.0, 25.296875, 12.984375));
    assert_eq!(item(FILE, ROW, "flex:1;max-height:30px"), (4.0, 300.0, 30.0));
    assert_eq!(item(FILE, ROW, "aspect-ratio:3/1"), (4.0, 40.265625, 13.421875));
    assert_eq!(item(FILE, ROW, "aspect-ratio:3/1;height:20px"), (4.0, 60.0, 20.0));
    assert_eq!(item(RATIO, ROW, ""), (4.0, 300.0, 299.25));
    assert_eq!(item(FILE, ROW, "padding:3px;border:1px solid;box-sizing:border-box;max-width:33px"), (4.0, 33.0, 20.828125));
}

#[test]
fn auto_margins_are_cut_to_a_64th() {
    assert_eq!(item(FILE, ROW, "margin-left:auto;margin-right:auto").0, 133.875);
}
