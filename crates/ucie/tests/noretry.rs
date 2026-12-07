// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flit formats without Retry (UCIe 4.0 3.2.1.2, 3.3.2, 3.3.3, Tables 3-2 and 3-4, 3.8, Table 5-32): the Link runs the no-Retry flit headers when the partner does not advertise
//! Retry, with no Ack / Nak flits, no sequence number fields and no Sequence Number Handshake Phase; a CRC error is an Uncorrectable Internal Error (the RDI goes to LinkError).
//! Rules UC-AD17 (headers), UC-AD18 (a CRC error is a UIE) and, for the parameter exchange that finds no common flit format (Invalid Parameter Exchange, 9.5.3.2), UC-AD19.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{self, Adapter};
use ucie::link::Link;
use ucie::phy::RDI_ACTIVE;
use ucie::pins::{Dir, Geometry};
use ucie::seq_table::*;

fn link(a: Adapter, b: Adapter) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l
}

fn text(c: &Checker) -> String {
    c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

fn run(l: &mut Link, chk: &mut Checker, max: u64) {
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().is_some_and(|a| a.done() && a.reg_done()) && l.adb.as_ref().is_some_and(|a| a.done() && a.reg_done()) {
            break;
        }
    }
}

#[test]
fn a_partner_without_retry_makes_every_format_run_without_it() {
    for fmt in 2..=6u8 {
        // either die may be the one that does not advertise Retry
        for (ra, rb) in [(false, true), (true, false), (false, false)] {
            let mut l = link(nr_adapter(60, fmt, ra), nr_adapter(60, fmt, rb));
            let mut chk = Checker::new(l.g, MS);
            run(&mut l, &mut chk, 4_000_000);
            let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
            assert!(chk.rule_ids().is_empty(), "format {fmt} retry ({ra},{rb}): {:?}\n{}", chk.rule_ids(), text(&chk));
            assert!(a.nr && b.nr, "format {fmt} ({ra},{rb}): the no-Retry flit headers apply");
            assert_eq!((a.fmt, b.fmt), (fmt, fmt));
            assert!(a.done() && b.done(), "format {fmt} ({ra},{rb}): {} {}", a.cnt.payload_rx_ok, b.cnt.payload_rx_ok);
            assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), (60, 60));
            assert_eq!((a.cnt.payload_bad, b.cnt.payload_bad, a.cnt.crc_err, b.cnt.crc_err), (0, 0, 0, 0));
            // nothing of the Retry machinery: no Ack, no Nak, no replay, no Sequence Number Handshake Phase
            assert_eq!((a.cnt.acks_tx, a.cnt.naks_tx, a.cnt.replays, a.shp_exits), (0, 0, 0, 0), "format {fmt} ({ra},{rb})");
            assert_eq!((b.cnt.acks_tx, b.cnt.naks_tx, b.cnt.replays, b.shp_exits), (0, 0, 0, 0), "format {fmt} ({ra},{rb})");
        }
    }
}

#[test]
fn both_advertising_retry_keep_the_retry_formats() {
    for fmt in 2..=6u8 {
        let mut l = link(nr_adapter(60, fmt, true), nr_adapter(60, fmt, true));
        let mut chk = Checker::new(l.g, MS);
        run(&mut l, &mut chk, 4_000_000);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
        assert!(!a.nr && !b.nr);
        assert!(a.shp_exits >= 1, "the Sequence Number Handshake Phase runs with Retry");
    }
}

#[test]
fn raw_format_has_neither_retry_nor_the_no_retry_headers() {
    let mut l = link(Adapter::with_format(60, 1), Adapter::with_format(60, 1));
    let mut chk = Checker::new(l.g, MS);
    run(&mut l, &mut chk, 4_000_000);
    assert!(chk.rule_ids().is_empty(), "{}", text(&chk));
    assert!(!l.ada.as_ref().unwrap().nr, "Raw Format has no flit header");
}

/// The 256B headers on the wire: no Ack / Nak and sequence number fields, everything in byte 0 bits 3:0 and byte 1 bits 5:0 zero (Table 3-4), also in a long run (the sequence
/// number of the stub wraps 255 -> 1 inside it).
#[test]
fn the_256b_headers_without_retry_carry_no_sequence_number() {
    let mut l = link(nr_adapter(600, 3, false), nr_adapter(600, 3, false));
    let mut chk = Checker::new(l.g, MS);
    run(&mut l, &mut chk, 8_000_000);
    assert!(chk.rule_ids().is_empty(), "{}", text(&chk));
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), (600, 600), "600 > 255: the implicit sequence number wrapped");
    assert!(chk.flits >= 1200);
}

// ---- UC-AD17 -----------------------------------------------------------------------------------------------------------------------

fn hdr_defect(fmt: u8, mask: (u8, u8)) -> Vec<&'static str> {
    let mut a = nr_adapter(200, fmt, false);
    a.flt_nr_hdr = Some(mask);
    let mut l = link(a, nr_adapter(200, fmt, true));
    let mut chk = Checker::new(l.g, MS);
    run(&mut l, &mut chk, 4_000_000);
    chk.rule_ids()
}

#[test]
fn a_reserved_header_bit_set_is_ad17_alone_in_both_header_forms() {
    // every reserved bit: byte 0 bits 3:0, and byte 1 bits 6:0 (Format 2, Table 3-2) / bits 5:0 (Formats 3 .. 6, Table 3-4)
    for bit in 0..4 {
        assert_eq!(hdr_defect(2, (1 << bit, 0)), vec!["UC-AD17"], "Format 2 byte 0 bit {bit}");
        assert_eq!(hdr_defect(3, (1 << bit, 0)), vec!["UC-AD17"], "Format 3 byte 0 bit {bit}");
    }
    for bit in 0..7 {
        assert_eq!(hdr_defect(2, (0, 1 << bit)), vec!["UC-AD17"], "Format 2 byte 1 bit {bit} (Table 3-2)");
    }
    for fmt in 3..=6 {
        for bit in 0..6 {
            assert_eq!(hdr_defect(fmt, (0, 1 << bit)), vec!["UC-AD17"], "Format {fmt} byte 1 bit {bit} (Table 3-4)");
        }
    }
}

#[test]
fn a_with_retry_header_on_a_link_without_retry_is_ad17() {
    // the defect of an Adapter that ignores the negotiation: its flits carry sequence numbers (Table 3-5 headers) although the partner advertised no Retry
    for fmt in [2u8, 3, 4] {
        let mut a = nr_adapter(60, fmt, true);
        let b = nr_adapter(60, fmt, false);
        // A resolves with Retry (it believes B advertised it): its adv is left, B's resolution is the AND (no Retry); to model the defect A is told it runs with Retry
        a.nr = false;
        let mut l = link(a, b);
        let mut chk = Checker::new(l.g, MS);
        for _ in 0..600_000 {
            l.step();
            // keep the defect through the parameter exchange: A's resolution is the one without Retry, so force it back
            if let Some(a) = l.ada.as_mut() {
                a.nr = false;
            }
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            if l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 80) {
                break;
            }
        }
        assert!(chk.rule_ids().contains(&"UC-AD17"), "format {fmt}: {:?}\n{}", chk.rule_ids(), text(&chk));
    }
}

// ---- UC-AD18: a CRC error without Retry is a UIE ---------------------------------------------------------------------------------------

#[test]
fn a_crc_error_without_retry_takes_the_link_to_trainerror() {
    for fmt in [2u8, 3, 5] {
        let (ids, te, crc, first, te_at) = nr_crc_run(fmt, false, 2_000_000);
        assert!(ids.is_empty(), "format {fmt}: {ids:?}");
        assert!(crc >= 1 && te >= 1, "format {fmt}: crc {crc} trainerrors {te}");
        let (f, t) = (first.expect("a CRC error"), te_at.expect("TRAINERROR"));
        assert!(t >= f && t - f < 8 * MS, "format {fmt}: TRAINERROR {} ticks after the CRC error", t - f);
    }
}

#[test]
fn a_receiver_that_ignores_the_crc_error_is_ad18_alone() {
    for fmt in [2u8, 3] {
        let (ids, te, crc, ..) = nr_crc_run(fmt, true, 2_000_000);
        assert_eq!(ids, vec!["UC-AD18"], "format {fmt}");
        assert!(crc >= 1);
        assert_eq!(te, 0, "the defective Adapter keeps the Link up");
    }
}

fn crc_limit(extra: u64) -> Vec<&'static str> {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.declare_flit_error(1);
    let idle = Dir::reset(g);
    for _ in 0..(8 * MS + extra) {
        c.tick(&idle, &idle, S_ACTIVE, S_ACTIVE);
    }
    c.tick(&idle, &idle, S_ACTIVE, S_TRAINERROR);
    for _ in 0..40 {
        c.tick(&idle, &idle, S_ACTIVE, S_TRAINERROR);
    }
    c.rule_ids()
}

#[test]
fn the_crc_error_limit_is_8_ms_and_tick_exact() {
    // (the bare idle pins and the unhandshaken TRAINERROR of this timeline raise other rules; only UC-AD18 is judged here)
    assert!(!crc_limit(0).contains(&"UC-AD18"), "{:?}", crc_limit(0));
    assert!(crc_limit(1).contains(&"UC-AD18"), "{:?}", crc_limit(1));
}

#[test]
fn a_receiver_in_reset_owes_no_uie() {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.declare_flit_error(1);
    let idle = Dir::reset(g);
    for _ in 0..(9 * MS) {
        c.tick(&idle, &idle, S_RESET, S_RESET);
    }
    assert!(!c.rule_ids().contains(&"UC-AD18"));
}

// ---- UC-AD19: no common flit format ---------------------------------------------------------------------------------------------------

#[test]
fn no_common_flit_format_is_invalid_parameter_exchange_and_a_linkerror_after_8_ms() {
    // A advertises the 68B Flit Format, B the Standard 256B End Header Format: the AND has no format
    let (ids, a, b, flits, param_at, down_at, ue) = nofmt_run(2, 3, false, 6 * 8 * MS);
    assert!(ids.is_empty(), "{ids:?}");
    assert!(a[0] >= 1 && a[1] >= 1 && b[0] >= 1, "Invalid Parameter Exchanges A {a:?} B {b:?}");
    assert_eq!(flits, 0, "no flit is sent without a format");
    assert_eq!(ue >> 5 & 1, 1, "Invalid Parameter Exchange (9.5.3.2 bit 5) set: {ue:08x}");
    // the exchange that never completed is an Adapter Timeout (9.5.3.2 bit 0) whose reason, Header Log 2 [3:0], is 0001b "Parameter Exchange flow timed out"
    assert_eq!((ue & 1, ue >> 32 & 0xf), (1, 1), "Adapter Timeout and its encoding: {ue:016x}");
    // the timer is the 8 ms of 3.2.1.2 from the start of the parameter exchange (it runs while the RDI is Active)
    let (p, d) = (param_at.unwrap(), down_at.unwrap());
    assert!(d - p >= 8 * MS && d - p <= 8 * MS + 2, "the Adapter gives up {} ticks after it began ({} ticks are 8 ms)", d - p, 8 * MS);
}

#[test]
fn an_adapter_that_never_gives_up_is_ad19_alone() {
    let (ids, a, _, flits, ..) = nofmt_run(2, 3, true, 6 * 8 * MS);
    assert_eq!(ids, vec!["UC-AD19"]);
    assert_eq!((a[1], flits), (0, 0));
}

fn nf_limit(extra: u64) -> Vec<&'static str> {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.assume_no_format();
    let idle = Dir::reset(g);
    for _ in 0..(12 * MS + extra) {
        c.tick(&idle, &idle, S_ACTIVE, S_ACTIVE);
    }
    c.tick(&idle, &idle, S_TRAINERROR, S_TRAINERROR);
    for _ in 0..40 {
        c.tick(&idle, &idle, S_TRAINERROR, S_TRAINERROR);
    }
    c.rule_ids()
}

#[test]
fn the_parameter_exchange_limit_is_12_ms_and_tick_exact() {
    // 8 ms (-0 % / +50 %): the Link must be in TRAINERROR within 12 ms of the two {AdvCap.Adapter}
    assert!(!nf_limit(0).contains(&"UC-AD19"), "{:?}", nf_limit(0));
    assert!(nf_limit(1).contains(&"UC-AD19"), "{:?}", nf_limit(1));
}

#[test]
fn a_common_format_is_no_invalid_parameter_exchange() {
    let (ids, a, b, flits, ..) = nofmt_run(3, 4, false, 4_000_000);
    // 24 and 25 are both advertised by neither: with_format(3) has bit 24, with_format(4) bit 25: still no common format
    assert!(ids.is_empty(), "{ids:?}");
    assert!(a[0] >= 1 && b[0] >= 1 && flits == 0);
    // the same format on both sides runs
    let (ids, a, _, flits, ..) = nofmt_run(3, 3, false, 400_000);
    assert!(ids.is_empty() && a[0] == 0 && flits > 0, "{ids:?} {a:?} {flits}");
}

// ---- a flit with a wrong CRC after the batch (the Link of `+UCIE_LD=7`) ---------------------------------------------------------------

#[test]
fn a_bad_flit_after_the_batch_takes_the_link_down_and_a_second_batch_runs_over_it() {
    for fmt in [2u8, 3, 6] {
        let a = nr_adapter(60, fmt, false).with_link_down(d2d::LD_NR_CRC);
        let mut l = link(a, nr_adapter(60, fmt, false));
        let mut chk = Checker::new(l.g, MS);
        let mut declared = false;
        for _ in 0..12_000_000u64 {
            l.step();
            if std::mem::take(&mut l.ada.as_mut().unwrap().flit_err_pending) {
                chk.declare_flit_error_at_tx(0);
                declared = true;
            }
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
            if declared && a.ld_done && a.done() && b.done() && a.reg_done() {
                break;
            }
        }
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        if std::env::var_os("UCIE_NEG_DEBUG").is_some() {
            eprintln!("fmt {fmt} t={} a: lsm {:?} tot {} cnt {:?} ld_done {} st {:x}; b: lsm {:?} cnt {:?} st {:x}", l.t, a.lsm, a.total, a.cnt, a.ld_done, l.a.st, b.lsm, b.cnt, l.b.st);
        }
        assert!(declared, "format {fmt}: the bad flit was sent");
        assert!(chk.rule_ids().is_empty(), "format {fmt}: {:?}\n{}", chk.rule_ids(), text(&chk));
        assert!(l.b.stats.trainerrors >= 1, "format {fmt}: the receiver took the Link to TRAINERROR");
        assert_eq!((b.cnt.crc_err, a.cnt.crc_err), (1, 0), "format {fmt}");
        assert!(a.nr && b.nr);
        assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), (120, 120), "format {fmt}: two batches of 60 over the retrained Link");
    }
}
