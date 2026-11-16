// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Remap the executable text of the running binary onto transparent huge pages (lane v8-xlive).
//!
//! A generated model runs a megabyte of hot code spread over about 500 4 KB pages: the instruction TLB misses
//! (2.2 M second-level misses on VeeR-EL2 at the LRM default) are a few percent of its cycles. The kernel cannot back
//! a file's text with huge pages unless it was built for it, so the model does it itself, once, before it spawns
//! its thread: the 2 MB-aligned part of the text mapping is copied into an anonymous mapping that asked for huge pages
//! (`MADV_HUGEPAGE`, which `enabled=madvise` allows an unprivileged process) and moved over the original with
//! `mremap(MREMAP_FIXED)`, which replaces the old pages at the same address in one step: the code does not move, so
//! nothing in it needs fixing up, and the function that does this keeps running through the replacement.
//!
//! Which part of the text is replaced (lane v9-xfoot): the 2 MB-aligned part of the text mapping, plus the unaligned head and tail
//! when the 2 MB page they would fall in holds nothing else: a generated binary linked with `-z max-page-size=0x200000` (the
//! generator's `build.rs` does it for big designs) is loaded at a 2 MB-aligned base and has a 2 MB hole in front of its text
//! and behind it, so the whole text, not a window whose size depends on where ASLR put the binary, is backed by huge pages.
//!
//! Needs no privilege and no system setting. Best effort: any step that fails leaves the text as it was (a kernel
//! without THP, `enabled=never`, no free 2 MB page). Linux x86-64 only. `CARC_NO_HUGE_TEXT=1` (run time) skips it.

/// Remap the text; true when the mapping was replaced. `CARC_HUGE_TEXT_LOG=1` (run time) says what happened.
pub fn remap() -> bool {
    if std::env::var_os("CARC_NO_HUGE_TEXT").is_some() {
        return false;
    }
    let log = std::env::var_os("CARC_HUGE_TEXT_LOG").is_some();
    let r = imp();
    if log {
        eprintln!("carc huge text: {r:?}");
    }
    r.is_ok()
}

/// The state a model keeps on its simulation thread's stack (`World`, moved there by value) is touched by every cluster: a design
/// whose state is tens of megabytes on 4 KB pages misses the first-level data TLB 75 M times in a BlackParrot 1x1 run (1.4 % of its
/// cycles), and its lines are spread over the second-level cache's sets by the allocation of its pages (lane v9-bp1). The generated
/// `main` asks for huge pages for the range of the thread's stack where the state will be, before it runs the model (`real_main`
/// puts it there at entry): `madvise(MADV_HUGEPAGE)` on the part of the stack mapping below the caller. Best effort, no privilege;
/// states under [`STATE_MIN`] bytes are left as they are. `CARC_NO_HUGE_STATE=1` (run time) skips it, at generation time leaves
/// the call out. `CARC_HUGE_TEXT_LOG=1` says what happened.
pub fn advise_state(state_bytes: usize) -> bool {
    if state_bytes < STATE_MIN || std::env::var_os("CARC_NO_HUGE_STATE").is_some() {
        return false;
    }
    let r = imp_state(state_bytes);
    if std::env::var_os("CARC_HUGE_TEXT_LOG").is_some() {
        eprintln!("carc huge state: {r:?}");
    }
    r.is_ok()
}

/// The smallest state (bytes) that is worth huge pages: under it the pages are a few dozen and the TLB holds them.
pub const STATE_MIN: usize = 8 << 20;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn imp_state(state_bytes: usize) -> Result<usize, &'static str> {
    const PAGE: usize = 4096;
    // the state moves through `World::new`, `make` and into `real_main`'s frame: three copies at most, one per frame
    let span = state_bytes.saturating_mul(3).saturating_add(16 << 20);
    // SAFETY: the attribute object is initialised by `pthread_getattr_np` before it is read and destroyed after; `madvise` of
    // `MADV_HUGEPAGE` changes how the kernel backs the pages of the range, never their content, and fails on an unmapped one.
    unsafe {
        let mut attr: libc::pthread_attr_t = std::mem::zeroed();
        if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
            return Err("pthread_getattr_np failed");
        }
        let mut base: *mut libc::c_void = std::ptr::null_mut();
        let mut size = 0usize;
        let ok = libc::pthread_attr_getstack(&attr, &mut base, &mut size) == 0;
        libc::pthread_attr_destroy(&mut attr);
        if !ok {
            return Err("pthread_attr_getstack failed");
        }
        let probe = 0u8;
        let sp = std::ptr::addr_of!(probe) as usize;
        let lo_stack = (base as usize).div_ceil(PAGE) * PAGE;
        let hi = sp / PAGE * PAGE;
        if hi <= lo_stack {
            return Err("no stack below");
        }
        let lo = (hi.saturating_sub(span).div_ceil(PAGE) * PAGE).max(lo_stack);
        if libc::madvise(lo as *mut libc::c_void, hi - lo, libc::MADV_HUGEPAGE) != 0 {
            if std::env::var_os("CARC_HUGE_TEXT_LOG").is_some() {
                eprintln!(
                    "carc huge state: madvise({lo:#x}, {}) {}",
                    hi - lo,
                    std::io::Error::last_os_error()
                );
            }
            return Err("madvise(MADV_HUGEPAGE) failed");
        }
        Ok(hi - lo)
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn imp_state(_state_bytes: usize) -> Result<usize, &'static str> {
    Err("not Linux x86-64")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn imp() -> Result<usize, &'static str> {
    let me = imp as *const () as usize;
    let maps = std::fs::read_to_string("/proc/self/maps").map_err(|_| "no /proc/self/maps")?;
    let mut range = None;
    for l in maps.lines() {
        let mut it = l.split_whitespace();
        let (Some(span), Some(perms)) = (it.next(), it.next()) else {
            continue;
        };
        let Some((a, b)) = span.split_once('-') else {
            continue;
        };
        let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else {
            continue;
        };
        if perms.starts_with("r-x") && (a..b).contains(&me) {
            range = Some((a, b));
            break;
        }
    }
    let (a, b) = range.ok_or("no text mapping")?;
    let mut others = Vec::new();
    for l in maps.lines() {
        if let Some((x, y)) = l.split_whitespace().next().and_then(parse_span)
            && (x, y) != (a, b)
        {
            others.push((x, y));
        }
    }
    let (lo, hi) = plan(a, b, &others).ok_or("text smaller than a huge page")?;
    // SAFETY: the range is part of the process's own text (plus holes nothing maps), replaced by a copy of itself (see `replace`).
    unsafe {
        replace_part(
            lo,
            hi - lo,
            a.max(lo),
            b.min(hi),
            libc::PROT_READ | libc::PROT_EXEC,
        )
    }
    .map(|()| hi - lo)
}

fn parse_span(span: &str) -> Option<(usize, usize)> {
    let (a, b) = span.split_once('-')?;
    Some((
        usize::from_str_radix(a, 16).ok()?,
        usize::from_str_radix(b, 16).ok()?,
    ))
}

/// The 2 MB-aligned range `[lo, hi)` to move onto huge pages for the text mapping `[a, b)`, given every other mapping of
/// the process: the aligned part inside the text, widened to the enclosing 2 MB boundary on a side where no other mapping
/// intersects the widening (a hole). `None` when no 2 MB page results.
#[doc(hidden)]
#[must_use]
pub fn plan(a: usize, b: usize, others: &[(usize, usize)]) -> Option<(usize, usize)> {
    const HP: usize = 2 << 20;
    let free = |x: usize, y: usize| x >= y || others.iter().all(|&(s, e)| e <= x || s >= y);
    let down = a / HP * HP;
    let lo = if down < a && free(down, a) {
        down
    } else {
        a.div_ceil(HP) * HP
    };
    let up = b.div_ceil(HP) * HP;
    let hi = if up > b && free(b, up) {
        up
    } else {
        b / HP * HP
    };
    (hi > lo).then_some((lo, hi))
}

/// Replace the 2 MB-aligned range `[lo, lo + len)` by a copy of itself on huge pages, protection `prot`, at the same address.
///
/// # Safety
/// The range must be mapped, 2 MB aligned at both ends, and nothing may depend on it being the same pages afterwards (a
/// pointer into it stays valid: the address and the bytes are the same). Code may run from it while it is replaced.
#[doc(hidden)]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub unsafe fn replace(lo: usize, len: usize, prot: i32) -> Result<(), &'static str> {
    // SAFETY: the whole range is the live part; the caller's contract is that of `replace_part`.
    unsafe { replace_part(lo, len, lo, lo + len, prot) }
}

/// [`replace`] for a range of which only `[live_lo, live_hi)` is mapped (the rest is a hole): the hole comes back as zero bytes.
///
/// # Safety
/// As [`replace`], and `[lo, lo + len)` minus `[live_lo, live_hi)` must be unmapped (the remap puts new pages there).
#[doc(hidden)]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub unsafe fn replace_part(
    lo: usize,
    len: usize,
    live_lo: usize,
    live_hi: usize,
    prot: i32,
) -> Result<(), &'static str> {
    const HP: usize = 2 << 20;
    // `MADV_COLLAPSE` (Linux 6.1): make the huge pages now, when the faults above could not get them
    const MADV_COLLAPSE: i32 = 25;
    // SAFETY: the mappings are anonymous or the range handed in; the copy moves the same bytes to the same address.
    unsafe {
        let raw = libc::mmap(
            std::ptr::null_mut(),
            len + HP,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        if raw == libc::MAP_FAILED {
            return Err("mmap failed");
        }
        let raw_a = raw as usize;
        let tmp = raw_a.div_ceil(HP) * HP;
        let fail = |why: &'static str| {
            libc::munmap(raw, len + HP);
            Err(why)
        };
        if libc::madvise(tmp as *mut libc::c_void, len, libc::MADV_HUGEPAGE) != 0 {
            return fail("madvise(MADV_HUGEPAGE) failed");
        }
        std::ptr::copy_nonoverlapping(
            live_lo as *const u8,
            (tmp + (live_lo - lo)) as *mut u8,
            live_hi - live_lo,
        );
        // the faults above got 4 KB pages when no 2 MB page was free at that moment (best effort, errors ignored)
        let _ = libc::madvise(tmp as *mut libc::c_void, len, MADV_COLLAPSE);
        if libc::mprotect(tmp as *mut libc::c_void, len, prot) != 0 {
            return fail("mprotect failed");
        }
        let r = libc::mremap(
            tmp as *mut libc::c_void,
            len,
            len,
            libc::MREMAP_MAYMOVE | libc::MREMAP_FIXED,
            lo as *mut libc::c_void,
        );
        if r == libc::MAP_FAILED {
            return fail("mremap failed");
        }
        // the unused head and tail of the reservation
        if tmp > raw_a {
            libc::munmap(raw, tmp - raw_a);
        }
        let tail = raw_a + len + HP - (tmp + len);
        if tail > 0 {
            libc::munmap((tmp + len) as *mut libc::c_void, tail);
        }
    }
    Ok(())
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn imp() -> Result<usize, &'static str> {
    Err("not Linux x86-64")
}
