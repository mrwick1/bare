//! A counter, a quote or an `attr()` in a `content` reads far from its box. A layout uses the last one all the same, and gives what a new one gives.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const CSS: &str = "body{counter-reset:n q}.k{counter-increment:n}.k::before{content:counter(n) ' ';font-size:20px}.t::before{content:counters(n,'.') '-';display:inline-block}\
    .t{counter-reset:n 8;display:inline-block}.o::before{content:open-quote}.o::after{content:close-quote}.o{quotes:'<' '>' '[[' ']]'}.a::after{content:attr(data-x);display:block;float:left}.a{display:flex}\
    .i{counter-increment:n 95}.g{display:grid;width:max-content}.h{display:none}.s{counter-set:n 7}";

fn page(body: &str) -> Browser {
    let limits = EvalLimits { max_steps: u64::MAX };
    Browser::new(tree::parse(&format!("<!doctype html><style>{CSS}</style><body>{body}")), BrowserLimits::default(), limits, HeapLimits::default()).expect("browser")
}

/// The layout of the last read, and how many fragments it took from the one before it.
fn read(b: &mut Browser) -> (String, usize) {
    b.run_script("document.body.offsetWidth").expect("script");
    let shared = b.dom.geometry.shared.borrow();
    let lay = &shared.as_ref().expect("read").lay.layout;
    (bare_layout::dump(&b.dom.doc.borrow(), lay), lay.kept.as_ref().map_or(0, |k| k.reused()))
}

fn fresh(b: &mut Browser) -> String {
    let f = b.render().expect("render");
    bare_layout::dump(&b.dom.doc.borrow(), &f.layout)
}

#[test]
fn a_counter_does_not_stop_the_reuse() {
    let rows: String = (0..200).map(|i| format!("<div class=k><p>row {i}</p></div>")).collect();
    let mut b = page(&format!("<div id=a>x</div><div>{rows}</div><div id=z>z</div>"));
    let mut last = 0;
    for w in ["10px", "20px", "30px"] {
        b.run_script(&format!("document.getElementById('z').style.width = '{w}'")).expect("script");
        last = read(&mut b).1;
    }
    assert!(last > 500, "no counter changed: {last}");
    // Each counter changes now.
    b.run_script("document.getElementById('a').className = 'k'").expect("script");
    let (now, _) = read(&mut b);
    assert!(now.contains("\"201\""), "{now}");
    assert_eq!(now, fresh(&mut b));
}

#[test]
fn a_kept_layout_with_counters_is_a_new_layout() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    const CLASSES: [&str; 12] = ["k", "t", "o", "a", "i", "g", "h", "s", "k t", "o k", "a k", ""];
    let mut reused = 0;
    for round in 0..12 {
        let mut b = page("<div id=r><p class=k>one<p class=t>two<p class=o>three</div>");
        b.run_script("var r = document.getElementById('r'), els = () => r.getElementsByTagName('*'), pick = n => els()[n % els().length] || r").expect("script");
        let mut frame = None;
        for step in 0..80 {
            let (n, c) = (rnd(1000), CLASSES[rnd(CLASSES.len())]);
            let js = match rnd(7) {
                0 | 1 => format!("var e = document.createElement(['div','p','span'][{n} % 3]); e.className = '{c}'; e.textContent = 'w{n}'; if (els().length < 60) pick({n}).append(e)"),
                2 => format!("var e = document.createElement('div'); e.className = '{c}'; r.prepend(e)"),
                3 => format!("if (els().length > 5) pick({n}).remove()"),
                4 => format!("pick({n}).className = '{c}'"),
                5 => format!("pick({n}).setAttribute('data-x', 'v{n}')"),
                _ => format!("pick({n}).style.width = '{}px'", 50 + n % 200),
            };
            b.run_script(&js).expect("script");
            let first = rnd(2) == 0;
            let mut seen = Vec::new();
            for turn in 0..2 {
                if (turn == 0) == first {
                    let (now, n) = read(&mut b);
                    reused += n;
                    seen.push(("read", now));
                } else {
                    // The window frame has its own layout.
                    let mut f = frame.take();
                    if f.as_mut().is_none_or(|f| b.refresh(f).expect("refresh").is_none()) {
                        let styles = b.restyle().expect("styles");
                        f = Some(b.render_with(styles, f).expect("frame"));
                    }
                    seen.push(("frame", bare_layout::dump(&b.dom.doc.borrow(), &f.as_ref().expect("made").layout)));
                    frame = f;
                }
            }
            let right = fresh(&mut b);
            for (what, now) in seen {
                if let Some((a, b)) = now.lines().zip(right.lines()).find(|(a, b)| a != b) {
                    panic!("round {round} step {step} {what} after {js}:\n{a}\n{b}");
                }
                assert_eq!(now.len(), right.len(), "round {round} step {step} {what} after {js}");
            }
        }
    }
    assert!(reused > 1000, "{reused}");
}
