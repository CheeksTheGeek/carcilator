// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SPI model-to-model runs: every clock mode, bit order and lane width against a byte-inverting target; the W25Q128JV flash model
//! with known-answer instruction sequences, busy timing, protection, byte-boundary and QE rules.

use periph::spi::controller::{Controller, ControllerCfg, Phase, Xfer};
use periph::spi::flash::{JEDEC_ID, DEVICE_ID, Flash, FlashTiming};
use periph::spi::target::{Slave, SlavePhase, Target, TargetCfg};
use periph::spi::{Checker, CheckerCfg, Mode, Rig, Width};
use periph::{MS, NS, Ps, US};

/// Receives `n` bytes on `w`, then sends them back inverted on `w`.
struct Inv {
    n: usize,
    w: Width,
    got: Vec<u8>,
    i: usize,
    deselects: Vec<u64>,
}

impl Slave for Inv {
    fn select(&mut self, _t: Ps) {
        self.got.clear();
        self.i = 0;
    }
    fn deselect(&mut self, _t: Ps, bits: u64) {
        self.deselects.push(bits);
    }
    fn initial(&self) -> SlavePhase {
        SlavePhase::In(self.w)
    }
    fn byte_in(&mut self, _t: Ps, b: u8) -> SlavePhase {
        self.got.push(b);
        if self.got.len() == self.n { SlavePhase::Out(self.w) } else { SlavePhase::In(self.w) }
    }
    fn dummy_done(&mut self, _t: Ps) -> SlavePhase {
        SlavePhase::Out(self.w)
    }
    fn byte_out(&mut self, _t: Ps) -> u8 {
        let v = !self.got[self.i % self.n];
        self.i += 1;
        v
    }
}

#[test]
fn every_mode_order_and_width_round_trips() {
    for mi in 0..4u8 {
        for lsb in [false, true] {
            for w in [Width::Single, Width::Dual, Width::Quad] {
                let mode = Mode::from_index(mi);
                let mut cc = ControllerCfg::new(mode, 20 * NS);
                cc.lsb_first = lsb;
                let data = [0xA5u8, 0x3C, 0xFF, 0x00, 0x81];
                let slave = Inv { n: data.len(), w, got: vec![], i: 0, deselects: vec![] };
                let mut ck = CheckerCfg::w25q(mode);
                ck.flash_aware = false;
                ck.tclqx = 0; // the test slave answers at the edge
                let mut rig = Rig::new(Controller::new(cc), Target::new(TargetCfg::new(mode, lsb), slave), Checker::new(ck));
                rig.ctrl.push(Xfer { phases: vec![Phase::Out(data.to_vec(), w), Phase::In(data.len(), w)] });
                rig.run(10 * MS);
                let r = &rig.ctrl.results[0];
                let want: Vec<u8> = data.iter().map(|b| !b).collect();
                assert_eq!(r.rx, want, "mode {mi} lsb {lsb} {w:?}");
                assert_eq!(rig.tgt.slave.got, data);
                assert_eq!(r.clocks, (2 * data.len() as u64) * u64::from(w.clocks_per_byte()));
                let v = rig.chk.take_violations();
                assert!(v.is_empty(), "mode {mi} lsb {lsb} {w:?}: {v:?}");
            }
        }
    }
}

fn flash_rig(mode: Mode, half: Ps) -> Rig<Flash> {
    let mut fl = Flash::with_size(1 << 20);
    fl.timing = FlashTiming::scaled(100);
    let mut cc = ControllerCfg::new(mode, half);
    cc.cs_idle = 100 * NS; // tSHSL2 is 50 ns after program / erase / write
    let mut ck = CheckerCfg::w25q(mode);
    ck.min_period = 0;
    let mut tc = TargetCfg::new(mode, false);
    tc.tco = 3 * NS; // tCLQX 1.5 ns .. tCLQV 6 ns
    Rig::new(Controller::new(cc), Target::new(tc, fl), Checker::new(ck))
}

fn run(r: &mut Rig<Flash>, x: Xfer) -> Vec<u8> {
    let n = r.ctrl.results.len();
    r.ctrl.push(x);
    r.run(r.t + 200 * MS);
    assert_eq!(r.ctrl.results.len(), n + 1);
    r.ctrl.results[n].rx.clone()
}

fn cmd(r: &mut Rig<Flash>, c: u8) {
    run(r, Xfer::out(&[c]));
}

fn sr1(r: &mut Rig<Flash>) -> u8 {
    run(r, Xfer::out_in(&[0x05], 1))[0]
}

/// Poll the busy bit like software does, advancing time between polls.
fn wait_idle(r: &mut Rig<Flash>) -> u32 {
    let mut polls = 0;
    while sr1(r) & 1 != 0 {
        polls += 1;
        r.advance(20 * US);
        assert!(polls < 100_000, "never idle");
    }
    polls
}

fn addr(a: u32) -> [u8; 3] {
    [(a >> 16) as u8, (a >> 8) as u8, a as u8]
}

fn with_addr(op: u8, a: u32) -> Vec<u8> {
    let mut v = vec![op];
    v.extend(addr(a));
    v
}

fn program(r: &mut Rig<Flash>, a: u32, data: &[u8]) {
    cmd(r, 0x06);
    let mut v = with_addr(0x02, a);
    v.extend(data);
    run(r, Xfer::out(&v));
    wait_idle(r);
}

#[test]
fn identification_and_status() {
    let mut r = flash_rig(Mode::M0, 20 * NS);
    assert_eq!(run(&mut r, Xfer::out_in(&[0x9F], 3)), JEDEC_ID.to_vec());
    assert_eq!(run(&mut r, Xfer::out_in(&[0x90, 0, 0, 0], 2)), vec![0xEF, DEVICE_ID]);
    assert_eq!(run(&mut r, Xfer::out_in(&[0xAB, 0, 0, 0], 1)), vec![DEVICE_ID]);
    assert_eq!(sr1(&mut r), 0);
    cmd(&mut r, 0x06);
    assert_eq!(sr1(&mut r), 0x02, "WEL");
    cmd(&mut r, 0x04);
    assert_eq!(sr1(&mut r), 0);
    // the status register is read repeatedly while chip select stays low
    let two = run(&mut r, Xfer::out_in(&[0x05], 4));
    assert_eq!(two, vec![0; 4]);
    // SFDP header: the signature bytes 53h 46h 44h 50h
    let sfdp = Xfer { phases: vec![Phase::Out(vec![0x5A, 0, 0, 0], Width::Single), Phase::Dummy(8, Width::Single), Phase::In(4, Width::Single)] };
    assert_eq!(run(&mut r, sfdp), vec![0x53, 0x46, 0x44, 0x50]);
    assert!(r.chk.take_violations().is_empty());
}

#[test]
fn read_program_erase_with_busy_polling() {
    let mut r = flash_rig(Mode::M0, 10 * NS);
    program(&mut r, 0x100, &[0x12, 0x34, 0x56, 0x78]);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x100), 6)), vec![0x12, 0x34, 0x56, 0x78, 0xFF, 0xFF]);
    // programming can only clear bits: 0x12 & 0xF0 = 0x10
    program(&mut r, 0x100, &[0xF0]);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x100), 2)), vec![0x10, 0x34]);
    // a page program that runs past the end of the page wraps to its start (8.2.13)
    let page: Vec<u8> = (0..4).collect();
    program(&mut r, 0x2FE, &page);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x2FE), 2)), vec![0, 1]);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x200), 2)), vec![2, 3]);
    // erase the sector holding 0x100..: WEL needed, BUSY during tSE, everything 0xFF afterwards
    cmd(&mut r, 0x06);
    run(&mut r, Xfer::out(&with_addr(0x20, 0x100)));
    assert_eq!(sr1(&mut r) & 1, 1, "BUSY right after the erase instruction");
    let polls = wait_idle(&mut r);
    assert!(polls > 0);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x100), 4)), vec![0xFF; 4]);
    assert_eq!(r.tgt.slave.erases, 1);
    // while busy everything but the status reads is ignored
    cmd(&mut r, 0x06);
    run(&mut r, Xfer::out(&with_addr(0xD8, 0)));
    let ign = r.tgt.slave.ignored;
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x2FE), 2)).len(), 2);
    assert!(r.tgt.slave.ignored > ign, "a read while busy is ignored");
    wait_idle(&mut r);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x2FE), 2)), vec![0xFF, 0xFF], "block 0 was erased");
    assert!(r.chk.take_violations().is_empty());
}

#[test]
fn write_needs_write_enable_and_a_byte_boundary() {
    let mut r = flash_rig(Mode::M0, 10 * NS);
    // no WREN: ignored
    let mut v = with_addr(0x02, 0x40);
    v.push(0x00);
    run(&mut r, Xfer::out(&v));
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x40), 1)), vec![0xFF]);
    // WREN, then a program whose last byte is cut after 3 bits: ignored (8: "must complete on a byte boundary")
    cmd(&mut r, 0x06);
    r.ctrl.push(Xfer { phases: vec![Phase::Out(v.clone(), Width::Single)] });
    // append 3 clocks of a partial extra byte
    r.ctrl.push(Xfer { phases: vec![Phase::Out(with_addr(0x02, 0x40), Width::Single), Phase::Dummy(3, Width::Single)] });
    r.run(r.t + 10 * MS);
    wait_idle(&mut r);
    // the first of the two ran (WEL was set) and programmed 0x00; the cut one found WEL cleared
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x40), 1)), vec![0x00]);
    let before = r.tgt.slave.ignored;
    cmd(&mut r, 0x06);
    r.ctrl.push(Xfer { phases: vec![Phase::Out(with_addr(0x02, 0x80), Width::Single), Phase::Out(vec![0x0F], Width::Single), Phase::Dummy(3, Width::Single)] });
    r.run(r.t + 10 * MS);
    assert!(r.tgt.slave.ignored > before);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x80), 1)), vec![0xFF], "a program ending off a byte boundary is ignored");
}

#[test]
fn block_protect_blocks_program_and_erase() {
    let mut r = flash_rig(Mode::M0, 10 * NS);
    // size is 1 MiB here: BP = 0b110 (6) protects the upper half, TB = 0
    cmd(&mut r, 0x06);
    run(&mut r, Xfer::out(&[0x01, 0b0001_1000])); // BP1 BP2 -> BP = 0b110
    wait_idle(&mut r);
    assert_eq!(r.tgt.slave.protected(), (512 * 1024, 1 << 20));
    program(&mut r, 0x90000, &[0x00]); // upper half: ignored
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x90000), 1)), vec![0xFF]);
    program(&mut r, 0x10000, &[0x00]);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x10000), 1)), vec![0x00]);
    // chip erase is refused while anything is protected
    cmd(&mut r, 0x06);
    cmd(&mut r, 0xC7);
    assert_eq!(r.tgt.slave.erases, 0);
    // CMP complements the protected range
    cmd(&mut r, 0x06);
    run(&mut r, Xfer::out(&[0x31, 0x40]));
    wait_idle(&mut r);
    assert_eq!(r.tgt.slave.protected(), (0, 512 * 1024));
}

#[test]
fn dual_and_quad_reads_need_the_right_lanes_and_qe() {
    let mut r = flash_rig(Mode::M0, 10 * NS);
    program(&mut r, 0x300, &[0xDE, 0xAD, 0xBE, 0xEF]);
    let a = with_addr(0x0B, 0x300);
    let fast = Xfer { phases: vec![Phase::Out(a, Width::Single), Phase::Dummy(8, Width::Single), Phase::In(4, Width::Single)] };
    assert_eq!(run(&mut r, fast), vec![0xDE, 0xAD, 0xBE, 0xEF]);
    let a = with_addr(0x3B, 0x300);
    let dual_out = Xfer { phases: vec![Phase::Out(a, Width::Single), Phase::Dummy(8, Width::Single), Phase::In(4, Width::Dual)] };
    assert_eq!(run(&mut r, dual_out), vec![0xDE, 0xAD, 0xBE, 0xEF]);
    // BBh: address and mode byte on two lanes, no dummy clocks
    let dual_io = Xfer { phases: vec![Phase::Out(vec![0xBB], Width::Single), Phase::Out(vec![0x00, 0x03, 0x00, 0xFF], Width::Dual), Phase::In(4, Width::Dual)] };
    assert_eq!(run(&mut r, dual_io), vec![0xDE, 0xAD, 0xBE, 0xEF]);
    // quad needs QE (SR2 bit 1); without it the instruction is ignored and the lanes stay released (reads 0)
    let a = with_addr(0x6B, 0x300);
    let quad_out = Xfer { phases: vec![Phase::Out(a, Width::Single), Phase::Dummy(8, Width::Single), Phase::In(4, Width::Quad)] };
    assert_eq!(run(&mut r, quad_out.clone()), vec![0, 0, 0, 0]);
    cmd(&mut r, 0x06);
    run(&mut r, Xfer::out(&[0x31, 0x02]));
    wait_idle(&mut r);
    assert!(r.tgt.slave.qe());
    assert_eq!(run(&mut r, quad_out), vec![0xDE, 0xAD, 0xBE, 0xEF]);
    // EBh: command single, address + mode on four lanes, four dummy clocks
    let quad_io = Xfer { phases: vec![Phase::Out(vec![0xEB], Width::Single), Phase::Out(vec![0x00, 0x03, 0x00, 0xFF], Width::Quad), Phase::Dummy(4, Width::Quad), Phase::In(4, Width::Quad)] };
    assert_eq!(run(&mut r, quad_io), vec![0xDE, 0xAD, 0xBE, 0xEF]);
    // 32h: quad input page program
    cmd(&mut r, 0x06);
    run(&mut r, Xfer { phases: vec![Phase::Out(with_addr(0x32, 0x400), Width::Single), Phase::Out(vec![0xC3, 0x3C], Width::Quad)] });
    wait_idle(&mut r);
    assert_eq!(run(&mut r, Xfer::out_in(&with_addr(0x03, 0x400), 2)), vec![0xC3, 0x3C]);
    assert!(r.chk.take_violations().is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn reset_and_power_down() {
    let mut r = flash_rig(Mode::M3, 10 * NS);
    cmd(&mut r, 0x06);
    cmd(&mut r, 0x99); // reset without enable: ignored
    assert_eq!(sr1(&mut r), 0x02);
    cmd(&mut r, 0x66);
    cmd(&mut r, 0x99);
    assert_eq!(sr1(&mut r), 0, "reset cleared WEL");
    cmd(&mut r, 0xB9);
    assert_eq!(run(&mut r, Xfer::out_in(&[0x9F], 3)), vec![0, 0, 0], "power-down: only ABh is accepted");
    run(&mut r, Xfer::out_in(&[0xAB, 0, 0, 0], 1));
    assert_eq!(run(&mut r, Xfer::out_in(&[0x9F], 3)), JEDEC_ID.to_vec());
    // ABh as a single byte releases power-down too
    cmd(&mut r, 0xB9);
    cmd(&mut r, 0xAB);
    assert_eq!(run(&mut r, Xfer::out_in(&[0x9F], 3)), JEDEC_ID.to_vec());
}

/// The same flash sequence at coarse evaluation granularity gives the same data and a clean checker.
#[test]
fn cadence_independence() {
    let mut base: Option<Vec<u8>> = None;
    // the flash answers 3 ns after the shift edge (tCLQX 1.5 .. tCLQV 6 ns): a caller coarser than 3 ns would make it late by itself
    for q in [0u64, 1, NS, 2 * NS] {
        let mut r = flash_rig(Mode::M0, 20 * NS);
        r.quantum = q;
        program(&mut r, 0x10, &[1, 2, 3, 4, 5]);
        let d = run(&mut r, Xfer::out_in(&with_addr(0x03, 0x10), 5));
        let v = r.chk.take_violations();
        assert!(v.is_empty(), "q={q}: {v:?}");
        match &base {
            None => base = Some(d),
            Some(b) => assert_eq!(&d, b, "q={q}"),
        }
    }
    assert_eq!(base.unwrap(), vec![1, 2, 3, 4, 5]);
}
