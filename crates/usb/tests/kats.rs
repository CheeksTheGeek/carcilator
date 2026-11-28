// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests: CRC5 / CRC16 (the specification's residuals and polynomials, an independent table-driven CRC16, vectors
//! labelled "widely published"), PID encodings (USB 2.0 Table 8-1), NRZI / bit stuffing / SYNC / EOP (7.1.8 - 7.1.10, 7.1.13.2),
//! and the line encode -> decode round trip at LS / FS / HS.

use periph::Rng;
use usb::crc::*;
use usb::line::*;
use usb::pkt::*;

#[test]
fn crc5_residual_is_01100_for_every_token_field() {
    // USB 2.0 8.3.5.1: the residual of an error-free token is 01100B
    for v in 0..2048u16 {
        let bytes = [Pid::Setup.byte(), v as u8, (crc5_wire(v) << 3) | (v >> 8) as u8];
        assert!(matches!(parse(&bytes), Parsed::Ok(_)), "field {v:#x}");
        // the register run over the 11 field bits then the 5 CRC bits (first sent first) ends at the residual
        let mut reg = crc5_run(0x1F, u32::from(v), 11);
        for i in 0..5 {
            reg = crc5_run(reg, u32::from((crc5_wire(v) >> i) & 1), 1);
        }
        assert_eq!(reg, CRC5_RESIDUAL);
    }
}

#[test]
fn crc16_residual_is_800d_and_table_driven_agrees() {
    // USB 2.0 8.3.5.2: residual 1000000000001101B
    let mut rng = Rng::new(7);
    for n in [0usize, 1, 2, 7, 8, 64, 1023, 1024] {
        let d: Vec<u8> = (0..n).map(|_| rng.byte()).collect();
        let mut all = d.clone();
        all.extend_from_slice(&crc16_bytes(&d));
        assert_eq!(crc16_run(0xFFFF, &all), CRC16_RESIDUAL, "len {n}");
        assert_eq!(crc16(&d), crc16_table_driven(&d), "len {n}");
    }
}

#[test]
fn widely_published_vectors() {
    // Not in the specification text: SETUP addr 0 ep 0 is 2D 00 10; the GET_DESCRIPTOR(device, 64) setup data
    // 80 06 00 01 00 00 40 00 is followed by CRC16 bytes DD 94 (common in bus-analyzer traces)
    assert_eq!(Packet::token(Pid::Setup, 0, 0).to_bytes(), vec![0x2D, 0x00, 0x10]);
    let d = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x40, 0x00];
    assert_eq!(crc16_bytes(&d), [0xDD, 0x94]);
    // IN addr 1 ep 1 is 69 81 E0? computed: PID 0x69, field 0x081 -> bytes 81 08|crc
    let b = Packet::token(Pid::In, 1, 1).to_bytes();
    assert_eq!(&b[..2], &[0x69, 0x81]);
}

#[test]
fn pid_encodings_table_8_1() {
    let want = [
        (Pid::Out, 0b0001u8),
        (Pid::In, 0b1001),
        (Pid::Sof, 0b0101),
        (Pid::Setup, 0b1101),
        (Pid::Data0, 0b0011),
        (Pid::Data1, 0b1011),
        (Pid::Data2, 0b0111),
        (Pid::MData, 0b1111),
        (Pid::Ack, 0b0010),
        (Pid::Nak, 0b1010),
        (Pid::Stall, 0b1110),
        (Pid::Nyet, 0b0110),
        (Pid::Pre, 0b1100),
        (Pid::Split, 0b1000),
        (Pid::Ping, 0b0100),
        (Pid::Ext, 0b0000),
    ];
    for (p, v) in want {
        assert_eq!(p.nibble(), v, "{}", p.name());
        assert_eq!(p.byte() & 0xF, v);
        assert_eq!(p.byte() >> 4, !v & 0xF, "check field of {}", p.name());
        assert_eq!(Pid::from_nibble(v), p);
    }
    assert_eq!(Pid::Ack.byte(), 0xD2);
    assert_eq!(Pid::Data0.byte(), 0xC3);
    assert_eq!(Pid::Setup.byte(), 0x2D);
    // groups: the first two PID bits (8.3.1)
    assert_eq!(Pid::Out.group(), Group::Token);
    assert_eq!(Pid::Data1.group(), Group::Data);
    assert_eq!(Pid::Nak.group(), Group::Handshake);
    assert_eq!(Pid::Ping.group(), Group::Special);
}

#[test]
fn sync_and_nrzi() {
    // 7.1.10: FS / LS SYNC is KJKJKJKK, NRZ 00000001; HS is 15 KJ pairs and KK (32 symbols)
    let bits = packet_bits(Speed::Fs, &[], &TxOpts::default());
    assert_eq!(bits, [false, false, false, false, false, false, false, true]);
    let w = encode(Speed::Fs, 0, &[Pid::Ack.byte()], false, &TxOpts::default());
    let syms: Vec<Line> = w.edges.iter().take(7).map(|e| e.1).collect();
    assert_eq!(syms, [Line::K, Line::J, Line::K, Line::J, Line::K, Line::J, Line::K]);
    let hb = packet_bits(Speed::Hs, &[], &TxOpts::default());
    assert_eq!(hb.len(), 32);
    assert!(hb[..31].iter().all(|b| !b) && hb[31]);
}

#[test]
fn bit_stuffing_after_six_ones_counting_the_sync_one() {
    // 7.1.9: the one that ends SYNC counts as the first one: byte FF gives five data ones, then the stuffed zero
    let bits = packet_bits(Speed::Fs, &[0xFF], &TxOpts::default());
    let data = &bits[8..];
    assert_eq!(data, [true, true, true, true, true, false, true, true, true]);
    // six ones in the middle of a byte stream: 0x3F (six ones) preceded by a zero gets a stuffed zero
    let bits = packet_bits(Speed::Fs, &[0x3F], &TxOpts::default());
    // after the sync one: 1 1 1 1 1 1 -> sync one + 5 ones = six, stuffed zero after the fifth data one
    assert_eq!(&bits[8..], [true, true, true, true, true, false, true, false, false]);
    // a zero is stuffed even at the very end of the packet (7.1.9)
    let bits = packet_bits(Speed::Fs, &[0xFC], &TxOpts::default());
    // FC = 1111 1100, LSb first 0 0 1 1 1 1 1 1: six ones at the end of the packet: the stuffed zero is the last bit
    assert_eq!(*bits.last().unwrap(), false);
    assert_eq!(bits.len(), 8 + 8 + 1);
}

#[test]
fn eop_forms() {
    // 7.1.13.2.1: FS SE0 for two bit times, then J; 7.1.13.2.2: HS 8 symbols, SOF 40
    let w = encode(Speed::Fs, 0, &[Pid::Ack.byte()], false, &TxOpts::default());
    let n = w.edges.len();
    assert_eq!(w.edges[n - 2].1, Line::Se0);
    assert_eq!(w.edges[n - 1].1, Line::J);
    assert!((w.edges[n - 1].0 - w.edges[n - 2].0).abs_diff(Speed::Fs.bits_ps(2)) <= 1);
    let w = encode(Speed::Hs, 0, &[Pid::Ack.byte()], false, &TxOpts::default());
    let n = w.edges.len();
    assert_eq!(w.edges[n - 1].1, Line::Idle);
    assert!((w.edges[n - 1].0 - w.edges[n - 2].0).abs_diff(Speed::Hs.bits_ps(8)) <= 1);
    let w = encode(Speed::Hs, 0, &Packet::Sof { frame: 5 }.to_bytes(), true, &TxOpts::default());
    let n = w.edges.len();
    assert!((w.edges[n - 1].0 - w.edges[n - 2].0).abs_diff(Speed::Hs.bits_ps(40)) <= 1);
}

#[test]
fn bit_time_is_rational() {
    // defined here: edge n = n * 1e12 / rate, one rounding; 480 Mb/s: 1000 bit times are exactly 2 083 333 ps
    assert_eq!(Speed::Hs.bits_ps(1000), 2_083_333);
    assert_eq!(Speed::Hs.bits_ps(3), 6_250);
    assert_eq!(Speed::Fs.bits_ps(12), 1_000_000);
    assert_eq!(Speed::Ls.bits_ps(3), 2_000_000);
}

#[test]
fn encode_decode_round_trip_all_speeds() {
    let mut rng = Rng::new(3);
    for sp in [Speed::Ls, Speed::Fs, Speed::Hs] {
        for _ in 0..300 {
            let kind = rng.below(4);
            let n = rng.below(70) as usize;
            let mut d: Vec<u8> = (0..n).map(|_| rng.byte()).collect();
            if rng.below(3) == 0 {
                d.iter_mut().for_each(|b| *b = 0xFF); // long runs of ones: stuffing everywhere
            }
            let p = match kind {
                0 => Packet::token(Pid::In, rng.byte() & 0x7F, rng.byte() & 0xF),
                1 => Packet::Sof { frame: (rng.next_u64() & 0x7FF) as u16 },
                2 => Packet::data(Pid::Data1, &d),
                _ => Packet::Handshake(Pid::Ack),
            };
            let bytes = p.to_bytes();
            let w = encode(sp, 12345, &bytes, matches!(p, Packet::Sof { .. }), &TxOpts::default());
            let rx = decode(sp, Src::Host, &w.edges, None);
            assert!(rx.sync_ok && !rx.stuff_error && !rx.partial_byte, "{sp:?} {p:?}");
            assert_eq!(rx.bytes, bytes, "{sp:?} {p:?}");
            assert_eq!(parse(&rx.bytes), Parsed::Ok(p));
            let m = rx.measured_bit_ps.unwrap();
            assert!((m / sp.bits_ps(1) as f64 - 1.0).abs() < 1e-3);
        }
    }
}

#[test]
fn defects_are_seen_by_the_decoder() {
    let bytes = Packet::data(Pid::Data0, &[0xFF; 12]).to_bytes();
    let w = encode(Speed::Fs, 0, &bytes, false, &TxOpts { skip_stuff: true, ..Default::default() });
    let rx = decode(Speed::Fs, Src::Host, &w.edges, None);
    assert!(rx.stuff_error);
    let w = encode(Speed::Fs, 0, &bytes, false, &TxOpts { bad_sync: true, ..Default::default() });
    assert!(!decode(Speed::Fs, Src::Host, &w.edges, None).sync_ok);
    let w = encode(Speed::Fs, 0, &bytes, false, &TxOpts { extra_bit: true, ..Default::default() });
    assert!(decode(Speed::Fs, Src::Host, &w.edges, None).partial_byte);
}
