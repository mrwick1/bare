//! A change that leaves the transitions and the animations as they are does not make them look at the page (`motion_quiet`).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

thread_local! {
    /// Turns `motion_quiet` off, and counts the looks that it saves.
    pub static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub static HITS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

const PAGE: &str = "<!doctype html><style>\
    @keyframes k{from{left:0px;opacity:.2}to{left:100px;opacity:1}}@keyframes s{to{width:90px}}@keyframes g{from{color:rgb(9,0,0)}to{color:rgb(0,99,0)}}.g{animation:g 500ms linear infinite}\
    i{display:block;position:relative;height:9px;width:20px}.k{animation:k 400ms linear infinite}.s{animation:s 300ms linear 2}\
    .t{transition:all 200ms linear}.w{width:60px}.c{color:rgb(200,0,0)}.h{display:none}[data-on]{opacity:.5}[data-on] i{color:rgb(0,0,200)}\
    .r:has([data-has]){width:70px}.q{container-type:inline-size}@container (min-width:50px){b{height:4px}}i:focus{top:3px}i:focus-within b{width:33px}:focus-visible{color:rgb(5,5,5)}p[hidden],u[hidden]{display:none}u{display:block;width:var(--v)}.t u{color:rgb(9,9,9)}u:nth-child(2n){opacity:.4}b{transition:height 100ms linear;display:block;height:1px}</style>\
    <link id=l><style id=x>.c{height:12px}</style>\
    <i id=e0 class=k></i><i id=e1 class=t><b id=e2></b></i><i id=e3 class='t r'><i id=e4 class=s></i></i><i id=e5 class=q><b id=e6></b></i><i id=e7></i>";

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

fn at(virtual_clock: bool) -> Browser {
    let mut b = Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    if virtual_clock {
        b.use_virtual_clock_at(1000.0).unwrap();
    }
    js(&mut b, "var log=[],E=[0,1,2,3,4,5,6,7].map(i=>document.getElementById('e'+i));\
        ['transitionrun','transitionend','transitioncancel','animationstart','animationiteration','animationend','animationcancel'].forEach(t=>document.addEventListener(t,e=>log.push(t+e.target.id+(e.propertyName||e.animationName)+Math.round(performance.now()))));\
        var read=()=>[...E,...document.querySelectorAll('u')].map(e=>{const c=getComputedStyle(e);return[c.left,c.opacity,c.width,c.height,c.color]+''}).join(' ');read()");
    b
}

#[test]
fn a_page_with_the_shortcut_moves_as_one_without() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    const CLASSES: [&str; 12] = ["k", "s", "t", "t w", "t c", "h", "", "k t w", "r t", "q", "q w", "s t c"];
    let before = HITS.get();
    for round in 0..std::env::var("ROUNDS").map_or(40, |r| r.parse().unwrap()) {
        let steps: Vec<(String, f64)> = (0..40)
            .map(|i| {
                let e = rnd(8);
                let change = match rnd(33) {
                    0..=7 => format!("E[{e}].setAttribute('data-ref','{i}')"),
                    8 => format!("E[{e}].toggleAttribute('data-on')"),
                    9 => format!("E[{e}].toggleAttribute('data-has')"),
                    10..=12 => format!("E[{e}].className='{}'", CLASSES[rnd(12)]),
                    13 => format!("E[{e}].style.left='{}px'", rnd(4) * 10),
                    14 => format!("E[{e}].setAttribute('title','{i}');E[{}].className='{}'", rnd(8), CLASSES[rnd(12)]),
                    15 => format!("document.getElementById('x').media='{}'", ["print", "all"][rnd(2)]),
                    16 => "document.getElementById('x').textContent+='.c{left:5px}'".to_string(),
                    17 => format!("E[{e}].remove();E[7].before(E[{e}])"),
                    18 => format!("document.fonts.size;E[{e}].id='e{e}';E[{e}].className+=' zz'"),
                    19 => format!("document.title+='{i}'"),
                    20 => format!("E[{e}].append(document.createComment('x'))"),
                    21 => format!("E[{e}].append('t{i}')"),
                    22 => format!("var d=document.createElement('u');d.className='{}';d.textContent='{i}';d.style.color='rgb(1,2,{i})';E[{e}].append(d)", ["", "c", "t", "s"][rnd(4)]),
                    23 => format!("document.documentElement.style.setProperty('--v','{}px')", rnd(5)),
                    24 => format!("var u=document.querySelectorAll('u');if(u.length)u[{e}%u.length].className='{}'", ["", "c", "t", "h", "s", "c t"][rnd(6)]),
                    25 => format!("var u=document.querySelectorAll('u');if(u.length)u[{e}%u.length].remove()"),
                    26 => format!("var u=document.querySelectorAll('u');if(u.length)E[{e}].prepend(u[{e}%u.length])"),
                    27 => format!("E[{e}].remove()"),
                    28 => format!("E[{e}].tabIndex=0;E[{e}].focus()"),
                    30 => format!("E[{e}].className='g'"),
                    31 => format!("var u=document.querySelectorAll('u');if(u.length)u[{e}%u.length].hidden^=1;E[{}].append(document.createElement('u'))", rnd(8)),
                    29 => "document.activeElement.blur()".to_string(),
                    _ => format!("E[{e}].getBoundingClientRect();E[{e}].setAttribute('aria-label','{i}')"),
                };
                let read = ["read()", "getComputedStyle(E[3]).width", "E[5].offsetWidth", "1", "document.fonts.size"][rnd(5)];
                (format!("{change};{read}"), [0.0, 0.0, 20.0, 60.0, 250.0][rnd(5)])
            })
            .collect();
        let (mut a, mut b) = (at(true), at(true));
        for (i, (step, ms)) in steps.iter().enumerate() {
            OFF.set(true);
            let old = js(&mut a, step);
            a.advance_time(*ms, 100_000).unwrap();
            let old = (old, js(&mut a, "log+''"));
            OFF.set(false);
            let new = js(&mut b, step);
            b.advance_time(*ms, 100_000).unwrap();
            let new = (new, js(&mut b, "log+''"));
            assert_eq!(new, old, "round {round} step {i}: {step}");
        }
        assert_eq!(js(&mut a, "read()"), js(&mut b, "read()"), "round {round}");
    }
    assert!(HITS.get() - before > 200, "{}", HITS.get() - before);
}

#[test]
fn a_script_that_numbers_the_elements_of_an_animated_page_styles_nothing() {
    for clock in [true, false] {
        let mut b = at(clock);
        let work = |b: &Browser| b.dom.computed.cache.borrow().as_ref().unwrap().rules.styled_elements();
        let before = work(&b);
        js(&mut b, "for(let i=0;i<50;i++)E.forEach((e,j)=>{e.setAttribute('data-ref',i*8+j);read()})");
        // The real clock can move the two animations a few times meanwhile.
        assert!(work(&b) - before <= if clock { 0 } else { 40 }, "the animations looked at the page");
    }
}

#[test]
fn a_change_beside_the_animations_styles_what_it_reaches() {
    for clock in [true, false] {
        let mut b = at(clock);
        js(&mut b, "document.body.insertAdjacentHTML('beforeend','<i class=k><i></i></i>'.repeat(100)+'<p id=p>x</p>');read();var p=document.getElementById('p')");
        js(&mut b, "document.head.insertAdjacentHTML('beforeend','<style>a:focus,a:hover{top:1px}a:focus-visible{left:3px}</style>');document.body.insertAdjacentHTML('beforeend','<a class=t href=x>'+'<i></i>'.repeat(30));document.querySelector('a').focus();read()");
        if clock {
            b.advance_time(500.0, 100_000).unwrap();
        }
        for change in ["p.className='c'+i", "p.append('x')", "document.title+='x'", "document.body.append(document.createComment('x'))", "p.append(document.createElement('u'))", "p.style.color='rgb(1,2,'+i+')'", "document.documentElement.style.setProperty('--zz',i)"] {
            let work = |b: &Browser| b.dom.computed.cache.borrow().as_ref().unwrap().rules.styled_elements();
            js(&mut b, &format!("var i=99;{change};read()"));
            let before = work(&b);
            js(&mut b, &format!("for(let i=0;i<10;i++){{{change};read()}}"));
            assert!(work(&b) - before < 200, "{change}: {}", work(&b) - before);
        }
    }
}

#[test]
fn a_focus_ring_that_changes_alone_reaches_its_rules() {
    let mut b = at(true);
    js(&mut b, "document.head.insertAdjacentHTML('beforeend','<style>:focus-visible{left:3px}:focus-visible+i{left:4px}</style>');document.body.insertAdjacentHTML('beforeend','<i id=f></i><i id=g></i>');var F=()=>[f,g].map(e=>getComputedStyle(e).left)+''");
    js(&mut b, "f.tabIndex=0;f.focus()");
    let f = b.dom.doc.borrow().user().focus.unwrap();
    let set = |b: &Browser, n, ring| b.dom.doc.borrow_mut().set_focus(n, ring);
    set(&b, Some(f), false);
    let none = js(&mut b, "F()");
    set(&b, Some(f), true);
    assert_eq!(js(&mut b, "F()"), "3px,4px");
    // Away and back with no read between: the focused element is the same.
    set(&b, None, false);
    set(&b, Some(f), false);
    assert_eq!(js(&mut b, "F()"), none);
}

/// The same steps with the shortcut and without it: what the page shows after them and the events are the same. Gives the number of saved looks.
fn same(html: &str, steps: &[&str]) -> u32 {
    let run = |off: bool| {
        OFF.set(off);
        let mut b = at(true);
        js(&mut b, &format!("document.body.insertAdjacentHTML('beforeend',`{html}`);E[0].className=E[4].className='';read()"));
        b.advance_time(100.0, 100_000).unwrap();
        // The events of a start ask for a look at the next change: take it now.
        js(&mut b, "document.title='x';document.body.append('x');read()");
        let out: Vec<String> = steps.iter().map(|s| {
            let now = js(&mut b, &format!("{s};read()"));
            b.advance_time(50.0, 100_000).unwrap();
            now + " " + &js(&mut b, "log+''")
        }).collect();
        OFF.set(false);
        out
    };
    let old = run(true);
    let before = HITS.get();
    assert_eq!(run(false), old);
    HITS.get() - before
}

/// In each of these an element gets a transition after a change that made no look, or that had to make one. What starts tells which style the
/// engine took for the old one.
const MORE: &str = "<style>.z{top:1px}.y{width:70px}[data-w] u{width:70px}.v{width:var(--v)}.n{width:inherit}.p0{width:30px}.p1{width:50px}@keyframes j{from,to{color:rgb(7,7,7)}}.j{animation:j 9s infinite}.m{color:rgb(7,7,7)}.o{transition:color 200ms linear}[data-t] u{transition:top 200ms linear;top:9px}u.f:focus{top:2px}</style>";

#[test]
fn a_hidden_element_has_no_old_style() {
    // `u` has another color when it comes back with a transition: it was not shown, so nothing starts.
    let html = format!("{MORE}<p id=p><u id=u>x</u></p>");
    assert!(same(&html, &["p.toggleAttribute('hidden')", "u.className='c t'", "p.toggleAttribute('hidden')", "u.className='t'"]) > 0);
    // The same for one that leaves the page.
    assert!(same(&html, &["w=u;read();w.remove()", "read();w.className='z t'", "p.append(w)", "w.className='t'"]) > 0);
}

#[test]
fn the_color_of_an_animation_is_not_the_color_of_the_page() {
    // `u` inherits the color that the animation shows. The transition that it gets later starts from the color of the page.
    let html = format!("{MORE}<p id=p class=g><u id=u>x</u></p>");
    same(&html, &["u.className='z'", "u.className='t'", "p.className=''", "u.className='t c'"]);
    // In the frame of the change the animation does not move.
    same(&html, &["read();u.className='z'", "read();u.className='o'", "u.className='t'"]);
    // The color of the page is now the one that the animation shows.
    let html = format!("{MORE}<p id=p class=j><u id=u>x</u></p>");
    same(&html, &["read();u.className='m'", "read();u.className='m o'", "1"]);
}

#[test]
fn a_transition_that_a_change_elsewhere_gives_starts() {
    let html = format!("{MORE}<p id=p><u id=u tabindex=0 class=f>x</u></p>");
    same(&html, &["p.toggleAttribute('data-t')", "1", "u.focus()", "1", "1", "1", "1", "u.blur()", "1"]);
}

#[test]
fn a_value_under_an_animation_is_a_value_of_the_page() {
    // The animation shows a width. The width of the page under it moves: by a rule, by a custom property and by `inherit`.
    for (class, change) in [("s", "p.toggleAttribute('data-w')"), ("s v", "document.documentElement.style.setProperty('--v','40px')"), ("s n", "p.className='p1'")] {
        let html = format!("{MORE}<p id=p class=p0><u id=u class='{class}'>x</u></p>");
        let end = format!("u.className='{}'", class.replace('s', "t"));
        same(&html, &["document.documentElement.setAttribute('style','--v:20px')", change, &end, "1"]);
    }
}

#[test]
fn an_element_that_left_the_page_takes_its_animations_with_it() {
    // One that runs, and one that is over: both start again.
    for (class, wait) in [("k", 1), ("s", 14)] {
        let html = format!("{MORE}<p id=p><u id=u class={class}>x</u></p>");
        let mut steps = vec!["q=p,w=u,read=()=>getComputedStyle(E[7]).left"];
        steps.resize(wait, "1");
        steps.extend(["q.remove()", "document.body.append(q)", "1", "w.remove()", "q.append(w)", "1"]);
        same(&html, &steps);
    }
}

#[test]
fn a_whole_cascade_between_two_changes_is_not_compared_by_number() {
    // Each frame gives each animation a new style. After some thousands of them the page is styled as a whole, and the styles get new numbers.
    let html = format!("{MORE}{}<p><u id=u>x</u></p>", (0..80).map(|i| format!("<i style='animation:k {}ms linear infinite'></i>", 9000 + i)).collect::<String>());
    let mut steps = vec!["1"; 70];
    steps.extend(["read();u.className='c'", "read();u.className='c t'", "read();u.className='t'", "1"]);
    let before = HITS.get();
    same(&html, &steps);
    // Look by look: a change in the same step as the whole cascade too.
    for n in 50..62 {
        let mut steps = vec!["1"; n];
        steps.extend(["read();u.className='c'", "read();u.className='c t'", "1"]);
        same(&html, &steps);
    }
    assert!(HITS.get() > before);
}
