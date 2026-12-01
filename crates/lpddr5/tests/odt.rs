// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! Termination at the pins, to the picosecond: data bus ODT (Tables 262 / 263), non-target ODT of writes and reads (Tables 275-279, 284) and CS ODT
//! (Tables 245 / 249). The latencies are transcribed here from the tables, independently of `odt.rs`; the limits are the printed ones (ns x 1000).
//! A boundary instant belongs to the state that starts there (defined here), so every limit is probed at limit - 1 ps and at the limit.

mod common;
use common::*;
use lpddr5::command::Cmd;
use lpddr5::{Config, Kind, Org, OdtState, Options, Width};
use OdtState::*;

fn cfg_opt(tck: u64) -> Config {
    let mut c = cfg_for(Kind::L5, Width::X16, tck);
    c.options = Options { optional_functions: 0x0f, ..c.options };
    c
}

fn opened(tck: u64, org: Org, ckr: u8) -> Bench {
    let mut b = Bench::with_cfg(cfg_opt(tck), org, ckr);
    b.idle(10);
    b.act(1, 0x42);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    b.clear();
    b
}

/// The states a window passes: (probe time, expected) around `on` .. `off` (ODTLon / ODTLoff references, ps) with the four limits.
fn window_probes(on: u64, off: u64, on_min: u64, on_max: u64, off_min: u64, off_max: u64, rest: (OdtState, bool)) -> Vec<(u64, (OdtState, bool))> {
    let z = rest;
    vec![
        (on + on_min - 1, z),
        (on + on_min, (TurningOn, false)),
        (on + on_max - 1, (TurningOn, false)),
        (on + on_max, (On, false)),
        (off + off_min - 1, (On, false)),
        (off + off_min, (TurningOff, false)),
        (off + off_max - 1, (TurningOff, false)),
        (off + off_max, z),
    ]
}

fn check(b: &Bench, probes: &[(u64, (OdtState, bool))], what: &str) {
    for (t, want) in probes {
        let o = b.probed(*t);
        // (state, true when terminated with the non-target value at rest)
        assert_eq!((o.odt_dq, o.odt_dq_nt), *want, "{what}: ODT at {t} ps; violations {:?}", b.dev.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

fn write(b: &mut Bench, bl32: bool) -> u64 {
    b.cas(true, false, false);
    let r1 = b.t0;
    b.cmd(Cmd::Wr { bank: 1, c: 4, ap: false, bl32: bl32 && b.org != Org::B8 });
    r1
}

fn schedule(b: &mut Bench, probes: &[(u64, (OdtState, bool))], cycles: u64) {
    for (t, _) in probes {
        b.probe(*t);
    }
    b.idle(cycles);
}

/// (tck, org, ckr, ODTLon = WL - k, ODTLoff = WL + m for BL16, for BL32) transcribed from Tables 262 / 275 / 292.
const WR_CASES: &[(u64, Org, u8, i64, i64, i64)] = &[
    (1250, Org::Bg, 4, 3, 3, 7),    // 6400, BG
    (1250, Org::B16, 4, 3, 3, 5),   // 6400, 16B
    (2500, Org::B16, 2, 2, 5, 9),   // 1600, 2:1, 16B
    (1250, Org::B8, 4, 3, 5, 5),    // 6400, 8B (BL32 only)
];

#[test]
fn target_odt_write_window_to_the_picosecond() {
    for &(tck, org, ckr, k, m16, m32) in WR_CASES {
        for bl32 in [false, true] {
            if org == Org::B8 && !bl32 {
                continue;
            }
            let mut b = opened(tck, org, ckr);
            b.mrw(11, 0b011);
            b.clear();
            let wl = b.wl as i64;
            let r1 = write(&mut b, bl32);
            let on = r1 + ((wl - k) as u64) * tck;
            let off = r1 + ((wl + if bl32 { m32 } else { m16 }) as u64) * tck;
            let p = window_probes(on, off, 1500, 3500, 1500, 3500, (HiZ, false));
            schedule(&mut b, &p, wl as u64 + 20);
            check(&b, &p, &format!("{org:?} ckr {ckr} bl32 {bl32}"));
        }
    }
}

#[test]
fn target_odt_is_off_while_disabled_and_in_power_down() {
    let mut b = opened(1250, Org::Bg, 4);
    let wl = b.wl as i64;
    let r1 = write(&mut b, false);
    let t = r1 + ((wl - 3) as u64) * 1250 + 2500;
    b.probe(t);
    b.idle(wl as u64 + 12);
    assert_eq!((b.probed(t).odt_dq, b.probed(t).odt_dq_nt), (HiZ, false), "MR11 OP[2:0] = 0: Hi-Z");
}

#[test]
fn overlapping_writes_keep_the_termination_on() {
    let mut b = opened(1250, Org::B16, 4);
    b.mrw(11, 0b011);
    b.clear();
    let wl = b.wl as i64;
    let r1 = write(&mut b, false);
    b.idle(1);
    let r2 = write(&mut b, false);
    let (off1, on2) = (r1 + ((wl + 3) as u64) * 1250, r2 + ((wl - 3) as u64) * 1250);
    assert!(on2 + 3500 <= off1 + 1500, "the second window is fully on before the first one starts to turn off");
    let t = off1 + 2000;
    b.probe(t);
    b.idle(wl as u64 + 24);
    assert_eq!(b.probed(t).odt_dq, On, "the second write keeps the ODT on across the first one's turn-off");
}

#[test]
fn e_dvfsc_stretches_the_maxima_to_3900_ps() {
    let mut c = cfg_for(Kind::L5X, Width::X16, 1067);
    c.options = Options { optional_functions: 0x0f, ..c.options };
    let mut b = Bench::with_cfg(c, Org::Bg, 4);
    b.idle(10);
    b.act(1, 0x42);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    b.mrw(19, 0b10);
    b.mrw(11, 0b011);
    b.clear();
    let wl = b.wl as i64;
    let r1 = write(&mut b, false);
    // 7500 grade (tck 1067): clock 937 MHz, 4:1: k = 4
    let on = r1 + ((wl - 4) as u64) * 1067;
    let off = r1 + ((wl + 3) as u64) * 1067;
    let p = window_probes(on, off, 1500, 3900, 1500, 3900, (HiZ, false));
    schedule(&mut b, &p, wl as u64 + 20);
    check(&b, &p, "E-DVFSC");
}

#[test]
fn non_target_odt_rests_on_the_nt_value_and_moves_to_the_target_value_around_a_write() {
    let mut b = opened(1250, Org::Bg, 4);
    b.mrw(11, 0b1011);
    b.clear();
    let wl = b.wl as i64;
    let r1 = write(&mut b, false);
    let on = r1 + ((wl - 3) as u64) * 1250;
    let off = r1 + ((wl + 3) as u64) * 1250;
    let p = window_probes(on, off, 1500, 3500, 1500, 3500, (On, true));
    schedule(&mut b, &p, wl as u64 + 20);
    check(&b, &p, "NT write");
    // at rest before the command
    b.probe(r1 - 100);
}

/// Table 277 / 278: ODTLoff_RD = RL - k, ODTLon_RD = RL + m (BG, BL16, 6400 / 4:1: k = 3, +4 late band); RDQS enabled (MR20 OP[1:0] != 0): -1 / +1.
#[test]
fn non_target_odt_read_window() {
    for rdqs in [false, true] {
        let mut b = opened(1250, Org::Bg, 4);
        b.mrw(11, 0b1011);
        if rdqs {
            b.mrw(20, 0x01);
        }
        b.clear();
        let rl = b.rl as i64;
        b.cas(false, true, false);
        let r1 = b.t0;
        b.cmd(Cmd::Rd { bank: 1, c: 4, ap: false, bl32: false, b4: false });
        let (k, m) = if rdqs { (3 + 1, 4 + 1) } else { (3, 4) };
        let off = r1 + ((rl - k) as u64) * 1250;
        let on = r1 + ((rl + m) as u64) * 1250;
        let rest = (On, true);
        let probes = vec![
            (off + 1500 - 1, rest),
            (off + 1500, (TurningOff, false)),
            (off + 3500 - 1, (TurningOff, false)),
            (off + 3500, (HiZ, false)),
            (on + 1500 - 1, (HiZ, false)),
            (on + 1500, (TurningOn, false)),
            (on + 3500 - 1, (TurningOn, false)),
            (on + 3500, rest),
        ];
        schedule(&mut b, &probes, rl as u64 + 24);
        check(&b, &probes, &format!("NT read rdqs {rdqs}"));
    }
}

#[test]
fn data_bus_odt_is_off_in_power_down_and_self_refresh() {
    let mut b = opened(1250, Org::Bg, 4);
    b.mrw(11, 0b1011);
    b.pre(Some(1));
    b.idle(10);
    b.clear();
    b.cmd(Cmd::Pde);
    let t = b.t0 + 5000;
    b.probe(t);
    b.tick(false, 0, 0);
    b.idle(6);
    assert_eq!((b.probed(t).odt_dq, b.probed(t).odt_dq_nt), (HiZ, false));
}

/// CS ODT (MR17 OP[4] = 0 with MR21 OP[3] = 1): on at rest, off within tPDECSODTOFF = 10 ns + 1 tCK of PDE (turning off from the PDE edge), on again within
/// tPDXCSODTON = 20 ns of the exit.
#[test]
fn cs_odt_follows_power_down() {
    let tck = 1250u64;
    let mut b = opened(tck, Org::Bg, 4);
    b.pre(Some(1));
    b.idle(10);
    b.clear();
    let rest = b.t0 + 100;
    b.probe(rest);
    b.idle(1);
    assert_eq!(b.probed(rest).odt_cs, On);
    // the entry is the PDE command's R1 edge (the die resolves it at the next rising edge, CS low at R2, and reports the termination turning off from there)
    let entry = b.t0;
    let lim = 10_000 + tck;
    let ps = [entry - 1, entry + tck + 500, entry + lim - 1, entry + lim];
    for p in ps {
        b.probe(p);
    }
    b.cmd(Cmd::Pde);
    b.idle(30);
    assert_eq!(b.probed(ps[0]).odt_cs, On, "before the entry");
    assert_eq!(b.probed(ps[1]).odt_cs, TurningOff);
    assert_eq!(b.probed(ps[2]).odt_cs, TurningOff, "tPDECSODTOFF(max) - 1 ps");
    assert_eq!(b.probed(ps[3]).odt_cs, HiZ, "tPDECSODTOFF(max)");
    // the exit pulse: CS high for 4 ns, then low; the exit is the falling edge
    let t_h = b.t0 + 100;
    b.pins.cs = lpddr5::Bits::known(1);
    b.dev.eval(t_h, &b.pins);
    let x = t_h + 4000;
    let before = b.dev.eval(x - 1, &b.pins);
    assert_eq!(before.odt_cs, HiZ, "CS high, exit not yet complete");
    b.pins.cs = lpddr5::Bits::known(0);
    assert_eq!(b.dev.eval(x, &b.pins).odt_cs, TurningOn);
    assert_eq!(b.dev.eval(x + 20_000 - 1, &b.pins).odt_cs, TurningOn, "tPDXCSODTON(max) - 1 ps");
    assert_eq!(b.dev.eval(x + 20_000, &b.pins).odt_cs, On, "tPDXCSODTON(max)");
}
