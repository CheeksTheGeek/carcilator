// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
mod common;
use common::ctl::*;
use common::*;
use gddr6::command::{Cmd, WKind};
use gddr6::Density;

fn show(v: &[gddr6::Violation]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn smoke_write_read() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let tim = b.dev.timings().clone();
    let a = b.issue(0, Cmd::Act { bank: 1, row: 0x123 });
    let w = a + tim.nck("tRCDWR") as u64 * b.tck;
    let w = b.issue_at(0, Cmd::Wr { kind: WKind::Wom, bank: 1, col: 5, ap: false, ce: true }, w);
    let data: [u16; 16] = std::array::from_fn(|k| 0x1000 + k as u16 * 0x0101);
    b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
    let r = w + (WL as u64 + 2 + 10 + tim.nck("tWTRL") as u64 + 2) * b.tck;
    let r = b.issue_at(0, Cmd::Rd { bank: 1, col: 5, ap: false, ce: true }, r);
    b.run_until(r + (RL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let rd = b.read_burst(0, r, RL);
    for k in 0..16 {
        assert_eq!(rd[k], (data[k], 0, 3), "beat {k}");
    }
}
