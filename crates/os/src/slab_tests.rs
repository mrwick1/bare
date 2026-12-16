use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
struct Mixed {
    a: u8,
    b: u64,
    c: u16,
}

#[repr(align(64))]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wide([u8; 3]);

fn slabs() -> Vec<SpillSlab> {
    vec![SpillSlab::new(), SpillSlab::in_memory()]
}

#[test]
fn every_type_is_aligned_after_odd_pushes() {
    for mut slab in slabs() {
        let a = slab.push_slice(&[1u8, 2, 3]);
        let b = slab.push_slice(&[0x1234u16, 5]);
        let c = slab.push_slice(&[0xdead_beefu32]);
        let d = slab.push_slice(&[u64::MAX, 7]);
        let e = slab.push_slice(&[Mixed { a: 1, b: 2, c: 3 }, Mixed { a: 4, b: 5, c: 6 }]);
        let f = slab.push_slice(&[Wide([1, 2, 3]), Wide([4, 5, 6])]);
        let g = slab.push_slice(&[1.5f64]);
        assert_eq!(&*a, &[1, 2, 3]);
        assert_eq!(&*b, &[0x1234, 5]);
        assert_eq!(&*c, &[0xdead_beef]);
        assert_eq!(&*d, &[u64::MAX, 7]);
        assert_eq!(&*e, &[Mixed { a: 1, b: 2, c: 3 }, Mixed { a: 4, b: 5, c: 6 }]);
        assert_eq!(&*f, &[Wide([1, 2, 3]), Wide([4, 5, 6])]);
        assert_eq!(&*g, &[1.5]);
        assert_eq!(b.as_ptr() as usize % 2, 0);
        assert_eq!(c.as_ptr() as usize % 4, 0);
        assert_eq!(d.as_ptr() as usize % 8, 0);
        assert_eq!(e.as_ptr() as usize % align_of::<Mixed>(), 0);
        assert_eq!(f.as_ptr() as usize % 64, 0);
    }
}

#[test]
fn an_empty_push_makes_an_empty_slice_and_no_chunk() {
    let mut slab = SpillSlab::new();
    let s = slab.push_slice::<u32>(&[]);
    assert!(s.is_empty());
    assert!(slab.all.is_empty());
    assert!(SlabSlice::<u64>::default().is_empty());
}

#[test]
fn old_slices_stay_valid_while_the_slab_grows_over_many_chunks() {
    for mut slab in slabs() {
        // Each push is 1 MiB of u32, below the size of its own chunk (a quarter of CHUNK), so four fit in a chunk.
        let n = 200_000;
        let slices: Vec<SlabSlice<u32>> = (0..24u32).map(|k| slab.push_slice(&(0..n).map(|i| i ^ k).collect::<Vec<u32>>())).collect();
        assert!(slab.all.len() >= 4, "{} chunks", slab.all.len());
        for (k, s) in slices.iter().enumerate() {
            assert_eq!(s.len(), n as usize);
            assert!(s.iter().enumerate().all(|(i, &v)| v == (i as u32 ^ k as u32)), "slice {k}");
        }
    }
}

#[test]
fn a_push_larger_than_a_chunk_gets_its_own_chunk() {
    for mut slab in slabs() {
        let small = slab.push_slice(&[9u8; 100]);
        let big: Vec<u64> = (0..CHUNK as u64 / 8 + 1000).collect();
        let s = slab.push_slice(&big);
        let after = slab.push_slice(&[8u8; 100]);
        assert_eq!(&*s, &big[..]);
        assert_eq!(&*small, &[9u8; 100][..]);
        // The small pushes share the first chunk: the big one did not take its tail.
        let (a, b) = (small.owner.as_ref().unwrap(), after.owner.as_ref().unwrap());
        assert!(Arc::ptr_eq(a, b));
        assert!(!Arc::ptr_eq(a, s.owner.as_ref().unwrap()));
        assert!(s.owner.as_ref().unwrap().len >= big.len() * 8);
    }
}

#[test]
fn a_slice_outlives_its_slab_and_a_clone_shares_the_bytes() {
    let mut slab = SpillSlab::new();
    let s = slab.push_slice(&[1u32, 2, 3]);
    let t = s.clone();
    drop(slab);
    drop(s);
    assert_eq!(&*t, &[1, 2, 3]);
}

#[cfg(all(unix, not(miri)))]
mod mapped {
    use super::*;

    /// Whether the page of `addr` is in the page table of this process (`/proc/self/pagemap`, bit 63).
    #[cfg(target_os = "linux")]
    fn present(addr: usize) -> bool {
        use std::os::unix::fs::FileExt;
        let f = std::fs::File::open("/proc/self/pagemap").unwrap();
        let mut e = [0u8; 8];
        f.read_exact_at(&mut e, (addr / 4096 * 8) as u64).unwrap();
        u64::from_le_bytes(e) >> 63 == 1
    }

    #[test]
    fn the_chunks_are_file_pages_and_read_back_after_the_release() {
        let mut slab = SpillSlab::new();
        assert!(matches!(slab.backend, Backend::Unopened));
        let a: Vec<u64> = (0..300_000u64).map(|i| i.wrapping_mul(0x9e37_79b9_7f4a_7c15)).collect();
        let b: Vec<u16> = (0..1_000_000).map(|i| (i * 7) as u16).collect();
        let (sa, sb) = (slab.push_slice(&a), slab.push_slice(&b));
        assert!(matches!(slab.backend, Backend::File(_)), "the temp file did not open");
        assert!(matches!(sa.owner.as_ref().unwrap().src, Src::File { .. }), "the chunk is not a mapping");
        #[cfg(target_os = "linux")]
        {
            let addr = sa.as_ptr() as usize;
            assert!(present(addr) && present(addr + 100 * 4096), "pushed pages are in the page table");
            slab.release_pages();
            assert!(!present(addr) && !present(addr + 100 * 4096), "release_pages dropped no page");
        }
        slab.release_pages();
        assert_eq!(&*sa, &a[..]);
        assert_eq!(&*sb, &b[..]);
        #[cfg(target_os = "linux")]
        assert!(present(sa.as_ptr() as usize), "a read maps the page again");
        // Release again after the read, and a push after a release still works.
        slab.release_pages();
        let c = slab.push_slice(&[7u32; 5]);
        slab.release_pages();
        assert_eq!(&*c, &[7u32; 5]);
        assert_eq!(&*sb, &b[..]);
    }

    #[test]
    fn a_dropped_chunk_gives_its_file_place_to_the_next_chunk() {
        let mut slab = SpillSlab::new();
        let s = slab.push_slice(&[1u8; 10]);
        let Backend::File(back) = &slab.backend else { panic!("no file") };
        let back = back.clone();
        slab.cur = None;
        drop(s);
        drop(slab);
        assert_eq!(back.places.lock().unwrap().1, [0], "the place of the first chunk is free");
    }
}

#[test]
fn a_view_reads_the_bytes_of_a_slice_as_another_type() {
    for mut slab in slabs() {
        let s = slab.push_slice(&[1u64, 2, u64::from_ne_bytes([1, 0, 0, 0, 2, 0, 0, 0])]);
        assert_eq!(s.view::<u64>(1, 2), &[2, s[2]]);
        assert_eq!(s.view::<u32>(2, 2), &[1, 2]);
        assert_eq!(s.view::<u16>(2, 0), &[] as &[u16]);
        assert_eq!(s.view::<u8>(0, 24).len(), 24);
    }
}

#[test]
#[should_panic(expected = "outside the slice")]
fn a_view_outside_the_slice_panics() {
    SpillSlab::in_memory().push_slice(&[1u64, 2]).view::<u32>(1, 3);
}
