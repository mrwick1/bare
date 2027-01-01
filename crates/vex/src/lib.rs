//! The new JavaScript engine of bare (`docs/internal/design-engine-rewrite.md`). Stage S1 builds values, the heap and objects here; stage S2
//! adds the compiler and the interpreter. [`script::run`] runs a script end to end with the core built-ins (`builtins.rs`, S2.7), and the engine
//! is the default of the browser (`BARE_JS_EXEC=tree`, `auto` or `byte` pick the old engine). [`NOT_READY`] is not used any more.
//!
//! Only the `cell`, `heap`, `string`, `atoms`, `shapes`, `object`, `blob`, `weaktab`, `gc`, `codes`, `interp_rt`, `interp`, `api` and `bi_buffer` modules may hold `unsafe` code. CI runs this crate under Miri.
#![deny(unsafe_code)]

/// Not used any more: the error of `BARE_JS_EXEC=new` before the new engine ran scripts.
pub const NOT_READY: &str = "the new JavaScript engine (bare-vex) cannot run scripts yet; use BARE_JS_EXEC=tree, auto or byte";


/// A page script that starts with this text is a part of the host: its functions print as `[native code]`. `browser_shims.rs` puts it there.
pub const NATIVE_SOURCE: &str = "/*[native code]*/";

mod error_names;
#[allow(unsafe_code)]
mod error_stack;
mod census;
#[cfg(test)]
mod global_let_tests;
mod copy_plan;
#[cfg(test)]
mod copy_plan_tests;
pub mod value;
#[allow(unsafe_code)]
pub mod cell;
#[allow(unsafe_code)]
pub mod heap;
#[allow(unsafe_code)]
pub mod string;
#[allow(unsafe_code)]
pub mod atoms;
#[allow(unsafe_code)]
pub mod shapes;
#[allow(unsafe_code)]
pub mod blob;
#[allow(unsafe_code)]
pub mod gc;
#[allow(unsafe_code)]
pub mod object;
#[allow(unsafe_code)]
pub mod codes;
pub mod code_cache;
mod source_map;
#[allow(unsafe_code)]
pub mod weaktab;
pub mod roots;
pub mod parse_ahead;
pub mod lex;
mod fx;
pub mod regexp;
mod regexp_rt;
pub mod regexp_check;
pub mod ast;
pub mod facts;
pub mod parse;
pub mod bytecode;
pub mod verify;
pub mod compile;
mod data_lit;
#[allow(unsafe_code)]
pub mod interp_rt;
#[allow(unsafe_code)]
pub mod interp;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[allow(unsafe_code)]
pub mod jit;
#[allow(unsafe_code)]
pub mod api;
#[allow(unsafe_code)]
pub mod api_host;
pub mod api_raw;
pub mod interp_ops;
#[cfg(feature = "op-count")]
pub mod opcount;
pub mod builtins;
pub mod reenter;
pub mod generator;
mod asyncgen;
mod iter;
mod bi_array;
mod bi_bigint;
mod bigint;
#[allow(unsafe_code)]
mod bi_buffer;
mod bi_typed;
#[cfg(test)]
mod small_natives_tests;
#[cfg(test)]
mod loose_eq_tests;
#[cfg(test)]
mod top_lex_tests;
#[cfg(test)]
mod array_put_tests;
#[cfg(test)]
mod elem_write_tests;
#[cfg(test)]
mod made_room_tests;
#[cfg(test)]
mod index_name_tests;
#[cfg(test)]
mod rare_ops_tests;
mod bi_text;
#[cfg(test)]
mod bi_text_ops_tests;
mod bi_json;
mod bi_date;
pub use bi_date::{is_zone, set_zone};
mod bi_intl;
pub use bi_intl::{canonical_locale, set_default_locale};
mod bi_date_calc;
mod bi_date_tz;
mod bi_object;
mod bi_number;
mod bi_weakref;
mod bi_wrap;
mod bi_string;
pub mod promise;
mod module;
mod promise_statics;
mod bi_symbol;
mod bi_collections;
mod bi_reflect;
mod bi_proxy;
mod bi_string_more;
mod bi_string_regexp;
mod bi_uri;
mod bi_string_iter;
mod lazy;
mod prelude_facts {
    include!(concat!(env!("OUT_DIR"), "/prelude_facts.rs"));
}
mod prelude_pre;
pub mod script;
#[cfg(test)]
#[path = "prelude_facts_tests.rs"]
mod prelude_facts_tests;
#[cfg(test)]
#[path = "builtins_more_tests.rs"]
mod builtins_more_tests;
#[cfg(test)]
#[path = "compile_delete_chain_tests.rs"]
mod compile_delete_chain_tests;
#[cfg(test)]
#[path = "builtins_function_ctor_tests.rs"]
mod builtins_function_ctor_tests;
#[cfg(test)]
#[path = "class_bare_field_tests.rs"]
mod class_bare_field_tests;
#[cfg(test)]
#[path = "error_names_tests.rs"]
mod error_names_tests;
#[cfg(test)]
#[path = "error_stack_tests.rs"]
mod error_stack_tests;
#[cfg(test)]
#[path = "error_stack_lines_tests.rs"]
mod error_stack_lines_tests;

mod bi_atomics;
pub mod shared_memory;
