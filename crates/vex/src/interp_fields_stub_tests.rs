//! The fields of a class run on top of the frame of its constructor. The constructor is compiled at its first call, so a field that makes an
//! object of the same class compiles it while the outer frame waits.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let mut vm = load_with("var r = [];", &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn a_field_that_makes_its_own_class() {
    check("let n = 0, out = 'seen'; class E { inner = n++ < 3 ? new E(n) : null; constructor(a, b, c) { let p = [a, b, c, out, [1, 2, 3].map(x => x + n)]; this.a = a; this.s = p.length + out; } } let e = new E(9); for (; e; e = e.inner) r.push(e.a + e.s)", "95seen|15seen|25seen|35seen");
    check("let n = 0; class E { inner = n++ ? null : Reflect.construct(E, [1]); constructor(a) { this.a = [a, a + 1, a + 2].join('-'); } } let e = new E(5); r.push(e.a, e.inner.a)", "5-6-7|1-2-3");
}

#[test]
fn derived_classes_and_errors() {
    check("let n = 0; class B { b = n++ ? 0 : new D(1); constructor(x) { let u = [x, x, x]; this.bx = u.length + x; } } class D extends B { d = n++ > 9 ? 0 : 'd' + n; constructor(x) { super(x + 1); let w = [x, this.bx, x]; this.dx = w.join(); } } let d = new D(5); r.push(d.bx, d.d, d.dx, d.b.bx, d.b.d, d.b.dx)", "9|d4|5,9,5|5|d3|1,5,1");
    check("let n = 0; class E { inner = (() => { if (n++) throw new RangeError('x'); try { new E } catch (e) { return e.name } })(); constructor(a) { let p = [a, a, a]; this.a = p.length } } let e = new E; r.push(e.inner, e.a); n = 0; class F { q = n++ ? 1 : (new F, (() => { throw new TypeError })()); constructor() { this.z = [1, 2, 3, 4].length } } try { new F } catch (e) { r.push(e.name) } r.push(new F().z)", "RangeError|3|TypeError|4");
}
