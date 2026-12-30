use super::*;

/// The other tests compare the backends only when this CPU has a fast one, so they pass also when the fast one is not used.
#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64", not(feature = "force-portable")))]
fn each_apple_silicon_mac_uses_the_fast_backend() {
    assert!(Aes128Gcm::new(&[1; 16]).is_accelerated());
}

/// Each length of the last group of blocks, for a message with and without full groups.
#[test]
fn each_tail_of_a_group_gives_the_portable_answer() {
    let key: [u8; 16] = std::array::from_fn(|i| i as u8 * 16 + 3);
    let (a, b) = (Aes128Gcm::new(&key), Aes128Gcm::new_portable(&key));
    let data: Vec<u8> = (0..400u32).map(|i| (i * i + 7) as u8).collect();
    for n in 0..=400 {
        let (mut x, mut y) = (data[..n].to_vec(), data[..n].to_vec());
        let aad = &data[..n % 150];
        let (s, t) = (a.seal_in_place_detached(&[5; 12], aad, &mut x), b.seal_in_place_detached(&[5; 12], aad, &mut y));
        assert_eq!((x, s), (y, t), "{n} bytes");
    }
}
