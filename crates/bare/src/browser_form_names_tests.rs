//! Named access on a form (`form.captcha`): HTML Standard "The form element", supported property names (OFS-134). Expectations are
//! written by hand from the standard.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn page(body: &str) -> Browser {
    let doc = tree::parse(&format!("<!doctype html><html><body>{body}</body></html>"));
    Browser::new(doc, BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

const FORM: &str = r#"<form id=f><input name=captcha disabled><input id=mail name=email><input type=image name=img><select name=s></select></form><input form=f name=outside><input name=stray>"#;

#[test]
fn a_form_gives_its_controls_by_name_and_id() {
    big(|| {
        let mut b = page(FORM);
        let f = "var f = document.getElementById('f');";
        assert_eq!(js(&mut b, &format!("{f} [f.captcha.disabled, f.email.id, f.mail.name, f.s.tagName, f.outside.name].join()")), "true,mail,email,SELECT,outside");
        // An image button, a control of no form and an unknown name are not names of the form.
        assert_eq!(js(&mut b, &format!("{f} [typeof f.img, typeof f.stray, typeof f.nope, 'captcha' in f, 'nope' in f].join()")), "undefined,undefined,undefined,true,false");
        // The DOM API wins over a control name, and the prototype is still in the chain.
        assert_eq!(js(&mut b, &format!("{f} [typeof f.submit, f instanceof HTMLFormElement].join()")), "function,true");
    })
}

#[test]
fn the_names_follow_the_tree() {
    big(|| {
        let mut b = page(FORM);
        let f = "var f = document.getElementById('f');";
        assert_eq!(js(&mut b, &format!("{f} var i = document.createElement('input'); i.name = 'late'; f.appendChild(i); f.late === i")), "true");
        assert_eq!(js(&mut b, &format!("{f} f.captcha.remove(); typeof f.captcha")), "undefined");
        assert_eq!(js(&mut b, &format!("{f} var g = document.createElement('form'); g.innerHTML = '<input name=q>'; g.q.name")), "q");
    })
}

#[test]
fn a_dead_form_leaves_no_entry() {
    big(|| {
        let mut b = page(FORM);
        assert_eq!(js(&mut b, "var keep = document.createElement('form'); keep.innerHTML = '<input name=k>'; for (var i = 0; i < 50; i++) { var g = document.createElement('form'); g.innerHTML = '<input name=q>'; g.q; } g = null; 1"), "1");
        b.collect(&[]).expect("collect");
        assert_eq!(js(&mut b, "[keep.k.name, document.getElementById('f').captcha.name].join()"), "k,captcha");
        assert!(b.dom.form_names.count() <= 3, "{}", b.dom.form_names.count());
    })
}
