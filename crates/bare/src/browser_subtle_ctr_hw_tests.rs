//! `ctr` of `browser_subtle.rs` against the one-block-at-a-time loop, for every counter length and for counters next to a wrap.

use super::ctr;

/// The first implementation: one `encrypt_block` per block.
fn reference(key: &[u8], counter: [u8; 16], bits: u32, mut data: Vec<u8>) -> Option<Vec<u8>> {
    let aes = bare_tls::aes::Aes::new(key)?;
    let blocks = data.len().div_ceil(16) as u128;
    if bits < 128 && blocks > 1u128 << bits {
        return None;
    }
    let mask = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
    let mut c = u128::from_be_bytes(counter);
    for chunk in data.chunks_mut(16) {
        let mut b = c.to_be_bytes();
        aes.encrypt_block(&mut b);
        chunk.iter_mut().zip(b).for_each(|(x, k)| *x ^= k);
        c = (c & !mask) | (c.wrapping_add(1) & mask);
    }
    Some(data)
}

#[test]
fn ctr_matches_the_block_loop_across_every_wrap() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for key_len in [16usize, 24, 32] {
        let key: Vec<u8> = (0..key_len).map(|_| next() as u8).collect();
        for bits in [1u32, 2, 3, 8, 16, 31, 32, 33, 40, 64, 96, 127, 128] {
            let mask = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
            let base = (u128::from(next()) << 64 | u128::from(next())) & !mask;
            // Offsets (in blocks) from the top of the counter, so that the data crosses the wrap of `bits` or of the low 32 bits.
            for back in [0u128, 1, 2, 5, 8, 9, 17, 33] {
                for len in [0usize, 1, 15, 16, 17, 100, 127, 128, 129, 300, 1000] {
                    for low in [mask.wrapping_sub(back).wrapping_add(1), (u32::MAX as u128).wrapping_sub(back).wrapping_add(1), next() as u128] {
                        let counter = (base | (low & mask)).to_be_bytes();
                        let data: Vec<u8> = (0..len).map(|_| next() as u8).collect();
                        let want = reference(&key, counter, bits, data.clone());
                        assert_eq!(ctr(&key, counter, bits, data), want, "key={key_len} bits={bits} back={back} len={len} low={low:x}");
                    }
                }
            }
        }
    }
}
