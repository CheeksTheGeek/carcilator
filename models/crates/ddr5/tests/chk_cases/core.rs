// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bank sequencing, column spacing, activate spacing.
use super::*;

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tRCD", [Rule::tRCD], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRCD");
        gap(&mut b, c0, k - bad);
        b.rd(bank(0, 0), 0, false, false);
        finish(b)
    });
    case!(v, "tRAS", [Rule::tRAS], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRAS");
        gap(&mut b, c0, k - bad);
        b.pre(bank(0, 0));
        finish(b)
    });
    case!(v, "tRP", [Rule::tRP], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRAS") + 10;
        gap(&mut b, c0, k);
        let c1 = b.cyc;
        b.pre(bank(0, 0));
        let k = n(&b, "tRP");
        gap(&mut b, c1, k - bad);
        b.act(bank(0, 0), 6);
        finish(b)
    });
    // tRC = tRAS + tRP in every speed bin, so the two always fire together (docs/ref/ddr5/README.md Resolved)
    case!(v, "tRC", [Rule::tRC, Rule::tRP], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRAS");
        gap(&mut b, c0, k);
        b.pre(bank(0, 0));
        let k = n(&b, "tRC");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 6);
        finish(b)
    });
    case!(v, "tRRD_S", [Rule::tRRD_S], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRRD_S(1K)");
        gap(&mut b, c0, k - bad);
        b.act(bank(1, 0), 5);
        finish(b)
    });
    case!(v, "tRRD_L", [Rule::tRRD_L], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRRD_L(1K)");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 1), 5);
        finish(b)
    });
    case!(v, "tRRD_S x16 2K", [Rule::tRRD_S], |bad| {
        let mut b = ready(cfg(Width::X16, 4800, 'B'));
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        let k = n(&b, "tRRD_S(2K)");
        gap(&mut b, c0, k - bad);
        b.act(bank(1, 0), 5);
        finish(b)
    });
    // tFAW_1K = 32 nCK = 4 x tRRD_S at every grade (timing.toml): the fifth ACT one nCK early is also inside tRRD_S of the fourth
    case!(v, "tFAW x8 1K", [Rule::tFAW, Rule::tRRD_S], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        let s = n(&b, "tRRD_S(1K)");
        for i in 0..4 {
            gap(&mut b, c0, i * s);
            b.act(bank(i as u8, 0), 5);
        }
        let k = n(&b, "tFAW_1K");
        gap(&mut b, c0, k - bad);
        b.act(bank(4, 0), 5);
        finish(b)
    });
    case!(v, "tFAW x16 2K", [Rule::tFAW], |bad| {
        let mut b = ready(cfg(Width::X16, 4800, 'B'));
        let c0 = b.cyc;
        let s = n(&b, "tRRD_S(2K)");
        for i in 0..4 {
            gap(&mut b, c0, i * s);
            b.act(bank(i as u8, 0), 5);
        }
        let k = n(&b, "tFAW_2K");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 1), 5);
        finish(b)
    });
    case!(v, "tCCD_S", [Rule::tCCD_S], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        let s = n(&b, "tRRD_S(1K)");
        b.idle(s);
        b.act(bank(1, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.rd(bank(0, 0), 0, false, false);
        let k = n(&b, "tCCD_S");
        gap(&mut b, c0, k - bad);
        b.rd(bank(1, 0), 0, false, false);
        finish(b)
    });
    case!(v, "tCCD_L", [Rule::tCCD_L], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRRD_L(1K)"));
        b.act(bank(0, 1), 5);
        b.idle(n(&b, "tRCD") + 2);
        let c0 = b.cyc;
        b.rd(bank(0, 0), 0, false, false);
        let k = n(&b, "tCCD_L");
        gap(&mut b, c0, k - bad);
        b.rd(bank(0, 1), 0, false, false);
        finish(b)
    });
    case!(v, "tPPD", [Rule::tPPD], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRRD_S(1K)"));
        b.act(bank(1, 0), 5);
        b.idle(n(&b, "tRAS") + 4);
        let c0 = b.cyc;
        b.pre(bank(0, 0));
        let k = n(&b, "tPPD");
        gap(&mut b, c0, k - bad);
        b.pre(bank(1, 0));
        finish(b)
    });
    v
}
