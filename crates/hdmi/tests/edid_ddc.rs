// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! E-EDID and DDC / HPD rule negatives (one negative and one clean twin per rule).
use hdmi::ddc::{DdcChecker, DdcSink, read_txn};
use hdmi::edid::{self, CeaExt, EdidBuilder, Vsdb, checksum_fix};
use hdmi::rules::{DdcRule, EdidRule};
use hdmi::{MS, NS, Ps, US};
use periph::i2c::controller::{Bus, Cmd, Controller, ControllerCfg, Txn};

fn hdmi_edid(v: Vsdb) -> Vec<u8> {
    EdidBuilder::hdmi(v).build()
}

fn refix(mut e: Vec<u8>) -> Vec<u8> {
    for b in e.chunks_mut(128) {
        let mut a = [0u8; 128];
        a.copy_from_slice(b);
        checksum_fix(&mut a);
        b.copy_from_slice(&a);
    }
    e
}

fn edid_case(r: EdidRule, bad: bool) -> (Vec<u8>, bool) {
    let ok = Vsdb { phys: [1, 0, 0, 0], dc_36: true, max_tmds: 34, ..Default::default() };
    match r {
        EdidRule::Header => {
            let mut e = hdmi_edid(ok);
            if bad {
                e[0] = 1;
            }
            (refix(e), true)
        }
        EdidRule::Checksum => {
            let mut e = hdmi_edid(ok);
            if bad {
                e[20] ^= 0x40;
            }
            (e, true)
        }
        EdidRule::Version => {
            let mut e = hdmi_edid(ok);
            e[19] = if bad { 2 } else { 4 };
            (refix(e), true)
        }
        EdidRule::CeaVersion => {
            let b = EdidBuilder { cea: Some(CeaExt { revision: if bad { 2 } else { 3 }, vsdb: Some(ok), ..Default::default() }), ..Default::default() };
            (b.build(), true)
        }
        EdidRule::VsdbPresent => {
            let b = EdidBuilder { cea: Some(CeaExt { vsdb: if bad { None } else { Some(ok) }, ..Default::default() }), ..Default::default() };
            (b.build(), true)
        }
        EdidRule::VsdbLength => {
            // a VSDB whose flags announce the latency fields but whose length stops short of them
            let mut p = vec![3, 0xC, 0, 0x10, 0x00, 0x00, 0x00, 0x80];
            if !bad {
                p.extend([10, 20]);
            }
            let mut blk = vec![3 << 5 | p.len() as u8];
            blk.extend(p);
            let b = EdidBuilder { cea: Some(CeaExt { extra_blocks: vec![blk], ..Default::default() }), ..Default::default() };
            (b.build(), true)
        }
        EdidRule::MaxTmdsClock => (hdmi_edid(Vsdb { phys: [1, 0, 0, 0], dc_36: true, max_tmds: if bad { 0 } else { 34 }, ..Default::default() }), true),
        EdidRule::DeepColor36 => (hdmi_edid(Vsdb { phys: [1, 0, 0, 0], dc_30: true, dc_36: !bad, max_tmds: 34, ..Default::default() }), true),
        EdidRule::LatencyFlags => (hdmi_edid(Vsdb { phys: [1, 0, 0, 0], latency: Some((if bad { 252 } else { 251 }, 10)), ..Default::default() }), true),
        EdidRule::YcbcrFlags => {
            let b = EdidBuilder { cea: Some(CeaExt { ycbcr444: true, ycbcr422: !bad, vsdb: Some(ok), ..Default::default() }), ..Default::default() };
            (b.build(), true)
        }
    }
}

#[test]
fn every_edid_rule_has_a_negative_and_a_clean_twin() {
    for r in EdidRule::ALL {
        let (e, hdmi) = edid_case(*r, true);
        let v: Vec<EdidRule> = edid::check(&e, hdmi).iter().map(|x| x.rule).collect();
        assert_eq!(v, vec![*r], "{}", r.id());
        let (e, hdmi) = edid_case(*r, false);
        assert!(edid::check(&e, hdmi).is_empty(), "{}: {:?}", r.id(), edid::check(&e, hdmi));
    }
}

/// HDMI-E6 at its edges (Table 8-15): the smallest legal VSDB has N = 5 (the physical address), the largest N = 31 (the 5 bit length field). N = 4 is too short; 32 cannot be
/// written, so `E6.max` + 1 is an equivalent mutation, and N = 4 is also caught by the cross-check against the announced fields, so `E6.min` - 1 is one too.
#[test]
fn vsdb_length_edges() {
    let rules = |n: usize| {
        let mut p = vec![3, 0xC, 0, 0x10, 0x00];
        p.resize(n, 0);
        let mut blk = vec![3 << 5 | n as u8];
        blk.extend(p);
        let b = EdidBuilder { cea: Some(CeaExt { extra_blocks: vec![blk], ..Default::default() }), ..Default::default() };
        edid::check(&b.build(), true).iter().map(|x| x.rule).collect::<Vec<_>>()
    };
    assert!(rules(5).is_empty(), "{:?}", rules(5));
    assert!(rules(31).is_empty(), "{:?}", rules(31));
    assert!(rules(6).is_empty() && rules(30).is_empty());
    assert!(rules(4).contains(&EdidRule::VsdbLength));
}

#[test]
fn a_dvi_edid_has_no_vsdb_and_is_not_an_error_for_a_dvi_sink() {
    let e = EdidBuilder::dvi().build();
    assert!(edid::check(&e, false).is_empty());
    assert!(!edid::parse(&e).is_hdmi());
    let v: Vec<EdidRule> = edid::check(&e, true).iter().map(|x| x.rule).collect();
    assert_eq!(v, vec![EdidRule::VsdbPresent]);
}

// ---- DDC / HPD ----

struct Pins {
    p5v: bool,
    hpd: bool,
}

fn bench(sink: Option<&[u8]>, txns: Vec<Txn>, pins: Pins) -> DdcChecker {
    let mut ctrl = Controller::new(ControllerCfg::standard());
    for t in txns {
        ctrl.push(t);
    }
    let mut dev = sink.map(DdcSink::new);
    let mut chk = DdcChecker::new();
    let mut bus = Bus::default();
    let mut t: Ps = 0;
    for _ in 0..2_000_000 {
        for _ in 0..4 {
            let c = ctrl.eval(t, bus);
            let s = dev.as_mut().map(|d| d.eval(t, bus)).unwrap_or_default();
            bus = Bus { scl: !(c.scl_lo || s.scl_lo), sda: !(c.sda_lo || s.sda_lo) };
        }
        chk.eval(t, bus.scl, bus.sda, pins.p5v, pins.hpd);
        if ctrl.idle() && t > 50 * US {
            break;
        }
        t += 500 * NS;
    }
    chk
}

fn ddc_rules(c: &DdcChecker) -> Vec<DdcRule> {
    let mut v: Vec<DdcRule> = c.violations.iter().map(|x| x.rule).collect();
    v.sort();
    v.dedup();
    v
}

fn seg_txn(seg: u8, stop_after_seg: bool) -> Vec<Txn> {
    if stop_after_seg {
        vec![Txn::raw(vec![Cmd::Start, Cmd::Write(0x60), Cmd::Write(seg), Cmd::Stop])]
    } else {
        vec![read_txn(seg, 0, 4)]
    }
}

fn edid4() -> Vec<u8> {
    let mut b = EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], ..Default::default() });
    b.more = vec![[1; 128], [2; 128]];
    b.build()
}

#[test]
fn ddc_rule_negatives() {
    let e = edid4();
    let on = || Pins { p5v: true, hpd: true };
    // S1: a STOP after the segment pointer
    assert_eq!(ddc_rules(&bench(Some(&e), seg_txn(1, true), on())), vec![DdcRule::SegmentSequence]);
    assert!(ddc_rules(&bench(Some(&e), seg_txn(1, false), on())).is_empty());
    // S2: segment pointer values above 127
    assert_eq!(ddc_rules(&bench(Some(&e), seg_txn(128, false), on())), vec![DdcRule::SegmentRange]);
    assert!(ddc_rules(&bench(Some(&e), seg_txn(127, false), on())).is_empty());
    // H3: no sink answers 0xA0 while HPD is high
    assert_eq!(ddc_rules(&bench(None, vec![read_txn(0, 0, 4)], on())), vec![DdcRule::HpdEdid]);
    assert!(ddc_rules(&bench(None, vec![read_txn(0, 0, 4)], Pins { p5v: true, hpd: false })).is_empty());
    // H1: HPD high without +5 V
    assert_eq!(ddc_rules(&bench(Some(&e), vec![], Pins { p5v: false, hpd: true })), vec![DdcRule::HpdPower]);
}

/// Data bytes the sink drives are not addresses: a block whose bytes equal the segment pointer address (0x60) or the EDID address (0xA0, 0xA1) is no event for the checker.
#[test]
fn read_data_that_looks_like_an_address_is_not_a_segment_pointer() {
    let mut b = EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], ..Default::default() });
    b.more = vec![[0x60; 128], [0xA0; 128]];
    let e = b.build();
    let on = Pins { p5v: true, hpd: true };
    let txns = vec![read_txn(1, 0, 128), read_txn(1, 128, 128)];
    assert!(ddc_rules(&bench(Some(&e), txns, on)).is_empty());
}

#[test]
fn hpd_pulse_rule() {
    let pulse = |low: Ps| {
        let mut c = DdcChecker::new();
        c.eval(0, true, true, true, false);
        c.eval(MS, true, true, true, true);
        c.eval(10 * MS, true, true, true, false);
        c.eval(10 * MS + low, true, true, true, true);
        ddc_rules(&c)
    };
    assert_eq!(pulse(100 * MS - 1), vec![DdcRule::HpdPulse]);
    assert!(pulse(100 * MS).is_empty());
    // the first assertion after power-up is not a pulse, and neither is a loss of +5 V
    let mut c = DdcChecker::new();
    c.eval(0, true, true, true, false);
    c.eval(MS, true, true, true, true);
    c.eval(2 * MS, true, true, false, false);
    c.eval(3 * MS, true, true, true, false);
    c.eval(4 * MS, true, true, true, true);
    assert!(ddc_rules(&c).is_empty());
}

#[test]
fn the_periph_checker_judges_the_ddc_speed() {
    // 400 kHz traffic on a DDC bus is not Standard mode: the periph checker reports it (HDMI 8.4.1)
    let mut cfg = ControllerCfg::fast();
    cfg.timing = periph::i2c::Timing::for_mode(periph::i2c::Mode::Fast);
    let mut ctrl = Controller::new(cfg);
    ctrl.push(read_txn(0, 0, 4));
    let e = edid4();
    let mut dev = DdcSink::new(&e);
    let mut chk = DdcChecker::new();
    let mut bus = Bus::default();
    let mut t: Ps = 0;
    for _ in 0..2_000_000 {
        for _ in 0..4 {
            let c = ctrl.eval(t, bus);
            let s = dev.eval(t, bus);
            bus = Bus { scl: !(c.scl_lo || s.scl_lo), sda: !(c.sda_lo || s.sda_lo) };
        }
        chk.eval(t, bus.scl, bus.sda, true, true);
        if ctrl.idle() && t > 50 * US {
            break;
        }
        t += 100 * NS;
    }
    assert!(!chk.i2c_violations.is_empty(), "a 400 kHz clock must violate the Standard-mode timing");
}
