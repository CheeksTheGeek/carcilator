// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
use usb::link::block_on;
use usbclass::dev::LoopPipe;
use usbclass::mon::Checked;
use usbclass::net::{NetFault, NetFn, NetRun, build_ntb, net_session, parse_ntb};
use usbclass::xfer::Rate;

fn run(ncm: bool, fault: NetFault, rate: Rate, seed: u64, hfault: u32) -> (Result<String, String>, Vec<&'static str>) {
    let mut f = NetFn::new(ncm);
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, rate));
    let r = block_on(net_session(&mut p, &NetRun { seed, hfault }));
    (r, p.ck.ids())
}

#[test]
fn clean_sessions() {
    for ncm in [false, true] {
        for rate in [Rate::Fs, Rate::Hs, Rate::Ss] {
            for seed in 1..=20 {
                let (r, ids) = run(ncm, NetFault::None, rate, seed, 0);
                assert!(r.is_ok(), "ncm {ncm} {rate:?} seed {seed}: {r:?}");
                assert!(ids.is_empty(), "ncm {ncm} {rate:?} seed {seed}: {ids:?}");
            }
        }
    }
}

#[test]
fn device_faults() {
    let cases = [
        (NetFault::SeqStart, "NCM-6"),
        (NetFault::BlockLength, "NCM-3"),
        (NetFault::NoTerminator, "NCM-4"),
        (NetFault::Misaligned, "NCM-5"),
        (NetFault::TooBig, "NCM-9"),
        (NetFault::NoSpeedChange, "NCM-8"),
        (NetFault::NoNtb16, "NCM-2"),
        (NetFault::GetInputSizeWrong, "NCM-9"),
    ];
    let mut bad = Vec::new();
    for (f, id) in cases {
        let (_r, ids) = run(true, f, Rate::Hs, 3, 0);
        if ids != vec![id] {
            bad.push(format!("{f:?}: expected {id}, got {ids:?}"));
        }
    }
    for (h, id, ncm) in [(1u32, "ECM-3", false), (2, "NCM-7", true), (3, "NCM-5", true), (4, "NCM-6", true), (5, "NCM-7", true), (6, "NCM-4", true)] {
        let (_r, ids) = run(ncm, NetFault::None, Rate::Hs, 3, h);
        if ids != vec![id] {
            bad.push(format!("hfault {h}: expected {id}, got {ids:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn ntb_roundtrip_and_bounds() {
    let frames = vec![vec![0xAA; 60], vec![0xBB; 100], vec![0xCC; 14]];
    for fmt32 in [false, true] {
        let t = build_ntb(fmt32, 5, &frames, 4, 2, 4, false);
        let n = parse_ntb(&t, 4096, 4, 2, 4);
        assert!(n.issues.is_empty(), "{:?}", n.issues);
        assert_eq!(n.datagrams.len(), 3);
        assert_eq!(n.seq, 5);
    }
    // random bytes never panic, huge indexes and lengths are issues
    let mut r = usbclass::bytes::Prng::new(4);
    for k in 0..2000 {
        let mut t = build_ntb(k % 2 == 0, 0, &frames, 4, 2, 4, false);
        let n = r.below(t.len() as u64) as usize;
        if let Some(b) = t.get_mut(n) {
            *b = r.next_u64() as u8;
        }
        let _ = parse_ntb(&t, 4096, 4, 2, 4);
        let _ = parse_ntb(&r.bytes(k % 64), 4096, 4, 2, 4);
    }
    let mut t = build_ntb(false, 0, &frames, 4, 2, 4, false);
    t.splice(10..12, [0xFF, 0xFF]).for_each(drop);
    assert!(!parse_ntb(&t, 4096, 4, 2, 4).issues.is_empty());
}
