// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Refresh management (4.41): RAAMMT with the REF / RFM decrements (Tables 376-380, MR58/MR59 "defined here" = RAAIMT 32, RAAMMT 96) and tRFM.
use super::*;
use ddr5::command as c;

fn n_(b: &Bench, name: &str) -> i64 {
    b.dev.nck(name)
}

fn fgr(b: &mut Bench) {
    b.mrw(4, 0x11);
    b.idle(60);
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    // 4.41 Table 379: the RAA count of a bank never exceeds RAAMMT (3 x 32 = 96): the 97th ACT without a REF/RFM is the violation
    case!(v, "RAAMMT", [Rule::RAAMMT], |bad| {
        let mut b = ready(x8());
        hammer(&mut b, bank(0, 0), 96 + bad);
        finish(b)
    });
    // REFab decrements every bank by RAAIMT (MR59 OP[7:6] = 00, Table 380): 96 - 32 leaves room for 32 ACTs, not 33
    case!(v, "RAAMMT after REFab (decrement RAAIMT)", [Rule::RAAMMT], |bad| {
        let mut b = ready(x8());
        hammer(&mut b, bank(0, 0), 96);
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let k = n_(&b, "tRFC1");
        gap(&mut b, c0, k);
        hammer(&mut b, bank(0, 0), 32 + bad);
        finish(b)
    });
    case!(v, "RAAMMT after RFMab (decrement RAAIMT)", [Rule::RAAMMT], |bad| {
        let mut b = ready(x8());
        hammer(&mut b, bank(0, 0), 96);
        let c0 = b.cyc;
        b.cmd1(c::enc_rfmab());
        let k = n_(&b, "tRFC1");
        gap(&mut b, c0, k);
        hammer(&mut b, bank(0, 0), 32 + bad);
        finish(b)
    });
    // RFMsb(BA) decrements only the banks with that bank address, in every bank group
    case!(v, "RAAMMT after RFMsb (same bank address)", [Rule::RAAMMT], |bad| {
        let mut b = ready(x8());
        hammer(&mut b, bank(0, 1), 96);
        hammer(&mut b, bank(2, 1), 96);
        let c0 = b.cyc;
        b.cmd1(c::enc_rfmsb(1));
        let k = n_(&b, "tRFCsb");
        gap(&mut b, c0, k);
        hammer(&mut b, bank(0, 1), 32);
        hammer(&mut b, bank(2, 1), 32 + bad);
        finish(b)
    });
    case!(v, "RAAMMT: RFMsb of another bank address does not decrement", [Rule::RAAMMT], |bad| {
        let mut b = ready(x8());
        hammer(&mut b, bank(0, 1), 96);
        let c0 = b.cyc;
        b.cmd1(c::enc_rfmsb(if bad == 0 { 1 } else { 2 }));
        let k = n_(&b, "tRFCsb");
        gap(&mut b, c0, k);
        hammer(&mut b, bank(0, 1), 1);
        finish(b)
    });
    // FGR mode: RAAIMT is 16 (Table 376) and RAAMMT 6 x 16 = 96; REFsb decrements the bank address by 16 (Table 380 with RAAIMT)
    case!(v, "RAAMMT after REFsb (FGR, decrement RAAIMT = 16)", [Rule::RAAMMT], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        hammer(&mut b, bank(0, 0), 96);
        let c0 = b.cyc;
        b.cmd1(c::enc_refsb(0, false, true));
        let k = n_(&b, "tRFCsb");
        gap(&mut b, c0, k);
        hammer(&mut b, bank(0, 0), 16 + bad);
        finish(b)
    });
    // MR59 OP[7:6] = 01: REF decrements by RAAIMT x 0.5 = 16
    case!(v, "RAAMMT after REFab (MR59 decrement RAAIMT x 0.5)", [Rule::RAAMMT], |bad| {
        let mut b = ready_opt(x8(), ddr5::Options { mr59: 0x40, ..ddr5::Options::default() });
        hammer(&mut b, bank(0, 0), 96);
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let k = n_(&b, "tRFC1");
        gap(&mut b, c0, k);
        hammer(&mut b, bank(0, 0), 16 + bad);
        finish(b)
    });
    // Table 378: the busy time of an RFM command is tRFM = tRFC
    case!(v, "tRFM (RFMab)", [Rule::tRFM], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_rfmab());
        let k = n_(&b, "tRFC1");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tRFM (RFMab, FGR tRFM2)", [Rule::tRFM], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        let c0 = b.cyc;
        b.cmd1(c::enc_rfmab());
        let k = n_(&b, "tRFC2");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tRFM (RFMsb)", [Rule::tRFM], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_rfmsb(0));
        let k = n_(&b, "tRFCsb");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    v
}
