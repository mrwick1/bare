# WebAssembly streaming compile and SIMD (2026-12-23)

## Problem

The Teams call worker loads 4 wasm modules with `WebAssembly.compileStreaming(fetch(url))`. Bare had no `compileStreaming`, so all 4 failed and the test call ended with "Sorry, we couldn't connect you". Two of the modules (encoder, healer) also use SIMD. wasmi was built without its `simd` feature, so they failed with a `CompileError`.

## Change

- `compileStreaming` and `instantiateStreaming` wait for the `Response`, check the type `application/wasm` and the status, then call `compile` or `instantiate` on its bytes. A wrong source rejects with a `TypeError`.
- wasmi has the `simd` feature. SIMD and relaxed SIMD compile.

## Tests

- `crates/bare/src/browser_wasm_streaming_tests.rs`: both functions with a `Response` and a promise of a `Response`, a wrong type, and a SIMD module. All 3 failed before the change.
- `browser_wasm_tests`: the namespace key list has the 2 new names.
- By hand: the 4 Teams modules compile with `compileStreaming` in a worker (12 to 38 ms each). Before, 2 failed.

## Cost

- The release `bare` binary grows from 29,145,432 to 30,150,208 bytes (+1,004,776, +3.4%). The SIMD code of the wasmi interpreter is the cause.
- No cost rows run. Pages without wasm do not run the new code.

## Not done

- The Teams test call still fails after this change. The next cause is open.
