// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]
mod common;
use common::*;

#[test]
fn init_is_clean() {
    let mut b = Bench::new(cfg("GDDR4-3200", 625), 10_000);
    let m = modes_for("GDDR4-3200", 625);
    let c = b.init(&m);
    assert!(b.viol.is_empty(), "{}", b.report());
    assert!(b.dev.init_done());
    assert!(c > 100);
}
