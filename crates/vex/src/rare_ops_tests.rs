//! `typeof` of a global, regexp literals, private fields and rest parameters: the direct way of the loop and the full way give the same
//! answers.
use crate::script::run;

fn check(src: &str, want: &str) {
    let mut vm = run(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    assert_eq!(vm.global_text("r"), want, "{src}");
}

#[test]
fn typeof_of_a_global_follows_the_global() {
    check(
        "var r = '', x = 1; function t() { return typeof x + ',' + typeof nothere + ';' }
         for (var i = 0; i < 4; i++) r += t();
         x = 'a'; r += t(); x = function () {}; r += t(); x = null; r += t(); x = undefined; r += t();
         globalThis.nothere = 5; r += t(); r += t(); r += t(); delete globalThis.nothere; r += t();",
        "number,undefined;number,undefined;number,undefined;number,undefined;string,undefined;function,undefined;object,undefined;undefined,undefined;undefined,number;undefined,number;undefined,number;undefined,undefined;",
    );
    // A getter runs at each read, and an inherited name is found.
    check(
        "var r = '', n = 0; Object.defineProperty(globalThis, 'g', { get() { n++; return n % 2 ? 'a' : 1 }, configurable: true });
         Object.prototype.inh = true;
         for (var i = 0; i < 4; i++) r += typeof g + typeof inh + ' '; r += n;
         delete Object.prototype.inh; r += typeof inh;",
        "stringboolean numberboolean stringboolean numberboolean 4undefined",
    );
    // A lexical global, its dead zone, and one that hides a property.
    check(
        "var r = ''; function t() { try { return typeof lx } catch (e) { return e.name } }
         r += t() + t() + t(); let lx = 1; r += t() + t() + t(); lx = 'a'; r += t();",
        "ReferenceErrorReferenceErrorReferenceErrornumbernumbernumberstring",
    );
    check("var r = ''; for (var i = 0; i < 3; i++) r += typeof RegExp + typeof Map + typeof undefined + ' '", "functionfunctionundefined functionfunctionundefined functionfunctionundefined ");
}

#[test]
fn a_regexp_literal_is_a_new_object_each_time() {
    check(
        "var r = [], a = []; for (var i = 0; i < 4; i++) { var x = /a(b)?/gi; x.lastIndex = i; x['p' + i] = 1; a.push(x) }
         r.push(new Set(a).size, a.map(x => x.lastIndex), a.map(x => Object.keys(x)), a.map(x => x.flags + x.source));
         r = JSON.stringify(r)",
        r#"[4,[0,1,2,3],[["p0"],["p1"],["p2"],["p3"]],["gia(b)?","gia(b)?","gia(b)?","gia(b)?"]]"#,
    );
    // The same pattern with other flags, and flags in another order.
    check(
        "var r = ''; for (var i = 0; i < 3; i++) r += [/a/.test('A'), /a/i.test('A'), /a/ig.flags, /a/gi.flags, /^b/m.test('a\\nb'), /^b/.test('a\\nb'), /./s.test('\\n'), /\\u{61}/u.test('a'), /[a--a]/v.test('a'), /a/y.sticky, /a/d.hasIndices] + ' '",
        "false,true,gi,gi,true,false,true,true,false,true,true false,true,gi,gi,true,false,true,true,false,true,true false,true,gi,gi,true,false,true,true,false,true,true ",
    );
    // More literals than each table holds.
    check(
        "var r = 0, fs = []; for (var i = 0; i < 700; i++) fs.push(new Function('s', 'return /^k' + i + '$/.test(s)'));
         for (var k = 0; k < 3; k++) for (var i = 0; i < 700; i++) r += fs[i]('k' + i) + fs[i]('k' + (i + 1));",
        "2100",
    );
    check(
        "var r = ''; var old = RegExp.prototype.exec; function t() { return /b/.exec('abc') } r += t(); r += t();
         RegExp.prototype.exec = function () { return 'mine' }; r += t(); RegExp.prototype.exec = old; r += t();
         RegExp = function () { return 1 }; r += t()",
        "bbminebb",
    );
}

#[test]
fn literals_survive_a_collection() {
    let mut vm = run("function t() { return [/a+/g, /b+/.exec('abbc')[0], 'xaay'.replace(/a+/, '-')] } function go() { r = '' + t() + t() } var r; go()").unwrap();
    for _ in 0..3 {
        vm.collect_idle();
        let go = vm.global("go");
        vm.call(go, crate::value::Value::UNDEFINED, &[]).expect("call");
        assert_eq!(vm.global_text("r"), "/a+/g,bb,x-y/a+/g,bb,x-y");
    }
}

#[test]
fn private_fields_methods_and_accessors() {
    check(
        "class A { #x = 1; #y; #m() { return this.#x } get #g() { return this.#x * 10 } set #g(v) { this.#x = v } get #ro() { return 1 }
           step() { this.#x++; this.#y = this.#x; this.#g = this.#g; return [this.#x, this.#y, this.#m(), this.#g] }
           bad(k) { try { k == 0 ? this.#m = 1 : k == 1 ? this.#ro = 1 : k == 2 ? ({}).#x : k == 3 ? (1).#x : k == 4 ? ({}).#x = 1 : (null).#x = 1; return 'no' } catch (e) { return e.name } }
           static has(o) { return #x in o } }
         var a = new A, b = new A, r = []; for (var i = 0; i < 3; i++) r.push(a.step(), b.bad(i), b.bad(i + 3), A.has(a), A.has({}));
         Object.freeze(b); r.push(b.step()); r = JSON.stringify(r)",
        r#"[[20,2,20,200],"TypeError","TypeError",true,false,[210,21,210,2100],"TypeError","TypeError",true,false,[2110,211,2110,21100],"TypeError","TypeError",true,false,[20,2,20,200]]"#,
    );
    // `freeze` does not lock private fields.
    check(
        "class A { #n = 0; p = 1; constructor() { Object.freeze(this) } up() { return ++this.#n } } var a = new A, r = ''; for (var i = 0; i < 3; i++) r += a.up();
         r += Object.isFrozen(a) + Object.isSealed(a); var d = Object.freeze(new Date(5)); d.setTime(7); r += d.getTime() + Object.isFrozen(d)",
        "12328",
    );
    // Two classes from one text do not share their names.
    check(
        "function mk() { return class { #v = 7; static read(o) { return o.#v } } } var A = mk(), B = mk(), r = '';
         for (var i = 0; i < 3; i++) { r += A.read(new A) + B.read(new B); try { A.read(new B) } catch (e) { r += e.name } }",
        "14TypeError14TypeError14TypeError",
    );
    // More private names than a scan looks at.
    check(
        "class A { #a = 1; #b = 2; #c = 3; #d = 4; #e = 5; #f = 6; #g = 7; #h = 8; #i = 9; #j = 10;
           sum() { this.#j++; return this.#a + this.#b + this.#c + this.#d + this.#e + this.#f + this.#g + this.#h + this.#i + this.#j } }
         var a = new A, r = ''; for (var i = 0; i < 4; i++) r += a.sum() + ' '",
        "56 57 58 59 ",
    );
}

#[test]
fn rest_parameters() {
    check(
        "function f(...a) { a.push(9); return a } function g(x, y, ...a) { return [x, y, a, a.length] } var h = (...a) => a.length;
         var r = []; for (var i = 0; i < 3; i++) r.push(f(), f(1), f(1, 2, 3), g(), g(1), g(1, 2), g(1, 2, 3), g(1, 2, 3, 4), h(), h(1, 2), f.length, g.length);
         r = JSON.stringify(r.slice(24))",
        "[[9],[1,9],[1,2,3,9],[null,null,[],0],[1,null,[],0],[1,2,[],0],[1,2,[3],1],[1,2,[3,4],2],0,2,0,2]",
    );
    // With `arguments`, a pattern, a default before it, and a captured one.
    check(
        "function f(a, ...b) { b[0] = 5; return [arguments.length, arguments[1], b, Array.isArray(b), Array.isArray(arguments)] }
         function g(...[x, y = 3]) { return [x, y] } function h(a = 1, ...b) { return () => [a, b] }
         function k(...b) { return eval('arguments.length + b.length') }
         var r = []; for (var i = 0; i < 3; i++) r = [f(1, 2, 3), g(1), g(1, 2, 3), h()(), h(undefined, 2)(), k(1, 2), f.apply(null, [1, 2]), new f(1), f(...[1, 2, 3])];
         r = JSON.stringify(r)",
        "[[3,2,[5,3],true,false],[1,3],[1,2],[1,[]],[1,[2]],4,[2,2,[5],true,false],[1,null,[5],true,false],[3,2,[5,3],true,false]]",
    );
    // Generators, async functions, constructors of classes, and the default constructor of a derived class.
    check(
        "function* g(...a) { yield a; yield* a } class A { constructor(...a) { this.a = a } } class B extends A {} class C extends B { constructor(x, ...r) { super(...r, x) } }
         var r = []; for (var i = 0; i < 3; i++) r = [[...g(1, 2)], new B(1, 2).a, new C(1, 2, 3).a, new B().a, Array.from([1, 2], (...a) => a.length)];
         r = JSON.stringify(r)",
        "[[[1,2],1,2],[1,2],[2,3,1],[],[2,2]]",
    );
    // Each call has its own array, also when the function calls itself.
    check("function f(n, ...a) { if (n) f(n - 1, n, n); return a.length + ':' + a + ' ' } var r = ''; for (var i = 0; i < 3; i++) r += f(3, i) + f(2)", "1:0 0: 1:1 0: 1:2 0: ");
}
