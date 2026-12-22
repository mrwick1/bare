# Design: HSTS, certificate revocation and the sandbox (M4)

Tracker: [daily-browser.md](daily-browser.md), M4.

## Problem

M4 asks for three things. Each one has a check:

1. HSTS with the preload list. Check: `hsts.badssl.com` and its HTTP link go to HTTPS.
2. Certificate revocation. Check: `revoked.badssl.com` fails.
3. A seccomp and Landlock sandbox around the page process. Check: the sandbox blocks a test file read.

## Current design

- `bare-net` follows the URL as given. It does not read `Strict-Transport-Security` (the word is only in the HPACK static table). An `http://` link to a site with HSTS goes out in clear text.
- `bare-tls/src/verify.rs` builds the chain to a trust root and checks names, dates, key use and signatures. Its header says: no CRL, no OCSP, no stapling, no certificate transparency.
- Bare is one process. Pages, the network, the profile and the window share it. There is no page process.

## Facts measured on 2026-12-22

- `revoked.badssl.com` has a Let's Encrypt certificate (issuer YE1, valid to 2027-02-15). The server sends no OCSP staple. The certificate has no OCSP URL, only a CRL distribution point: `http://ye1.c.lencr.org/39.crl`. Let's Encrypt ended OCSP in 2025.
- That CRL shard is 148,740 bytes, lists 3,287 serials, and is valid for 9 days.
- The Chromium preload list (`transport_security_state_static.json`) has 98,069 entries, all `force-https`. 97,819 include subdomains. The names take 1.5 MB.
- `hsts.badssl.com` sends `max-age=15768000; includeSubDomains`.

## 1. HSTS

Options:

A. **Dynamic HSTS plus the preload list compiled into the binary (chosen).** The network reads the header on HTTPS answers only, and keeps `(host, expiry, include_subdomains)` in the profile (`hsts.bin`). The preload list is a build-time table: the names in reversed label order (`com.example`), sorted, front-coded in blocks of 32 with a block index. A lookup walks the host's suffixes and does a binary search on the block index. The table is in read-only data, so only the touched pages count in RSS. Expected size: about 500 KB. A script in `tools/` makes the table from the Chromium file. The list is BSD-licensed.

B. A hash set built at start. Rejected: about 4 MB of heap and a start cost for every run, for a lookup per navigation.

C. Dynamic HSTS only. Rejected: the first visit to a site stays open to a downgrade, and the check names the preload list.

The upgrade happens before the request: in navigation, in subresource fetches and in redirects. `http://` to an HSTS host becomes `https://` with port 443 when the port was 80. A certificate error on an HSTS host cannot be passed over.

## 2. Revocation

Options:

A. **The CRL of the certificate, fetched once per shard and cached (chosen).** At verification, the leaf's CRL distribution point is read. The CRL comes from the memory cache, the disk cache (`bare-os` cache directory, keyed by URL, valid to `nextUpdate`), or the network with a 3 s limit. The CRL signature is checked against the issuer in the chain. Only the sorted list of revoked serials is kept: about 20 bytes per serial, 66 KB for the shard above. A listed serial fails the connection with a clear error page. A fetch that fails lets the connection go on (soft fail, as Chrome and Firefox do for OCSP), and the page gets a console note. Intermediates: not checked in the first step.

B. **CRLite** (Firefox): a daily filter of all revocations of the public CAs, downloaded from Mozilla. No lookup per site, and no soft fail. Rejected for now: it needs a feed from a server outside the repo, a filter format that changes, and about 10 MB a month of updates.

C. **OCSP.** Rejected: Let's Encrypt has no OCSP, each lookup tells the CA which site the user visits, and it adds a round trip.

Cost of A: a first visit to a site whose CRL shard is not cached waits for one download (about 150 KB for a Let's Encrypt shard). Sites of the same shard share it for up to 9 days. Hypothesis: a daily user hits a few dozen shards a week.

## 3. Sandbox

Bare has no page process, so "around the page process" needs a choice:

A. **Sandbox the whole browser process (proposed for M4).** After start: Landlock gives read access only to the system paths that the browser needs (fonts, trust roots, the time zone data, `/proc/self`, the Wayland and D-Bus sockets), and read and write access only to the profile, the cache and the download folder. seccomp then denies the system calls that a browser does not need: `execve`, `ptrace`, `mount`, `bpf`, kernel module calls, and new namespaces. A page bug that gets code execution cannot read `~/.ssh` or start a program. It can still read the profile, which holds the cookies of all sites.

B. **Split a page process from the browser process** (Chrome, Firefox). The page process gets no file access and no network: it asks the browser process for each fetch. This protects the cookies of other sites. It is a large change: an IPC layer for fetch, storage and the display list, and one more process. Hypothesis: 15 to 30 MB more RSS per window.

C. **Run the page code in a thread with a per-thread Landlock domain.** Landlock applies to a thread and its new children, so the page thread could have no file access. Rejected: a page bug can still reach the memory of the other threads in the same process.

A meets the check and costs no RSS. B is the real page isolation, at a large cost in work and memory. The owner chooses: A now and B later, or B now.

**Chosen: A (owner, 2026-12-22).** The window mode only. Steps:

- 6a. `bare_os::sandbox::landlock(read, write)`: raw Landlock calls, no new crate. Execution is denied everywhere.
- 6b. seccomp: a deny list (`execve`, `execveat`, `ptrace`, `mount`, `umount2`, `pivot_root`, `chroot`, `bpf`, module and `kexec` calls, `unshare`, `setns`, `process_vm_readv`, `process_vm_writev`, `perf_event_open`, `userfaultfd`, key calls), with `EPERM`, on all threads.
- 6c. `main` calls both before the first thread of a window starts. Read: `/usr`, `/etc`, `/lib`, `/lib64`, `/proc`, `/sys`, `/dev`, `$XDG_RUNTIME_DIR`, and the XDG user folders (Downloads, Documents, Pictures, Desktop, Videos, Music) for file uploads. Read and write: the data folder, the cache folder, the download folder and `/tmp`. `BARE_NO_SANDBOX=1` turns it off.

Limits of A: a file upload from a folder that is not in the list fails, and so does a `file://` page there. The error page says so.

## Plan

Steps of about 300 lines or fewer, one PR each:

1. This document.
2. Dynamic HSTS: the header, the profile file, the upgrade in navigation, fetches and redirects.
3. The preload table and its build script.
4. CRL parse and signature check in `bare-tls`.
5. The CRL cache and the fetch, connected to verification.
6. The sandbox (after the owner's choice).
7. Real-window check: `hsts.badssl.com`, `revoked.badssl.com`, and a test file read under the sandbox.

## Out of scope

Certificate transparency, HPKP (Chrome removed it), Expect-CT, the revocation of intermediates in step 5, and a sandbox on Windows and macOS.
