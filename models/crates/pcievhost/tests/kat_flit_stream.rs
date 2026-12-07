// SPDX-License-Identifier: GPL-3.0-or-later
//! G1 port of `test/kat/test_flit_stream.c`: Phase P3 (TX flit assembler) and P4 (RX deframer) KATs. Expected values are
//! derived by hand from the PCIe 6.0 tables (Table 2-5 Header Base sizes, OHC[4:0], TS[2:0], Table 2-4 Length encoding).
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rep;
use pcievhost::flit::{FLIT_SIZE, FLIT_TL_BYTES};
use pcievhost::flit_stream::*;

/// Build the first DW of a flit-mode Header Base (Figure 2-6, p.122).
fn hdr_dw0(p: &mut [u8], ty: u8, tc: u8, ohc: u8, ts: u8, attr: u8, len10: i32) {
    p[0] = ty;
    p[1] = ((tc & 7) << 5) | (ohc & 0x1F);
    p[2] = ((ts & 7) << 5) | ((attr & 7) << 2) | ((len10 >> 8) & 3) as u8;
    p[3] = (len10 & 0xFF) as u8;
}

fn test_type_table(r: &mut Rep) {
    // (type, hdr_dw, payload, Table 2-5 row)
    let v: &[(u8, i32, i32, &str)] = &[
        (0, 1, 0, "row 0   NOP,      HdrBase 1DW, Data Payload n (p.123)"),
        (3, 3, 0, "row 3   MRd 32b,  HdrBase 3DW, n              (p.123)"),
        (10, 3, 0, "row 10  Cpl,      HdrBase 3DW, n              (p.124)"),
        (32, 4, 0, "row 32  MRd 64b,  HdrBase 4DW, n              (p.124)"),
        (48, 4, 0, "row 48  Msg->RC,  HdrBase 4DW, n              (p.125)"),
        (64, 3, 1, "row 64  MWr 32b,  HdrBase 3DW, Length         (p.125)"),
        (66, 3, 1, "row 66  IOWr,     HdrBase 3DW, Length         (p.126)"),
        (74, 3, 1, "row 74  CplD,     HdrBase 3DW, Length         (p.126)"),
        (91, 3, 1, "row 91  DMWr 32b, HdrBase 3DW, Length         (p.127)"),
        (96, 4, 1, "row 96  MWr 64b,  HdrBase 4DW, Length         (p.127)"),
        (112, 4, 1, "row 112 MsgD->RC, HdrBase 4DW, Length         (p.127)"),
        (123, 4, 1, "row 123 DMWr 64b, HdrBase 4DW, Length         (p.128)"),
        (141, 1, 0, "row 141 FlitModePrefix, 1DW, n                (p.128)"),
        (142, 1, 0, "row 142 VendPrefixL0,   1DW, n                (p.129)"),
        (143, 1, 0, "row 143 VendPrefixL1,   1DW, n                (p.129)"),
        (22, 7, 1, "row 22-23 Reserved NPR,  HdrBase 7DW, Length  (p.124)"),
        (156, 7, 0, "row 156-159 Reserved PR, HdrBase 7DW, n       (p.129)"),
        (255, 7, 1, "row 248-255 Reserved PR, HdrBase 7DW, Length  (p.130)"),
    ];
    let mut ok = true;

    for &(ty, hdr_dw, payload, why) in v {
        if flit6_type_hdr_dw(ty) != hdr_dw || flit6_type_has_payload(ty) != payload {
            println!(
                "       type {:3}: got hdr={} pay={}, want hdr={} pay={}  [{}]",
                ty,
                flit6_type_hdr_dw(ty),
                flit6_type_has_payload(ty),
                hdr_dw,
                payload,
                why
            );
            ok = false;
        }
    }

    // p.122: every Type must decode to a legal Header Base size (Table 2-5 uses 1 and 3..7).
    for i in 0..256usize {
        let h = flit6_type_hdr_dw(i as u8);
        if h != 1 && !(3..=7).contains(&h) {
            println!("       type {} bad hdr {}", i, h);
            ok = false;
        }
    }

    r.report("Table 2-5 Type[7:0] -> Header Base size / Data Payload", ok);
}

fn test_ohc_ts(r: &mut Rep) {
    let mut ok = true;

    ok &= flit6_ohc_dw(0x00) == 0; // "0 0000b = No OHC present"
    ok &= flit6_ohc_dw(0x01) == 1; // OHC-A is 1DW
    ok &= flit6_ohc_dw(0x02) == 1; // OHC-B 1DW
    ok &= flit6_ohc_dw(0x04) == 1; // OHC-C 1DW
    ok &= flit6_ohc_dw(0x08) == 1; // OHC-E1 1DW
    ok &= flit6_ohc_dw(0x10) == 2; // OHC-E2 2DW
    ok &= flit6_ohc_dw(0x18) == 4; // OHC-E4 4DW
    ok &= flit6_ohc_dw(0x07) == 3; // A + B + C
    ok &= flit6_ohc_dw(0x1F) == 7; // 1+1+1+4, the maximum (p.122 "zero to 7 DW")
    for i in 0..32u8 {
        if flit6_ohc_dw(i) < 0 || flit6_ohc_dw(i) > 7 {
            ok = false;
        }
    }
    r.report("OHC[4:0] -> DW (p.131 + Figures 2-7..2-13, 2-78..2-80)", ok);

    ok = true;
    ok &= flit6_trailer_dw(0) == 0; // "000b - No Trailer"
    ok &= flit6_trailer_dw(1) == 1; // "001b - 1DW Trailer containing ECRC"
    ok &= flit6_trailer_dw(2) == 1; // "010b - 1DW Trailer - Content Reserved"
    ok &= flit6_trailer_dw(3) == 2; // "011b - 2DW Trailer"
    ok &= flit6_trailer_dw(4) == 2; // "100b - 2DW Trailer"
    ok &= flit6_trailer_dw(5) == 3; // "101b - 3DW Trailer with IDE MAC"
    ok &= flit6_trailer_dw(6) == 4; // "110b - 4DW Trailer with IDE MAC and PCRC"
    ok &= flit6_trailer_dw(7) == 5; // "111b - 5DW Trailer - Content Reserved"
    r.report("TS[2:0] -> Trailer DW (pp.130-131)", ok);
}

/// `(rc == 0) ? len : -rc` of the C `check_int` calls.
fn len_or_rc(p: &[u8], avail: i32) -> (i32, i32) {
    let mut len = 0;
    let rc = flit6_tlp_len_dw(p, avail, Some(&mut len));
    (rc, len)
}

fn test_tlp_len(r: &mut Rep) {
    let mut p = [0u8; 64];
    let pick = |t: (i32, i32)| if t.0 == 0 { t.1 } else { -t.0 };

    // NOP with every Reserved field set to 1s is still 1DW (p.122).
    p.fill(0xFF);
    p[0] = 0x00;
    r.check_int("NOP TLP length (DW), Reserved fields all 1s", pick(len_or_rc(&p, 16)) as i64, 1);

    // MRd 32b: 3 + 0 + 0 + 0 = 3 DW.
    p.fill(0);
    hdr_dw0(&mut p, 3, 0, 0x00, 0, 0, 0);
    r.check_int("MRd(type 3), OHC=0, TS=0  ->  3 DW", pick(len_or_rc(&p, 16)) as i64, 3);

    // + OHC-A: 3 + 1 = 4 DW.
    hdr_dw0(&mut p, 3, 0, 0x01, 0, 0, 0);
    r.check_int("MRd + OHC-A            ->  3+1 = 4 DW", pick(len_or_rc(&p, 16)) as i64, 4);

    // TS=111b (5DW trailer): 3 + 5 = 8 DW.
    hdr_dw0(&mut p, 3, 0, 0x00, 7, 0, 0);
    r.check_int("MRd + TS=111b (5DW)    ->  3+5 = 8 DW", pick(len_or_rc(&p, 16)) as i64, 8);

    // MWr32 Length=1: 3 + 1 = 4 DW.
    hdr_dw0(&mut p, 64, 0, 0x00, 0, 0, 1);
    r.check_int("MWr32(type 64), Len=1  ->  3+1 = 4 DW", pick(len_or_rc(&p, 16)) as i64, 4);

    // MWr32 Length=16: 3 + 16 = 19 DW.
    hdr_dw0(&mut p, 64, 0, 0x00, 0, 0, 16);
    r.check_int("MWr32, Len=16          ->  3+16 = 19 DW", pick(len_or_rc(&p, 16)) as i64, 19);

    // Table 2-4: Length 0 = 1024 DW; CplD: 3 + 1024 = 1027 DW.
    hdr_dw0(&mut p, 74, 0, 0x00, 0, 0, 0);
    r.check_int("CplD(type 74), Len=0 => 1024DW -> 1027 DW", pick(len_or_rc(&p, 16)) as i64, 1027);

    // Maximal legal TLP: 7 + 7 + 1024 + 5 = 1043 DW.
    hdr_dw0(&mut p, 22, 0, 0x1F, 7, 0, 0);
    r.check_int("max TLP: 7+7+1024+5    -> 1043 DW", pick(len_or_rc(&p, 16)) as i64, 1043);

    // MWr64 + full OHC + Len=4: 4 + 7 + 4 = 15 DW.
    hdr_dw0(&mut p, 96, 0, 0x1F, 0, 0, 4);
    r.check_int("MWr64 + OHC 1 1111b + Len=4 -> 4+7+4 = 15 DW", pick(len_or_rc(&p, 16)) as i64, 15);

    // Leading 1DW Local prefix then MRd: 1 + 3 = 4 DW.
    p.fill(0);
    hdr_dw0(&mut p[0..], 142, 0, 0x00, 0, 0, 0);
    hdr_dw0(&mut p[4..], 3, 0, 0x00, 0, 0, 0);
    r.check_int("VendPrefixL0 + MRd     ->  1+3 = 4 DW", pick(len_or_rc(&p, 16)) as i64, 4);

    // Two prefixes then MWr32 Len=2: 1 + 1 + 3 + 2 = 7 DW.
    hdr_dw0(&mut p[0..], 141, 0, 0x00, 0, 0, 0);
    hdr_dw0(&mut p[4..], 142, 0, 0x00, 0, 0, 0);
    hdr_dw0(&mut p[8..], 64, 0, 0x00, 0, 0, 2);
    r.check_int("2 prefixes + MWr32 Len=2 -> 1+1+3+2 = 7 DW", pick(len_or_rc(&p, 16)) as i64, 7);

    // Partial DW: need more -> rc 1.
    hdr_dw0(&mut p, 64, 0, 0x00, 0, 0, 4);
    let (rc, _) = len_or_rc(&p, 3);
    r.check_int("3 bytes available -> 'need more' rc", rc as i64, 1);

    // Unbounded prefix run must be reported as desync.
    for i in 0..16 {
        hdr_dw0(&mut p[i * 4..], 142, 0, 0, 0, 0, 0);
    }
    let (rc, _) = len_or_rc(&p, 64);
    r.check_int("unbounded 1DW prefix run -> malformed rc", rc as i64, 2);
}

fn is_nop_dw(p: &[u8]) -> bool {
    p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] == 0
}

fn test_tx_nop_fill(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut tl = [0u8; FLIT_TL_BYTES];
    let mut ok = true;

    flit_stream_tx_init(&mut tx);
    let n = flit_stream_tx_build_tl(&mut tx, &mut tl, None);

    // p.357: an idle flit is all NOP TLPs, and all 236 bytes are written.
    for dw in 0..FLIT_TL_DW {
        if !is_nop_dw(&tl[dw * 4..]) {
            ok = false;
        }
    }
    if n != 0 {
        ok = false;
    }
    r.check_int("idle flit: TL region is 59 DW", FLIT_TL_DW as i64, 59);
    r.report("idle flit is 59 NOP TLPs, 0 non-NOP TLPs (p.357)", ok);
}

fn test_tx_back_to_back(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut tl = [0u8; FLIT_TL_BYTES];
    let mut a = [0u8; 12];
    let mut b = [0u8; 16];
    let mut ok = true;
    let mut starts = 0;

    // TLP A: MRd (3DW = 12 bytes) with a recognisable body.
    hdr_dw0(&mut a, 3, 0, 0x00, 0, 0, 0);
    a[4..12].copy_from_slice(&[0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8]);

    // TLP B: MWr32 Len=1 (4DW = 16 bytes).
    hdr_dw0(&mut b, 64, 0, 0x00, 0, 0, 1);
    b[12..16].copy_from_slice(&[0xB1, 0xB2, 0xB3, 0xB4]);

    flit_stream_tx_init(&mut tx);
    if flit_stream_tx_push(&mut tx, &a, 12) != 0 {
        ok = false;
    }
    if flit_stream_tx_push(&mut tx, &b, 16) != 0 {
        ok = false;
    }

    let n = flit_stream_tx_build_tl(&mut tx, &mut tl, Some(&mut starts));

    // p.358: A occupies DW0..2, B starts at DW3 with no padded 4DW boundary.
    if tl[..12] != a[..] {
        println!("       TLP A misplaced");
        ok = false;
    }
    if tl[12..28] != b[..] {
        println!("       TLP B not back-to-back at DW3");
        ok = false;
    }

    for dw in 7..FLIT_TL_DW {
        if !is_nop_dw(&tl[dw * 4..]) {
            println!("       DW {} not NOP", dw);
            ok = false;
        }
    }

    if n != 2 || starts != 2 {
        println!("       n={} starts={}", n, starts);
        ok = false;
    }

    r.report("two TLPs packed back-to-back, no intervening NOP (p.358)", ok);
}

fn test_tx_span(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut tl0 = [0u8; FLIT_TL_BYTES];
    let mut tl1 = [0u8; FLIT_TL_BYTES];
    let mut big = [0u8; 4096];
    let mut ok = true;
    const BIGDW: usize = 300; // 300 DW = 1200 bytes
    const BIGLEN: usize = BIGDW * 4;

    // MWr32 (HdrBase 3DW) with Length = 297 => 3 + 297 = 300 DW.
    hdr_dw0(&mut big, 64, 0, 0x00, 0, 0, 297);
    for i in 12..BIGLEN {
        big[i] = (i * 7 + 1) as u8;
    }

    flit_stream_tx_init(&mut tx);
    if flit_stream_tx_push(&mut tx, &big, BIGLEN as i32) != 0 {
        ok = false;
    }

    let n0 = flit_stream_tx_build_tl(&mut tx, &mut tl0, None);
    let n1 = flit_stream_tx_build_tl(&mut tx, &mut tl1, None);

    // p.357: a TLP may span flits; flit 0 carries bytes [0..235], flit 1 [236..471].
    if tl0[..] != big[..FLIT_TL_BYTES] {
        println!("       flit0 slice wrong");
        ok = false;
    }
    if tl1[..] != big[FLIT_TL_BYTES..2 * FLIT_TL_BYTES] {
        println!("       flit1 slice wrong");
        ok = false;
    }

    for dw in 0..FLIT_TL_DW {
        if is_nop_dw(&tl0[dw * 4..]) && tl0[dw * 4..dw * 4 + 4] != big[dw * 4..dw * 4 + 4] {
            ok = false;
        }
    }

    // The partial TLP counts as one TLP in each flit it touches.
    if n0 != 1 || n1 != 1 {
        println!("       n0={} n1={}", n0, n1);
        ok = false;
    }

    r.report("1200-byte TLP spans 3 flits byte-exactly, no per-flit length (p.357)", ok);
}

fn test_tx_half_cap(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut tl = [0u8; FLIT_TL_BYTES];
    let mut ok = true;

    // Nine 3DW MRd TLPs: p.357 allows no more than 8 non-NOP TLPs per flit half, so TLP 9 starts at DW32.
    flit_stream_tx_init(&mut tx);
    for i in 0..9 {
        let mut t = [0u8; 12];
        hdr_dw0(&mut t, 3, 0, 0x00, 0, 0, 0);
        t[4] = (0xC0 + i) as u8;
        if flit_stream_tx_push(&mut tx, &t, 12) != 0 {
            ok = false;
        }
    }

    flit_stream_tx_build_tl(&mut tx, &mut tl, None);

    for i in 0..8 {
        if tl[i * 12 + 4] != (0xC0 + i) as u8 {
            println!("       TLP {} not at DW {}", i, i * 3);
            ok = false;
        }
    }

    for dw in 24..32 {
        if !is_nop_dw(&tl[dw * 4..]) {
            println!("       DW {} should be NOP pad", dw);
            ok = false;
        }
    }

    // TLP 9 at DW32 (byte 128).
    if tl[32 * 4] != 3 || tl[32 * 4 + 4] != 0xC8 {
        println!("       TLP 9 not at DW32 (byte 128)");
        ok = false;
    }

    r.report("max 8 non-NOP TLPs per flit half; 9th deferred to byte 128 (p.357)", ok);
}

fn test_tx_nop_run_alignment(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut tl = [0u8; FLIT_TL_BYTES];
    let mut t3 = [0xA5u8; 12];
    let mut t5 = [0x5Au8; 20];
    let mut ok = true;

    // Bodies must be NON-ZERO: an all-zero DW inside a TLP is byte-identical to a NOP TLP.
    hdr_dw0(&mut t3, 3, 0, 0x00, 0, 0, 0); // 3DW MRd
    hdr_dw0(&mut t5, 64, 0, 0x00, 0, 0, 2); // 3+2 = 5DW

    for trial in 0..12 {
        let mut run_start: i32 = -1;

        flit_stream_tx_init(&mut tx);
        for i in 0..trial {
            if i & 1 != 0 {
                flit_stream_tx_push(&mut tx, &t5, 20);
            } else {
                flit_stream_tx_push(&mut tx, &t3, 12);
            }
        }

        flit_stream_tx_build_tl(&mut tx, &mut tl, None);

        for dw in 0..=FLIT_TL_DW {
            let nop = dw < FLIT_TL_DW && is_nop_dw(&tl[dw * 4..]);

            if nop && run_start < 0 {
                run_start = dw as i32;
            } else if !nop && run_start >= 0 {
                // The run [run_start, dw) must terminate at a 4DW boundary or at the flit boundary.
                if (dw % 4) != 0 && dw != FLIT_TL_DW {
                    println!("       trial {}: NOP run {}..{} ends unaligned", trial, run_start, dw - 1);
                    ok = false;
                }
                run_start = -1;
            }
        }
    }

    r.report("NOP runs end on a 4DW boundary or the flit boundary (p.357)", ok);
}

fn test_rx_literal(r: &mut Rep) {
    // A hand-written 236-byte TL region: DW0 NOP; DW1..3 MRd; DW4..7 MWr32 Len=1; DW8 NOP; DW9.. MWr32 Len=97 (400 bytes,
    // 200 in this flit and 200 in the next).
    let mut tl0 = [0u8; FLIT_TL_BYTES];
    let mut tl1 = [0u8; FLIT_TL_BYTES];
    let mut tlp3 = [0u8; 400];
    let mut rx = FlitRxStream::default();
    let mut out = vec![0u8; FLIT_TLP_MAX_BYTES];
    let mut len = 0;
    let mut ok = true;

    hdr_dw0(&mut tl0[4..], 3, 0, 0x00, 0, 0, 0);
    tl0[8..16].copy_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);

    hdr_dw0(&mut tl0[16..], 64, 0, 0x00, 0, 0, 1);
    tl0[20..32].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE, 0x01, 0x02, 0x03, 0x04]);

    hdr_dw0(&mut tlp3, 64, 0, 0x00, 0, 0, 97);
    for i in 12..400 {
        tlp3[i] = (0x30 + (i % 200)) as u8;
    }

    // 236 - 36 = 200 bytes of TLP #3 land in flit 0; 200 in flit 1.
    tl0[36..236].copy_from_slice(&tlp3[..200]);
    tl1[..200].copy_from_slice(&tlp3[200..]);

    flit_stream_rx_init(&mut rx);
    if flit_stream_rx_push_tl(&mut rx, &tl0) != 0 {
        ok = false;
    }

    // TLP #1: MRd, 12 bytes.
    let mut rc = flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len));
    if rc != 0 || len != 12 || out[..12] != tl0[4..16] {
        println!("       TLP#1 rc={} len={}", rc, len);
        ok = false;
    }

    // TLP #2: MWr32 Len=1, 16 bytes.
    rc = flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len));
    if rc != 0 || len != 16 || out[..16] != tl0[16..32] {
        println!("       TLP#2 rc={} len={}", rc, len);
        ok = false;
    }

    // TLP #3 is incomplete until flit 1 arrives.
    rc = flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len));
    if rc != 1 {
        println!("       TLP#3 should be incomplete, rc={}", rc);
        ok = false;
    }

    if flit_stream_rx_push_tl(&mut rx, &tl1) != 0 {
        ok = false;
    }

    rc = flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len));
    if rc != 0 || len != 400 || out[..400] != tlp3[..] {
        println!("       TLP#3 rc={} len={}", rc, len);
        ok = false;
    }

    // Only NOPs remain.
    rc = flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len));
    if rc != 1 {
        println!("       trailing NOPs not drained, rc={}", rc);
        ok = false;
    }

    // Two NOP DWs in flit 0 plus the tail of flit 1 (236-200 = 36 bytes = 9 DW).
    r.check_int("NOP DWs discarded without effect (p.122)", rx.nop_dw as i64, 2 + 9);

    r.report("RX deframes a hand-built literal TL stream byte-exactly", ok);
}

fn test_roundtrip(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut rx = FlitRxStream::default();
    let mut flit = [0u8; FLIT_SIZE];
    let mut tlps = [[0u8; 512]; 5];
    let lens: [i32; 5] = [12, 16, 512, 40, 236];
    let mut out = vec![0u8; FLIT_TLP_MAX_BYTES];
    let mut ok = true;
    let mut len = 0;
    let mut got = 0;
    let mut crc_ok = 0;
    let mut corrected = 0;

    // 5 TLPs whose declared lengths match their byte counts (a 3DW TLP is an MRd since Length 0 means 1024 DW).
    for i in 0..5 {
        let dw = lens[i] / 4;
        if dw == 3 {
            hdr_dw0(&mut tlps[i], 3, 0, 0x00, 0, 0, 0);
        } else {
            hdr_dw0(&mut tlps[i], 64, 0, 0x00, 0, 0, dw - 3);
        }
        for j in 12..lens[i] as usize {
            tlps[i][j] = (i * 31 + j) as u8;
        }
    }

    flit_stream_tx_init(&mut tx);
    flit_stream_rx_init(&mut rx);
    for i in 0..5 {
        if flit_stream_tx_push(&mut tx, &tlps[i], lens[i]) != 0 {
            ok = false;
        }
    }

    for i in 0..8 {
        flit_stream_tx_build_flit(&mut tx, &mut flit);

        if flit_stream_rx_push_flit(&mut rx, &mut flit, Some(&mut corrected), Some(&mut crc_ok)) != 0 || crc_ok == 0 {
            println!("       flit {} failed CRC/ECC", i);
            ok = false;
        }

        loop {
            let rc = flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len));
            if rc == 1 {
                break;
            }
            if rc != 0 {
                println!("       desync at flit {}", i);
                ok = false;
                break;
            }
            if got < 5 && (len != lens[got] || out[..len as usize] != tlps[got][..len as usize]) {
                println!("       TLP {} mismatch (len {} vs {})", got, len, lens[got]);
                ok = false;
            }
            got += 1;
        }
    }

    r.check_int("round-trip recovered TLP count", got as i64, 5);
    r.report("TX -> CRC/ECC -> RX round trip is byte-exact", ok);
}

fn test_roundtrip_repair(r: &mut Rep) {
    let mut tx = FlitTxStream::default();
    let mut rx = FlitRxStream::default();
    let mut flit = [0u8; FLIT_SIZE];
    let mut tlp = [0u8; 64];
    let mut out = vec![0u8; FLIT_TLP_MAX_BYTES];
    let mut ok = true;
    let mut len = 0;
    let mut corrected = 0;
    let mut crc_ok = 0;

    hdr_dw0(&mut tlp, 64, 0, 0x00, 0, 0, 13); // 3 + 13 = 16 DW = 64 bytes
    for i in 12..64 {
        tlp[i] = 0xA0 ^ i as u8;
    }

    flit_stream_tx_init(&mut tx);
    flit_stream_rx_init(&mut rx);
    flit_stream_tx_push(&mut tx, &tlp, 64);
    flit_stream_tx_build_flit(&mut tx, &mut flit);

    flit[17] ^= 0x5A; // one corrupted TLP byte

    if flit_stream_rx_push_flit(&mut rx, &mut flit, Some(&mut corrected), Some(&mut crc_ok)) != 0 {
        ok = false;
    }
    if crc_ok == 0 || corrected < 1 {
        println!("       corrected={} crc_ok={}", corrected, crc_ok);
        ok = false;
    }
    if flit_stream_rx_pop(&mut rx, Some(&mut out), Some(&mut len)) != 0 || len != 64 || out[..64] != tlp[..] {
        println!("       repaired TLP mismatch");
        ok = false;
    }

    r.report("single-byte flit error: ECC repairs, TLP stream still byte-exact", ok);
}

#[test]
fn kat_flit_stream() {
    println!("=== FLIT_PROGRAM.md P3/P4 flit TL stream KAT ===");
    let mut r = Rep::new();
    test_type_table(&mut r);
    test_ohc_ts(&mut r);
    test_tlp_len(&mut r);
    test_tx_nop_fill(&mut r);
    test_tx_back_to_back(&mut r);
    test_tx_span(&mut r);
    test_tx_half_cap(&mut r);
    test_tx_nop_run_alignment(&mut r);
    test_rx_literal(&mut r);
    test_roundtrip(&mut r);
    test_roundtrip_repair(&mut r);
    println!("{}", if r.fail { "\n*** FAILURES ***" } else { "\nAll flit stream KATs passed" });
    r.finish();
}
