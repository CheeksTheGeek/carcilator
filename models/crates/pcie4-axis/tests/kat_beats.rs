// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-TL: beat packing/unpacking against `docs/ref/pg213-axis.md` sections 1 (tuser maps) and 3.1/3.2 (alignment, framing).

use pcie4_axis::bits::get_bits;
use pcie4_axis::{
    Alignment, AxiConfig, Beat, CcItem, CcPacker, CcUnpacker, CqItem, CqPacker, CqUnpacker, Error, Interface, RcItem, RcPacker,
    RcUnpacker, RqItem, RqPacker, RqUnpacker, Tph, Width,
};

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

fn cfg(w: Width, a: Alignment, parity: bool) -> AxiConfig {
    AxiConfig { width: w, align: a, straddle: false, straddle_tlps: 2, parity }
}

fn dw(b: &Beat, j: usize) -> u32 {
    (b.tdata[j / 2] >> (32 * (j % 2))) as u32
}

fn tu(b: &Beat, lo: usize, n: usize) -> u64 {
    get_bits(&b.tuser, lo, n)
}

const BOTH: [Alignment; 2] = [Alignment::DwordAligned, Alignment::AddressAligned];

/// Payload lengths: every edge around the beat sizes plus random ones in 1..=1024.
fn lengths(rng: &mut Rng) -> Vec<usize> {
    let mut v = vec![1, 2, 3, 4, 5, 7, 8, 9, 12, 13, 15, 16, 17, 31, 32, 33, 63, 64, 65, 1023, 1024];
    v.extend((0..24).map(|_| 1 + rng.below(1024) as usize));
    v
}

fn payload(rng: &mut Rng, n: usize) -> Vec<u32> {
    (0..n).map(|_| rng.next() as u32).collect()
}

// A memory-write CQ/RQ descriptor DW2 (type 0001 at 78:75).
fn mwr_dw2(count: usize) -> u32 {
    count as u32 | 1 << 11
}

fn push_all<T>(beats: &[Beat], mut f: impl FnMut(&Beat) -> Result<Option<T>, Error>) -> T {
    let mut out = None;
    for (i, b) in beats.iter().enumerate() {
        let r = f(b).unwrap();
        if i + 1 == beats.len() {
            out = r;
        } else {
            assert!(r.is_none());
        }
    }
    out.expect("item at tlast")
}

#[test]
fn roundtrip_all_interfaces_all_widths_random_lengths() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for w in Width::ALL {
        for a in BOTH {
            for parity in [false, true] {
                let c = cfg(w, a, parity);
                let (cq, cqu) = (CqPacker::new(c).unwrap(), CqUnpacker::new(c).unwrap());
                let (cc, ccu) = (CcPacker::new(c).unwrap(), CcUnpacker::new(c).unwrap());
                let (rq, rqu) = (RqPacker::new(c).unwrap(), RqUnpacker::new(c).unwrap());
                let (rc, rcu) = (RcPacker::new(c).unwrap(), RcUnpacker::new(c).unwrap());
                let (mut cqu, mut ccu, mut rqu, mut rcu) = (cqu, ccu, rqu, rcu);
                for n in lengths(&mut rng) {
                    let p = payload(&mut rng, n);
                    let addr_dw = rng.below(1 << 20) as u32;
                    // CQ
                    let it = CqItem {
                        desc: [addr_dw << 2, 0, mwr_dw2(n), rng.next() as u32],
                        payload: p.clone(),
                        first_be: rng.below(16) as u8,
                        last_be: rng.below(16) as u8,
                        tph: (n % 2 == 0).then_some(Tph { ty: (n % 4) as u8, st_tag: n as u8, indirect: false }),
                        discontinue: n % 5 == 0,
                    };
                    let beats = cq.pack(&it).unwrap();
                    assert_eq!(push_all(&beats, |b| cqu.push(b)), it, "CQ {w:?} {a:?} n={n}");
                    // CC
                    let lower = rng.below(128) as u32;
                    let it = CcItem {
                        desc: [lower | 64 << 16, n as u32, rng.next() as u32],
                        payload: p.clone(),
                        discontinue: n % 7 == 0,
                    };
                    let beats = cc.pack(&it).unwrap();
                    assert_eq!(push_all(&beats, |b| ccu.push(b)), it, "CC {w:?} {a:?} n={n}");
                    // RQ
                    let mod_dw = if w == Width::W512 { 4 } else { w.dws() as u64 };
                    let it = RqItem {
                        desc: [rng.next() as u32, 0, mwr_dw2(n), rng.next() as u32],
                        payload: p.clone(),
                        first_be: rng.below(16) as u8,
                        last_be: rng.below(16) as u8,
                        addr_offset: if a == Alignment::AddressAligned { rng.below(mod_dw) as u8 } else { 0 },
                        tph: (n % 3 == 0).then_some(Tph { ty: 2, st_tag: 0x5A, indirect: n % 2 == 1 }),
                        seq_num: rng.below(64) as u8,
                        discontinue: n % 11 == 0,
                    };
                    let beats = rq.pack(&it).unwrap();
                    assert_eq!(push_all(&beats, |b| rqu.push(b)), it, "RQ {w:?} {a:?} n={n}");
                    // RC: final completion, byte count covers the payload minus the lower-address bytes.
                    let lower = rng.below(4) as u32;
                    let bc = (n as u32 * 4 - lower).max(1);
                    let it = RcItem {
                        desc: [lower | bc << 16, n as u32, rng.next() as u32],
                        payload: p.clone(),
                        payload_dw_offset: if a == Alignment::AddressAligned { rng.below(mod_dw) as usize } else { 0 },
                        discontinue: n % 13 == 0,
                    };
                    let beats = rc.pack(&it).unwrap();
                    assert_eq!(push_all(&beats, |b| rcu.push(b)), it, "RC {w:?} {a:?} n={n}");
                }
            }
        }
    }
}

#[test]
fn framing_rules_hold_for_every_packet() {
    let mut rng = Rng(12345);
    for w in Width::ALL {
        for a in BOTH {
            let cq = CqPacker::new(cfg(w, a, false)).unwrap();
            for n in lengths(&mut rng) {
                let it = CqItem {
                    desc: [(rng.below(1 << 20) as u32) << 2, 0, mwr_dw2(n), 0],
                    payload: payload(&mut rng, n),
                    first_be: 0xF,
                    last_be: 0xF,
                    ..CqItem::default()
                };
                let beats = cq.pack(&it).unwrap();
                let wdw = w.dws();
                for (i, b) in beats.iter().enumerate() {
                    assert_eq!(b.tlast, i + 1 == beats.len());
                    if !b.tlast {
                        assert_eq!(b.tkeep.count_ones() as usize, wdw);
                    }
                    assert_eq!(u64::from(b.tkeep), (1u64 << b.tkeep.count_ones()) - 1);
                }
            }
        }
    }
}

#[test]
fn cq_w64_read_request_two_beats() {
    // [3.2] memory read on CQ: a 16-byte descriptor only; 64-bit bus: two beats. [B Table 2-7] first_be 3:0, last_be 7:4, sop 40.
    let cq = CqPacker::new(cfg(Width::W64, Alignment::DwordAligned, false)).unwrap();
    let it = CqItem { desc: [0x1000, 0, 0x0100_0004, 0x2662_005A], first_be: 0xF, last_be: 0x3, ..CqItem::default() };
    let b = cq.pack(&it).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(b[0].tdata, vec![0x1000]);
    assert_eq!(b[1].tdata, vec![0x2662_005A_0100_0004]);
    assert_eq!((b[0].tkeep, b[0].tlast, b[1].tkeep, b[1].tlast), (3, false, 3, true));
    assert_eq!(tu(&b[0], 0, 4), 0xF);
    assert_eq!(tu(&b[0], 4, 4), 0x3);
    assert_eq!(tu(&b[0], 40, 1), 1);
    assert_eq!(tu(&b[1], 40, 1), 0);
    assert_eq!(tu(&b[0], 8, 32), 0); // byte_en never covers descriptor bytes
}

#[test]
fn cq_w128_dword_aligned_one_dw_write_and_byte_enables() {
    // [3.1] Dword-aligned: payload DW right after the descriptor, so a 1-DW write on 128 bits = 2 beats.
    let cq = CqPacker::new(cfg(Width::W128, Alignment::DwordAligned, false)).unwrap();
    let it = CqItem {
        desc: [0x2000, 0, mwr_dw2(1), 7],
        payload: vec![0xAABB_CCDD],
        first_be: 0b0110,
        last_be: 0,
        discontinue: true,
        ..CqItem::default()
    };
    let b = cq.pack(&it).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!((b[0].tkeep, b[1].tkeep), (0xF, 0x1));
    assert_eq!(dw(&b[1], 0), 0xAABB_CCDD);
    assert_eq!(tu(&b[1], 8, 32), 0b0110); // byte_en: only first_be bytes of the 1-DW payload
    assert_eq!(tu(&b[0], 8, 32), 0);
    assert_eq!(tu(&b[0], 41, 1), 0); // discontinue only in the tlast beat
    assert_eq!(tu(&b[1], 41, 1), 1);
}

#[test]
fn cq_two_dw_and_zero_length_byte_enables() {
    let cq = CqPacker::new(cfg(Width::W256, Alignment::DwordAligned, false)).unwrap();
    let it = CqItem {
        desc: [0x40, 0, mwr_dw2(2), 0],
        payload: vec![1, 2],
        first_be: 0b1100,
        last_be: 0b0011,
        ..CqItem::default()
    };
    let b = cq.pack(&it).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].tkeep, 0b0011_1111);
    // payload DWs are DW4 and DW5 of the beat: byte_en nibbles at bits 8+16.. and 8+20..
    assert_eq!(tu(&b[0], 8, 32), 0b0011_1100 << 16);
    // zero-length write: 1-DW dummy payload, first_be 0 => byte_en all 0 (section 1.2 byte_en row)
    let z = CqItem { desc: [0x40, 0, mwr_dw2(1), 0], payload: vec![0], first_be: 0, last_be: 0, ..CqItem::default() };
    let b = cq.pack(&z).unwrap();
    assert_eq!(b[0].tkeep, 0b1_1111);
    assert_eq!(tu(&b[0], 8, 32), 0);
}

#[test]
fn cq_w256_address_aligned_offset_5() {
    // [3.1] Address-aligned: payload in a new beat, first valid byte at lane A mod w. A = 0x14 -> DW 5 of beat 1.
    let cq = CqPacker::new(cfg(Width::W256, Alignment::AddressAligned, false)).unwrap();
    let it = CqItem {
        desc: [0x14, 0, mwr_dw2(3), 0],
        payload: vec![0x11, 0x22, 0x33],
        first_be: 0b1010,
        last_be: 0b0101,
        ..CqItem::default()
    };
    let b = cq.pack(&it).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(b[0].tkeep, 0xFF); // null gap after the descriptor is covered by tkeep
    assert_eq!(b[1].tkeep, 0xFF);
    assert_eq!((dw(&b[1], 5), dw(&b[1], 6), dw(&b[1], 7)), (0x11, 0x22, 0x33));
    assert_eq!(dw(&b[1], 0), 0);
    assert_eq!(tu(&b[1], 8 + 20, 4), 0b1010);
    assert_eq!(tu(&b[1], 8 + 24, 4), 0xF);
    assert_eq!(tu(&b[1], 8 + 28, 4), 0b0101);
    assert_eq!(tu(&b[1], 8, 20), 0);
}

#[test]
fn cq_w512_dword_and_address_aligned() {
    // [3.1] 512 Dword-aligned CQ with S=0: payload at DW4 of the first beat; 512 tuser: first_be 3:0, last_be 11:8,
    // is_sop 81:80, is_eop 87:86, is_eop0_ptr 91:88 (section 1.2).
    let it = CqItem {
        desc: [0x14, 0, mwr_dw2(2), 0],
        payload: vec![0xA, 0xB],
        first_be: 0xF,
        last_be: 0xF,
        ..CqItem::default()
    };
    let b = CqPacker::new(cfg(Width::W512, Alignment::DwordAligned, false)).unwrap().pack(&it).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].tkeep, 0b11_1111);
    assert_eq!((dw(&b[0], 4), dw(&b[0], 5)), (0xA, 0xB));
    assert_eq!(tu(&b[0], 80, 2), 1);
    assert_eq!(tu(&b[0], 86, 2), 1);
    assert_eq!(tu(&b[0], 88, 4), 5);
    assert_eq!(tu(&b[0], 16, 64), 0xFF << 16);
    // 128b address-aligned: payload at DW 4 + (A mod 16)/4 = 5 (A = 0x14), same beat.
    let b = CqPacker::new(cfg(Width::W512, Alignment::AddressAligned, false)).unwrap().pack(&it).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!((dw(&b[0], 5), dw(&b[0], 6)), (0xA, 0xB));
    assert_eq!(b[0].tkeep, 0b111_1111);
    assert_eq!(tu(&b[0], 88, 4), 6);
}

#[test]
fn cq_parity_is_odd_per_byte() {
    let cq = CqPacker::new(cfg(Width::W64, Alignment::DwordAligned, true)).unwrap();
    let it = CqItem { desc: [0x0000_0001, 0, 0x0100_0004, 0], ..CqItem::default() };
    let b = cq.pack(&it).unwrap();
    // beat 0 = bytes 01 00 00 00 00 00 00 00: odd parity bit = 1 for even popcount, 0 for byte 0 (popcount 1).
    assert_eq!(tu(&b[0], 53, 8), 0b1111_1110);
    let mut bad = b.clone();
    bad[0].tuser[0] ^= 1 << 53;
    let mut u = CqUnpacker::new(cfg(Width::W64, Alignment::DwordAligned, true)).unwrap();
    assert_eq!(u.push(&bad[0]), Err(Error::ParityError { beat: 0 }));
}

#[test]
fn cc_w64_dword_aligned_and_address_aligned() {
    // [3.1] CC Dword-aligned: payload follows the 12-byte descriptor (DW3). Address-aligned: next beat at A mod w (lower
    // address 0x04 on 64 bits -> DW 1).
    let it = CcItem { desc: [0x04 | 8 << 16, 1, 0], payload: vec![0x99], discontinue: false };
    let b = CcPacker::new(cfg(Width::W64, Alignment::DwordAligned, false)).unwrap().pack(&it).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(dw(&b[1], 1), 0x99);
    assert_eq!(b[1].tkeep, 0b11);
    let b = CcPacker::new(cfg(Width::W64, Alignment::AddressAligned, false)).unwrap().pack(&it).unwrap();
    assert_eq!(b.len(), 3);
    assert_eq!((b[1].tkeep, b[2].tkeep), (0b11, 0b11));
    assert_eq!((dw(&b[2], 0), dw(&b[2], 1)), (0, 0x99));
}

#[test]
fn cc_discontinue_and_parity_fields() {
    let c = cfg(Width::W128, Alignment::DwordAligned, true);
    let it = CcItem { desc: [0, 0, 0], payload: vec![], discontinue: true };
    let b = CcPacker::new(c).unwrap().pack(&it).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].tkeep, 0b0111);
    assert_eq!(tu(&b[0], 0, 1), 1); // [B Table 2-9] discontinue bit 0
    let mut u = CcUnpacker::new(c).unwrap();
    assert!(u.push(&b[0]).unwrap().unwrap().discontinue);
}

#[test]
fn rc_w128_byte_enables_zero_length_read_and_offset() {
    // [B Table 2-13]: byte_en 31:0, is_sof_0 bit 32. RC desc DW0: lower address 2, byte count 5; 2 payload DWs:
    // valid bytes 2..7 of the payload (5 bytes).
    let c = cfg(Width::W128, Alignment::AddressAligned, false);
    let it = RcItem { desc: [2 | 5 << 16, 2, 0], payload: vec![0x1111, 0x2222], payload_dw_offset: 2, discontinue: false };
    let b = RcPacker::new(c).unwrap().pack(&it).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(dw(&b[0], 3), 0); // address-aligned: descriptor beat is 3 DWs + null
    assert_eq!((dw(&b[1], 2), dw(&b[1], 3)), (0x1111, 0x2222));
    assert_eq!(tu(&b[1], 0, 16), 0b0111_1100 << 8); // DW2 bytes 2,3 (1100) and DW3 bytes 0..2 (0111): bytes 2..7 of the payload
    assert_eq!(tu(&b[0], 32, 1), 1);
    // zero-length memory read completion: 1 dummy DW, byte count 1, byte_en set (section 1.5 byte_en row).
    let z = RcItem { desc: [1 << 16, 1, 0], payload: vec![0], payload_dw_offset: 0, discontinue: false };
    let b = RcPacker::new(cfg(Width::W256, Alignment::DwordAligned, false)).unwrap().pack(&z).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(tu(&b[0], 12, 4), 0b0001);
    assert_eq!(tu(&b[0], 0, 12), 0);
}

#[test]
fn straddle_where_pg213_has_no_form_is_a_clear_error() {
    let st = |w, a, n| AxiConfig { width: w, align: a, straddle: true, straddle_tlps: n, parity: false };
    // No straddle form: CQ/CC/RQ below 512 bits, RC below 256 bits.
    for w in [Width::W64, Width::W128, Width::W256] {
        let c = st(w, Alignment::DwordAligned, 2);
        assert!(matches!(CqPacker::new(c), Err(Error::StraddleUnsupported(Interface::Cq))));
        assert!(matches!(CcUnpacker::new(c), Err(Error::StraddleUnsupported(Interface::Cc))));
        assert!(matches!(RqUnpacker::new(c), Err(Error::StraddleUnsupported(Interface::Rq))));
    }
    for w in [Width::W64, Width::W128] {
        assert!(matches!(RcUnpacker::new(st(w, Alignment::DwordAligned, 2)), Err(Error::StraddleUnsupported(Interface::Rc))));
    }
    // Address-aligned with straddle (S1) and a bad TLP count (S3).
    assert!(matches!(CqPacker::new(st(Width::W512, Alignment::AddressAligned, 2)), Err(Error::BadField(_))));
    assert!(matches!(RcPacker::new(st(Width::W256, Alignment::AddressAligned, 2)), Err(Error::BadField(_))));
    assert!(matches!(CqPacker::new(st(Width::W512, Alignment::DwordAligned, 4)), Err(Error::BadField(_))));
    assert!(matches!(RcPacker::new(st(Width::W256, Alignment::DwordAligned, 4)), Err(Error::BadField(_))));
    assert!(matches!(RcPacker::new(st(Width::W512, Alignment::DwordAligned, 3)), Err(Error::BadField(_))));
    // The supported forms construct.
    assert!(CqPacker::new(st(Width::W512, Alignment::DwordAligned, 2)).is_ok());
    assert!(RcPacker::new(st(Width::W256, Alignment::DwordAligned, 2)).is_ok());
    assert!(RcUnpacker::new(st(Width::W512, Alignment::DwordAligned, 4)).is_ok());
}

#[test]
fn malformed_beats_are_rejected() {
    let c = cfg(Width::W128, Alignment::DwordAligned, false);
    let mut u = CcUnpacker::new(c).unwrap();
    let good = Beat { tdata: vec![0, 0], tkeep: 0xF, tlast: false, tuser: vec![0] };
    let partial = Beat { tkeep: 0x7, ..good.clone() };
    assert!(matches!(u.push(&partial), Err(Error::BadBeat(_)))); // partial tkeep before tlast
    let hole = Beat { tkeep: 0b0101, tlast: true, ..good.clone() };
    assert!(matches!(u.push(&hole), Err(Error::BadBeat(_))));
    let short = Beat { tdata: vec![0], ..good.clone() };
    assert!(matches!(u.push(&short), Err(Error::BadBeat(_))));
    // state is reset after an error: a following good packet decodes
    let last = Beat { tkeep: 0x7, tlast: true, ..good.clone() };
    assert!(u.push(&last).unwrap().is_some());
}

#[test]
fn address_aligned_offset_and_dword_mode_offset_errors() {
    let rq = RqPacker::new(cfg(Width::W64, Alignment::AddressAligned, false)).unwrap();
    let it = RqItem { desc: [0, 0, mwr_dw2(1), 0], payload: vec![1], addr_offset: 2, ..RqItem::default() };
    assert_eq!(rq.pack(&it), Err(Error::OffsetOutOfRange));
    let rq = RqPacker::new(cfg(Width::W64, Alignment::DwordAligned, false)).unwrap();
    let it = RqItem { addr_offset: 1, ..it };
    assert_eq!(rq.pack(&it), Err(Error::OffsetOutOfRange));
    let big = RqItem { desc: [0; 4], payload: vec![0; 1025], ..RqItem::default() };
    assert!(rq.pack(&big).is_err());
}
