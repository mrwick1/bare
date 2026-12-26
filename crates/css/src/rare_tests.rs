//! The table of `rare.rs`: every property reads its starting value, and the values that its grammar takes.

use crate::cascade::{Origin, RuleSet, Styles, UA_CSS, inherits};
use crate::grid::Grid;
use crate::rare::{Atom, SPECS};
use crate::values::{Declared, Keyword as K, Length, Property, Property::*, Side, Value, parse_declaration, shorthand_longhands};
use bare_html::dom::{Document, NodeId};
use bare_html::tree::parse;

fn read(name: &str, value: &str) -> Option<(Vec<Declared>, Side)> {
    let (mut side, mut out) = (Side::default(), Vec::new());
    parse_declaration(name, value, false, &mut side, &mut out).then_some((out, side))
}

fn text(name: &str, value: &str) -> Vec<String> {
    let Some((out, side)) = read(name, value) else { return vec!["bad".into()] };
    out.iter()
        .map(|d| {
            let v = match d.value {
                Value::Grid(i) => match &side.grids[i as usize] {
                    Grid::Rare(r) => crate::rare::text(&r.0, None, &|_| "gradient".into()),
                    g => format!("{g:?}"),
                },
                Value::Keyword(k) => k.name().into(),
                Value::Length(Length::Px(x)) => format!("{x}px"),
                Value::Length(Length::Percent(x)) => format!("{x}%"),
                v => format!("{v:?}"),
            };
            format!("{}: {v}", d.property.name())
        })
        .collect()
}

fn page(html: &str, css: &str) -> (Document, Styles) {
    let mut doc = parse(html);
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, css, Origin::Author);
    let styles = rules.compute(&doc);
    (doc, styles)
}

fn id(doc: &Document, id: &str) -> NodeId {
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if doc.attr(n, bare_html::dom::Atom::ID) == Some(id) {
            return n;
        }
        stack.extend(doc.children(n));
    }
    panic!("no {id}")
}

#[test]
fn every_starting_value_is_good() {
    for s in SPECS {
        assert!(read(s.property.name(), s.initial).is_some(), "{}: {}", s.property.name(), s.initial);
        assert_eq!(crate::rare::spec(s.property).map(|t| t.property), Some(s.property));
    }
    let listed = SPECS.len();
    assert_eq!(listed, Property::COUNT - TextFillColor as usize, "every property after the first pictures is in SPECS");
}

#[test]
fn good_and_bad_values() {
    let good = [
        ("filter", "blur(4px) brightness(120%) drop-shadow(0 2px 3px red) hue-rotate(90deg)"),
        ("clip-path", "polygon(0 0, 100% 0, 50% 100%)"),
        ("clip-path", "circle(40% at 10px center)"),
        ("clip-path", "inset(10px 20% round 5px)"),
        ("text-shadow", "1px 1px 2px black, 0 0 1em blue"),
        ("columns", "3 200px"),
        ("scroll-snap-type", "x mandatory"),
        ("text-emphasis", "filled dot red"),
        ("outline", "2px solid rgb(1 2 3)"),
        ("border-image", "linear-gradient(red, blue) 30 fill / 10px / 2 round"),
        ("container", "card / inline-size"),
        ("will-change", "transform, opacity"),
        ("rotate", "x 45deg"),
        ("offset", "path(\"M0 0L10 10\") 50% auto 30deg"),
        ("font-variant", "small-caps tabular-nums"),
        ("all", "unset"),
        ("display", "inline flex"),
        ("grid", "auto-flow dense 10px / 1fr 1fr"),
        ("background", "url(a.png) right 10px bottom 5px / 20px no-repeat, #fff"),
        ("cursor", "url(a.cur) 2 2, zoom-in"),
        ("list-style", "square inside url(a.png)"),
        ("-webkit-filter", "blur(2px)"),
        ("filter", "var(--f)"),
    ];
    for (n, v) in good {
        assert!(read(n, v).is_some(), "{n}: {v}");
    }
    let bad = [
        ("filter", "blur(-1px)"),
        ("filter", "red"),
        ("clip-path", "polygon(0 0, 1px)"),
        ("text-shadow", "1px"),
        ("column-count", "0"),
        ("outline-width", "-1px"),
        ("mix-blend-mode", "nice"),
        ("background", "red, blue"),
        ("tab-size", "-2"),
        ("display", "inline block"),
        ("text-decoration", "underline underline"),
    ];
    for (n, v) in bad {
        assert!(read(n, v).is_none(), "{n}: {v}");
    }
}

#[test]
fn shorthands_split() {
    assert_eq!(text("outline", "2px dashed"), ["outline-color: Initial", "outline-style: dashed", "outline-width: 2px"].map(str::to_string));
    assert_eq!(text("text-decoration", "underline line-through wavy")[..2], ["text-decoration-line: underline line-through".to_string(), "text-decoration-style: wavy".to_string()]);
    assert_eq!(text("border-radius", "10px / 20px")[0], "border-top-left-radius: 10px 20px");
    assert_eq!(text("border-radius", "10px / 10px")[0], "border-top-left-radius: 10px");
    assert_eq!(text("background-size", "10px, cover"), ["background-size-x: 10px, cover", "background-size-y: auto, auto"].map(str::to_string));
    assert_eq!(text("scroll-margin", "1px 2px"), ["scroll-margin-top: 1px", "scroll-margin-right: 2px", "scroll-margin-bottom: 1px", "scroll-margin-left: 2px"].map(str::to_string));
    assert!(shorthand_longhands("all").is_some_and(|l| !l.contains(&Direction)));
}

/// A child takes the inherited part of the set of its parent, also when it has no declaration of its own.
#[test]
fn inherited_and_not() {
    let (doc, all) = page("<div id=a><p id=b><i id=c>x</i></p></div>", "#a { text-shadow: 1px 1px red; filter: blur(2em); font-size: 10px; caret-color: currentcolor } #c { text-shadow: none; outline: solid }");
    let (a, b, c) = (all.style(id(&doc, "a")).unwrap(), all.style(id(&doc, "b")).unwrap(), all.style(id(&doc, "c")).unwrap());
    assert!(inherits(TextShadow) && !inherits(Filter));
    assert!(matches!(a.picture(TextShadow), Value::Grid(_)));
    assert_eq!(b.picture(TextShadow), a.picture(TextShadow));
    assert_eq!(c.picture(TextShadow), Value::Keyword(K::None));
    assert_eq!((b.picture(Filter), c.picture(OutlineStyle)), (Value::Keyword(K::None), Value::Keyword(K::Solid)));
    let Value::Grid(i) = a.picture(Filter) else { panic!() };
    assert_eq!(all.grid(i), &Grid::Rare(crate::rare::Rare(vec![Atom::Func("blur".into(), vec![Atom::Len(Length::Px(20.0))])])));
}

#[test]
fn wrap_is_a_part_of_white_space() {
    let (doc, all) = page("<p id=a>x</p><p id=b>x</p><pre id=c>x</pre>", "#a { text-wrap: nowrap } p#b { white-space: nowrap } p { text-wrap: balance } #c { text-wrap: wrap }");
    let get = |i| all.style(id(&doc, i)).unwrap().get(WhiteSpace);
    assert_eq!([get("a"), get("b"), get("c")], [Value::Keyword(K::Nowrap), Value::Keyword(K::Nowrap), Value::Keyword(K::PreWrap)]);
}

#[test]
fn revert_goes_back_to_the_browser_sheet() {
    let (doc, all) = page("<div id=a>x</div><b id=b>x</b>", "div { display: inline } #a { display: revert } b { font-weight: 400 } #b { all: revert }");
    assert_eq!(all.style(id(&doc, "a")).unwrap().get(Display), Value::Keyword(K::Block));
    assert_ne!(all.style(id(&doc, "b")).unwrap().get(FontWeight), Value::Number(400.0));
}
