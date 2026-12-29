//! The radios of a group come from a kept list of the named inputs: it must follow each change of the page.

use crate::browser::Browser;
use crate::eng_new::Peek;

fn run(page: &str, script: &str) -> String {
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).unwrap();
    let v = b.run_script(script).expect("no limit");
    b.it.display(v)
}

#[test]
fn a_group_follows_the_changes_of_the_page() {
    let page = "<form id=f><input type=radio name=a id=1><input type=radio name=a id=2 checked><input name=a id=t></form>
        <form id=g><input type=radio name=a id=3 checked></form><input type=radio name=a id=4 checked><input type=radio name=b id=5 checked>";
    let out = run(page, "
        var $ = function (i) { return document.getElementById(i); }, out = [];
        function on() { return [1, 2, 3, 4, 5, 6].filter(function (i) { return $(i) && $(i).checked; }).join(''); }
        function set(i) { $(i).checked = true; out.push(on()); }
        out.push(on()); set(1);
        $(5).name = 'a'; set(5);
        $(4).setAttribute('form', 'f'); set(4);
        $('t').type = 'radio'; $('t').id = '6'; set(6);
        $(2).type = 'text'; $(2).checked = true; set(1);
        $('g').appendChild($(1)); set(3);
        var n = document.createElement('input'); n.type = 'radio'; n.name = 'a'; n.id = '2x'; $('g').appendChild(n); n.checked = true; out.push(on());
        $(6).remove(); set(4); set(4);
        $(4).checked = false; out.push(on());
        out.join(' ')");
    assert_eq!(out, "2345 1345 135 345 356 1235 235 25 245 245 25");
}

#[test]
fn many_groups_cost_few_steps() {
    let rows: String = (0..2000).map(|i| format!("<p><input type=radio name=q{i}><input type=radio name=q{i}></p>")).collect();
    let out = run(&rows, "
        var all = document.querySelectorAll('input'), n = 0, i;
        for (var k = 0; k < 3; k++) for (i = 0; i < all.length; i++) all[i].checked = true;
        for (i = 0; i < all.length; i++) n += all[i].checked;
        n + ' ' + all[1].checked");
    assert_eq!(out, "2000 true");
}
