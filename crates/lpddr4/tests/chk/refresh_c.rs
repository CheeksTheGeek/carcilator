// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Refresh rules.

use crate::common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;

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

/// One channel, 8 Gb, a device that requires RFM: RAAIMT 8, RAAMMT 2x = 16, RAADEC code `dec` (0 = x1, 1 = x1.5, 2 = x2).
fn ready_rfm(dec: u8) -> Bench {
    let mut cfg = lpddr4::Config::new(3200, 8, 1, 625).unwrap();
    cfg.opts = opts();
    cfg.opts.rfm = Some((8, 0, dec));
    let mut b = Bench::from_cfg(cfg);
    b.power_up();
    b.set_latency(0);
    b.assert_clean();
    b
}

fn t_rfmab(bad: bool) -> Vec<Rule> {
    let mut b = ready_rfm(1);
    let r = b.cmd(0, &refab_rfm());
    let n = b.lim_ck("tRFMab");
    b.cmd_at(0, &act(0, 1), r + g(n, bad));
    b.finish(20)
}

fn t_rfmpb(bad: bool) -> Vec<Rule> {
    let mut b = ready_rfm(1);
    let r = b.cmd(0, &refpb_rfm(0));
    let n = b.lim_ck("tRFMpb");
    b.cmd_at(0, &act(0, 1), r + g(n, bad));
    b.finish(20)
}

/// Sixteen ACTs bring the RAA counter of bank 0 to RAAMMT (16); then `refresh` is issued (after its precharge time and with the cycle time `cycle`
/// of the limit name given) and `allowed` ACTs follow (one more for the bad variant: the counter is at RAAMMT again before it).
fn raa_after(dec: u8, refresh: Seq, pre_name: &str, cycle: &str, allowed: u32, bad: bool) -> Vec<Rule> {
    let mut b = ready_rfm(dec);
    let trc = b.lim_ck("tRAS") + b.lim_ck("tRPpb") + 4;
    let mut s = b.cmd(0, &act(0, 1));
    for i in 1..16 {
        b.cmd_at(0, &pre(0), s + b.lim_ck("tRAS") + 1);
        s = b.cmd_at(0, &act(0, 1 + i), s + trc);
    }
    let p = b.cmd_at(0, &pre(0), s + b.lim_ck("tRAS") + 1);
    let r = b.cmd_at(0, &refresh, p + b.lim_ck(pre_name));
    let n = allowed + bad as u32;
    let mut s = b.cmd_at(0, &act(0, 100), r + b.lim_ck(cycle) + 2);
    for i in 1..n {
        b.cmd_at(0, &pre(0), s + b.lim_ck("tRAS") + 1);
        s = b.cmd_at(0, &act(0, 100 + i), s + trc);
    }
    b.finish(20)
}

fn raa_refab(bad: bool) -> Vec<Rule> {
    raa_after(1, refab(), "tRPab", "tRFCab", 8, bad)
}
fn raa_refpb(bad: bool) -> Vec<Rule> {
    raa_after(1, refpb(0), "tRPpb", "tRFCpb", 8, bad)
}
fn raa_rfmab(bad: bool) -> Vec<Rule> {
    raa_after(1, refab_rfm(), "tRPab", "tRFMab", 12, bad)
}
fn raa_rfmpb(bad: bool) -> Vec<Rule> {
    raa_after(2, refpb_rfm(0), "tRPpb", "tRFMpb", 16, bad)
}

/// §4.47.1 p.271: an RFM does not replace the periodic REF, so it does not satisfy the REF required after a self refresh exit.
fn f_srx_rfm(bad: bool) -> Vec<Rule> {
    let mut b = ready_rfm(1);
    b.sr_cycle(0);
    let r = b.cmd(0, &if bad { refab_rfm() } else { refab() });
    let n = b.lim_ck("tRFCab");
    b.idle_to(r + n);
    b.cmd(0, &sre());
    b.finish(10)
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
        case(rfm_raa, "ACT at RAAMMT", &[], &[rfm_raa], rfm),
        case(tRFMab, "RFMab to ACT", &["tRFMab"], &[tRFMab], t_rfmab),
        case(tRFMpb, "RFMpb to ACT of the bank", &["tRFMpb"], &[tRFMpb], t_rfmpb),
        case(rfm_raa, "REFab lowers the RAA counter by RAAIMT", &[], &[rfm_raa], raa_refab),
        case(rfm_raa, "REFpb lowers the RAA counter of its bank by RAAIMT", &[], &[rfm_raa], raa_refpb),
        case(rfm_raa, "RFMab lowers the RAA counter by RAAIMT x 1.5", &[], &[rfm_raa], raa_rfmab),
        case(rfm_raa, "RFMpb lowers the RAA counter of its bank by RAAIMT x 2", &[], &[rfm_raa], raa_rfmpb),
        case(srx_ref, "SRE after an RFM instead of a REF following SRX", &[], &[srx_ref], f_srx_rfm),
    ]
}
