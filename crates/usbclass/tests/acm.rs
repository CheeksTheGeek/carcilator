// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::cdc::{AcmFault, AcmFn, AcmRun, acm_session};
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::xfer::Rate;

fn run(fault: AcmFault, rate: Rate, seed: u64) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = AcmFn::new();
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(acm_session(&mut p, &AcmRun { seed, ..Default::default() }));
    (r, p.ck.ids())
}

#[test]
fn clean_session_every_rate_and_seed() {
    for rate in [Rate::Fs, Rate::Hs, Rate::Ss] {
        for seed in 1..=20 {
            let (r, ids) = run(AcmFault::None, rate, seed);
            assert!(r.is_ok(), "{r:?}");
            assert!(ids.is_empty(), "rate {rate:?} seed {seed}: {ids:?}");
        }
    }
}

#[test]
fn faults_are_caught_by_their_rule() {
    let cases = [
        (AcmFault::LcNotStored, "ACM-5"),
        (AcmFault::LcShort, "ACM-3"),
        (AcmFault::LcBadBits, "ACM-4"),
        (AcmFault::StallSetLc, "ACM-8"),
        (AcmFault::SerialStateReserved, "ACM-7"),
        (AcmFault::NotifBadLength, "CDC-5"),
    ];
    for (f, id) in cases {
        let (_r, ids) = run(f, Rate::Hs, 3);
        assert_eq!(ids, vec![id], "{f:?}");
    }
}

#[test]
fn host_faults_are_caught_by_their_rule() {
    let cases = [(1u32, "ACM-4"), (2, "ACM-6"), (3, "ACM-3"), (5, "ACM-6")];
    for (h, id) in cases {
        let mut p = Checked::new(LoopPipe::new(AcmFn::new(), Rate::Fs));
        let _ = block_on(acm_session(&mut p, &AcmRun { seed: 2, no_lc: true, hfault: h, ..Default::default() }));
        assert_eq!(p.ck.ids(), vec![id], "hfault {h}");
    }
    // a device that accepts SET_HOOK_STATE breaks CDC-6; one that STALLs it does not
    let mut f = AcmFn::new();
    f.fault = AcmFault::AcceptUnsupported;
    let mut p = Checked::new(LoopPipe::new(f, Rate::Fs));
    let _ = block_on(acm_session(&mut p, &AcmRun { seed: 2, no_lc: true, hfault: 4, ..Default::default() }));
    assert_eq!(p.ck.ids(), vec!["CDC-6"]);
    let mut p = Checked::new(LoopPipe::new(AcmFn::new(), Rate::Fs));
    let _ = block_on(acm_session(&mut p, &AcmRun { seed: 2, no_lc: true, hfault: 4, ..Default::default() }));
    assert!(p.ck.ids().is_empty());
}
