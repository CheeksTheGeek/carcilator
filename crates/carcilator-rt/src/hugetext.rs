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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn imp() -> Result<usize, &'static str> {
    const HP: usize = 2 << 20;
    let me = imp as usize;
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
    let lo = a.div_ceil(HP) * HP;
    let hi = b / HP * HP;
    if hi <= lo {
        return Err("text smaller than a huge page");
    }
    let len = hi - lo;
    // SAFETY: the mappings are anonymous or the process's own text; the copy is of bytes the process already executes from,
    // moved to the same address, so a return address or a pointer into the text stays valid. Single-threaded at this point.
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
        std::ptr::copy_nonoverlapping(lo as *const u8, tmp as *mut u8, len);
        if libc::mprotect(
            tmp as *mut libc::c_void,
            len,
            libc::PROT_READ | libc::PROT_EXEC,
        ) != 0
        {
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
    Ok(len)
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn imp() -> Result<usize, &'static str> {
    Err("not Linux x86-64")
}
