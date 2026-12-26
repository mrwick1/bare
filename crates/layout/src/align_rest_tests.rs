//! Where a box out of the flow rests in a flex or grid container when it has no offsets. The numbers come from Chrome.

use crate::block::tests::rect;

const CSS: &str = "body { margin: 0 } .r { position: relative; width: 300px; height: 60px } #x { position: absolute; width: 100px; height: 20px }";

fn at(container: &str, own: &str) -> (f32, f32) {
    let r = rect(&format!("<div class=r style='{container}'><div id=x style='{own}'></div></div>"), CSS, "x");
    (r.x, r.y)
}

#[test]
fn a_flex_container_aligns_a_box_out_of_the_flow() {
    assert_eq!(at("display:flex", ""), (0.0, 0.0));
    assert_eq!(at("display:flex;flex-direction:column;align-items:center;justify-content:end", ""), (100.0, 40.0));
    assert_eq!(at("display:flex;align-items:center;justify-content:flex-end", ""), (200.0, 20.0));
    assert_eq!(at("display:flex;align-items:center", "align-self:flex-end"), (0.0, 40.0));
}

#[test]
fn a_grid_container_aligns_a_box_out_of_the_flow() {
    assert_eq!(at("display:grid", ""), (0.0, 0.0));
    assert_eq!(at("display:grid;place-items:center", ""), (100.0, 20.0));
    assert_eq!(at("display:grid", "align-self:end;justify-self:end"), (200.0, 40.0));
}

#[test]
fn an_offset_wins() {
    assert_eq!(at("display:grid;place-items:center", "left:5px;top:7px"), (5.0, 7.0));
    assert_eq!(at("display:flex;align-items:center;justify-content:center", "left:5px"), (5.0, 20.0));
}
