// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Phase 1: Transaction Layer known-answer tests and round trips. Every KAT vector below was written out by hand from the
//! figure bit positions of PCIe 6.0 (Figures 2-6, 2-7..2-13, 2-39..2-44, 2-76, 2-77), not produced by the code under test.

use pcie_flit::ohc::*;
use pcie_flit::stream::*;
use pcie_flit::tlp::*;
use pcie_flit::typetab::*;
use pcie_flit::xlate::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn type_table_covers_all_256() {
    let mut seen = [0u32; 256];
    for row in TYPE_TABLE {
        assert!(row.lo <= row.hi);
        for t in row.lo..=row.hi {
            seen[t as usize] += 1;
        }
    }
    assert!(seen.iter().all(|&c| c == 1), "Table 2-5 rows must tile 0..=255 exactly once");
    for t in 0..=255u8 {
        let i = type_info(t);
        assert!(i.lo <= t && t <= i.hi);
        assert!((1..=7).contains(&i.hdr_dw));
    }
    assert_eq!(TYPE_TABLE.iter().filter(|r| r.defined()).map(|r| (r.hi - r.lo + 1) as usize).sum::<usize>(), 40);
}

#[test]
fn type_table_spot_checks_against_table_2_5() {
    // (type, name, fc, data, hdr)
    let k = [
        (0u8, "NOP", FcType::None, false, 1u8),
        (3, "MRd32", FcType::Np, false, 3),
        (32, "MRd64", FcType::Np, false, 4),
        (64, "MWr32", FcType::P, true, 3),
        (96, "MWr64", FcType::P, true, 4),
        (74, "CplD", FcType::Cpl, true, 3),
        (10, "Cpl", FcType::Cpl, false, 3),
        (91, "DMWr32", FcType::Np, true, 3),
        (123, "DMWr64", FcType::Np, true, 4),
        (141, "FlitModePrefix", FcType::None, false, 1),
        (6, "Reserved", FcType::Cpl, true, 4),
        (22, "Reserved", FcType::Np, true, 7),
        (255, "Reserved", FcType::P, true, 7),
        (226, "Reserved", FcType::None, false, 6),
    ];
    for (t, n, fc, d, h) in k {
        let i = type_info(t);
        assert_eq!((i.name, i.fc, i.data, i.hdr_dw), (n, fc, d, h), "type {t}");
    }
}

#[test]
fn kat_nop_and_prefix() {
    assert_eq!(FmTlp::nop().encode().unwrap(), [0, 0, 0, 0]);
    let mut t = FmTlp::mem_read(0x0100, 0x2a, 0x1000, 4, 0xf, 0xf);
    t.prefixes.push(LocalPrefix::FlitMode { dedicated: true });
    let b = t.encode().unwrap();
    assert_eq!(&b[..4], &[0x8d, 0x80, 0, 0], "Figure 2-77: Type 141, byte 1 bit 7 = dedicated");
    assert!(FmTlp::decode(&b).unwrap().0.uses_dedicated_credits());
    t.prefixes[0] = LocalPrefix::FlitMode { dedicated: false };
    assert_eq!(&t.encode().unwrap()[..4], &[0x8d, 0, 0, 0]);
}

#[test]
fn kat_mem32_read() {
    // Figure 2-40: DW0 Type=03 TC=0 OHC=0 TS=0 Attr=0 Length=4; DW1 RID=0100 EP=0 Tag=002A; DW2 Addr[31:2]=1000>>2 AT=0.
    let t = FmTlp::mem_read(0x0100, 0x2a, 0x1000, 4, 0xf, 0xf);
    let want = [0x03, 0x00, 0x00, 0x04, 0x01, 0x00, 0x00, 0x2a, 0x00, 0x00, 0x10, 0x00];
    assert_eq!(t.encode().unwrap(), want);
    let (d, n) = FmTlp::decode(&want).unwrap();
    assert_eq!((d, n), (t, 12));
}

#[test]
fn kat_mem64_write_with_ohc_a1() {
    // 64-bit address -> Type 96 (MWr64); TC=5, Attr=0b101, Length=2; OHC-A1 present (byte enables 3 / C, PASID 0xABCDE valid).
    let mut t = FmTlp::mem_write(0xabcd, 0x3fff, 0x1_2345_6780, &[0xde, 0xad, 0xbe, 0xef, 1, 2, 3, 4], 0x3, 0xc);
    t.tc = 5;
    t.attr = 5;
    t.ohc_a = Some(OhcA::A1(OhcA1 { nw: false, pv: true, pmr: true, er: false, pasid: 0xabcde, last_be: 0xc, first_be: 0x3 }));
    let want: Vec<u8> = vec![
        0x60, 0xa1, 0x14, 0x02, // Type=96, TC=101b OHC=00001b | TS=000 Attr=101 Length[9:8]=0 | Length[7:0]=2
        0xab, 0xcd, 0x3f, 0xff, // RID, EP=0 R=0 Tag[13:8]=3F, Tag[7:0]=FF
        0x00, 0x00, 0x00, 0x01, // Address[63:32]
        0x23, 0x45, 0x67, 0x80, // Address[31:2], AT=0
        0x60 | 0x0a, 0xbc, 0xde, 0xc3, // OHC-A1: NW=0 PV=1 PMR=1 ER=0 PASID[19:16]=A | PASID[15:8]=BC | PASID[7:0]=DE | Last BE C, 1st BE 3
        0xde, 0xad, 0xbe, 0xef, 1, 2, 3, 4,
    ];
    assert_eq!(t.encode().unwrap(), want);
    assert_eq!(FmTlp::decode(&want).unwrap().0, t);
    assert_eq!(tlp_len_dw([want[0], want[1], want[2], want[3]]), want.len() / 4);
}

#[test]
fn kat_default_byte_enables_omit_ohc_a() {
    // 2.2.5.2: without OHC-A1 the first DW BE is 1111b and, for Length >= 2, the last DW BE is 1111b.
    assert!(FmTlp::mem_read(1, 1, 0, 2, 0xf, 0xf).ohc_a.is_none());
    assert!(FmTlp::mem_read(1, 1, 0, 1, 0xf, 0).ohc_a.is_none());
    assert!(FmTlp::mem_read(1, 1, 0, 1, 0x7, 0).ohc_a.is_some());
    assert!(FmTlp::mem_read(1, 1, 0, 2, 0xf, 0x7).ohc_a.is_some());
}

#[test]
fn kat_io_and_cfg() {
    // Figure 2-41: IO request, OHC-A2 required, TC=0, Length=1.
    let t = FmTlp::io_request(0x0200, 0x11, 0xcf8, Some(0x1234_5678), 0xf);
    let want = [0x42, 0x01, 0x00, 0x01, 0x02, 0x00, 0x00, 0x11, 0x00, 0x00, 0x0c, 0xf8, 0x00, 0x00, 0x00, 0x0f, 0x12, 0x34, 0x56, 0x78];
    assert_eq!(t.encode().unwrap(), want);
    assert_eq!(FmTlp::decode(&want).unwrap().0, t);
    // Figure 2-42: config read type 0, dest BDF 0x0300, register 0x040 (ExtReg 1, Reg 0), A3 with DSV and Segment 5.
    let c = FmTlp::cfg_request(0x0000, 0x2, 0x0300, 0x0140, false, None, 0xf, Some(5));
    let want = [
        0x04, 0x01, 0x00, 0x01, // Type 4 OHC-A
        0x00, 0x00, 0x00, 0x02, // RID, Tag
        0x03, 0x00, 0x05, 0x00, // Dest BDF, R | ExtReg[3:0]=5, Reg[5:0]=0 -> (0x140>>6)=5, (0x140&0x3f)<<2=0
        0x05, 0x00, 0x80, 0x0f, // OHC-A3: Dest Segment 5, R, DSV, BEs
    ];
    assert_eq!(c.encode().unwrap(), want);
    assert_eq!(FmTlp::decode(&want).unwrap().0, c);
}

#[test]
fn kat_message_and_completion() {
    // Figure 2-44: PME_Turn_Off-like, routing r=011 broadcast, code 0x19.
    let m = FmTlp::message(0x0008, 0x19, 3, &[], 0, 0);
    let want = [0x33, 0, 0, 0, 0x00, 0x08, 0x00, 0x19, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(m.encode().unwrap(), want);
    // Figure 2-76 + A5: CplD, status SC, LA = 0x2b (LA[6:2]=0x0a, LA[1:0]=3), byte count 0x123, tag 0x1ABC.
    let c = FmTlp::completion(0x0400, 0x0100, 0x1abc, 0, 0x2b, 0x123, &[1, 2, 3, 4]);
    let want = [
        0x4a, 0x01, 0x00, 0x01, // CplD, OHC-A, Length 1
        0x04, 0x00, 0x1a, 0xbc, // Completer ID, EP=0 LA[6]=0, Tag[13:8]=1A, Tag[7:0]=BC
        0x01, 0x00, 0xa1, 0x23, // Dest BDF, LA[5:2]=A, ByteCount[11:8]=1, [7:0]=23
        0x00, 0x00, 0x00, 0x18, // OHC-A5: LA[1:0]=3 at bits 4:3, status 0
        1, 2, 3, 4,
    ];
    assert_eq!(c.encode().unwrap(), want);
    let (d, _) = FmTlp::decode(&want).unwrap();
    assert_eq!(d, c);
    // unsuccessful completion carries OHC-A5 with the status (2.2.9.2): UR = 001b
    let u = FmTlp::completion(0x0400, 0x0100, 1, 1, 0, 0, &[]);
    assert!(matches!(u.ohc_a, Some(OhcA::A5(OhcA5 { status: 1, .. }))));
    // a successful completion with LA[1:0] = 0 omits it
    assert!(FmTlp::completion(0x0400, 0x0100, 1, 0, 0x40, 4, &[0; 4]).ohc_a.is_none());
}

#[test]
fn kat_ohc_bits() {
    let b = OhcB { st: 0xabcd, ph: 2, hv: 3, ama: 5, av: true };
    assert_eq!(b.to_bytes(), [0x00, 0xab, 0xcd, 0b1011_1011]);
    assert_eq!(OhcB::from_bytes(b.to_bytes()), b);
    let c = OhcC { req_seg: 9, pr_sent: 0x11, stream_id: 0x22, sub_stream: 0b0111, rsv: true, k: true, t: false };
    assert_eq!(c.to_bytes(), [9, 0x11, 0x22, 0x7a]);
    assert!(!c.is_ide());
    let a4 = OhcA4 { dest_seg: 3, dsv: true, pv: true, pmr: false, pasid: 0x12345 };
    assert_eq!(OhcA::A4(a4).to_bytes(), [3, 0x23, 0xc1, 0x45]);
    assert_eq!(OhcA::from_bytes(Some(AKind::A4), [3, 0x23, 0xc1, 0x45]), OhcA::A4(a4));
    // OHC-E (Figures 2-78..2-80): E-E prefix DW has 0001b in bits 7:4 of byte 0, E[3:0] in bits 3:0
    let e = OhcE { present: true, e: 0xe, bytes: [1, 2, 3], reserved_code: false };
    assert_eq!(e.to_bytes(), [0x1e, 1, 2, 3]);
    assert_eq!(OhcE::from_bytes([0x2e, 1, 2, 3]), OhcE { reserved_code: true, ..OhcE::NONE }, "reserved code 0010b..1111b handled as No Entry");
    assert_eq!(OhcE::NONE.to_bytes(), [0; 4]);
}

#[test]
fn ohc_field_and_sizes() {
    assert_eq!(ohc_dw(0b00000), 0);
    assert_eq!(ohc_dw(0b00111), 3);
    assert_eq!(ohc_dw(0b01000), 1);
    assert_eq!(ohc_dw(0b10000), 2);
    assert_eq!(ohc_dw(0b11000), 4);
    assert_eq!(ohc_dw(0b11111), 7, "grammar: zero to 7 DW of OHC");
    for ts in 0..8u8 {
        assert_eq!(trailer_dw(ts), [0, 1, 1, 2, 2, 3, 4, 5][ts as usize]);
    }
}

#[test]
fn ohc_order_and_e_sizes_roundtrip() {
    let mut t = FmTlp::mem_write(1, 2, 0x40, &[0; 8], 0xf, 0xf);
    t.ohc_a = Some(OhcA::A1(OhcA1 { first_be: 0xf, last_be: 0xf, ..Default::default() }));
    t.ohc_b = Some(OhcB { st: 1, ph: 1, hv: 3, ama: 0, av: false });
    t.ohc_c = Some(OhcC { sub_stream: SUBSTREAM_NON_IDE, ..Default::default() });
    for ne in [0usize, 1, 2, 4] {
        t.ohc_e = (0..ne).map(|i| OhcE { present: true, e: 3 + i as u8, bytes: [i as u8; 3], reserved_code: false }).collect();
        let b = t.encode().unwrap();
        assert_eq!(b[1] & 0x1f, 0b00111 | (match ne { 0 => 0, 1 => 1, 2 => 2, _ => 3 }) << 3);
        assert_eq!(FmTlp::decode(&b).unwrap().0, t);
        // order A, B, C, E on the wire
        assert_eq!(b[12..16], t.ohc_a.unwrap().to_bytes());
        assert_eq!(b[16..20], t.ohc_b.unwrap().to_bytes());
        assert_eq!(b[20..24], t.ohc_c.unwrap().to_bytes());
    }
    t.ohc_e = vec![OhcE::NONE; 3];
    assert_eq!(t.encode(), Err(TlpError::OhcShape));
}

#[test]
fn max_size_tlp_and_length_field() {
    // 1024 DW payload is Length field 0 (Table 2-4); 7 DW header base + 7 DW OHC + 5 DW trailer is the largest legal TLP.
    let mut t = FmTlp::new(248, Base::Raw(vec![0; 24]));
    t.len_field = 0;
    t.payload = vec![0x5a; 4096];
    t.ohc_a = Some(OhcA::Raw([1, 2, 3, 4]));
    t.ohc_b = Some(OhcB::default());
    t.ohc_c = Some(OhcC::default());
    t.ohc_e = vec![OhcE::NONE; 4];
    t.ts = 7;
    t.trailer = vec![0; 20];
    let b = t.encode().unwrap();
    assert_eq!(b.len() / 4, 7 + 7 + 1024 + 5);
    assert_eq!(tlp_len_dw([b[0], b[1], b[2], b[3]]), 7 + 7 + 1024 + 5);
    assert_eq!(FmTlp::decode(&b).unwrap().0, t);
}

#[test]
fn encode_rejects_inconsistent_tlps() {
    let mut t = FmTlp::mem_write(1, 1, 0, &[0; 8], 0xf, 0xf);
    t.len_field = 3;
    assert_eq!(t.encode(), Err(TlpError::PayloadLength));
    let mut t = FmTlp::mem_read(1, 1, 0, 1, 0xf, 0);
    t.payload = vec![0; 4];
    assert_eq!(t.encode(), Err(TlpError::PayloadLength));
    let mut t = FmTlp::mem_read(1, 1, 0, 1, 0xf, 0);
    t.base = Base::Raw(vec![0; 4]);
    assert!(matches!(t.encode(), Err(TlpError::HeaderSize { typ: 3, .. })));
    let mut t = FmTlp::mem_read(1, 1, 0, 1, 0xf, 0);
    t.ts = 3;
    assert_eq!(t.encode(), Err(TlpError::TrailerSize));
    assert!(matches!(FmTlp::decode(&[0x03, 0, 0, 4, 0, 0]), Err(TlpError::Truncated { .. })));
    assert_eq!(FmTlp::decode(&[0x8d, 0x80, 0, 0]), Err(TlpError::PrefixWithoutHeader));
}

#[test]
fn ecrc_kat_and_detects_corruption() {
    // The ECRC is the 04C11DB7h CRC of 2.7.1 with Type bit 0 and EP forced to 1, over header + OHC + payload.
    // KAT: the covered bytes of this read are 03 00 20 01 | 00 00 80 00 | 00 00 00 00 (Type bit 0 and EP forced to 1; TS = 001b is part of DW0). A Python
    // bit-serial LFSR written from 2.7.1 gives the trailer D4 17 DD 4A, which is also zlib.crc32 (4ADD17D4h) in little-endian
    // byte order, the form PCIe ECRC is commonly described as.
    let t = FmTlp::mem_read(0, 0, 0, 1, 0xf, 0).with_ecrc();
    assert_eq!(t.trailer, [0xd4, 0x17, 0xdd, 0x4a]);
    assert_eq!(t.ts, 1);
    assert!(t.ecrc_ok());
    assert_eq!(t.trailer.len(), 4);
    let b = t.encode().unwrap();
    let (d, _) = FmTlp::decode(&b).unwrap();
    assert!(d.ecrc_ok());
    // EP and Type bit 0 are Variant: flipping them must not change the ECRC
    let mut v = t.clone();
    if let Base::Mem { ep, .. } = &mut v.base {
        *ep = true;
    }
    assert_eq!(v.ecrc(), t.ecrc());
    // any invariant bit changes it
    let mut w = t.clone();
    w.tc = 1;
    assert_ne!(w.ecrc(), t.ecrc());
    let mut w = t.clone();
    if let Base::Mem { addr, .. } = &mut w.base {
        *addr ^= 4;
    }
    assert!(!w.ecrc_ok());
    // local prefixes are not covered
    let mut p = t.clone();
    p.prefixes.push(LocalPrefix::FlitMode { dedicated: true });
    assert_eq!(p.ecrc(), t.ecrc());
}

fn random_tlp(r: &mut Rng) -> FmTlp {
    let rid = r.next() as u16;
    let tag = (r.next() & 0x3fff) as u16;
    let mut t = match r.below(8) {
        0 => FmTlp::mem_read(rid, tag, r.next() & 0xffff_fffc, 1 + r.below(64) as usize, 0xf, 0xf),
        1 => {
            let n = 1 + r.below(40) as usize;
            let d: Vec<u8> = (0..4 * n).map(|_| r.next() as u8).collect();
            FmTlp::mem_write(rid, tag, r.next() & !3, &d, (r.next() & 0xf) as u8, (r.next() & 0xf) as u8)
        }
        2 => FmTlp::io_request(rid, tag, (r.next() as u32) & !3, if r.below(2) == 0 { Some(r.next() as u32) } else { None }, 0xf),
        3 => FmTlp::cfg_request(rid, tag, r.next() as u16, (r.next() & 0x3ff) as u16, r.below(2) == 0, None, 0xf, if r.below(2) == 0 { Some(r.next() as u8) } else { None }),
        4 => FmTlp::message(rid, r.next() as u8, r.below(6) as u8, &[], r.next() as u32, r.next() as u32),
        5 => {
            let n = 1 + r.below(8) as usize;
            let d: Vec<u8> = (0..4 * n).map(|_| r.next() as u8).collect();
            FmTlp::completion(rid, r.next() as u16, tag, (r.next() & 7) as u8, (r.next() & 0x7f) as u8, (r.next() & 0xfff) as u16, &d)
        }
        6 => FmTlp::nop(),
        _ => FmTlp::completion(rid, r.next() as u16, tag, 1, 0, 0, &[]),
    };
    if t.typ != ty::NOP {
        t.tc = (r.next() & 7) as u8;
        t.attr = (r.next() & 7) as u8;
        if r.below(4) == 0 {
            t.ohc_b = Some(OhcB::from_bytes([0, r.next() as u8, r.next() as u8, r.next() as u8]));
        }
        if r.below(4) == 0 {
            t.ohc_c = Some(OhcC::from_bytes([r.next() as u8, r.next() as u8, r.next() as u8, r.next() as u8]));
        }
        if r.below(4) == 0 {
            let n = [1usize, 2, 4][r.below(3) as usize];
            t.ohc_e = (0..n).map(|i| if i == 0 || r.below(2) == 0 { OhcE { present: true, e: 3 + r.below(13) as u8, bytes: [r.next() as u8; 3], reserved_code: false } } else { OhcE::NONE }).collect();
        }
        if r.below(3) == 0 {
            t = t.with_ecrc();
        }
        if r.below(5) == 0 {
            t.prefixes.push(LocalPrefix::FlitMode { dedicated: r.below(2) == 0 });
        }
        if r.below(6) == 0 {
            t.prefixes.push(LocalPrefix::Vendor { which: r.below(2) as u8, bytes: [r.next() as u8; 3] });
        }
        if r.below(8) == 0 {
            t.suffixes.push([128 + r.below(8) as u8, 1, 2, 3]);
        }
    }
    t
}

#[test]
fn encode_decode_roundtrip_random() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    for _ in 0..5000 {
        let t = random_tlp(&mut r);
        let b = t.encode().unwrap();
        let (d, n) = FmTlp::decode(&b).unwrap();
        assert_eq!(n, b.len());
        assert_eq!(d, t);
        // re-encoding the decoded TLP reproduces the bytes
        assert_eq!(d.encode().unwrap(), b);
    }
}

#[test]
fn tlp_len_dw_matches_encode_for_every_type() {
    let mut r = Rng(77);
    for typ in 1..=255u8 {
        if is_prefix_type(typ) || is_suffix_type(typ) {
            continue;
        }
        let info = type_info(typ);
        let mut t = FmTlp::new(typ, Base::Raw(vec![0xa5; 4 * (info.hdr_dw as usize - 1)]));
        if base_kind(typ) != BaseKind::Raw {
            continue;
        }
        t.len_field = (r.below(8) + 1) as u16;
        if info.data {
            t.payload = vec![0; 4 * t.length_dw()];
        }
        t.ohc_a = Some(OhcA::Raw([1; 4]));
        t.ts = 3;
        t.trailer = vec![0; 8];
        let b = t.encode().unwrap();
        assert_eq!(tlp_len_dw([b[0], b[1], b[2], b[3]]), b.len() / 4, "type {typ}");
    }
}

#[test]
fn nfm_translation_roundtrip_and_blocks() {
    let mut r = Rng(5);
    let mut ok = 0;
    for _ in 0..3000 {
        let mut t = random_tlp(&mut r);
        // restrict to what has an NFM form
        t.prefixes.clear();
        t.suffixes.clear();
        t.ohc_b = None;
        t.ohc_c = None;
        t.ohc_e.retain(|e| e.present);
        t.ohc_e.retain(|e| e.e >= 3);
        let n = match t.ohc_e.len() { 0 => 0, 1 => 1, 2 => 2, _ => 4 };
        t.ohc_e.resize(n, OhcE::NONE);
        if t.typ == ty::NOP || (t.ts != 0 && t.ts != 1) {
            continue;
        }
        // segments are not carried in NFM: drop them from the expectation
        if let Some(OhcA::A3(a)) = &mut t.ohc_a {
            a.dest_seg = 0;
            a.dsv = false;
        }
        if let Some(OhcA::A5(a)) = &mut t.ohc_a {
            a.dest_seg = 0;
            a.cpl_seg = 0;
            a.dsv = false;
        }
        let tag_ok = match &t.base {
            Base::Mem { tag, .. } | Base::Io { tag, .. } | Base::Cfg { tag, .. } | Base::Cpl { tag, .. } => *tag <= 0x3ff,
            _ => true,
        };
        let nfm = match t.to_nfm() {
            Ok(v) => v,
            Err(XlateError::Blocked(_)) => {
                assert!(!tag_ok, "unexpected block for {t:?}");
                continue;
            }
            Err(e) => panic!("{e:?}"),
        };
        let back = FmTlp::from_nfm(&nfm).unwrap();
        // fields not representable in NFM come back at their defaults
        let mut want = t.clone();
        if want.ohc_a.is_none() && matches!(back.ohc_a, Some(OhcA::A1(_))) {
            panic!("spurious A1");
        }
        if want.ts == 1 {
            want = want.with_ecrc();
        }
        // Compare through a second translation (idempotent) and a direct field check
        let nfm2 = back.to_nfm().unwrap();
        assert_eq!(nfm, nfm2, "translation is stable");
        assert_eq!(back.typ, want.typ);
        assert_eq!(back.length_dw(), want.length_dw());
        assert_eq!(back.payload, want.payload);
        assert_eq!(back.ohc_e, want.ohc_e);
        ok += 1;
    }
    assert!(ok > 500, "only {ok} translated");
    // errors
    assert!(matches!(FmTlp::from_nfm(&[0x8d, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]), Err(XlateError::Blocked(_))));
    let mut big = FmTlp::mem_read(1, 0x2000, 0, 1, 0xf, 0);
    big.tag_hack();
    assert!(matches!(big.to_nfm(), Err(XlateError::Blocked(_))), "14-bit tag has no NFM form");
    let mut rsv = FmTlp::new(6, Base::Raw(vec![0; 12]));
    rsv.len_field = 1;
    rsv.payload = vec![0; 4];
    assert!(matches!(rsv.to_nfm(), Err(XlateError::Blocked(_))), "Reserved types: Block at NFM egress");
}

trait TagHack {
    fn tag_hack(&mut self);
}
impl TagHack for FmTlp {
    fn tag_hack(&mut self) {
        if let Base::Mem { tag, .. } = &mut self.base {
            *tag = 0x2000;
        }
    }
}

#[test]
fn nfm_mrd_type_changes() {
    // Table 2-5 "Requires change of Type field value": NFM MRd (Fmt 000, Type 00000) is FM Type 3.
    let nfm = [0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x2a, 0x0f, 0x00, 0x00, 0x10, 0x00];
    let fm = FmTlp::from_nfm(&nfm).unwrap();
    assert_eq!(fm.typ, ty::MRD32);
    assert!(fm.ohc_a.is_none(), "BE = 1111b / 0000b with Length 1 needs no OHC-A1");
    assert_eq!(fm.to_nfm().unwrap(), nfm);
    // 4 DW NFM MRd with byte enables 7 / 3 -> A1
    let nfm = [0x20, 0x00, 0x00, 0x02, 0x01, 0x00, 0x2a, 0x37, 0, 0, 0, 1, 0, 0, 0x10, 0];
    let fm = FmTlp::from_nfm(&nfm).unwrap();
    assert_eq!(fm.typ, ty::MRD64);
    assert!(matches!(fm.ohc_a, Some(OhcA::A1(OhcA1 { first_be: 7, last_be: 3, .. }))));
    assert_eq!(fm.to_nfm().unwrap(), nfm);
}

#[test]
fn ee_prefix_to_ohc_e() {
    // 2.2.11: End-End prefixes 0011b..1111b become OHC-E DWs; the smallest OHC-E is used (E1 / E2 / E4).
    let mut nfm = vec![];
    for e in [0xeu8, 0xf, 0x5] {
        nfm.extend_from_slice(&[0x90 | e, e, e, e]);
    }
    nfm.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x2a, 0x0f, 0x00, 0x00, 0x10, 0x00]);
    let fm = FmTlp::from_nfm(&nfm).unwrap();
    assert_eq!(fm.ohc_e.len(), 4, "three prefixes need OHC-E4 with one No Entry DW");
    assert_eq!(fm.ohc_e[0], OhcE { present: true, e: 0xe, bytes: [0xe; 3], reserved_code: false });
    assert_eq!(fm.ohc_e[3], OhcE::NONE);
    assert_eq!(fm.ohc_field() >> 3, 3);
    assert_eq!(fm.to_nfm().unwrap(), nfm);
    assert!(matches!(FmTlp::from_nfm(&[0x90, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]), Err(XlateError::Unsupported(_))), "TPH prefix");
}

// ---- stream placement ---------------------------------------------------------------------------------------------------

fn stream_roundtrip(tlps: &[FmTlp]) -> Vec<FmTlp> {
    let mut p = TlpPacker::new();
    for t in tlps {
        p.push(t).unwrap();
    }
    let mut d = TlpDeframer::new();
    let mut out = Vec::new();
    let mut guard = 0;
    while !p.idle() || d.in_tlp() {
        let f = p.next_flit();
        let s = d.push_flit(&f.bytes);
        assert!(scan_violations(&s).is_empty(), "{:?}", scan_violations(&s));
        for t in s.tlps {
            out.push(t.unwrap());
        }
        guard += 1;
        assert!(guard < 100_000);
    }
    out
}

#[test]
fn stream_round_trip_random_spanning_flits() {
    let mut r = Rng(42);
    for round in 0..40 {
        let n = 1 + r.below(60) as usize;
        let tlps: Vec<FmTlp> = (0..n).map(|_| random_tlp(&mut r)).filter(|t| t.typ != ty::NOP).collect();
        let back = stream_roundtrip(&tlps);
        // suffixes come back as part of the TLP only when the deframer sees them directly after it; compare without suffixes
        assert_eq!(back.len(), tlps.len(), "round {round}");
        for (a, b) in tlps.iter().zip(&back) {
            let mut a = a.clone();
            a.suffixes.clear();
            let mut b = b.clone();
            b.suffixes.clear();
            assert_eq!(a, b);
        }
    }
}

#[test]
fn nops_fill_idle_flits_and_align_to_4dw() {
    let mut p = TlpPacker::new();
    let f = p.next_flit();
    assert!(!f.payload);
    assert!(f.bytes.iter().all(|&b| b == 0), "an empty queue yields 236 bytes of NOP TLPs");
    // one 3 DW read, then nothing: the NOP run after it must reach a 16-byte boundary
    p.push(&FmTlp::mem_read(1, 1, 0, 1, 0xf, 0)).unwrap();
    let f = p.next_flit();
    assert!(f.payload);
    assert_eq!(&f.bytes[..12], &FmTlp::mem_read(1, 1, 0, 1, 0xf, 0).encode().unwrap()[..]);
    let mut d = TlpDeframer::new();
    let s = d.push_flit(&f.bytes);
    assert!(scan_violations(&s).is_empty());
    assert_eq!(s.tlps.len(), 1);
    // after the 12 byte TLP the next slot is a NOP at offset 12 and the next non-NOP could only start at 16
    assert_eq!(s.slots[1].kind, SlotKind::Nop);
    assert_eq!(s.slots[1].off, 12);
}

#[test]
fn eight_tlps_per_half_limit() {
    // 20 small TLPs: each flit half carries at most 8 and the rest is NOP-padded (4.2.3.4.1).
    let tlps: Vec<FmTlp> = (0..40).map(|i| FmTlp::mem_read(1, i, 0x100, 1, 0xf, 0)).collect();
    let mut p = TlpPacker::new();
    for t in &tlps {
        p.push(t).unwrap();
    }
    let mut d = TlpDeframer::new();
    let mut got = 0;
    let mut flits = 0;
    while !p.idle() {
        let f = p.next_flit();
        let s = d.push_flit(&f.bytes);
        assert!(s.halves[0] <= 8 && s.halves[1] <= 8, "{:?}", s.halves);
        assert!(scan_violations(&s).is_empty());
        got += s.tlps.len();
        flits += 1;
    }
    assert_eq!(got, 40);
    assert!(flits >= 3, "40 TLPs cannot fit in two flits at 8 per half");
    // and the half limit forces NOPs: first flit has exactly 8 TLPs in half 0
    let mut p = TlpPacker::new();
    for t in &tlps {
        p.push(t).unwrap();
    }
    let f = p.next_flit();
    let s = TlpDeframer::new().push_flit(&f.bytes);
    assert_eq!(s.halves[0], 8);
}

#[test]
fn deframer_flags_violations() {
    // 9 TLPs in half 0
    let mut bytes = [0u8; FLIT_TL_BYTES];
    let t = FmTlp::mem_read(1, 1, 0, 1, 0xf, 0).encode().unwrap();
    for i in 0..9 {
        bytes[12 * i..12 * i + 12].copy_from_slice(&t);
    }
    let s = TlpDeframer::new().push_flit(&bytes);
    assert!(scan_violations(&s).contains(&PlacementViolation::TooManyTlpsInHalf { half: 0 }));
    // NOP then a TLP at a non-aligned offset (one NOP only)
    let mut bytes = [0u8; FLIT_TL_BYTES];
    bytes[4..16].copy_from_slice(&t);
    let s = TlpDeframer::new().push_flit(&bytes);
    assert!(scan_violations(&s).contains(&PlacementViolation::NopRunShort { off: 4 }));
    // Suffix after NOP
    let mut bytes = [0u8; FLIT_TL_BYTES];
    bytes[16] = 130;
    let s = TlpDeframer::new().push_flit(&bytes);
    assert!(scan_violations(&s).contains(&PlacementViolation::SuffixAfterNop { off: 16 }));
}
