//! The array loops: the length, the presence of an index, and the callback methods. The expected texts are from Chrome 159.

use super::tests::check;

#[test]
fn the_length_of_each_kind_of_object() {
    check(&[(
        r#"var out=[];
function L(x){return x.length}
class A extends Array{}
class B extends Array{get length(){return 'getter'}}
var a=[1,2,3];
for (var i=0;i<3;i++) out.push(L(a),L(new A(4)),L('h\u00e9y'),L({length:'own'}),L(function(x,y){}),L(new Uint8Array(5)),L({}),L((function(){return arguments})(1,2)));
var g=(function(){arguments.length=9;return arguments})(1);
out.push(L(g));
a.length=1; out.push(L(a)); a[9]=1; out.push(L(a)); a.length=4294967295; out.push(L(a));
out.push(L(Object.create(a)), L(new Proxy(a,{get:function(){return 'p'}})));
Object.freeze(a); out.push(L(a));
out.push(L(new B(3)));
try{L(null)}catch(e){out.push(e.name)}
var r = out.join();"#,
        "r",
        "3,4,3,own,2,5,,2,3,4,3,own,2,5,,2,3,4,3,own,2,5,,2,9,1,10,4294967295,4294967295,p,4294967295,3,TypeError",
    )]);
}

#[test]
fn the_presence_of_an_index() {
    check(&[(
        r#"var out=[];
function I(k,o){return k in o}
var a=[1,,3], s=[]; s[100000]=1;
for (var i=0;i<2;i++) out.push(I(0,a),I(1,a),I(2,a),I(3,a),I(-1,a),I('0',a),I('1',a),I(1.5,a),I(100000,s),I(5,s),I('length',a));
Array.prototype[1]='x'; out.push(I(1,a),I(1,[])); delete Array.prototype[1]; out.push(I(1,a));
var acc=[1]; Object.defineProperty(acc,0,{get:function(){throw 1}}); out.push(I(0,acc)); delete acc[0]; out.push(I(0,acc));
var args=(function(){delete arguments[0];return arguments})(1,2); out.push(I(0,args),I(1,args));
out.push(I(0,new Proxy([],{has:function(){return true}})),I(0,new String('a')),I(1,new String('a')),I(0,new Uint8Array(1)),I(1,new Uint8Array(1)));
[undefined].forEach(function(){}); out.push(I(0,[undefined]));
try{I(0,'abc')}catch(e){out.push(e.name)}
var r = out.join();"#,
        "r",
        "true,false,true,false,false,true,false,false,true,false,true,true,false,true,false,false,true,false,false,true,false,true,true,true,false,true,false,false,true,true,true,false,true,false,true,TypeError",
    )]);
}

#[test]
fn the_this_value_and_the_arguments_of_a_callback() {
    check(&[(
        r#"var out=[], T={t:1};
var names=['map','filter','some','every','find','findIndex','findLast','findLastIndex','flatMap'];
names.forEach(function(n){
  var seen=[];
  var cb=function(v,i,a){'use strict';seen.push((this===undefined?'u':this===T?'T':this===null?'n':typeof this)+v+i+a.length+arguments.length);return v>1};
  out.push(n, Array.prototype[n].length, String([1,,3][n](cb)), String([1,2][n](cb,T)), String([1][n](cb,undefined)), String([1][n](cb,null)), String([1][n](cb,5)), seen.join(' '));
  try{[][n]()}catch(e){out.push(e.name)}
  try{Array.prototype[n].call(null,cb)}catch(e){out.push(e.name)}
});
var r = out.join();"#,
        "r",
        "map,1,false,,true,false,true,false,false,false,u1033 u3233 T1023 T2123 u1013 n1013 number1013,TypeError,TypeError,filter,1,3,2,,,,u1033 u3233 T1023 T2123 u1013 n1013 number1013,TypeError,TypeError,some,1,true,true,false,false,false,u1033 u3233 T1023 T2123 u1013 n1013 number1013,TypeError,TypeError,every,1,false,false,false,false,false,u1033 T1023 u1013 n1013 number1013,TypeError,TypeError,find,1,3,2,undefined,undefined,undefined,u1033 uundefined133 u3233 T1023 T2123 u1013 n1013 number1013,TypeError,TypeError,findIndex,1,2,1,-1,-1,-1,u1033 uundefined133 u3233 T1023 T2123 u1013 n1013 number1013,TypeError,TypeError,findLast,1,3,2,undefined,undefined,undefined,u3233 T2123 u1013 n1013 number1013,TypeError,TypeError,findLastIndex,1,2,1,-1,-1,-1,u3233 T2123 u1013 n1013 number1013,TypeError,TypeError,flatMap,1,false,true,false,true,false,false,false,u1033 u3233 T1023 T2123 u1013 n1013 number1013,TypeError,TypeError",
    )]);
}

#[test]
fn an_array_that_changes_and_the_species() {
    check(&[(
        r#"var out=[];
var a=[1,2,3,4]; out.push(a.map(function(v,i){if(i==0)a.length=2;return v*2}).length, 3 in a);
a=[1,2,3]; out.push(a.filter(function(v,i){if(i==0)a.push(9);return true}).join('-'));
a=[1,2,3]; out.push(a.map(function(v,i){if(i==0)delete a[1];return v}).hasOwnProperty(1));
class A extends Array{}; var m=new A(1,2,3).map(function(x){return x+1}); out.push(m instanceof A,m.join('-'),m.length);
class B extends Array{static get [Symbol.species](){return Array}}; m=B.from([1,2]).filter(function(){return true}); out.push(m instanceof B,m.join('-'));
a=[1,2]; a.constructor={[Symbol.species]:function(n){this.n=n}}; m=a.map(function(x){return x*3}); out.push(Array.isArray(m),m.n,m[0],m[1]);
a.constructor=undefined; out.push(Array.isArray(a.map(String)));
a.constructor=5; try{a.map(String)}catch(e){out.push(e.name)}
var C=Array.prototype.constructor; Array.prototype.constructor=A; out.push([1].map(String) instanceof A); Array.prototype.constructor=C; out.push([1].map(String) instanceof A);
var d=Object.getOwnPropertyDescriptor(Array,Symbol.species); Object.defineProperty(Array,Symbol.species,{get:function(){return A},configurable:true}); out.push([1].filter(String) instanceof A); Object.defineProperty(Array,Symbol.species,d); out.push([1].filter(String) instanceof A);
out.push(Array.prototype.map.call('abc',function(x){return x+x}).join('-'),Array.prototype.map.call({length:2,0:'q',1:'w'},function(x){return x}).join('-'));
out.push(JSON.stringify([1,,2].map(function(x){return x})),Object.keys([1,,2].map(function(x){return x})).join('-'));
var r = out.join();"#,
        "r",
        "4,false,1-2-3,false,true,2-3-4,3,false,1-2,false,2,3,6,true,TypeError,true,false,true,false,aa-bb-cc,q-w,[1,null,2],0-2",
    )]);
}
