//! `scrollWidth` and `scrollHeight` count the margins of the content and the end padding as Chrome 159 does.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_layout::scroll::{Area, areas, reach};

const CSS: &str = "body { margin: 0 } #s { width: 100px; height: 50px; overflow: hidden; padding: 3px 5px 7px 2px } \
                   .k { width: 130px; height: 80px; margin: 10px 13px 20px 6px }";

fn page<T>(css: &str, body: &str, f: impl Fn(&bare_html::dom::Document, &bare_css::cascade::Styles, &bare_layout::fragment::Layout) -> T) -> T {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body><div id=s>{body}</div>"));
    let mut rules = RuleSet::new((400.0, 300.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, &format!("{CSS} #s {{ {css} }}"), Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (400.0, 300.0));
    f(&doc, &styles, &layout)
}

fn area(css: &str, body: &str) -> Area {
    page(css, body, |d, s, l| areas(d, s, l).list[0])
}

#[test]
fn margins_and_the_end_padding_count() {
    let k = "<div class=k></div>";
    for (css, body, want) in [
        ("", k.to_string(), (156.0, 120.0)),
        // The margin of the last box goes through its parent. On the right it stays inside.
        ("", format!("<div>{k}</div>"), (138.0, 120.0)),
        ("", format!("<div style='margin-bottom:-8px'>{k}</div>"), (138.0, 112.0)),
        // What sticks out of a child gets no padding after it.
        ("", format!("<div style='height:20px;width:40px'>{k}</div>"), (138.0, 93.0)),
        ("", "<div class=k style='float:left'></div>".to_string(), (156.0, 120.0)),
        ("", "<div class=k style='position:relative;left:4px;top:9px'></div>".to_string(), (156.0, 120.0)),
        ("", "<div class=k style='margin-bottom:-30px'></div>".to_string(), (156.0, 93.0)),
        ("display:flex", "<div class=k style='flex:none'></div>".to_string(), (156.0, 120.0)),
        ("display:grid;grid:100px/50px", "<div style='height:20px'></div>".to_string(), (107.0, 110.0)),
        // `clip` is no scroll container.
        ("overflow:clip", k.to_string(), (138.0, 93.0)),
        ("line-height:30px;font-size:16px", "a<br>b<br>c".to_string(), (107.0, 100.0)),
    ] {
        assert_eq!(area(css, &body).content, want, "{css} {body}");
    }
}

#[test]
fn an_auto_box_gets_a_bar_for_a_margin_and_for_what_sticks_out() {
    let bars = |css: &str, body: &str| area(&format!("overflow:auto;{css}"), body).bars;
    assert_eq!(bars("", "<div style='width:100px;margin-right:9px;height:9px'></div>"), (false, true));
    assert_eq!(bars("", "<div style='width:20px;height:20px'><div style='width:20px;height:90px'></div></div>"), (true, false));
    // The padding has room for what is inside a child.
    assert_eq!(bars("height:auto", "<div style='width:103px;height:9px'></div>"), (false, true));
    assert_eq!(bars("height:auto", "<div><div style='width:103px;height:9px'></div></div>"), (false, false));
    assert_eq!(bars("height:auto", "<div style='height:20px'><div style='width:9px;height:26px'></div></div>"), (false, false));
    assert_eq!(bars("height:auto", "<div style='height:20px'><div style='width:9px;height:29px'></div></div>"), (true, false));
}

#[test]
fn a_box_that_does_not_scroll_reaches_as_far_as_its_content() {
    let far = page("overflow:visible", "<div class=k></div><div style='position:fixed;top:900px'>a</div>", |d, s, l| {
        let at = l.fragments.iter().position(|f| f.rect.w == 107.0).unwrap();
        reach(d, s, l, at)
    });
    assert_eq!(far, (138.0, 93.0));
}
