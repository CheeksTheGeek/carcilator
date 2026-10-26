// Rust DPI module for t/t_dpi_shortcircuit*.v (port of t_dpi_shortcircuit_c.cpp).
// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

const COUNTERS: usize = 16;
static GLOBAL_COUNT: [AtomicI32; COUNTERS] = [const { AtomicI32::new(0) }; COUNTERS];

pub fn dpii_clear() {
    for c in &GLOBAL_COUNT {
        c.store(0, Relaxed);
    }
}
pub fn dpii_count(idx: i32) -> i32 {
    usize::try_from(idx).ok().and_then(|i| GLOBAL_COUNT.get(i)).map_or(-1, |c| c.load(Relaxed))
}
pub fn dpii_incx(idx: i32, value: bool) -> bool {
    if let Some(c) = usize::try_from(idx).ok().and_then(|i| GLOBAL_COUNT.get(i)) {
        c.fetch_add(1, Relaxed);
    }
    value
}
pub fn dpii_inc0(idx: i32) -> bool {
    dpii_incx(idx, false)
}
pub fn dpii_inc1(idx: i32) -> bool {
    dpii_incx(idx, true)
}
