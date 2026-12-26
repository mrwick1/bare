//! `@container` and the container units, through scripts and through a window frame. The expected values are read from the standard by hand.

use crate::browser::*;
use crate::browser_ui::Frame;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_css::values::{Length, Property, Value};
use bare_html::{dom::NodeId, tree};

const PAGE: &str = "<!doctype html><style>body{margin:0}.c{container:card/inline-size;width:500px;padding:0 10px}.n{container-type:inline-size;width:50%}\
    p{margin:0;height:10px}@container (min-width:400px){p{height:20px}}@container card (width<400px){p{height:40px}}\
    @container nobody (width>0px){p{height:99px}}i{display:block;width:50cqw;height:calc(1cqi + 1px)}</style>\
    <div class=c id=c><p id=p>x</p><div class=n><p id=q>y</p><i id=i></i></div></div><p id=r>z</p><i id=o></i>";

fn at(page: &str) -> Browser {
    Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn find(b: &Browser, id: &str) -> NodeId {
    let doc = b.dom.doc.borrow();
    let mut all = vec![doc.root()];
    while let Some(n) = all.pop() {
        if doc.attr(n, bare_html::dom::Atom::ID) == Some(id) {
            return n;
        }
        all.extend(doc.children(n));
    }
    panic!("{id}")
}

#[test]
fn a_read_sees_the_size_of_the_container() {
    let mut b = at(PAGE);
    let read = "['p','q','r'].map(i=>getComputedStyle(document.getElementById(i)).height).join()";
    // `q` is in the inner container, 250 wide, and that has no name: `card` is the outer one.
    assert_eq!(js(&mut b, read), "20px,10px,10px");
    assert_eq!(js(&mut b, "let r=document.getElementById('i').getBoundingClientRect();r.width+','+r.height"), "125,3.5");
    // No container: the window.
    assert_eq!(js(&mut b, "document.getElementById('o').offsetWidth==innerWidth/2"), "true");
    assert_eq!(js(&mut b, &format!("document.getElementById('c').style.width='300px';{read}")), "40px,40px,10px");
    assert_eq!(js(&mut b, "document.getElementById('i').offsetWidth"), "75");
    assert_eq!(js(&mut b, &format!("document.getElementById('c').style.containerType='normal';{read}")), "10px,10px,10px");
}

#[test]
fn a_frame_settles_and_follows() {
    let mut b = at(PAGE);
    let styles = b.restyle().expect("styles");
    let mut f = b.render_with(styles, None).expect("frame");
    let height = |b: &Browser, f: &Frame, id| f.styles.style(find(b, id)).expect("style").get(Property::Height);
    let px = |x| Value::Length(Length::Px(x));
    assert_eq!((height(&b, &f, "p"), height(&b, &f, "q"), height(&b, &f, "i")), (px(20.0), px(10.0), px(3.5)));
    b.run_script("document.getElementById('c').style.width='300px'").expect("script");
    assert!(b.refresh(&mut f).expect("refresh").is_some());
    assert_eq!((height(&b, &f, "p"), height(&b, &f, "q"), height(&b, &f, "i")), (px(40.0), px(40.0), px(2.5)));
    // Nothing moved: nothing to do, and no loop.
    let before = b.dom.doc.borrow().revision();
    b.refresh(&mut f).expect("refresh");
    assert_eq!(b.dom.doc.borrow().revision(), before);
}
