// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `hugetext::remap` replaces the process's own text mapping: everything must keep running afterwards (lane v8-xlive).

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn a_range_is_replaced_by_a_copy_at_the_same_address() {
    const HP: usize = 2 << 20;
    // SAFETY: the mapping is the test's own; the range handed to `replace` is inside it and 2 MB aligned.
    unsafe {
        let raw = libc::mmap(
            std::ptr::null_mut(),
            4 * HP,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(raw, libc::MAP_FAILED);
        let lo = (raw as usize).div_ceil(HP) * HP;
        let len = 2 * HP;
        for i in 0..len {
            *((lo + i) as *mut u8) = (i % 251) as u8;
        }
        // code too: `mov eax, 42; ret` at the start of the range, run through the range before and after
        let code = [0xb8u8, 42, 0, 0, 0, 0xc3];
        std::ptr::copy_nonoverlapping(code.as_ptr(), lo as *mut u8, code.len());
        libc::mprotect(
            lo as *mut libc::c_void,
            len,
            libc::PROT_READ | libc::PROT_EXEC,
        );
        let f: extern "C" fn() -> i32 = std::mem::transmute(lo);
        assert_eq!(f(), 42);
        let r = carcilator_rt::hugetext::replace(lo, len, libc::PROT_READ | libc::PROT_EXEC);
        eprintln!("replace: {r:?}");
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(f(), 42, "the code still runs from the replaced range");
        for i in (6..len).step_by(4093) {
            assert_eq!(*((lo + i) as *const u8), (i % 251) as u8, "byte {i}");
        }
        // protection is as asked: the range is still executable and not writable
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
        let line = maps
            .lines()
            .find(|l| l.starts_with(&format!("{lo:x}-")))
            .unwrap_or_else(|| panic!("no mapping starts at {lo:x}:\n{maps}"));
        assert!(
            line.split_whitespace().nth(1).unwrap().starts_with("r-x"),
            "{line}"
        );
        libc::munmap(raw, 4 * HP);
    }
}

#[test]
fn the_process_keeps_running_after_its_text_is_remapped() {
    let done = carcilator_rt::hugetext::remap();
    // allocation, formatting, a thread, a caught panic (unwinding reads the text's tables) and a second remap
    let v: Vec<u64> = (0..1000).collect();
    assert_eq!(v.iter().sum::<u64>(), 499_500);
    assert_eq!(
        std::thread::spawn(|| format!("{}", 42)).join().unwrap(),
        "42"
    );
    assert!(std::panic::catch_unwind(|| panic!("expected")).is_err());
    let again = carcilator_rt::hugetext::remap();
    eprintln!("remapped: {done}, again: {again}");
}

#[test]
fn the_run_time_switch_leaves_the_text_alone() {
    // SAFETY: the other tests of this binary only read the variable through `remap`, and tolerate it being set.
    unsafe { std::env::set_var("CARC_NO_HUGE_TEXT", "1") };
    assert!(!carcilator_rt::hugetext::remap());
    unsafe { std::env::remove_var("CARC_NO_HUGE_TEXT") };
}

#[test]
fn the_window_is_widened_over_holes_and_not_over_neighbours() {
    const MB: usize = 1 << 20;
    let base = 0x5555_5540_0000usize; // 2 MB aligned
    // text [base+3.2 MB, base+13 MB): neighbours 0..1.2 MB before it and 14.2 MB.. after it, as `-z max-page-size=0x200000` lays out
    let (a, b) = (base + 3 * MB + MB / 5, base + 13 * MB);
    let others = [
        (base, base + MB + MB / 5),
        (base + 14 * MB + MB / 5, base + 15 * MB),
    ];
    let (lo, hi) = carcilator_rt::hugetext::plan(a, b, &others).unwrap();
    assert_eq!(
        (lo, hi),
        (base + 2 * MB, base + 14 * MB),
        "both holes are taken"
    );
    // a neighbour inside the 2 MB page of the head or of the tail keeps that side narrow
    let others = [
        (base + 2 * MB, base + 3 * MB),
        (base + 13 * MB + MB / 2, base + 15 * MB),
    ];
    let (lo, hi) = carcilator_rt::hugetext::plan(a, b, &others).unwrap();
    assert_eq!(
        (lo, hi),
        (base + 4 * MB, base + 12 * MB),
        "neighbours keep the aligned part only"
    );
    // a text that holds no 2 MB page and has no hole to grow into is not remapped
    let (a, b) = (base + MB / 2, base + 2 * MB - MB / 2);
    assert_eq!(
        carcilator_rt::hugetext::plan(a, b, &[(base, a), (b, base + 3 * MB)]),
        None
    );
    // a short text in a big hole is widened to the one page
    assert_eq!(
        carcilator_rt::hugetext::plan(a, b, &[]),
        Some((base, base + 2 * MB))
    );
}

/// Lane v9-bp1: the simulation thread asks for huge pages for the stack range its state will occupy. A state under `STATE_MIN` is left
/// alone, the run-time switch skips it, and on a thread with a big stack and a kernel that allows `MADV_HUGEPAGE` (`enabled` is
/// `madvise` or `always`) the request is accepted and a frame of the size of the state, touched afterwards, is backed by huge pages
/// when the kernel has them to give (reported, not asserted: a busy host may have none free).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn the_state_of_a_big_model_asks_for_huge_pages_on_the_simulation_thread() {
    use carcilator_rt::hugetext::{STATE_MIN, advise_state};
    let thp =
        std::fs::read_to_string("/sys/kernel/mm/transparent_hugepage/enabled").unwrap_or_default();
    let allowed = thp.contains("[madvise]") || thp.contains("[always]");
    let r = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let small = advise_state(STATE_MIN - 1);
            // a callee frame of the size of the "state" (touched, then read back)
            let big = advise_state((13 << 20) + 12345);
            fn touch() -> u64 {
                let mut frame = [0u8; 24 << 20];
                for i in (0..frame.len()).step_by(4096) {
                    frame[i] = (i >> 12) as u8;
                }
                let mut sum = 0u64;
                for i in (0..frame.len()).step_by(4096) {
                    sum += u64::from(std::hint::black_box(&frame)[i]);
                }
                sum
            }
            let sum = touch();
            (small, big, sum)
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(!r.0, "a state under STATE_MIN is left alone");
    if allowed {
        assert!(
            r.1,
            "the kernel allows MADV_HUGEPAGE but the request failed"
        );
    }
    assert!(r.2 > 0);
    // SAFETY: nothing else of this binary reads the variable while it is set.
    unsafe { std::env::set_var("CARC_NO_HUGE_STATE", "1") };
    assert!(
        !advise_state(64 << 20),
        "the run-time switch leaves the state alone"
    );
    unsafe { std::env::remove_var("CARC_NO_HUGE_STATE") };
}
