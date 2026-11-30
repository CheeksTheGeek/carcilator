// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use gddr7::bench::*;
use gddr7::*;

fn bench(twck: u32) -> Bench {
    Bench::new(Config::new(twck, Density::Gb16).unwrap())
}

use gddr7::ca::*;
use gddr7::pam3::*;

#[test]
fn write_read_roundtrip() {
    let mut b = bench(143);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, &[]);
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 3, row: 0x123 });
    let cw = c0 + 1 + tm.trcdwr + 1;
    b.col(cw, ColCmd::Wr { bank: 3, col: 5, ap: false });
    let data: [u32; 8] = std::array::from_fn(|i| 0x1234_5678u32.wrapping_mul(i as u32 + 1) ^ 0xa5a5_0000);
    let w = encode_pam3(&data, Md::default(), false);
    b.plan_pam3(cw + lats.wl as i64, &w);
    let cr = cw + lats.wl as i64 + 2 + tm.twtrsb + 4;
    b.col(cr, ColCmd::Rd { bank: 3, col: 5, ap: false });
    b.idle_to(cr + (lats.rl + lats.dqerl) as i64 + 6);
    let rx = b.read_pam3(cr + lats.rl as i64, lats.dqerl as i64).expect("driven");
    assert!(rx.data_ok);
    assert_eq!(rx.data, data);
    let v = b.take_violations();
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
}

#[test]
fn bring_up_is_clean() {
    let mut b = bench(143);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, &[]);
    let v = b.take_violations();
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_eq!(b.dev.state(), St::Normal);
}
