//! `children`, `childNodes`, `rows` and `cells` stay right while a page changes, though an attribute does not make them again (`Document::tree_revision`).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect("script");
    b.it.display(v)
}

#[test]
fn an_attribute_moves_no_list_of_children() {
    let mut doc = tree::parse("<p>x</p>");
    let p = doc.children(doc.root()).next().unwrap();
    let (tree, all) = (doc.tree_revision(), doc.revision());
    doc.set_attr(p, "class", "x");
    doc.set_attr(p, "title", "x");
    assert!(doc.remove_attr(p, "title"));
    doc.set_ui(p, 1);
    assert!(doc.tree_revision() == tree && doc.revision() == all + 4);
    let b = doc.children(p).next().unwrap();
    doc.detach(b);
    assert!(doc.tree_revision() > tree);
}

#[test]
fn random_changes_give_the_lists_that_a_walk_gives() {
    let mut b = Browser::new(tree::parse("<body><div id=d><p>1</p>x<p>2</p></div><table id=t><tr><td>1<tr><td>2<td>3</table><select id=s><option>1</select>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let out = js(&mut b, "var seed = 7, bad = [], read = 0;
        const next = (n) => (seed = (seed * 48271) % 2147483647) % n, one = (l) => l[next(l.length)];
        const walk = (n, f) => { const out = []; for (let c = n.firstChild; c; c = c.nextSibling) if (f(c)) out.push(c); return out; };
        const same = (what, list, want) => { read++; if (list.length !== want.length || want.some((n, i) => list[i] !== n || list.item(i) !== n) || list[want.length] !== undefined) bad.push(what + ' ' + step); };
        const el = (c) => c.nodeType === 1, named = (...t) => (c) => t.includes(c.localName);
        for (var step = 0; step < 1000; step++) {
            const all = [...document.body.querySelectorAll('*')], n = one(all), m = one(all), p = document.createElement(one(['p', 'td', 'tr', 'tbody', 'option', 'div']));
            try {
                switch (next(14)) {
                    case 0: n.append(p); break;
                    case 1: n.before(p, 'text'); break;
                    case 2: if (all.length > 40) n.remove(); break;
                    case 3: n.insertBefore(m, n.firstChild); break;
                    case 4: n.innerHTML = '<p>a<i>b</i></p>c'; break;
                    case 5: n.replaceWith(p); break;
                    case 6: n.textContent = 'x'; break;
                    case 7: n.append('y', 'z'); n.normalize(); break;
                    case 8: n.insertAdjacentHTML('afterbegin', '<tr><td>1'); break;
                    case 9: n.outerHTML = '<div><table><tr><td></table></div>'; break;
                    default: n.className = 'k' + step; n.toggleAttribute('hidden'); n.id = 'i' + step;
                }
            } catch (e) {}
            if (!document.body.firstElementChild) document.body.innerHTML = '<div><p>1</p></div><table><tr><td>1</table>';
            for (const n of [document.body, ...document.body.querySelectorAll('*')].slice(0, 60)) {
                same('children', n.children, walk(n, el));
                same('childNodes', n.childNodes, walk(n, () => true));
                if (n.localName === 'tr') same('cells', n.cells, walk(n, named('td', 'th')));
                if (n.localName === 'tbody') same('rows', n.rows, walk(n, named('tr')));
                if (n.localName === 'table') same('tBodies', n.tBodies, walk(n, named('tbody')));
            }
        }
        bad.slice(0, 5).join() + (read > 50000 ? ' many' : ' few ' + read)");
    assert_eq!(out, " many");
}
