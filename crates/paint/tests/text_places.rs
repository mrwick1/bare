//! Where paint puts the parts of a text with tabs, underlines and gradient markers.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::canvas::Canvas;
use bare_paint::Painter;

/// The columns and the rows of the pixels that `is` takes, on a page of 300 by 100.
fn ink(html: &str, is: impl Fn(u32) -> bool) -> (Vec<usize>, Vec<usize>) {
    let mut doc = tree::parse(&format!("<style>body, pre, ul {{ margin: 0 }}</style>{html}"));
    let viewport = (300.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(300, 100);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    let px = canvas.pixels.to_vec();
    let on = |x: usize, y: usize| is(px[y * 300 + x]);
    ((0..300).filter(|&x| (0..100).any(|y| on(x, y))).collect(), (0..100).filter(|&y| (0..300).any(|x| on(x, y))).collect())
}

fn dark(p: u32) -> bool {
    (p >> 8 & 0xff) < 100
}

#[test]
fn a_tab_goes_to_the_next_stop() {
    // A stop each 50 pixels: `b` starts at 50 and `c` at 150.
    let (x, _) = ink("<pre style='tab-size:50px;font-size:16px'>a\tb\t\tc</pre>", dark);
    let starts: Vec<usize> = x.iter().enumerate().filter(|(i, v)| *i == 0 || x[i - 1] + 5 < **v).map(|(_, v)| *v).collect();
    assert!(starts.len() == 3 && (50..54).contains(&starts[1]) && (150..154).contains(&starts[2]), "{starts:?}");
}

#[test]
fn an_underline_is_a_tenth_of_the_font_size() {
    for (size, thick) in [(16, 1), (28, 2), (64, 6)] {
        let (_, y) = ink(&format!("<div style='font-size:{size}px;color:transparent;text-decoration:underline;text-decoration-color:black'>mm</div>"), dark);
        assert_eq!(y.len(), thick, "{size}");
    }
}

#[test]
fn a_gradient_is_a_square_marker() {
    let (x, y) = ink("<ul style='list-style-image:linear-gradient(red,red);font-size:16px;color:blue'><li>a</ul>", |p| p == 0xffff_0000);
    assert!(x.len() == y.len() && (8..=9).contains(&x.len()) && x[x.len() - 1] == 40 - 8, "{x:?} {y:?}");
}
