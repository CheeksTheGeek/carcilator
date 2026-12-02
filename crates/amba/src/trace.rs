// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A per-thread digest of the interface pins the protocol monitors see (the bridge and crossbar suites pin it: `tools/mutate/logic.py`, docs/ref/bridges/mutation-report.md).
//! Off unless a test calls [`enable`], so a simulation pays one thread-local flag test per sampled cycle. Every monitor `sample` of the bus families calls [`note`] with the
//! pins of the cycle; a bridge or crossbar whose behaviour changes in any cycle of the pinned scenarios changes the digest ([`check`] fails with both values).

use std::cell::RefCell;
use std::fmt::{Debug, Write};

thread_local! {
    static CAP: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static RST: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static D: RefCell<Option<(u64, String)>> = const { RefCell::new(None) };
}

/// Start digesting on this thread (resets the digest).
pub fn enable() {
    D.with(|d| *d.borrow_mut() = Some((0xcbf2_9ce4_8422_2325, String::new())));
}

/// Is the digest running on this thread (callers build compact projections only then)?
pub fn on() -> bool {
    D.with(|d| d.borrow().is_some())
}

/// Fold the Debug text of one cycle's pins into the digest (FNV-1a over the bytes).
pub fn note(v: &dyn Debug) {
    D.with(|d| {
        if let Some((h, buf)) = d.borrow_mut().as_mut() {
            buf.clear();
            let _ = write!(buf, "{v:?}");
            for b in buf.bytes() {
                *h = (*h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
            *h = (*h ^ 0xff).wrapping_mul(0x100_0000_01b3);
        }
    });
}

/// The digest so far (0 when not enabled).
pub fn take() -> u64 {
    D.with(|d| d.borrow().as_ref().map_or(0, |x| x.0))
}

/// Fail unless the digest equals `want`.
pub fn check(want: u64) {
    let got = take();
    assert!(got == want, "trace digest of {} is {got:#018x}, pinned {want:#018x}", std::thread::current().name().unwrap_or("?"));
}

/// Reset-in-flight tests: the bridge under test alone is reset for two cycles at cycle `at` (its peers are not), and the drivers stop 600 cycles later.
pub fn reset_bridge_at(at: u64) {
    RST.with(|r| r.set(Some(at)));
}

/// The reset input of the bridge at cycle `cyc` given the driver's own `rn` (true: not in reset).
pub fn br_rst(cyc: u64, rn: bool) -> bool {
    rn && !RST.with(|r| r.get()).is_some_and(|a| cyc >= a && cyc < a + 2)
}

/// The cycle limit of a driver: its own, or the end of a reset-in-flight run.
pub fn limit(n: u64) -> u64 {
    let n = CAP.with(|c| c.get()).map_or(n, |c| n.min(c));
    RST.with(|r| r.get()).map_or(n, |a| n.min(a + 600))
}

/// Sweep tests: every driver stops after `n` cycles (the pins of those cycles are pinned, whether the run would have finished or not).
pub fn cap_cycles(n: u64) {
    CAP.with(|c| c.set(Some(n)));
}

/// The same for a bridge whose reset input is active high.
pub fn br_rst_hi(cyc: u64, rst: bool) -> bool {
    rst || RST.with(|r| r.get()).is_some_and(|a| cyc >= a && cyc < a + 2)
}
