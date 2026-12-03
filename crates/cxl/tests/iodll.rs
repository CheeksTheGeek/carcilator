// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.io 68B data link layer (`iodll`): framing, LCRC, sequence numbers, Ack / Nak, replay.

use cxl::iodll::*;
use pcie_flit::tlp::FmTlp;

/// Alternate flits between two ends for a while; `flips`: (direction 0 = a to b, flit index, byte): bit 7 of that byte is flipped.
fn pump(a: &mut Dll, b: &mut Dll, now: &mut u64, n: &mut [usize; 2], flips: &[(usize, usize, usize)]) {
    for _ in 0..4000 {
        *now += 200_000;
        if a.has_work(*now) {
            let mut f = a.tx_flit(*now);
            if let Some(x) = flips.iter().find(|x| x.0 == 0 && x.1 == n[0]) {
                f[x.2] ^= 0x80;
            }
            n[0] += 1;
            b.rx_flit(&f, *now);
        }
        if b.has_work(*now) {
            let mut f = b.tx_flit(*now);
            if let Some(x) = flips.iter().find(|x| x.0 == 1 && x.1 == n[1]) {
                f[x.2] ^= 0x80;
            }
            n[1] += 1;
            a.rx_flit(&f, *now);
        }
    }
}

fn tlps(n: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|i| {
            let t = FmTlp::mem_write(0x0100, i as u16, 0x1000 + 4 * i as u64, &[i as u8, 1, 2, 3], 0xF, 0);
            nf_encode(&t).unwrap()
        })
        .collect()
}

#[test]
fn crc_vectors_roundtrip() {
    // frame CRC / parity of TLP Length 1 is the EDS token (4.2.2.3.1)
    assert_eq!(stp(1, 0)[..3], [0x1F, 0x80, 0x90]);
    let s = parse_stp(&stp(6, 0x123)).unwrap();
    assert_eq!((s.len, s.seq, s.crc_ok), (6, 0x123, true));
    let mut t = stp(6, 0x123);
    t[2] ^= 0x10;
    assert!(!parse_stp(&t).unwrap().crc_ok);
    let d = Dllp::Ack(0xABC);
    assert_eq!(Dllp::parse(&d.bytes()), Some(d));
    assert_eq!(Dllp::parse(&Dllp::InitFc(true, 2, 0x55, 0x123).bytes()), Some(Dllp::InitFc(true, 2, 0x55, 0x123)));
    let f = d.framed();
    assert_eq!(&f[..2], &SDP);
    assert_eq!(&f[6..], &dllp_crc(&d.bytes()));
}

#[test]
fn nonflit_tlps_roundtrip() {
    let cases = vec![
        FmTlp::mem_read(0x0100, 7, 0x1_0000_0040, 4, 0xF, 0xF),
        FmTlp::mem_write(0x0100, 9, 0x2000, &[1, 2, 3, 4, 5, 6, 7, 8], 0xF, 0xF),
        FmTlp::cfg_request(0x0100, 3, 0x0100, 0x40, false, None, 0xF, None),
        FmTlp::completion(0x0200, 0x0100, 5, 0, 0, 4, &[9, 8, 7, 6]),
    ];
    for t in cases {
        let b = nf_encode(&t).expect("encode");
        assert_eq!(b.len(), nf_len(&b), "{t:?}");
        let back = nf_decode(&b).expect("decode");
        assert_eq!(nf_encode(&back).unwrap(), b);
    }
}

#[test]
fn host_tlps_survive_the_nonflit_conversion_exactly() {
    // the TLPs the CXL scenario programs build: after the conversion to the non-Flit format and back the Flex Bus flit-mode encoding is identical
    let cases = vec![
        FmTlp::mem_read(0x0100, 7, 0x1_0000_0040, 1, 0xF, 0),
        FmTlp::mem_read(0x0100, 7, 0xF000_0040, 1, 0xF, 0),
        FmTlp::mem_write(0x0100, 9, 0x1_0000_0044, &0x1234_5678u32.to_le_bytes(), 0xF, 0),
        FmTlp::mem_write(0x0100, 9, 0xF000_0044, &0x1234_5678u32.to_le_bytes(), 0xF, 0),
        FmTlp::cfg_request(0x0100, 3, 0x0100, 0x1, false, Some(0), 0x3, None),
        FmTlp::cfg_request(0x0100, 1023, 0x0100, 0x3FF, false, None, 0xF, None),
        FmTlp::completion(0x0100, 0x0100, 5, 0, 0, 4, &0xDEAD_BEEFu32.to_le_bytes()),
        FmTlp::completion(0x0100, 0x0100, 5, 0, 0, 4, &[]),
        FmTlp::message(0x0100, 0x7E, 4, &[6, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 0x0000_1E98, 0x6800_0000),
    ];
    for t in cases {
        let nf = nf_encode(&t).expect("encode");
        let back = nf_decode(&nf).unwrap_or_else(|| panic!("decode of {t:?}"));
        assert_eq!(back.encode().unwrap(), t.encode().unwrap(), "{t:?}\n{back:?}");
    }
}

#[test]
fn flow_control_init_then_tlps_in_order() {
    let (mut a, mut b) = (Dll::new(), Dll::new());
    a.start();
    b.start();
    let mut now = 0;
    let mut n = [0usize; 2];
    pump(&mut a, &mut b, &mut now, &mut n, &[]);
    assert!(a.active() && b.active());
    for t in tlps(20) {
        a.send(t);
    }
    pump(&mut a, &mut b, &mut now, &mut n, &[]);
    assert_eq!(b.tlp_rx.len(), 20);
    for (i, t) in tlps(20).iter().enumerate() {
        assert_eq!(&b.tlp_rx[i], t);
    }
    assert_eq!(a.n_replays, 0);
}

#[test]
fn bad_lcrc_is_nakked_and_replayed_in_order() {
    let (mut a, mut b) = (Dll::new(), Dll::new());
    a.start();
    b.start();
    let mut now = 0;
    let mut n = [0usize; 2];
    pump(&mut a, &mut b, &mut now, &mut n, &[]);
    for t in tlps(12) {
        a.send(t);
    }
    // the first two flits a sends now carry TLP bytes: flip a bit in each (byte 10 is inside the first TLP, byte 40 inside a later one)
    let f0 = n[0];
    pump(&mut a, &mut b, &mut now, &mut n, &[(0, f0, 10), (0, f0 + 1, 40)]);
    assert_eq!(b.tlp_rx.len(), 12, "all TLPs delivered exactly once");
    for (i, t) in tlps(12).iter().enumerate() {
        assert_eq!(&b.tlp_rx[i], t, "TLP {i} in order");
    }
    assert!(b.n_bad >= 1, "the receiver saw a bad TLP");
    assert!(b.n_naks_tx >= 1, "and answered with a Nak");
    assert!(a.n_replays >= 1, "and the transmitter replayed");
}

#[test]
fn lost_acks_are_recovered_by_the_replay_timer() {
    let (mut a, mut b) = (Dll::new(), Dll::new());
    a.start();
    b.start();
    b.f.no_ack = true;
    let mut now = 0;
    let mut n = [0usize; 2];
    pump(&mut a, &mut b, &mut now, &mut n, &[]);
    for t in tlps(3) {
        a.send(t);
    }
    pump(&mut a, &mut b, &mut now, &mut n, &[]);
    assert_eq!(b.tlp_rx.len(), 3, "duplicates from the replays are discarded");
    assert!(a.n_replays >= 1, "the REPLAY_TIMER expired");
}
