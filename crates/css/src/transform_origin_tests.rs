//! `transform-origin`: the parser, the cascade and the matrix about the origin.

use crate::cascade::{Origin, RuleSet, UA_CSS};
use crate::grid::Grid;
use crate::transform::{Func, about, resolve};
use crate::values::{Keyword, Length, Property, Side, Value, parse_declaration};
use bare_html::dom::{Atom, Document, NodeId};
use bare_html::tree::parse;

/// The origin that a declaration gives: `None` for a value that is not good, the x and y for a place.
fn read(value: &str) -> Option<Value> {
    let (mut out, mut side) = (Vec::new(), Side::default());
    if !parse_declaration("transform-origin", value, false, &mut side, &mut out) {
        assert!(out.is_empty(), "{value} added items and still failed");
        return None;
    }
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].property, Property::TransformOrigin);
    Some(match out[0].value {
        Value::Grid(i) => {
            let Grid::Origin(crate::grid::Origin([x, y, _])) = &side.grids[i as usize] else { panic!("not an origin") };
            Value::Grid(((place(*x) as u32) << 16) | place(*y) as u32)
        }
        v => v,
    })
}

/// A length as a number that a test can write: 0.5 for 50%, and the pixels plus 1000 for a length.
fn place(l: Length) -> u16 {
    match l {
        Length::Percent(p) => p as u16,
        Length::Px(x) => 1000 + x as u16,
        _ => panic!("{l:?}"),
    }
}

fn xy(x: u16, y: u16) -> Option<Value> {
    Some(Value::Grid(((x as u32) << 16) | y as u32))
}

#[test]
fn words_and_lengths() {
    assert_eq!(read("0 0"), xy(1000, 1000));
    assert_eq!(read("left top"), xy(0, 0));
    assert_eq!(read("top left"), xy(0, 0));
    assert_eq!(read("right bottom"), xy(100, 100));
    assert_eq!(read("20px 30%"), xy(1020, 30));
    // One place: the other one is the center, as `top` is `50% 0` and `10px` is `10px 50%`.
    assert_eq!(read("top"), xy(50, 0));
    assert_eq!(read("left"), xy(0, 50));
    assert_eq!(read("10px"), xy(1010, 50));
    // A z offset is read and dropped.
    assert_eq!(read("10px 20px 0"), xy(1010, 1020));
    assert_eq!(read("center"), xy(50, 50));
}

#[test]
fn values_that_are_not_good() {
    for v in ["", "left right", "top bottom", "10px 20px 30px 40px", "1 2", "calc(1px + 2%) 0", "wobble"] {
        assert_eq!(read(v), None, "{v:?}");
    }
}

#[test]
fn a_word_for_the_whole_value() {
    assert_eq!(read("inherit"), Some(Value::Inherit));
}

fn find(doc: &Document, id: &str) -> NodeId {
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if doc.attr(n, Atom::ID) == Some(id) {
            return n;
        }
        stack.extend(doc.children(n));
    }
    panic!("no #{id}")
}

#[test]
fn the_cascade_keeps_it_and_the_default_is_the_center() {
    let mut doc = parse("<div id=a><p id=b>b</p></div><div id=c></div><div id=d></div>");
    let mut rules = RuleSet::new((1000.0, 500.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "#a { transform-origin: 10px 5em } #b { transform-origin: inherit } #d { transform-origin: 0 0; transform-origin: nonsense }", Origin::Author);
    let st = rules.compute(&doc);
    let of = |id| st.style(find(&doc, id)).unwrap().picture(Property::TransformOrigin);
    let origin = |v: Value| match v {
        Value::Grid(i) => match st.grid(i) {
            Grid::Origin(crate::grid::Origin([x, y, _])) => (*x, *y),
            g => panic!("{g:?}"),
        },
        v => panic!("{v:?}"),
    };
    // `em` is pixels after the cascade (the font of #a is 16px).
    assert_eq!(origin(of("a")), (Length::Px(10.0), Length::Px(80.0)));
    assert_eq!(origin(of("b")), (Length::Px(10.0), Length::Px(80.0)));
    assert_eq!(of("c"), Value::Keyword(Keyword::Center));
    // A bad value is dropped: the good `0 0` before it stays.
    assert_eq!(origin(of("d")), (Length::Px(0.0), Length::Px(0.0)));
}

#[test]
fn a_turn_about_the_middle_of_the_box() {
    // The box is 100 by 50. A quarter turn about its middle (50, 25) sends the corner (0, 0) to (75, -25).
    let m = about(resolve(&[Func::Matrix([0.0, 1.0, -1.0, 0.0, 0.0, 0.0])], 100.0, 50.0).unwrap(), 50.0, 25.0);
    assert_eq!(m, [0.0, 1.0, -1.0, 0.0, 75.0, -25.0]);
    let at = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    assert_eq!(at(50.0, 25.0), (50.0, 25.0), "the origin stays");
    assert_eq!(at(0.0, 0.0), (75.0, -25.0));
    assert_eq!(at(100.0, 50.0), (25.0, 75.0));
}

#[test]
fn the_top_left_origin_is_the_matrix_itself_and_a_move_ignores_the_origin() {
    let turn = [0.0, 1.0, -1.0, 0.0, 0.0, 0.0];
    assert_eq!(about(turn, 0.0, 0.0), turn);
    let go = [1.0, 0.0, 0.0, 1.0, 7.0, -3.0];
    assert_eq!(about(go, 40.0, 90.0), go);
    // A scale by 2 about (10, 20) keeps that point.
    assert_eq!(about([2.0, 0.0, 0.0, 2.0, 0.0, 0.0], 10.0, 20.0), [2.0, 0.0, 0.0, 2.0, -10.0, -20.0]);
}
