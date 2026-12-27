//! `value` of a slider and of a color input: they always have one (HTML, "value sanitization algorithm"). The values are from Chrome 159.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn a_slider_and_a_color_input_always_have_a_good_value() {
    let run = || {
        let html = "<input type=range id=a><input type=range id=b max=1 step=.1><input type=range id=e max=1 step=.1 value=.33><input type=color id=c><input type=color id=d value='#00FF88'>";
        let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        let mut js = |src: &str| {
            let v = b.run_script(src).ok().expect("the script runs");
            b.it.display(v)
        };
        assert_eq!(js("var $ = i => document.getElementById(i); ['a', 'b', 'c', 'd'].map(i => $(i).value).join()"), "50,0.5,#000000,#00ff88");
        assert_eq!(js("$('b').value = .33; [$('b').value, $('e').value].join()"), "0.3,0.33");
        assert_eq!(js("['050', '5.0', '+5', ' 5', '5.', '-0'].map(v => ($('a').value = v, $('a').value)).join()"), "50,5,50,50,50,0");
        assert_eq!(js("$('a').value = 300; $('b').value = 'x'; $('c').value = 'red'; ['a', 'b', 'c'].map(i => $(i).value).join()"), "100,0.5,#000000");
        assert_eq!(js("$('b').max = '.2'; $('b').value"), "0.2");
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap();
}
