// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 256B flit formats 3 .. 6 (UCIe 4.0 3.3.3, 3.3.4): known-answer tests of the byte positions of every figure, the Table 3-10 resolution, and clean links in every format.

mod common;
use common::*;
use ucie::d2d::{self, Adapter};
use ucie::flit256::{self, Class, FLIT};
use ucie::link::Link;
use ucie::pins::Geometry;

fn lay(fmt: u8) -> flit256::Layout {
    flit256::layout(fmt, Class::Stream).expect("layout")
}

#[test]
fn payload_sizes_follow_the_figures() {
    // Figure 3-15 (Format 3): 3 x 64B + 44B + 4B from the Protocol Layer; Figure 3-17 (Format 4): 62B + 64B + 64B + 50B; Figure 3-21 (Format 5): 62B + 58B + 64B + 52B;
    // Figure 3-25 (Format 6): 62B + 62B + 64B + 62B
    assert_eq!([3, 4, 5, 6].map(|f| lay(f).payload_len()), [240, 240, 236, 250]);
}

#[test]
fn payload_bytes_sit_where_the_figures_put_them() {
    // (format, payload index, flit byte)
    let kat: &[(u8, usize, usize)] = &[
        (3, 0, 0), (3, 235, 235), (3, 236, 238), (3, 239, 241),
        (4, 0, 2), (4, 61, 63), (4, 62, 64), (4, 239, 241),
        (5, 0, 2), (5, 61, 63), (5, 62, 64), (5, 119, 121), (5, 120, 128), (5, 183, 191), (5, 184, 192), (5, 235, 243),
        (6, 0, 2), (6, 61, 63), (6, 62, 64), (6, 123, 125), (6, 124, 128), (6, 187, 191), (6, 188, 192), (6, 249, 253),
    ];
    for &(f, j, byte) in kat {
        assert_eq!(lay(f).pos(j), byte, "Format {f} payload byte {j}");
    }
}

#[test]
fn headers_crcs_and_reserved_bytes_sit_where_the_figures_put_them() {
    // Flit Header: bytes 236 / 237 (Format 3, Figure 3-14), bytes 0 / 1 (Formats 4 .. 6); CRC0 at 252 / 253 and CRC1 at 254 / 255 in Formats 3 and 4, CRC0 at 126 / 127 and
    // CRC1 at 254 / 255 in Formats 5 and 6; CRC0 covers bytes 0..127 (Formats 3, 4) or 0..125 (Formats 5, 6), CRC1 bytes 128..241 or 128..253
    let want = [(3, 236, (0, 128), (128, 114), 252, 254), (4, 0, (0, 128), (128, 114), 252, 254), (5, 0, (0, 126), (128, 126), 126, 254), (6, 0, (0, 126), (128, 126), 126, 254)];
    for (f, fh, c0, c1, a0, a1) in want {
        let l = lay(f);
        assert_eq!((l.fh, l.crc0, l.crc1, l.c0_at, l.c1_at), (fh, c0, c1, a0, a1), "Format {f}");
    }
    assert_eq!(lay(3).rsvd, &[(242, 10)]);
    assert_eq!(lay(4).rsvd, &[(242, 10)]);
    assert_eq!(lay(5).rsvd, &[(122, 4), (244, 10)]);
    assert!(lay(6).rsvd.is_empty());
    // every byte of a flit belongs to exactly one of header, payload, reserved, CRC
    for f in 3..=6u8 {
        let l = lay(f);
        let mut owner = [0u8; FLIT];
        for &(s, n) in l.pay.iter().chain(l.rsvd.iter()) {
            for b in &mut owner[s..s + n] {
                *b += 1;
            }
        }
        for b in [l.fh, l.fh + 1, l.c0_at, l.c0_at + 1, l.c1_at, l.c1_at + 1] {
            owner[b] += 1;
        }
        // Format 3 Streaming: bytes 236 / 237 are the header and 238 .. 241 the payload tail
        assert!(owner.iter().all(|&o| o == 1), "Format {f}: byte ownership {:?}", owner.iter().enumerate().filter(|(_, o)| **o != 1).collect::<Vec<_>>());
    }
}

#[test]
fn the_crc_of_formats_5_and_6_covers_126_bytes_per_half() {
    for f in [5u8, 6] {
        let l = lay(f);
        let payload: Vec<u8> = (0..l.payload_len()).map(|j| (j * 7 + 3) as u8).collect();
        let mut fl = l.put_payload(&payload);
        l.set_header(&mut fl, 0x40, 0x01);
        l.seal(&mut fl);
        assert!(l.crc_ok(&fl));
        assert_eq!(l.crcs(&fl).0, d2d::crc16(&fl[0..126]));
        assert_eq!(l.crcs(&fl).1, d2d::crc16(&fl[128..254]));
        // a flipped payload bit is caught by the CRC of its half and by no other
        for (j, half) in [(10usize, 0), (130, 1)] {
            let mut g = fl;
            g[l.pos(j.min(l.payload_len() - 1))] ^= 0x10;
            let (c0, c1) = l.crcs(&g);
            let (s0, s1) = (u16::from(g[l.c0_at]) | u16::from(g[l.c0_at + 1]) << 8, u16::from(g[l.c1_at]) | u16::from(g[l.c1_at + 1]) << 8);
            assert_eq!((c0 != s0, c1 != s1), (half == 0, half == 1), "Format {f} byte {j}");
        }
    }
}

#[test]
fn table_3_10_resolves_the_streaming_format_by_priority() {
    use d2d::{ADV_RETRY, ADV_STACK0, ADV_STREAM, FIN_68B, FIN_LATOPT_NO, FIN_LATOPT_OPT, FIN_STD_END, FIN_STD_START};
    let base = ADV_STREAM | ADV_RETRY | ADV_STACK0;
    let fmt = |bits: u64| d2d::fmt_of(d2d::resolve(base | bits, base | bits));
    // Format 6 beats everything, Format 4 beats Format 3, Format 3 beats 68B, Format 5 has the lowest priority
    assert_eq!(fmt(FIN_LATOPT_OPT | FIN_STD_START | FIN_STD_END | FIN_68B | FIN_LATOPT_NO), 6);
    assert_eq!(fmt(FIN_STD_START | FIN_STD_END | FIN_68B | FIN_LATOPT_NO), 4);
    assert_eq!(fmt(FIN_STD_END | FIN_68B | FIN_LATOPT_NO), 3);
    assert_eq!(fmt(FIN_68B | FIN_LATOPT_NO), 2);
    assert_eq!(fmt(FIN_LATOPT_NO), 5);
    assert_eq!(fmt(0), 0);
    // only what both advertise counts
    let a = base | FIN_STD_START | FIN_STD_END | FIN_LATOPT_OPT;
    let b = base | FIN_STD_END | FIN_STD_START;
    assert_eq!(d2d::fmt_of(d2d::resolve(a, b)), 4);
    assert_eq!(d2d::fmt_of(d2d::resolve(a, base | FIN_STD_END)), 3);
    // Raw Format beats every 256B format
    assert_eq!(d2d::fmt_of(d2d::resolve(a | d2d::ADV_RAW, b | d2d::ADV_RAW)), 1);
}

#[test]
fn every_256b_format_is_clean_with_retry_and_the_handshake_phase() {
    for fmt in [3u8, 4, 5, 6] {
        let (ca, cb) = cfgs(Geometry::STD16);
        let mut l = Link::new(ca, cb, false);
        l.ada = Some(Adapter::with_format(200, fmt));
        l.adb = Some(Adapter::with_format(200, fmt));
        let r = run_checked_ad(&mut l, 4_000_000, 200);
        assert!(r.reached && r.ids.is_empty(), "format {fmt}: reached {} {:?}\n{}", r.reached, r.ids, r.text);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert_eq!((a.fmt, b.fmt), (fmt, fmt));
        assert_eq!((a.shp_exits, b.shp_exits), (1, 1), "format {fmt}");
        assert!(a.cnt.payload_rx_ok >= 200 && b.cnt.payload_rx_ok >= 200 && a.cnt.payload_bad == 0 && b.cnt.payload_bad == 0);
    }
}

#[test]
fn every_256b_format_survives_bit_errors_with_replays() {
    for fmt in [4u8, 5, 6] {
        let (ca, cb) = cfgs(Geometry::STD16);
        let mut l = Link::new(ca, cb, false);
        l.ada = Some(Adapter::with_format(300, fmt));
        l.adb = Some(Adapter::with_format(300, fmt));
        l.a.rdi_req = ucie::phy::RDI_ACTIVE;
        l.b.rdi_req = ucie::phy::RDI_ACTIVE;
        let mut chk = ucie::chk::Checker::new(l.g, MS);
        let (mut armed, mut reached) = (false, false);
        for _ in 0..8_000_000u64 {
            l.step();
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
            if !armed && l.ada.as_ref().is_some_and(|a| a.cnt.flits_tx > 40) {
                armed = true;
                let t0 = l.t;
                l.a_to_b.flips = (1..6).map(|k| (t0 + 3_000 * k, 3)).collect();
                l.b_to_a.flips = (1..6).map(|k| (t0 + 3_500 * k, 5)).collect();
            }
            if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
                reached = true;
                break;
            }
        }
        let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
        assert!(reached && chk.rule_ids().is_empty(), "format {fmt}: reached {reached}\n{text}");
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        assert!(a.cnt.crc_err + b.cnt.crc_err > 0, "format {fmt}: no CRC error was injected");
        assert!(a.cnt.replays + b.cnt.replays > 0, "format {fmt}: no replay happened");
        assert!(a.cnt.payload_bad == 0 && b.cnt.payload_bad == 0);
    }
}
