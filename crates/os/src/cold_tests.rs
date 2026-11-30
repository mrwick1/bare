use super::os::{ADDR_AT, SA_ONSTACK, SA_SIGINFO, SIGBUS, SIGSEGV, SigAction, sigaction};
use super::*;
use std::ffi::c_void;
use std::sync::atomic::AtomicUsize;

static OLD_HITS: AtomicUsize = AtomicUsize::new(0);

/// The handler that was there before ours: it opens the page and counts the fault.
extern "C" fn old_handler(_sig: i32, info: *mut c_void, _ctx: *mut c_void) {
    // SAFETY: a `siginfo_t` of the kernel.
    let addr = unsafe { info.cast::<u8>().add(ADDR_AT).cast::<usize>().read() };
    OLD_HITS.fetch_add(1, Ordering::Relaxed);
    let _ = os::protect(addr & !(PAGE - 1), PAGE, os::RW);
}

fn byte(i: usize) -> u8 {
    (i * 7 + i / 251) as u8
}

/// One test: the handler is process-wide, and no other test of this crate installs one.
#[test]
fn a_cold_block_comes_back_at_its_address_and_other_faults_reach_the_old_handler() {
    let old = SigAction::new(old_handler as *const () as usize, SA_SIGINFO | SA_ONSTACK);
    for sig in [SIGSEGV, SIGBUS] {
        // SAFETY: the test handler only calls `mprotect`.
        assert_eq!(unsafe { sigaction(sig, &old, std::ptr::null_mut()) }, 0);
    }
    assert!(install());
    let p = crate::pages::map(BLOCK).unwrap();
    // SAFETY: `map` gave BLOCK read-write bytes.
    let bytes = |p: NonNull<u8>| unsafe { std::slice::from_raw_parts(p.as_ptr(), BLOCK) };
    // SAFETY: as above.
    unsafe { std::slice::from_raw_parts_mut(p.as_ptr(), BLOCK) }.iter_mut().enumerate().for_each(|(i, b)| *b = byte(i));
    let mask = ((1u32 << (BLOCK / PAGE)) - 2) as u16;

    // An armed block: a read makes it hot, with no read of the file.
    // SAFETY: the block is ours and in RAM; no system call gets a pointer into it.
    unsafe { arm(p, mask) }.unwrap();
    assert_eq!(state(p), Some(State::Armed));
    // SAFETY: page 0 is never protected.
    assert_eq!(unsafe { p.as_ptr().read_volatile() }, byte(0));
    assert_eq!(state(p), Some(State::Armed));
    let (touches, restores) = counts();
    // SAFETY: the read faults, and the handler opens the block.
    assert_eq!(unsafe { p.as_ptr().add(PAGE + 5).read_volatile() }, byte(PAGE + 5));
    assert_eq!((state(p), counts()), (Some(State::Hot), (touches + 1, restores)));
    forget(p);
    assert_eq!(state(p), None);

    // A write to page 0 of an armed block makes it hot too.
    // SAFETY: as above.
    unsafe {
        arm(p, mask).unwrap();
        p.as_ptr().add(3).write_volatile(byte(3));
    }
    assert_eq!((state(p), counts()), (Some(State::Hot), (touches + 2, restores)));
    forget(p);

    // A cold block: a write reads it back from the file first.
    // SAFETY: as above.
    unsafe {
        arm(p, mask).unwrap();
        evict(p).unwrap();
    }
    assert_eq!(state(p), Some(State::Cold));
    // SAFETY: the write faults, and the handler reads the block back.
    unsafe { p.as_ptr().add(BLOCK - 1).write_volatile(0xEE) };
    assert_eq!((state(p), counts()), (Some(State::Hot), (touches + 3, restores + 1)));
    assert!(bytes(p)[..BLOCK - 1].iter().enumerate().all(|(i, &b)| b == byte(i)) && bytes(p)[BLOCK - 1] == 0xEE);
    forget(p);

    // A fault on a guard page that is not in the table goes to the old handler.
    let g = crate::pages::map(BLOCK).unwrap();
    os::protect(g.as_ptr() as usize + PAGE, PAGE, os::NONE).unwrap();
    // SAFETY: the read faults; the old handler opens the page.
    assert_eq!(unsafe { g.as_ptr().add(PAGE).read_volatile() }, 0);
    assert_eq!((OLD_HITS.load(Ordering::Relaxed), counts()), (1, (touches + 3, restores + 1)));
    // SAFETY: both regions came from `map` and are not used.
    unsafe {
        crate::pages::unmap(p, BLOCK).unwrap();
        crate::pages::unmap(g, BLOCK).unwrap();
    }
}
