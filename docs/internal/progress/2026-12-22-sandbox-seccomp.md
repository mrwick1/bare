# Safety step 6b: the seccomp filter

Design: [design-safety.md](../design-safety.md), part 3, option A. Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

`bare_os::sandbox::seccomp(all_threads)` loads a classic BPF filter (x86_64 only). It denies with `EPERM`:

- calls of another ABI (i386, x32);
- `execve`, `execveat`, `ptrace`, `mount`, `umount2`, `pivot_root`, `chroot`, `bpf`, `init_module`, `finit_module`, `delete_module`, `kexec_load`, `kexec_file_load`, `unshare`, `setns`, `process_vm_readv`, `process_vm_writev`, `perf_event_open`, `userfaultfd`, `keyctl`, `add_key`, `request_key`, and the three `io_uring` calls.

`all_threads` sets `SECCOMP_FILTER_FLAG_TSYNC`. Other systems get `Unsupported`. The numbers come from `/usr/include/asm/unistd_64.h`.

Nothing calls it yet. Correction to step 6a: the Landlock ABI of this machine is 10, not 8.

## Tests

`crates/os/src/sandbox_seccomp_tests.rs`: a filtered thread gets `EPERM` from `execve` and can still make other calls; the test thread without the filter can still start `/bin/true`. The test did not build before the change. `t` passes.

## Cost

The filter has 32 instructions. Each system call runs at most 32 compares. None until step 6c. No cost row covers it.
