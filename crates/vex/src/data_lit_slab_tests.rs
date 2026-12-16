// The items of a data literal are in the slab (`bytecode::pack`): they read back after the pages were released, and a copy that
// translates the atoms has its own items.
use super::*;

fn text(d: &DataLiteral<u32>) -> String {
    format!("{:?}", &*d.0)
}

#[test]
fn the_items_read_back_after_the_release_and_a_translated_copy_is_separate() {
    let items: Vec<Item<u32>> = vec![
        Item::Object(2), Item::String(1), Item::Array(2), Item::Scalar(Value::int(5)), Item::Scalar(Value::NULL), Item::String(2), Item::String(3),
    ];
    let a = DataLiteral(pack(&items));
    let before = text(&a);
    assert_eq!(a.bytes(), items.len() * size_of::<Item<u32>>());
    crate::bytecode::release_slabs();
    assert_eq!(text(&a), before);
    let b = a.map_atoms(|x| x + 10);
    drop(a);
    crate::bytecode::release_slabs();
    assert!(text(&b).contains("String(11)") && text(&b).contains("String(13)") && text(&b).contains("Array(2)"), "{}", text(&b));
}

#[test]
fn a_script_with_a_large_literal_runs_after_the_release() {
    let pad = vec!["0"; 550].join(",");
    let src = " ".repeat(crate::parse::data_scan::BULK_SOURCE_BYTES) + &format!(r#"var a = {{"items":[{pad}], "child":{{"s":"x","n":-0}},"k":1}}; var r = a.items.length === 550 && a.child.s === 'x' && a.k === 1;"#);
    let mut vm = crate::script::run(&src).unwrap();
    assert_eq!(vm.global_text("r"), "true");
    crate::bytecode::release_slabs();
    assert_eq!(vm.global_text("r"), "true");
}
