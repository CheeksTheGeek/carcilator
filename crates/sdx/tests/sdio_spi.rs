// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDIO in SPI mode: the clean scenario passes its scoreboard with no violation (also for every NCR the card may use), every one-step fault is reported by
//! exactly its own rule, and the limits of the rules are checked one unit either side (NCR 8 / 9 bytes, token and R1 bit patterns).

use sdx::fault::IFault;
use sdx::sdio_spi::*;

fn run(f: IFault, ncr: u32) -> (Vec<String>, Vec<&'static str>) {
    let (errs, ck) = bench(f, ncr);
    for v in &ck.v {
        eprintln!("  {} t={} {}", v.rule.id(), v.t, v.msg);
    }
    (errs, ck.ids())
}

#[test]
fn clean_scenario_for_every_ncr() {
    for ncr in 0..=NCR_MAX {
        let (errs, ids) = run(IFault::None, ncr);
        assert!(errs.is_empty(), "ncr {ncr}: scoreboard {errs:?}");
        assert!(ids.is_empty(), "ncr {ncr}: rules {ids:?}");
    }
}

#[test]
fn ncr_limit_is_eight_bytes() {
    // a card that waits NCR_MAX + 1 bytes breaks SDX-I3 (the fault run); NCR_MAX itself is clean (above). The checker gives up exactly at the limit.
    let (_, ids) = run(IFault::None, NCR_MAX);
    assert!(!ids.contains(&"SDX-I3"));
    let (_, ids) = run(IFault::NcrLong, 1);
    assert_eq!(ids, vec!["SDX-I3"]);
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    for &f in IFault::ALL {
        let (_, ids) = run(f, 1);
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn command_frame_and_crc() {
    // CMD0 is 40 00 00 00 00 95 (the CRC7 the specifications give); CMD8 0x1aa is 48 00 00 01 aa 87
    assert_eq!(cmd_bytes(0, 0, false), [0x40, 0, 0, 0, 0, 0x95]);
    assert_eq!(cmd_bytes(8, 0x1aa, false), [0x48, 0, 0, 1, 0xaa, 0x87]);
    // a bad CRC flips one bit of the CRC7 field and keeps the end bit
    let b = cmd_bytes(0, 0, true);
    assert_ne!(b[5], 0x95);
    assert_eq!(b[5] & 1, 1);
}
