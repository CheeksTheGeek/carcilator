// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::msc_dev::{BotFault, BotFn};
use usbclass::msc_host::{MscRun, hf, msc_session};
use usbclass::xfer::Rate;

fn run(fault: BotFault, rate: Rate, seed: u64, hfault: u32) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = BotFn::new(seed);
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(msc_session(&mut p, &MscRun { seed, hfault, ..Default::default() }));
    (r, p.ck.ids())
}

#[test]
fn clean_session_every_rate_and_seed() {
    for rate in [Rate::Fs, Rate::Hs, Rate::Ss] {
        for seed in 1..=20 {
            let (r, ids) = run(BotFault::None, rate, seed, 0);
            assert!(r.is_ok(), "rate {rate:?} seed {seed}: {r:?}");
            assert!(ids.is_empty(), "rate {rate:?} seed {seed}: {ids:?}");
        }
    }
}

#[test]
fn device_faults_are_caught_by_their_rule() {
    let cases = [
        (BotFault::CswSignature, "BOT-10"),
        (BotFault::CswTag, "BOT-11"),
        (BotFault::CswStatus3, "BOT-12"),
        (BotFault::ResidueTooBig, "BOT-13"),
        (BotFault::ResidueLie, "BOT-14"),
        (BotFault::NoPhaseError, "BOT-15"),
        (BotFault::PadWithoutResidue, "BOT-16"),
        (BotFault::NoShortStall, "BOT-17"),
        (BotFault::Overrun, "BOT-18"),
        (BotFault::MaxLunEmpty, "BOT-20"),
        (BotFault::MaxLunTooBig, "BOT-20"),
        (BotFault::ResetStalls, "BOT-20"),
        (BotFault::CapacityMismatch, "SCSI-2"),
        (BotFault::ShortInquiry, "SCSI-1"),
        (BotFault::SenseNoKey, "SCSI-4"),
        (BotFault::LostWrite, "SCSI-5"),
        (BotFault::BadSenseLength, "SCSI-3"),
    ];
    let mut bad = Vec::new();
    for (f, id) in cases {
        let (_r, ids) = run(f, Rate::Hs, 3, 0);
        if ids != vec![id] {
            bad.push(format!("{f:?}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn host_faults_are_caught_by_their_rule() {
    let cases = [
        (hf::CBW_FLAGS, "BOT-1"),
        (hf::CB_LENGTH, "BOT-2"),
        (hf::LUN, "BOT-3"),
        (hf::QUEUE, "BOT-4"),
        (hf::SIGNATURE, "BOT-5"),
        (hf::NO_RECOVERY, "BOT-6"),
        (hf::NO_CLEAR, "BOT-7"),
        (hf::LONG_OUT, "BOT-8"),
        (hf::MAXLUN_LEN, "BOT-9"),
        (hf::CDB_LEN, "SCSI-6"),
    ];
    let mut bad = Vec::new();
    for (h, id) in cases {
        let (_r, ids) = run(BotFault::None, Rate::Hs, 3, h);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn stimulus_runs_judge_the_device_only() {
    use usbclass::mon::Side;
    let go = |fault: BotFault, h: u32| {
        let mut f = BotFn::new(5);
        f.fault = fault;
        let mut p = Checked::new(LoopPipe::new(f, Rate::Hs));
        p.ck.side = Side::DeviceOnly;
        let _ = block_on(msc_session(&mut p, &MscRun { seed: 5, hfault: h, ..Default::default() }));
        p.ck.ids()
    };
    // an invalid CBW on purpose: a device that does not STALL Bulk-In breaks BOT-19, one that does is clean
    assert_eq!(go(BotFault::NoInvalidStall, hf::SIGNATURE), vec!["BOT-19"]);
    assert!(go(BotFault::None, hf::SIGNATURE).is_empty());
    // a valid CBW STALLed right after Reset Recovery
    assert_eq!(go(BotFault::StallAfterReset, hf::SIGNATURE), vec!["BOT-21"]);
    // host defects do not show in a device-only verdict
    assert!(go(BotFault::None, hf::CBW_FLAGS).is_empty());
}
