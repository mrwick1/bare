use super::*;

#[test]
fn a_text_with_a_failed_compile_is_not_kept() {
    let mode = Mode::Script(ScriptMode::default());
    let src = format!("function f() {{ return 1; }}/*{}*/", "-".repeat(600));
    for (fails, hits) in [(true, 0), (false, 1)] {
        code_cache::clear();
        let (mut lazy, codes) = (Lazy::new(Arc::default(), Limits::default()), Codes::default());
        load_unit(&mut lazy, &codes, &src, mode).unwrap();
        if fails {
            lazy.limits.max_nodes = 0;
        }
        assert_eq!(lazy.compile(&codes, codes[0].funcs[0] as usize).is_err(), fails);
        lazy.keep(&codes);
        let (mut next, codes) = (Lazy::new(Arc::default(), Limits::default()), Codes::default());
        load_unit(&mut next, &codes, &src, mode).unwrap();
        assert_eq!(code_cache::counts().hits, hits);
    }
}
