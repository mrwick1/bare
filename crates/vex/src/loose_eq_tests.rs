//! `==` and `!=`: the same answers in a jump, in a value and with a constant on each side.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = [];";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn all_pairs() {
    check("let vs = [0, -0, 1, 1.5, NaN, '', '0', '1', ' 1 ', '1.5', 'a', 'a' + r, true, false, null, undefined, 1n, 0n, [1], [], {}, { valueOf() { return 1 } }, new String('a'), Symbol.iterator], n = 0, bad = 0, t = ''; for (let x of vs) { for (let y of vs) { let v = x == y, j = x == y ? 1 : 0, k = x != y ? 0 : 1; if (v !== !!j || j !== k || v !== (y == x)) bad++; t += j } t += ' ' } r.push(bad, t)",
        "0|110001100000010001010000 110001100000010001010000 001000011000100010100100 000100000100000000000000 000000000000000000000000 110001000000010001010000 110000100000010001000000 001000010000100010100100 001000001000100010000100 000100000100000000000000 000000000011000000000010 000000000011000000000010 001000011000100010100100 110001100000010001010000 000000000000001100000000 000000000000001100000000 001000011000100010100100 110001100000010001010000 001000010000100010100000 110001000000010001010000 000000000000000000001000 001000011000100010000100 000000000011000000000010 000000000000000000000001 ");
}

#[test]
fn constants_on_each_side() {
    check("let t = ''; for (let x of [5, 5.0, '5', '5.0', 5n, [5], 6, null, true, '']) { t += x == 5 ? 1 : 0; t += 5 == x ? 1 : 0; t += x != 5 ? 1 : 0; t += x == '5' ? 1 : 0; t += '5' != x ? 1 : 0; t += x == null ? 1 : 0; if (x == 1) t += 'o'; while (x == 6) { t += 'w'; x = 0 } t += ' ' } r.push(t)",
        "110100 110100 110100 110010 110100 110100 001010w 001011 001010o 001010 ");
}

#[test]
fn the_name_of_a_type() {
    check("let t = ''; for (let x of [5, 'a', null, undefined, {}, () => 1, true, 1n, Symbol()]) { t += typeof x == 'string' ? 's' : typeof x != 'object' ? 'n' : 'o'; if ('func' + 'tion' == typeof x) t += 'f'; if ('undefined' != typeof x && typeof x == 'big' + 'int') t += 'b'; if (typeof x == ['number']) t += '5' } r.push(t, typeof nowhere == 'undefined' ? 'u' : 'd', typeof nowhere == undefined ? 'u' : 'd')", "n5sononfnnbn|u|d");
}
