// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::uvc::{UvcFault, UvcFn, UvcRun, uvc_session};
use usbclass::xfer::Rate;

fn run(bulk: bool, fault: UvcFault, rate: Rate, seed: u64, hfault: u32) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = UvcFn::new(bulk);
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(uvc_session(&mut p, &UvcRun { seed, hfault, ..Default::default() }));
    (r, p.ck.ids())
}

#[test]
fn clean() {
    for bulk in [false, true] {
        for rate in [Rate::Hs, Rate::Ss] {
            for seed in 1..=20 {
                let (r, ids) = run(bulk, UvcFault::None, rate, seed, 0);
                assert!(r.is_ok(), "bulk {bulk} {rate:?} {seed}: {r:?}");
                assert!(ids.is_empty(), "bulk {bulk} {rate:?} {seed}: {ids:?}");
            }
        }
    }
}

#[test]
fn faults() {
    let mut bad = Vec::new();
    for (f, id) in [
        (UvcFault::ProbeChangesFrame, "UVC-6"),
        (UvcFault::ProbeShort, "UVC-6"),
        (UvcFault::BadFrameSize, "UVC-6"),
        (UvcFault::FidStuck, "UVC-9"),
        (UvcFault::ShortFrame, "UVC-9"),
        (UvcFault::BadHeaderLength, "UVC-8"),
        (UvcFault::OversizePayload, "UVC-10"),
        (UvcFault::ScrReserved, "UVC-11"),
    ] {
        for bulk in [false, true] {
            let (_r, ids) = run(bulk, f, Rate::Hs, 3, 0);
            if ids != vec![id] {
                bad.push(format!("{f:?} bulk {bulk}: expected {id}, got {ids:?}"));
            }
        }
    }
    for (h, id) in [(1u32, "UVC-7"), (2, "UVC-6"), (3, "UVC-6"), (4, "UVC-7")] {
        let (_r, ids) = run(false, UvcFault::None, Rate::Hs, 3, h);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
