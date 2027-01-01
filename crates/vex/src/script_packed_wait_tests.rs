use super::*;

#[test]
fn a_failed_first_compile_consumes_the_chain_and_keeps_the_source() {
    let src = "function outer(x) { return function inner() { return x; }; }";
    let mut lazy = Lazy::new(Arc::default(), Limits::default());
    let codes = Codes::default();
    let unit = compile_unit(src, Mode::Script(ScriptMode::default()), lazy.limits, &lazy.atoms).unwrap();
    bind_unit(&mut lazy, &codes, crate::source_map::Src::new(src), unit, None, false).unwrap();
    let outer = codes[0].funcs[0] as usize;
    lazy.compile(&codes, outer).unwrap();
    let inner = codes[outer].funcs[0] as usize;
    let (chunk, i) = lazy.wait_index(inner).unwrap();
    let chain = Rc::downgrade(lazy.pending[chunk].chain[i].as_ref().unwrap());
    lazy.limits.max_nodes = 0;
    assert!(lazy.compile(&codes, inner).unwrap_err().starts_with("parse fn "));
    assert!(chain.upgrade().is_none());
    assert!(codes[inner].is_stub());
    lazy.limits = Limits::default();
    assert_eq!(lazy.compile(&codes, inner).unwrap_err(), "this function was compiled already");
    assert_eq!(lazy.source_of(inner), Some(src));
}

#[test]
fn wait_bits_and_sources_cross_word_and_chunk_boundaries() {
    let src: String = (0..WAIT_CHUNK).map(|i| format!("var f{i} = function n{i}() {{ return n{i}.name; }};\n")).collect();
    let mut vm = run(&src).unwrap();
    vm.realm.run_text("var g = function last() { return last.name; };").unwrap();
    vm.realm.run_text("var result = [g(), f255(), f64(), f63(), f0(), String(g), String(f255)].join('|');").unwrap();
    assert_eq!(vm.global_text("result"), "last|n255|n64|n63|n0|function last() { return last.name; }|function n255() { return n255.name; }");
}
