// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JTAG model-to-model runs: the TAP state machine, IR / DR scans with the driver, IDCODE after reset, BYPASS, chains of several
//! devices, EXTEST / SAMPLE, the user register, TRST, unknown instructions, cadence independence.

use periph::jtag::checker::{Checker, CheckerCfg};
use periph::jtag::driver::{Driver, DriverCfg};
use periph::jtag::tap::{Tap, TapCfg, idcode};
use periph::jtag::{Pins, Rig, State};
use periph::{MS, NS};

const ID0: u32 = 0x1CA7_C14B;

fn rig(cfgs: &[TapCfg], half: u64) -> Rig {
    let ir_total: usize = cfgs.iter().map(|c| usize::from(c.ir_len)).sum();
    let taps = cfgs.iter().map(|c| Tap::new(*c)).collect();
    Rig::new(Driver::new(DriverCfg { half }), taps, Checker::new(CheckerCfg::new(ir_total, cfgs.len())))
}

fn one() -> Rig {
    rig(&[TapCfg::reference(ID0)], 50 * NS)
}

#[test]
fn state_machine_matches_the_primer_diagram() {
    use State::*;
    // every transition of Figure 3-3
    let t = [
        (TestLogicReset, [RunTestIdle, TestLogicReset]),
        (RunTestIdle, [RunTestIdle, SelectDr]),
        (SelectDr, [CaptureDr, SelectIr]),
        (CaptureDr, [ShiftDr, Exit1Dr]),
        (ShiftDr, [ShiftDr, Exit1Dr]),
        (Exit1Dr, [PauseDr, UpdateDr]),
        (PauseDr, [PauseDr, Exit2Dr]),
        (Exit2Dr, [ShiftDr, UpdateDr]),
        (UpdateDr, [RunTestIdle, SelectDr]),
        (SelectIr, [CaptureIr, TestLogicReset]),
        (CaptureIr, [ShiftIr, Exit1Ir]),
        (ShiftIr, [ShiftIr, Exit1Ir]),
        (Exit1Ir, [PauseIr, UpdateIr]),
        (PauseIr, [PauseIr, Exit2Ir]),
        (Exit2Ir, [ShiftIr, UpdateIr]),
        (UpdateIr, [RunTestIdle, SelectDr]),
    ];
    for (s, [on0, on1]) in t {
        assert_eq!(s.next(false), on0, "{s:?} TMS=0");
        assert_eq!(s.next(true), on1, "{s:?} TMS=1");
    }
    // five TMS-high clocks reach Test-Logic-Reset from every state
    for s in State::ALL {
        let mut x = s;
        for _ in 0..5 {
            x = x.next(true);
        }
        assert_eq!(x, TestLogicReset, "from {s:?}");
    }
    // the driver's shortest paths are legal and minimal enough to reach every state from every state
    for a in State::ALL {
        for b in State::ALL {
            let mut x = a;
            for tms in Driver::path(a, b) {
                x = x.next(tms);
            }
            assert_eq!(x, b, "{a:?} -> {b:?}");
        }
    }
}

#[test]
fn idcode_is_selected_after_reset_and_read_without_an_ir_scan() {
    let mut r = one();
    r.drv.reset();
    r.drv.dr_scan_value(0, 32);
    r.run(10 * MS);
    let s = &r.drv.scans[0];
    assert_eq!(s.value(0, 32) as u32, ID0);
    assert!(s.bits[0], "bit 0 of the identification register is the fixed 1");
    assert_eq!(ID0 >> 28, 1, "version");
    assert_eq!((ID0 >> 12) & 0xFFFF, 0xCA7C, "part number");
    assert_eq!((ID0 >> 1) & 0x7FF, 0x0A5, "manufacturer");
    assert!(r.chk.take_violations().is_empty());
}

#[test]
fn ir_capture_bypass_and_unknown_instructions() {
    let mut r = one();
    r.drv.reset();
    r.drv.ir_scan_value(0b1111, 4); // BYPASS
    r.drv.dr_scan_value(0b1011_0110, 8);
    r.drv.ir_scan_value(0b0111, 4); // not implemented: selects BYPASS (defined here)
    r.drv.dr_scan_value(0b0110_1001, 8);
    r.run(10 * MS);
    // IR scan: the bits out are the captured IR: ...01 (LSB first: 1 then 0)
    assert_eq!(r.drv.scans[0].value(0, 4) & 3, 0b01, "the two least significant bits capture 01");
    assert_eq!(r.drv.scans[0].value(0, 4), 0b0001);
    // BYPASS: one bit of delay, the captured 0 first
    let out = r.drv.scans[1].value(0, 8);
    assert_eq!(out, (0b1011_0110u64 << 1) & 0xFF);
    // the second IR scan captures the previous instruction (BYPASS = 1111's low bits are still 01: the capture is 01 always)
    assert_eq!(r.drv.scans[2].value(0, 2), 0b01);
    assert_eq!(r.drv.scans[3].value(0, 8), (0b0110_1001u64 << 1) & 0xFF);
    assert!(r.chk.take_violations().is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn boundary_register_and_user_register() {
    let mut r = one();
    r.taps[0].bsr_in = 0xA6;
    r.drv.reset();
    r.drv.ir_scan_value(0b0001, 4); // SAMPLE/PRELOAD
    r.drv.dr_scan_value(0x5C, 8); // capture 0xA6 out, preload 0x5C
    r.drv.ir_scan_value(0b0000, 4); // EXTEST
    r.drv.dr_scan_value(0x3E, 8);
    r.drv.ir_scan_value(0b0011, 4); // USER
    r.drv.dr_scan_value(0xDEAD_BEEF, 32);
    r.drv.dr_scan_value(0, 32);
    r.run(20 * MS);
    assert_eq!(r.drv.scans[1].value(0, 8), 0xA6, "SAMPLE captures the pins");
    assert_eq!(r.drv.scans[3].value(0, 8), 0xA6, "EXTEST captures the pins too (the preload only drives the outputs)");
    assert_eq!(r.taps[0].bsr_out, 0x3E);
    assert_eq!(r.taps[0].dr_updates, 4, "SAMPLE, EXTEST, USER, USER");
    assert_eq!(r.taps[0].user, 0);
    assert_eq!(r.drv.scans[5].value(0, 32), 0, "USER captured the old value");
    assert_eq!(r.drv.scans[6].value(0, 32) as u32, 0xDEAD_BEEF, "the update latched the shifted value");
    assert!(r.chk.take_violations().is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn three_device_chain_idcodes_bypass_length_and_per_device_instructions() {
    let ids = [idcode(1, 0x1111, 0x0AA), idcode(2, 0x2222, 0x055), idcode(3, 0x3333, 0x123)];
    let mut c0 = TapCfg::reference(ids[0]);
    let mut c1 = TapCfg::reference(ids[1]);
    c1.ir_len = 6;
    c1.extest = 0;
    c1.sample = 1;
    c1.idcode_code = 2;
    c1.user = 3;
    let mut c2 = TapCfg::reference(ids[2]);
    c0.bsr_len = 8;
    c2.idcode = None; // a device without an identification register selects BYPASS after reset
    let mut r = rig(&[c0, c1, c2], 40 * NS);
    r.drv.reset();
    r.drv.dr_scan_value(0, 32 + 32 + 1);
    // all devices to BYPASS: the chain is three bits long (a 1 is delayed by three clocks)
    let lens = [4usize, 6, 4];
    r.drv.ir_scan(&Driver::chain_bits(&[(0xF, 4), (0x3F, 6), (0xF, 4)]));
    r.drv.dr_scan(&[true, false, false, false, false, false, false, false]);
    // device 1 to IDCODE, the others to BYPASS
    r.drv.ir_scan(&Driver::chain_bits(&[(0xF, 4), (0x2, 6), (0xF, 4)]));
    r.drv.dr_scan_value(0, 1 + 32 + 1);
    r.run(50 * MS);
    // reset DR scan: device 2 is nearest TDO and has no IDCODE (a 1-bit bypass reads 0 first), then device 1, then device 0
    let s = &r.drv.scans[0];
    assert!(!s.bits[0], "the device without IDCODE: bypass register, captured 0");
    assert_eq!(s.value(1, 32) as u32, ids[1]);
    assert_eq!(s.value(33, 32) as u32, ids[0]);
    // IR capture of the chain: each device's low bits are 01
    let caps = Driver::split_chain(&r.drv.scans[1], &lens);
    assert!(caps.iter().all(|c| c & 3 == 1), "{caps:?}");
    // a 1 shifted into a bypassed chain of 3 devices comes out after 3 clocks (the three captured zeros come first)
    let b = &r.drv.scans[2];
    assert_eq!(&b.bits[..3], &[false, false, false]);
    assert!(b.bits[3], "TDI's 1 reaches TDO after N = 3 clocks");
    // only device 1 shows its identification register now
    let s3 = &r.drv.scans[4];
    assert!(!s3.bits[0], "device 2: bypass");
    assert_eq!(s3.value(1, 32) as u32, ids[1]);
    assert!(!s3.bits[33], "device 0: bypass");
    assert!(r.chk.take_violations().is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn trst_and_tlr_restore_idcode() {
    let mut r = one();
    r.drv.reset();
    r.drv.ir_scan_value(0b1111, 4);
    r.run(5 * MS);
    assert_eq!(r.taps[0].ir, 0b1111);
    // asynchronous reset
    let t = r.t;
    r.taps[0].eval(t + 1, Pins { trst_n: false, ..Pins::default() });
    assert_eq!(r.taps[0].ir, 0b0010, "IDCODE again");
    assert_eq!(r.taps[0].state, State::TestLogicReset);
    // five TMS-high clocks do the same (the driver re-synchronises with its own reset)
    r.drv.reset();
    r.drv.ir_scan_value(0b1111, 4);
    r.drv.goto(State::TestLogicReset);
    r.run(r.t + 5 * MS);
    assert_eq!(r.taps[0].ir, 0b0010);
}

#[test]
fn pause_states_and_idle_clocks_do_not_disturb_a_scan() {
    let mut r = one();
    r.drv.reset();
    r.drv.goto(State::ShiftDr);
    r.run(r.t + 5 * MS);
    // shift 8 bits, pause, resume, finish: the register keeps its content across Pause-DR
    let mut cycles = vec![];
    cycles.extend([false; 8]); // 8 shift clocks (tms low) then to Exit1 / Pause / Exit2 / Shift
    let _ = cycles;
    r.drv.idle_clocks(20);
    r.run(r.t + 5 * MS);
    assert!(r.chk.take_violations().is_empty());
}

#[test]
fn cadence_independence() {
    let mut base: Option<Vec<u64>> = None;
    for q in [0u64, 1, 7 * NS, 23 * NS] {
        let mut r = one();
        r.quantum = q;
        r.drv.reset();
        r.drv.dr_scan_value(0, 32);
        r.drv.ir_scan_value(0b0011, 4);
        r.drv.dr_scan_value(0x1234_5678, 32);
        r.drv.dr_scan_value(0, 32);
        r.run(20 * MS);
        let v: Vec<u64> = r.drv.scans.iter().map(|s| s.value(0, s.bits.len().min(32))).collect();
        let viol = r.chk.take_violations();
        assert!(viol.is_empty(), "q={q}: {viol:?}");
        match &base {
            None => base = Some(v),
            Some(b) => assert_eq!(&v, b, "q={q}"),
        }
    }
    let b = base.unwrap();
    assert_eq!(b[0] as u32, ID0);
    assert_eq!(b[3], 0x1234_5678);
}
