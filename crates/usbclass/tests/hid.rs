// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::hid::{HidFault, HidFn, HidRun, hid_session};
use usbclass::mon::Checked;
use usbclass::xfer::Rate;

fn run(fault: HidFault, rate: Rate, seed: u64, hfault: u32) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = HidFn::new();
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(hid_session(&mut p, &HidRun { seed, hfault, ..Default::default() }));
    (r, p.ck.ids())
}

#[test]
fn clean_session_every_rate_and_seed() {
    for rate in [Rate::Fs, Rate::Hs, Rate::Ss] {
        for seed in 1..=20 {
            let (r, ids) = run(HidFault::None, rate, seed, 0);
            assert!(r.is_ok(), "rate {rate:?} seed {seed}: {r:?}");
            assert!(ids.is_empty(), "rate {rate:?} seed {seed}: {ids:?}");
        }
    }
}

#[test]
fn faults_are_caught_by_their_rule() {
    let cases = [
        (HidFault::ShortReport, "HID-9"),
        (HidFault::KeyOutOfRange, "HID-10"),
        (HidFault::ReservedNonZero, "HID-10"),
        (HidFault::GetIdleWrong, "HID-8"),
        (HidFault::GetProtocolWrong, "HID-8"),
        (HidFault::ProtocolOnNonBoot, "HID-12"),
        (HidFault::ProtocolStall, "HID-12"),
        (HidFault::FeatureNotStored, "HID-8"),
        (HidFault::WrongDescLength, "HID-1"),
        (HidFault::NotBootLayout, "HID-6"),
    ];
    let mut bad = Vec::new();
    for (f, id) in cases {
        let (_r, ids) = run(f, Rate::Hs, 3, 0);
        if ids != vec![id] {
            bad.push(format!("{f:?}: expected {id}, got {ids:?}"));
        }
    }
    for (h, id) in [(1u32, "HID-7"), (2, "HID-7"), (3, "HID-7")] {
        let (_r, ids) = run(HidFault::None, Rate::Hs, 3, h);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn idle_rate() {
    // HID-11: an unchanged report repeated at once under an indefinite idle rate
    let (_r, ids) = run(HidFault::IdleIgnored, Rate::Hs, 3, 0);
    assert!(ids.contains(&"HID-11"), "{ids:?}");
}

#[test]
fn generic_session_on_the_model() {
    for rate in [Rate::Fs, Rate::Hs] {
        let mut p = Checked::new(LoopPipe::new(HidFn::new(), rate));
        let r = block_on(hid_session(&mut p, &HidRun { seed: 3, hfault: 0, generic: true }));
        let s = r.unwrap_or_else(|e| panic!("{rate:?}: {e}"));
        assert!(s.contains("interfaces=2") && s.contains("reports=8"), "{s}");
        assert!(p.ck.ids().is_empty(), "{:?}", p.ck.ids());
    }
}
