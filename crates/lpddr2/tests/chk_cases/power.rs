// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: refresh (5.10, Tables 53 / 101 / 102), self refresh, power down, deep power down (5.11, 5.14, 5.15), CKE timing.

use super::{Case, lim};
use crate::common::*;
use lpddr2::{Cmd, Config, Density, Kind, Options, Rule, SpeedGrade, Width};

const SLOW: u64 = 20_000;

fn dev(kind: Kind, density: Density, rate: u32) -> (Tb, u64) {
    ready(kind, Width::X16, density, rate)
}

fn named(mut t: (Tb, u64), what: String) -> (Tb, u64) {
    t.0.label = what;
    t
}

fn sr_enter(tb: &mut Tb, e: u64) {
    tb.cke(e, false);
    tb.cmd(e, Cmd::Sre);
}

fn dpd_enter(tb: &mut Tb, e: u64) {
    tb.cke(e, false);
    tb.cmd(e, Cmd::Dpd);
}

fn temp_dev(kind: Kind, density: Density, temp: i32) -> (Tb, u64) {
    let opt = Options { temp_c: temp, ..Options::default() };
    let c = Config::with_options(kind, Width::X16, density, 800, 2500, SpeedGrade::Typ, opt).unwrap();
    ready_cfg(c)
}

/// A stream of `r` REFab commands spaced `window / r` apart, then the (r + 1)-th at the instant where the oldest has just left the
/// window (rolling window of `window` ps). `extra`: replace the last slot by eight per bank refreshes.
fn refw_stream(tb: &mut Tb, n: u64, window: u64, pb_last: bool, bad: bool) {
    let tm = tb.tm();
    let r = tm.r_refresh as u64;
    let sp = window / r;
    assert_eq!(sp * r, window);
    let rfc = tm.trfcab as u64 + 4;
    let t0 = tb.t_of(n);
    tb.cmd(n, Cmd::RefAb);
    tb.run_to(n + rfc);
    for i in 1..r {
        tb.jump_to(t0 + i * sp);
        let c = tb.sched + 1;
        if pb_last && i == r - 1 {
            for j in 0..8u64 {
                tb.cmd(c + j * 40, Cmd::RefPb);
            }
            tb.run_to(c + 8 * 40);
        } else {
            tb.cmd(c, Cmd::RefAb);
            tb.run_to(c + rfc);
        }
    }
    // the (r + 1)-th refresh: the first command leaves the rolling window one ps after `window` (commands are stamped by their rising edge)
    tb.jump_to(t0 + window + bad as u64);
    let c = tb.sched + 1;
    tb.cmd(c, Cmd::RefAb);
    tb.run_to(c + rfc);
}

pub fn cases(v: &mut Vec<Case>) {
    // ---------------------------------------------------------------- tRFCab
    case!(v, Rule::tRFCab, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density, rate) in [
            (Kind::S4, Density::Mb64, 800u32),
            (Kind::S4, Density::Gb4, 800),
            (Kind::S4, Density::Gb8, 1066),
            (Kind::S2, Density::Gb1, 533),
            (Kind::S2, Density::Gb8, 333),
            (Kind::S4, Density::Gb4, 333),
        ] {
            let (mut tb, n) = named(dev(kind, density, rate), format!("tRFCab {kind:?} {density:?} {rate}"));
            let tm = tb.tm();
            tb.cmd(n, Cmd::RefAb);
            tb.act(n + lim(tm.trfcab, bad), 0, 1);
            tb.run_to(n + tm.trfcab as u64 + 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tRFCpb
    case!(v, Rule::tRFCpb, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density, rate) in [
            (Kind::S4, Density::Gb4, 800u32),
            (Kind::S4, Density::Gb1, 1066),
            (Kind::S2, Density::Gb8, 533),
            (Kind::S4, Density::Gb8, 333),
        ] {
            // same bank activation after the refresh of that bank (the round robin counter starts at bank 0)
            let (mut tb, n) = named(dev(kind, density, rate), format!("tRFCpb ACT {kind:?} {density:?} {rate}"));
            let tm = tb.tm();
            tb.cmd(n, Cmd::RefPb);
            tb.act(n + lim(tm.trfcpb, bad), 0, 1);
            tb.run_to(n + tm.trfcpb as u64 + 30);
            out.push(tb);
            // per bank refresh after per bank refresh
            let (mut tb, n) = named(dev(kind, density, rate), format!("tRFCpb REFpb {kind:?} {density:?} {rate}"));
            tb.cmd(n, Cmd::RefPb);
            tb.cmd(n + lim(tm.trfcpb, bad), Cmd::RefPb);
            tb.run_to(n + tm.trfcpb as u64 + 30);
            out.push(tb);
            // all bank refresh after per bank refresh
            let (mut tb, n) = named(dev(kind, density, rate), format!("tRFCpb REFab {kind:?} {density:?} {rate}"));
            tb.cmd(n, Cmd::RefPb);
            tb.cmd(n + lim(tm.trfcpb, bad), Cmd::RefAb);
            tb.run_to(n + tm.trfcpb as u64 + tm.trfcab as u64 + 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tREFW: R refresh commands in every rolling window
    case!(v, Rule::tREFW, &[], |bad| {
        let mut out = Vec::new();
        // MR4 multipliers (3.5.1 MR4): window = tREFW x 4 / 2 / 1 / 1/4 / 1/4 for temperature codes 001 / 010 / 011 / 101 / 110
        for (temp, num, den, what) in [(-10, 4u64, 1u64, "MR4 001 (4x)"), (25, 2, 1, "MR4 010 (2x)"), (60, 1, 1, "MR4 011 (1x)"), (90, 1, 4, "MR4 101 (1/4)"), (100, 1, 4, "MR4 110 (1/4, de-rated)")] {
            let (mut tb, n) = named(temp_dev(Kind::S4, Density::Mb64, temp), format!("tREFW {what}"));
            let w = tb.tm().trefw_ps * num / den;
            refw_stream(&mut tb, n, w, false, bad);
            out.push(tb);
        }
        // LPDDR2-S2
        let (mut tb, n) = named(temp_dev(Kind::S2, Density::Mb64, 60), "tREFW S2".into());
        let w = tb.tm().trefw_ps;
        refw_stream(&mut tb, n, w, false, bad);
        out.push(tb);
        // eight per bank refreshes count as one refresh command
        let (mut tb, n) = named(temp_dev(Kind::S4, Density::Gb1, 60), "tREFW REFpb".into());
        let w = tb.tm().trefw_ps;
        refw_stream(&mut tb, n, w, true, bad);
        out.push(tb);
        // self refresh credit R*: the refresh commands needed in the window shrink by ceil(R x time in self refresh / tREFW)
        let (mut tb, n) = named(temp_dev(Kind::S4, Density::Mb64, 60), "tREFW self refresh credit".into());
        let tm = tb.tm();
        let (r, w, tck) = (tm.r_refresh as u64, tm.trefw_ps, tb.tck);
        assert_eq!(r, 2048);
        // 1024 refreshes + a self refresh of D: credit(D) = ceil(R D / W); D = 1023 W / R + 1 gives credit 1024 (R* = 1024), one ps less 1023
        let d = 1023 * w / r + 1 - bad as u64;
        // (no more than 8 REFab per 32 x tRFCab: spaced 5 x tRFCab apart)
        let rfc = 5 * tm.trfcab as u64;
        for i in 0..1024u64 {
            tb.cmd(n + i * rfc, Cmd::RefAb);
        }
        let e = n + 1024 * rfc + 4;
        sr_enter(&mut tb, e);
        tb.run_to(e + 4);
        let t_e = tb.t_of(e);
        tb.jump_to(t_e + d - 2 * tck);
        let x = tb.sched + 3;
        tb.cke(x, true);
        tb.run_to(x + 4);
        // the first window check, after Device Auto-Initialization + tREFW
        tb.jump_to(tb.t_ready + w + 1000);
        let c = tb.sched + 1;
        tb.run_to(c + 4);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- tREFBW: at most 8 REFab in 32 x tRFCab
    case!(v, Rule::tREFBW, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density) in [(Kind::S4, Density::Gb4), (Kind::S4, Density::Mb64), (Kind::S2, Density::Gb8)] {
            let (mut tb, n) = named(dev(kind, density, 800), format!("tREFBW {kind:?} {density:?}"));
            let tm = tb.tm();
            let rfc = tm.trfcab as u64;
            let wb = 32 * tm.trfcab_ps;
            let t1 = tb.t_of(n);
            for k in 0..8u64 {
                tb.cmd(n + k * rfc, Cmd::RefAb);
            }
            tb.run_to(n + 8 * rfc + 4);
            tb.jump_to(t1 + wb + 1 - bad as u64);
            let c = tb.sched + 1;
            tb.cmd(c, Cmd::RefAb);
            tb.run_to(c + rfc + 4);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- per bank refresh bank state
    case!(v, Rule::refpb_bank, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density) in [(Kind::S4, Density::Gb4), (Kind::S2, Density::Gb8), (Kind::S4, Density::Gb1)] {
            // the round robin bank (bank 0 first) must be idle
            let (mut tb, n) = named(dev(kind, density, 800), format!("refpb_bank active {kind:?} {density:?}"));
            let tm = tb.tm();
            tb.act(n, if bad { 0 } else { 1 }, 1);
            tb.cmd(n + tm.trrd as u64, Cmd::RefPb);
            tb.run_to(n + 100);
            out.push(tb);
        }
        if bad {
            // devices without per bank refresh
            for (kind, density) in [(Kind::S4, Density::Mb512), (Kind::S2, Density::Gb1), (Kind::S4, Density::Mb64), (Kind::Nvm, Density::Gb1)] {
                let (mut tb, n) = named(dev(kind, density, 800), format!("refpb_bank unsupported {kind:?} {density:?}"));
                tb.cmd(n, Cmd::RefPb);
                tb.run_to(n + 60);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- a refresh between self refresh exit and re-entry
    case!(v, Rule::sr_reentry_refresh, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density) in [(Kind::S4, Density::Gb4), (Kind::S2, Density::Gb1)] {
            // REFab
            let (mut tb, n) = named(dev(kind, density, 800), format!("sr_reentry REFab {kind:?} {density:?}"));
            let tm = tb.tm();
            sr_enter(&mut tb, n);
            let x = n + 8;
            tb.cke(x, true);
            let c = x + tm.txsr as u64;
            let e2 = if bad {
                c
            } else {
                tb.cmd(c, Cmd::RefAb);
                c + tm.trfcab as u64
            };
            sr_enter(&mut tb, e2);
            tb.run_to(e2 + 20);
            out.push(tb);
        }
        // the eight per bank refreshes of the round robin cover every bank
        let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, 800), "sr_reentry REFpb".into());
        let tm = tb.tm();
        sr_enter(&mut tb, n);
        let x = n + 8;
        tb.cke(x, true);
        let c = x + tm.txsr as u64;
        let cnt = 8 - bad as u64;
        for j in 0..cnt {
            tb.cmd(c + j * 40, Cmd::RefPb);
        }
        let e2 = c + cnt * 40 + 4;
        sr_enter(&mut tb, e2);
        tb.run_to(e2 + 20);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- tXP
    case!(v, Rule::tXP, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density) in [(Kind::S4, Density::Gb4), (Kind::S2, Density::Gb1), (Kind::Nvm, Density::Gb4)] {
            for rate in [800u32, 333] {
                let (mut tb, n) = named(dev(kind, density, rate), format!("tXP idle {kind:?} {rate}"));
                let tm = tb.tm();
                tb.cke(n, false);
                let x = n + 4;
                tb.cke(x, true);
                tb.act(x + lim(tm.txp, bad), 1, 1);
                tb.run_to(x + 40);
                out.push(tb);
            }
        }
        // active power down (an open bank)
        let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, 800), "tXP active".into());
        let tm = tb.tm();
        tb.act(n, 0, 1);
        tb.cke(n + 3, false);
        let x = n + 8;
        tb.cke(x, true);
        tb.act(x + lim(tm.txp, bad), 1, 1);
        tb.run_to(x + 40);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- tXSR
    case!(v, Rule::tXSR, &[], |bad| {
        let mut out = Vec::new();
        for (kind, density, rate) in [(Kind::S4, Density::Gb4, 800u32), (Kind::S4, Density::Mb64, 1066), (Kind::S2, Density::Gb8, 533), (Kind::S4, Density::Gb8, 333)] {
            let (mut tb, n) = named(dev(kind, density, rate), format!("tXSR {kind:?} {density:?} {rate}"));
            let tm = tb.tm();
            sr_enter(&mut tb, n);
            let k = (tm.tckesr_ps.div_ceil(tb.tck)).max(3) + 1;
            let x = n + k;
            tb.cke(x, true);
            // tXSR = tRFCab + 10 ns
            let txsr = tm.ru(tm.trfcab_ps + 10_000) as u64;
            tb.act(x + txsr - bad as u64, 0, 1);
            tb.run_to(x + txsr + 30);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tCKESR (ps)
    case!(v, Rule::tCKESR, &[], |bad| {
        let mut out = Vec::new();
        for (kind, rate) in [(Kind::S4, 800u32), (Kind::S4, 933), (Kind::S2, 400), (Kind::S4, 333), (Kind::S4, 1066)] {
            let (mut tb, n) = named(dev(kind, Density::Gb4, rate), format!("tCKESR {kind:?} {rate}"));
            let tm = tb.tm();
            sr_enter(&mut tb, n);
            let target = tb.t_of(n) + tm.tckesr_ps - bad as u64;
            let x = tb.edge_at(target);
            tb.cke(x, true);
            tb.run_to(x + 6);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tDPD (ps)
    case!(v, Rule::tDPD, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            let (mut tb, n) = named(dev(kind, Density::Gb4, 800), format!("tDPD {kind:?}"));
            let tm = tb.tm();
            dpd_enter(&mut tb, n);
            tb.run_to(n + 4);
            let t_e = tb.t_of(n);
            // two stable clocks before the CKE rising edge (clock_stable)
            tb.jump_to(t_e + tm.tdpd_ps - bad as u64 - 2 * tb.tck);
            let x = tb.sched + 3;
            tb.cke(x, true);
            tb.run_to(x + 6);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- self refresh / deep power down entry
    case!(v, Rule::sr_entry, &[], |bad| entry_cases(bad, false));
    case!(v, Rule::dpd_entry, &[], |bad| entry_cases(bad, true));
    // ---------------------------------------------------------------- a NOP follows every entry
    case!(v, Rule::pd_nop, &[], |bad| {
        let mut out = Vec::new();
        for (kind, what) in [(Kind::S4, "PD"), (Kind::S4, "SR"), (Kind::S4, "DPD"), (Kind::S2, "PD"), (Kind::S2, "SR"), (Kind::Nvm, "PD")] {
            let (mut tb, n) = named(dev(kind, Density::Gb4, 800), format!("pd_nop {kind:?} {what}"));
            match what {
                "PD" => tb.cke(n, false),
                "SR" => sr_enter(&mut tb, n),
                _ => dpd_enter(&mut tb, n),
            }
            if bad {
                tb.cmd(n + 1, Cmd::Mrr { ma: 8 });
            } else {
                tb.cmd(n + 1, Cmd::Nop);
            }
            tb.run_to(n + 8);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- power down entry after read / write / MRR / MRW
    case!(v, Rule::pd_entry, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            for bl in [4u64, 8] {
                let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("pd_entry read {kind:?} BL{bl}"));
                let tm = tb.tm();
                let (rl, ru) = (tb.rl(), tm.tdqsck_max_ps.div_ceil(tb.tck));
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.trcd as u64;
                tb.rd(c, 0, 0, false);
                tb.cke(c + lim((rl + ru + bl / 2 + 1) as u32, bad), false);
                tb.run_to(c + 60);
                out.push(tb);
                let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("pd_entry write {kind:?} BL{bl}"));
                let tm = tb.tm();
                let wl = tb.wl();
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.trcd as u64;
                tb.wr(c, 0, 0, false);
                tb.cke(c + lim((wl + 1 + bl / 2) as u32 + tm.twr, bad), false);
                tb.run_to(c + 60);
                out.push(tb);
            }
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("pd_entry MRR {kind:?}"));
            let tm = tb.tm();
            let (rl, ru) = (tb.rl(), tm.tdqsck_max_ps.div_ceil(tb.tck));
            tb.cmd(n, Cmd::Mrr { ma: 8 });
            tb.cke(n + lim((rl + ru + 2 + 1) as u32, bad), false);
            tb.run_to(n + 60);
            out.push(tb);
            let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("pd_entry MRW {kind:?}"));
            let tm = tb.tm();
            tb.cmd(n, Cmd::Mrw { ma: 3, op: 2 });
            tb.cke(n + lim(tm.tmrw, bad), false);
            tb.run_to(n + 60);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- power down exit: CS_n high
    case!(v, Rule::pd_exit_cs, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            let (mut tb, n) = named(dev(kind, Density::Gb4, 800), format!("pd_exit_cs {kind:?}"));
            tb.cke(n, false);
            let x = n + 4;
            tb.cke(x, true);
            if bad {
                tb.cmd(x, Cmd::Nop);
            }
            tb.run_to(x + 10);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- two stable clocks before CKE rises
    case!(v, Rule::clock_stable, &[], |bad| {
        let mut out = Vec::new();
        for (kind, what) in [(Kind::S4, "PD"), (Kind::S2, "PD"), (Kind::S4, "SR"), (Kind::Nvm, "PD")] {
            let (mut tb, n) = named(dev(kind, Density::Gb4, 800), format!("clock_stable {kind:?} {what}"));
            if what == "PD" {
                tb.cke(n, false);
            } else {
                sr_enter(&mut tb, n);
            }
            tb.run_to(n + 2);
            // the clock restarts after a long stop: the first edge A counts none, B one, C two stable clocks
            let t = tb.t_of(n + 3) + 1_000_000;
            tb.jump_to(t);
            let a = tb.sched + 1;
            tb.cke(a + if bad { 1 } else { 2 }, true);
            tb.run_to(a + 8);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tCKE: minimum CKE pulse widths
    case!(v, Rule::tCKE, &[], |bad| {
        let mut out = Vec::new();
        for (kind, rate) in [(Kind::S4, 800u32), (Kind::S2, 333), (Kind::Nvm, 1066)] {
            // CKE low
            let (mut tb, n) = named(dev(kind, Density::Gb4, rate), format!("tCKE low {kind:?} {rate}"));
            let tm = tb.tm();
            tb.cke(n, false);
            let x = n + lim(tm.tcke, bad);
            tb.cke(x, true);
            tb.run_to(x + 10);
            out.push(tb);
            // CKE high
            let (mut tb, n) = named(dev(kind, Density::Gb4, rate), format!("tCKE high {kind:?} {rate}"));
            tb.cke(n, false);
            let x = n + 4;
            tb.cke(x, true);
            let e2 = x + lim(tm.tcke, bad);
            tb.cke(e2, false);
            tb.run_to(e2 + 10);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- CKE setup
    case!(v, Rule::tISCKE, &[], |bad| {
        let mut out = Vec::new();
        for rate in [800u32, 1066, 333] {
            // falling (power down entry) and rising (exit) edge
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, rate), format!("tISCKE entry {rate}"));
            let s = tb.tm().tiscke_ps;
            tb.cke_ps(n, false, s - bad as u64);
            tb.run_to(n + 10);
            out.push(tb);
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, rate), format!("tISCKE exit {rate}"));
            let s = tb.tm().tiscke_ps;
            tb.cke(n, false);
            tb.cke_ps(n + 5, true, s - bad as u64);
            tb.run_to(n + 15);
            out.push(tb);
        }
        // the first CKE high of the initialization: 2.5 ns
        let mut tb = Tb::new(Config::new(Kind::S4, Width::X16, Density::Gb4, 800, 2500).unwrap());
        tb.label = "tISCKE boot".into();
        tb.set_tck(SLOW);
        tb.cke_ps(8, true, 2500 - bad as u64);
        tb.run_to(14);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- CKE hold
    case!(v, Rule::tIHCKE, &[], |bad| {
        let mut out = Vec::new();
        for rate in [800u32, 1066, 333] {
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, rate), format!("tIHCKE entry {rate}"));
            let h = tb.tm().tihcke_ps;
            tb.cke(n, false);
            let t = tb.t_of(n);
            // CKE glitches high just after the sampling edge and is low again before the next one
            tb.at(t + h - bad as u64, Ev::Cke(true));
            tb.at(t + h - bad as u64 + 600u64.min(tb.tck / 4), Ev::Cke(false));
            tb.run_to(n + 10);
            out.push(tb);
            let (mut tb, n) = named(dev(Kind::S4, Density::Gb4, rate), format!("tIHCKE exit {rate}"));
            let h = tb.tm().tihcke_ps;
            tb.cke(n, false);
            let x = n + 5;
            tb.cke(x, true);
            let t = tb.t_of(x);
            tb.at(t + h - bad as u64, Ev::Cke(false));
            tb.at(t + h - bad as u64 + 600u64.min(tb.tck / 4), Ev::Cke(true));
            tb.run_to(x + 10);
            out.push(tb);
        }
        // the first CKE high of the initialization: 2.5 ns hold
        let mut tb = Tb::new(Config::new(Kind::S4, Width::X16, Density::Gb4, 800, 2500).unwrap());
        tb.label = "tIHCKE boot".into();
        tb.set_tck(SLOW);
        tb.cke_ps(8, true, 5000);
        let t = tb.t_of(8);
        tb.at(t + 2500 - bad as u64, Ev::Cke(false));
        tb.at(t + 2500 - bad as u64 + 600, Ev::Cke(true));
        tb.run_to(14);
        out.push(tb);
        out
    });
}

/// Self refresh (`dpd = false`) or deep power-down (`dpd = true`) entry needs all banks idle and no operation in progress.
fn entry_cases(bad: bool, dpd: bool) -> Vec<Tb> {
    let mut out = Vec::new();
    let what = if dpd { "DPD" } else { "SR" };
    let enter = |tb: &mut Tb, e: u64| {
        if dpd {
            dpd_enter(tb, e)
        } else {
            sr_enter(tb, e)
        }
    };
    for kind in [Kind::S4, Kind::S2] {
        // an active bank
        let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("{what} entry active bank {kind:?}"));
        let tm = tb.tm();
        if bad {
            tb.act(n, 0, 1);
        }
        enter(&mut tb, n + tm.trcd as u64 + 2);
        tb.run_to(n + 60);
        out.push(tb);
        // a precharge in progress
        let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("{what} entry precharging {kind:?}"));
        let tm = tb.tm();
        tb.act(n, 0, 1);
        let p = n + tm.tras as u64;
        tb.pre(p, 0);
        enter(&mut tb, p + lim(tm.trppb, bad));
        tb.run_to(p + 60);
        out.push(tb);
        // a refresh in progress
        let (mut tb, n) = named(dev(kind, Density::Gb1, 800), format!("{what} entry refresh {kind:?}"));
        let tm = tb.tm();
        tb.cmd(n, Cmd::RefAb);
        enter(&mut tb, n + lim(tm.trfcab, bad));
        tb.run_to(n + tm.trfcab as u64 + 30);
        out.push(tb);
    }
    out
}
