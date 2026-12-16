// Tests of the exact tables of a code (`docs/internal/design-code-memory.md`, C3): a complete code has no spare capacity.
use crate::atoms::SharedAtoms;

#[test]
fn a_compiled_code_has_no_spare_capacity() {
    let shared = SharedAtoms::default();
    let src = "function f(a, b) { var s = 0; for (var i = 0; i < a; i++) { switch (i % 3) { case 0: s += 1.5; break; case 1: s += b.x; break; default: s += 'k'.length; } } \
               try { g(); } catch (e) { s++; } return [s, {p: 1, q: [2, 3]}, function () { return s; }]; } var r = f(9, {x: 2});";
    let prog = crate::script::compile(src, &shared, Default::default()).unwrap();
    // `words`, `numbers`, `atoms`, `sites` and `loops` are slab slices (`Tab`): they have no capacity beyond their length.
    for c in &prog.codes {
        let spare = [
            c.funcs.capacity() - c.funcs.len(),
            c.tables.capacity() - c.tables.len(),
            c.handlers.capacity() - c.handlers.len(),
            c.lines.capacity() - c.lines.len(),
        ];
        assert_eq!(spare, [0; 4], "{} words", c.words.len());
    }
}
