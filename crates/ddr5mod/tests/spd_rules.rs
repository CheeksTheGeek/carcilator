// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SPD5118 hub + SPD5 contents: every rule has a defect / image that breaks exactly it, and a clean twin.

use ddr5mod::sb::{crc8, t_bit};
use ddr5mod::spd5::{self, ModType, Spd5, SpdRule};
use ddr5mod::spd5118::{HubFault, HubRule};
use ddr5mod::spd_tb;

#[test]
fn hub_rules_clean_and_faulted() {
    let mut errs = Vec::new();
    for &r in HubRule::ALL {
        let clean = spd_tb::run(r, None);
        if !clean.is_empty() {
            errs.push(format!("{} clean: {:?}", r.id(), clean));
        }
        let f = HubFault::ALL.iter().find(|f| f.2 == r).unwrap().0;
        let got: Vec<HubRule> = {
            let mut v: Vec<HubRule> = spd_tb::run(r, Some(f)).into_iter().map(|x| x.0).collect();
            v.dedup();
            v
        };
        if got != vec![r] {
            errs.push(format!("{} fault {:?}: got {:?}", r.id(), f, got.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

#[test]
fn spd_image_rules_negatives_and_reference() {
    for t in [ModType::Rdimm, ModType::Udimm, ModType::Cudimm] {
        assert!(spd5::check(&Spd5::reference(t).0).is_empty(), "{t:?} reference");
    }
    for &r in SpdRule::ALL {
        if r == SpdRule::P1 {
            continue;
        }
        for t in [ModType::Rdimm, ModType::Udimm] {
            let img = spd5::negative(r, t).unwrap();
            assert_eq!(spd5::check(&img), vec![r], "{} on {t:?}", r.id());
        }
    }
    assert_eq!(spd5::check_wp(0x1ff), vec![]);
    assert_eq!(spd5::check_wp(0x0ff), vec![SpdRule::P1]);
    assert_eq!(spd5::check_wp(0x1fe), vec![SpdRule::P1]);
}

#[test]
fn hub_serves_the_image_through_i2c_pages() {
    let img = Spd5::reference(ModType::Rdimm).0;
    assert_eq!(spd_tb::read_image(None), img);
    // a defective hub returns bytes that fail the CRC rule
    let bad = spd_tb::read_image(Some(HubFault::NvmFlip));
    assert!(spd5::check(&bad).contains(&SpdRule::S7));
}

#[test]
fn crc_kats() {
    // CRC-16 (0x1021, init 0): "123456789" -> 0x31C3 (XMODEM); CRC-8 (0x07, init 0): "123456789" -> 0xF4
    assert_eq!(spd5::crc16(b"123456789"), 0x31C3);
    assert_eq!(crc8(b"123456789"), 0xF4);
    assert!(t_bit(0x00) && !t_bit(0x01) && t_bit(0x03));
}

#[test]
fn hub_write_recovery_window_is_ps_exact() {
    use ddr5mod::sb::SbDev;
    use ddr5mod::spd5118::{Hub, TWC_PS};
    let mut h = Hub::new(0);
    assert!(h.select(0, false));
    h.wr(0, 0x80 | 0x07);
    h.wr(0, 0x11);
    h.stop(1000); // the write cycle starts at the STOP
    assert!(!h.select(1000 + TWC_PS - 1, false), "one ps before the write cycle ends");
    assert!(h.select(1000 + TWC_PS, false), "at the end of the write cycle");
}
