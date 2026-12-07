// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode register / MPC / Vref command spacing and register-value rules (3.4 Table 20, 3.5, 4.15.3, 4.24-4.25).
use super::*;
use ddr5::command as c;
use ddr5::mr::{MR13_TABLE, RTP_CODES, WR_CODES};

fn act_after(b: &mut Bench, c0: i64, k: i64) {
    gap(b, c0, k);
    b.act(bank(0, 0), 5);
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tMRW", [Rule::tMRW], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mrw(10, 0x2d);
        let k = n(&b, "tMRW");
        gap(&mut b, c0, k - bad);
        b.mrw(14, 0);
        finish(b)
    });
    case!(v, "tMRD", [Rule::tMRD], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mrw(10, 0x2d);
        let k = n(&b, "tMRD");
        act_after(&mut b, c0, k - bad);
        finish(b)
    });
    case!(v, "tMRR", [Rule::tMRR], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mrr(8);
        let k = n(&b, "tMRR");
        act_after(&mut b, c0, k - bad);
        finish(b)
    });
    case!(v, "tMPC_Delay", [Rule::tMPC_Delay], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(ddr5::command::mpc::START_OSC);
        let k = n(&b, "tMPC_Delay");
        act_after(&mut b, c0, k - bad);
        finish(b)
    });
    case!(v, "tVrefCA_Delay", [Rule::tVrefCA_Delay], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_vref_ca(0x20));
        let k = n(&b, "tVrefCA_Delay");
        act_after(&mut b, c0, k - bad);
        finish(b)
    });
    case!(v, "tVrefCS_Delay", [Rule::tVrefCS_Delay], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.cmd1(c::enc_vref_cs(0x20));
        let k = n(&b, "tVrefCS_Delay");
        act_after(&mut b, c0, k - bad);
        finish(b)
    });
    // bad = 1: the register is written with a row open (3.4 Table 20 note 1)
    case!(v, "MRW(all banks idle)", [Rule::mr_all_idle], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        if bad == 0 {
            b.idle(n(&b, "tRAS") + 2);
            b.pre(bank(0, 0));
            b.idle(n(&b, "tRP"));
        } else {
            b.idle(n(&b, "tRCD"));
        }
        b.mrw(10, 0x2d);
        finish(b)
    });
    case!(v, "MR(reserved) read-only register", [Rule::mr_reserved], |bad| {
        let mut b = ready(x8());
        b.mrw(if bad == 1 { 11 } else { 10 }, 0x2d);
        finish(b)
    });
    case!(v, "MR(reserved) MR0 CL code", [Rule::mr_reserved], |bad| {
        let mut b = ready(x8());
        // code 22 (CL 66) is the last defined, 23 is reserved (3.5.2 Table 26)
        b.mrw(0, (22 + bad as u8) << 2);
        finish(b)
    });
    case!(v, "MR(CL)", [Rule::mr_cl], |bad| {
        let mut b = ready(x8());
        let cl = b.dev.config().bin_cl() as u8;
        b.mrw(0, ((cl - 22) / 2 - bad as u8) << 2);
        finish(b)
    });
    case!(v, "MR(WR)", [Rule::mr_wr], |bad| {
        let mut b = ready(x8());
        let need = n(&b, "tWR");
        let ok = WR_CODES.iter().position(|&c| c >= need).unwrap();
        let rtp = RTP_CODES.iter().position(|&c| c >= n(&b, "tRTP")).unwrap();
        b.mrw(6, (ok as u8 - bad as u8) | ((rtp as u8) << 4));
        finish(b)
    });
    case!(v, "MR(tRTP)", [Rule::mr_rtp], |bad| {
        let mut b = ready(x8());
        let wr = WR_CODES.iter().position(|&c| c >= n(&b, "tWR")).unwrap();
        let ok = RTP_CODES.iter().position(|&c| c >= n(&b, "tRTP")).unwrap();
        b.mrw(6, wr as u8 | ((ok as u8 - bad as u8) << 4));
        finish(b)
    });
    case!(v, "MR(tCCD_L)", [Rule::mr_tccd_l], |bad| {
        let mut b = ready(x8());
        let ok = MR13_TABLE.iter().position(|&(l, _, _)| l >= n(&b, "tCCD_L")).unwrap();
        b.mrw(13, ok as u8 - bad as u8);
        finish(b)
    });
    case!(v, "MR(combination) DM on x4", [Rule::mr_combination], |bad| {
        let mut b = ready(cfg(Width::X4, 4800, 'B'));
        b.mrw(5, if bad == 1 { 0x20 } else { 0 });
        finish(b)
    });
    case!(v, "MR(combination) write CRC with DM", [Rule::mr_combination], |bad| {
        let mut b = ready(x8());
        b.mrw(5, 0x20);
        b.idle(60);
        b.mrw(50, if bad == 1 { 2 } else { 0 });
        finish(b)
    });
    v
}
