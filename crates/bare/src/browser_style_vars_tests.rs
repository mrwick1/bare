use super::*;
use crate::browser::Browser;
use crate::eng_new::Peek;

const LIM: Lim = Lim { bytes: 1 << 20, decls: 8192 };

/// The parse as it was: each declaration walks the whole list.
fn slow(text: &str) -> Vec<Decl> {
    let (parsed, _) = parse_declarations_capped(text, LIM.decls);
    let mut list = Vec::new();
    for p in &parsed {
        absorb(&mut list, classify(&p.name, p.value, p.important), true);
    }
    list
}

#[test]
fn a_parse_gives_the_same_list_as_a_walk_for_each_declaration() {
    const NAMES: [&str; 22] = [
        "--a", "--b", "--c", "--A", "--d", "margin", "margin-left", "margin-top", "padding", "padding-top", "border", "border-left",
        "border-left-width", "border-width", "transform", "stroke-dasharray", "stroke-dashoffset", "color", "background", "background-color",
        "no-such-name", "font",
    ];
    const VALUES: [&str; 9] = ["1px", "2px", "red", "none", "translateX(3px)", "var(--a)", "1px solid red", "inherit", "12px serif"];
    let mut seed = 7u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) as usize % n
    };
    for round in 0..4000 {
        let mut text = String::new();
        for _ in 0..next(if round % 2 == 0 { 8 } else { 45 }) {
            let bang = if next(5) == 0 { " !important" } else { "" };
            text.push_str(&format!("{}: {}{bang}; ", NAMES[next(NAMES.len())], VALUES[next(VALUES.len())]));
        }
        let mut charge = |_| Ok::<(), crate::eng::Fault<crate::eng_new::New>>(());
        assert!(parse(&text, LIM, &mut charge).ok().unwrap() == slow(&text), "{text}");
    }
}

#[test]
fn many_variables_on_one_element_cost_few_steps_and_read_back() {
    let mut b = Browser::new(bare_html::tree::parse("<div id=a></div><div id=b></div>"), Default::default(), Default::default(), Default::default()).unwrap();
    let r = b.run_script(
        "var a = document.getElementById('a'), b = document.getElementById('b'), i;
        for (i = 0; i < 1000; i++) a.style.setProperty('--v' + i, i);
        for (i = 0; i < 200; i++) { b.style.setProperty('--w' + i, i); a.style.setProperty('--v' + i, -i); }
        a.style.removeProperty('--v5');
        var one = [a.style.length, a.style.getPropertyValue('--v3'), a.style.getPropertyValue('--v5'), a.style.getPropertyValue('--v999'), b.style.length, a.style[0]].join();
        a.setAttribute('style', a.getAttribute('style') + ' --v3: x;');
        var two = [a.style.getPropertyValue('--v3'), getComputedStyle(a).getPropertyValue('--v999')].join();
        a.setAttribute('style', 'color: red');
        one + '|' + two + '|' + a.style.cssText",
    );
    let v = r.expect("no limit");
    assert_eq!(b.it.display(v), "999,-3,,999,200,--v0|x,999|color: red;");
}
