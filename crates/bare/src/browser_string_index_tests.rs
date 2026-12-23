//! A `String` object has its characters as own index properties in a page too, where the host walks the prototype chain
//! (`has_prop` in Vex). CKEditor 5 diffs text with `Array.prototype.slice.call(text)`.

use crate::browser_wasm_tests::go;

#[test]
fn array_methods_read_the_characters_of_a_string() {
    let got = go("var s = 'b' + 'a';
        out.push(JSON.stringify(Array.prototype.slice.call(s)), 0 in Object(s), 2 in Object(s), Reflect.has(Object(s), '1'),
            Array.prototype.filter.call('xy', function () { return true; }).join(''), Object.prototype.hasOwnProperty.call(Object(s), 0));");
    assert_eq!(got, r#"["b","a"]|true|false|true|xy|true"#);
}
