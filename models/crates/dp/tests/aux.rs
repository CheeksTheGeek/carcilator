// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AUX_CH codec, sample-driven line receive, sink replies (CTS-LL 5.2.1.x style transactions), EDID over I2C-over-AUX, 8b/10b round trip.

use dp::aux::*;
use dp::c8b10b::{self, Dec, Rd, encode};
use dp::dpcd_table as r;
use dp::sink::{Sink, SinkCfg, edid_block};

#[test]
fn request_and_reply_round_trip() {
    for q in [Req::native_read(0x202, 6), Req::native_write(0x102, &[0x21, 0, 0]), Req::i2c_write(0x50, true, &[0]), Req::i2c_read(0x50, false, 16), Req::i2c_addr_only(0x50, true, false), Req::i2c_status(0x50, true)] {
        assert_eq!(Req::parse(&q.to_bytes()).unwrap(), q);
    }
    for p in [Rep::ack(&[1, 2, 3]), Rep::nack(Some(2)), Rep::defer()] {
        assert_eq!(Rep::parse(&p.to_bytes()).unwrap(), p);
    }
    // the native write 80-02-02-09-00-11-22-33-44-55-66-77-88-99 of CTS-LL 5.2.1.9 is comm 8, addr 0x00202, LEN 9 (ten data bytes)
    let q = Req::parse(&[0x80, 0x02, 0x02, 0x09, 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99]).unwrap();
    assert!(q.is_native() && q.is_write());
    assert_eq!((q.addr, q.count(), q.data.len()), (0x202, 10, 10));
}

#[test]
fn line_codec_round_trip_and_defects() {
    let body = Req::native_write(0x100, &[0x0a, 0x84]).to_bytes();
    let b = Burst::new(Side::Source, 5_000_000, &body, 28, UI_PS);
    let d = decode(&b);
    assert_eq!((d.zeros, d.sync_end, d.stop, d.bits, d.ui_bad), (28, true, true, body.len() * 8, false));
    assert_eq!(d.body, body);
    // 0.4..0.6 us unit interval limits: 0.5 us +-20 %
    for (ui, bad) in [(700_000, true), (800_000, false), (1_000_000, false), (1_200_000, false), (1_250_000, true)] {
        assert_eq!(decode(&Burst::new(Side::Source, 0, &body, 28, ui)).ui_bad, bad, "bit time {ui}");
    }
}

#[test]
fn sample_driven_receive_matches_the_burst() {
    // drive a burst sample by sample (50 ns clock) and receive it back
    let body = Req::native_read(0x200, 6).to_bytes();
    let tx = Tx::new(1_000_000, &body, 30, UI_PS);
    let mut rx = Rx::default();
    let mut got = None;
    let mut t = 0u64;
    while t < tx.end + 2_000_000 {
        let lv = tx.at(t);
        if let Some(b) = rx.sample(t, lv.is_some(), lv.unwrap_or(false), Side::Source) {
            got = Some(b);
        }
        t += 50_000;
    }
    let d = decode(&got.expect("burst"));
    assert_eq!(d.body, body);
    assert!(d.sync_end && d.stop && !d.ui_bad && d.zeros == 30);
}

#[test]
fn sink_dpcd_access() {
    let mut s = Sink::new(SinkCfg::default());
    // CTS-LL 5.2.1.1: read one byte from a valid DPCD address; 5.2.1.2 twelve bytes
    assert_eq!(s.aux(&Req::native_read(r::DPCD_REV, 1), false).unwrap(), Rep::ack(&[0x14]));
    assert_eq!(s.aux(&Req::native_read(0, 12), false).unwrap().data.len(), 12);
    // 5.2.1.3 / 5.2.1.4: writes to the link configuration field
    assert_eq!(s.aux(&Req::native_write(r::LINK_BW_SET, &[0x0a]), false).unwrap(), Rep::ack(&[]));
    assert_eq!(s.reg(r::LINK_BW_SET), 0x0a);
    // 5.2.1.5: a write to the read-only capability field is NACKed with M = 0
    assert_eq!(s.aux(&Req::native_write(0x001, &[1; 9]), false).unwrap(), Rep::nack(Some(0)));
    // an unsupported address reads as zero with an ACK
    assert_eq!(s.aux(&Req::native_read(0xf0000, 2), false).unwrap(), Rep::ack(&[0, 0]));
    // 5.2.1.9: an illegal request (no STOP) is not answered
    assert!(s.aux(&Req::native_write(0x202, &[0; 10]), true).is_none());
}

#[test]
fn edid_read_over_i2c_over_aux() {
    // CTS-LL 5.2.1.6 / 5.2.1.7: offset write with MOT, then 16-byte reads
    let mut s = Sink::new(SinkCfg::default());
    let r0 = s.aux(&Req::i2c_write(0x50, true, &[0]), false).unwrap();
    assert_eq!((r0.native, r0.i2c, r0.data.len()), (0, 0, 0));
    let mut e = vec![];
    for i in 0..8 {
        let p = s.aux(&Req::i2c_read(0x50, i < 7, 16), false).unwrap();
        assert_eq!(p.native, 0);
        e.extend(p.data);
    }
    assert_eq!(e, edid_block());
    assert_eq!(e.iter().map(|&x| u32::from(x)).sum::<u32>() % 256, 0);
    // another I2C address: NACK on the address
    let p = s.aux(&Req::i2c_read(0x51, false, 1), false).unwrap();
    assert_eq!((p.native, p.i2c), (0, 1));
}

#[test]
fn eight_b_ten_b_round_trip() {
    for rd0 in [Rd::Minus, Rd::Plus] {
        for d in 0..=255u8 {
            let (g, rd1) = encode(d, false, rd0).unwrap();
            assert_eq!(c8b10b::decode(g, rd0), (Dec::Ok { d, k: false }, rd1));
        }
        for k in [0xf7u8, 0xfb, 0x1c, 0x3c, 0x5c, 0x7c, 0xbc, 0xdc, 0xfd, 0xfe] {
            let (g, rd1) = encode(k, true, rd0).unwrap();
            assert_eq!(c8b10b::decode(g, rd0), (Dec::Ok { d: k, k: true }, rd1), "K code {k:02x}");
        }
    }
    // K28.5 with RD-: 001111 1010 (abcdei fghj), Table 3-9 / ANSI INCITS 230
    assert_eq!(encode(0xbc, true, Rd::Minus).unwrap().0, 0b0011111010);
}
