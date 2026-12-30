//! Load test for `element.animate()`. One case per process.
//!
//!   animate_load together SCALE   SCALE*1000 elements start an animation in one script, then 10 looks, 20 ms apart
//!   animate_load forwards SCALE   SCALE*1000 animations with `fill: 'forwards'` on one element, 10 in each 20 ms, a look after each
//!   animate_load one SCALE        a page of 5,000 elements; SCALE*10 times: one start, then a look
//!   animate_load style SCALE      the same as `one`, but with a write of `style.opacity` in place of the start
//!
//! The value of each look is compared with the formula. It prints the peak memory.

use bare::browser::*;
use bare::eng_new::Peek;
use bare::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn die(msg: String) -> ! {
    eprintln!("FAIL: {msg}");
    std::process::exit(1)
}

fn run(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => die(format!("script error {e:?} in {src}")),
    }
}

fn is(b: &mut Browser, src: &str, want: &str) {
    let got = run(b, src);
    if got != want {
        die(format!("{src}: {got}, not {want}"));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, mode, scale] = &args[..] else { die("usage: animate_load together|forwards|one|style SCALE".into()) };
    let (mode, scale) = (mode.clone(), scale.parse::<usize>().unwrap_or_else(|_| die("bad scale".into())));
    let t = std::thread::Builder::new().stack_size(if cfg!(debug_assertions) { 64 << 20 } else { 8 << 20 }).spawn(move || exec(&mode, scale)).unwrap();
    t.join().unwrap_or_else(|_| die("panic".into()));
}

fn exec(mode: &str, scale: usize) {
    let n = match mode {
        "together" => scale * 1000,
        "forwards" => 1,
        "one" | "style" => 5000,
        _ => die(format!("no mode {mode}")),
    };
    let page = format!("<!doctype html><style>i{{color:red}}.a i{{opacity:1}}</style><body class=a>{}", "<i>x</i>".repeat(n));
    let limits = EvalLimits { max_steps: 5_000_000_000, ..Default::default() };
    let mut b = Browser::new(tree::parse(&page), BrowserLimits::default(), limits, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    run(&mut b, "var I = document.getElementsByTagName('i'), last = I[I.length - 1]; function o(e) { return +(+getComputedStyle(e).opacity).toFixed(3) } o(last)");
    match mode {
        "together" => {
            run(&mut b, "for (var i = 0; i < I.length; i++) I[i].animate([{ opacity: 0 }, { opacity: 1 }], 400); 0");
            for look in 1..=10 {
                b.advance_time(20.0, 100_000).unwrap();
                is(&mut b, "o(I[0]) + ' ' + o(last)", &format!("{0} {0}", f64::from(look * 5) / 100.0));
            }
        }
        "forwards" => {
            for k in 1..=scale * 100 {
                run(&mut b, &format!("for (var i = 0; i < 10; i++) last.animate({{ opacity: [1, {k} % 9 / 10] }}, {{ duration: 10, fill: 'forwards' }}); 0"));
                b.advance_time(20.0, 100_000).unwrap();
                is(&mut b, "o(last) + ' ' + last.getAnimations().length", &format!("{} 1", (k % 9) as f64 / 10.0));
            }
        }
        _ => {
            for k in 0..scale * 10 {
                if mode == "one" {
                    run(&mut b, &format!("I[{k}].animate([{{ opacity: 0 }}, {{ opacity: 1 }}], {{ duration: 40, fill: 'forwards' }}); 0"));
                } else {
                    run(&mut b, &format!("I[{k}].style.opacity = 0.5; 0"));
                }
                b.advance_time(20.0, 100_000).unwrap();
                is(&mut b, &format!("o(I[{k}])"), "0.5");
            }
        }
    }
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    println!("{mode} {scale}: ok, {}", s.lines().find(|l| l.starts_with("VmHWM")).unwrap_or(""));
}
