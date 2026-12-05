// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The register-driven injection of the Test/Compliance Register Block (UCIe 4.0 9.5.4.4): Flit Tx Injection and Retry Injection between two Rust dies.

mod common;
use common::*;
use ucie::d2d::{Adapter, CI_FLIT_TX, CI_RETRY, CI_TEST_STATUS};
use ucie::link::Link;
use ucie::pins::Geometry;

fn setup(f: impl FnOnce(&mut Adapter, &mut Adapter)) -> (Link, ucie::chk::Checker) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::new(60), Adapter::new(60));
    f(&mut a, &mut b);
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, MS);
    chk.inj_local = [true, true];
    for _ in 0..3_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done() {
            break;
        }
    }
    (l, chk)
}

fn w64(a: &mut Adapter, off: u32, v: u64) {
    a.regs.write(2, off, v as u32, 0xf);
    a.regs.write(2, off + 4, (v >> 32) as u32, 0xf);
}

#[test]
fn test_flits_are_injected_through_the_retry_buffer_and_received() {
    // enable, Flit Type 001b (Test flits), mode 01b (contiguous), 20 flits, payload type 0 with a fixed pattern
    let (l, chk) = setup(|a, _| w64(a, CI_FLIT_TX, 1 | 1 << 1 | 1 << 4 | 20 << 6 | 0xA5A5_5A5A << 32));
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!((a.ci.inj_test, b.ci.test_rx), (20, 20));
    assert_eq!(a.regs.read(2, CI_TEST_STATUS) >> 1 & 3, 2, "injection completed");
    assert_eq!(b.regs.read(2, CI_TEST_STATUS) >> 3 & 3, 1, "at least one Test flit received");
    assert_eq!(chk.test_flits, 20);
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
}

#[test]
fn nop_flits_bypass_the_retry_buffer() {
    let (l, chk) = setup(|a, _| w64(a, CI_FLIT_TX, 1 | 1 << 4 | 10 << 6));
    let a = l.ada.as_ref().unwrap();
    assert_eq!(a.ci.inj_nop, 10);
    assert_eq!(a.regs.read(2, CI_TEST_STATUS) >> 1 & 3, 2);
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
}

#[test]
fn retry_injection_forces_replays_and_the_threshold_triggers_retrain() {
    // 1-bit errors in byte 40 of payload flits every 12 flits, 5 times
    let (l, chk) = setup(|a, _| w64(a, CI_RETRY, 1 | 1 << 1 | 40 << 4 | 12 << 12 | 5 << 20 | 2 << 28));
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!(a.ci.err_inj, 5);
    assert!(b.cnt.crc_err >= 5 && a.cnt.replays >= 5);
    assert_eq!(a.regs.read(2, CI_TEST_STATUS) >> 9 & 3, 2, "error injection finished");
    assert!(chk.rule_ids().is_empty(), "{:?}", chk.rule_ids());
    // a threshold of 2 retry events: logged, and Retrain on the RDI
    let (l, chk) = setup(|a, _| w64(a, CI_RETRY, 1 | 1 << 1 | 40 << 4 | 8 << 12 | 6 << 20 | 2 << 28 | 2 << 32));
    let a = l.ada.as_ref().unwrap();
    assert_eq!(a.regs.read(2, CI_TEST_STATUS) >> 11 & 1, 1);
    // the Retrain in the middle of the flit stream (frame in flight, flits in flight, an error during the replay after it) is clean: no rule fires
    assert!(a.ci.thr_hit >= 1 && l.a.stats.retrains + l.b.stats.retrains >= 1);
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

/// The threshold Retrain in the middle of a flit stream (6 injected errors, threshold 2) with one defect of the model: the defect is reported by its own rule and by nothing else
/// (the legal Retrain itself reports nothing, see above). Regression for the mid-stream Retrain that used to co-fire UC-MB1 / UC-MB4 and UC-AD3 / AD4 / AD5.
fn retrain_with_defect(link: impl FnOnce(&mut ucie::link::Link), ad: impl FnOnce(&mut Adapter)) -> Vec<&'static str> {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::new(60), Adapter::new(60));
    w64(&mut a, CI_RETRY, 1 | 1 << 1 | 40 << 4 | 8 << 12 | 6 << 20 | 2 << 28 | 2 << 32);
    ad(&mut b);
    l.ada = Some(a);
    l.adb = Some(b);
    link(&mut l);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, MS);
    chk.inj_local = [true, true];
    for _ in 0..3_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done() {
            break;
        }
    }
    assert!(l.a.stats.retrains + l.b.stats.retrains >= 1, "the Retrain happened");
    chk.rule_ids()
}

#[test]
fn a_defect_in_a_run_with_a_mid_stream_retrain_is_reported_by_exactly_its_own_rule() {
    assert_eq!(retrain_with_defect(|_| {}, |_| {}), Vec::<&str>::new());
    assert_eq!(retrain_with_defect(|l| l.a.mbtx.flt.valid_hi = 5, |_| {}), vec!["UC-MB1"]);
    assert_eq!(retrain_with_defect(|_| {}, |b| b.flt_seq_at = Some(40)), vec!["UC-AD3"]);
}
