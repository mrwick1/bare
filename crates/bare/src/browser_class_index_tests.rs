//! The class index (`crates/html/src/dom/classes.rs`): a query gives the same elements as a walk of the tree.

use crate::browser::Browser;
use crate::eng_new::Peek;

/// `walk(root, test)` is the plain walk; `same(root, selector, test)` compares it with the three query calls.
const LIB: &str = "
    var bad = [], checks = 0;
    function walk(root, test) { var out = [], w = document.createTreeWalker(root, 1), n; while ((n = w.nextNode())) if (test(n)) out.push(n); return out; }
    function has(n, c) { return n.classList.contains(c); }
    function same(root, sel, test) {
        var want = walk(root, test), all = root.querySelectorAll(sel), one = root.querySelector(sel);
        checks++;
        if (all.length !== want.length || want.some(function (n, i) { return n !== all[i]; }) || one !== (want[0] || null)) bad.push(sel + ' ' + want.length + ' ' + all.length);
    }
    function byClass(root, names) {
        var want = walk(root, function (n) { return names.split(' ').every(function (c) { return has(n, c); }); }), got = root.getElementsByClassName(names);
        checks++;
        if (got.length !== want.length || want.some(function (n, i) { return n !== got[i]; })) bad.push('by ' + names);
    }
    var seed = 5;
    function rnd(n) { seed = (seed * 48271) % 2147483647; return seed % n; }";

fn run(script: &str) -> String {
    let rows: String = (0..700).map(|i| format!("<div class='row r{}'><b class='x y{}'>t</b></div>", i, i % 90)).collect();
    let page = format!("<!doctype html><style>.x {{ color: red }}</style><body><main id=m>{rows}</main><aside id=a class=side></aside></body>");
    let mut b = Browser::new(bare_html::tree::parse(&page), Default::default(), Default::default(), Default::default()).unwrap();
    let v = b.run_script(&format!("{LIB}\n{script}")).expect("no limit");
    b.it.display(v)
}

#[test]
fn queries_give_what_a_walk_gives_after_random_changes() {
    let out = run("
        var m = document.getElementById('m'), a = document.getElementById('a'), off = document.createElement('div'), names = ['p', 'q', 'sel', 'r5', 'y7', 'gone', 'row'];
        for (var i = 0; i < 12; i++) document.querySelector('.none' + i);
        for (var step = 0; step < 500; step++) {
            var rows = m.children, el = rows[rnd(rows.length)], c = names[rnd(names.length)];
            switch (rnd(9)) {
                case 0: el.classList.toggle(c); break;
                case 1: el.className = c + ' k' + step; break;
                case 2: el.removeAttribute('class'); break;
                case 3: m.appendChild(el.cloneNode(true)); break;
                case 4: a.innerHTML = '<p class=\"' + c + '\"><i class=\"z ' + c + '\"></i></p>'; break;
                case 5: el.remove(); off.appendChild(el); break;
                case 6: if (off.firstChild) m.insertBefore(off.firstChild, el); break;
                case 7: m.insertBefore(el, m.firstChild); break;
                case 8: el.insertAdjacentHTML('beforeend', '<u class=\"' + c + '\">n</u>'); break;
            }
            if (step % 5) continue;
            names.concat('none' + step, 'k' + (step - 1)).forEach(function (c) { same(document, '.' + c, function (n) { return has(n, c); }); });
            same(m, '.p, i.q, .sel', function (n) { return has(n, 'p') || n.localName === 'i' && has(n, 'q') || has(n, 'sel'); });
            same(document, 'main > .q.k' + (step - 1), function (n) { return n.parentNode === m && has(n, 'q') && has(n, 'k' + (step - 1)); });
            same(document, '.p .y7', function (n) { if (!has(n, 'y7')) return false; while ((n = n.parentElement)) if (has(n, 'p')) return true; return false; });
            same(off, '.y7', function (n) { return has(n, 'y7'); });
            byClass(document, c); byClass(m, 'x y7'); byClass(document, 'none');
        }
        checks + ' ' + bad.slice(0, 5).join('; ')");
    assert_eq!(out, "1600 ", "{out}");
}

#[test]
fn a_class_that_moves_over_many_elements_is_found_with_few_steps() {
    let out = run("
        var rows = document.querySelectorAll('.row'), n = 0;
        for (var i = 0; i < 20000; i++) {
            var r = rows[i % rows.length];
            var old = document.querySelector('.selected');
            if (old) old.classList.remove('selected');
            r.classList.add('selected');
            if (document.querySelector('.selected') === r && !document.querySelector('.dialog')) n++;
        }
        n");
    assert_eq!(out, "20000");
}
