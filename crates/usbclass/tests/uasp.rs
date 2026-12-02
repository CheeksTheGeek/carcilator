// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::uasp::{UaspFault, UaspFn, UaspRun, uasp_session};
use usbclass::xfer::Rate;

fn run(fault: UaspFault, rate: Rate, seed: u64, hfault: u32) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = UaspFn::new(seed, rate == Rate::Ss);
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(uasp_session(&mut p, &UaspRun { seed, hfault }));
    (r, p.ck.ids())
}

#[test]
fn clean() {
    for rate in [Rate::Hs, Rate::Ss] {
        for seed in 1..=20 {
            let (r, ids) = run(UaspFault::None, rate, seed, 0);
            assert!(r.is_ok(), "{rate:?} {seed}: {r:?}");
            assert!(ids.is_empty(), "{rate:?} {seed}: {ids:?}");
        }
    }
}

#[test]
fn faults() {
    let mut bad = Vec::new();
    for (f, id) in [(UaspFault::WrongTag, "UASP-5"), (UaspFault::ShortSense, "UASP-4"), (UaspFault::SenseBeforeData, "UASP-6"), (UaspFault::BadTmResponse, "UASP-7"), (UaspFault::BadStatus, "UASP-8")] {
        for rate in [Rate::Hs, Rate::Ss] {
            let (_r, ids) = run(f, rate, 3, 0);
            if ids != vec![id] {
                bad.push(format!("{f:?} {rate:?}: expected {id}, got {ids:?}"));
            }
        }
    }
    for (h, id) in [(1u32, "UASP-5"), (2, "UASP-4"), (3, "UASP-9"), (4, "UASP-4")] {
        let (_r, ids) = run(UaspFault::None, Rate::Ss, 3, h);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
