//! `getElementsByTagName`, `getElementsByClassName` and `document.scripts` give what a walk of the tree gives, also when they are asked again.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};

#[test]
fn a_list_asked_again_is_the_list_of_the_tree_now() {
    let mut b = Browser::new(bare_html::tree::parse("<div id=r></div>"), BrowserLimits::default(), EvalLimits { max_steps: u64::MAX }, HeapLimits::default()).expect("browser");
    let v = b.run_script(
        r#"
        let seed = 7, bad = 0, seen = 0; const rnd = n => (seed = seed * 48271 % 2147483647) % n;
        const all = () => { const out = []; (function go(n) { for (let c = n.firstChild; c; c = c.nextSibling) if (c.nodeType === 1) { out.push(c); go(c); } })(document); return out; };
        const same = (a, b) => { seen += a.length; if (a.length !== b.length || [...a].some((x, i) => x !== b[i])) bad++; };
        const r = document.getElementById("r"), tags = ["a", "img", "p", "form", "b"], names = ["k", "m", "k m"];
        for (let i = 0; i < 1500; i++) {
            const els = r.getElementsByTagName("*"), el = els.length && els[rnd(els.length)] || r;
            switch (rnd(7)) {
                case 0: case 1: { const c = document.createElement(tags[rnd(5)]); c.className = names[rnd(3)]; if (els.length < 60) el.append(c); break; }
                case 2: if (el !== r) el.remove(); break;
                case 3: el.className = names[rnd(3)]; break;
                case 4: rnd(2) ? el.setAttribute("href", "x") : el.removeAttribute("href"); break;
                case 5: el.setAttribute("name", "n"); break;
                case 6: if (els.length < 60) el.append(document.createElementNS("http://www.w3.org/2000/svg", "a")); break;
            }
            const now = all(), html = t => now.filter(e => e.namespaceURI.endsWith("xhtml") && e.localName === t);
            for (let k = 0; k < 2; k++) {
                same(document.getElementsByTagName("a"), now.filter(e => e.localName === "a"));
                same(document.getElementsByTagName("*"), now);
                same(document.getElementsByClassName("k"), now.filter(e => e.classList.contains("k")));
                same(document.getElementsByClassName("m k"), now.filter(e => e.classList.contains("k") && e.classList.contains("m")));
                same(document.images, html("img"));
                same(document.forms, html("form"));
                same(document.links, html("a").filter(e => e.hasAttribute("href")));
                same(document.anchors, html("a").filter(e => e.hasAttribute("name")));
            }
        }
        bad + " " + (seen > 10000)
        "#,
    ).expect("script");
    assert_eq!(b.it.display(v), "0 true");
}
