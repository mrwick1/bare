//! A miss on an ordinary object does not ask the host when no object of its chain is marked `set_lazy` (`api_host.rs`), however many
//! names miss. An object that inherits a marked prototype still asks once for each name.
use super::*;
use bare_js_api::{Args, Attrs, Error, Host, Local, Scope, enter};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Default)]
struct Counting {
    asks: Cell<u32>,
}

impl Host<Realm> for Counting {
    fn call<'s>(&self, s: &mut Scope<'s, Realm>, _: u32, _: Local<'s>, _: Args<'s>, _: bool) -> Result<Local<'s>, Error<'s>> {
        Ok(s.undefined())
    }

    fn lazy_member<'s>(&self, s: &mut Scope<'s, Realm>, object: Local<'s>, what: Lazy<'_>) -> Result<(), Error<'s>> {
        self.asks.set(self.asks.get() + 1);
        if let Lazy::Name("late") = what {
            let v = s.number(7.0);
            s.define_str(object, "late", v, Attrs::ALL)?;
        }
        Ok(())
    }
}

/// A realm with a host, an object `et` marked without its chain, `inst` that inherits it, and nothing else marked.
fn setup() -> (Realm, Rc<Counting>) {
    let mut r = crate::script::load("").unwrap().realm;
    let h = Rc::new(Counting::default());
    r.set_host(h.clone());
    enter(&mut r, |s| {
        let et = s.new_object().unwrap();
        s.set_lazy(et, false).unwrap();
        let inst = s.new_object().unwrap();
        s.set_prototype_of(inst, Some(et)).unwrap();
        let g = s.global();
        s.set_str(g, "et", et).unwrap();
        s.set_str(g, "inst", inst).unwrap();
    });
    (r, h)
}

fn js(r: &mut Realm, src: &str) -> String {
    r.run_text(&format!("var __r = ({src});")).expect("the script runs");
    let g = r.global.value();
    let k = r.intern("__r");
    let v = r.get_prop(g, Key::Name(k)).unwrap();
    let s = r.to_str(v).unwrap();
    r.text(s)
}

#[test]
fn a_chain_without_a_marked_object_never_asks() {
    let (mut r, h) = setup();
    assert!(!r.object_proto.has_flag(F_LAZYM));
    let n = js(
        &mut r,
        "(function () { var o = {}, a = [], z = Object.create(null), f = function () {}, c = 0, k;
          for (var i = 0; i < 2000; i++) { k = 'k' + i; if (o[k] || (k in o) || z[k] || a[i] || f[k] || o.zz || a.zz) c++; o[k] = i; z[k] = i; a[i] = i }
          var [x, y] = a; Array.from({ length: 3 }, function (_, i) { return i }); a.push(1); JSON.stringify({ a: 1 }); ({}).hasOwnProperty('q');
          for (var p in o) c++;
          return c })()",
    );
    assert_eq!(n, "2000");
    assert_eq!(h.asks.get(), 0);
}

#[test]
fn an_object_below_a_marked_one_asks_once_for_each_name() {
    let (mut r, h) = setup();
    assert_eq!(js(&mut r, "String(inst.nope) + String(inst.nope) + ('nope' in inst) + String(inst.other)"), "undefinedundefinedfalseundefined");
    assert_eq!(h.asks.get(), 2);
    assert_eq!(js(&mut r, "inst.late + et.late"), "14");
    assert_eq!(h.asks.get(), 3, "the name was made on `et`, which is the first marked object that the walk reached");
}

#[test]
fn a_late_change_of_object_prototype_is_seen_by_a_chain_with_a_marked_object() {
    let (mut r, h) = setup();
    assert_eq!(js(&mut r, "String(inst.foo) + String({}.foo)"), "undefinedundefined");
    assert_eq!(js(&mut r, "(Object.prototype.foo = 'F', inst.foo + {}.foo + [].foo)"), "FFF");
    assert_eq!(js(&mut r, "(delete Object.prototype.foo, String(inst.foo) + String({}.foo))"), "undefinedundefined");
    assert_eq!(h.asks.get(), 3, "inst.foo asked once before the change; the name stays asked");
}
