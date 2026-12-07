// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Control gear-down mode (§4.18): entry during initialization and after self refresh exit, 2N operation, exit by
//! self refresh, and one negative / boundary positive per feature-owned rule.

mod common;
mod featutil;
use common::*;
use ddr4::features::gear_down::{GearDown, Mode};
use ddr4::{Bits, Density, RankState, Rule, Width};
use featutil::*;

/// `c` at its centre edge with the command bus static `setup` edges before and `hold` edges after, CS_n low only
/// at the centre: the N x tCK static command qualified by a 1N CS_n pulse (Figs 66/67).
fn static_cmd(h: &mut Harness, c: Cmd, setup: u64, hold: u64) -> u64 {
    let was = h.cs_high;
    h.cs_high = true;
    for _ in 0..setup {
        h.tick(c);
    }
    h.cs_high = false;
    let e = h.tick(c);
    h.cs_high = true;
    for _ in 0..hold {
        h.tick(c);
    }
    h.cs_high = was;
    e
}

/// The gear-down MRS (MR3 A3 = 1) with a static bus.
fn gd_mrs(h: &mut Harness, setup: u64, hold: u64) -> u64 {
    let c = mrs_with(h, 3, |op| op | 8);
    static_cmd(h, c, setup, hold)
}

fn tsync(h: &Harness) -> u64 {
    nck(h, "tSYNC_GEAR")
}

/// The sync pulse (NOP) at edge `at` with a static bus.
fn sync_pulse(h: &mut Harness, at: u64, setup: u64, hold: u64) -> u64 {
    h.until(at - setup);
    let e = static_cmd(h, Cmd::Nop, setup, hold);
    assert_eq!(e, at);
    e
}

/// Advance to an edge sampled in 2N mode (same parity as the sync pulse), then issue `c` on it and keep CS_n low
/// for the second clock of the 1/4-rate command.
fn cmd2n(h: &mut Harness, sync: u64, c: Cmd) -> u64 {
    while !(h.dev.cycle() + 1 - sync).is_multiple_of(2) {
        h.tick(Cmd::Des);
    }
    let e = h.tick(c);
    h.tick(c);
    e
}

fn mode(h: &Harness) -> Mode {
    h.dev.feature::<GearDown>().unwrap().mode()
}

/// Gear-down entry after initialization: MRS, sync pulse, and the first command tCMD_GEAR later. Returns
/// (harness, MRS edge, sync edge).
fn entered() -> (Harness, u64, u64) {
    let mut h = ready32();
    let m = gd_mrs(&mut h, 2, 2);
    assert_eq!(mode(&h), Mode::WaitSync { mrs: m });
    let s = m + tsync(&h);
    sync_pulse(&mut h, s, 2, 2);
    assert_eq!(mode(&h), Mode::TwoN { sync: s });
    (h, m, s)
}

/// NOP is the gear-down sync pulse (Table 35 note 10): it is not a `NOP(use)` finding there, while the same NOP outside Gear Down
/// mode is (tests/f_nop.rs); the NOP is not a command for the tCMD_GEAR spacing either.
#[test]
fn nop_in_gear_down_is_not_a_nop_use_finding() {
    let (mut h, _m, s) = entered();
    assert!(!h.rules().contains(&Rule::nop_use), "{}", h.fmt_viol());
    let tcmd = nck(&h, "tCMD_GEAR");
    // a NOP inside tCMD_GEAR after the sync pulse is no spacing violation either
    cmd2n(&mut h, s, Cmd::Nop);
    h.until(s + tcmd + 8);
    assert!(!h.rules().contains(&Rule::nop_use), "{}", h.fmt_viol());
    assert!(!h.rules().contains(&Rule::tCMD_GEAR), "{}", h.fmt_viol());
}

#[test]
fn gear_down_entry_and_2n_operation() {
    let (mut h, _m, s) = entered();
    let tcmd = nck(&h, "tCMD_GEAR");
    assert_eq!(tcmd, nck(&h, "tMOD"));
    h.until(s + tcmd);
    let a = cmd2n(&mut h, s, act0());
    assert_eq!(a, s + tcmd);
    // WR at the first even edge after tRCD, with data; the command is held two clocks.
    let trcd = h.dev.timings().core.trcd.nck;
    let target = a + trcd as u64 + (trcd as u64 % 2);
    h.until(target);
    let data: Vec<u32> = (1..=8).collect();
    let w = h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        &data,
        &WriteOpts::default(),
    );
    assert_eq!((w - s) % 2, 0);
    h.tick(Cmd::Wr {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    });
    // RD after WL + 4 + tWTR_L, on an even edge.
    let wl = h.dev.latency().wl() as u64;
    let twtr = nck(&h, "tWTR_L");
    let mut r = w + wl + 4 + twtr;
    r += (r - s) % 2;
    h.until(r);
    let rd = Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    };
    let rc = cmd2n(&mut h, s, rd);
    h.des(60);
    h.assert_clean();
    let reads = h.take_reads();
    assert_eq!(reads.len(), 8);
    let rl = h.dev.latency().rl() as u64;
    assert_eq!(reads[0].0, rc + rl);
    let got: Vec<u32> = reads.iter().map(|x| x.1.val).collect();
    assert_eq!(got, data);
}

/// The control pins are sampled on every second edge: a command whose CS_n is low only on the other edge is not
/// seen, and a command held two clocks executes once.
#[test]
fn gear_down_samples_every_second_edge() {
    let (mut h, _m, s) = entered();
    let tcmd = nck(&h, "tCMD_GEAR");
    h.until(s + tcmd + 1); // an odd-phase edge
    h.tick(act0());
    h.des(6);
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
    h.assert_clean();
    // the same ACT on the sampled edge, held for two clocks, opens the bank once (a second ACT would be STATE)
    cmd2n(&mut h, s, act0());
    h.des(6);
    h.assert_clean();
    assert_ne!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
}

/// 2N -> 1N only by self refresh (§4.18); after the exit commands are sampled on every edge again, and gear-down
/// can be entered once more.
#[test]
fn gear_down_exit_by_self_refresh_and_reentry() {
    let (mut h, _m, s) = entered();
    let tcmd = nck(&h, "tCMD_GEAR");
    h.until(s + tcmd);
    // SRE with CKE held low for the two clocks of the 1/4-rate command.
    h.cke = false;
    let sre = cmd2n(&mut h, s, Cmd::Ref { bg0: false });
    h.des(2);
    assert!(matches!(mode(&h), Mode::OneN));
    h.until(sre + nck(&h, "tCKESR") + 4);
    h.cke = true;
    let srx = h.tick(Cmd::Des);
    // back in 1N: back-to-back commands on consecutive edges are both sampled
    let txs = nck(&h, "tXS");
    h.until(srx + txs);
    h.tick(act0());
    h.tick(Cmd::Act {
        bg: 1,
        ba: 0,
        row: 1,
    });
    h.des(4);
    // tRRD_S = 4 nCK: the second ACT one clock later is a tRRD_S violation only because it executed
    assert_eq!(h.rules(), [Rule::tRRD_S].into_iter().collect());
    // re-entry after the exit: MRS at tXS, sync pulse, 2N again
    let mut h = h;
    h.clear();
    let core = h.dev.timings().core;
    h.des(core.tras.nck as u64);
    h.tick(Cmd::Prea);
    h.des(core.trp.nck as u64);
    let m = gd_mrs(&mut h, 2, 2);
    let s2 = m + tsync(&h);
    sync_pulse(&mut h, s2, 2, 2);
    assert_eq!(mode(&h), Mode::TwoN { sync: s2 });
}

/// Full initialization in gear-down (Fig 66): the gear-down MRS is the first MRS (MR3), tXPR after CKE high, the
/// sync pulse, then the rest of the MRS sequence and ZQCL in 2N.
fn init_gd(delta: i64) -> Harness {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-3200AA", 625);
    let s = MrSetup::default();
    let k = InitKnobs {
        stop_after_cke: true,
        ..InitKnobs::default()
    };
    let c0 = h.init_with(&s, &k);
    let tm = h.dev.timings().clone();
    let ops = h.mr_values(&s);
    let at = (c0 as i64 + tm.t("tXPR").nck + delta) as u64;
    h.until(at - 2);
    let m = static_cmd(
        &mut h,
        Cmd::Mrs {
            mr: 3,
            op: ops[3] | 8,
        },
        2,
        2,
    );
    assert_eq!(m, at);
    let ts = tm.param("tSYNC_GEAR").unwrap().min.time().unwrap().nck as u64;
    let sync = sync_pulse(&mut h, m + ts, 2, 2);
    h.until(sync + tm.t("tCMD_GEAR").nck as u64);
    let mut next = h.dev.cycle() + 1;
    for mr_i in [6u32, 5, 4, 2, 1, 0] {
        h.until(next);
        let e = cmd2n(
            &mut h,
            sync,
            Cmd::Mrs {
                mr: mr_i,
                op: ops[mr_i as usize],
            },
        );
        next = e + tm.t("tMRD").nck as u64;
        next += (next - sync) % 2;
    }
    let z = {
        h.until(e_after(&h, next - tm.t("tMRD").nck as u64 + tm.t("tMOD").nck as u64, sync));
        cmd2n(&mut h, sync, Cmd::Zqcl)
    };
    h.until(z + tm.t("tZQinit").nck as u64 + 2);
    h.des(2);
    h
}

fn e_after(_h: &Harness, c: u64, sync: u64) -> u64 {
    c + (c - sync) % 2
}

#[test]
fn gear_down_initialization() {
    let h = init_gd(0);
    h.assert_clean();
    assert_eq!(h.dev.rank_state(), RankState::Idle);
    assert!(h.dev.mode_registers().geardown());
}

// ------------------------------------------------------------------------------------------------ CHK

fn gear_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // The sync pulse tSYNC_GEAR (= tMOD + 4 nCK, even) after the gear-down MRS.
    case!(Rule::tSYNC_GEAR, &[], |bad| {
        let mut h = ready32();
        let m = gd_mrs(&mut h, 2, 2);
        let t = tsync(&h);
        assert_eq!(t % 2, 0);
        sync_pulse(&mut h, gap(m, t, bad), 2, 2);
        h.des(30);
        h
    });
    // A command tCMD_GEAR (= tMOD) after the sync pulse (even edges only: two clocks inside).
    case!(Rule::tCMD_GEAR, &[], |bad| {
        let (mut h, _m, s) = entered();
        let t = nck(&h, "tCMD_GEAR");
        let at = s + t - 2 * bad as u64;
        h.until(at);
        let e = cmd2n(&mut h, s, act0());
        assert_eq!(e, at);
        h.des(6);
        h
    });
    // The gear-down MRS tXPR_GEAR (= tXPR) after CKE high during initialization (the core's tXPR fires as well).
    case!(Rule::tXPR_GEAR, &[Rule::tXPR], |bad| init_gd(-(bad as i64)));
    // The gear-down MRS tXS (MR4 A9 = 0) after SRX.
    case!(Rule::tXS_GEAR, &[], |bad| {
        let mut h = ready32();
        h.cke = false;
        let sre = h.tick(Cmd::Ref { bg0: false });
        h.until(sre + nck(&h, "tCKESR") + 4);
        h.cke = true;
        let srx = h.tick(Cmd::Des);
        let t = h.dev.timings().param("tXS_GEAR").unwrap().min.time().unwrap().nck as u64;
        assert_eq!(t, nck(&h, "tXS"));
        let at = gap(srx, t, bad);
        h.until(at - 2);
        let m = gd_mrs(&mut h, 2, 2);
        assert_eq!(m, at);
        h.des(4);
        h
    });
    // The command bus static tGEAR_setup (2 nCK) before the gear-down MRS and tGEAR_hold (2 nCK) after it.
    case!(Rule::tGEAR_setup, &[], |bad| {
        let mut h = ready32();
        let setup = h.dev.timings().param("tGEAR_setup").unwrap().min.time().unwrap().nck as u64;
        assert_eq!(setup, 2);
        gd_mrs(&mut h, setup - bad as u64, 2);
        h.des(6);
        h
    });
    case!(Rule::tGEAR_hold, &[], |bad| {
        let mut h = ready32();
        let hold = h.dev.timings().param("tGEAR_hold").unwrap().min.time().unwrap().nck as u64;
        assert_eq!(hold, 2);
        gd_mrs(&mut h, 2, hold - bad as u64);
        h.des(6);
        h
    });
    // 1/4-rate operation needs AL = 0 or CL - 2 (and even CL, WR, RTP, CWL, CAL, PL).
    case!(Rule::geardown_mr, &[], |bad| {
        let mut h = featured(Width::X8, Density::Gb8, "DDR4-3200AA", 625);
        h.init(&MrSetup {
            al: bad as u32,
            ..MrSetup::default()
        });
        h.assert_clean();
        gd_mrs(&mut h, 2, 2);
        h.des(6);
        h
    });
    v
}

#[test]
fn chk_gear_down_rules() {
    run_cases_both(gear_cases);
}

#[test]
fn chk_gear_down_rules_are_covered() {
    assert_covers(
        &gear_cases(),
        &[
            Rule::tSYNC_GEAR,
            Rule::tCMD_GEAR,
            Rule::tXPR_GEAR,
            Rule::tXS_GEAR,
            Rule::tGEAR_setup,
            Rule::tGEAR_hold,
            Rule::geardown_mr,
        ],
    );
}

// ------------------------------------------------------------------------------------------------ more rules

/// Gear-down is not supported below DDR4-2666 (Table 70 note 1).
/// Gear-down entered after a self refresh exit: a read needs tDLLK after the sync pulse (the 2N lattice makes the
/// limit visible one command slot, 2 nCK, early).
#[test]
fn gear_down_after_self_refresh_waits_tdllk_before_a_read() {
    for bad in [false, true] {
        let mut h = ready32();
        h.cke = false;
        let sre = h.tick(Cmd::Ref { bg0: false });
        h.until(sre + nck(&h, "tCKESR") + 4);
        h.cke = true;
        let srx = h.tick(Cmd::Des);
        let t = h.dev.timings().param("tXS_GEAR").unwrap().min.time().unwrap().nck as u64;
        h.until(srx + t - 2);
        let m = gd_mrs(&mut h, 2, 2);
        let ts = tsync(&h);
        let sync = sync_pulse(&mut h, m + ts, 2, 2);
        let tcmd = nck(&h, "tCMD_GEAR");
        h.until(sync + tcmd);
        let a = cmd2n(&mut h, sync, act0());
        let trcd = h.dev.timings().core.trcd.nck as u64;
        h.until(a + trcd + 2);
        let tdllk = nck(&h, "tDLLK");
        assert_eq!(tdllk % 2, 0);
        h.until(sync + tdllk - 2 * bad as u64);
        let rd = Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        };
        cmd2n(&mut h, sync, rd);
        h.des(40);
        let want: std::collections::BTreeSet<Rule> = if bad {
            [Rule::tDLLK].into_iter().collect()
        } else {
            Default::default()
        };
        assert_eq!(h.rules(), want, "bad {bad}: {}", h.fmt_viol());
    }
}

/// The sync pulse must be on an even clock boundary, so the CHK case at tSYNC_GEAR - 1 is reported by the evenness
/// check even without the minimum; the minimum itself is probed one even step (2 nCK) early.
#[test]
fn sync_pulse_two_clocks_before_tsync_gear_is_reported() {
    for bad in [false, true] {
        let mut h = ready32();
        let m = gd_mrs(&mut h, 2, 2);
        let t = tsync(&h);
        sync_pulse(&mut h, m + t - 2 * bad as u64, 2, 2);
        h.des(30);
        let want: std::collections::BTreeSet<Rule> = if bad {
            [Rule::tSYNC_GEAR].into_iter().collect()
        } else {
            Default::default()
        };
        assert_eq!(h.rules(), want, "bad {bad}: {}", h.fmt_viol());
    }
}

/// One clock inside tSYNC_GEAR (an odd distance): the evenness check reports it as well, but the minimum itself must name
/// tSYNC_GEAR's limit in its own message (a limit one clock smaller would leave only the evenness message).
#[test]
fn sync_pulse_one_clock_before_tsync_gear_is_reported_against_the_minimum() {
    let mut h = ready32();
    let m = gd_mrs(&mut h, 2, 2);
    let t = tsync(&h);
    sync_pulse(&mut h, m + t - 1, 2, 2);
    h.des(30);
    assert_eq!(h.rules(), [Rule::tSYNC_GEAR].into_iter().collect(), "{}", h.fmt_viol());
    assert!(h.fmt_viol().contains(&format!("{} nCK after the gear-down MRS < tSYNC_GEAR {t} nCK", t - 1)), "{}", h.fmt_viol());
    // at the limit: clean
    let mut h = ready32();
    let m = gd_mrs(&mut h, 2, 2);
    sync_pulse(&mut h, m + t, 2, 2);
    h.des(30);
    h.assert_clean();
}

/// tCMD_GEAR (= tMOD, even at DDR4-2666+) is checked on the 2N lattice: a command one step (2 nCK) inside is reported with the limit in
/// the message, one clock inside it lands on the unsampled odd edge (no command at all), and at the limit it is clean (mutation report E6).
#[test]
fn command_inside_tcmd_gear_one_step_and_one_clock() {
    let t = {
        let (h, _m, _s) = entered();
        nck(&h, "tCMD_GEAR")
    };
    assert_eq!(t % 2, 0, "tCMD_GEAR is even, so +-1 nCK cannot change a verdict on the 2N lattice");
    let (mut h, _m, s) = entered();
    h.until(s + t - 2);
    cmd2n(&mut h, s, act0());
    h.des(6);
    assert_eq!(h.rules(), [Rule::tCMD_GEAR].into_iter().collect(), "{}", h.fmt_viol());
    assert!(h.fmt_viol().contains(&format!("{} nCK after the sync pulse < tCMD_GEAR {t} nCK", t - 2)), "{}", h.fmt_viol());
    let (mut h, _m, s) = entered();
    h.until(s + t - 1);
    h.tick(act0());
    h.tick(Cmd::Des);
    h.des(6);
    assert!(!h.rules().contains(&Rule::tCMD_GEAR), "{}", h.fmt_viol());
    let (mut h, _m, s) = entered();
    h.until(s + t);
    cmd2n(&mut h, s, act0());
    h.des(6);
    assert!(!h.rules().contains(&Rule::tCMD_GEAR), "{}", h.fmt_viol());
}

#[test]
fn gear_down_not_below_2666() {
    let mut h = ready24();
    gd_mrs(&mut h, 2, 2);
    h.des(6);
    assert!(h.rules().contains(&Rule::geardown_mr), "{}", h.fmt_viol());
}

/// Writing MR3 A3 from 1 to 0 outside self refresh is reported (data may be lost).
#[test]
fn gear_down_2n_to_1n_by_mrs_is_reported() {
    let (mut h, _m, s) = entered();
    h.until(s + nck(&h, "tCMD_GEAR"));
    let c = mrs_with(&h, 3, |op| op & !8);
    cmd2n(&mut h, s, c);
    h.des(6);
    assert_eq!(h.rules(), [Rule::geardown_mr].into_iter().collect());
}

/// Only DES is allowed between the gear-down MRS and the sync pulse.
#[test]
fn gear_down_only_des_before_the_sync_pulse() {
    let mut h = ready32();
    let m = gd_mrs(&mut h, 2, 2);
    h.until(m + 10);
    h.tick(act0());
    h.des(4);
    assert_eq!(h.rules(), [Rule::tSYNC_GEAR].into_iter().collect());
    // the swallowed ACT never reached the core
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
}

/// An odd-latency MR setting written while 1/4-rate operation is on is reported.
#[test]
fn gear_down_even_settings_stay_required() {
    let (mut h, _m, s) = entered();
    h.until(s + nck(&h, "tCMD_GEAR"));
    // AL = CL-1 is not allowed in 1/4 rate (only 0 or CL-2)
    let c = mrs_with(&h, 1, |op| {
        ddr4::mr::encode_field(ddr4::mr::field(1, "Additive Latency"), op, 1)
    });
    cmd2n(&mut h, s, c);
    h.des(6);
    assert!(h.rules().contains(&Rule::geardown_mr), "{}", h.fmt_viol());
    let _ = Bits::known(0);
}
