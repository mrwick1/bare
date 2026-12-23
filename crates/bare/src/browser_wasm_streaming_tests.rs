//! Tests of `WebAssembly.compileStreaming`, `instantiateStreaming` and SIMD (`browser_wasm.rs`).

use crate::browser_wasm_tests::go;

/// `add(i32, i32) -> i32`.
const ADD: &str = "var ADD = w(HEAD + '0107 0160027f7f017f 030201 00 070701 03616464 0000 0a0901 0700 2000 2001 6a0b');";

fn wasm(body: &str) -> String {
    format!("{ADD} function res(t) {{ return new Response(ADD, {{ headers: {{ 'content-type': t }} }}); }} {body}")
}

#[test]
fn compile_streaming_takes_a_response_or_its_promise() {
    let got = go(&wasm("WebAssembly.compileStreaming(res('application/wasm')).then(m => out.push(m instanceof WebAssembly.Module));
        WebAssembly.instantiateStreaming(Promise.resolve(res('application/wasm'))).then(p => out.push(p.instance.exports.add(2, 3)));"));
    assert_eq!(got, "true|5");
}

#[test]
fn a_wrong_type_rejects_with_type_error() {
    let got = go(&wasm("WebAssembly.compileStreaming(res('text/plain')).catch(e => out.push(e.name));
        WebAssembly.compileStreaming(ADD).catch(e => out.push(e.name));"));
    assert_eq!(got, "TypeError|TypeError");
}

#[test]
fn simd_modules_compile() {
    // f() -> i32: i32x4.extract_lane 0 (i32x4.splat 7)
    let got = go("var m = new WebAssembly.Module(w(HEAD + '0105 0160 00 017f 030201 00 070501 0166 0000 0a0b01 09 00 4107 fd11 fd1b00 0b'));
        out.push(new WebAssembly.Instance(m).exports.f());");
    assert_eq!(got, "7");
}
