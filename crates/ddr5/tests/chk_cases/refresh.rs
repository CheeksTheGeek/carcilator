// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Refresh (4.13): tRFC1/2/sb, tREFSBRD, REFsb mode, postpone and burst limits.
use super::*;
use ddr5::command as c;

fn fgr(b: &mut Bench) {
    b.mrw(4, 0x11);
    b.idle(60);
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tRFC1", [Rule::tRFC1], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let k = n(&b, "tRFC1");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tRFC2", [Rule::tRFC2], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let k = n(&b, "tRFC2");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tRFCsb", [Rule::tRFCsb], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        let c0 = b.cyc;
        b.cmd1(c::enc_refsb(0, false, true));
        let k = n(&b, "tRFCsb");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tREFSBRD (ACT to another bank)", [Rule::tREFSBRD], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        let c0 = b.cyc;
        b.cmd1(c::enc_refsb(0, false, true));
        let k = n(&b, "tREFSBRD");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 1), 5);
        finish(b)
    });
    case!(v, "tREFSBRD (REFsb to REFsb)", [Rule::tREFSBRD], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        let c0 = b.cyc;
        b.cmd1(c::enc_refsb(0, false, true));
        let k = n(&b, "tREFSBRD");
        gap(&mut b, c0, k - bad);
        b.cmd1(c::enc_refsb(1, false, true));
        finish(b)
    });
    case!(v, "REFsb(mode)", [Rule::refsb_mode], |bad| {
        let mut b = ready(x8());
        if bad == 0 {
            fgr(&mut b);
        }
        b.cmd1(c::enc_refsb(0, false, true));
        finish(b)
    });
    // 4.13.6: normal mode 5 x tREFI1 (3.9 us) between refreshes; the check fires on the first command after the limit
    case!(v, "tREFI(postpone) normal", [Rule::tREFI_postpone], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let lim = 5 * 3_900_000 / b.tck;
        gap(&mut b, c0, lim + bad);
        b.cmd1(c::enc_refab(false, true));
        finish(b)
    });
    // FGR: 9 x tREFI2 (1.95 us) and at most 9 REFab in one tREFI2 window (4.13.6)
    case!(v, "tREFI(postpone) FGR", [Rule::tREFI_postpone], |bad| {
        let mut b = ready(x8());
        fgr(&mut b);
        let c0 = b.cyc;
        b.cmd1(c::enc_refab(false, true));
        let lim = 9 * 1_950_000 / b.tck;
        gap(&mut b, c0, lim + bad);
        b.cmd1(c::enc_refab(false, true));
        finish(b)
    });
    case!(v, "tREFI(burst)", [Rule::tREFI_burst], |bad| {
        let mut b = ready(x8());
        for _ in 0..5 + bad {
            let c0 = b.cyc;
            b.cmd1(c::enc_refab(false, true));
            let k = n(&b, "tRFC1");
            gap(&mut b, c0, k);
        }
        finish(b)
    });
    v
}
