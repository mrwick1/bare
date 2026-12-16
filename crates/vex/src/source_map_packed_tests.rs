//! Tests of the small source texts in the shared chunks of the spill file (`source_map.rs`): they read right, also after the pages went
//! back to the OS, and a script of that size runs its lazy functions, `toString` and stack lines.
use crate::script;
use crate::source_map::{self, MIN_MAPPED, MIN_PACKED, Src};
use bare_js_api::enter;

/// Packed text needs a Unix that runs system calls. Elsewhere the text stays on the heap.
const PACKS: bool = cfg!(all(unix, not(miri)));

/// A script of `n` one-line functions, `f0` to `f{n-1}`, and a function `thrower` on line `n + 1`.
fn small(n: usize) -> String {
    let mut s: String = (0..n).map(|i| format!("function f{i}(x) {{ return x + {i}; }}\n")).collect();
    s.push_str("function thrower() { return new Error(\"x\"); }\n");
    s
}

fn global_text(r: &mut crate::interp_rt::Realm, name: &str) -> String {
    enter(r, |s| {
        let g = s.global();
        let v = s.get_str(g, name).unwrap();
        s.as_str(v).map(|t| t.to_string_lossy()).unwrap_or_default()
    })
}

#[test]
fn a_small_text_is_packed_and_a_tiny_text_stays_on_the_heap() {
    let text = small(20);
    assert!((MIN_PACKED..MIN_MAPPED).contains(&text.len()));
    let s = Src::new(&text);
    assert_eq!((s.is_packed(), s.is_mapped()), (PACKS, false));
    assert_eq!(&*s, text.as_str());
    let tiny = Src::new("var a = 1;");
    assert_eq!((tiny.is_packed(), tiny.is_mapped()), (false, false));
    assert_eq!(&*tiny, "var a = 1;");
}

#[test]
fn many_small_texts_read_the_same_after_the_give_back() {
    let texts: Vec<String> = (0..300).map(|i| format!("{}\n// é {i}", small(8 + i % 7))).collect();
    let srcs: Vec<Src> = texts.iter().map(|t| Src::new(t)).collect();
    assert!(srcs.iter().zip(&texts).all(|(s, t)| &**s == t.as_str()));
    source_map::give_back_all();
    assert!(srcs.iter().zip(&texts).all(|(s, t)| &**s == t.as_str()));
    let kept = srcs[7].clone();
    drop(srcs);
    source_map::give_back_all();
    assert_eq!(&*kept, texts[7].as_str());
}

#[test]
fn lazy_functions_of_a_packed_script_run_after_the_give_back() {
    let n = 40;
    let text = small(n);
    assert!((MIN_PACKED..MIN_MAPPED).contains(&text.len()));
    let mut r = script::load("").unwrap().realm;
    r.run_text(&text).unwrap();
    source_map::give_back_all();
    r.run_text("var sum = String(f0(1) + f20(1) + f39(1)); var src = f12.toString(); var st = thrower().stack;").unwrap();
    assert_eq!(global_text(&mut r, "sum"), (1 + 21 + 40).to_string());
    assert_eq!(global_text(&mut r, "src"), "function f12(x) { return x + 12; }");
    let col = "function thrower() { return ".len() + 1;
    let st = global_text(&mut r, "st");
    assert!(st.starts_with(&format!("Error: x\n    at thrower (<anonymous>:{}:{col})", n + 1)), "{st}");
}
