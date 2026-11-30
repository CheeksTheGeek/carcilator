// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
mod common;
use common::*;
use hbm4::*;

#[test]
fn init_modes_act_wr_rd() {
    let mut h = H::new(cfg(Stack::G24H8, 6400));
    let c = h.init();
    h.run_to_hc(2 * c);
    println!("init viol: {:?}", rules(&h.viol));
    let c = h.setup_modes(c, 6, 20, 0, 0);
    println!("modes viol: {:?} mode={:?}", h.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>(), h.dev.mode());
    let t = h.dev.timings().clone();
    h.act(c, 0, 3, 5);
    let c2 = c + (t.trcdwr / 2) + 2;
    h.wr(c2, 0, 3, 1, false);
    h.write_data(c2, 0, 6, [1, 2, 3, 4, 5, 6, 7, 8], None);
    h.run_to_hc(2 * (c2 + 40));
    println!("viol: {:?}", h.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(h.viol.is_empty());
}
