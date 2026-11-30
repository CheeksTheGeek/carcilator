// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: initialization (3.4.1, Table 15), the clock (12.1, Table 103), CA / CS_n input timing (5.2, Table 103), the mode
//! registers (5.12, 5.13) and ZQ calibration (5.13.4).

use super::{Case, SD_BINS, lim};
use crate::common::*;
use lpddr2::{Cmd, Config, Density, Kind, Options, Rule, SpeedGrade, Width};

const SLOW: u64 = 20_000;

fn fresh(kind: Kind, rate: u32, opt: Options) -> Tb {
    let c = Config::with_options(kind, Width::X16, Density::Gb4, rate, tck_of(rate), SpeedGrade::Typ, opt).unwrap();
    Tb::new(c)
}

fn named(mut tb: Tb, what: String) -> Tb {
    tb.label = what;
    tb
}

fn dev(kind: Kind, rate: u32) -> (Tb, u64) {
    ready(kind, Width::X16, Density::Gb4, rate)
}

fn reset() -> Cmd {
    Cmd::Mrw { ma: 63, op: 0 }
}

/// A power-up with CKE registered high at cycle `kc` of the slow boot clock; returns the cycle of the standard Reset (>= tINIT3).
fn up(tb: &mut Tb, kc: u64) -> u64 {
    tb.set_tck(SLOW);
    tb.cke(kc, true);
    kc + 10_002
}

pub fn cases(v: &mut Vec<Case>) {
    // ---------------------------------------------------------------- tINIT1: CKE low >= 100 ns after the power ramp
    case!(v, Rule::tINIT1, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            // 20 clocks of 5 ns = 100 ns (CKE setup and hold of 2.5 ns need a clock of at least 5 ns); the one ps of the negative
            // form shifts the whole clock
            let mut tb = named(fresh(kind, 400, Options::default()), format!("tINIT1 {kind:?}"));
            tb.base = -(bad as i64);
            tb.cke_ps(20, true, 2500);
            tb.run_to(22);
            tb.set_tck(SLOW);
            let r = 23 + 10_001;
            tb.cmd(r, reset());
            tb.run_to(r + 400);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tINIT2: >= 5 stable clocks before CKE high
    case!(v, Rule::tINIT2, &[], |bad| {
        let mut tb = named(fresh(Kind::S4, 800, Options::default()), "tINIT2".into());
        tb.base = 200_000;
        let kc = 6 - bad as u64;
        let r = up(&mut tb, kc);
        tb.cmd(r, reset());
        tb.run_to(r + 400);
        vec![tb]
    });
    // ---------------------------------------------------------------- tINIT3: >= 200 us of NOPs between CKE high and the Reset
    case!(v, Rule::tINIT3, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::Nvm] {
            let mut tb = named(fresh(kind, 800, Options::default()), format!("tINIT3 {kind:?}"));
            let kc = 8;
            tb.set_tck(SLOW);
            tb.cke(kc, true);
            // the Reset executes at the falling edge: 9999 clocks + the jump + half a clock after the CKE edge = 200 us
            tb.run_to(kc + 9_998);
            tb.jump(10_000 - bad as u64);
            tb.cmd(kc + 9_999, reset());
            tb.run_to(kc + 9_999 + 1100);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- tINIT4: >= 1 us between the Reset and the next command
    case!(v, Rule::tINIT4, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            let mut tb = named(fresh(kind, 800, Options::default()), format!("tINIT4 {kind:?}"));
            let r = up(&mut tb, 8);
            tb.cmd(r, reset());
            tb.run_to(r + 48);
            tb.jump(SLOW - bad as u64);
            // a Mode Register Read of MR0 (legal while Device Auto-Initialization runs) 1 us after the Reset
            tb.cmd(r + 49, Cmd::Mrr { ma: 0 });
            tb.run_to(r + 1200);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- init_order
    case!(v, Rule::init_order, &[], |bad| {
        let mut out = Vec::new();
        // before the Reset only the Reset is legal
        let mut tb = named(fresh(Kind::S4, 800, Options::default()), "init_order before Reset".into());
        let r = up(&mut tb, 8);
        if bad {
            tb.cmd(r - 5000, Cmd::Mrr { ma: 0 });
        }
        tb.cmd(r, reset());
        tb.run_to(r + 400);
        out.push(tb);
        // between tINIT4 and the end of Device Auto-Initialization only Mode Register Reads are legal
        for kind in [Kind::S4, Kind::Nvm] {
            let mut tb = named(fresh(kind, 800, Options::default()), format!("init_order during DAI {kind:?}"));
            let r = up(&mut tb, 8);
            tb.cmd(r, reset());
            if bad {
                tb.cmd(r + 60, Cmd::Act { ba: 0, row: 1 });
            } else {
                tb.cmd(r + 60, Cmd::Mrr { ma: 0 });
            }
            tb.run_to(r + 1200);
            out.push(tb);
        }
        // the boundary: DAI complete (defined here: 5 us for SDRAM)
        let mut tb = named(fresh(Kind::S4, 800, Options::default()), "init_order DAI end".into());
        let dai = tb.dev.config().opt.dai_ps.unwrap_or(5_000_000);
        let r = up(&mut tb, 8);
        tb.cmd(r, reset());
        // the ACT executes at its falling edge: (dai / 20 ns - 1) clocks after the Reset + a clock-long jump + half a clock
        let k = dai / SLOW - 1;
        tb.run_to(r + k - 1);
        tb.jump(SLOW - bad as u64);
        tb.cmd(r + k, Cmd::Act { ba: 0, row: 1 });
        tb.run_to(r + k + 100);
        out.push(tb);
        out
    });
    // ---------------------------------------------------------------- tCKb: 18..100 ns clock while Mode Register Reads are issued during boot
    case!(v, Rule::tCKb, &[], |bad| {
        let mut out = Vec::new();
        for (p_ok, p_bad) in [(18_000u64, 17_999u64), (100_000, 100_001)] {
            let opt = Options { dai_ps: Some(2_000_000_000), ..Options::default() };
            let mut tb = named(fresh(Kind::S4, 800, opt), format!("tCKb {p_ok}"));
            let r = up(&mut tb, 8);
            tb.cmd(r, reset());
            tb.run_to(r + 58);
            // the clock period before the MRR
            tb.odd_cycle(if bad { p_bad / 2 } else { p_ok / 2 }, if bad { p_bad - p_bad / 2 } else { p_ok - p_ok / 2 });
            tb.cmd(r + 60, Cmd::Mrr { ma: 0 });
            tb.run_to(r + 70);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- the clock itself
    case!(v, Rule::tCK_abs, &[], |bad| {
        let mut out = Vec::new();
        for rate in [1066u32, 800, 333] {
            let (mut tb, n) = dev(Kind::S4, rate);
            tb.label = format!("tCK(abs) {rate}");
            let p = tb.tm().tck_abs_min_ps - bad as u64;
            tb.run_to(n + 4);
            tb.odd_cycle(p / 2, p - p / 2);
            tb.run_to(n + 12);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::tCH_abs, &[], |bad| {
        let mut out = Vec::new();
        for rate in [1066u32, 800, 333] {
            let (mut tb, n) = dev(Kind::S4, rate);
            tb.label = format!("tCH(abs) {rate}");
            let tm = tb.tm();
            let tck = tb.tck;
            tb.run_to(n + 4);
            // minimum: a short high pulse with a long (but legal) low pulse
            tb.odd_cycle(tm.tch_abs_min_ps - bad as u64, tck * 56 / 100);
            // maximum: the longest legal high pulse for the resulting period
            let lo = tck / 2;
            let mut h = tck / 2;
            while h < tm.tch_abs_max_ps * (h + 1 + lo) / tck {
                h += 1;
            }
            tb.run_to(n + 10);
            tb.odd_cycle(h + bad as u64, lo);
            tb.run_to(n + 16);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::tCL_abs, &[], |bad| {
        let mut out = Vec::new();
        for rate in [1066u32, 800, 333] {
            let (mut tb, n) = dev(Kind::S4, rate);
            tb.label = format!("tCL(abs) {rate}");
            let tm = tb.tm();
            let tck = tb.tck;
            tb.run_to(n + 4);
            tb.odd_cycle(tck * 56 / 100, tm.tch_abs_min_ps - bad as u64);
            let hi = tck / 2;
            let mut l = tck / 2;
            while l < tm.tch_abs_max_ps * (l + 1 + hi) / tck {
                l += 1;
            }
            tb.run_to(n + 10);
            tb.odd_cycle(hi, l + bad as u64);
            tb.run_to(n + 16);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- CA / CS_n setup, hold, pulse width
    case!(v, Rule::tIS, &[], |bad| {
        let mut o = io_cases(bad, &[0, 3]);
        o.extend(boot_io(bad, &[0, 3]));
        o
    });
    case!(v, Rule::tIH, &[], |bad| {
        let mut o = io_cases(bad, &[1, 2, 4]);
        o.extend(boot_io(bad, &[1, 2, 4]));
        o
    });
    case!(v, Rule::tIPW, &[], |bad| io_cases(bad, &[5, 6]));
    // ---------------------------------------------------------------- mode registers
    case!(v, Rule::tMRW, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            for rate in [800u32, 333] {
                let (mut tb, n) = dev(kind, rate);
                tb.label = format!("tMRW {kind:?} {rate}");
                let tm = tb.tm();
                tb.cmd(n, Cmd::Mrw { ma: 3, op: 2 });
                tb.act(n + lim(tm.tmrw, bad), 0, 1);
                tb.run_to(n + 40);
                out.push(tb);
            }
        }
        // MRW after MRW
        let (mut tb, n) = dev(Kind::S4, 800);
        tb.label = "tMRW MRW-MRW".into();
        let tm = tb.tm();
        tb.cmd(n, Cmd::Mrw { ma: 3, op: 2 });
        tb.cmd(n + lim(tm.tmrw, bad), Cmd::Mrw { ma: 3, op: 2 });
        // an SDRAM MRW is also only legal with the device idle (5.13.1): the previous MRW is still in progress
        tb.shadow = vec![Rule::mr_state];
        tb.run_to(n + 40);
        out.push(tb);
        out
    });
    case!(v, Rule::tMRR, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2, Kind::Nvm] {
            let (mut tb, n) = dev(kind, 800);
            tb.label = format!("tMRR {kind:?}");
            let tm = tb.tm();
            tb.cmd(n, Cmd::Mrr { ma: 8 });
            tb.cmd(n + lim(tm.tmrr, bad), Cmd::Mrr { ma: 8 });
            tb.run_to(n + 40);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::MRR_seq, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            for bl in [4u64, 8] {
                // after a read: BL/2
                let (mut tb, n) = dev(kind, 800);
                tb.label = format!("MRR_seq read {kind:?} BL{bl}");
                let tm = tb.tm();
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.trcd as u64;
                tb.rd(c, 0, 0, false);
                tb.cmd(c + lim((bl / 2) as u32, bad), Cmd::Mrr { ma: 8 });
                tb.run_to(c + 40);
                out.push(tb);
                // after a write: WL + 1 + BL/2 + RU(tWTR)
                let (mut tb, n) = dev(kind, 800);
                tb.label = format!("MRR_seq write {kind:?} BL{bl}");
                let tm = tb.tm();
                let wl = tb.wl();
                let n = tb.set_bl(n, bl);
                tb.act(n, 0, 1);
                let c = n + tm.trcd as u64;
                tb.wr(c, 0, 0, false);
                tb.cmd(c + lim((wl + 1 + bl / 2) as u32 + tm.twtr, bad), Cmd::Mrr { ma: 8 });
                tb.run_to(c + 60);
                out.push(tb);
            }
        }
        out
    });
    case!(v, Rule::mr_state, &[], |bad| {
        let mut out = Vec::new();
        for kind in [Kind::S4, Kind::S2] {
            // MRW with an active bank
            let (mut tb, n) = dev(kind, 800);
            tb.label = format!("mr_state active {kind:?}");
            let tm = tb.tm();
            if bad {
                tb.act(n, 0, 1);
                tb.cmd(n + tm.trcd as u64, Cmd::Mrw { ma: 3, op: 2 });
            } else {
                tb.cmd(n + tm.trcd as u64, Cmd::Mrw { ma: 3, op: 2 });
            }
            tb.run_to(n + 60);
            out.push(tb);
            // MRW while a bank precharges (tRPpb)
            let (mut tb, n) = dev(kind, 800);
            tb.label = format!("mr_state precharging {kind:?}");
            let tm = tb.tm();
            tb.act(n, 0, 1);
            let p = n + tm.tras as u64;
            tb.pre(p, 0);
            tb.cmd(p + lim(tm.trppb, bad), Cmd::Mrw { ma: 3, op: 2 });
            tb.run_to(p + 60);
            out.push(tb);
            // DQ calibration reads need the Idle state
            let (mut tb, n) = dev(kind, 800);
            tb.label = format!("mr_state DQ calibration {kind:?}");
            let tm = tb.tm();
            if bad {
                tb.act(n, 0, 1);
            }
            tb.cmd(n + tm.trcd as u64, Cmd::Mrr { ma: 32 });
            tb.run_to(n + 60);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::mr_value, &[], |bad| {
        let mut out = Vec::new();
        // (kind, register, reserved value, register written in the legal form, legal value); the MR1 legal value is the bench's own
        let items: [(Kind, u8, u8, u8, u8); 10] = [
            (Kind::S4, 1, 0x02, 1, 0),
            (Kind::S4, 2, 0x07, 2, 4),
            (Kind::S4, 2, 0x14, 2, 4),
            (Kind::S4, 3, 0x05, 3, 2),
            (Kind::S4, 3, 0x12, 3, 2),
            (Kind::S4, 11, 0x01, 8, 0),
            (Kind::S2, 16, 0x04, 16, 0x03),
            (Kind::S4, 1, 0x2C, 1, 0),
            (Kind::Nvm, 24, 0x03, 24, 0x01),
            (Kind::S4, 9, 0x00, 9, 0x00),
        ];
        for (kind, ma, bad_v, ma_ok, ok_v) in items {
            if bad && ma == 9 {
                continue;
            }
            let (mut tb, n) = dev(kind, 800);
            tb.label = format!("mr_value {kind:?} MR{ma} {bad_v:#x}");
            let (m, op) = if bad {
                (ma, bad_v)
            } else if ma_ok == 1 {
                (1, tb.mr1_op(4, false, false))
            } else {
                (ma_ok, ok_v)
            };
            tb.cmd(n, Cmd::Mrw { ma: m, op });
            tb.run_to(n + 20);
            out.push(tb);
        }
        // MR1 with a reserved BL code but valid nWR
        let (mut tb, n) = dev(Kind::S4, 800);
        tb.label = "mr_value MR1 BL code".into();
        let op = if bad { tb.mr1_op(4, false, false) & !7 } else { tb.mr1_op(8, false, false) };
        tb.cmd(n, Cmd::Mrw { ma: 1, op });
        tb.run_to(n + 20);
        out.push(tb);
        out
    });
    case!(v, Rule::RL_WL, &[], |bad| {
        let mut out = Vec::new();
        for &rate in &SD_BINS {
            let (mut tb, n) = dev(Kind::S4, rate);
            tb.label = format!("RL_WL MR2 {rate}");
            let tm = tb.tm();
            // MR2 code of RL/WL: 1 = 3/1, 2 = 4/2, 3 = 5/2, 4 = 6/3, 5 = 7/4, 6 = 8/4
            let code = match tm.rl_min {
                3 => 1,
                4 => 2,
                5 => 3,
                6 => 4,
                7 => 5,
                _ => 6,
            };
            if bad {
                if code == 1 {
                    continue;
                }
                tb.cmd(n, Cmd::Mrw { ma: 2, op: code - 1 });
            } else {
                tb.cmd(n, Cmd::Mrw { ma: 2, op: code });
            }
            tb.run_to(n + 20);
            out.push(tb);
            // nWR
            let (mut tb, n) = dev(Kind::S4, rate);
            tb.label = format!("RL_WL MR1 nWR {rate}");
            let tm = tb.tm();
            let nwr = tm.twr.clamp(3, 8);
            let nwr_used = if bad {
                if nwr == 3 {
                    continue;
                }
                nwr - 1
            } else {
                nwr
            };
            tb.cmd(n, Cmd::Mrw { ma: 1, op: (((nwr_used - 2) as u8) << 5) | 2 });
            tb.run_to(n + 20);
            out.push(tb);
        }
        // LPDDR2-N: RL / WL(NVM) of Table 103
        for (rate, w, trcd) in super::nvmcases::sets() {
            let (mut tb, n) = ready_cfg(super::nvmcases::nvm_cfg(rate, w, trcd));
            tb.label = format!("RL_WL MR2 NVM {rate}");
            let code = super::nvmcases::rlwl_code(&tb);
            if bad && code == 1 {
                continue;
            }
            tb.cmd(n, Cmd::Mrw { ma: 2, op: if bad { code - 1 } else { code } });
            tb.run_to(n + 20);
            out.push(tb);
        }
        out
    });
    // ---------------------------------------------------------------- ZQ calibration
    case!(v, Rule::tZQINIT, &[], |bad| zq_cases(bad, 0xFF, |t| t.tzqinit));
    case!(v, Rule::tZQCL, &[], |bad| zq_cases(bad, 0xAB, |t| t.tzqcl));
    case!(v, Rule::tZQCS, &[], |bad| zq_cases(bad, 0x56, |t| t.tzqcs));
    case!(v, Rule::tZQRESET, &[], |bad| zq_cases(bad, 0xC3, |t| t.tzqreset));
    case!(v, Rule::zq_state, &[], |bad| {
        let mut out = Vec::new();
        // calibration with an active bank (the MRW itself also needs idle banks)
        let (mut tb, n) = dev(Kind::S4, 800);
        tb.label = "zq_state active bank".into();
        let tm = tb.tm();
        if bad {
            tb.act(n, 0, 1);
            tb.shadow = vec![Rule::mr_state];
        }
        tb.cmd(n + tm.trcd as u64, Cmd::Mrw { ma: 10, op: 0xAB });
        tb.run_to(n + 400);
        out.push(tb);
        // CKE low during the calibration
        for (code, which) in [(0xABu8, "ZQCL"), (0x56, "ZQCS"), (0xC3, "ZQRESET")] {
            let (mut tb, n) = dev(Kind::S4, 800);
            tb.label = format!("zq_state CKE low {which}");
            let tm = tb.tm();
            let nck = match code {
                0xAB => tm.tzqcl,
                0x56 => tm.tzqcs,
                _ => tm.tzqreset,
            };
            tb.cmd(n, Cmd::Mrw { ma: 10, op: code });
            tb.cke(n + lim(nck, bad), false);
            tb.run_to(n + 400);
            out.push(tb);
        }
        out
    });
}

/// ZQ calibration commands: nothing may follow before the calibration time elapsed (S4 and NVM; LPDDR2-S2 ignores ZQ).
fn zq_cases(bad: bool, code: u8, nck: fn(&lpddr2::Timings) -> u32) -> Vec<Tb> {
    let mut out = Vec::new();
    for kind in [Kind::S4, Kind::Nvm] {
        for rate in [800u32, 333] {
            let (mut tb, n) = dev(kind, rate);
            tb.label = format!("ZQ {code:#x} {kind:?} {rate}");
            let tm = tb.tm();
            tb.cmd(n, Cmd::Mrw { ma: 10, op: code });
            tb.act(n + lim(nck(&tm), bad), 0, 1);
            tb.run_to(n + nck(&tm) as u64 + 20);
            out.push(tb);
        }
    }
    out
}

/// Setup / hold / pulse width of the CA bus and CS_n at both clock edges. Variants: 0 rising setup, 1 CS_n hold, 2 CA hold at the
/// rising edge, 3 falling setup, 4 falling hold, 5 CS_n pulse, 6 CA pulse.
/// The boot values tISb / tIHb (1150 ps, Table 103): an MRR during Device Auto-Initialization on the 20 ns boot clock.
fn boot_io(bad: bool, which: &[u8]) -> Vec<Tb> {
    let mut out = Vec::new();
    for &w in which {
        let opt = Options { dai_ps: Some(2_000_000_000), ..Options::default() };
        let mut tb = named(fresh(Kind::S4, 800, opt), format!("boot CA/CS variant {w}"));
        let r = up(&mut tb, 8);
        tb.cmd(r, reset());
        tb.run_to(r + 58);
        let tm = tb.tm();
        let (tis, tih) = (tm.tis_boot_ps, tm.tih_boot_ps);
        let half = tb.tck / 2;
        let b = bad as u64;
        let (mut sr, mut hr, mut sf, mut hf) = (tis.max(tih) + 200, tis.max(tih) + 200, tb.tck / 4, tih.max(tis) + 200);
        match w {
            0 => sr = tis - b,
            1 => hr = tih - b,
            2 => sf = half - (tih - b),
            3 => sf = tis - b,
            _ => hf = tih - b,
        }
        tb.cmd_ps(r + 60, Cmd::Mrr { ma: 0 }, sr, hr, sf, hf);
        tb.run_to(r + 70);
        out.push(tb);
    }
    out
}

fn io_cases(bad: bool, which: &[u8]) -> Vec<Tb> {
    let mut out = Vec::new();
    for &rate in &[1066u32, 800, 333] {
        for &w in which {
            let (mut tb, n) = dev(Kind::S4, rate);
            tb.label = format!("CA/CS variant {w} {rate}");
            let tm = tb.tm();
            let (tis, tih, ipw) = (tm.tis_ps, tm.tih_ps, tm.tipw_ps);
            let half = tb.tck / 2;
            let b = bad as u64;
            // defaults: wide CS_n pulse, setup / hold of the falling word far from their limits
            let (mut sr, mut hr, mut sf, mut hf) = (ipw.max(tis), ipw.max(tih), tb.tck / 4, ipw.max(tih));
            match w {
                0 => {
                    sr = tis - b;
                    sf = (half + sr - ipw).max(tis);
                }
                1 => {
                    hr = tih - b;
                }
                2 => {
                    sf = half - (tih - b);
                }
                3 => {
                    sf = tis - b;
                }
                4 => {
                    hf = tih - b;
                    sf = (ipw - hf + 50).max(tis);
                }
                5 => {
                    sr = tis;
                    hr = ipw - sr - b;
                    sf = (half + sr - ipw).max(tis);
                }
                _ => {
                    sr = tis;
                    sf = half + sr - ipw + b;
                    hr = ipw.max(tih);
                }
            }
            tb.cmd_ps(n, Cmd::Act { ba: 0, row: 0x15 }, sr, hr, sf, hf);
            tb.run_to(n + 20);
            out.push(tb);
        }
    }
    out
}
