//! A flex item that takes all the room that the others leave has its size without a look at its content. The size is the same for each base
//! size, so each case is laid out with `flex-basis: auto` and with fixed bases.
use crate::block::tests::rect;

/// The place and the width of `#m`, with the style `item`, for each base size.
#[track_caller]
fn check(container: &str, item: &str, before: &str, after: &str, want: (f32, f32)) {
    let long = "word ".repeat(300);
    for text in ["", "a", "aaaaaaaaaaaaaaaaaaaa bbbb", &long] {
        for basis in ["auto", "content", "0px", "77px", "300px", "5000px"] {
            let html = format!("<div class=f>{before}<div id=m>{text}</div>{after}</div>");
            let css = format!("body {{ margin: 0 }} .f {{ display: flex; width: 400px; {container} }} #m {{ flex: 1 1 auto; min-width: 0; {item}; flex-basis: {basis} }}");
            let r = rect(&html, &css, "m");
            assert_eq!((r.x, r.w), want, "{} letters, flex-basis: {basis}", text.len());
        }
    }
}

const SIDE: &str = "<nav style='flex:0 0 100px'></nav>";

#[test]
fn takes_the_room_that_is_left() {
    check("", "", SIDE, "", (100.0, 300.0));
    check("gap: 10px", "", SIDE, SIDE, (110.0, 180.0));
    check("flex-direction: row-reverse", "", SIDE, "", (0.0, 300.0));
    check("", "padding: 5px; margin: 0 7px; border: 1px solid", SIDE, "", (107.0, 286.0));
    check("", "box-sizing: border-box; padding: 5px; flex-grow: 3; flex-shrink: 2", SIDE, "", (100.0, 300.0));
    check("", "margin-left: auto", SIDE, "", (100.0, 300.0));
    // `overflow` takes the automatic minimum away too.
    check("", "min-width: auto; overflow: hidden", SIDE, "", (100.0, 300.0));
    check("width: 100.3px; ", "", "", "", (0.0, 100.3));
}

#[test]
fn keeps_its_limits() {
    check("", "min-width: 350px", SIDE, "", (100.0, 350.0));
    check("", "max-width: 120px", SIDE, "", (100.0, 120.0));
    check("justify-content: end", "max-width: 120px", SIDE, "", (280.0, 120.0));
    check("width: 60px", "", SIDE, "", (100.0, 0.0));
    check("width: 60px", "min-width: 20px; padding: 2px", SIDE, "", (100.0, 24.0));
}

#[test]
fn an_item_that_cannot_shrink_is_fixed_too() {
    // The word is as wide as its minimum, so it does not shrink, and it does not grow.
    check("", "", "<b style='font-size:20px'>abcde</b>", "", (60.0, 340.0));
    check("width: 50px", "", "<b style='font-size:20px'>abcde</b>", "", (60.0, 0.0));
    check("", "", "text", "", (38.4, 361.6));
}

#[test]
fn content_counts_when_another_item_flexes() {
    let two = |a: &str, b: &str, width: u32| {
        let html = format!("<div class=f><div id=a style='{a}'>aaaaaaaaaa</div><div id=m style='{b}'>bbbbbbbbbbbbbbbbbbbb bbbbbbbbb</div></div>");
        let css = format!("body {{ margin: 0 }} .f {{ display: flex; width: {width}px }} #m, #a {{ font-size: 10px }}");
        (rect(&html, &css, "a").w, rect(&html, &css, "m").w)
    };
    let main = "flex:1 1 auto;min-width:0";
    // Both grow from their content: 60 and 180, and 160 of room.
    assert_eq!(two(main, main, 400), (140.0, 260.0));
    // Too wide: the first one gives way in proportion to its base size.
    assert_eq!(two("width:100px;min-width:0", main, 140), (50.0, 90.0));
    // The factors are below 1, so a part of the room is not taken.
    assert_eq!(two("flex:none", "flex:.5 1 auto;min-width:0", 400), (60.0, 260.0));
    assert_eq!(two("flex:none", "flex:1 0 auto;min-width:0", 100), (60.0, 180.0));
    // More than one line: the content says which line the item is on.
    let html = "<div class=f><div style='flex:0 0 100px'></div><div id=m>bbbbbbbbbbbbbbbbbbbb</div></div>";
    let r = rect(html, "body { margin: 0 } .f { display: flex; flex-wrap: wrap; width: 200px } #m { flex: 1 1 auto; min-width: 0; font-size: 10px }", "m");
    assert_eq!((r.x, r.w), (0.0, 200.0));
}
