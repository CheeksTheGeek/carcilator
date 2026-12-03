// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AES-256-GCM known answers (GCM specification test cases 13 to 16) and the IDE epoch machinery (`ide`): MAC epochs, early termination, key refresh, failures.

use cxl::aesgcm::{Aes256, Gcm};
use cxl::ide::*;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

#[test]
fn aes256_block_fips197() {
    // FIPS 197 appendix C.3
    let key: [u8; 32] = hex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f").try_into().unwrap();
    let pt: [u8; 16] = hex("00112233445566778899aabbccddeeff").try_into().unwrap();
    assert_eq!(Aes256::new(&key).encrypt_block(&pt).to_vec(), hex("8ea2b7ca516745bfeafc49904b496089"));
}

#[test]
fn gcm_test_cases_13_to_16() {
    let zero_key = [0u8; 32];
    // test case 13: empty plaintext
    let g = Gcm::new(&zero_key, &[0u8; 12]);
    assert_eq!(g.tag().to_vec(), hex("530f8afbc74536b9a963b4f1c4cb738b"));
    // test case 14: one zero block
    let mut g = Gcm::new(&zero_key, &[0u8; 12]);
    let mut p = [0u8; 16];
    g.crypt(&mut p, true);
    assert_eq!(p.to_vec(), hex("cea7403d4d606b6e074ec5d3baf39d18"));
    assert_eq!(g.tag().to_vec(), hex("d0d1c8a799996bf0265b98b5d48ab919"));
    // test cases 15 and 16
    let key: [u8; 32] = hex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308").try_into().unwrap();
    let iv: [u8; 12] = hex("cafebabefacedbaddecaf888").try_into().unwrap();
    let pt = hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255");
    let mut g = Gcm::new(&key, &iv);
    let mut c = pt.clone();
    // pieces of odd sizes: the incremental interface must give the same answer
    let (a, b) = c.split_at_mut(21);
    g.crypt(a, true);
    g.crypt(b, true);
    assert_eq!(c, hex("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662898015ad"));
    assert_eq!(g.tag().to_vec(), hex("b094dac5d93471bdec1a502270e3cc6c"));
    let aad = hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
    let mut g = Gcm::new(&key, &iv);
    g.aad(&aad[..7]);
    g.aad(&aad[7..]);
    let mut c = pt[..60].to_vec();
    g.crypt(&mut c, true);
    assert_eq!(c, hex("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662"));
    assert_eq!(g.tag().to_vec(), hex("76fc6ece0f4e1768cddf8853bb2d551b"));
}

fn flit(i: usize) -> [u8; 64] {
    let mut b = [0u8; 64];
    for (k, x) in b.iter_mut().enumerate() {
        *x = (i * 31 + k * 3) as u8;
    }
    b
}

/// Send `n` protocol flits through a transmitter and a receiver (MAC headers sent as soon as ready, after the flit that completes the epoch); returns the receiver.
fn run(mode: IdeMode, n: usize, tx_f: IdeTxFaults) -> (IdeTx, IdeRx, Vec<[u8; 64]>) {
    let mut tx = IdeTx::new(mode, 0);
    tx.f = tx_f;
    let mut rx = IdeRx::new(mode, 0);
    let mut plain_out = vec![];
    for i in 0..n {
        let mut b = flit(i);
        if tx.mac_pending() {
            // a MAC flit: Slot 0 carries the MAC (bytes 4..16 are the MAC, neither encrypted nor protected)
            let mac = tx.take_mac();
            b[4..16].copy_from_slice(&mac);
            let hdr_plain = b;
            tx.protect(&mut b, false, true);
            assert_eq!(&b[..16], &hdr_plain[..16], "A and the MAC bytes stay in the clear");
            rx.on_mac(&mac, false);
            let mut r = b;
            rx.unprotect(&mut r, false, true);
            plain_out.push(r);
            continue;
        }
        let orig = b;
        tx.protect(&mut b, false, false);
        assert_ne!(&b[4..], &orig[4..], "P is encrypted");
        assert_eq!(&b[..4], &orig[..4], "A is not");
        let mut r = b;
        rx.unprotect(&mut r, false, false);
        assert_eq!(r, orig, "flit {i} decrypts");
        plain_out.push(r);
    }
    (tx, rx, plain_out)
}

#[test]
fn containment_epochs_of_five_verify() {
    let (tx, rx, _) = run(IdeMode::Containment, 30, IdeTxFaults::default());
    assert!(tx.stats_epochs >= 4);
    assert!(rx.verified_epochs >= 4, "verified {}", rx.verified_epochs);
    assert_eq!(rx.state, IdeRxState::Active, "{:?}", rx.failed);
}

#[test]
fn skid_epochs_of_128_verify() {
    let (_, rx, _) = run(IdeMode::Skid, 300, IdeTxFaults::default());
    assert!(rx.verified_epochs >= 2, "verified {}", rx.verified_epochs);
    assert_eq!(rx.state, IdeRxState::Active, "{:?}", rx.failed);
}

#[test]
fn a_flipped_mac_bit_makes_the_receiver_insecure() {
    let (_, rx, _) = run(IdeMode::Containment, 30, IdeTxFaults { bad_mac: Some(1), ..Default::default() });
    assert_eq!(rx.state, IdeRxState::Insecure);
    assert_eq!(rx.failed, Some("MAC mismatch"));
}

#[test]
fn early_termination_mac_in_a_tmac_flit() {
    let mut tx = IdeTx::new(IdeMode::Containment, 0);
    let mut rx = IdeRx::new(IdeMode::Containment, 0);
    for i in 0..3 {
        let mut b = flit(i);
        tx.protect(&mut b, false, false);
        rx.unprotect(&mut b, false, false);
    }
    let mac = tx.truncate().expect("3 < 5 flits");
    assert!(tx.truncate().is_none(), "nothing left to terminate");
    rx.on_mac(&mac, true);
    assert_eq!((rx.verified_epochs, rx.state), (1, IdeRxState::Active));
}

#[test]
fn a_missing_mac_is_an_error_after_six_protocol_flits() {
    let (_, rx, _) = run(IdeMode::Containment, 30, IdeTxFaults { late_mac: Some(0), ..Default::default() });
    assert_eq!(rx.state, IdeRxState::Insecure);
}

#[test]
fn key_refresh_restarts_the_invocation_counter() {
    let mut tx = IdeTx::new(IdeMode::Containment, 1);
    let mut rx = IdeRx::new(IdeMode::Containment, 1);
    rx.on_start();
    for i in 0..5 {
        let mut b = flit(i);
        tx.protect(&mut b, false, false);
        rx.unprotect(&mut b, false, false);
    }
    // the epoch is complete (5 flits): its MAC is sent with the old key, then IDE.Start
    let mac = tx.take_mac();
    rx.on_mac(&mac, false);
    tx.new_key();
    rx.on_start();
    assert!(tx.idle_left > 0);
    for i in 5..15 {
        let mut b = flit(i);
        let orig = b;
        tx.protect(&mut b, false, false);
        rx.unprotect(&mut b, false, false);
        assert_eq!(b, orig);
        if tx.mac_pending() {
            let m = tx.take_mac();
            rx.on_mac(&m, false);
        }
    }
    assert_eq!(rx.state, IdeRxState::Active, "{:?}", rx.failed);
    assert!(rx.verified_epochs >= 3);
}

#[test]
fn start_in_the_middle_of_an_epoch_is_an_error() {
    let mut tx = IdeTx::new(IdeMode::Containment, 1);
    let mut rx = IdeRx::new(IdeMode::Containment, 1);
    rx.on_start();
    let mut b = flit(0);
    tx.protect(&mut b, false, false);
    rx.unprotect(&mut b, false, false);
    assert!(tx.mid_epoch());
    rx.on_start();
    assert_eq!(rx.state, IdeRxState::Insecure);
}
