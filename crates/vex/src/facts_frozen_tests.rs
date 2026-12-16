// Frozen facts (`script::freeze`): the same answers as the `Vec` of the parser, after the pages were released, for the full parse of
// each function, and a clone shares the slab.
use super::*;
use crate::parse::{Limits, parse_function, parse_script_lazy};

const SRC: &str = "var a = 1; function f(x, y) { var z = x + a; return function g() { return z + y + b; }; }\n\
                   var h = (p) => (q) => p + q + a; class C { m() { return f; } static k = () => a; }";

fn same(a: &Facts, b: &Facts) -> bool {
    format!("{:?}", (&a.fns, &a.caps, &a.by_start)) == format!("{:?}", (&b.fns, &b.caps, &b.by_start)) && a.preparsed == b.preparsed
}

#[test]
fn frozen_facts_answer_as_before_and_survive_the_release() {
    let mut facts = Facts::new();
    parse_script_lazy(SRC, Limits::default(), &mut facts).unwrap();
    let before = facts.clone();
    assert!(matches!(facts.fns, Frozen::Heap(_)) && !facts.fns.is_empty() && !facts.caps.is_empty());
    crate::script::freeze(&mut facts);
    assert!(matches!((&facts.fns, &facts.caps, &facts.by_start), (Frozen::Packed(_), Frozen::Packed(_), Frozen::Packed(_))));
    assert!(same(&facts, &before));
    crate::bytecode::release_slabs();
    assert!(same(&facts, &before));
    for id in 0..facts.fns.len() as u32 {
        assert_eq!(facts.find(facts.get(id).start), before.find(before.get(id).start));
        assert_eq!(facts.captures(id), before.captures(id));
        assert!(facts.children(Some(id)).eq(before.children(Some(id))));
    }
    // The full parse of each function reads the frozen facts and leaves them as they were.
    for id in 0..facts.fns.len() as u32 {
        if facts.fns[id as usize].flags & INLINE == 0 {
            parse_function(SRC, &mut facts, id, Limits::default()).unwrap();
        }
    }
    assert!(same(&facts, &before) && matches!(facts.fns, Frozen::Packed(_)));
    let copy = facts.clone();
    drop(facts);
    assert!(same(&copy, &before));
}

#[test]
#[should_panic(expected = "the facts are frozen")]
fn a_frozen_array_takes_no_push() {
    let mut facts = Facts::new();
    parse_script_lazy(SRC, Limits::default(), &mut facts).unwrap();
    crate::script::freeze(&mut facts);
    facts.caps.push(Span { start: 0, end: 1 });
}
