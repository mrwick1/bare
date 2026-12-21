// Packed scope levels under large and deep scripts: many captured names, deep closure chains and direct eval in a lazy stub.
use crate::script;

fn check(src: &str, expected: &str) {
    let mut vm = script::run(src).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(vm.global_text("result"), expected);
}

/// A function whose `n` names a direct eval in a lazy arrow captures.
fn many_names(n: usize) -> String {
    let decls = (0..n).map(|i| format!("v{i} = {i}")).collect::<Vec<_>>().join(", ");
    format!(
        "function make() {{ var {decls}; let late = 'tdz'; return () => eval('v0 + v1 + v{mid} + v{last} + late'); }}
         var result = make()();",
        mid = n / 2,
        last = n - 1,
    )
}

#[test]
fn a_direct_eval_in_a_lazy_stub_finds_any_of_65000_names() {
    let n = 65_000;
    check(&many_names(n), &format!("{}tdz", 1 + n / 2 + n - 1));
}

#[test]
fn more_names_than_a_slot_index_holds_fail_to_compile() {
    // A level has at most 65,535 slots. Past that the compile stops with an error; no index wraps.
    let err = script::run(&many_names(70_000)).err().expect("a compile error");
    assert!(err.to_string().contains("65,535 context slots"), "{err}");
}

#[test]
fn a_closure_100_levels_deep_reads_every_level() {
    // Function declarations, not nested calls: each call expression would add to the parser's nesting depth.
    // 200 levels pass the parser's nesting limit (`SyntaxError: nesting too deep`), with or without packed levels.
    let depth = 100;
    let mut src = String::new();
    for i in 0..depth {
        src += &format!("function f{i}(x{i}) {{ let k{i} = {i}; ");
    }
    src += &format!("return [{}].reduce((s, v) => s + v); ", (0..depth).map(|i| format!("x{i}, k{i}")).collect::<Vec<_>>().join(", "));
    for i in (1..depth).rev() {
        src += &format!("}} return f{i}({i}); ");
    }
    src += "} var result = f0(0);";
    check(&src, &(2 * (0..depth).sum::<usize>()).to_string());
}

#[test]
fn a_lazy_arrow_reads_arguments_and_meets_tdz() {
    check(
        "function outer() { const read = () => arguments[0] + ':' + inner(); return read(); }
         function inner() { try { return (() => z)(); } catch (e) { return e.name; } finally { } let z = 1; }
         var result = outer('a');",
        "a:ReferenceError",
    );
}
