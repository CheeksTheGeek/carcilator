// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::{Function, LoopPipe};
use usbclass::inst::*;
use usbclass::mon::Checked;
use usbclass::xfer::Rate;

fn go<F: Function>(f: F, rate: Rate, run: impl FnOnce(&mut Checked<LoopPipe<F>>) -> Result<String, String>) -> (Result<String, String>, Vec<&'static str>) {
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = run(&mut p);
    (r, p.ck.ids())
}

#[test]
fn clean() {
    for rate in [Rate::Fs, Rate::Hs, Rate::Ss] {
        for seed in 1..=20 {
            let (r, ids) = go(BbFn::new(), rate, |p| block_on(bb_session(p)));
            assert!(r.is_ok() && ids.is_empty(), "bb {rate:?}: {r:?} {ids:?}");
            let (r, ids) = go(TmcFn::new(), rate, |p| block_on(tmc_session(p, &TmcRun { seed, hfault: 0 })));
            assert!(r.is_ok() && ids.is_empty(), "tmc {rate:?} {seed}: {r:?} {ids:?}");
            let (r, ids) = go(SicFn::new(), rate, |p| block_on(sic_session(p)));
            assert!(r.is_ok() && ids.is_empty(), "sic {rate:?}: {r:?} {ids:?}");
            let (r, ids) = go(MbimFn::new(), rate, |p| block_on(mbim_session(p, &MbimRun { seed, hfault: 0 })));
            assert!(r.is_ok() && ids.is_empty(), "mbim {rate:?} {seed}: {r:?} {ids:?}");
        }
    }
}

#[test]
fn faults() {
    let mut bad = Vec::new();
    let mut chk = |what: &str, got: Vec<&'static str>, want: &str| {
        if got != vec![want] {
            bad.push(format!("{what}: expected {want}, got {got:?}"));
        }
    };
    for (f, id) in [(BbFault::BadLength, "BB-2"), (BbFault::BadTotal, "BB-1"), (BbFault::BadPreferred, "BB-2"), (BbFault::BadSubclass, "BB-3")] {
        let mut b = BbFn::new();
        b.fault = f;
        chk(&format!("{f:?}"), go(b, Rate::Hs, |p| block_on(bb_session(p))).1, id);
    }
    for (f, id) in [(TmcFault::WrongTag, "TMC-3"), (TmcFault::WrongInverse, "TMC-3"), (TmcFault::ShortCaps, "TMC-4"), (TmcFault::WrongBcd, "TMC-4"), (TmcFault::TooMuchData, "TMC-3")] {
        let mut t = TmcFn::new();
        t.fault = f;
        chk(&format!("{f:?}"), go(t, Rate::Hs, |p| block_on(tmc_session(p, &TmcRun { seed: 3, hfault: 0 }))).1, id);
    }
    for (h, id) in [(1u32, "TMC-2"), (2, "TMC-5"), (3, "TMC-2")] {
        chk(&format!("tmc hfault {h}"), go(TmcFn::new(), Rate::Hs, |p| block_on(tmc_session(p, &TmcRun { seed: 3, hfault: h }))).1, id);
    }
    for (f, id) in [(SicFault::BadLength, "SIC-2"), (SicFault::BadType, "SIC-2"), (SicFault::WrongTid, "SIC-3"), (SicFault::NoResponse, "SIC-3"), (SicFault::BadEvent, "SIC-4")] {
        let mut s = SicFn::new();
        s.fault = f;
        chk(&format!("{f:?}"), go(s, Rate::Hs, |p| block_on(sic_session(p))).1, id);
    }
    for (f, id) in [(MbimFault::WrongTid, "MBIM-3"), (MbimFault::BadLength, "MBIM-2"), (MbimFault::SmallControl, "MBIM-1")] {
        let mut m = MbimFn::new();
        m.fault = f;
        chk(&format!("{f:?}"), go(m, Rate::Hs, |p| block_on(mbim_session(p, &MbimRun { seed: 3, hfault: 0 }))).1, id);
    }
    for (h, id) in [(1u32, "MBIM-3"), (2, "MBIM-3"), (3, "MBIM-2")] {
        chk(&format!("mbim hfault {h}"), go(MbimFn::new(), Rate::Hs, |p| block_on(mbim_session(p, &MbimRun { seed: 3, hfault: h }))).1, id);
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
