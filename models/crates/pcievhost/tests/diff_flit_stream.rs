// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `flit_stream`: the TLP-length decoder and header tables (every input of the small domains), the TX
//! assembler (random TLP pushes, `build_tl`, `build_flit`) and the RX deframer (random TL pushes, corrupted and garbage flits,
//! pop loops), driving the C object (through `pcievhost-cref`) and the Rust port in lock step and comparing every return
//! value, every output buffer and the full state afterwards.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::flit_stream as rs;
use pcievhost_cref::flit_stream as c;
use std::os::raw::c_int;

fn new_c_tx() -> Box<c::FlitTxStream_t> {
    let mut t: Box<c::FlitTxStream_t> = unsafe { Box::new(std::mem::zeroed()) };
    unsafe { c::FlitStreamTxInit(&mut *t) };
    t
}

fn new_c_rx() -> Box<c::FlitRxStream_t> {
    let mut t: Box<c::FlitRxStream_t> = unsafe { Box::new(std::mem::zeroed()) };
    unsafe { c::FlitStreamRxInit(&mut *t) };
    t
}

fn assert_tx_same(a: &c::FlitTxStream_t, b: &rs::FlitTxStream, what: &str) {
    assert_eq!(a.buf[..], b.buf[..], "tx.buf {what}");
    assert_eq!(a.wr, b.wr, "tx.wr {what}");
    assert_eq!(a.rd, b.rd, "tx.rd {what}");
    assert_eq!(a.qlen[..], b.qlen[..], "tx.qlen {what}");
    assert_eq!(a.qhead, b.qhead, "tx.qhead {what}");
    assert_eq!(a.qcount, b.qcount, "tx.qcount {what}");
    assert_eq!(a.cur_rem, b.cur_rem, "tx.cur_rem {what}");
    assert_eq!(a.nop_run, b.nop_run, "tx.nop_run {what}");
}

fn assert_rx_same(a: &c::FlitRxStream_t, b: &rs::FlitRxStream, what: &str) {
    assert_eq!(a.buf[..], b.buf[..], "rx.buf {what}");
    assert_eq!(a.len, b.len, "rx.len {what}");
    assert_eq!(a.nop_dw, b.nop_dw, "rx.nop_dw {what}");
    assert_eq!(a.half_tlps, b.half_tlps, "rx.half_tlps {what}");
    assert_eq!(a.dl_proto_err, b.dl_proto_err, "rx.dl_proto_err {what}");
}

/// A TLP of a random shape whose header declares exactly its byte length (so the receiver can re-frame it).
fn random_tlp(r: &mut Rng) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    // 0..=2 leading 1DW prefixes (types 128..=143)
    for _ in 0..r.below(3) {
        v.extend_from_slice(&[128 + r.below(16) as u8, r.byte(), r.byte(), r.byte()]);
    }
    const TYPES: [u8; 12] = [3, 10, 32, 48, 64, 66, 74, 96, 112, 123, 22, 156];
    let ty = TYPES[r.below(12) as usize];
    let ohc = if r.chance(1, 2) { 0 } else { r.below(32) as u8 };
    let ts = if r.chance(2, 3) { 0 } else { r.below(8) as u8 };
    let len10: i32 = if rs::flit6_type_has_payload(ty) != 0 {
        match r.below(8) {
            0 => 0, // 1024 DW
            1 => r.range(200, 1023),
            _ => r.range(1, 40),
        }
    } else {
        0
    };
    let data_dw = if rs::flit6_type_has_payload(ty) != 0 { if len10 == 0 { 1024 } else { len10 } } else { 0 };
    let dw = rs::flit6_type_hdr_dw(ty) + rs::flit6_ohc_dw(ohc) + data_dw + rs::flit6_trailer_dw(ts);
    let mut body = vec![0u8; dw as usize * 4];
    r.fill(&mut body);
    body[0] = ty;
    body[1] = (r.below(8) as u8) << 5 | (ohc & 0x1F);
    body[2] = (ts << 5) | ((r.below(8) as u8) << 2) | ((len10 >> 8) & 3) as u8;
    body[3] = (len10 & 0xFF) as u8;
    v.extend_from_slice(&body);
    v
}

#[test]
fn diff_type_tables_exhaustive() {
    for t in 0..=255u8 {
        assert_eq!(unsafe { c::Flit6TypeHdrDw(t) }, rs::flit6_type_hdr_dw(t), "hdr {t}");
        assert_eq!(unsafe { c::Flit6TypeHasPayload(t) }, rs::flit6_type_has_payload(t), "payload {t}");
        assert_eq!(unsafe { c::Flit6OhcDw(t) }, rs::flit6_ohc_dw(t), "ohc {t}");
        assert_eq!(unsafe { c::Flit6TrailerDw(t) }, rs::flit6_trailer_dw(t), "ts {t}");
    }
}

#[test]
fn diff_tlp_len_dw() {
    let mut r = Rng::new(0x57A0);
    let (mut n0, mut n1, mut n2) = (0, 0, 0);
    // all single-DW headers x all type/ohc/ts/length byte combinations of the first DW
    for ty in 0..=255u8 {
        for b1 in [0x00u8, 0x01, 0x1F, 0xE0, 0xFF, 0x08, 0x10, 0x18] {
            for b2 in [0x00u8, 0x03, 0xE0, 0xFF, 0x20, 0xA1] {
                for b3 in [0x00u8, 0x01, 0xFF, 0x7F] {
                    let mut p = [0xCCu8; 128];
                    p[..4].copy_from_slice(&[ty, b1, b2, b3]);
                    for avail in [0, 3, 4, 16, 64] {
                        let (mut la, mut lb) = (-7, -7);
                        let ra = unsafe { c::Flit6TlpLenDw(p.as_ptr(), avail, &mut la) };
                        let rb = rs::flit6_tlp_len_dw(&p, avail, Some(&mut lb));
                        assert_eq!((ra, la), (rb, lb), "ty {ty} {b1:02x} {b2:02x} {b3:02x} avail {avail}");
                    }
                }
            }
        }
    }
    for case in 0..80_000 {
        let mut p = [0u8; 160];
        for dw in 0..40 {
            let ty = match r.below(6) {
                0 => 0,
                1 | 2 => 128 + r.below(16) as u8, // 1DW local prefix types
                3 => 141,
                _ => r.byte(),
            };
            p[dw * 4] = ty;
            for k in 1..4 {
                p[dw * 4 + k] = r.byte();
            }
        }
        let avail = r.range(0, 160);
        let (mut la, mut lb) = (-7, -7);
        let ra = unsafe { c::Flit6TlpLenDw(p.as_ptr(), avail, &mut la) };
        let rb = rs::flit6_tlp_len_dw(&p, avail, Some(&mut lb));
        assert_eq!((ra, la), (rb, lb), "random case {case} avail {avail}");
        match ra {
            0 => n0 += 1,
            1 => n1 += 1,
            _ => n2 += 1,
        }
        // NULL len_dw
        let ra = unsafe { c::Flit6TlpLenDw(p.as_ptr(), avail, std::ptr::null_mut()) };
        let rb = rs::flit6_tlp_len_dw(&p, avail, None);
        assert_eq!(ra, rb);
    }
    println!("diff_flit_stream tlp_len: {n0} ok, {n1} need-more, {n2} malformed");
    assert!(n0 > 1000 && n1 > 1000 && n2 > 100);
}

#[test]
fn diff_tx_assembler() {
    let mut r = Rng::new(0x57A1);
    let mut ca = new_c_tx();
    let mut ra = rs::FlitTxStream::default();
    let (mut n_push_ok, mut n_push_full, mut n_push_bad, mut n_flits, mut n_compact) = (0, 0, 0, 0, 0);
    for scenario in 0..2500 {
        unsafe { c::FlitStreamTxInit(&mut *ca) };
        rs::flit_stream_tx_init(&mut ra);
        assert_tx_same(&ca, &ra, "after init");
        let nops = r.range(5, 60);
        let big_bias = r.chance(1, 4);
        for op in 0..nops {
            let what = format!("scenario {scenario} op {op}");
            match r.below(10) {
                0..=4 => {
                    // push
                    let tlp: Vec<u8> = match r.below(12) {
                        0 => vec![0u8; r.range(0, 8) as usize], // 0 / 1..=7 bytes: bad lengths (zero-length too)
                        1 => vec![r.byte(); 4 * r.range(250, 1100) as usize], // big, fills the byte buffer
                        2 if big_bias => vec![0xA5; 4 * r.range(100, 800) as usize],
                        3 => {
                            let mut v = vec![0u8; 4 * r.range(1, 4) as usize + r.range(1, 3) as usize]; // not a multiple of 4
                            r.fill(&mut v);
                            v
                        }
                        _ => random_tlp(&mut r),
                    };
                    let len = tlp.len() as c_int;
                    let pa = unsafe { c::FlitStreamTxPush(&mut *ca, tlp.as_ptr(), len) };
                    let pb = rs::flit_stream_tx_push(&mut ra, &tlp, len);
                    assert_eq!(pa, pb, "push rc {what} len {len}");
                    match pa {
                        0 => n_push_ok += 1,
                        1 => n_push_full += 1,
                        _ => n_push_bad += 1,
                    }
                    if ca.rd == 0 && ra.rd == 0 && ra.wr > 0 && pa == 0 && op > 0 {
                        n_compact += 1; // rough indicator that compaction/reset states were visited
                    }
                }
                5..=7 => {
                    let mut tla = [0xEEu8; 236];
                    let mut tlb = [0xEEu8; 236];
                    let (mut sa, mut sb) = (-5, -5);
                    let want_starts = r.chance(2, 3);
                    let na = unsafe {
                        c::FlitStreamTxBuildTl(&mut *ca, tla.as_mut_ptr(), if want_starts { &mut sa } else { std::ptr::null_mut() })
                    };
                    let nb = rs::flit_stream_tx_build_tl(&mut ra, &mut tlb, if want_starts { Some(&mut sb) } else { None });
                    assert_eq!((na, sa), (nb, sb), "build_tl rc/starts {what}");
                    assert_eq!(tla[..], tlb[..], "build_tl bytes {what}");
                    n_flits += 1;
                }
                8 => {
                    let mut fa = [0xEEu8; 256];
                    let mut fb = [0xEEu8; 256];
                    let na = unsafe { c::FlitStreamTxBuildFlit(&mut *ca, fa.as_mut_ptr()) };
                    let nb = rs::flit_stream_tx_build_flit(&mut ra, &mut fb);
                    assert_eq!(na, nb, "build_flit rc {what}");
                    assert_eq!(fa[..], fb[..], "build_flit bytes {what}");
                    n_flits += 1;
                }
                _ => {
                    if r.chance(1, 5) {
                        unsafe { c::FlitStreamTxInit(&mut *ca) };
                        rs::flit_stream_tx_init(&mut ra);
                    }
                }
            }
            assert_tx_same(&ca, &ra, &what);
        }
    }
    println!("diff_flit_stream tx: push ok {n_push_ok} full {n_push_full} bad {n_push_bad}, {n_flits} flits, {n_compact} compact-ish");
    assert!(n_push_ok > 3000 && n_push_full > 50 && n_push_bad > 100 && n_flits > 10_000);
}

fn corrupt(r: &mut Rng, flit: &mut [u8; 256]) {
    match r.below(8) {
        0 => r.fill(flit),
        1..=3 => {
            let n = 1 + r.below(4);
            for _ in 0..n {
                flit[r.below(256) as usize] ^= r.byte() | 1;
            }
        }
        _ => {}
    }
}

#[test]
fn diff_rx_deframer() {
    let mut r = Rng::new(0x57A2);
    let mut rxa = new_c_rx();
    let mut rxb = rs::FlitRxStream::default();
    let mut txg = new_c_tx(); // realistic TL/flit generator (C object; its own equality is tested above)
    let (mut n_tlp, mut n_wait, mut n_desync, mut n_full, mut n_flit_ok, mut n_flit_bad) = (0, 0, 0, 0, 0, 0);
    for scenario in 0..2500 {
        unsafe { c::FlitStreamRxInit(&mut *rxa) };
        rs::flit_stream_rx_init(&mut rxb);
        assert_rx_same(&rxa, &rxb, "after init");
        unsafe { c::FlitStreamTxInit(&mut *txg) };
        let garbage_mode = r.chance(1, 6);
        let nops = r.range(5, 50);
        for op in 0..nops {
            let what = format!("scenario {scenario} op {op}");
            match r.below(10) {
                0..=2 => {
                    // queue realistic TLPs into the generator
                    for _ in 0..r.range(1, 5) {
                        let t = random_tlp(&mut r);
                        unsafe { c::FlitStreamTxPush(&mut *txg, t.as_ptr(), t.len() as c_int) };
                    }
                }
                3 | 4 => {
                    // push_tl: a realistic TL region, an all-NOP one, or raw random bytes
                    let mut tl = [0u8; 236];
                    match if garbage_mode { 2 + r.below(3) } else { r.below(6) } {
                        0 | 1 => {
                            unsafe { c::FlitStreamTxBuildTl(&mut *txg, tl.as_mut_ptr(), std::ptr::null_mut()) };
                        }
                        2 => r.fill(&mut tl),
                        3 => {
                            // a run of 1DW prefixes (types 128..=143): an unbounded run is a desync
                            for dw in 0..59 {
                                tl[dw * 4] = 128 + r.below(16) as u8;
                            }
                        }
                        4 => {
                            // the header of a 1024DW write: the TLP never completes in one flit
                            r.fill(&mut tl);
                            tl[0] = 64;
                            tl[2] &= !0x03;
                            tl[3] = 0;
                        }
                        _ => {}
                    }
                    let pa = unsafe { c::FlitStreamRxPushTl(&mut *rxa, tl.as_ptr()) };
                    let pb = rs::flit_stream_rx_push_tl(&mut rxb, &tl);
                    assert_eq!(pa, pb, "push_tl rc {what}");
                    if pa != 0 {
                        n_full += 1;
                    }
                }
                5 | 6 => {
                    // push_flit: generator flit, maybe corrupted
                    let mut fa = [0u8; 256];
                    unsafe { c::FlitStreamTxBuildFlit(&mut *txg, fa.as_mut_ptr()) };
                    corrupt(&mut r, &mut fa);
                    let mut fb = fa;
                    let (mut xa, mut xb) = (-5, -5);
                    let (mut ka, mut kb) = (-5, -5);
                    let with_out = r.chance(3, 4);
                    let pa = unsafe {
                        c::FlitStreamRxPushFlit(
                            &mut *rxa,
                            fa.as_mut_ptr(),
                            if with_out { &mut xa } else { std::ptr::null_mut() },
                            if with_out { &mut ka } else { std::ptr::null_mut() },
                        )
                    };
                    let pb = rs::flit_stream_rx_push_flit(
                        &mut rxb,
                        &mut fb,
                        if with_out { Some(&mut xb) } else { None },
                        if with_out { Some(&mut kb) } else { None },
                    );
                    assert_eq!((pa, xa, ka), (pb, xb, kb), "push_flit {what}");
                    assert_eq!(fa[..], fb[..], "push_flit flit-after {what}");
                    if pa == 0 {
                        n_flit_ok += 1;
                    } else {
                        n_flit_bad += 1;
                    }
                }
                _ => {
                    // pop until not-a-TLP (bounded), comparing every step
                    for k in 0..40 {
                        let mut oa = [0x77u8; 4400];
                        let mut ob = [0x77u8; 4400];
                        let (mut la, mut lb) = (-5, -5);
                        let with_out = r.chance(9, 10);
                        let pa = unsafe {
                            c::FlitStreamRxPop(
                                &mut *rxa,
                                if with_out { oa.as_mut_ptr() } else { std::ptr::null_mut() },
                                if with_out { &mut la } else { std::ptr::null_mut() },
                            )
                        };
                        let pb = rs::flit_stream_rx_pop(
                            &mut rxb,
                            if with_out { Some(&mut ob[..]) } else { None },
                            if with_out { Some(&mut lb) } else { None },
                        );
                        assert_eq!((pa, la), (pb, lb), "pop {what} step {k}");
                        assert_eq!(oa[..], ob[..], "pop bytes {what} step {k}");
                        assert_rx_same(&rxa, &rxb, &format!("{what} pop {k}"));
                        match pa {
                            0 => n_tlp += 1,
                            1 => {
                                n_wait += 1;
                                break;
                            }
                            _ => {
                                n_desync += 1;
                                break;
                            }
                        }
                    }
                }
            }
            assert_rx_same(&rxa, &rxb, &what);
        }
    }
    println!(
        "diff_flit_stream rx: {n_tlp} TLPs popped, {n_wait} waits, {n_desync} desyncs, {n_full} push_tl overflows, {n_flit_ok} flits ok, {n_flit_bad} dropped"
    );
    assert!(n_tlp > 3000 && n_wait > 1000 && n_desync > 100 && n_full > 20 && n_flit_ok > 1000 && n_flit_bad > 500);
}
