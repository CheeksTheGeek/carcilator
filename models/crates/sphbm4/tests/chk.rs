// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-SPHBM4: for every rule a negative test (violate the limit by the finest step the pins allow) that must report exactly that
//! rule, and a positive test at exactly the limit that must report nothing. All through the pin-level host driver.
//! `COVERED` lists the rules this suite exercises; tests/catalogue.rs requires every other rule to be in `STRUCTURAL` with its reason.

mod chk_pin;
mod common;
use common::*;
use sphbm4::cmd::*;
use sphbm4::host::R_PDE;
use sphbm4::{Bits, Die, Height, Options, Rule};
use std::sync::OnceLock;

type Case = (Rule, &'static str, Box<dyn Fn(bool) -> Env>);

fn base() -> Env {
    static B: OnceLock<Env> = OnceLock::new();
    B.get_or_init(Env::new).clone()
}

/// The activation tick of an ACT scheduled at start tick `s` is s + 2: schedule so that the activation lands on `t_act`.
fn act_at(e: &mut Env, ch: usize, pc: u8, bank: u32, row: u32, t_act: u64) {
    e.act(ch, t_act - 2, pc, bank, row);
}

fn finish(e: &mut Env, last: u64) -> Env {
    e.run_to(last + 40);
    e.clone()
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $name:expr, |$at:ident| $body:block) => {
            v.push(($rule, $name, Box::new(|$at: bool| -> Env { $body })));
        };
    }
    // ---------------------------------------------------------------- row timings
    case!(Rule::tRCDRD, "ACT to RD", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.trcdrd - if at { 0 } else { 2 };
        e.rd(0, t, 0, 0, 1, false);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tRCDWR, "ACT to WR", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.trcdwr - if at { 0 } else { 2 };
        e.wr(0, t, 0, 0, 1, false, 3);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.wl as u64) }
    });
    case!(Rule::tRAS, "ACT to PRE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.tras - if at { 0 } else { 1 };
        e.pre(0, t, 0, 0);
        finish(&mut e, t)

    });
    case!(Rule::tRAS_max, "row open longer than 9 tREFI", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.tras_max + if at { 0 } else { 2 };
        e.pre(0, t, 0, 0);
        finish(&mut e, t)

    });
    case!(Rule::tRP, "PRE to ACT (rising PRE)", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let p = t0 + l.tras + 10;
        e.pre(0, p, 0, 0);
        let t = p + l.trp - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 8, t);
        finish(&mut e, t)

    });
    case!(Rule::tRP, "PRE on a falling edge to ACT (half-cycle rounding, §6.3.2.4)", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let p = t0 + l.tras + 11; // falling edge
        e.pre(0, p, 0, 0);
        let t = p + l.trp + 1 - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 8, t);
        finish(&mut e, t)

    });
    case!(Rule::tRC, "ACT to ACT same bank", |at| {
        let mut e = Env::with_opts(ov(&[("tRC", 60.0)]));
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        e.pre(0, t0 + l.tras + 4, 0, 0);
        let t = t0 + l.trc - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 8, t);
        finish(&mut e, t)

    });
    case!(Rule::tRRDS, "ACT to ACT different bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.trrds - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 8, 7, t);
        finish(&mut e, t)

    });
    case!(Rule::tRRDL, "ACT to ACT same bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.trrdl - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 1, 7, t);
        finish(&mut e, t)

    });
    case!(Rule::tFAW, "fifth ACT inside tFAW", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        for (i, b) in [0u32, 8, 16, 24].iter().enumerate() {
            act_at(&mut e, 0, 0, *b, 7, t0 + i as u64 * l.trrds);
        }
        let t = t0 + l.tfaw - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 1, 7, t);
        finish(&mut e, t)

    });
    case!(Rule::tPPD, "PRE to PRE same PC", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 8, 7, t0 + l.trrds);
        let p = t0 + l.trrds + l.tras + 4;
        e.pre(0, p, 0, 0);
        let t = p + l.tppd - if at { 0 } else { 1 };
        e.pre(0, t, 0, 8);
        finish(&mut e, t)

    });
    // ---------------------------------------------------------------- column timings
    case!(Rule::tCCDS, "RD to RD different bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 8, 7, t0 + l.trrds);
        let c = t0 + l.trcdrd + l.trrds + 8;
        e.rd(0, c, 0, 0, 1, false);
        let t = c + l.tccds - if at { 0 } else { 2 };
        e.rd(0, t, 0, 8, 2, false);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tCCDS, "WR to WR different bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 8, 7, t0 + l.trrds);
        let c = t0 + l.trcdwr + l.trrds + 8;
        e.wr(0, c, 0, 0, 1, false, 1);
        let t = c + l.tccds - if at { 0 } else { 2 };
        e.wr(0, t, 0, 8, 2, false, 2);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.wl as u64) }
    });
    case!(Rule::tCCDL, "RD to RD same bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 1, 7, t0 + l.trrdl);
        let c = t0 + l.trcdrd + l.trrdl + 8;
        e.rd(0, c, 0, 0, 1, false);
        let t = c + l.tccdl - if at { 0 } else { 2 };
        e.rd(0, t, 0, 1, 2, false);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tCCDR, "RD to RD different SID", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 16, 7, t0 + l.trrds);
        let c = t0 + l.trcdrd + l.trrds + 8;
        e.rd(0, c, 0, 0, 1, false);
        let t = c + l.tccdr - if at { 0 } else { 2 };
        e.rd(0, t, 0, 16, 2, false);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tWTRS, "WR to RD different bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 8, 7, t0 + l.trrds);
        let c = t0 + l.trcdwr + l.trrds + 8;
        e.wr(0, c, 0, 0, 1, false, 5);
        let t = c + 2 * (e.lat.wl as u64 + 2) + l.twtrs - if at { 0 } else { 2 };
        e.rd(0, t, 0, 8, 2, false);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tWTRL, "WR to RD same bank group", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 1, 7, t0 + l.trrdl);
        let c = t0 + l.trcdwr + l.trrdl + 8;
        e.wr(0, c, 0, 0, 1, false, 5);
        let t = c + 2 * (e.lat.wl as u64 + 2) + l.twtrl - if at { 0 } else { 2 };
        e.rd(0, t, 0, 1, 2, false);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tRTW, "RD to WR", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 0, 8, 7, t0 + l.trrds);
        let c = t0 + l.trcdrd + l.trrds + 8;
        e.rd(0, c, 0, 0, 1, false);
        let n = (e.lat.rl + 2 + 1 + 1 - e.lat.wl) as u64 + 1; // (RL + BL/4 - WL + DW_L + DR_L + 0.5) rounded up, nCK
        let t = c + 2 * n - if at { 0 } else { 2 };
        e.wr(0, t, 0, 8, 2, false, 6);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.wl as u64) }
    });
    case!(Rule::tRTP, "RD to PRE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.tras;
        e.rd(0, c, 0, 0, 1, false);
        let t = c + l.trtp - if at { 0 } else { 1 };
        e.pre(0, t, 0, 0);
        { let ll = e.lat; finish(&mut e, t + 2 * ll.rl as u64) }
    });
    case!(Rule::tWR, "WR to PRE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.tras;
        e.wr(0, c, 0, 0, 1, false, 7);
        let t = c + 2 * (e.lat.wl as u64 + 2) + l.twr - if at { 0 } else { 1 };
        e.pre(0, t, 0, 0);
        finish(&mut e, t)

    });
    case!(Rule::tDAL, "RDA to ACT", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + 200;
        e.rd(0, c, 0, 0, 1, true);
        let ap = c + 2 * e.lat.rtp as u64;
        let t = ap + l.trp - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 8, t);
        finish(&mut e, t)

    });
    case!(Rule::tDAL, "WRA to ACT", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + 100;
        e.wr(0, c, 0, 0, 1, true, 9);
        let ap = c + 2 * (e.lat.wl as u64 + 2 + e.lat.wr as u64);
        let t = ap + l.trp - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 8, t);
        finish(&mut e, t)

    });
    case!(Rule::bus_contention, "write data over read data on the shared lanes", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        act_at(&mut e, 0, 1, 0, 7, t0 + 4);
        let c = t0 + l.trcdrd + 8;
        e.rd(0, c, 0, 0, 1, false);
        // PC1 write whose data starts k ticks after the read data would (k = 8: right after the read burst)
        let k = if at { 8 } else { 6 };
        let w = c + 2 * e.lat.rl as u64 - 2 * e.lat.wl as u64 + k;
        e.wr(0, w, 1, 0, 1, false, 4);
        { let ll = e.lat; finish(&mut e, w + 2 * ll.wl as u64) }
    });
    // ---------------------------------------------------------------- mode register set
    case!(Rule::tMRD, "MRS to MRS", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.mrs(0, t0, 9, 0x01);
        let t = t0 + l.tmrd - if at { 0 } else { 2 };
        e.mrs(0, t, 9, 0x01);
        finish(&mut e, t)

    });
    case!(Rule::tMOD, "MRS to ACT", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.mrs(0, t0, 9, 0x01);
        let t = t0 + l.tmod - if at { 0 } else { 2 };
        e.act(0, t, 0, 0, 7);
        finish(&mut e, t)

    });
    case!(Rule::tRDMRS, "RD to MRS", |at| {
        let mut e = Env::with_opts(ov(&[("tRP", 5.0)]));
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.tras;
        e.rd(0, c, 0, 0, 1, false);
        e.pre(0, c + l.trtp, 0, 0);
        let t = c + 2 * (e.lat.rl as u64 + e.lat.pl as u64 + 2) - if at { 0 } else { 2 };
        e.mrs(0, t, 9, 0x01);
        finish(&mut e, t)

    });
    case!(Rule::mr_reserved, "MR0 parity bit", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.mrs(0, t0, 0, if at { 0x04 } else { 0x44 });
        finish(&mut e, t0)

    });
    case!(Rule::mr_wl, "MR1 WL", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.mrs(0, t0, 1, if at { 4 } else { 3 });
        finish(&mut e, t0)

    });
    case!(Rule::mr_rl, "MR2 RL", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.mrs(0, t0, 2, if at { 17 } else { 16 });
        finish(&mut e, t0)

    });
    case!(Rule::mr_wl, "MR1 WL maximum", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.mrs(0, t0, 1, if at { 19 } else { 20 });
        finish(&mut e, t0)
    });
    case!(Rule::mr_rl, "MR2 RL maximum", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.mrs(0, t0, 2, if at { 90 } else { 91 });
        finish(&mut e, t0)
    });
    case!(Rule::mr_wr, "MR3 WR below RU(tWR/tCK)", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.mrs(0, t0, 3, if at { l.twr_ck as u8 } else { l.twr_ck as u8 - 1 });
        finish(&mut e, t0)

    });
    case!(Rule::mr_ras, "MR4 RAS below RU(tRAS/tCK)", |at| {
        let mut e = Env::with(sphbm4::Config::at_period(0, 89_000, Height::H8, Die::Gb32), sphbm4::Options { init_scale: 0.001, ..Default::default() }, &[]);
        let l = e.lim();
        let t0 = e.next + 4;
        e.mrs(0, t0, 4, if at { l.tras_ck as u8 } else { l.tras_ck as u8 - 1 });
        finish(&mut e, t0)

    });
    case!(Rule::mr_rtp, "MR5 RTP below RU(tRTP/tCK)", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.mrs(0, t0, 5, if at { l.trtp_ck as u8 } else { l.trtp_ck as u8 - 1 });
        finish(&mut e, t0)

    });
    // ---------------------------------------------------------------- refresh
    case!(Rule::tRFCab, "REFab to REFab", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.refab(0, t0, 0);
        let t = t0 + l.trfcab - if at { 0 } else { 2 };
        e.refab(0, t, 0);
        finish(&mut e, t)

    });
    case!(Rule::tRFCab, "REFab to ACT", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.refab(0, t0, 0);
        let t = t0 + l.trfcab - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 7, t);
        finish(&mut e, t)

    });
    case!(Rule::tRFCpb, "REFpb to ACT same bank", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.refpb(0, t0, 0, 0);
        let t = t0 + l.trfcpb - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 7, t);
        finish(&mut e, t)

    });
    case!(Rule::tRREFD, "REFpb to REFpb different bank", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.refpb(0, t0, 0, 0);
        let t = t0 + l.trrefd - if at { 0 } else { 2 };
        e.refpb(0, t, 0, 1);
        finish(&mut e, t)

    });
    case!(Rule::refpb_order, "REFpb to the same bank before the round completes", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.refpb(0, t0, 0, 0);
        let t = t0 + l.trfcpb;
        e.refpb(0, t, 0, if at { 1 } else { 0 });
        finish(&mut e, t)

    });
    case!(Rule::tREFI_postpone, "interval between REFab beyond 9 x tREFI", |at| {
        let mut e = base();
        let l = e.lim();
        let epoch = e.h.arm_frame() + 20;
        let t = r2(epoch + 9 * l.trefi) + if at { 0 } else { 2 };
        e.refab(0, t, 0);
        finish(&mut e, t)

    });
    case!(Rule::tREFI_postpone, "more than 9 REFab within one tREFI", |at| {
        let cfg = sphbm4::Config::at_period(2, 62_500, Height::H4, Die::Gb24);
        let mut e = Env::with(cfg, fast_opts(), &[]);
        let l = e.lim();
        let t0 = e.next + 4;
        let n = if at { 9 } else { 10 };
        for i in 0..n {
            e.refab(0, t0 + i as u64 * l.trfcab, 0);
        }
        finish(&mut e, t0 + n as u64 * l.trfcab)

    });
    // ---------------------------------------------------------------- refresh management
    case!(Rule::raa_max, "ACT to a bank at RAAMMT", |at| {
        let mut e = Env::with_opts(Options { rfm: true, ..fast_opts() });
        let l = e.lim();
        let t0 = e.next + 4;
        let n = if at { 96 } else { 97 };
        let mut t = t0;
        for _ in 0..n {
            act_at(&mut e, 0, 0, 0, 7, t);
            e.pre(0, t + l.tras, 0, 0);
            t += l.trc;
        }
        finish(&mut e, t)

    });
    case!(Rule::tDRFM2PRE, "second ACT (DRFM capture) to PRE", |at| {
        let mut e = Env::with(default_cfg(), fast_opts(), &[(0, 0x0C)]);
        let l = e.lim();
        let t0 = e.next + 4;
        e.act_drfm(0, t0 - 2, 0, 0, 7);
        let t1 = t0 + l.trrdl;
        e.act_drfm(0, t1 - 2, 0, 0, 7);
        let p = t1 + l.tdrfm2pre - if at { 0 } else { 1 };
        e.pre(0, p, 0, 0);
        finish(&mut e, p)

    });
    case!(Rule::drfm_act, "DRFM capture ACT to another row", |at| {
        let mut e = Env::with(default_cfg(), fast_opts(), &[(0, 0x0C)]);
        let l = e.lim();
        let t0 = e.next + 4;
        e.act_drfm(0, t0 - 2, 0, 0, 7);
        let t1 = t0 + l.trrdl;
        e.act_drfm(0, t1 - 2, 0, 0, if at { 7 } else { 9 });
        finish(&mut e, t1)

    });
    case!(Rule::tDRFM, "ACT after a DRFMpb inside tDRFM (BRC4)", |at| {
        let o = Options { brc_max: 4, rfm: true, ..fast_opts() };
        let mut e = Env::with(default_cfg(), o, &[(0, 0x0C), (8, 0x80)]);
        let l = e.lim();
        let t0 = e.next + 4;
        e.act_drfm(0, t0 - 2, 0, 0, 7);
        e.pre(0, t0 + l.tras, 0, 0);
        let r = t0 + l.tras + l.trp;
        e.rfmpb(0, r, 0, 0);
        let busy = 2 * l.trrf * 4;
        let t = r + busy - if at { 0 } else { 2 };
        act_at(&mut e, 0, 0, 0, 8, t);
        finish(&mut e, t)

    });
    // ---------------------------------------------------------------- power down
    case!(Rule::tCPDED, "row bus other than PDE inside tCPDED", |at| {
        let mut e = base();
        let l = e.lim();
        let p = e.next + 4;
        e.pde(0, p);
        let x = p + l.tcpded - if at { 0 } else { 1 };
        e.h.raw(0, x, 0, 0b111);
        let ex = p + l.tpd;
        e.pdx(0, ex);
        finish(&mut e, ex)
    });
    case!(Rule::tPD, "minimum power-down duration", |at| {
        let mut e = base();
        let l = e.lim();
        let p = e.next + 4;
        e.pde(0, p);
        let x = p + l.tpd - if at { 0 } else { 2 };
        e.pdx(0, x);
        finish(&mut e, x)

    });
    case!(Rule::tPD_max, "maximum power-down duration", |at| {
        let mut e = base();
        let l = e.lim();
        let p = e.next + 4;
        e.pde(0, p);
        let x = p + l.tpd_max + if at { 0 } else { 2 };
        e.pdx(0, x);
        finish(&mut e, x)

    });
    case!(Rule::tXP, "command after power-down exit", |at| {
        let mut e = base();
        let l = e.lim();
        let p = e.next + 4;
        e.pde(0, p);
        let x = p + l.tpd;
        e.pdx(0, x);
        let t = x + l.txp - if at { 0 } else { 2 };
        e.act(0, t, 0, 0, 7);
        finish(&mut e, t)

    });
    case!(Rule::pd_content, "column bus content during tCPDED", |at| {
        let mut e = base();
        let l = e.lim();
        let p = e.next + 4;
        e.pde(0, p);
        let x = p + l.tcpded - if at { 0 } else { 1 };
        e.h.raw(0, x, R_PDE, 0b000);
        let ex = p + l.tpd;
        e.pdx(0, ex);
        finish(&mut e, ex)
    });
    case!(Rule::tMRSPDE, "MRS to PDE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        e.mrs(0, t0, 9, 0x01);
        let p = t0 + l.tmod - if at { 0 } else { 2 };
        e.pde(0, p);
        e.pdx(0, p + l.tpd + 2);
        finish(&mut e, p + l.tpd + 2)

    });
    case!(Rule::tRDPDE, "RD to PDE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.trcdrd;
        e.rd(0, c, 0, 0, 1, false);
        let p = c + 2 * (e.lat.rl as u64 + e.lat.pl as u64 + 2) - if at { 0 } else { 2 };
        e.pde(0, p);
        e.pdx(0, p + l.tpd + 2);
        finish(&mut e, p + l.tpd + 2)

    });
    case!(Rule::tWRPDE, "WR to PDE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.trcdwr;
        e.wr(0, c, 0, 0, 1, false, 8);
        let p = c + 2 * (e.lat.wl as u64 + e.lat.pl as u64 + 3) + l.twr - if at { 0 } else { 2 };
        e.pde(0, p);
        e.pdx(0, p + l.tpd + 2);
        finish(&mut e, p + l.tpd + 2)

    });
    case!(Rule::tWRAPDE, "WRA to PDE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.trcdwr;
        e.wr(0, c, 0, 0, 1, true, 8);
        let p = c + 2 * (e.lat.wl as u64 + e.lat.pl as u64 + 3 + e.lat.wr as u64) - if at { 0 } else { 2 };
        e.pde(0, p);
        e.pdx(0, p + l.tpd + 2);
        finish(&mut e, p + l.tpd + 2)

    });
    case!(Rule::tPRPDEF, "PRE (falling edge) to PDE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let pre = t0 + l.tras + 1; // falling
        e.pre(0, pre, 0, 0);
        let p = pre + if at { 3 } else { 1 }; // 1.5 nCK = 3 ticks after a falling-edge PRE (an odd tick plus 3 is a rising slot)
        e.pde(0, p);
        e.pdx(0, p + l.tpd + 2);
        finish(&mut e, p + l.tpd + 2)

    });
    // ---------------------------------------------------------------- self refresh
    case!(Rule::tCKSR, "minimum self-refresh duration", |at| {
        let mut e = base();
        let l = e.lim();
        let s = e.next + 4;
        e.sre(0, s);
        let x = s + l.tcksr - if at { 0 } else { 2 };
        e.pdx(0, x);
        finish(&mut e, x)

    });
    case!(Rule::tXS, "ACT after self-refresh exit", |at| {
        let mut e = base();
        let l = e.lim();
        let s = e.next + 4;
        e.sre(0, s);
        let x = s + l.tcksr + 2;
        e.pdx(0, x);
        let t = x + l.txs - if at { 0 } else { 2 };
        e.act(0, t, 0, 0, 7);
        finish(&mut e, t)

    });
    case!(Rule::tXSMRS, "MRS after self-refresh exit", |at| {
        let mut e = base();
        let l = e.lim();
        let s = e.next + 4;
        e.sre(0, s);
        let x = s + l.tcksr + 2;
        e.pdx(0, x);
        let t = x + l.txsmrs - if at { 0 } else { 2 };
        e.mrs(0, t, 9, 0x01);
        finish(&mut e, t)

    });
    case!(Rule::tXSMRSF, "MRS after self-refresh exit with a frequency change", |at| {
        let mut e = base();
        let l = e.lim();
        let s = e.next + 4;
        e.sre(0, s);
        e.run_to(s + 8);
        let cfg = *e.q.cfg();
        e.q.retune(&cfg);
        let x = s + l.tcksr + 2;
        e.pdx(0, x);
        let t = x + l.txsmrsf - if at { 0 } else { 2 };
        e.mrs(0, t, 9, 0x01);
        finish(&mut e, t)

    });
    case!(Rule::tRDSRE, "RD to SRE", |at| {
        let mut e = Env::with_opts(ov(&[("tRP", 5.0)]));
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.tras;
        e.rd(0, c, 0, 0, 1, false);
        e.pre(0, c + l.trtp, 0, 0);
        let s = c + 2 * (e.lat.rl as u64 + e.lat.pl as u64 + 3) - if at { 0 } else { 2 };
        e.sre(0, s);
        e.pdx(0, s + l.tcksr + 2);
        finish(&mut e, s + l.tcksr + 2)

    });
    case!(Rule::tWRSRE, "WR to SRE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.tras;
        e.wr(0, c, 0, 0, 1, false, 8);
        let pre = c + 2 * (e.lat.wl as u64 + 2) + l.twr;
        e.pre(0, pre, 0, 0);
        let s = c + 2 * (e.lat.wl as u64 + e.lat.pl as u64 + 3) + l.twr + 2 * l.trp_ck as u64 - if at { 0 } else { 2 };
        e.sre(0, s);
        e.pdx(0, s + l.tcksr + 2);
        finish(&mut e, s + l.tcksr + 2)

    });
    case!(Rule::tWRASRE, "WRA to SRE", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.tras;
        e.wr(0, c, 0, 0, 1, true, 8);
        let s = c + 2 * (e.lat.wl as u64 + e.lat.pl as u64 + 3 + e.lat.wr as u64) + 2 * l.trp_ck as u64 - if at { 0 } else { 2 };
        e.sre(0, s);
        e.pdx(0, s + l.tcksr + 2);
        finish(&mut e, s + l.tcksr + 2)

    });
    // ---------------------------------------------------------------- state and protocol
    case!(Rule::state, "ACT to an open bank / RD to a closed bank", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let t = t0 + l.trc;
        act_at(&mut e, 0, 0, if at { 8 } else { 0 }, 9, t);
        finish(&mut e, t)

    });
    case!(Rule::cmd_rfu, "reserved row encoding", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.h.raw(0, t0, if at { R_RNOP } else { 0b0111 }, 0b111);
        finish(&mut e, t0)

    });
    case!(Rule::cmd_rfu, "reserved column encoding", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.h.raw(0, t0, R_RNOP, if at { 0b111 } else { 0b011 });
        finish(&mut e, t0)

    });
    case!(Rule::cmd_illegal, "MRS with a command on the row bus", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.mrs(0, t0, 9, 0x01);
        if !at {
            e.pre(0, t0 + 1, 0, 5);
        }
        finish(&mut e, t0)

    });
    case!(Rule::cmd_illegal, "second slot of ACT without R0 = R1 = HIGH", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        e.act(0, t0, 0, 0, 7);
        if !at {
            let (_, p3) = encode_act_tail(7, false);
            let _ = p3;
            e.h.raw(0, t0 + 1, 0, 0b111);
        }
        finish(&mut e, t0 + 2)

    });
    case!(Rule::init_incomplete, "ACT before MR1-MR5 were written", |at| {
        bare(at)
    });
    // ---------------------------------------------------------------- phy
    case!(Rule::X_ca, "unknown CA lane in a frame", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        if !at {
            e.h.ca_x.insert((t0, 3));
        }
        finish(&mut e, t0)

    });
    case!(Rule::FEC_UE, "uncorrectable CA frame", |at| {
        let mut e = base();
        let t0 = e.next + 4;
        // two failing lanes: two symbol errors in each nibble code (uncorrectable for the code, but not every pair is detected: use a pair that is)
        let (a, b, ma, mb) = ue_pair();
        if at {
            e.h.ca_flip.insert((t0, 2), 0xFF); // one failing lane: correctable
        } else {
            e.h.ca_flip.insert((t0, a), ma);
            e.h.ca_flip.insert((t0, b), mb);
        }
        finish(&mut e, t0)

    });
    case!(Rule::X_data, "unknown write data lanes", |at| {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.trcdwr;
        e.wr(0, c, 0, 0, 1, false, 5);
        if !at {
            let ui = e.h.wr_ui(c, e.lat.wl);
            e.h.wr_x.insert((ui, 0));
        }
        { let ll = e.lat; finish(&mut e, c + 2 * ll.wl as u64) }
    });
    case!(Rule::EW_CA, "CA lane transition inside the sampling eye", |at| {
        let mut e = base();
        let ui = e.h.ui_fs as i64;
        let dist0 = ui - 2 * (ui / 4);
        let hw = ui * 350 / 2 / 1000;
        e.h.ca_skew_fs = (dist0 - hw) - if at { 1 } else { 0 };
        let t0 = e.next + 4;
        e.h.ca_flip.insert((t0, 0), 0x55); // a CA lane with transitions on every UI
        finish(&mut e, t0 + 4)

    });
    case!(Rule::EW_DQ, "DQ lane transition inside the sampling eye", |at| {
        let mut e = base();
        let l = e.lim();
        let ui = e.h.ui_fs as i64;
        let dist0 = ui - 2 * (ui / 4);
        let hw = ui * 350 / 2 / 1000;
        let t0 = e.next + 4;
        act_at(&mut e, 0, 0, 0, 7, t0);
        let c = t0 + l.trcdwr;
        e.wr(0, c, 0, 0, 1, false, 0x55);
        e.h.data_skew_fs = (dist0 - hw) - if at { 1 } else { 0 };
        { let ll = e.lat; finish(&mut e, c + 2 * ll.wl as u64) }
    });
    v
}

/// Rules whose limit cannot be undershot through the pin protocol: the closest legal placement IS the limit, so only the at-limit
/// (no violation) half is run. (Rule, name, reason, scenario). Every other covered rule has both halves.
type PosCase = (Rule, &'static str, &'static str, fn() -> Env);

fn pos_cases() -> Vec<PosCase> {
    fn pde_after(off: u64, first: impl Fn(&mut Env, u64, &sphbm4::Limits)) -> Env {
        let mut e = base();
        let l = e.lim();
        let t0 = e.next + 4;
        first(&mut e, t0, &l);
        let p = t0 + off;
        e.pde(0, p);
        e.pdx(0, p + l.tpd + 2);
        finish(&mut e, p + l.tpd + 2)
    }
    vec![
        (Rule::tACTPDE, "ACT to PDE", "ACT spans three slots (rising, falling, rising = the activation tick the limit counts from) and PDE is a rising-edge command: 2 ticks after the activation tick is the closest slot", || {
            pde_after(4, |e, t0, _| e.act(0, t0, 0, 0, 7))
        }),
        (Rule::tPRPDER, "PRE (rising edge) to PDE", "PDE is a rising-edge command: the next rising slot after a rising-edge PRE is exactly 2 ticks later", || {
            let mut e = base();
            let l = e.lim();
            let t0 = e.next + 4;
            act_at(&mut e, 0, 0, 0, 7, t0);
            let pre = t0 + l.tras + (l.tras & 1);
            e.pre(0, pre, 0, 0);
            let p = pre + 2;
            e.pde(0, p);
            e.pdx(0, p + l.tpd + 2);
            finish(&mut e, p + l.tpd + 2)
        }),
        (Rule::tREFPDE, "REFab to PDE", "REFab is a one-edge rising command: the next rising slot is exactly 2 ticks later", || {
            pde_after(2, |e, t0, _| e.refab(0, t0, 0))
        }),
        (Rule::tREFPBPDE, "REFpb to PDE", "REFpb is a one-edge rising command: the next rising slot is exactly 2 ticks later", || {
            pde_after(2, |e, t0, _| e.refpb(0, t0, 0, 0))
        }),
    ]
}

fn bare(at: bool) -> Env {
    // bring-up without MRS: only the power-down exit
    let cfg = default_cfg();
    let opts = fast_opts();
    let mut q = sphbm4::Quad::new(&cfg, &opts);
    let mut h = sphbm4::host::Host::new(&cfg);
    let il = sphbm4::InitLimits::new(&cfg, &opts);
    h.power_up(&mut q, il.tinit1_fs.max(il.tpw_reset_fs) + 1_000);
    let arm = h.arm_frame();
    h.zero_until = arm;
    let pdx = arm + 20;
    h.idle_from_all(pdx, R_RNOP);
    let tinit5 = (200_000_000u64).div_ceil(cfg.tick_fs());
    let t = r2(pdx + tinit5 + 4);
    let lat = sphbm4::host::Host::default_lat(&cfg);
    if at {
        for (ma, op) in [(1u8, lat.wl as u8), (2, lat.rl as u8), (3, lat.wr as u8), (4, lat.ras as u8), (5, lat.rtp as u8)] {
            h.col(0, t + 32 * (ma as u64 - 1), ColCmd::Mrs { ma, op });
        }
    }
    let a = t + 200;
    h.act(0, a, 0, 0, 0, 7, false);
    h.run_to_tick(&mut q, a + 40);
    Env { q, h, lat, next: a + 40 }
}

/// A pair of failing lanes (xor masks) whose two-symbol error is uncorrectable (detected) in at least one nibble code.
fn ue_pair() -> (usize, usize, u8, u8) {
    use sphbm4::rs;
    let data = 0x0001_2345_6789_ABCD_EF01_u128;
    let good = rs::encode_frame(data);
    for a in 0..11 {
        for b in (a + 1)..11 {
            let mut x = good;
            x[a] ^= 0xFF;
            x[b] ^= 0xFF;
            let (_, st) = rs::decode_frame(&x);
            if st == rs::FrameStatus::Ue {
                // also require the miscorrection-free property for other data: check a second word
                let g2 = rs::encode_frame(0x005A_5A5A_5A5A_5A5A_5A5A_u128);
                let mut y = g2;
                y[a] ^= 0xFF;
                y[b] ^= 0xFF;
                if rs::decode_frame(&y).1 == rs::FrameStatus::Ue {
                    return (a, b, 0xFF, 0xFF);
                }
            }
        }
    }
    panic!("no UE pair");
}

#[test]
fn chk_every_core_rule() {
    let mut fails: Vec<String> = Vec::new();
    let mut seen: Vec<Rule> = Vec::new();
    for (rule, name, f) in cases() {
        seen.push(rule);
        let e = f(true);
        let r = e.rules();
        if !r.is_empty() {
            fails.push(format!("{rule:?} [{name}] at the limit: unexpected {:?}: {:?}", r, e.texts().iter().take(3).map(|t| t.chars().take(160).collect::<String>()).collect::<Vec<_>>()));
        }
        let e = f(false);
        let r = e.rules();
        if r != vec![rule] {
            fails.push(format!("{rule:?} [{name}] one step short: got {:?}: {:?}", r, e.texts().iter().take(3).map(|t| t.chars().take(160).collect::<String>()).collect::<Vec<_>>()));
        }
    }
    for (rule, name, also, f) in chk_pin::pin_cases() {
        seen.push(rule);
        let e = f(true);
        if !e.rules.is_empty() {
            fails.push(format!("{rule:?} [{name}] at the limit: unexpected {:?}: {:?}", e.rules, e.texts.iter().take(3).map(|t| t.chars().take(160).collect::<String>()).collect::<Vec<_>>()));
        }
        let e = f(false);
        let mut want = vec![rule];
        want.extend(also.iter().copied());
        want.sort();
        let mut got = e.rules.clone();
        got.sort();
        if got != want {
            fails.push(format!("{rule:?} [{name}] one step short: got {:?}, want {:?}: {:?}", got, want, e.texts.iter().take(3).map(|t| t.chars().take(160).collect::<String>()).collect::<Vec<_>>()));
        }
    }
    for (rule, name, _why, f) in pos_cases() {
        seen.push(rule);
        let e = f();
        if !e.rules().is_empty() {
            fails.push(format!("{rule:?} [{name}] at the limit: unexpected {:?}: {:?}", e.rules(), e.texts().iter().take(3).map(|t| t.chars().take(160).collect::<String>()).collect::<Vec<_>>()));
        }
    }
    assert!(fails.is_empty(), "\n{}\n", fails.join("\n"));
    let _ = (Bits::known(0), R_PDE);
}

/// Rules without a negative / at-limit pair, each with the reason (the catalogue gate fails on any rule that is neither covered nor listed).
const STRUCTURAL: &[(Rule, &str)] = &[
    (Rule::tWRMRS, "WRITE to MRS = max(RU((tWR + tRP)/tCK), PL + .., 6) nCK counts from the WRITE command, but a write leaves its bank open and the MRS needs idle banks: tDAL (WL + 2 + WR + tRP after the WRITE) always binds first, so the limit cannot be undershot alone"),
];

/// Every rule is covered by a case or listed in STRUCTURAL with its reason, no rule is in both, and every `timing.toml` parameter is classified.
fn gate(covered: &[Rule]) -> Result<(), String> {
    let mut errs: Vec<String> = Vec::new();
    for r in Rule::ALL {
        let c = covered.contains(r);
        let s = STRUCTURAL.iter().any(|(x, _)| x == r);
        if !c && !s {
            errs.push(format!("rule {} has no case and is not listed as structural", r.name()));
        }
        if c && s {
            errs.push(format!("rule {} is covered but also listed as structural", r.name()));
        }
    }
    for row in sphbm4::generated::TIMING_ROWS {
        if sphbm4::classify_param(row.id).is_none() {
            errs.push(format!("timing.toml parameter {} ({}) is not classified", row.id, row.bin));
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs.join("\n")) }
}

fn covered_rules() -> Vec<Rule> {
    let mut v: Vec<Rule> = cases().iter().map(|c| c.0).collect();
    v.extend(chk_pin::pin_cases().iter().map(|c| c.0));
    v.extend(pos_cases().iter().map(|c| c.0));
    v.sort();
    v.dedup();
    v
}

#[test]
fn catalogue_gate() {
    let c = covered_rules();
    gate(&c).unwrap_or_else(|e| panic!("\n{e}\n"));
    let params: std::collections::BTreeSet<&str> = sphbm4::generated::TIMING_ROWS.iter().map(|r| r.id).collect();
    let n_cases = cases().len() + chk_pin::pin_cases().len() + pos_cases().len();
    println!("catalogue: {} rules ({} covered by {} cases, {} structural), {} timing.toml parameters classified", Rule::ALL.len(), c.len(), n_cases, STRUCTURAL.len(), params.len());
}

#[test]
fn catalogue_gate_rejects_a_missing_case() {
    let c = covered_rules();
    for victim in [Rule::tRCDRD, Rule::tINIT3, Rule::tCKTP, Rule::tCCDL] {
        let without: Vec<Rule> = c.iter().copied().filter(|r| *r != victim).collect();
        let e = gate(&without).expect_err("the gate must fail without a case");
        assert!(e.contains(victim.name()), "{e}");
    }
    let mut both = c.clone();
    both.push(Rule::tWRMRS);
    assert!(gate(&both).is_err(), "a structural rule that gains a case must be removed from the list");
}
