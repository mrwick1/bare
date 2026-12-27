//! A `<button>` fits its content also when it is a block (HTML, 15.5.2).

use crate::block::tests::rect;

const CSS: &str = "button { padding:0 5px; border:0; margin:0; font:16px sans-serif } button i { display:inline-block; width:36px; height:12px }";

fn width(style: &str) -> f32 {
    rect(&format!("<body style='margin:0'><button id=x style='{style}'><i></i><i></i></button>"), CSS, "x").w
}

#[test]
fn a_block_button_fits_its_content() {
    for display in ["inline-block", "block", "flex", "grid"] {
        assert_eq!(width(&format!("display:{display}")), if display == "grid" { 46.0 } else { 82.0 }, "{display}");
    }
    assert_eq!(width("display:block;box-sizing:content-box"), 82.0);
    assert_eq!(width("display:block;width:200px;box-sizing:border-box"), 200.0);
    assert_eq!(width("display:block;min-width:100px;box-sizing:border-box"), 100.0);
}

#[test]
fn a_grid_or_flex_button_places_its_items_itself() {
    let y = |style: &str| rect(&format!("<body style='margin:0'><button style='height:60px;{style}'><i id=x></i></button>"), CSS, "x").y;
    assert_eq!(y("display:grid;align-content:center"), 24.0);
    assert_eq!(y("display:grid;grid-template-rows:12px 12px"), 0.0);
    assert_eq!(y("display:flex;align-items:end"), 48.0);
    assert_eq!(y("display:flex;flex-direction:column"), 0.0);
}
