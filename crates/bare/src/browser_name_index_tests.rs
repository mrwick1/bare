//! The index of names (`crates/html/src/dom/classes.rs`): a query by tag, attribute or id gives the same elements as a walk of the tree.

use crate::browser::Browser;
use crate::eng_new::Peek;

const LIB: &str = "
    var bad = [], checks = 0;
    function walk(root, test) { var out = [], w = document.createTreeWalker(root, 1), n; while ((n = w.nextNode())) if (test(n)) out.push(n); return out; }
    function up(n, test) { while ((n = n.parentElement)) if (test(n)) return true; return false; }
    function same(root, sel, test) {
        var want = walk(root, test), all = root.querySelectorAll(sel), one = root.querySelector(sel);
        checks++;
        if (all.length !== want.length || want.some(function (n, i) { return n !== all[i]; }) || one !== (want[0] || null)) bad.push(sel + ' ' + want.length + ' ' + all.length);
    }
    var seed = 7;
    function rnd(n) { seed = (seed * 48271) % 2147483647; return seed % n; }";

fn run(script: &str) -> String {
    let rows: String = (0..700).map(|i| format!("<div class=row><b data-n={i}>t</b></div>")).collect();
    let page = format!("<!doctype html><body><main id=m>{rows}</main><aside id=a></aside></body>");
    let mut b = Browser::new(bare_html::tree::parse(&page), Default::default(), Default::default(), Default::default()).unwrap();
    let v = b.run_script(&format!("{LIB}\n{script}")).expect("no limit");
    b.it.display(v)
}

#[test]
fn queries_by_name_give_what_a_walk_gives_after_random_changes() {
    let out = run("
        var m = document.getElementById('m'), a = document.getElementById('a'), off = document.createElement('div');
        for (var i = 0; i < 12; i++) document.querySelector('[none' + i + ']');
        for (var step = 0; step < 600; step++) {
            var rows = m.children, el = rows[rnd(rows.length)], k = 'data-' + 'pqr'[rnd(3)], t = ['u', 'x-y', 'svg', 'input'][rnd(4)];
            switch (rnd(12)) {
                case 0: el.setAttribute(k, 'v' + step); break;
                case 1: el.removeAttribute(k); break;
                case 2: el.toggleAttribute(k); break;
                case 3: m.appendChild(el.cloneNode(true)); break;
                case 4: a.innerHTML = '<p ' + k + '=1><' + t + ' name=f></' + t + '></p>'; break;
                case 5: el.remove(); off.appendChild(el); break;
                case 6: if (off.firstChild) m.insertBefore(off.firstChild, el); break;
                case 7: m.insertBefore(document.createElement(t), m.firstChild); break;
                case 8: el.insertAdjacentHTML('beforeend', '<' + t + ' ' + k + '></' + t + '>'); break;
                case 9: el.id = 'i' + rnd(20); break;
                case 10: el.dataset.p = step; break;
                case 11: el.setAttributeNS(null, 'data-q', '1'); break;
            }
            if (step % 5) continue;
            ['data-p', 'data-q', 'data-r', 'none' + step].forEach(function (k) { same(document, '[' + k + ']', function (n) { return n.hasAttribute(k); }); });
            ['u', 'x-y', 'svg', 'input', 'none' + step].forEach(function (t) { same(m, t, function (n) { return n.localName === t; }); });
            same(document, '[data-p^=v], input[name=f], video', function (n) { return (n.getAttribute('data-p') || '')[0] === 'v' || n.localName === 'input' && n.getAttribute('name') === 'f'; });
            same(document, '#i3', function (n) { return n.id === 'i3'; });
            same(document, '#i3 b, .none [data-p]', function (n) { return n.localName === 'b' && up(n, function (p) { return p.id === 'i3'; }); });
            same(document, 'main > [data-q] input', function (n) { return n.localName === 'input' && up(n, function (p) { return p.parentNode === m && p.hasAttribute('data-q'); }); });
            same(document, 'b:not([none])[data-n=\"5\"]', function (n) { return n.localName === 'b' && n.getAttribute('data-n') === '5'; });
            same(off, '[data-p]', function (n) { return n.hasAttribute('data-p'); });
        }
        checks + ' ' + bad.slice(0, 5).join('; ')");
    assert_eq!(out, "1800 ", "{out}");
}

/// An element that a script made before the index, and that gets its first attribute after it.
#[test]
fn an_attribute_that_comes_after_the_index_is_found() {
    let out = run("
        var el = document.createElement('q'), kept = document.querySelectorAll('.row')[400];
        for (var i = 0; i < 12; i++) document.querySelector('[none' + i + ']');
        var before = document.querySelectorAll('[late]').length;
        document.body.append(el); el.setAttribute('late', ''); kept.setAttribute('late', 'x');
        var two = document.querySelectorAll('[late]').length;
        el.removeAttribute('late');
        [before, two, document.querySelectorAll('[late]').length, document.querySelector('#nobody b'), document.querySelectorAll('q').length].join()");
    assert_eq!(out, "0,2,1,,1", "{out}");
}
