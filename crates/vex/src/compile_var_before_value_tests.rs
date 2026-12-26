use crate::script;

fn check(src: &str, expected: &str) {
    let mut vm = script::run(src).unwrap();
    assert_eq!(vm.global_text("result"), expected);
}

#[test]
fn a_captured_var_is_undefined_before_its_initializer() {
    check("var result = (function () { var r = z(); var G = 1; function z() { return [G === undefined, 1 > G, typeof G, G + 1].join(); } return r; })();", "true,false,undefined,NaN");
}
