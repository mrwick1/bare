//! `motion_seen` looks only at the elements that have a transition and changed. The events and the values must be the ones of a look at all of
//! them: `GOLD` holds the hashes that the code before that change gave. (2026-12-30: one of the 200 looks has two values that are some ms newer: an end takes no cascade.)

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const CSS: &str = "@keyframes k { to { opacity: .2 } } .a { transition: all .2s } .c { transition: color .1s, transform .3s ease-in 20ms } .d { color: red; width: calc(10% + 4px) } \
.e { transform: translateX(9px); opacity: .5 } .f { transform: scale(.5) rotate(3deg); filter: blur(2px) } .g { display: none } .h { animation: k .15s } .i { box-shadow: 0 0 4px red; border-radius: 8px } \
.j { transition: none } #n3 .d { margin-left: 5px }";

const EDITS: &str = r#"
var log = [], C = 'acdefghij', all = [].slice.call(document.querySelectorAll('.t'));
['animationstart', 'animationend', 'animationcancel', 'transitionrun', 'transitionstart', 'transitionend', 'transitioncancel'].forEach(function (t) {
  document.addEventListener(t, function (e) { log.push(t + ':' + e.target.id + ':' + (e.animationName || e.propertyName) + ':' + e.elapsedTime) }) });
var S = 7; function R(n) { S = (S * 1103515245 + 12345) % 2147483648; return Math.floor(S / 65536) % n }
function edit() {
  var e = all[R(all.length)], o = all[R(all.length)];
  switch (R(8)) {
    case 0: case 1: case 2: var c = C[R(C.length)]; if (c !== 'g' || R(3) === 0) e.classList.toggle(c); else all.forEach(function (x) { x.classList.remove(c) }); break;
    case 3: e.style.color = ['blue', 'rgb(1, 2, 3)', ''][R(3)]; break;
    case 4: e.style.width = ['calc(5% + 3px)', 'calc(5% + 9px)', '40px', ''][R(4)]; break;
    case 5: e.style.transform = ['translate(3px, 4px)', 'rotate(9deg)', 'scale(2)', ''][R(4)]; break;
    case 6: if (R(3)) document.body.appendChild(e); else if (!e.contains(o) && o !== e) o.appendChild(e); break;
    case 7: e.parentNode && R(3) === 0 ? e.remove() : e.style.opacity = ['.3', '.9', ''][R(3)]; break;
  }
}
function look() { return all.map(function (e) { var s = getComputedStyle(e); return s.color + s.opacity + s.transform + s.width }).join() }
"#;

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{e:?}"),
    }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

#[test]
fn random_changes_give_the_events_and_the_values_of_a_look_at_all_elements() {
    let body: String = (0..12).map(|i| format!("<div class='t {}' id=n{i}>x<span class='t c' id=s{i}>y</span></div>", ["a", "c", "", "a h"][i % 4])).collect();
    let html = format!("<!doctype html><style>{CSS}</style>{body}");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(&mut b, EDITS);
    let mut values = String::new();
    for i in 0..600 {
        js(&mut b, if i % 5 == 0 { "edit(), edit(), edit()" } else { "edit()" });
        if i % 3 == 0 {
            values += &js(&mut b, "look()");
        }
        b.advance_time([0.0, 17.0, 40.0, 130.0][i % 4], 100_000).unwrap();
    }
    // The cancels of one step have the order of a hash map.
    let log = js(&mut b, "log.length + ' ' + log.slice().sort().join(' ')");
    let count = log.split(' ').next().unwrap().to_string();
    assert_eq!((count.as_str(), fnv(&log), fnv(&values)), GOLD);
}

const GOLD: (&str, u64, u64) = ("530", 9367902402757030814, 7160289010510652697);
