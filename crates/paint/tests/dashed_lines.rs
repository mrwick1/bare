//! The dots and dashes of a border, with the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The first row (or column) of pixels of a border of `#777`, `len` pixels long.
fn side(border: &str, len: usize, down: bool) -> Vec<u32> {
    let (edge, size) = if down { ("left", format!("height:{len}px;width:20px")) } else { ("top", format!("width:{len}px;height:20px")) };
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'><div style='box-sizing:border-box;{size};border-{edge}:{border} #777'></div>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    (0..len as u32).map(|i| if down { c.pixel(0, i) } else { c.pixel(i, 0) } & 255).collect()
}

/// Where the ink of a side starts and how long it is.
fn runs(border: &str, len: usize) -> Vec<(usize, usize)> {
    let row = side(border, len, false);
    assert_eq!(row, side(border, len, true), "{border} {len}: a column is as a row");
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, _) in row.iter().enumerate().filter(|(_, v)| **v == 0x77) {
        match out.last_mut() {
            Some((at, n)) if *at + *n == i => *n += 1,
            _ => out.push((i, 1)),
        }
    }
    assert!(row.iter().all(|v| [0x77, 255].contains(v)), "{row:?}");
    out
}

#[test]
fn square_dots_are_whole_pixels_with_a_dot_at_each_end() {
    assert_eq!(runs("1px dotted", 14), [(0, 2), (3, 1), (5, 1), (7, 1), (9, 1), (11, 1), (13, 1)]);
    assert_eq!(runs("2px dotted", 23), [(0, 2), (5, 2), (9, 2), (13, 2), (17, 2), (21, 2)]);
    assert_eq!(runs("2px dotted", 32), [(0, 2), (3, 2), (7, 2), (11, 2), (15, 2), (19, 2), (23, 2), (27, 2), (30, 2)]);
    assert_eq!(runs("3px dotted", 24), [(0, 4), (7, 3), (13, 3), (20, 4)]);
    assert_eq!(runs("3px dotted", 29), [(0, 3), (7, 3), (13, 3), (19, 3), (26, 3)]);
}

#[test]
fn a_dash_covers_a_part_of_a_pixel() {
    let near = |got: Vec<u32>, want: &[u32]| assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= 1), "{got:?}\n{want:?}");
    let (on, no) = (0x77, 255);
    near(side("1px dashed", 14, false), &[on, on, on, no, no, 187, on, on, 187, no, no, on, on, on]);
    let two = [on, on, on, on, on, on, no, no, 186, on, on, on, on, on, 186, no, no, on, on, on, on, on, on];
    near(side("2px dashed", 23, false), &two);
    near(side("2px dashed", 23, true), &two);
    // Too short for two dashes: all of it is smaller, or there is no gap.
    near(side("3px dashed", 14, false), &[on, on, on, on, on, 173, no, no, 173, on, on, on, on, on]);
    near(side("4px dashed", 14, false), &[on; 14]);
}
