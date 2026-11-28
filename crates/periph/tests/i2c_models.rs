// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! I2C model-to-model runs: controller, targets, EEPROM and the bus checker on one wired-AND bus, known-answer transactions,
//! clock stretching, arbitration, cadence independence (same scenario at different evaluation granularities).

use periph::i2c::checker::{Checker, Event};
use periph::i2c::{Bench, Controller, ControllerCfg, Eeprom, Mode, RegBlock, Target, TargetCfg, Timing, Txn, TxnResult};
use periph::{MS, NS, US};

fn run_all(b: &mut Bench, ctrls: &[usize]) {
    b.run(500 * MS, |b| ctrls.iter().all(|&c| b.get::<Controller>(c).idle()));
    for &c in ctrls {
        assert!(b.get::<Controller>(c).idle(), "controller {c} did not finish");
    }
}

struct Rig {
    b: Bench,
    c: usize,
    ck: usize,
}

fn rig_regs(mode: Mode, hz: u64, addr: u8) -> (Rig, usize) {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::new(mode, hz)));
    let t = b.add(Target::new(TargetCfg::seven(addr), RegBlock::new()));
    let ck = b.add(Checker::new(Timing::for_mode(mode)));
    (Rig { b, c, ck }, t)
}

fn assert_clean(r: &mut Rig) {
    let ck = r.b.get::<Checker>(r.ck);
    assert!(ck.violations.is_empty(), "checker violations: {:?}", ck.violations);
}

#[test]
fn regblock_write_read_every_mode() {
    for (mode, hz) in [(Mode::Standard, 100_000), (Mode::Fast, 400_000), (Mode::FastPlus, 1_000_000), (Mode::Hs100, 3_400_000), (Mode::Hs400, 1_700_000)] {
        let (mut r, t) = rig_regs(mode, hz, 0x2A);
        let c = r.c;
        r.b.get::<Controller>(c).push(Txn::write(0x2A, &[0x04, 0x11, 0x22, 0x33]));
        r.b.get::<Controller>(c).push(Txn::write_read(0x2A, &[0x04], 3));
        r.b.get::<Controller>(c).push(Txn::write_read(0x2A, &[0x00], 2));
        run_all(&mut r.b, &[c]);
        let res = r.b.get::<Controller>(c).results.clone();
        assert_eq!(res[0].acks, vec![true; 5], "{mode:?}");
        assert_eq!(res[1].data, vec![0x11, 0x22, 0x33], "{mode:?}");
        assert_eq!(res[2].data, vec![RegBlock::ID, 3], "{mode:?}: ID and the data write counter");
        assert_eq!(r.b.get::<Target<RegBlock>>(t).beh.regs[4..7], [0x11, 0x22, 0x33]);
        assert_clean(&mut r);
    }
}

#[test]
fn decoded_events_match_the_transaction() {
    let (mut r, _) = rig_regs(Mode::Fast, 400_000, 0x2A);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::write_read(0x2A, &[0x02], 1));
    run_all(&mut r.b, &[c]);
    let ev = r.b.get::<Checker>(r.ck).events.clone();
    let b = |value, ack| Event::Byte { value, ack };
    assert_eq!(ev, vec![Event::Start, b(0x54, true), b(0x02, true), Event::Repeated, b(0x55, true), b(0x00, false), Event::Stop]);
}

#[test]
fn nack_for_absent_target_and_stop_on_nack() {
    let (mut r, _) = rig_regs(Mode::Fast, 400_000, 0x2A);
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::write(0x30, &[1, 2, 3]));
    r.b.get::<Controller>(c).push(Txn::write(0x2A, &[0x05, 0x99]));
    run_all(&mut r.b, &[c]);
    let res = r.b.get::<Controller>(c).results.clone();
    assert_eq!(res[0].acks, vec![false]);
    assert!(res[0].nacked);
    assert_eq!(res[1].acks, vec![true, true, true]);
    assert_clean(&mut r);
}

#[test]
fn ten_bit_addressing_read_and_write() {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast()));
    let t = b.add(Target::new(TargetCfg::ten(0x2B7), RegBlock::new()));
    let other = b.add(Target::new(TargetCfg::seven(0x3C), RegBlock::new()));
    let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
    b.get::<Controller>(c).push(Txn::write10(0x2B7, &[0x06, 0xAB, 0xCD]));
    // the register pointer is the first data byte: read back through a 10-bit random read (pointer already at 8)
    b.get::<Controller>(c).push(Txn::write10(0x2B7, &[0x06]));
    b.get::<Controller>(c).push(Txn::read10(0x2B7, 2));
    run_all(&mut b, &[c]);
    let res = b.get::<Controller>(c).results.clone();
    assert_eq!(res[0].acks, vec![true; 5]);
    assert_eq!(res[2].data, vec![0xAB, 0xCD]);
    assert_eq!(b.get::<Target<RegBlock>>(t).beh.regs[6..8], [0xAB, 0xCD]);
    assert_eq!(b.get::<Target<RegBlock>>(other).bytes_in, 0, "a 7-bit target must not respond to a 10-bit header");
    assert!(b.get::<Checker>(ck).violations.is_empty(), "{:?}", b.get::<Checker>(ck).violations);
}

#[test]
fn general_call_reset() {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast()));
    let mut cfg = TargetCfg::seven(0x2A);
    cfg.general_call = true;
    let t = b.add(Target::new(cfg, RegBlock::new()));
    let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
    b.get::<Controller>(c).push(Txn::write(0x2A, &[0x03, 0x77]));
    b.get::<Controller>(c).push(Txn::general_call(&[0x06]));
    b.get::<Controller>(c).push(Txn::general_call(&[0x55]));
    run_all(&mut b, &[c]);
    let res = b.get::<Controller>(c).results.clone();
    assert_eq!(b.get::<Target<RegBlock>>(t).beh.regs[3], 0, "the 0x06 general call reset the registers");
    assert_eq!(res[1].acks, vec![true, true]);
    assert_eq!(res[2].acks, vec![true, false], "an unknown second byte is NACKed");
    assert!(b.get::<Checker>(ck).violations.is_empty());
}

#[test]
fn clock_stretching_pauses_the_transfer_without_losing_data() {
    let (mut r, t) = rig_regs(Mode::Fast, 400_000, 0x2A);
    r.b.get::<Target<RegBlock>>(t).beh.stretch = 25 * US;
    let c = r.c;
    r.b.get::<Controller>(c).push(Txn::write(0x2A, &[0x08, 1, 2, 3, 4]));
    r.b.get::<Controller>(c).push(Txn::write_read(0x2A, &[0x08], 4));
    run_all(&mut r.b, &[c]);
    let res = r.b.get::<Controller>(c).results.clone();
    assert_eq!(res[1].data, vec![1, 2, 3, 4]);
    // 25 us per byte: 9 + 9 + ... bytes took much longer than at 400 kHz
    assert!(res[1].done_at > 8 * 25 * US);
    assert_clean(&mut r);
}

#[test]
fn eeprom_byte_page_and_polling() {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast()));
    let mut e = Eeprom::c256();
    e.twc = 300 * US;
    let t = b.add(Target::new(TargetCfg::seven(0x50), e));
    let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
    // byte write at 0x0123, then immediate poll (NACK while the write cycle runs), then the poll until ACK
    b.get::<Controller>(c).push(Txn::write(0x50, &[0x01, 0x23, 0x5A]));
    b.get::<Controller>(c).push(Txn::write(0x50, &[0x01, 0x23]));
    run_all(&mut b, &[c]);
    assert!(b.get::<Controller>(c).results[1].nacked, "address NACKed during tWC");
    b.run(2 * MS, |_| false);
    // page write at the end of a 64-byte page wraps inside the page
    b.get::<Controller>(c).push(Txn::write(0x50, &[0x00, 0x3E, 1, 2, 3, 4]));
    run_all(&mut b, &[c]);
    b.run(b.t + 2 * MS, |_| false);
    b.get::<Controller>(c).push(Txn::write_read(0x50, &[0x01, 0x23], 1));
    run_all(&mut b, &[c]);
    b.get::<Controller>(c).push(Txn::write_read(0x50, &[0x00, 0x3E], 4));
    run_all(&mut b, &[c]);
    let res: Vec<TxnResult> = b.get::<Controller>(c).results.clone();
    assert_eq!(res[3].data, vec![0x5A]);
    // 0x3E, 0x3F then wrap to 0x00, 0x01 of the same page: bytes 3,4 landed at 0x00,0x01 and 1,2 at 0x3E,0x3F
    assert_eq!(res[4].data, vec![1, 2, 0xFF, 0xFF]);
    let e = &b.get::<Target<Eeprom>>(t).beh;
    assert_eq!(e.mem[0x00], 3);
    assert_eq!(e.mem[0x01], 4);
    assert!(e.nacked_busy >= 1);
    assert!(b.get::<Checker>(ck).violations.is_empty(), "{:?}", b.get::<Checker>(ck).violations);
}

#[test]
fn eeprom_current_address_and_sequential_read_wrap() {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast_plus()));
    let mut e = Eeprom::c02();
    e.mem[255] = 0xEE;
    e.mem[0] = 0x11;
    let _t = b.add(Target::new(TargetCfg::seven(0x50), e));
    let ck = b.add(Checker::new(Timing::for_mode(Mode::FastPlus)));
    // set the pointer by a dummy write (address only), then a current-address read of 3 bytes crossing the end of the array
    b.get::<Controller>(c).push(Txn::write(0x50, &[0xFF]));
    b.get::<Controller>(c).push(Txn::read(0x50, 3));
    run_all(&mut b, &[c]);
    assert_eq!(b.get::<Controller>(c).results[1].data, vec![0xEE, 0x11, 0xFF]);
    assert!(b.get::<Checker>(ck).violations.is_empty());
}

#[test]
fn eeprom_block_bits_and_write_protect() {
    // 24C04: 512 bytes, one block bit in the device address
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast()));
    let mut e = Eeprom::new(512, 16, 1, 1);
    e.twc = 10 * US;
    let mut cfg = TargetCfg::seven(0x50);
    cfg.addr_ignore = 1;
    let t = b.add(Target::new(cfg, e));
    b.get::<Controller>(c).push(Txn::write(0x51, &[0x10, 0xC3])); // block 1, address 0x10 -> 0x110
    b.get::<Controller>(c).push(Txn::write_read(0x50, &[0x10], 1)); // block 0 at 0x10 is untouched
    run_all(&mut b, &[c]);
    b.run(b.t + 100 * US, |_| false);
    b.get::<Controller>(c).push(Txn::write_read(0x51, &[0x10], 1));
    run_all(&mut b, &[c]);
    let res = b.get::<Controller>(c).results.clone();
    assert_eq!(res[1].data, vec![0xFF]);
    assert_eq!(res[2].data, vec![0xC3]);
    assert_eq!(b.get::<Target<Eeprom>>(t).beh.mem[0x110], 0xC3);
    b.get::<Target<Eeprom>>(t).beh.wp = true;
    b.get::<Controller>(c).push(Txn::write(0x50, &[0x20, 0x55]));
    run_all(&mut b, &[c]);
    assert_eq!(b.get::<Controller>(c).results[3].acks, vec![true, true, false]);
    assert_eq!(b.get::<Target<Eeprom>>(t).beh.mem[0x20], 0xFF);
}

#[test]
fn arbitration_between_two_controllers() {
    for (da, db) in [(0x30u8, 0x31u8), (0x31, 0x30), (0x77, 0x77)] {
        let mut b = Bench::new();
        let a = b.add(Controller::new(ControllerCfg::fast()));
        let bb = b.add(Controller::new(ControllerCfg::fast()));
        let t = b.add(Target::new(TargetCfg::seven(0x2A), RegBlock::new()));
        let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
        b.get::<Controller>(a).push(Txn::write(0x2A, &[0x04, da, 0x01]));
        b.get::<Controller>(bb).push(Txn::write(0x2A, &[0x04, db, 0x02]));
        run_all(&mut b, &[a, bb]);
        let (ra, rb) = (b.get::<Controller>(a).results.clone(), b.get::<Controller>(bb).results.clone());
        assert_eq!(ra[0].acks, vec![true; 4]);
        assert_eq!(rb[0].acks, vec![true; 4]);
        let lost = ra[0].arb_lost + rb[0].arb_lost;
        if da == db {
            // identical until the last byte differs
            assert_eq!(lost, 1, "the transfers differ in the last byte only");
        } else {
            assert_eq!(lost, 1, "exactly one controller loses ({da:#x} vs {db:#x})");
        }
        // both transactions reached the target: the winner first, the loser restarted after the STOP
        assert_eq!(b.get::<Target<RegBlock>>(t).beh.regs[1], 4, "four data bytes were accepted in total");
        assert!(b.get::<Checker>(ck).violations.is_empty(), "{:?}", b.get::<Checker>(ck).violations);
    }
}

#[test]
fn clock_synchronisation_between_controllers_with_different_periods() {
    let mut b = Bench::new();
    let a = b.add(Controller::new(ControllerCfg::fast()));
    let bb = b.add(Controller::new(ControllerCfg::new(Mode::Fast, 250_000)));
    let _t = b.add(Target::new(TargetCfg::seven(0x2A), RegBlock::new()));
    let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
    b.get::<Controller>(a).push(Txn::write(0x2A, &[0x04, 0x5A, 0x5B]));
    b.get::<Controller>(bb).push(Txn::write(0x2A, &[0x04, 0x5A, 0x5B]));
    run_all(&mut b, &[a, bb]);
    assert_eq!(b.get::<Controller>(a).results[0].acks, vec![true; 4]);
    assert_eq!(b.get::<Controller>(bb).results[0].acks, vec![true; 4]);
    assert!(b.get::<Checker>(ck).violations.is_empty(), "{:?}", b.get::<Checker>(ck).violations);
}

/// The same scenario evaluated at coarser and coarser granularity gives the same transfers and the same decoded bus events,
/// with the checker clean at every granularity (a coarse caller makes the models late, never early).
#[test]
fn cadence_independence() {
    let mut base: Option<(Vec<TxnResult>, Vec<Event>)> = None;
    for q in [0u64, 1, 10 * NS, 50 * NS, 400 * NS] {
        let mut b = Bench::new();
        b.quantum = q;
        let c = b.add(Controller::new(ControllerCfg::fast()));
        let mut rb = RegBlock::new();
        rb.stretch = 3 * US;
        let t = b.add(Target::new(TargetCfg::seven(0x2A), rb));
        let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
        b.get::<Controller>(c).push(Txn::write(0x2A, &[0x02, 0xDE, 0xAD, 0xBE]));
        b.get::<Controller>(c).push(Txn::write_read(0x2A, &[0x02], 3));
        run_all(&mut b, &[c]);
        let mut res = b.get::<Controller>(c).results.clone();
        for r in &mut res {
            r.done_at = 0;
        }
        let ev = b.get::<Checker>(ck).events.clone();
        assert!(b.get::<Checker>(ck).violations.is_empty(), "q={q}: {:?}", b.get::<Checker>(ck).violations);
        assert_eq!(b.get::<Target<RegBlock>>(t).beh.regs[2..5], [0xDE, 0xAD, 0xBE]);
        match &base {
            None => base = Some((res, ev)),
            Some((r0, e0)) => {
                assert_eq!(&res, r0, "q={q}");
                assert_eq!(&ev, e0, "q={q}");
            }
        }
    }
}

/// Defined here: a target with `sda_delay` beyond tVD;DAT max is caught by the checker in a full model run.
#[test]
fn slow_target_data_valid_is_caught() {
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast()));
    let mut cfg = TargetCfg::seven(0x2A);
    cfg.sda_delay = 950 * NS;
    let _t = b.add(Target::new(cfg, RegBlock::new()));
    let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
    b.get::<Controller>(c).push(Txn::write(0x2A, &[0x02]));
    run_all(&mut b, &[c]);
    let v = &b.get::<Checker>(ck).violations;
    assert!(v.iter().any(|v| v.rule == periph::i2c::Rule::TvdAck), "{v:?}");
}
