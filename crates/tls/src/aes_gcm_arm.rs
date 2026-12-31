//! The arm64 backend of `aes_gcm.rs`: the AES and PMULL instructions through `std::arch`. The functions are those of the x86_64 backend.
//!
//! GHASH reverses the bits of each byte of a block. Then bit `i` of the register is the coefficient of `x^i`, so a carry-less product
//! needs no shift, and `x^128` folds to `x^7 + x^2 + x + 1` (0x87).
use std::arch::aarch64::*;

pub fn available() -> bool {
    std::arch::is_aarch64_feature_detected!("aes") && std::arch::is_aarch64_feature_detected!("pmull")
}

fn load(b: &[u8; 16]) -> uint8x16_t {
    // SAFETY: `b` is 16 readable bytes, and each arm64 CPU has NEON.
    unsafe { vld1q_u8(b.as_ptr()) }
}

fn store(x: uint8x16_t) -> [u8; 16] {
    let mut b = [0; 16];
    // SAFETY: `b` is 16 writable bytes.
    unsafe { vst1q_u8(b.as_mut_ptr(), x) };
    b
}

/// 8 blocks at once hide the latency of AESE. `N` is the number of round keys: 11, 13 or 15.
///
/// # Safety
/// The CPU must have the features in `available`.
#[target_feature(enable = "neon,aes")]
pub unsafe fn ctr_xor<const N: usize>(rk: &[[u8; 16]; N], nonce: &[u8; 12], mut ctr: u32, buf: &mut [u8]) {
    let k = rk.each_ref().map(load);
    let mut nb = [0u8; 16];
    nb[..12].copy_from_slice(nonce);
    let base = vreinterpretq_u32_u8(load(&nb));
    let mut chunks = buf.chunks_exact_mut(128);
    for c in &mut chunks {
        let mut s = [vdupq_n_u8(0); 8];
        for (j, b) in s.iter_mut().enumerate() {
            *b = vreinterpretq_u8_u32(vsetq_lane_u32::<3>(ctr.wrapping_add(j as u32).swap_bytes(), base));
        }
        // AESE adds the round key first, so the last key is a plain XOR.
        for rkey in &k[..N - 2] {
            for b in s.iter_mut() {
                *b = vaesmcq_u8(vaeseq_u8(*b, *rkey));
            }
        }
        for (b, p) in s.into_iter().zip(c.as_chunks_mut::<16>().0) {
            *p = store(veorq_u8(load(p), veorq_u8(vaeseq_u8(b, k[N - 2]), k[N - 1])));
        }
        ctr = ctr.wrapping_add(8);
    }
    for c in chunks.into_remainder().chunks_mut(16) {
        let mut s = vreinterpretq_u8_u32(vsetq_lane_u32::<3>(ctr.swap_bytes(), base));
        for rkey in &k[..N - 2] {
            s = vaesmcq_u8(vaeseq_u8(s, *rkey));
        }
        let ks = store(veorq_u8(vaeseq_u8(s, k[N - 2]), k[N - 1]));
        for (b, k) in c.iter_mut().zip(ks) {
            *b ^= k;
        }
        ctr = ctr.wrapping_add(1);
    }
}

#[target_feature(enable = "neon,aes")]
fn mul_low(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    vreinterpretq_u8_p128(vmull_p64(vgetq_lane_p64::<0>(vreinterpretq_p64_u8(a)), vgetq_lane_p64::<0>(vreinterpretq_p64_u8(b))))
}

#[target_feature(enable = "neon,aes")]
fn mul_high(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    vreinterpretq_u8_p128(vmull_high_p64(vreinterpretq_p64_u8(a), vreinterpretq_p64_u8(b)))
}

/// Add the product `x * h` to the Karatsuba sums: `lo = a0*b0`, `hi = a1*b1`, `mid = (a0^a1)*(b0^b1)`.
#[target_feature(enable = "neon,aes")]
fn mul_acc(x: uint8x16_t, h: uint8x16_t, acc: &mut [uint8x16_t; 3]) {
    let (xs, hs) = (veorq_u8(x, vextq_u8::<8>(x, x)), veorq_u8(h, vextq_u8::<8>(h, h)));
    acc[0] = veorq_u8(acc[0], mul_low(x, h));
    acc[1] = veorq_u8(acc[1], mul_high(x, h));
    acc[2] = veorq_u8(acc[2], mul_low(xs, hs));
}

/// The sums as one 256-bit product, reduced.
#[target_feature(enable = "neon,aes")]
fn finish(acc: [uint8x16_t; 3]) -> uint8x16_t {
    let zero = vdupq_n_u8(0);
    let poly = vreinterpretq_u8_u64(vdupq_n_u64(0x87));
    let mid = veorq_u8(acc[2], veorq_u8(acc[0], acc[1]));
    let lo = veorq_u8(acc[0], vextq_u8::<8>(zero, mid));
    let hi = veorq_u8(acc[1], vextq_u8::<8>(mid, zero));
    // The top 64 bits fold into bits 64..135, then the rest folds.
    let top = mul_high(hi, poly);
    let lo = veorq_u8(lo, vextq_u8::<8>(zero, top));
    let hi = veorq_u8(hi, vextq_u8::<8>(top, zero));
    veorq_u8(lo, mul_low(hi, poly))
}

/// H^1..H^8 for the 8-block GHASH. `h` is the GHASH key in block order.
///
/// # Safety
/// The CPU must have the features in `available`.
#[target_feature(enable = "neon,aes")]
pub unsafe fn powers(h: &[u8; 16]) -> [[u8; 16]; 8] {
    let h1 = vrbitq_u8(load(h));
    let mut p = [h1; 8];
    for i in 1..8 {
        let mut acc = [vdupq_n_u8(0); 3];
        mul_acc(p[i - 1], h1, &mut acc);
        p[i] = finish(acc);
    }
    p.map(store)
}

#[target_feature(enable = "neon,aes")]
fn absorb(hp: &[uint8x16_t; 8], mut y: uint8x16_t, data: &[u8]) -> uint8x16_t {
    // Each group of up to 8 blocks has one reduction.
    for group in data.chunks(128) {
        let n = group.len().div_ceil(16);
        let mut acc = [vdupq_n_u8(0); 3];
        for (j, chunk) in group.chunks(16).enumerate() {
            let block = chunk.try_into().unwrap_or_else(|_| {
                let mut b = [0; 16];
                b[..chunk.len()].copy_from_slice(chunk);
                b
            });
            let mut x = vrbitq_u8(load(&block));
            if j == 0 {
                x = veorq_u8(x, y);
            }
            mul_acc(x, hp[n - 1 - j], &mut acc);
        }
        y = finish(acc);
    }
    y
}

/// # Safety
/// The CPU must have the features in `available`.
#[target_feature(enable = "neon,aes")]
pub unsafe fn ghash(hpow: &[[u8; 16]; 8], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let hp = hpow.each_ref().map(load);
    let mut y = absorb(&hp, vdupq_n_u8(0), aad);
    y = absorb(&hp, y, ct);
    let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
    store(vrbitq_u8(absorb(&hp, y, &lens.to_be_bytes())))
}
