// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Read/write turnaround, write recovery, burst-length spacing (4.7.4 Tables 252-257, MR6).
use super::*;

/// Two open banks (bank(0,0) and `second`), time-aligned so that column commands are legal.
fn two_open(b: &mut Bench, second: ddr5::BankAddr) {
    b.act(bank(0, 0), 5);
    b.idle(n(b, "tRRD_L(1K)").max(n(b, "tRRD_S(1K)")));
    b.act(second, 5);
    b.idle(n(b, "tRCD") + 2);
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tWR", [Rule::tWR], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        // 4.7 Fig 39: precharge after write data end (WL + BL/2) + tWR
        let k = b.dev.wl() + 8 + n(&b, "tWR");
        gap(&mut b, c0, k - bad);
        b.pre(bank(0, 0));
        finish(b)
    });
    case!(v, "tRTP", [Rule::tRTP], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRAS") + 2);
        let c0 = b.cyc;
        b.rd(bank(0, 0), 0, false, false);
        let k = n(&b, "tRTP");
        gap(&mut b, c0, k - bad);
        b.pre(bank(0, 0));
        finish(b)
    });
    case!(v, "tWTR_S", [Rule::tWTR_S], |bad| {
        let mut b = ready(x8());
        two_open(&mut b, bank(1, 0));
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        let k = b.dev.wl() + 8 + n(&b, "tWTR_S");
        gap(&mut b, c0, k - bad);
        b.rd(bank(1, 0), 0, false, false);
        finish(b)
    });
    case!(v, "tWTR_L", [Rule::tWTR_L], |bad| {
        let mut b = ready(x8());
        two_open(&mut b, bank(0, 1));
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        let k = b.dev.wl() + 8 + n(&b, "tWTR_L");
        gap(&mut b, c0, k - bad);
        b.rd(bank(0, 1), 0, false, false);
        finish(b)
    });
    case!(v, "tWTRA", [Rule::tWTRA], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        let k = b.dev.wl() + 8 + n(&b, "tWTRA");
        gap(&mut b, c0, k - bad);
        b.rd(bank(0, 0), 0, true, false);
        finish(b)
    });
    case!(v, "tRTW", [Rule::tRTW], |bad| {
        let mut b = ready(x8());
        two_open(&mut b, bank(1, 0));
        let c0 = b.cyc;
        b.rd(bank(0, 0), 0, false, false);
        // Table 252: CL - CWL + RBL/2 + 2 + (tRPST - 0.5 tCK) + tWPRE; defaults: 0.5 tCK postamble excess 0, 2 tCK write preamble
        let k = (b.dev.rl() - b.dev.wl()) + 8 + 2 + 2;
        gap(&mut b, c0, k - bad);
        b.wr(bank(1, 0), 0, false, false, false, &d16(), None);
        finish(b)
    });
    // partial-write / BC8 same bank group -> tCCD_L_WR; plain BL16 on x8 -> tCCD_L_WR2 (Tables 255-256)
    case!(v, "tCCD_L_WR (partial write)", [Rule::tCCD_L_WR], |bad| {
        let mut b = ready(x8());
        two_open(&mut b, bank(0, 1));
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, true, &d16(), None);
        let k = n(&b, "tCCD_L_WR");
        gap(&mut b, c0, k - bad);
        b.wr(bank(0, 1), 0, false, false, true, &d16(), None);
        finish(b)
    });
    case!(v, "tCCD_L_WR2 (plain BL16 x8)", [Rule::tCCD_L_WR2], |bad| {
        let mut b = ready(x8());
        two_open(&mut b, bank(0, 1));
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        let k = n(&b, "tCCD_L_WR2");
        gap(&mut b, c0, k - bad);
        b.wr(bank(0, 1), 0, false, false, false, &d16(), None);
        finish(b)
    });
    // Tables 256-257: the limit relates EVERY two writes of a bank group; a write of another bank group at tCCD_S spacing in between does not reset it
    case!(v, "tCCD_L_WR2 (same bank group, another group between)", [Rule::tCCD_L_WR2], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRRD_S(1K)"));
        b.act(bank(1, 0), 5);
        b.idle(n(&b, "tRRD_L(1K)"));
        b.act(bank(0, 1), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        let (s, k) = (n(&b, "tCCD_S"), n(&b, "tCCD_L_WR2"));
        assert!(k > 2 * s, "the case needs tCCD_L_WR2 > 2 x tCCD_S");
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        gap(&mut b, c0, s);
        b.wr(bank(1, 0), 0, false, false, false, &d16(), None);
        gap(&mut b, c0, k - bad);
        b.wr(bank(0, 1), 0, false, false, false, &d16(), None);
        finish(b)
    });
    // x4 (and a partial write on x8) uses tCCD_L_WR, not tCCD_L_WR2, for the same non-adjacent pair
    case!(v, "tCCD_L_WR (x4, same bank group, another group between)", [Rule::tCCD_L_WR], |bad| {
        let mut b = ready(cfg(Width::X4, 4800, 'B'));
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRRD_S(1K)"));
        b.act(bank(1, 0), 5);
        b.idle(n(&b, "tRRD_L(1K)"));
        b.act(bank(0, 1), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        let (s, k) = (n(&b, "tCCD_S"), n(&b, "tCCD_L_WR"));
        assert!(k > 2 * s, "the case needs tCCD_L_WR > 2 x tCCD_S");
        let d: Vec<u16> = d16().iter().map(|x| x & 0xf).collect();
        b.wr(bank(0, 0), 0, false, false, false, &d, None);
        gap(&mut b, c0, s);
        b.wr(bank(1, 0), 0, false, false, false, &d, None);
        gap(&mut b, c0, k - bad);
        b.wr(bank(0, 1), 0, false, false, false, &d, None);
        finish(b)
    });
    case!(v, "tCCD_L_WR (x8 partial write, same bank group, another group between)", [Rule::tCCD_L_WR], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRRD_S(1K)"));
        b.act(bank(1, 0), 5);
        b.idle(n(&b, "tRRD_L(1K)"));
        b.act(bank(0, 1), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        let (s, k) = (n(&b, "tCCD_S"), n(&b, "tCCD_L_WR"));
        b.wr(bank(0, 0), 0, false, false, true, &d16(), None);
        gap(&mut b, c0, s);
        b.wr(bank(1, 0), 0, false, false, true, &d16(), None);
        gap(&mut b, c0, k - bad);
        b.wr(bank(0, 1), 0, false, false, true, &d16(), None);
        finish(b)
    });
    // the same for WR to RD: the read of bank group 0 is inside tWTR_L of the first write although it is outside tWTR_S of the last one
    case!(v, "tWTR_L (same bank group, another group's write between)", [Rule::tWTR_L], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRRD_S(1K)"));
        b.act(bank(1, 0), 5);
        b.idle(n(&b, "tRRD_L(1K)"));
        b.act(bank(0, 1), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        let (s, wl, l, ws) = (n(&b, "tCCD_S"), b.dev.wl(), n(&b, "tWTR_L"), n(&b, "tWTR_S"));
        assert!(l > ws + s, "the case needs tWTR_L > tWTR_S + tCCD_S");
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        gap(&mut b, c0, s);
        b.wr(bank(1, 0), 0, false, false, false, &d16(), None);
        // data of the first write ends at c0 + WL + 8: the read of the same group may follow tWTR_L later
        gap(&mut b, c0, wl + 8 + l - bad);
        b.rd(bank(0, 1), 0, false, false);
        finish(b)
    });
    case!(v, "tCCD_L_WR (x4 plain BL16)", [Rule::tCCD_L_WR], |bad| {
        let mut b = ready(cfg(Width::X4, 4800, 'B'));
        two_open(&mut b, bank(0, 1));
        let c0 = b.cyc;
        b.wr(bank(0, 0), 0, false, false, false, &d16().iter().map(|x| x & 0xf).collect::<Vec<_>>(), None);
        let k = n(&b, "tCCD_L_WR");
        gap(&mut b, c0, k - bad);
        b.wr(bank(0, 1), 0, false, false, false, &d16().iter().map(|x| x & 0xf).collect::<Vec<_>>(), None);
        finish(b)
    });
    // BL32 (MR0 OP[1:0] = 10): any command after it needs 16 nCK between column commands (4.7.4 Tables 253-257)
    case!(v, "tCCD(BL32)", [Rule::tCCD_BL32], |bad| {
        let mut b = ready(cfg(Width::X4, 4800, 'B'));
        b.mrw(0, (((b.dev.config().bin_cl() as u8 - 22) / 2) << 2) | 2);
        b.idle(50);
        two_open(&mut b, bank(1, 0));
        let c0 = b.cyc;
        // reads: a write one nCK early would also overlap the first write's data on DQ (tDQSS / X), not a rule of this case
        b.rd(bank(0, 0), 0, false, false);
        let k = 16;
        gap(&mut b, c0, k - bad);
        b.rd(bank(1, 0), 0, false, false);
        finish(b)
    });
    v
}
