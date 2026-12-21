//! Tests of RSA-OAEP public keys in `SubtleCrypto` (`browser_subtle.rs`): `importKey` of a JWK, `encrypt` and `wrapKey`.
//! The known answers come from Python `cryptography` 50: a 2048-bit test key, OAEP built by hand with a fixed seed, and a
//! check that the private key decrypts each ciphertext back to the message. The private key is not kept.

use crate::browser_fetch::FetchLimits;
use crate::browser_fetch_tests::{go, mk};
use crate::browser_subtle::{oaep_encrypt, Hash};

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

/// The modulus of the test key, base64url (JWK `n`). The exponent is 65537.
const N: &str = "01EyMJ18arPO7oAEz6Zdqf_5iFnOGylL1Y2z87hkdvx8yOfqLkQ4zSLnMnly6T6NZqlw8x1Dc6NgHkPslmFcjKOmll2oknG_F7PuReddq0kR-3F8k60tjSfbX2Hk5-pF7smrjUg7vDNBIFl-HztBvFRgcthHi0sMEZS_Fv2EuD_BPBuMbOpNq4UTcyzYSSqQ4hKXcJlepgp8fYlhcLNtu7l31HZfxiuBbi_JwawFFL8-Ae9EZor7ltxahy-Wtan4hSD8xrwBGJNBZn61k63n4Z5qvygM9cHUAH2SxIl7rhuEEyYrsFpgaKAjyimwsfkEQ__myJJhuSYZneqAdc1SuQ";
const MSG: &[u8] = b"The quick brown fox jumps over the lazy dog";
/// OAEP with SHA-256, no label, seed 00 01 .. 1f.
const SHA256_CT: &str = "ba2adfa3035a6d0e3208b81deb6b2b2e192e3112bebedc2e9ba3cf955f72d123deaa8daeb000a485ef628e93fe0a51eb9ac9efed1a0b93efcda37895e81308a15d7757fe21528a0b3458d4ab701ff615f2af9046c941cb91021909dd76f2a630cf4619994b08ebf74197d98e7e5d93a69b4ac51c94e72088e7fdbeb407ca6bff0d1282bf239b06dcefeeb54078799b1f0c449a6495524da0714c6bf4ca73cf9e45edf8c64206bf173f3c1bdd2893ac73847d15ae3b3d215618a35625dd3fa9a4c4c1cb401667f5c2de870f7ec58544b20abfc46e1f895f1ea20b9463c429ddae1db3299ba8800b222d62de30e21237c6b6c13ed080d9f03b6559a0658676a6fc";
/// OAEP with SHA-1, label "label", seed 00 01 .. 13.
const SHA1_CT: &str = "1a323f6126cd54f0f1a1b5eaedac8f84b95b39d4406143d985d1b22d25f6c7e2303278298d8a03dbd94d460a4d050187f6136766a58017be9dc54c7ec5273800f0ffa8a98c60574c5fb4ed798bab9b799719e38e8ac1a33598ea31350251086de3999d0b08c2c87b76b36c254cadbb9646899869a1f9d6388f67391dd7094fc4c0ab068856547f9055f7a2c05c470b2306b5b6f63851147f96eb5751ae0728071528876d4ecfa9dd20029a3bbd25f84fdffa96915db20da070c5ab7bf5423ea13c641914647f909e1fbf0731cfadbbcacecdd5d69aec2b193ad72659a4ce341667e4ccc8702c3ea3062a5ddeb536a68c9373b930e6c3ab3f2cf81396db27bf69";

fn modulus() -> Vec<u8> {
    let a = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in N.bytes() {
        acc = acc << 6 | a.iter().position(|&x| x == c).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn oaep_matches_the_known_answers() {
    let n = modulus();
    let seed: Vec<u8> = (0..32).collect();
    assert_eq!(hex(&oaep_encrypt(&n, 65537, Hash::Sha256, b"", MSG, &seed).unwrap()), SHA256_CT);
    assert_eq!(hex(&oaep_encrypt(&n, 65537, Hash::Sha1, b"label", MSG, &seed[..20]).unwrap()), SHA1_CT);
    // The longest message for SHA-256 is k - 2 * 32 - 2 = 190 bytes.
    assert!(oaep_encrypt(&n, 65537, Hash::Sha256, b"", &[7; 190], &seed).is_some());
    assert!(oaep_encrypt(&n, 65537, Hash::Sha256, b"", &[7; 191], &seed).is_none());
}

/// The calls of a JWE encrypter (RSA-OAEP-256 with A256GCM): a sign-in page encrypts a password this way.
#[test]
fn a_jwk_rsa_oaep_key_encrypts_and_wraps() {
    let script = format!(
        r#"var out = []; var c = crypto.subtle; var jwk = {{ kty: 'RSA', n: '{N}', e: 'AQAB', alg: 'RSA-OAEP-256', kid: 'k' }};
var oaep = {{ name: 'RSA-OAEP', hash: {{ name: 'SHA-256' }} }};
var fail = function (p) {{ return p.then(function () {{ return 'ok'; }}, function (e) {{ return e.name; }}); }};
var copy = function (o, x) {{ var r = {{}}; for (var k in o) r[k] = o[k]; for (var k in x) r[k] = x[k]; return r; }};
(async function () {{
  var k = await c.importKey('jwk', jwk, oaep, false, ['wrapKey', 'encrypt']);
  out.push('key:' + k.type + ':' + k.extractable + ':' + k.usages.join() + ':' + JSON.stringify(k.algorithm) + ':' + (k.algorithm.publicExponent instanceof Uint8Array));
  out.push('encrypt:' + (await c.encrypt({{ name: 'RSA-OAEP' }}, k, new TextEncoder().encode('secret'))).byteLength);
  out.push('label:' + (await c.encrypt({{ name: 'RSA-OAEP', label: new Uint8Array(3) }}, k, new Uint8Array(190))).byteLength);
  var cek = await c.generateKey({{ name: 'AES-GCM', length: 256 }}, true, ['encrypt']);
  out.push('wrap:' + (await c.wrapKey('raw', cek, k, {{ name: 'RSA-OAEP' }})).byteLength);
  var aes = await c.importKey('raw', new Uint8Array(16), 'AES-GCM', false, ['wrapKey']);
  out.push('wrap-aes:' + (await c.wrapKey('raw', cek, aes, {{ name: 'AES-GCM', iv: new Uint8Array(12) }})).byteLength);
  var s1 = await c.importKey('jwk', copy(jwk, {{ alg: 'RSA-OAEP' }}), {{ name: 'RSA-OAEP', hash: 'SHA-1' }}, true, ['encrypt']);
  out.push('sha1:' + s1.algorithm.hash.name + ':' + (await c.encrypt('RSA-OAEP', s1, new Uint8Array(214))).byteLength);
  var only = await c.importKey('jwk', jwk, oaep, true, ['encrypt']);
  var none = await c.importKey('jwk', jwk, oaep, true, []);
  out.push('errors:' + [
    await fail(c.importKey('jwk', copy(jwk, {{ d: 'AQAB' }}), oaep, false, ['decrypt'])),
    await fail(c.importKey('jwk', copy(jwk, {{ alg: 'RSA-OAEP' }}), oaep, false, ['encrypt'])),
    await fail(c.importKey('jwk', copy(jwk, {{ kty: 'EC' }}), oaep, false, ['encrypt'])),
    await fail(c.importKey('jwk', copy(jwk, {{ n: '!!' }}), oaep, false, ['encrypt'])),
    await fail(c.importKey('jwk', copy(jwk, {{ ext: false }}), oaep, true, ['encrypt'])),
    await fail(c.importKey('jwk', jwk, oaep, false, ['decrypt'])),
    await fail(c.importKey('jwk', jwk, oaep, false, ['sign'])),
    await fail(c.importKey('spki', new Uint8Array(4), oaep, false, ['encrypt'])),
    await fail(c.encrypt({{ name: 'RSA-OAEP' }}, k, new Uint8Array(191))),
    await fail(c.encrypt({{ name: 'RSA-OAEP' }}, none, new Uint8Array(1))),
    await fail(c.decrypt({{ name: 'RSA-OAEP' }}, k, new Uint8Array(256))),
    await fail(c.wrapKey('raw', cek, only, {{ name: 'RSA-OAEP' }})),
    await fail(c.wrapKey('raw', k, k, {{ name: 'RSA-OAEP' }})),
    await fail(c.wrapKey('jwk', cek, k, {{ name: 'RSA-OAEP' }})),
    await fail(c.exportKey('raw', only)),
    await fail(c.generateKey(oaep, true, ['encrypt'])),
  ].join());
}})().catch(function (e) {{ out.push('uncaught:' + e.name + ':' + e.message); }});
"#
    );
    big(move || {
        let mut b = mk(Some("https://example.com/".into()), FetchLimits::default());
        let got = go(&mut b, &script);
        let want = [
            r#"key:public:false:encrypt,wrapKey:{"name":"RSA-OAEP","modulusLength":2048,"publicExponent":{"0":1,"1":0,"2":1},"hash":{"name":"SHA-256"}}:true"#,
            "encrypt:256",
            "label:256",
            "wrap:256",
            "wrap-aes:48",
            "sha1:SHA-1:256",
            "errors:NotSupportedError,DataError,DataError,DataError,DataError,SyntaxError,SyntaxError,NotSupportedError,OperationError,InvalidAccessError,InvalidAccessError,InvalidAccessError,InvalidAccessError,NotSupportedError,NotSupportedError,NotSupportedError",
        ];
        let got: Vec<&str> = got.split('|').collect();
        assert_eq!(got, want);
    });
}

/// An RSA-OAEP key has a disk index, so a page can keep it in IndexedDB (`profile_record.rs`).
#[test]
fn rsa_oaep_keys_have_disk_indexes() {
    for i in 8..12 {
        let k = crate::browser_subtle::Key::from_parts(i, vec![1, 2], false, 1).expect("rsa-oaep");
        assert_eq!(k.parts().0, i);
    }
}
