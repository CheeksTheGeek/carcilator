// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Refresh rules.

#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
use crate::common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;

fn g(limit: u64, bad: bool) -> u64 {
    limit - bad as u64
}

fn t_rfcab(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let r = b.cmd(0, &refab());
    let n = b.lim_ck("tRFCab");
    b.cmd_at(0, &act(0, 1), r + g(n, bad));
    b.finish(20)
}

fn t_rfcab_ref(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let r = b.cmd(0, &refab());
    let n = b.lim_ck("tRFCab");
    b.cmd_at(0, &refab(), r + g(n, bad));
    b.finish(20)
}

fn t_rfcpb(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let r = b.cmd(0, &refpb(0));
    let n = b.lim_ck("tRFCpb");
    b.cmd_at(0, &act(0, 1), r + g(n, bad));
    b.finish(20)
}

fn t_pbr2pbr(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let r = b.cmd(0, &refpb(0));
    let n = b.lim_ck("tpbR2pbR");
    b.cmd_at(0, &refpb(1), r + g(n, bad));
    b.finish(20)
}

fn f_refpb_order(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let r = b.cmd(0, &refpb(0));
    let n = b.lim_ck("tRFCpb").max(b.lim_ck("tpbR2pbR"));
    b.cmd_at(0, &refpb(if bad { 0 } else { 1 }), r + n);
    b.finish(20)
}

fn refi_postpone(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let lim = 9 * b.lim_max("tREFI") as u64;
    let from = b.cke_high_ps();
    let target = from + lim;
    // run to just before (good) or just after (bad) the ninth interval
    while b.t < target - 2 * b.tck + if bad { 4 * b.tck } else { 0 } {
        b.idle(1);
    }
    b.finish(1)
}

fn refi_burst(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let n = if bad { 17 } else { 16 };
    let rfc = b.lim_ck("tRFCab");
    let mut s = b.cmd(0, &refab());
    for _ in 1..n {
        s = b.cmd_at(0, &refab(), s + rfc);
    }
    b.finish(rfc)
}

fn f_srx_ref(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.sr_cycle(0);
    if !bad {
        let r = b.cmd(0, &refab());
        let n = b.lim_ck("tRFCab");
        b.idle_to(r + n);
    }
    b.cmd(0, &sre());
    b.finish(10)
}

fn rfm(bad: bool) -> Vec<Rule> {
    let mut cfg = lpddr4::Config::new(3200, 8, 2, 625).unwrap();
    cfg.opts = opts();
    cfg.opts.rfm = Some((8, 0, 0));
    let mut b = Bench::from_cfg(cfg);
    b.power_up();
    b.set_latency(0);
    b.assert_clean();
    let n = if bad { 17 } else { 16 };
    let trc = b.lim_ck("tRAS") + b.lim_ck("tRPpb") + 4;
    let mut s = b.cmd(0, &act(0, 1));
    for i in 1..n {
        b.cmd_at(0, &pre(0), s + b.lim_ck("tRAS") + 1);
        s = b.cmd_at(0, &act(0, 1 + i), s + trc);
    }
    b.finish(20)
}

pub fn cases() -> Vec<Case> {
    vec![
        case(tRFCab, "REFab to ACT", &["tRFCab"], &[tRFCab], t_rfcab),
        case(tRFCab, "REFab to REFab", &[], &[tRFCab], t_rfcab_ref),
        case(tRFCpb, "REFpb to ACT of the bank", &["tRFCpb"], &[tRFCpb], t_rfcpb),
        case(tpbR2pbR, "REFpb to REFpb of another bank", &["tpbR2pbR"], &[tpbR2pbR], t_pbr2pbr),
        case(refpb_order, "second REFpb to one bank", &[], &[refpb_order], f_refpb_order),
        case(tREFI_postpone, "ninth interval", &["tREFI", "tREFW", "tREFIpb"], &[tREFI_postpone], refi_postpone),
        case(tREFI_burst, "17 REFab", &[], &[tREFI_burst], refi_burst),
        case(srx_ref, "SRE without REF after SRX", &[], &[srx_ref], f_srx_ref),
        case(rfm_raa, "ACT at RAAMMT", &["tRFMab", "tRFMpb"], &[rfm_raa], rfm),
    ]
}
