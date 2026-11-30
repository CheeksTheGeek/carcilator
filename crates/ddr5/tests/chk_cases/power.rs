// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Power down, self refresh, ZQ and DLL (4.9 Table 270, 4.10 Table 272, 4.23 Table 329, 3.5.15 Table 53).
use super::*;
use ddr5::command::{self as c, mpc};

fn pde(b: &mut Bench) {
    b.cmd1(c::enc_pde(false));
}

fn pdx(b: &mut Bench) -> i64 {
    let k = b.cyc;
    b.cycle(true, Some(c::enc_nop()));
    k
}

/// SRE with CS_n low for `len` cycles; returns the cycle after the entry.
fn sre(b: &mut Bench, len: i64) {
    b.multi(c::enc_sre(), len);
}

/// SRX: `k` NOP cycles with CS_n low; returns the cycle of the last one.
fn srx(b: &mut Bench, k: i64) -> i64 {
    let mut last = 0;
    for _ in 0..k {
        last = b.cyc;
        b.cycle(true, Some(c::enc_nop()));
    }
    last
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tPD", [Rule::tPD], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        pde(&mut b);
        let k = n(&b, "tPD");
        gap(&mut b, c0, k - bad);
        pdx(&mut b);
        finish(b)
    });
    case!(v, "tXP", [Rule::tXP], |bad| {
        let mut b = ready(x8());
        pde(&mut b);
        b.idle(n(&b, "tPD"));
        let c0 = pdx(&mut b);
        let k = n(&b, "tXP");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    // tACTPDEN = 2 nCK is exactly the length of the ACT command: a PDE one clock after the ACT would sit in its second cycle,
    // so the limit cannot be missed by one nCK at the pins. Only the positive is run (pos_only).
    case!(v, "tACTPDEN", [Rule::tACTPDEN], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let _ = bad;
        gap(&mut b, c0, 2);
        pde(&mut b);
        finish(b)
    });
    v.last_mut().unwrap().pos_only = true;
    case!(v, "tPRPDEN", [Rule::tPRPDEN], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRAS") + 2);
        let c0 = b.cyc;
        b.pre(bank(0, 0));
        let k = n(&b, "tPRPDEN");
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    case!(v, "tREFPDEN", [Rule::tREFPDEN], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let k = n(&b, "tREFPDEN");
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    // Table 272: RD to PDE = RL + RBL/2 + 1
    case!(v, "tRDPDEN", [Rule::tRDPDEN], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.rd(bank(0, 0), 0, false, false);
        let k = b.dev.rl() + 8 + 1;
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    // WR to PDE = WL + WBL/2 + tWR/tCK + 1
    case!(v, "tWRPDEN", [Rule::tWRPDEN], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        let k = b.dev.wl() + 8 + n(&b, "tWR") + 1;
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    // WRA to PDE = WL + WBL/2 + WR (MR6) + 1
    case!(v, "tWRAPDEN", [Rule::tWRAPDEN], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, true, false, false, &d16(), None);
        let wr = ddr5::mr::WR_CODES.iter().copied().find(|&c| c >= n(&b, "tWR")).unwrap();
        let k = b.dev.wl() + 8 + wr + 1;
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    case!(v, "tMRRPDEN", [Rule::tMRRPDEN], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mrr(8);
        let k = b.dev.rl() + 8 + 1;
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    // tMRWPDEN = tMRD (Table 272): the generic command-after-MRW spacing fires with it
    case!(v, "tMRWPDEN", [Rule::tMRWPDEN, Rule::tMRD], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mrw(10, 0x2d);
        let k = n(&b, "tMRWPDEN");
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    case!(v, "tMPCPDEN", [Rule::tMPCPDEN, Rule::tMPC_Delay], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::START_OSC);
        let k = n(&b, "tMPCPDEN");
        gap(&mut b, c0, k - bad);
        pde(&mut b);
        finish(b)
    });
    case!(v, "tCSL", [Rule::tCSL], |bad| {
        let mut b = ready(x8());
        let k = n(&b, "tCSL");
        sre(&mut b, k - bad);
        b.idle(20);
        srx(&mut b, 3);
        finish(b)
    });
    case!(v, "tCSL_SRexit", [Rule::tCSL_SRexit], |bad| {
        let mut b = ready(x8());
        let k = n(&b, "tCSL");
        sre(&mut b, k);
        b.idle(20);
        srx(&mut b, 3 - bad);
        finish(b)
    });
    case!(v, "tXS", [Rule::tXS], |bad| {
        let mut b = ready(x8());
        let k = n(&b, "tCSL");
        sre(&mut b, k);
        b.idle(20);
        let c0 = srx(&mut b, 3);
        let k = n(&b, "tXS");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tXS_DLL", [Rule::tXS_DLL], |bad| {
        let mut b = ready(x8());
        let k = n(&b, "tCSL");
        sre(&mut b, k);
        b.idle(20);
        let c0 = srx(&mut b, 3);
        let k = n(&b, "tXS");
        gap(&mut b, c0, k);
        b.act(bank(0, 0), 5);
        // reads need the DLL: tXS_DLL (= tDLLK, MR13) after the exit
        let lim = n(&b, "tXS_DLL").max(b.dev.tdllk());
        gap(&mut b, c0, lim - bad);
        b.rd(bank(0, 0), 0, false, false);
        finish(b)
    });
    case!(v, "tDLLK", [Rule::tDLLK], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::DLL_RESET);
        b.idle(n(&b, "tMPC_Delay"));
        b.act(bank(0, 0), 5);
        let k = b.dev.tdllk();
        gap(&mut b, c0, k - bad);
        b.rd(bank(0, 0), 0, false, false);
        finish(b)
    });
    case!(v, "tZQCAL", [Rule::tZQCAL], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::ZQ_START);
        let k = n(&b, "tZQCAL");
        gap(&mut b, c0, k - bad);
        b.mpc(mpc::ZQ_LATCH);
        finish(b)
    });
    case!(v, "tZQLAT", [Rule::tZQLAT], |bad| {
        let mut b = ready(x8());
        b.mpc(mpc::ZQ_START);
        b.idle(n(&b, "tZQCAL") + 2);
        let c0 = b.cyc;
        b.mpc(mpc::ZQ_LATCH);
        let k = n(&b, "tZQLAT");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "ZQ(order)", [Rule::zq_order], |bad| {
        let mut b = ready(x8());
        if bad == 0 {
            b.mpc(mpc::ZQ_START);
            b.idle(n(&b, "tZQCAL") + 2);
        }
        b.mpc(mpc::ZQ_LATCH);
        finish(b)
    });
    v
}
