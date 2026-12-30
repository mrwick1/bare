//! `hits_scrolled` with the `extents` of the boxes gives the same list as the walk over all the boxes.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::{Scroll, hit};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

const STYLES: [&str; 24] = [
    "position:relative;left:60px;top:-30px",
    "position:absolute;left:150px;top:90px;z-index:3",
    "position:absolute;right:-40px;top:10px;z-index:-1",
    "position:fixed;right:5px;bottom:20px",
    "position:fixed;left:20px;top:5px;z-index:2",
    "position:sticky;top:0",
    "transform:rotate(90deg)",
    "transform:translate(80px,-40px)",
    "transform:scale(2)",
    "overflow:hidden;height:40px",
    "overflow:auto;height:50px;width:120px",
    "float:left;width:70px",
    "float:right;margin-top:-25px",
    "margin-left:-50px",
    "margin-top:-60px",
    "opacity:0.5",
    "display:flex",
    "display:inline-block",
    "display:inline",
    "display:grid",
    "pointer-events:none",
    "visibility:hidden",
    "height:0",
    "box-shadow:0 0 9px red;border:7px solid",
];

const LEAVES: [&str; 6] = [
    "some words of text",
    "<input value=x>",
    "<svg width=60 height=40 style='overflow:visible'><rect x=30 y=20 width=80 height=50 /><g transform='translate(-40 0)'><circle cx=9 cy=9 r=9 /></g></svg>",
    "<a class=p>link</a>",
    "<ul><li>item</li></ul>",
    "<table><tr><td>a<td style='position:relative;top:40px'>b</table>",
];

fn node(r: &mut Rng, depth: usize, out: &mut String) {
    let (a, b) = (STYLES[r.below(STYLES.len())], STYLES[r.below(STYLES.len())]);
    // Half of the boxes have no style of their own, so the boxes that move are not all of the page.
    let style = match r.below(4) {
        0 | 1 => String::new(),
        2 => a.into(),
        _ => format!("{a};{b}"),
    };
    out.push_str(&format!("<div style='{style}'>"));
    for _ in 0..1 + r.below(3) {
        if depth == 0 || r.below(4) == 0 { out.push_str(LEAVES[r.below(LEAVES.len())]) } else { node(r, depth - 1, out) }
    }
    out.push_str("</div>");
}

#[test]
fn the_bounds_change_no_answer() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let view = (300.0, 200.0);
    let mut many = 0;
    for round in 0..600 {
        let mut html = String::from("<style>body{margin:0}.p::before{content:'>';position:absolute;left:200px}</style>");
        for _ in 0..1 + round % 3 {
            node(&mut r, 3, &mut html);
        }
        let mut doc = tree::parse(&html);
        let mut rules = RuleSet::new(view);
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        for source in bare_css::cascade::sources(&doc, view) {
            if let Source::Inline(text) = source {
                rules.add(&mut doc, &text, Origin::Author);
            }
        }
        let styles = rules.compute(&doc);
        let layout = bare_layout::layout(&doc, &styles, view);
        let areas = bare_layout::scroll::areas(&doc, &styles, &layout);
        let mut ext = Vec::new();
        bare_paint::display::extents(&styles, &layout, &mut ext);
        for y in [0.0, 37.0, 150.4] {
            let mut scroll = Scroll { y, ..Default::default() };
            for a in &areas.list {
                scroll.nodes.insert(a.node, (0.0, r.below(30) as f32));
            }
            for _ in 0..60 {
                let (px, py) = (r.below(600) as f32 / 2.0, r.below(400) as f32 / 2.0);
                let all = hit::hits_scrolled(&doc, &styles, &layout, &areas, &scroll, None, px, py);
                let fast = hit::hits_scrolled(&doc, &styles, &layout, &areas, &scroll, Some(&ext), px, py);
                assert_eq!(fast, all, "round {round}, scroll {y}, point {px} {py}: {html}");
                many += usize::from(all.len() > 3);
            }
        }
    }
    assert!(many > 2000, "the points hit too few boxes: {many}");
}

#[test]
fn a_fixed_box_in_a_clipping_box_away_from_the_point_keeps_its_place() {
    // #c clips and is far from the point, but the fixed #f in it is painted with it: under #o, which comes later.
    let html = "<style>body{margin:0}</style><div id=c style='overflow:hidden;height:20px'><div id=f style='position:fixed;left:0;top:100px;width:50px;height:50px'></div></div>\
        <div id=o style='position:absolute;left:0;top:100px;width:50px;height:50px'></div>";
    let view = (300.0, 200.0);
    let mut doc = tree::parse(html);
    let mut rules = RuleSet::new(view);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, view);
    let areas = bare_layout::scroll::areas(&doc, &styles, &layout);
    let mut ext = Vec::new();
    bare_paint::display::extents(&styles, &layout, &mut ext);
    let at = |e| hit::hits_scrolled(&doc, &styles, &layout, &areas, &Scroll::default(), e, 10.0, 110.0);
    assert_eq!(at(Some(&ext)), at(None));
}
