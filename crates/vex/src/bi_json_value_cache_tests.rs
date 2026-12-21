use super::parse;
use crate::interp_rt::Realm;
use crate::script::load;
use crate::value::Value;

fn parsed(rt: &mut Realm, text: &str) -> Vec<Value> {
    let source = rt.string(text);
    let a = Realm::obj(parse(rt, Value::UNDEFINED, &[source]).unwrap()).unwrap();
    (0..3).map(|i| a.get_element(i).unwrap()).collect()
}

#[test]
fn equal_short_values_share_one_cell() {
    let mut vm = load("").unwrap();
    let v = parsed(&mut vm.realm, r#"["string","string","object"]"#);
    assert_eq!(v[0].bits(), v[1].bits());
    assert_ne!(v[0].bits(), v[2].bits());
}

#[test]
fn a_collection_starts_a_new_cache() {
    // The first value stays live in a global, so its address cannot be reused. After a collection, the cache must not hand out a
    // cell from before it: a cell of that time may be dead or moved.
    let mut vm = crate::script::run(r#"var keep = JSON.parse('["one","two","three"]');"#).unwrap();
    let keep = Realm::obj(vm.global("keep")).unwrap().get_element(0).unwrap();
    assert_eq!(parsed(&mut vm.realm, r#"["one","two","three"]"#)[0].bits(), keep.bits());
    vm.realm.collect(&mut [], |_| {});
    let keep = Realm::obj(vm.global("keep")).unwrap().get_element(0).unwrap();
    assert_ne!(parsed(&mut vm.realm, r#"["one","two","three"]"#)[0].bits(), keep.bits());
}

#[test]
fn values_keep_their_units() {
    let mut vm = load("").unwrap();
    let rt = &mut vm.realm;
    let v = parsed(rt, r#"["\u00e9t\u00e9","\ud83d\ude00","été"]"#);
    assert_eq!(v[0].bits(), v[2].bits());
    let s = |rt: &mut Realm, v: Value| rt.to_str(v).map(|s| rt.flat(s).chars().unwrap().units().collect::<Vec<u16>>()).unwrap();
    assert_eq!(s(rt, v[0]), "été".encode_utf16().collect::<Vec<_>>());
    assert_eq!(s(rt, v[1]), "😀".encode_utf16().collect::<Vec<_>>());
}

#[test]
fn equal_long_values_share_one_cell() {
    let mut vm = load("").unwrap();
    let long = "x".repeat(3000);
    let v = parsed(&mut vm.realm, &format!(r#"["{long}","{long}","{long}y"]"#));
    assert_eq!(v[0].bits(), v[1].bits());
    assert_ne!(v[0].bits(), v[2].bits());
}
