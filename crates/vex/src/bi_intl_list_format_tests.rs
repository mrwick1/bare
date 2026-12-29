//! `Intl.ListFormat`: `format` and `formatToParts`. The expected values come from Chrome's engine.
use crate::script::run;

fn check(source: &str, expected: &str) {
    let mut vm = run(source).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn a_list_is_joined_by_its_type_style_and_locale() {
    check(
        "var f = (l, type, style, v) => new Intl.ListFormat(l, { type, style }).format(v), a = ['a', 'b', 'c'], b = ['a', 'b'];
         var r = [f('en', undefined, undefined, a), f('en', 'conjunction', 'long', b), f('en-GB', 'conjunction', 'long', a), f('en', 'conjunction', 'short', a), f('en', 'conjunction', 'narrow', a),
           f('en', 'disjunction', 'long', a), f('en', 'disjunction', 'long', b), f('en', 'unit', 'long', a), f('en', 'unit', 'narrow', a)].join('|');",
        "a, b, and c|a and b|a, b and c|a, b, & c|a, b, c|a, b, or c|a or b|a, b, c|a b c",
    );
}

#[test]
fn any_iterable_of_strings_is_a_list() {
    check("var f = new Intl.ListFormat('en'); var r = [f.format(), f.format([]), f.format(['x']), f.format(new Set(['x', 'y'])), f.format('ab'), f.format.length].join('|');", "||x|x and y|a and b|1");
    check(
        "var closed = 0, it = { [Symbol.iterator]() { return { next: () => ({ value: 1, done: false }), return() { closed++; return {} } } } }, e;
         try { new Intl.ListFormat('en').format(it) } catch (x) { e = x.name } var r = e + closed;",
        "TypeError1",
    );
}

#[test]
fn the_parts_join_to_the_text() {
    check(
        "var r = new Intl.ListFormat('en').formatToParts(['a', 'b', 'c']).map(p => p.type[0] + '<' + p.value + '>').join('');",
        "e<a>l<, >e<b>l<, and >e<c>",
    );
}
