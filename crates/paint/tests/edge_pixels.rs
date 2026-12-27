//! The last pixels of a gradient, `dotted` lines of text, and the line above a text: the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The red part of the pixels of `body` on a black page of 120 by 60, as rows.
fn page(body: &str) -> Vec<Vec<u32>> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;background:#000;color:#fff'>{body}"));
    let mut rules = RuleSet::new((120.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "div, p { position: absolute; left: 10px; top: 10px; margin: 0 }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (120.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 120, 60);
    (0..60).map(|y| (0..120).map(|x| c.pixel(x, y) >> 16 & 255).collect()).collect()
}

#[test]
fn a_gradient_covers_a_part_of_its_last_pixel() {
    // 20.75 px go to 21 whole pixels. The gradient keeps its length when it has a size of its own.
    let p = page("<div style='width:30px;height:30px;background:linear-gradient(#fff,#fff) 0 0/20.75px 20.75px no-repeat'></div>");
    assert_eq!((p[15][29], p[15][30], p[15][31]), (255, 192, 0));
    assert_eq!((p[29][15], p[30][15], p[31][15]), (255, 192, 0));
}

/// The rows of `p` that have light, with the first 9 pixels of each from its first light one.
fn lines(p: &[Vec<u32>]) -> Vec<(usize, Vec<u32>)> {
    let rows = p.iter().enumerate();
    rows.filter_map(|(y, row)| row.iter().position(|&v| v > 0).map(|x| (y, row[x..x + 9].to_vec()))).collect()
}

#[test]
fn a_dotted_line_is_as_thick_as_a_tenth_of_the_text() {
    // 1.6 px: 0.8 of two rows. The dots count from 2 px.
    let text = "<p style='font-size:16px;text-decoration:underline;color:transparent;text-decoration-color:#fff;text-decoration-style:";
    let dots = lines(&page(&format!("{text}dotted'>nnnnnnn</p>")));
    assert_eq!(dots.len(), 2);
    assert!(dots.iter().all(|(_, row)| *row == [205, 205, 0, 0, 205, 205, 0, 0, 205]), "{dots:?}");
    // An own thickness goes to whole pixels.
    let two = lines(&page(&format!("{text}dotted;text-decoration-thickness:1.6px'>nnnnnnn</p>")));
    assert!(two.len() == 2 && two.iter().all(|(_, row)| *row == [255, 255, 0, 0, 255, 255, 0, 0, 255]), "{two:?}");
}

#[test]
fn an_overline_is_above_the_text_box() {
    let p = page("<p style='line-height:normal;font-size:30px;text-decoration:overline;color:transparent;text-decoration-color:#fff'>nnnn</p>");
    assert_eq!(lines(&p).iter().map(|l| l.0).collect::<Vec<_>>(), [7, 8, 9]);
}

#[test]
fn an_abbreviation_with_a_title_has_dots() {
    assert_eq!(lines(&page("<p style='color:#fff'><abbr title=a>&nbsp;&nbsp;&nbsp;&nbsp;</abbr></p>")).len(), 2);
    assert_eq!(lines(&page("<p style='color:#fff'><abbr>&nbsp;&nbsp;&nbsp;&nbsp;</abbr></p>")).len(), 0);
}
