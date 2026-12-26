//! Load test for shadow trees that have equal sheets (`RuleSet::share_scope`, `browser_computed.rs`). One case at one scale per process.
//!
//!   shadow_load CASE SCALE      CASE: style | adopted | two | alike      SCALE: 1, 10, 100 (trees = SCALE)
//!
//! style: SCALE trees, each with one `<style>` of 4,000 selectors. adopted: the same sheet, as an adopted sheet. two: each tree has that
//! sheet and a second small one, and every third tree has another second sheet. alike: SCALE trees that have each a small sheet, 4 different
//! texts. The script reads `color` of one `<p>` in each tree and checks it. Prints time, CPU and peak RSS.
//! Only throwaway synthetic data.

use bare::browser::*;
use bare::eng_new::Peek;
use bare::js_limits::HeapLimits;
use bare::js_limits::*;
use bare_html::tree;
use std::time::Instant;

fn die(msg: String) -> ! {
    eprintln!("FAIL: {msg}");
    std::process::exit(1)
}

fn status_kib(key: &str) -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok()).unwrap_or(0)
}

fn cpu_ms() -> u64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let rest = s.rsplit_once(')').map_or("", |x| x.1);
    let f: Vec<&str> = rest.split_whitespace().collect();
    let t = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    (t(11) + t(12)) * 10
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (name, scale): (&str, usize) = (args.get(1).map_or("style", String::as_str), args.get(2).and_then(|s| s.parse().ok()).unwrap_or(100));
    let big: String = (0..4000).map(|i| format!(".c{i}{{color:red}}")).collect::<String>() + "p{color:blue}";
    let eval = EvalLimits { max_steps: u64::MAX / 2, ..Default::default() };
    let mut b = Browser::new(tree::parse("<!doctype html><html><body></body></html>"), BrowserLimits::default(), eval, HeapLimits::default()).unwrap_or_else(|e| die(format!("browser: {e:?}")));
    let make = match name {
        "style" => "r.innerHTML = '<style>' + BIG + '</style><p></p>';",
        "adopted" => "const s = new CSSStyleSheet(); s.replaceSync(BIG); r.adoptedStyleSheets = [s]; r.innerHTML = '<p></p>';",
        "two" => "r.innerHTML = '<style>' + BIG + '</style><style>p { width: 5px }</style><style>p { height: ' + (i % 3 ? 2 : 3) + 'px }</style><p></p>';",
        "alike" => "r.innerHTML = '<style>p { color: blue } .x' + (i % 4) + ' { width: 1px }</style><p></p>';",
        _ => die(format!("case {name}")),
    };
    let src = format!("var BIG = {big:?}; var P = []; for (let i = 0; i < {scale}; i++) {{ const h = document.createElement('x-a'); document.body.appendChild(h); const r = h.attachShadow({{ mode: 'open' }}); {make} P.push(r.querySelector('p')); }} P.map(p => getComputedStyle(p).color).filter(c => c != 'rgb(0, 0, 255)').length");
    let (cpu0, t) = (cpu_ms(), Instant::now());
    let out = match b.run_script(&src) {
        Ok(v) => b.it.display(v),
        Err(e) => die(format!("script error {e:?}")),
    };
    if out != "0" {
        die(format!("wrong colors: {out}"));
    }
    println!("case={name} scale={scale} ok time_ms={:.0} cpu_ms={} peak_rss_kib={}", t.elapsed().as_secs_f64() * 1e3, cpu_ms() - cpu0, status_kib("VmHWM:"));
}
