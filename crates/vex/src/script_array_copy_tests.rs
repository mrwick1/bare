//! `slice`, `concat`, `indexOf`, `lastIndexOf` and `includes` on dense arrays give the results of the element-by-element steps.
use super::tests::check;

const D: &str = "function d(a){var s=[];for(var i=0;i<a.length;i++)s.push(i in a?(typeof a[i]=='string'?'\"'+a[i]+'\"':String(a[i])):'_');return a.length+':'+s.join();}";

fn run(cases: &[(&str, &str)]) {
    let v: Vec<(String, &str, &str)> = cases.iter().map(|(s, w)| (format!("{D}{s}"), "r", *w)).collect();
    check(&v.iter().map(|(s, n, w)| (s.as_str(), *n, *w)).collect::<Vec<_>>());
}

#[test]
fn slice_copies_values_ranges_and_holes() {
    run(&[
        ("var r = d([1,2,3].slice());", "3:1,2,3"),
        ("var r = d([1,2,3,4,5].slice(1,3));", "2:2,3"),
        ("var r = d([1,2,3,4,5].slice(-2));", "2:4,5"),
        ("var r = d([1,2,3,4,5].slice(3,1));", "0:"),
        ("var r = d([1,2,3].slice(NaN, Infinity));", "3:1,2,3"),
        ("var r = d([].slice());", "0:"),
        ("var r = d([1,,3].slice());", "3:1,_,3"),
        ("var r = d([1,,3].slice(2));", "1:3"),
        ("Array.prototype[1] = 'p'; var x = [1,,3].slice(); delete Array.prototype[1]; var r = d(x);", "3:1,\"p\",3"),
        ("Array.prototype[1] = 'p'; var x = [1,,3].slice(); delete Array.prototype[1]; var r = (x.hasOwnProperty(1));", "true"),
        ("var a = new Array(5); a[1] = 1; var r = d(a.slice());", "5:_,1,_,_,_"),
        ("var a = [1,2,3]; a.length = 6; var r = d(a.slice());", "6:1,2,3,_,_,_"),
        ("var a = [1,2,3]; var b = a.slice(); b[0] = 9; b.push(4); var r = d(a) + ' ' + d(b);", "3:1,2,3 4:9,2,3,4"),
        ("var a = [1,2,3]; var b = a.slice(); a[1] = 7; var r = d(a) + ' ' + d(b);", "3:1,7,3 3:1,2,3"),
        ("var a = Object.freeze([1,2,3]); var b = a.slice(); b[0] = 9; var r = d(b) + Object.isFrozen(b);", "3:9,2,3false"),
        ("var a = [1,2,3]; a.x = 1; var b = a.slice(); var r = ('x' in b) + d(b);", "false3:1,2,3"),
        ("var a = []; a[1500] = 1; a[3] = 2; var b = a.slice(2, 5); var r = d(b);", "3:_,2,_"),
        ("var a = []; a[1500] = 1; var b = a.slice(1499); var r = d(b);", "2:_,1"),
        ("var r = d(Array.prototype.slice.call({0:'a',1:'b',length:2}));", "2:\"a\",\"b\""),
        ("var r = d(Array.prototype.slice.call('abc'));", "3:\"a\",\"b\",\"c\""),
        ("function f(){ return Array.prototype.slice.call(arguments, 1); } var r = d(f(1,2,3));", "2:2,3"),
        ("var p = new Proxy([1,2,3], {}); var r = d(Array.prototype.slice.call(p));", "3:1,2,3"),
        ("var log=[]; var p = new Proxy([1,2], {has(t,k){log.push('h'+String(k));return k in t;}, get(t,k){log.push('g'+String(k));return t[k];}}); Array.prototype.slice.call(p); var r = log.join();", "glength,gconstructor,h0,g0,h1,g1"),
    ]);
}

#[test]
fn slice_checks_the_array_after_arguments_and_species_run() {
    run(&[
        ("var a = [1,2,3,4]; var r = d(a.slice({valueOf(){ a.length = 2; return 0; }}));", "4:1,2,_,_"),
        ("var a = [1,2,3,4]; var r = d(a.slice(0, {valueOf(){ a.length = 1; return 3; }}));", "3:1,_,_"),
        ("var a = [1,2,3,4]; var r = d(a.slice(0, {valueOf(){ a[1] = 'x'; delete a[2]; return 4; }}));", "4:1,\"x\",_,4"),
        ("var a = [1,2,3]; a.constructor = {[Symbol.species]: function(n){ a.length = 0; return [9,9,9,9,9,9]; }}; var r = d(a.slice());", "3:9,9,9"),
        ("var a = [1,2,3]; a.constructor = {[Symbol.species]: function(n){ a[1] = 'z'; return {}; }}; var b = a.slice(); var r = d(Array.from(Object.assign([], b)));", "3:1,\"z\",3"),
        ("class A extends Array {} var a = A.from([1,2,3]); var b = a.slice(1); var r = (b instanceof A) + d(b);", "true2:2,3"),
        ("var a = [1,2,3]; a.constructor = undefined; var r = d(a.slice());", "3:1,2,3"),
        ("var a = [1,2,3]; a.constructor = null; var t; try { a.slice(); } catch (e) { t = e.name; } var r = t;", "TypeError"),
        ("var a = [1,2,3]; a.constructor = 5; var t; try { a.slice(); } catch (e) { t = e.name; } var r = t;", "TypeError"),
        ("var a = [1,2,3]; var saved; a.constructor = {[Symbol.species]: function(n){ saved = [7,8,9,10]; return saved; }}; var b = a.slice(1); var r = (b === saved) + d(b);", "true2:2,3"),
        ("var a = [1,2,3]; a.constructor = {[Symbol.species]: function(n){ return a; }}; var b = a.slice(1); var r = (b === a) + d(b);", "true2:2,3"),
        ("var a = [1,2,3]; a.constructor = {[Symbol.species]: function(n){ return Object.freeze([]); }}; var t; try { a.slice(); } catch (e) { t = e.name; } var r = t;", "TypeError"),
        ("var a = [1,2,3]; var o = {}; a.constructor = {[Symbol.species]: function(n){ return o; }}; var b = a.slice(); var r = (b === o) + o.length + d(Array.from(o));", "43:1,2,3"),
    ]);
}

#[test]
fn concat_copies_arrays_and_values() {
    run(&[
        ("var r = d([1,2].concat([3,4],[5]));", "5:1,2,3,4,5"),
        ("var r = d([1,2].concat(3,[4],'s'));", "5:1,2,3,4,\"s\""),
        ("var r = d([].concat());", "0:"),
        ("var r = d([1].concat([]));", "1:1"),
        ("var r = d([1,,3].concat([,5]));", "5:1,_,3,_,5"),
        ("Array.prototype[1] = 'p'; var x = [1,,3].concat([4]); delete Array.prototype[1]; var r = d(x);", "4:1,\"p\",3,4"),
        ("Array.prototype[3] = 'q'; var x = [1].concat([,5]); delete Array.prototype[3]; var r = d(x);", "3:1,_,5"),
        ("var a = [1,2]; var b = a.concat(a, a); b[0] = 9; var r = d(a) + ' ' + d(b);", "2:1,2 6:9,2,1,2,1,2"),
        ("var a = [1,2]; var b = [3]; var c = a.concat(b); b[0] = 0; c.push(5); var r = d(a) + d(b) + d(c);", "2:1,21:04:1,2,3,5"),
        ("var r = d([1].concat({0:'a', length:1}));", "2:1,[object Object]"),
        ("var o = {0:'a', length:1, [Symbol.isConcatSpreadable]: true}; var r = d([1].concat(o));", "2:1,\"a\""),
        ("var a = [3,4]; a[Symbol.isConcatSpreadable] = false; var r = d([1].concat(a));", "2:1,3,4"),
        ("var r = d([1].concat(new Proxy([2,3], {})));", "3:1,2,3"),
        ("Array.prototype[Symbol.isConcatSpreadable] = false; var x = [1].concat([2]); delete Array.prototype[Symbol.isConcatSpreadable]; var r = x.length;", "2"),
        ("var a = [1,2], b = [3]; Object.defineProperty(b, Symbol.isConcatSpreadable, {get(){ a.length = 0; b.push(4); }}); var r = d(a.concat(b));", "4:1,2,3,4"),
        ("var a = []; a[1500] = 1; var b = [0].concat(a); var r = d(b.slice(1499));", "3:_,_,1"),
        ("var a = [1,2,3]; a.length = 5; var r = d(a.concat([9]));", "6:1,2,3,_,_,9"),
        ("var a = Object.freeze([1,2]); var b = a.concat([3]); b[0] = 7; var r = d(b);", "3:7,2,3"),
        ("var r = d(Array.prototype.concat.call(1, [2]));", "2:1,2"),
        ("function f(){ return Array.prototype.concat.call(arguments, [9]); } var r = d(f(1,2));", "2:[object Arguments],9"),
        ("class A extends Array {} var a = A.from([1,2]); var b = a.concat([3]); var r = (b instanceof A) + d(b);", "true3:1,2,3"),
        ("var a = [1,2]; a.constructor = {[Symbol.species]: function(n){ var x = [5,6,7,8]; return x; }}; var r = d(a.concat([3]));", "3:1,2,3"),
        ("var a = [1,2,3]; a.constructor = {[Symbol.species]: function(n){ return a; }}; var r = d(a.concat([7], a));", "8:1,2,3,7,1,2,3,7"),
        ("var a = [1,2], b = [5,6]; a.constructor = {[Symbol.species]: function(n){ return b; }}; var r = d(a.concat(b, 9));", "5:1,2,1,2,9"),
        ("var a = [1,2]; a.constructor = {[Symbol.species]: function(n){ a.length = 0; return {}; }}; var b = a.concat([3]); var r = b.length + ':' + b[0] + b[1];", "1:3undefined"),
    ]);
}

#[test]
fn search_follows_the_equality_rules() {
    run(&[
        ("var r = [1,2,3].indexOf(2) + ',' + [1,2,3].indexOf(4) + ',' + [1,2,3].includes(3) + ',' + [1,2,3].includes(0);", "1,-1,true,false"),
        ("var r = [NaN].indexOf(NaN) + ',' + [NaN].includes(NaN) + ',' + [NaN].lastIndexOf(NaN);", "-1,true,-1"),
        ("var r = [-0].indexOf(0) + ',' + [0].indexOf(-0) + ',' + [-0].includes(0) + ',' + [0].includes(-0);", "0,0,true,true"),
        ("var r = [1, 2.5, 3].indexOf(2.5) + ',' + [1.0, 2, 3].indexOf(2.0) + ',' + [1, 2, 3].indexOf(3.0) + ',' + [0.5, 1, 2].indexOf(1);", "1,1,2,1"),
        ("var r = [1, 2, 3].indexOf('2') + ',' + ['1'].includes(1) + ',' + [1n].includes(1) + ',' + [1].indexOf(1n);", "-1,false,false,-1"),
        ("var r = ['a','b','c'].indexOf('c') + ',' + ['a','b'].includes('b') + ',' + ['a'].indexOf('b');", "2,true,-1"),
        ("var s = 'x'.repeat(3); var t = 'xx' + 'x'; var r = [s, 'y'].indexOf(t) + ',' + [s].includes(t);", "0,true"),
        ("var r = ['ab','cd','\\u20ac\\u20ac'].indexOf('cd') + ',' + ['ab','cd'].includes('ce') + ',' + ['\\u20ac\\u20ac','x'].indexOf('\\u20ac\\u20ac') + ',' + ['\\u20ac\\u20ad'].includes('\\u20ac\\u20ac');", "1,false,0,false"),
        ("var t = 'ab'; for (var i = 0; i < 8; i++) t = t + t; var u = 'ab'.repeat(256); var r = [1, t, 2].indexOf(u) + ',' + [t].includes(u) + ',' + [t].includes(u + 'c');", "1,true,false"),
        ("var r = [1n, 2n, 3n].indexOf(2n) + ',' + [1n, 2n].includes(3n) + ',' + [2n ** 70n].includes(2n ** 70n);", "1,false,true"),
        ("var o = {}, p = {}; var r = [p, o].indexOf(o) + ',' + [p].includes(o) + ',' + [o].includes(o);", "1,false,true"),
        ("var r = [null, undefined, true, false].indexOf(undefined) + ',' + [null].includes(undefined) + ',' + [true].indexOf(true) + ',' + [false, true].indexOf(true);", "1,false,0,1"),
        ("var r = [Symbol.iterator].includes(Symbol.iterator) + ',' + [Symbol('a')].includes(Symbol('a'));", "true,false"),
        ("var r = [1,2,3,1].indexOf(1, 1) + ',' + [1,2,3,1].indexOf(1, -1) + ',' + [1,2,3].indexOf(1, -10) + ',' + [1,2,3].indexOf(3, 3) + ',' + [1,2,3].indexOf(1, Infinity);", "3,3,0,-1,-1"),
        ("var r = [1,2,3,1].includes(1, 1) + ',' + [1,2,3].includes(1, 1) + ',' + [1,2,3].includes(3, -1) + ',' + [1,2,3].includes(1, -Infinity);", "true,false,true,true"),
        ("var r = [1,2,1].lastIndexOf(1) + ',' + [1,2,1].lastIndexOf(1, -2) + ',' + [1,2,1].lastIndexOf(1, 0) + ',' + [1,2,1].lastIndexOf(3);", "2,0,0,-1"),
        ("var r = [].indexOf(1) + ',' + [].includes(undefined);", "-1,false"),
    ]);
}

#[test]
fn search_reads_holes_through_the_prototype() {
    run(&[
        ("var r = [,1].indexOf(undefined) + ',' + [,1].includes(undefined) + ',' + [,1].lastIndexOf(undefined);", "-1,true,-1"),
        ("var r = [1,,3].indexOf(3) + ',' + [1,,3].includes(3) + ',' + [1,,3].lastIndexOf(1);", "2,true,0"),
        ("Array.prototype[1] = 'p'; var r = [1,,3].indexOf('p') + ',' + [1,,3].includes('p') + ',' + [1,,3].lastIndexOf('p') + ',' + [1,,3].includes(undefined); delete Array.prototype[1];", "1,true,1,false"),
        ("Array.prototype[2] = 7; var a = [1,2]; a.length = 4; var r = a.indexOf(7) + ',' + a.includes(7) + ',' + a.includes(undefined); delete Array.prototype[2];", "2,true,true"),
        ("var a = new Array(5); var r = a.indexOf(undefined) + ',' + a.includes(undefined);", "-1,true"),
        ("var a = [1,2,3]; var r = a.indexOf(3, {valueOf(){ a.length = 1; return 0; }}) + ',' + a.includes(3, {valueOf(){ a.length = 1; return 0; }});", "-1,false"),
        ("var a = [1,2,3]; var r = a.includes(undefined, {valueOf(){ a.length = 5; return 0; }});", "false"),
        ("var a = [1,2,3]; var r = a.indexOf(3, {valueOf(){ a[2] = 'x'; a[0] = 3; return 0; }});", "0"),
        ("var a = []; a[1500] = 5; a[2] = 4; var r = a.indexOf(5) + ',' + a.includes(4) + ',' + a.includes(undefined) + ',' + a.lastIndexOf(4);", "1500,true,true,2"),
        ("var p = new Proxy([1,2,3], {}); var r = Array.prototype.indexOf.call(p, 3) + ',' + Array.prototype.includes.call(p, 2);", "2,true"),
        ("var r = Array.prototype.indexOf.call({0:'a',1:'b',length:2}, 'b') + ',' + Array.prototype.includes.call({length:2}, undefined);", "1,true"),
        ("function f(){ return Array.prototype.indexOf.call(arguments, 3) + ',' + Array.prototype.includes.call(arguments, 1); } var r = f(1,2,3);", "2,true"),
        ("var a = Object.freeze([1,NaN,3]); var r = a.indexOf(3) + ',' + a.includes(NaN);", "2,true"),
    ]);
}

#[test]
fn copies_survive_collection_and_are_independent() {
    run(&[
        ("var a = []; for (var i = 0; i < 300; i++) a.push({i: i, s: 'v' + i}); var b = a.slice(); var c = a.concat(b); a = null; var junk = []; for (var i = 0; i < 2000; i++) junk.push([i, 's' + i]); var r = b[299].s + c[599].s + c.length + b.indexOf(b[150]) + c.lastIndexOf(b[0]);", "v299v299600150300"),
        ("var a = [1.5, 'x', {}, 2n, null]; var b = a.slice(1); var c = [].concat(a, a); var r = b.length + ',' + c.length + ',' + c[7] + ',' + typeof b[2];", "4,10,[object Object],bigint"),
    ]);
}
