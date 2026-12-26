//! `shift`, `unshift` and `splice` on a dense array move the tail as one block. Each case gives the result of the generic path.
use super::tests::check;

/// `d(a)`: the length, then each element, with `-` for a hole.
const D: &str = "function d(a){var s=[];for(var i=0;i<a.length;i++)s.push(i in a?String(a[i]):'-');return a.length+':'+s.join(',')} ";

fn run(src: &str, expect: &str) {
    check(&[(&format!("{D}var r; try {{ {src} }} catch (e) {{ r = 'THROW ' + e.message; }}"), "r", expect)]);
}

#[test]
fn shift_moves_values_and_holes() {
    run("var a=[1,2,3]; r=a.shift()+'|'+d(a);", "1|2:2,3");
    run("var a=[1,,3,,5]; r=a.shift()+'|'+d(a);", "1|4:-,3,-,5");
    run("var a=[,1,2]; r=a.shift()+'|'+d(a);", "undefined|2:1,2");
    run("var a=[]; r=a.shift()+'|'+d(a);", "undefined|0:");
    run("var a=[7]; r=a.shift()+'|'+d(a)+'|'+(0 in a);", "7|0:|false");
    run("var a=new Array(10); a[0]=1; a[2]=3; r=a.shift()+'|'+d(a);", "1|9:-,3,-,-,-,-,-,-,-");
    run("var a=new Array(1000000); a[0]=5; r=a.shift()+'|'+a.length+'|'+(0 in a);", "5|999999|false");
    run("var a=[1,2,3,4,5,6,7,8,9]; a.length=3; r=a.shift()+'|'+d(a)+'|'+(3 in a)+(2 in a);", "1|2:2,3|falsefalse");
    run("var a=[]; for(var i=0;i<100;i++)a.push(i); var s=0; while(a.length)s+=a.shift(); r=s+'|'+a.length;", "4950|0");
    run("var a=[{}, 2]; a.shift(); a.push(9); r=d(a);", "2:2,9");
}

#[test]
fn shift_other_receivers_keep_the_generic_path() {
    run("var a=Object.freeze([1,2]); try{a.shift()}catch(e){r=e.name+d(a)}", "TypeError2:1,2");
    run("var a=Object.seal([1,2]); try{a.shift()}catch(e){r=e.name+'|'+d(a)}", "TypeError|2:2,2");
    run("var a=[1,2]; Object.preventExtensions(a); r=a.shift()+'|'+d(a);", "1|1:2");
    run("var a=[1,2]; Object.defineProperty(a,'length',{writable:false}); try{a.shift()}catch(e){r=e.name+'|'+d(a)}", "TypeError|2:2,-");
    run("var a=[1,2]; Object.defineProperty(a,'1',{get(){return 9}}); r=a.shift()+'|'+d(a);", "1|1:9");
    run("var a=[1,2,3]; a[5000]=7; r=a.shift()+'|'+a.length+'|'+a[4999]+'|'+a[1];", "1|5000|7|3");
    run("var o={length:3,0:'a',1:'b',2:'c'}; r=Array.prototype.shift.call(o)+'|'+o.length+'|'+o[0]+o[1]+(2 in o);", "a|2|bcfalse");
    run("function f(){return Array.prototype.shift.call(arguments)+'|'+arguments.length+'|'+arguments[0]} r=f(1,2,3);", "1|2|2");
    run("var p=new Proxy([1,2,3],{}); r=p.shift()+'|'+p.length+'|'+p[0];", "1|2|2");
    run("Array.prototype[1]='P'; var a=[1,,3]; r=a.shift()+'|'+d(a); delete Array.prototype[1];", "1|2:P,3");
    run("Array.prototype[0]='P'; var a=[,1]; r=a.shift()+'|'+d(a); delete Array.prototype[0];", "P|1:1");
    run("var a=[1,2,3]; Object.setPrototypeOf(a,{shift:0}); r=Array.prototype.shift.call(a)+'|'+d(a);", "1|2:2,3");
}

#[test]
fn unshift_moves_values_and_grows() {
    run("var a=[3,4]; r=a.unshift(1,2)+'|'+d(a);", "4|4:1,2,3,4");
    run("var a=[1,,3]; r=a.unshift(0)+'|'+d(a);", "4|4:0,1,-,3");
    run("var a=[]; r=a.unshift(5)+'|'+d(a);", "1|1:5");
    run("var a=[1]; r=a.unshift()+'|'+d(a);", "1|1:1");
    run("var a=new Array(5); a[1]=1; r=a.unshift(9,8)+'|'+d(a);", "7|7:9,8,-,1,-,-,-");
    run("var a=new Array(1000000); a[0]=1; r=a.unshift(9)+'|'+a.length+'|'+a[0]+a[1]+(2 in a);", "1000001|1000001|91false");
    run("var a=[]; for(var i=0;i<100;i++)a.unshift(i); r=a.length+'|'+a[0]+'|'+a[99]+'|'+a[50];", "100|99|0|49");
    run("var a=[1,2]; r=a.unshift(a)+'|'+(a[0]===a)+a[1]+a[2];", "3|true12");
    run("var a=Object.freeze([1]); try{a.unshift(0)}catch(e){r=e.name+'|'+d(a)}", "TypeError|1:1");
    run("var a=[1]; Object.preventExtensions(a); try{a.unshift(0)}catch(e){r=e.name+'|'+d(a)}", "TypeError|1:1");
    run("var a=[1]; Object.defineProperty(a,'length',{writable:false}); try{a.unshift(0)}catch(e){r=e.name+'|'+a.length}", "TypeError|1");
    run("var o={length:2,0:'a',1:'b'}; r=Array.prototype.unshift.call(o,'z')+'|'+o.length+o[0]+o[1]+o[2];", "3|3zab");
    run("function f(){Array.prototype.unshift.call(arguments,0); return arguments.length+'|'+arguments[0]+arguments[1]} r=f(1);", "2|01");
}

#[test]
fn splice_moves_values_and_holes() {
    run("var a=[1,2,3,4,5]; var x=a.splice(1,2); r=d(x)+'|'+d(a);", "2:2,3|3:1,4,5");
    run("var a=[1,2,3,4,5]; var x=a.splice(1,2,'a','b','c'); r=d(x)+'|'+d(a);", "2:2,3|6:1,a,b,c,4,5");
    run("var a=[1,2,3]; var x=a.splice(1,1,'a'); r=d(x)+'|'+d(a);", "1:2|3:1,a,3");
    run("var a=[1,2,3]; var x=a.splice(1,0,'a','b'); r=d(x)+'|'+d(a);", "0:|5:1,a,b,2,3");
    run("var a=[1,2,3]; var x=a.splice(); r=d(x)+'|'+d(a);", "0:|3:1,2,3");
    run("var a=[1,2,3]; var x=a.splice(1); r=d(x)+'|'+d(a)+'|'+(1 in a);", "2:2,3|1:1|false");
    run("var a=[1,2,3]; var x=a.splice(-1,1); r=d(x)+'|'+d(a);", "1:3|2:1,2");
    run("var a=[1,,3,,5]; var x=a.splice(1,2); r=d(x)+'|'+d(a);", "2:-,3|3:1,-,5");
    run("var a=[1,,3,,5]; var x=a.splice(0,0,9); r=d(x)+'|'+d(a);", "0:|6:9,1,-,3,-,5");
    run("var a=[1,2,3]; var x=a.splice(3,0,4,5); r=d(x)+'|'+d(a);", "0:|5:1,2,3,4,5");
    run("var a=[1,2,3]; var x=a.splice(0,99); r=d(x)+'|'+d(a);", "3:1,2,3|0:");
    run("var a=[]; var x=a.splice(0,0,1); r=d(x)+'|'+d(a);", "0:|1:1");
    run("var a=new Array(10); a[1]=1; a[8]=8; var x=a.splice(2,3,'q'); r=d(x)+'|'+d(a);", "3:-,-,-|8:-,1,q,-,-,-,8,-");
    run("var a=new Array(10); a[1]=1; var x=a.splice(6,2,'q','w','e'); r=d(x)+'|'+d(a);", "2:-,-|11:-,1,-,-,-,-,q,w,e,-,-");
    run("var a=new Array(1000000); a[0]=1; var x=a.splice(0,1,7,8); r=x.length+'|'+a.length+'|'+a[0]+a[1]+(2 in a);", "1|1000001|78false");
    run("var a=[]; for(var i=0;i<200;i++)a.push(i); while(a.length>1)a.splice(a.length>>1,1); r=d(a);", "1:0");
    run("var a=[1,2,3,4]; var x=a.splice(1,2,a); r=a.length+'|'+(a[1]===a)+a[2];", "3|true4");
}

#[test]
fn splice_checks_the_array_after_user_code() {
    run("var a=[1,2,3,4]; var x=a.splice({valueOf(){a.length=1;return 1}},1); r=d(x)+'|'+d(a);", "1:-|3:1,-,-");
    run("var a=[1,2,3,4]; var x=a.splice(1,{valueOf(){a.push(5);return 2}}); r=d(x)+'|'+d(a);", "2:2,3|2:1,4");
    run("var a=[1,2,3,4]; var x=a.splice(1,{valueOf(){a.length=8;return 1}}); r=d(x)+'|'+d(a);", "1:2|3:1,3,4");
    run("var a=[1,2,3,4]; var x=a.splice(1,{valueOf(){Object.freeze(a);return 1}}); r=d(x)+'|'+d(a);", "THROW cannot assign to the property");
}

#[test]
fn splice_species_user_code_is_seen() {
    run("var a=[1,2,3,4]; a.constructor={[Symbol.species]:function(n){a.length=2; return {}}}; var x=a.splice(0,1); r=d(a)+'|'+x[0]+x.length;", "3:2,-,-|11");
    run("var a=[1,2,3,4]; a.constructor={[Symbol.species]:function(n){Object.freeze(a); return []}}; try{a.splice(1,1)}catch(e){r=e.name+'|'+d(a)}", "TypeError|4:1,2,3,4");
    run("var a=[1,2,3,4]; a.constructor={[Symbol.species]:function(n){return a}}; var x=a.splice(1,2); r=d(a)+'|'+(x===a);", "2:2,-|true");
    run("var a=[1,2,3]; Object.defineProperty(a,'1',{get(){return 9},configurable:true}); var x=a.splice(0,1); r=d(a)+'|'+d(x);", "THROW cannot assign to the property");
    run("var a=Object.freeze([1,2]); try{a.splice(0,1)}catch(e){r=e.name+'|'+d(a)}", "TypeError|2:1,2");
    run("var a=Object.seal([1,2]); try{a.splice(0,1)}catch(e){r=e.name+'|'+d(a)}", "TypeError|2:2,2");
    run("var a=[1,2]; Object.preventExtensions(a); var x=a.splice(0,1); r=d(a)+'|'+d(x);", "1:2|1:1");
    run("var a=[1,2]; Object.preventExtensions(a); try{a.splice(1,0,5)}catch(e){r=e.name+'|'+d(a)}", "TypeError|2:1,2");
    run("var a=[1,2]; Object.defineProperty(a,'length',{writable:false}); try{a.splice(0,1)}catch(e){r=e.name+'|'+d(a)}", "TypeError|2:2,-");
    run("var o={length:3,0:'a',1:'b',2:'c'}; var x=Array.prototype.splice.call(o,1,1,'x','y'); r=o.length+o[0]+o[1]+o[2]+o[3]+'|'+x;", "4axyc|b");
    run("function f(){var x=Array.prototype.splice.call(arguments,0,1); return arguments.length+'|'+arguments[0]+'|'+x} r=f(1,2);", "1|2|1");
    run("var p=new Proxy([1,2,3],{}); var x=p.splice(0,1); r=p.length+'|'+p[0]+'|'+x;", "2|2|1");
    run("Array.prototype[2]='P'; var a=[1,2,,4]; var x=a.splice(0,1); r=d(a); delete Array.prototype[2];", "3:2,P,4");
}

#[test]
fn new_indexes_still_ask_the_prototype_chain() {
    run("var seen=[]; Object.defineProperty(Object.prototype,'2',{set(v){seen.push(v)},configurable:true}); var a=[1,2]; a.unshift(9); r=seen.join()+'|'+d(a); delete Object.prototype[2];", "2|3:9,1,");
    run("var seen=[]; Object.defineProperty(Object.prototype,'3',{set(v){seen.push(v)},configurable:true}); var a=[1,2,3]; a.splice(0,1,'x','y'); r=seen.join()+'|'+d(a); delete Object.prototype[3];", "3|4:x,y,2,");
    run("var c=0; Object.defineProperty(Object.prototype,'1',{set(v){c++},configurable:true}); var a=[1,,3]; a.shift(); r=c+'|'+d(a); delete Object.prototype[1];", "1|2:undefined,");
}
