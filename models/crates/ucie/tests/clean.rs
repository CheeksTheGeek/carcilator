// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A legal link trains with no violation of any rule, in every configuration the models support.

mod common;
use common::*;
use ucie::phy::*;
use ucie::pins::{Geometry, Level};

fn clean(name: &str, g: Geometry, rev: bool, cont: bool, stuck: Option<(usize, Level)>) {
    let (mut a, mut b) = cfgs(g);
    a.cont = cont;
    b.cont = cont;
    let mut l = ucie::link::Link::new(a, b, rev);
    if let Some(s) = stuck {
        l.a_to_b.stuck.push(s);
    }
    let r = run_checked(&mut l, 4_000_000, 20_000);
    assert!(r.reached, "{name}: did not reach ACTIVE (a={:02x} b={:02x})", l.a.st, l.b.st);
    assert!(r.ids.is_empty(), "{name}: violations {:?}\n{}", r.ids, r.text);
    assert!(r.msgs > 100 && r.frames > 100 && r.id_windows >= 2 && r.lfsr_windows >= 4, "{name}: checker saw too little: {} msgs {} frames {} id {} lfsr", r.msgs, r.frames, r.id_windows, r.lfsr_windows);
}

#[test]
fn std16_strobe() {
    clean("std16", Geometry::STD16, false, false, None);
}

#[test]
fn std16_continuous_clock() {
    clean("std16 cont", Geometry::STD16, false, true, None);
}

#[test]
fn std16_reversed() {
    clean("std16 reversed", Geometry::STD16, true, false, None);
}

#[test]
fn std16_degrade() {
    clean("std16 degrade", Geometry::STD16, false, false, Some((3, Level::Lo)));
}

#[test]
fn adv64_clean() {
    clean("adv64", Geometry::ADV64, false, false, None);
}

#[test]
fn adv64_repair_with_reversal() {
    clean("adv64 repair", Geometry::ADV64, true, false, Some((7, Level::Hi)));
}

#[test]
fn std8_and_adv32() {
    clean("std8", Geometry::STD8, false, false, None);
    clean("adv32", Geometry::ADV32, false, true, None);
}

#[test]
fn flits_with_retry_are_clean() {
    for (g, rev, cont) in [(Geometry::STD16, false, false), (Geometry::STD16, true, true), (Geometry::STD8, false, false)] {
        let (mut a, mut b) = cfgs(g);
        a.cont = cont;
        b.cont = cont;
        let mut l = ucie::link::Link::new(a, b, rev);
        let r = run_checked_ad(&mut l, 4_000_000, 300);
        assert!(r.reached, "{g:?}: not done: {:?} {:?}", l.ada.as_ref().map(|a| a.cnt.clone()), l.adb.as_ref().map(|a| a.cnt.clone()));
        assert!(r.ids.is_empty(), "{g:?}: violations {:?}\n{}", r.ids, r.text);
    }
}

#[test]
fn rdi_active_is_reached() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = ucie::link::Link::new(a, b, false);
    let r = run_checked(&mut l, 4_000_000, 1000);
    assert!(r.reached && l.a.rdi_sts == RDI_ACTIVE);
}

fn pm_roundtrip(kind: u8) {
    use ucie::seq_table::{S_ACTIVE, S_L1, S_L2};
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = ucie::link::Link::new(a, b, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, l.a.cfg.ms);
    let pm = if kind == RDI_L1 { S_L1 } else { S_L2 };
    let mut phase = 0;
    let mut hold = 0u64;
    for _ in 0..30_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        match phase {
            0 if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE => {
                // (no Adapters in this harness: the Adapter LSM handshake that precedes the RDI request, UC-PM6, is not part of what it exercises)
                chk.assume_pm_adapter(0, kind);
                chk.assume_pm_adapter(1, kind);
                l.a.rdi_req = kind;
                l.b.rdi_req = kind;
                phase = 1;
            }
            1 if l.a.st == pm && l.b.st == pm && l.a.rdi_sts == kind && l.b.rdi_sts == kind => phase = 2,
            2 => {
                hold += 1;
                if hold > 20_000 {
                    l.a.rdi_req = RDI_ACTIVE;
                    l.b.rdi_req = RDI_ACTIVE;
                    phase = 3;
                }
            }
            3 if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE && l.a.rdi_sts == RDI_ACTIVE && l.b.rdi_sts == RDI_ACTIVE => {
                phase = 4;
                break;
            }
            _ => {}
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    assert_eq!(phase, 4, "stuck in phase {phase}: a {} b {} sts {} {}\n{text}", l.a.st, l.b.st, l.a.rdi_sts, l.b.rdi_sts);
    assert!(chk.rule_ids().is_empty(), "{text}");
}

#[test]
fn l1_entry_and_exit_are_clean() {
    pm_roundtrip(RDI_L1);
}

#[test]
fn l2_entry_and_exit_are_clean() {
    pm_roundtrip(RDI_L2);
}

/// Formats 1 (Raw) and 2 (68B flits with PDS tokens) over the pins, straight and reversed boards, Standard x16 / x8 and an Advanced x64 package: zero violations, every payload
/// arrives, the PDS tokens cross the link.
#[test]
fn raw_and_68b_formats_are_clean() {
    for fmt in [1u8, 2] {
        for (g, rev) in [(Geometry::STD16, false), (Geometry::STD16, true), (Geometry::STD8, false), (Geometry::ADV64, false)] {
            let (a, b) = cfgs(g);
            let mut l = ucie::link::Link::new(a, b, rev);
            l.ada = Some(ucie::d2d::Adapter::with_format(120, fmt));
            l.adb = Some(ucie::d2d::Adapter::with_format(120, fmt));
            let r = run_checked_ad(&mut l, 6_000_000, 120);
            let (ca, cb) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
            assert!(r.reached, "fmt {fmt} {g:?}: not done: {:?} {:?}", ca.cnt, cb.cnt);
            assert!(r.ids.is_empty(), "fmt {fmt} {g:?}: violations {:?}\n{}", r.ids, r.text);
            assert_eq!((ca.fmt, cb.fmt), (fmt, fmt));
            assert!(ca.cnt.payload_bad + cb.cnt.payload_bad == 0 && ca.pds_err + cb.pds_err == 0);
            eprintln!("fmt {fmt} {g:?} rev {rev}: pds_tx {} {} flits {} {} replays {} {}", ca.pds_tx, cb.pds_tx, ca.f2_tx, cb.f2_tx, ca.cnt.replays, cb.cnt.replays);
            if fmt == 2 {
                assert!(ca.pds_tx > 0 && cb.pds_rx > 0, "no PDS token crossed the link");
            }
        }
    }
}

#[test]
fn the_68b_format_survives_bit_errors_with_pds_before_every_replay() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = ucie::link::Link::new(a, b, false);
    l.ada = Some(ucie::d2d::Adapter::with_format(200, 2));
    l.adb = Some(ucie::d2d::Adapter::with_format(200, 2));
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, l.a.cfg.ms);
    let mut armed = false;
    let mut reached = false;
    for _ in 0..8_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if !armed && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 20) {
            armed = true;
            let t0 = l.t;
            l.a_to_b.flips = (1..8).map(|k| (t0 + 3_000 * k, 3)).collect();
            l.b_to_a.flips = (1..8).map(|k| (t0 + 3_500 * k, 5)).collect();
        }
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            reached = true;
            break;
        }
    }
    let (ca, cb) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    assert!(reached, "not done: {:?} {:?}", ca.cnt, cb.cnt);
    assert!(chk.rule_ids().is_empty(), "violations {text}");
    assert!(ca.cnt.crc_err + cb.cnt.crc_err >= 1 && ca.cnt.replays + cb.cnt.replays >= 1, "no error was seen: {:?} {:?}", ca.cnt, cb.cnt);
    assert!(chk.pds_tokens >= 2 && chk.f2_flits >= 400, "checker decoded {} PDS tokens, {} flits", chk.pds_tokens, chk.f2_flits);
}

/// Both Adapters enter and leave L1 (exit through retraining) and then L2 (exit through RESET, a new parameter exchange and sequence numbers from 1) with traffic before, between and
/// after, for every flit format: zero violations, every payload arrives, the checker saw both PM states entered and left on the pins.
#[test]
fn power_management_round_trips_are_clean_in_every_format() {
    use ucie::phy::{RDI_L1, RDI_L2};
    for fmt in [3u8, 2, 1] {
        let (a, b) = cfgs(Geometry::STD16);
        let mut l = ucie::link::Link::new(a, b, false);
        let (mut aa, mut ab) = (ucie::d2d::Adapter::with_format(60, fmt), ucie::d2d::Adapter::with_format(60, fmt));
        aa.pm_plan = vec![RDI_L1, RDI_L2];
        ab.pm_plan = vec![RDI_L1, RDI_L2];
        l.ada = Some(aa);
        l.adb = Some(ab);
        let r = run_checked_ad_pm(&mut l, 80_000_000);
        let (ca, cb) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert!(r.0, "fmt {fmt}: not done: {:?} {:?} states {} {} pm {} {}", ca.cnt, cb.cnt, l.a.st, l.b.st, ca.pm_rounds, cb.pm_rounds);
        assert!(r.1.is_empty(), "fmt {fmt}: violations {:?}\n{}", r.1, r.2);
        assert_eq!((ca.pm_rounds, cb.pm_rounds), (2, 2));
        assert_eq!(ca.cnt.payload_rx_ok, 180, "three batches of 60 flits");
        assert!(r.3 >= 2 && r.4 >= 2, "checker saw {} L1 and {} L2 entries x2 modules", r.3, r.4);
    }
}

fn run_checked_ad_pm(l: &mut ucie::link::Link, max: u64) -> (bool, Vec<&'static str>, String, u64, u64) {
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, l.a.cfg.ms);
    let mut ifcs = [ucie::ifc::IfcChecker::new(ucie::ifc::Kind::Rdi), ucie::ifc::IfcChecker::new(ucie::ifc::Kind::Fdi), ucie::ifc::IfcChecker::new(ucie::ifc::Kind::Rdi), ucie::ifc::IfcChecker::new(ucie::ifc::Kind::Fdi)];
    let mut reached = false;
    let mut last = 0;
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if let (Some(a), Some(b)) = (l.ada.as_ref(), l.adb.as_ref()) {
            ifcs[0].sample(a.rdi_sample(&l.a));
            ifcs[1].sample(a.fdi_sample());
            ifcs[2].sample(b.rdi_sample(&l.b));
            ifcs[3].sample(b.fdi_sample());
        }
        if l.a.st != last && std::env::var_os("UCIE_PM_DEBUG").is_some() {
            last = l.a.st;
            eprintln!("DBG t={} a={:02x} b={:02x} rdi {} {}", l.t, l.a.st, l.b.st, l.a.rdi_sts, l.b.rdi_sts);
        }
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            reached = true;
            break;
        }
    }
    let mut text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    let mut ids = chk.rule_ids();
    for c in &ifcs {
        for v in &c.v {
            text.push_str(&format!("\n{v}"));
        }
        ids.extend(c.rule_ids());
    }
    ids.sort_unstable();
    ids.dedup();
    (reached, ids, text, chk.pm_l1_in, chk.pm_l2_in)
}
