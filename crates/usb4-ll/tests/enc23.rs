// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 2 / Gen 3 symbol encoding: Ordered Set values, TS1 / TS2, CL_WAKE, RS-FEC block (App. A.5.1 Example 1), pre-coder.
use usb4_ll::enc23::*;
use usb4_ll::rs::Decode;
use usb4_ll::scr23::*;

#[test]
fn ordered_set_values_of_tables_4_47_to_4_69() {
    // the spec words (63:0) assembled from the table rows
    let want: [(Os, u64); 10] = [
        (Os::Cl2Req, 0b111011_0000010010111011_0000010010111011_0000010010111000 << 10 | 0x0F2),
        (Os::Cl1Req, 0b111011_0000010001111011_0000010001111011_0000010001111011 << 10 | 0x0F2),
        (Os::Cl2Ack, 0b101011_0000010010101011_0000010010101011_0000010010111100 << 10 | 0x0F2),
        (Os::Cl1Ack, 0b101011_0000010001101011_0000010001101011_0000010001101011 << 10 | 0x0F2),
        (Os::Cl0sAck, 0b101011_0000010001010110_1011000001000101_0110101100000100 << 10 | 0x0F2),
        (Os::ClNack, 0b111111_0000010001111111_0000010001111111_0000010001000100 << 10 | 0x0F2),
        (Os::ClOff, 0b000011_1111110000111111_1100001111111100_0011111111000100 << 10 | 0x0F2),
        (Os::Tsnos, 0b111001_0011100100111001_0011100100111001_0011100100011100 << 10 | 0x30D),
        (Os::Skip, 0b001010_1100101011001010_1100101011001010_1100101011011100 << 10 | 0x30D),
        (Os::Deskew, 0b110111_1001011000111000_0011110010110111_1001011000111000 << 10 | 0x0F2),
    ];
    for (o, v) in want {
        assert_eq!(o.wire(), v.swap_bytes(), "{}", o.name());
        assert_eq!(Os::from_wire(o.wire()), Some(o));
        assert_eq!(scr_of(o.wire()), Some(o.scrambled()), "{} SCR", o.name());
    }
    // all distinct
    let mut w: Vec<u64> = Os::ALL.iter().map(|o| o.wire()).collect();
    w.sort_unstable();
    w.dedup();
    assert_eq!(w.len(), 10);
}

#[test]
fn ts1_ts2_fields() {
    let t = Ts::new(false, 1, 1);
    let v = t.wire().swap_bytes();
    assert_eq!((v >> 56) & 7, 1);
    assert_eq!((v >> 48) & 0xFF, 1);
    assert_eq!((v >> 26) & 7, 1);
    assert_eq!((v >> 10) & 0x3F, 0b10_0110);
    assert_eq!(v & 0x3FF, 0x0F2);
    assert_eq!(Ts::parse(t.wire()), Some(t));
    let t2 = Ts::new(true, 0, 0);
    assert_eq!((t2.wire().swap_bytes() >> 10) & 0x3F, 0b01_1001);
    assert_eq!(Ts::parse(t2.wire()), Some(t2));
    // the Table A-4 TS1 (reserved fields not zero) is still a TS1 with Lane Bonding Target 1, lane 0
    let a4 = 0x0100_0110_0400_98F2u64.swap_bytes();
    assert_eq!(Ts::parse(a4), Some(Ts::new(false, 1, 0)));
    // a Reserved Lane Bonding Target or Lane Number makes the TS ignored
    for (lbt, lane) in [(2u8, 0u8), (0, 2), (7, 0), (0, 0xFF)] {
        assert_eq!(Ts::parse(Ts { two: false, lbt, lane, lbt2: lbt }.wire()), None);
    }
    // not scrambled-SCR or unknown TSID
    assert_eq!(Ts::parse(Os::Skip.wire()), None);
}

#[test]
fn cl_wake_symbols() {
    // Gen 3: the byte CXh in bits 127:120 of even Symbols, its inverse in odd Symbols; the rest is SLOS
    let s0 = cl_wake_symbol(false, 3, 0, 2);
    let s1 = cl_wake_symbol(false, 3, 1, 2);
    assert_eq!(cl_wake_tag((s0 >> 64) as u64), Some((true, 3)));
    assert_eq!(cl_wake_tag((s1 >> 64) as u64), Some((false, 3)));
    let slos = slos_symbols128(false);
    assert_eq!(s0 as u64, slos[0] as u64, "the low half is untouched in Gen 3");
    assert_eq!((s0 >> 72) << 8, (slos[0] >> 72) << 8, "only the first 8 wire bits of the high half change");
    // Gen 2 with RS-FEC modifies both halves
    let g = cl_wake_symbol(true, 0xA, 0, 1);
    assert_eq!(cl_wake_tag(g as u64), Some((true, 0xA)));
    assert_eq!(cl_wake_tag((g >> 64) as u64), Some((true, 0xA)));
    // Gen 2 without RS-FEC: one half
    assert_eq!(cl_wake_tag(cl_wake_symbol(false, 1, 5, 0) as u64), Some((false, 1)));
    assert_eq!(cl_wake_tag(slos_words(false)[0]), None);
}

#[test]
fn fec_example1_block() {
    // payload bytes 1 .. 192 as the code sees them; all Symbols are data
    let mut pl = [0u128; FEC_SYMS];
    for i in 0..12 {
        for j in 0..16 {
            pl[i] |= (((16 * i + j + 1) as u8).reverse_bits() as u128) << (8 * j);
        }
    }
    let b = fec_encode(&pl, &[false; 12]);
    assert_eq!(b.len(), 198);
    assert_eq!(&b[..192], &(1..=192u8).collect::<Vec<_>>()[..]);
    assert_eq!(&b[192..], &[0x03, 0x33, 196, 215, 142, 109]);
    let (r, pl2, os) = fec_decode(&b);
    assert_eq!(r, Decode::Clean);
    assert_eq!(pl2, pl);
    assert_eq!(os, [false; 12]);
    // a Symbol marked as Ordered Set sets its sync bit; two byte errors are corrected, three are not
    let mut os_in = [false; 12];
    os_in[6] = true;
    let b = fec_encode(&pl, &os_in);
    assert_eq!(b[192..194], [0x03, 0x33 ^ (1 << 6)]);
    let mut bad = b.clone();
    bad[10] ^= 0x55;
    bad[150] ^= 0xAA;
    let (r, pl3, os3) = fec_decode(&bad);
    assert_eq!(r, Decode::Corrected(2));
    assert_eq!((pl3, os3), (pl, os_in));
    let mut bad = b.clone();
    bad[10] ^= 0x55;
    bad[150] ^= 0xAA;
    bad[190] ^= 0x01;
    assert_ne!(fec_decode(&bad).0, Decode::Clean);
}

#[test]
fn block_chunking_round_trips() {
    let bytes: Vec<u8> = (0..198u32).map(|i| (i * 31 + 7) as u8).collect();
    let ch = block_to_chunks(&bytes);
    assert_eq!(ch.len(), 25);
    assert_eq!(ch[24].1, 48);
    assert_eq!(chunks_to_block(&ch), bytes);
}

#[test]
fn precoder_example() {
    // USB4 4.3.1.6.2: 1,0,1,1,0 becomes 1,1,0,1,1
    let mut p = Precode23::default();
    let v = p.encode(0b01101, 5); // bit 0 first: 1,0,1,1,0
    assert_eq!(v, 0b11011);
    let mut d = Precode23::default();
    assert_eq!(d.decode(v, 5), 0b01101);
    // streams continue across calls
    let mut p = Precode23::default();
    let a = p.encode(0xFFFF_0000_1234_5678, 64);
    let b = p.encode(0x0F0F_0F0F_0F0F_0F0F, 64);
    let mut d = Precode23::default();
    assert_eq!(d.decode(a, 64), 0xFFFF_0000_1234_5678);
    assert_eq!(d.decode(b, 64), 0x0F0F_0F0F_0F0F_0F0F);
}
