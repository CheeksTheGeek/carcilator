// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::uac::{UacFault, UacFn, UacRun, Ver, uac_session};
use usbclass::xfer::Rate;

fn run(ver: Ver, fault: UacFault, rate: Rate, seed: u64, hfault: u32) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = UacFn::new(ver);
    f.fault = fault;
    f.hs = matches!(rate, Rate::Hs | Rate::Ss);
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(uac_session(&mut p, &UacRun { seed, hfault, ..Default::default() }));
    (r, p.ck.ids())
}

#[test]
fn clean() {
    for ver in [Ver::V1, Ver::V2, Ver::V3] {
        for rate in [Rate::Fs, Rate::Hs] {
            for seed in 1..=20 {
                let (r, ids) = run(ver, UacFault::None, rate, seed, 0);
                assert!(r.is_ok(), "{ver:?} {rate:?} {seed}: {r:?}");
                assert!(ids.is_empty(), "{ver:?} {rate:?} {seed}: {ids:?}");
            }
        }
    }
}

#[test]
fn faults() {
    let mut bad = Vec::new();
    for (f, id) in [(UacFault::RateNotKept, "UAC-7"), (UacFault::BadRange, "UAC-6"), (UacFault::FeedbackWrong, "UAC-8"), (UacFault::FeedbackLength, "UAC-8"), (UacFault::ClockValidBad, "UAC-6")] {
        for rate in [Rate::Fs, Rate::Hs] {
            let (_r, ids) = run(Ver::V2, f, rate, 3, 0);
            if ids != vec![id] {
                bad.push(format!("{f:?} {rate:?}: expected {id}, got {ids:?}"));
            }
        }
    }
    let (_r, ids) = run(Ver::V2, UacFault::OutOfRange, Rate::Hs, 3, 4);
    if ids != vec!["UAC-7"] {
        bad.push(format!("OutOfRange: {ids:?}"));
    }
    let (_r, ids) = run(Ver::V2, UacFault::None, Rate::Hs, 3, 4);
    if !ids.is_empty() {
        bad.push(format!("a device that STALLs an out-of-range rate: {ids:?}"));
    }
    for (h, id) in [(1u32, "UAC-9"), (2, "UAC-9"), (3, "UAC-6")] {
        let (_r, ids) = run(Ver::V2, UacFault::None, Rate::Hs, 3, h);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
