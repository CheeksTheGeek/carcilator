// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM3 (c): the rules whose half-cycle limit is ODD at some data rates, at 7.6 Gb/s (tCK 528 ps): there a one-half-cycle error of the
//! limit is observable by rising-edge commands. (At 6.4 Gb/s those limits are even and a -1 mutant is equivalent, see mutation-report.md.)
#![allow(clippy::field_reassign_with_default)]
#[macro_use]
mod common;
use common::*;
use hbm3::command::BankAddr;
use hbm3::{Config, Rule};

fn k(pc: u8, sid: u8, ba: u8) -> BankAddr {
    bank(pc, sid, ba)
}

fn rdy76() -> Bench {
    let mut b = Bench::new(Config::new(76, 528, 16, 8).unwrap());
    b.mr.wr = 28;
    b.mr.ras = 58;
    b.init();
    b
}

fn pd(b: &mut Bench, p: u64, e: u64, sr: bool) {
    if sr {
        b.sre(p);
    } else {
        b.pde(p);
    }
    for hc in p + 2..e {
        let hold = hc - p < b.ch.limit_hc(Rule::tCPDED).unwrap();
        b.row_beat(hc, if hold { 0b1010 } else { 0b1110 });
    }
    b.row_beat(e, 0b1111);
}

#[test]
fn limits_are_odd_at_7_6_gbps() {
    let b = rdy76();
    for r in [Rule::tXP, Rule::tPD, Rule::tCKSR, Rule::tCPDED, Rule::tXSMRS] {
        assert_eq!(lim(&b, r) % 2, 1, "{} = {}", r.name(), lim(&b, r));
    }
    b.assert_clean();
}

chk!(t_pd_76, Rule::tPD, [], |bad| {
    let mut b = rdy76();
    let p = b.cur;
    let e = p + pick(lim(&b, Rule::tPD), bad, 0);
    pd(&mut b, p, e, false);
    fin(&mut b, e + 60);
    b
});

chk!(t_cksr_76, Rule::tCKSR, [], |bad| {
    let mut b = rdy76();
    let p = b.cur;
    let e = p + pick(lim(&b, Rule::tCKSR), bad, 0);
    pd(&mut b, p, e, true);
    fin(&mut b, e + 60);
    b
});

chk!(t_xp_76, Rule::tXP, [], |bad| {
    let mut b = rdy76();
    let p = b.cur;
    let e = p + 50;
    pd(&mut b, p, e, false);
    let g = pick(lim(&b, Rule::tXP), bad, 0);
    b.act(e + g, k(0, 0, 0), 1);
    fin(&mut b, e + g + 60);
    b
});

chk!(t_xsmrs_76, Rule::tXSMRS, [], |bad| {
    let mut b = rdy76();
    let p = b.cur;
    let e = p + 50;
    pd(&mut b, p, e, true);
    let g = pick(lim(&b, Rule::tXSMRS), bad, 0);
    b.mrs(e + g, 3, 28);
    fin(&mut b, e + g + 60);
    b
});

chk!(t_cpded_76, Rule::tCPDED, [], |bad| {
    let mut b = rdy76();
    let p = b.cur;
    pd(&mut b, p, p + 50, false);
    if bad {
        b.row_beat(p + lim(&b, Rule::tCPDED) - 1, 0b1110);
    }
    fin(&mut b, p + 100);
    b
});

chk!(t_rp_76, Rule::tRP, [], |bad| {
    // PRE on a rising edge: tRP = 2 x RU(14 ns / 528 ps) - 1 half cycles here
    let mut b = rdy76();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let p = a + 2 + 140;
    b.pre(p, bk);
    let g = pick(lim(&b, Rule::tRP), bad, 0);
    b.act(p + g - 2, bk, 2);
    fin(&mut b, p + g + 30);
    b
});
