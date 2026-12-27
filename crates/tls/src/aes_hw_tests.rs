//! Tests for the AES-GCM path of `aes.rs`: published vectors (McGrew and Viega, "The Galois/Counter Mode of Operation", test cases
//! 1-4, 7-10 and 13-16, values checked against OpenSSL), the first implementation as an oracle on many inputs, and tamper checks.
//! The oracle uses only `Aes::encrypt_block` (S-box tables) and a bit-by-bit GF(2^128) multiply. It never uses AES-NI or PCLMULQDQ.

use super::*;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// (key, IV, plaintext, AAD, ciphertext, 16-byte tag).
const VECTORS: &[(&str, &str, &str, &str, &str, &str)] = &[
    // TC 128 empty
    ("00000000000000000000000000000000", "000000000000000000000000", "", "", "", "58e2fccefa7e3061367f1d57a4e7455a"),
    // TC 128 one zero block
    ("00000000000000000000000000000000", "000000000000000000000000", "00000000000000000000000000000000", "", "0388dace60b6a392f328c2b971b2fe78", "ab6e47d42cec13bdf53a67b21257bddf"),
    // TC 128 64 bytes, no AAD
    ("feffe9928665731c6d6a8f9467308308", "cafebabefacedbaddecaf888", "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255", "", "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091473f5985", "4d5c2af327cd64a62cf35abd2ba6fab4"),
    // TC 128 60 bytes, AAD 20
    ("feffe9928665731c6d6a8f9467308308", "cafebabefacedbaddecaf888", "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39", "feedfacedeadbeeffeedfacedeadbeefabaddad2", "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091", "5bc94fbc3221a5db94fae95ae7121a47"),
    // TC 192 empty
    ("000000000000000000000000000000000000000000000000", "000000000000000000000000", "", "", "", "cd33b28ac773f74ba00ed1f312572435"),
    // TC 192 one zero block
    ("000000000000000000000000000000000000000000000000", "000000000000000000000000", "00000000000000000000000000000000", "", "98e7247c07f0fe411c267e4384b0f600", "2ff58d80033927ab8ef4d4587514f0fb"),
    // TC 192 64 bytes, no AAD
    ("feffe9928665731c6d6a8f9467308308feffe9928665731c", "cafebabefacedbaddecaf888", "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255", "", "3980ca0b3c00e841eb06fac4872a2757859e1ceaa6efd984628593b40ca1e19c7d773d00c144c525ac619d18c84a3f4718e2448b2fe324d9ccda2710acade256", "9924a7c8587336bfb118024db8674a14"),
    // TC 192 60 bytes, AAD 20
    ("feffe9928665731c6d6a8f9467308308feffe9928665731c", "cafebabefacedbaddecaf888", "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39", "feedfacedeadbeeffeedfacedeadbeefabaddad2", "3980ca0b3c00e841eb06fac4872a2757859e1ceaa6efd984628593b40ca1e19c7d773d00c144c525ac619d18c84a3f4718e2448b2fe324d9ccda2710", "2519498e80f1478f37ba55bd6d27618c"),
    // TC 256 empty
    ("0000000000000000000000000000000000000000000000000000000000000000", "000000000000000000000000", "", "", "", "530f8afbc74536b9a963b4f1c4cb738b"),
    // TC 256 one zero block
    ("0000000000000000000000000000000000000000000000000000000000000000", "000000000000000000000000", "00000000000000000000000000000000", "", "cea7403d4d606b6e074ec5d3baf39d18", "d0d1c8a799996bf0265b98b5d48ab919"),
    // TC 256 64 bytes, no AAD
    ("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308", "cafebabefacedbaddecaf888", "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255", "", "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662898015ad", "b094dac5d93471bdec1a502270e3cc6c"),
    // TC 256 60 bytes, AAD 20
    ("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308", "cafebabefacedbaddecaf888", "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39", "feedfacedeadbeeffeedfacedeadbeefabaddad2", "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662", "76fc6ece0f4e1768cddf8853bb2d551b"),
];

#[test]
fn published_gcm_vectors_for_each_key_size() {
    assert_eq!(VECTORS.len(), 12);
    for (i, &(k, iv, pt, aad, ct, tag)) in VECTORS.iter().enumerate() {
        let (k, iv, pt, aad) = (unhex(k), unhex(iv), unhex(pt), unhex(aad));
        let want = [unhex(ct), unhex(tag)].concat();
        assert_eq!(gcm_seal(&k, &iv, &aad, &pt, 16).unwrap(), want, "seal {i}");
        assert_eq!(gcm_open(&k, &iv, &aad, &want, 16).unwrap(), pt, "open {i}");
    }
}

/// The first implementation, kept as the oracle.
fn ref_gf_mul(x: u128, y: u128) -> u128 {
    let (mut z, mut v) = (0u128, y);
    for i in 0..128 {
        if (x >> (127 - i)) & 1 != 0 {
            z ^= v;
        }
        v = (v >> 1) ^ if v & 1 != 0 { 0xe1 << 120 } else { 0 };
    }
    z
}

fn ref_seal(key: &[u8], iv: &[u8], aad: &[u8], data: &[u8], tag_len: usize) -> Vec<u8> {
    let aes = Aes::new(key).unwrap();
    let mut h = [0u8; 16];
    aes.encrypt_block(&mut h);
    let h = u128::from_be_bytes(h);
    let mut out = data.to_vec();
    let mut ctr = 1u32;
    for c in out.chunks_mut(16) {
        ctr = ctr.wrapping_add(1);
        let mut k = [0u8; 16];
        k[..12].copy_from_slice(iv);
        k[12..].copy_from_slice(&ctr.to_be_bytes());
        aes.encrypt_block(&mut k);
        c.iter_mut().zip(k).for_each(|(x, y)| *x ^= y);
    }
    let mut y = 0u128;
    for part in [aad, &out[..]] {
        for c in part.chunks(16) {
            let mut b = [0u8; 16];
            b[..c.len()].copy_from_slice(c);
            y = ref_gf_mul(y ^ u128::from_be_bytes(b), h);
        }
    }
    y = ref_gf_mul(y ^ (((aad.len() as u128 * 8) << 64) | (out.len() as u128 * 8)), h);
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(iv);
    j0[15] = 1;
    aes.encrypt_block(&mut j0);
    out.extend_from_slice(&(u128::from_be_bytes(j0) ^ y).to_be_bytes()[..tag_len]);
    out
}

struct Rng(u64);
impl Rng {
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n)
            .map(|_| {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                (self.0 >> 24) as u8
            })
            .collect()
    }
}

#[test]
fn matches_the_first_implementation_on_many_inputs() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let lens: Vec<usize> = (0..=300).chain([383, 384, 385, 511, 512, 513, 1023, 1024, 1025, 2047, 2048, 2049, 4097]).collect();
    for key_len in [16, 24, 32] {
        let key = rng.bytes(key_len);
        for &len in &lens {
            for aad_len in 0..=40 {
                let tag_len = 4 + (len + aad_len) % 13;
                let iv = rng.bytes(12);
                // Start the slices at an offset so that the data is not 16-byte aligned.
                let off = (len + aad_len) % 5;
                let (pt, aad) = (rng.bytes(off + len), rng.bytes(off + aad_len));
                let (pt, aad) = (&pt[off..], &aad[off..]);
                let want = ref_seal(&key, &iv, aad, pt, tag_len);
                let got = gcm_seal(&key, &iv, aad, pt, tag_len).unwrap();
                assert_eq!(got, want, "seal key={key_len} len={len} aad={aad_len} tag={tag_len}");
                let ct = rng.bytes(off).into_iter().chain(got.iter().copied()).collect::<Vec<_>>();
                assert_eq!(gcm_open(&key, &iv, aad, &ct[off..], tag_len).unwrap(), pt, "open key={key_len} len={len} aad={aad_len}");
            }
        }
    }
}

#[test]
fn every_tag_length_matches_for_a_long_message() {
    let mut rng = Rng(7);
    for key_len in [16, 24, 32] {
        let (key, iv, aad, pt) = (rng.bytes(key_len), rng.bytes(12), rng.bytes(33), rng.bytes(3001));
        for tag_len in 4..=16 {
            let got = gcm_seal(&key, &iv, &aad, &pt, tag_len).unwrap();
            assert_eq!(got, ref_seal(&key, &iv, &aad, &pt, tag_len), "key={key_len} tag={tag_len}");
            assert_eq!(gcm_open(&key, &iv, &aad, &got, tag_len).unwrap(), pt);
        }
    }
}

#[test]
fn any_changed_bit_gives_auth_failed() {
    let mut rng = Rng(99);
    for key_len in [16, 24, 32] {
        let key = rng.bytes(key_len);
        for (len, aad_len, tag_len) in [(0, 0, 16), (0, 20, 12), (1, 0, 4), (16, 5, 16), (130, 17, 16), (300, 40, 8)] {
            let (iv, aad, pt) = (rng.bytes(12), rng.bytes(aad_len), rng.bytes(len));
            let sealed = gcm_seal(&key, &iv, &aad, &pt, tag_len).unwrap();
            assert_eq!(gcm_open(&key, &iv, &aad, &sealed, tag_len).unwrap(), pt);
            let bad = Err(Error::AuthFailed);
            for bit in 0..sealed.len() * 8 {
                let mut s = sealed.clone();
                s[bit / 8] ^= 1 << (bit % 8);
                assert_eq!(gcm_open(&key, &iv, &aad, &s, tag_len), bad, "data or tag bit {bit} len={len}");
            }
            for bit in 0..aad.len() * 8 {
                let mut a = aad.clone();
                a[bit / 8] ^= 1 << (bit % 8);
                assert_eq!(gcm_open(&key, &iv, &a, &sealed, tag_len), bad, "aad bit {bit}");
            }
            for bit in 0..96 {
                let mut i = iv.clone();
                i[bit / 8] ^= 1 << (bit % 8);
                assert_eq!(gcm_open(&key, &i, &aad, &sealed, tag_len), bad, "iv bit {bit}");
            }
            // A moved byte between the AAD and the data, and a short input, fail too.
            assert_eq!(gcm_open(&key, &iv, &[&aad[..], &[0]].concat(), &sealed, tag_len), bad);
            assert_eq!(gcm_open(&key, &iv, &aad, &sealed[..tag_len - 1], tag_len), bad);
        }
    }
}

#[test]
fn bad_key_iv_and_tag_lengths_stay_errors() {
    assert_eq!(gcm_seal(&[0; 20], &[0; 12], b"", b"x", 16), Err(Error::Bad));
    assert_eq!(gcm_seal(&[0; 16], &[0; 11], b"", b"x", 16), Err(Error::Bad));
    assert_eq!(gcm_seal(&[0; 16], &[0; 12], b"", b"x", 3), Err(Error::Bad));
    assert_eq!(gcm_open(&[0; 16], &[0; 12], b"", &[0; 20], 17), Err(Error::Bad));
}
