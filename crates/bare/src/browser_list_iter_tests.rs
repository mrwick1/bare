//! `for of`, spread and `Array.from` over a list of the page read its members with no call of `next` and `length`. A page that changes one of
//! these, or changes the list between two steps, must see what the plain steps of the iterator give.

use crate::browser::Browser;
use crate::eng_new::Peek;

fn check(script: &str, want: &str) {
    let page = "<!doctype html><body><ul id=u class='x y z'><li id=a><li id=b><li id=c><li id=d></ul><form id=f><input name=n><input name=n></form><iframe id=w></iframe></body>";
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).unwrap();
    let head = "
        var out = [], u = document.getElementById('u'), HC = HTMLCollection.prototype;
        function ids(l) { return l.map(function (e) { return e && e.id !== undefined ? e.id : String(e) }).join('') }
        function each(l) { var r = []; for (var e of l) r.push(e); return r }
        function all(l) { out.push(ids([...l]), ids(Array.from(l)), ids(each(l))) }
        ";
    let v = b.run_script(&format!("{head}{script}; out.join(' ')")).expect("no limit");
    assert_eq!(b.it.display(v), want);
}

#[test]
fn each_kind_of_list_gives_its_members() {
    check("all(u.children); all(u.querySelectorAll('li')); all(u.classList); all(document.getElementsByName('n')); all(document.getElementsByClassName('none'))",
        "abcd abcd abcd abcd abcd abcd xyz xyz xyz      ");
    check("u.innerHTML = 't<b id=q></b>'; out.push([...u.childNodes].length, [...u.childNodes][1].id, [...u.children, 1, ...u.children].length, Math.max(...[...u.children].map(function () { return 7 })))", "2 q 3 7");
    check("out.push([...u.children.keys ? u.children.keys() : [0, 1, 2, 3]].join(), [...u.childNodes.keys()].join(), [...u.childNodes.entries()].map(function (e) { return e[0] + e[1].id }).join())", "0,1,2,3 0,1,2,3 0a,1b,2c,3d");
}

#[test]
fn a_list_that_changes_in_the_loop_is_live() {
    check("for (var e of u.children) { out.push(e.id); if (e.id == 'a') u.lastChild.remove(); if (e.id == 'b') { var n = document.createElement('li'); n.id = 'n'; u.appendChild(n) } }", "a b c n");
    check("for (var e of u.children) { out.push(e.id); e.remove() }", "a c");
    check("var i = u.children[Symbol.iterator](); out.push(i.next().value.id); u.innerHTML = ''; out.push(i.next().done); u.innerHTML = '<li><li><li>'; out.push(i.next().done, [...i].length)", "a true true 0");
    check("var i = u.children[Symbol.iterator](); i.next(); out.push(ids([...i]), i.next().done, [...i].length)", "bcd true 0");
    check("Array.from(u.children, function (e, i) { out.push(e.id + i); if (i == 1) u.lastChild.remove() })", "a0 b1 c2");
}

#[test]
fn a_changed_length_is_read_at_each_step() {
    check("all(u.children); Object.defineProperty(HC, 'length', { configurable: true, get: function () { return 2 } }); all(u.children)", "abcd abcd abcd ab ab ab");
    check("all(u.children); var l = u.children; Object.defineProperty(l, 'length', { value: 6 }); all(l); all(document.forms)", "abcd abcd abcd abcdundefinedundefined abcdundefinedundefined abcdundefinedundefined f f f");
    check("var d = Object.getOwnPropertyDescriptor(HC, 'length'), n = 0;
        Object.defineProperty(HC, 'length', { get: function () { n++; if (n == 2) u.lastChild.remove(); return d.get.call(this) } });
        out.push(ids([...u.children]), n)", "abc 4");
    check("all(u.children); Object.defineProperty(HC, 'length', { value: 1 }); all(u.children)", "abcd abcd abcd a a a");
    check("all(u.children); Object.setPrototypeOf(u.children, { length: 3, __proto__: HC }); all(u.children)", "abcd abcd abcd abc abc abc");
    // The getter of another list refuses this one.
    check("Object.defineProperty(HC, 'length', Object.getOwnPropertyDescriptor(DOMTokenList.prototype, 'length')); try { all(u.children) } catch (e) { out.push(e.name) }", "TypeError");
}

#[test]
fn a_changed_next_or_iterator_is_called() {
    check("var p = Object.getPrototypeOf([][Symbol.iterator]()), next = p.next, n = 0; p.next = function () { n++; return next.call(this) }; all(u.children); out.push(n)", "abcd abcd abcd 15");
    check("HC[Symbol.iterator] = function* () { yield 1; yield 2 }; all(u.children)", "12 12 12");
    check("function A() { this.n = 0 } A.from = Array.from; var r = A.from(u.children); out.push(r instanceof A, r.length, r[3].id)", "true 4 d");
    check("class B extends Array {} var r = B.from(u.children); out.push(r instanceof B, r.length)", "true 4");
}

#[test]
fn a_list_of_another_realm_gives_its_members() {
    check("var w = document.getElementById('w').contentWindow, d = w.document; d.body.innerHTML = '<p id=o></p><p id=p></p>';
        all(d.body.children); out.push(ids(w.Array.from(u.children)), w.Array.from(u.children) instanceof w.Array, ids(w.Array.from(d.body.children)));
        out.push(ids([...w.Array.prototype.values.call(u.children)]), ids(Array.from(w.Array.prototype.values.call(d.body.children))))",
        "op op op abcd true op abcd op");
}

#[test]
fn a_collection_in_the_loop_keeps_the_list() {
    check("u.innerHTML = '<li id=k>'.repeat(3000); var n = 0, junk; for (var r = 0; r < 20; r++) { for (var e of u.children) { junk = [e, { a: n }, 'x' + n]; n += e.id == 'k' } n += [...u.children].length + Array.from(u.children).length } out.push(n)", "180000");
}

#[test]
fn a_list_with_a_huge_length_stops_at_the_step_limit() {
    for read in ["[...l]", "Array.from(l)", "for (var e of l);"] {
        let lim = crate::js_limits::EvalLimits { max_steps: 200_000, ..Default::default() };
        let mut b = Browser::new(bare_html::tree::parse("<!doctype html><body><p>"), Default::default(), lim, Default::default()).unwrap();
        let r = b.run_script(&format!("var l = document.body.children; Object.defineProperty(l, 'length', {{ value: 1e12 }}); {read}"));
        assert!(matches!(r, Err(crate::eng_new::NewFault::Limit(_))), "{read}");
    }
}
