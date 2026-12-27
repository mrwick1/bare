//! Disabled controls and the arrow of a `<select>`: the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The red part of the pixels of `body` on a black page of 80 by 40, as rows.
fn page(body: &str) -> Vec<Vec<u32>> {
    let mut doc = bare_html::tree::parse(&format!(
        "<!doctype html><body style='margin:0;background:#000'>{body}"
    ));
    let mut rules = RuleSet::new((80.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body * { position: absolute; left: 10px; top: 10px; margin: 0; box-sizing: border-box }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (80.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 80, 40);
    (0..40).map(|y| (0..80).map(|x| c.pixel(x, y) >> 16 & 255).collect()).collect()
}

#[test]
fn a_disabled_control_lets_the_page_through() {
    let p = page("<input disabled style='width:60px;height:20px'>");
    // Skia moves the white one half of a pixel to the right and down: the border has less light at the left and at the top.
    assert_eq!((p[20][10], p[20][11], p[20][69]), (47, 166, 147));
    assert_eq!((p[10][40], p[29][40]), (47, 147));
    assert_eq!((&p[10][10..14], &p[12][10..12]), (&[0, 39, 46, 47][..], &[147, 166][..]));
    let p = page("<button disabled style='width:60px;height:20px'></button>");
    assert_eq!((p[20][10], p[20][11], p[20][69]), (70, 95, 70));
    let p = page("<select disabled style='width:60px;height:20px'></select>");
    assert_eq!((p[20][10], p[20][11], p[20][69]), (33, 116, 103));
    let p = page("<input type=checkbox checked disabled style='width:20px;height:20px'>");
    assert_eq!(p[16][14], 152);
}

#[test]
fn a_select_has_an_arrow_also_when_the_page_styles_it() {
    let arrow = |css: &str| {
        let p = page(&format!("<select style='width:60px;height:20px;background:#fff;color:#000;{css}'></select>"));
        let dark: Vec<usize> = (12..68).filter(|&x| (14..26).any(|y| p[y][x] < 60)).collect();
        (dark.first().copied(), dark.last().copied())
    };
    let plain = arrow("");
    assert!(plain.0.is_some_and(|x| (56..60).contains(&x)) && plain.1.is_some_and(|x| (63..67).contains(&x)), "{plain:?}");
    assert_eq!(arrow("border-radius:4px"), plain);
    assert_eq!(arrow("appearance:none"), (None, None));
    assert!(arrow("direction:rtl").1.is_some_and(|x| x < 24), "at the left for text from right to left");
}
