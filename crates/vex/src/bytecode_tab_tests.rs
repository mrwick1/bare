// The arrays of a finished code are slab slices (`Tab`): they read as slices, survive the release of the pages, and a clone shares them.
use super::*;

#[test]
fn a_tab_reads_back_after_the_release_and_a_clone_shares_the_bytes() {
    let t: Tab<u32> = (0..50_000u32).collect::<Vec<_>>().into();
    let u = t.clone();
    release_slabs();
    assert!(t.iter().copied().eq(0..50_000) && u == t);
    assert_eq!(t.as_ptr(), u.as_ptr());
    assert!(Tab::<f64>::default().is_empty() && Tab::<u32>::from(Vec::new()).is_empty());
}

#[test]
fn a_compiled_code_keeps_its_arrays_after_the_release() {
    let shared = crate::atoms::SharedAtoms::default();
    let src = "function f(a) { var s = 0; for (var i = 0; i < a; i++) s += i * 1.5 + 'k'.length; return {x: s, y: [1, 2]}; } var r = f(9);";
    let prog = crate::script::compile(src, &shared, Default::default()).unwrap();
    let before: Vec<String> = prog.codes.iter().map(|c| c.disassemble()).collect();
    release_slabs();
    assert_eq!(prog.codes.iter().map(|c| c.disassemble()).collect::<Vec<_>>(), before);
    assert!(prog.codes.iter().any(|c| !c.words.is_empty() && !c.numbers.is_empty() && !c.atoms.is_empty() && !c.loops.is_empty()));
}
