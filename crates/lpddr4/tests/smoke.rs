// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Smoke test: power-up, mode registers, write, read back, no violations.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
mod common;
use common::*;

#[test]
fn write_read_back() {
    let mut b = Bench::new(3200, 8, 2);
    b.power_up();
    b.set_latency(0);
    b.assert_clean();
    let a = b.cmd(0, &act(0, 5));
    let trcd = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &wr(0, 0, false, false), a + trcd);
    let data: Vec<(u16, u8)> = (0..16).map(|i| (0x0111 * (i as u16 + 1), 0)).collect();
    b.drive_write(0, w, &data, 0);
    b.idle(60);
    b.assert_clean();
    let r = b.cmd(0, &rd(0, 0, false, false));
    let t0 = b.edge(r);
    b.idle(80);
    let beats = b.read_beats(0, t0);
    assert_eq!(beats.len(), 16, "{beats:?}");
    for (i, x) in beats.iter().enumerate() {
        assert_eq!(x.0, 0x0111 * (i as u16 + 1), "beat {i}");
        assert_eq!(x.1, 0);
    }
    b.assert_clean();
}
