// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bit-exact slot layouts (CXL 4.0 Figures 4-8 .. 4-36, 4-46 .. 4-68): structural gates on the generated table and known-answer tests whose expected bytes were worked
//! out by hand from the figures (NOT computed from the table), so that a wrong table entry fails.
#![allow(clippy::needless_range_loop)]

use cxl::flit68::{Flit, Slot, h_format, g_format};
use cxl::flit256::{format, format_hs};
use cxl::flex::Dir;
use cxl::msg::{F, Kind, Msg, Pack, bits, layout};
use cxl::slots::{self, FORMATS, Fmt, Seg};

/// The figures of the specification that carry slot layouts (CXL 4.0 clause 4.2.3 and 4.3.3 figure list).
const FIGS_68: [&str; 29] = [
    "fig4-8", "fig4-9", "fig4-10", "fig4-11", "fig4-12", "fig4-13", "fig4-14", "fig4-15", "fig4-16", "fig4-17", "fig4-18", "fig4-19", "fig4-20", "fig4-21", "fig4-22", "fig4-23", "fig4-24", "fig4-25", "fig4-26",
    "fig4-27", "fig4-28", "fig4-29", "fig4-30", "fig4-31", "fig4-32", "fig4-33", "fig4-34", "fig4-35", "fig4-36",
];
const FIGS_256: [&str; 12] = ["fig4-46", "fig4-48", "fig4-50", "fig4-52", "fig4-54", "fig4-56", "fig4-58", "fig4-60", "fig4-62", "fig4-64", "fig4-66", "fig4-68"];

#[test]
fn figure_manifest_is_complete() {
    for (ver, figs) in [(68u16, &FIGS_68[..]), (256, &FIGS_256[..])] {
        let have: Vec<&str> = FORMATS.iter().filter(|f| f.ver == ver).map(|f| f.fig).collect();
        for fg in figs {
            assert!(have.contains(fg), "{ver}: no format for {fg}");
        }
        assert_eq!(have.len(), figs.len(), "{ver}: formats without a figure");
    }
}

/// Every format of the link layer tables has a layout and the message kinds agree.
#[test]
fn kinds_agree_with_the_format_tables() {
    for dn in [true, false] {
        let d = if dn { Dir::Dn } else { Dir::Up };
        for n in 0..=15u8 {
            if let Some(k) = h_format(d, n) {
                assert_eq!(slots::fmt68(dn, true, n).expect("H layout").kinds, k, "68 H{n} dn={dn}");
            } else {
                assert!(slots::fmt68(dn, true, n).is_none_or(|f| f.kinds.is_empty()), "68 H{n} dn={dn} has a layout but no format");
            }
            if let Some(k) = g_format(d, n) {
                assert_eq!(slots::fmt68(dn, false, n).expect("G layout").kinds, k, "68 G{n} dn={dn}");
            }
        }
    }
    for n in 0..=15u8 {
        for d in [Dir::Dn, Dir::Up] {
            if let Some(g) = format(d, n, false) {
                let f = slots::fmt256(n).expect("256 layout");
                assert_eq!(f.kinds, g, "256 G{n}");
                let h = format(d, n, true).expect("H");
                assert_eq!(&f.kinds[..h.len()], h, "256 H{n} is a prefix of G{n}");
                if let Some(hs) = format_hs(d, n) {
                    assert_eq!(&f.kinds[..hs.len()], hs, "256 HS{n} is a prefix of G{n}");
                }
            }
        }
    }
}

/// No two pieces share a bit, nothing leaves the slot, the flit header (68B H slot) and the SlotFmt (256B) are untouched.
#[test]
fn pieces_never_overlap_and_stay_inside() {
    for f in FORMATS {
        let mut used = [false; 128];
        let low = if f.ver == 68 && f.hdr { 32 } else if f.ver == 256 { 4 } else { 0 };
        for s in f.segs {
            for b in s.bit as usize..(s.bit + s.w) as usize {
                assert!(b < 128, "{} {}: bit {b} outside the slot", f.fig, f.title);
                assert!(b >= low, "{} {}: bit {b} inside the header / SlotFmt", f.fig, f.title);
                assert!(!used[b], "{} {}: bit {b} used twice", f.fig, f.title);
                used[b] = true;
            }
        }
        for (name, a, b) in f.raw {
            for by in *a..=*b {
                for bit in 0..8 {
                    let p = by as usize * 8 + bit;
                    assert!(!used[p], "{} raw {name} overlaps a message", f.fig);
                    used[p] = true;
                }
            }
        }
    }
}

/// The pieces of every field cover exactly the bits msg::layout gives it, once, and every layout field is placed.
#[test]
fn every_field_is_carried_exactly_once() {
    for f in FORMATS {
        let pack = if f.ver == 68 { Pack::F68 } else { Pack::F256 };
        for (i, k) in f.kinds.iter().enumerate() {
            for (fld, w) in layout(*k, pack) {
                let mut cover = vec![0u8; *w as usize];
                for s in f.segs.iter().filter(|s| s.msg as usize == i && s.field == *fld) {
                    for b in s.flo as usize..(s.flo + s.w) as usize {
                        assert!(b < *w as usize, "{} {:?} {:?}: piece beyond the field width {w}", f.fig, k, fld);
                        cover[b] += 1;
                    }
                }
                assert!(cover.iter().all(|c| *c == 1), "{} msg {i} {:?} {:?}: coverage {:?} (width {w})", f.fig, k, fld, cover);
            }
            for s in f.segs.iter().filter(|s| s.msg as usize == i) {
                assert!(layout(*k, pack).iter().any(|(x, _)| *x == s.field), "{} {:?}: field {:?} is not a field of the message", f.fig, k, s.field);
            }
        }
    }
}

/// The messages of an H slot fit its 14-byte (256B: 112 bit) or 12-byte (HS) room, 68B H slots the 12 bytes after the header.
#[test]
fn h_and_hs_subsets_fit() {
    for n in 0..=15u8 {
        for d in [Dir::Dn, Dir::Up] {
            let Some(f) = slots::fmt256(n) else { continue };
            if format(d, n, false).is_none() {
                continue;
            }
            let top = |cnt: usize| f.segs.iter().filter(|s| (s.msg as usize) < cnt).map(|s| (s.bit + s.w) as usize).max().unwrap_or(0);
            assert!(top(format(d, n, true).unwrap().len()) <= 112, "256 H{n} exceeds 112 bits");
            if let Some(hs) = format_hs(d, n) {
                assert!(top(hs.len()) <= 96, "256 HS{n} exceeds 96 bits");
            }
        }
    }
}

fn m68(kind: Kind) -> Msg {
    Msg::new(kind)
}

fn roundtrip(f: &Fmt, pack: Pack, msgs: &[Option<Msg>], expect: &[u8; 16]) {
    let mut sl = [0u8; 16];
    slots::pack(f, pack, msgs, &mut sl);
    if f.ver == 256 {
        // the SlotFmt nibble of the figures is the format number; the flit encoder writes it, not the slot packer
        assert_eq!(expect[0] & 15, f.n, "{}: SlotFmt in the expected bytes", f.title);
        sl[0] |= f.n;
    }
    assert_eq!(&sl, expect, "{}: packed bytes\n got {:02X?}\nwant {:02X?}", f.title, sl, expect);
    let back = slots::unpack(f, pack, &sl);
    assert_eq!(back, msgs, "{}: unpacked messages", f.title);
}

fn m2s_req() -> Msg {
    let mut m = m68(Kind::M2sReq);
    m.snp = 0b101;
    m.op = 0b1001;
    m.mv = 0b10;
    m.mf = 0b01;
    m.id = 0xABCD;
    m.addr = 0x5A5A_C3C3_1234u64 << 5;
    m.ld_id = 0b1010;
    m.tc = 0b11;
    m
}

#[test]
fn kat_68_h5_m2s_req() {
    // Figure 4-13: byte 4 SnpType[7:5] MemOp[4:1] Val[0]; byte 5 Tag[3:0] MetaValue MetaField; byte 6 Tag[11:4]; byte 7 Addr[3:0] Tag[15:12]; bytes 8..12 Addr; byte 13 LD-ID[2:0] TC Addr[46:44]; byte 14 LI3
    let f = slots::fmt68(true, true, 5).unwrap();
    let want = [0, 0, 0, 0, 0xB3, 0xD9, 0xBC, 0x4A, 0x23, 0x31, 0x3C, 0xAC, 0xA5, 0x5D, 0x01, 0x00];
    roundtrip(f, Pack::F68, &[Some(m2s_req())], &want);
}

#[test]
fn kat_68_h3_up_drs_ndr() {
    // Figure 4-25: DRS bytes 4..7 (MetaValue MetaField MemOp Val / Tag / Tag / RV DevLoad LD-ID Poi), NDR bytes 9..12
    let mut drs = m68(Kind::S2mDrs);
    drs.mv = 2;
    drs.mf = 1;
    drs.op = 0b101;
    drs.id = 0x1234;
    drs.poison = true;
    drs.ld_id = 0b1001;
    drs.dev_load = 3;
    let mut ndr = m68(Kind::S2mNdr);
    ndr.mv = 1;
    ndr.mf = 2;
    ndr.op = 0b010;
    ndr.id = 0xBEEF;
    ndr.ld_id = 0b0110;
    ndr.dev_load = 1;
    let want = [0, 0, 0, 0, 0x9B, 0x34, 0x12, 0x73, 0, 0x65, 0xEF, 0xBE, 0x16, 0, 0, 0];
    roundtrip(slots::fmt68(false, true, 3).unwrap(), Pack::F68, &[Some(drs), Some(ndr)], &want);
}

#[test]
fn kat_68_h0_up_split_ndr() {
    // Figure 4-22: the D2H Rsp and the S2M NDR share bytes bit by bit (UQID[0] in byte 6, MetaValue split over bytes 11 / 12, Tag15 and DevLoad in byte 14)
    let mut dh = m68(Kind::D2hDh);
    dh.id = 0xABC;
    dh.poison = true;
    dh.ch = true;
    let mut r1 = m68(Kind::D2hRsp);
    r1.op = 0b10110;
    r1.id = 0x5A5;
    let mut r2 = m68(Kind::D2hRsp);
    r2.op = 0b01101;
    r2.id = 0xC3C;
    let mut ndr = m68(Kind::S2mNdr);
    ndr.mv = 2;
    ndr.mf = 1;
    ndr.op = 0b110;
    ndr.id = 0xFACE;
    ndr.ld_id = 0b1011;
    ndr.dev_load = 2;
    let want = [0, 0, 0, 0, 0x79, 0xB5, 0xDA, 0xD2, 0x62, 0xE3, 0x61, 0x3A, 0x9D, 0xF5, 0x57, 0x00];
    roundtrip(slots::fmt68(false, true, 0).unwrap(), Pack::F68, &[Some(dh), Some(r1), Some(r2), Some(ndr)], &want);
}

#[test]
fn kat_68_h2_up_four_data_headers() {
    // Figure 4-24: four D2H data headers interleaved over bytes 4..12, then a D2H Rsp (Opcode[2:0] Val in byte 12)
    let mk = |id: u16, p: bool, bg: bool, ch: bool| {
        let mut m = m68(Kind::D2hDh);
        m.id = id;
        m.poison = p;
        m.bogus = bg;
        m.ch = ch;
        m
    };
    let mut rsp = m68(Kind::D2hRsp);
    rsp.op = 0b10101;
    rsp.id = 0x3A5;
    let msgs = [Some(mk(0x123, true, false, true)), Some(mk(0x456, false, true, false)), Some(mk(0x789, true, true, true)), Some(mk(0xABC, false, false, true)), Some(rsp)];
    let f = slots::fmt68(false, true, 2).unwrap();
    // worked by hand from the figure: DH0 b4 = Id[6:0]<<1|Val, b5 = Poi Bg Ch Id[11:7]; DH1 b6 = Id[5:0]<<2|Val<<1, b7 = Bg Ch Id[11:6], b8.0 = Poi;
    // DH2 b8 = Id[4:0]<<3|Val<<2, b9 = Ch Id[11:5], b10.1 = Poi, b10.0 = Bg; DH3 b10 = Id[3:0]<<4|Val<<3, b11 = Id[11:4], b12.2 Poi, b12.1 Bg, b12.0 Ch; Rsp b12 = Op[2:0]<<5|Val<<4, b13 = Id[5:0]<<2|Op[4:3], b14 = Id[11:6]
    let mut want = [0u8; 16];
    want[4] = ((0x123u16 & 0x7F) << 1 | 1) as u8;
    want[5] = 0x80 | 0x20 | (0x123u16 >> 7) as u8;
    want[6] = ((0x456u16 & 0x3F) << 2 | 2) as u8;
    want[7] = 0x80 | (0x456u16 >> 6) as u8;
    want[8] = ((0x789u16 & 0x1F) << 3 | 4) as u8;
    want[9] = 0x80 | (0x789u16 >> 5) as u8;
    want[10] = 0x02 | 0x01; // DH2 Poi, Bg
    want[10] |= ((0xABCu16 & 0xF) << 4 | 8) as u8;
    want[11] = (0xABCu16 >> 4) as u8;
    want[12] = 0x01 | (0b101 << 5) | 0x10; // DH3 Ch; Rsp Op[2:0] and Val
    want[13] = ((0x3A5u16 & 0x3F) << 2 | 0b10) as u8;
    want[14] = (0x3A5u16 >> 6) as u8;
    roundtrip(f, Pack::F68, &msgs, &want);
}

#[test]
fn kat_256_g0_h2d_req_rsp() {
    // Figure 4-46: Opcode[2:0] Val in byte 0 above the SlotFmt, Addr[51:6] over bytes 1..6, UQID split over bytes 6 / 7 / 8, the Rsp from byte 9
    let mut req = m68(Kind::H2dReq);
    req.op = 0b101;
    req.addr = 0x2468_ACE0_1357u64 << 6;
    req.id = 0xA5C;
    req.cache_id = 0b1010;
    let mut rsp = m68(Kind::H2dRsp);
    rsp.op = 0b1101;
    rsp.rsp_data = 0x9A3;
    rsp.rsp_pre = 0b10;
    rsp.id = 0x6F1;
    rsp.cache_id = 0b0110;
    let want = [0xB0, 0x57, 0x13, 0xE0, 0xAC, 0x68, 0x24, 0x97, 0x2A, 0xB0, 0x47, 0xD3, 0x78, 0x33, 0, 0];
    roundtrip(slots::fmt256(0).unwrap(), Pack::F256, &[Some(req), Some(rsp)], &want);
}

#[test]
fn kat_256_g15_s2m_drs() {
    // Figure 4-68: three DRS of 5 bytes; LD-ID[0] DevLoad Poi Tag[15:12] in byte 3, TRP LD-ID[3:1] in byte 4 (the S2M Tag is 16 bits)
    let mk = |op: u8, mv: u8, mf: u8, id: u16, p: bool, t: bool, ld: u8, dl: u8| {
        let mut m = m68(Kind::S2mDrs);
        m.op = op;
        m.mv = mv;
        m.mf = mf;
        m.id = id;
        m.poison = p;
        m.trp = t;
        m.ld_id = ld;
        m.dev_load = dl;
        m
    };
    let want = [0xDF, 0xCB, 0xAB, 0xD9, 0x02, 0x30, 0x74, 0x35, 0x21, 0x0F, 0, 0, 0, 0, 0, 0];
    roundtrip(slots::fmt256(15).unwrap(), Pack::F256, &[Some(mk(0b110, 2, 3, 0x9ABC, true, false, 0b0101, 2)), Some(mk(0b001, 1, 0, 0x1357, false, true, 0b1110, 1)), None], &want);
}

#[test]
fn kat_256_g12_h2d_data_headers() {
    // Figure 4-62: alternating 3-byte layouts (Val in bits 4 / 0, CacheID split in the second)
    let mk = |id: u16, goe: bool, p: bool, c: u8| {
        let mut m = m68(Kind::H2dDh);
        m.id = id;
        m.goe = goe;
        m.poison = p;
        m.cache_id = c;
        m
    };
    let want = [0x9C, 0x4B, 0x4D, 0, 0x8F, 0x27, 0x03, 0xD0, 0x03, 0x7F, 0, 0x65, 0x0B, 0x05, 0, 0];
    roundtrip(
        slots::fmt256(12).unwrap(),
        Pack::F256,
        &[Some(mk(0xA5C, true, false, 0b1001)), Some(mk(0x3C7, false, true, 0b0110)), Some(mk(0x81E, true, true, 0b1111)), Some(mk(0x5B2, false, false, 0b1010))],
        &want,
    );
}

#[test]
fn kat_256_g6_bisnp_ndr() {
    // Figure 4-58: BISnp Addr[51:6] split 7 / 32 / 7 bits around BITag[11] and an RV bit, NDR from byte 11
    let mut bi = m68(Kind::S2mBisnp);
    bi.op = 0b0101;
    bi.bi_id = 0x9A3;
    bi.bi_tag = 0x6C5;
    bi.addr = 0x1357_9BDF_2468u64 << 6;
    let mut ndr = m68(Kind::S2mNdr);
    ndr.mv = 3;
    ndr.mf = 2;
    ndr.op = 0b011;
    ndr.id = 0x4D2F;
    ndr.ld_id = 0b1100;
    ndr.dev_load = 2;
    let want = [0xB6, 0x46, 0xB3, 0xD8, 0xD0, 0x48, 0xBE, 0x37, 0xAF, 0x26, 0, 0xE7, 0x2F, 0x4D, 0x2C, 0];
    roundtrip(slots::fmt256(6).unwrap(), Pack::F256, &[Some(bi), Some(ndr)], &want);
}

#[test]
fn kat_68_h6_mac_and_g0_data() {
    // Figure 4-14: MAC[7:0] in byte 4 ... MAC[95:88] in byte 15; Figure 4-15: the whole slot is data
    let f = slots::fmt68(true, true, 6).unwrap();
    assert_eq!(f.raw, &[("MAC", 4, 15)]);
    let mac: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let flit = Flit::Protocol { hdr: Default::default(), slots: [Slot::Mac(mac), Slot::Data([0xAA; 16]), Slot::Data([0xBB; 16]), Slot::Data([0xCC; 16])] };
    let img = flit.encode(Dir::Dn);
    assert_eq!(&img[4..16], &mac);
    assert_eq!(&img[16..32], &[0xAA; 16]);
    assert_eq!(slots::fmt68(true, false, 0).unwrap().raw, &[("DATA", 0, 15)]);
}

/// The known-answer tests fail when the table is wrong: move one piece by one bit and the M2S Req KAT must break.
#[test]
fn kat_detects_a_moved_piece() {
    let orig = slots::fmt68(true, true, 5).unwrap();
    let mut segs: Vec<Seg> = orig.segs.to_vec();
    let i = segs.iter().position(|s| s.field == F::Tc).unwrap();
    segs[i].bit -= 1; // TC one bit lower: collides with the Addr piece
    let mut f = *orig;
    f.segs = Box::leak(segs.into_boxed_slice());
    let mut sl = [0u8; 16];
    slots::pack(&f, Pack::F68, &[Some(m2s_req())], &mut sl);
    let want = [0, 0, 0, 0, 0xB3, 0xD9, 0xBC, 0x4A, 0x23, 0x31, 0x3C, 0xAC, 0xA5, 0x5D, 0x01, 0x00];
    assert_ne!(sl, want);
}

/// Every message kind of every format survives pack / unpack with all its fields at the all-ones value (checks that no piece is lost or shared).
#[test]
fn all_ones_roundtrip_every_format() {
    for f in FORMATS {
        if f.kinds.is_empty() {
            continue;
        }
        let pack = if f.ver == 68 { Pack::F68 } else { Pack::F256 };
        let msgs: Vec<Option<Msg>> = f
            .kinds
            .iter()
            .map(|k| {
                let mut m = Msg::new(*k);
                for (fld, w) in layout(*k, pack) {
                    let v = if *w >= 64 { u64::MAX } else { (1u64 << w) - 1 };
                    m.set_field(*fld, pack, v);
                }
                Some(m)
            })
            .collect();
        let mut sl = [0u8; 16];
        slots::pack(f, pack, &msgs, &mut sl);
        let back = slots::unpack(f, pack, &sl);
        assert_eq!(back, msgs, "{} {}", f.fig, f.title);
        // and with a single valid message at each position the others stay None
        for i in 0..msgs.len() {
            let mut one = vec![None; msgs.len()];
            one[i] = msgs[i];
            let mut s1 = [0u8; 16];
            slots::pack(f, pack, &one, &mut s1);
            assert_eq!(slots::unpack(f, pack, &s1), one, "{} msg {i} alone", f.fig);
            let _ = bits(f.kinds[i], pack);
        }
    }
}

#[test]
fn kat_256_h8_llctrl() {
    // Figure 4-76 / Table 4-20: byte 0 = LLCTRL[7:4] SlotFmt[3:0] (8), byte 1 = RSVD[7:4] SubType[3:0], bytes 2..13 = Payload[95:0]; IDE.MAC = LLCTRL 0010b, SubType 0011b
    use cxl::flit256 as f2;
    let mac: u128 = 0x0102_0304_0506_0708_090A_0B0C;
    let mut slots: Vec<f2::Slot> = (0..15).map(|_| f2::Slot::Msgs(2, vec![])).collect();
    slots[0] = f2::Slot::LlCtrl(0b0010, 0b0011, mac);
    let fl = f2::Flit { hdr: f2::Hdr::new(f2::FlitType::CacheMem), slots, crd: 1 };
    let b = fl.encode(Dir::Up, false);
    // slot 0 starts at flit byte 2
    assert_eq!(b[2], 0x28);
    assert_eq!(b[3], 0x03);
    assert_eq!(&b[4..16], &[0x0C, 0x0B, 0x0A, 0x09, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01]);
    let (back, _) = f2::Flit::decode(&b, Dir::Up, false, 0);
    assert_eq!(back.slots[0], f2::Slot::LlCtrl(0b0010, 0b0011, mac));
    // the HS8 form (slot 8 of a Latency-Optimized flit) has 80 payload bits
    let mut s2: Vec<f2::Slot> = (0..15).map(|_| f2::Slot::Msgs(2, vec![])).collect();
    s2[8] = f2::Slot::LlCtrl(0b0011, 0, mac);
    let b2 = f2::Flit { hdr: f2::Hdr::new(f2::FlitType::CacheMem), slots: s2, crd: 1 }.encode(Dir::Up, true);
    let (back2, _) = f2::Flit::decode(&b2, Dir::Up, true, 0);
    assert_eq!(back2.slots[8], f2::Slot::LlCtrl(0b0011, 0, mac & ((1u128 << 80) - 1)));
}
