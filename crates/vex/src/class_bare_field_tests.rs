/// A script whose only class parts are fields with no initializer has no function, so its facts are empty. The compiler read entry 0.
#[test]
fn a_class_of_bare_fields_runs_in_a_script_with_no_function() {
    for (class, keys) in [
        ("class C { x }", "x"),
        ("class C { x; y; 'a b'; 1 }", "1,x,y,a b"),
        ("class C { ['k' + 1] }", "k1"),
        ("class C { #p; x }", "x"),
        ("class C extends Object { x }", "x"),
        ("class C { static s; x }", "x"),
    ] {
        let mut vm = crate::script::run(&format!("{class} var r = Object.keys(new C()).join(',');")).unwrap_or_else(|e| panic!("{class}: {e}"));
        assert_eq!(vm.global_text("r"), keys, "{class}");
    }
}
