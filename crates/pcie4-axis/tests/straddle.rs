// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Straddle (STRADDLE.md): round trips of random item streams at every mode with the beat count compared against a greedy
//! minimum computed here (and, for short streams, against an exhaustive search), hand-derived beat vectors, malformed-beat
//! rejection in the unpackers, and CHK-TL positive/negative tests of the straddle rules.

use std::collections::{HashMap, HashSet};

use pcie4_axis::bits::{get_bits, set_bits};
use pcie4_axis::check::{AxisSample, Checker, CheckerConfig, Rule, Sideband};
use pcie4_axis::tuser::{field, tuser_width};
use pcie4_axis::{
    Alignment, AxiConfig, Beat, CcDesc, CcItem, CcPacker, CcUnpacker, CqItem, CqPacker, CqUnpacker, Error, Interface, RcDesc,
    RcItem, RcPacker, RcUnpacker, RequestType, RqItem, RqPacker, RqUnpacker, Tph, Width,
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

/// The straddle modes: interface, width, TLPs per beat.
const MODES: [(Interface, Width, u8); 6] = [
    (Interface::Cq, Width::W512, 2),
    (Interface::Cc, Width::W512, 2),
    (Interface::Rq, Width::W512, 2),
    (Interface::Rc, Width::W256, 2),
    (Interface::Rc, Width::W512, 2),
    (Interface::Rc, Width::W512, 4),
];

fn scfg(w: Width, n: u8, parity: bool) -> AxiConfig {
    AxiConfig { width: w, align: Alignment::DwordAligned, straddle: true, straddle_tlps: n, parity }
}

fn desc_len(i: Interface) -> usize {
    if matches!(i, Interface::Cq | Interface::Rq) { 4 } else { 3 }
}

fn dw(b: &Beat, j: usize) -> u32 {
    (b.tdata[j / 2] >> (32 * (j % 2))) as u32
}

fn tf(b: &Beat, i: Interface, w: Width, name: &str) -> u64 {
    let f = field(i, w, name).unwrap();
    get_bits(&b.tuser, f.lo, f.width)
}

fn set_tf(b: &mut Beat, i: Interface, w: Width, name: &str, v: u64) {
    let f = field(i, w, name).unwrap();
    set_bits(&mut b.tuser, f.lo, f.width, v);
}

// ------------------------------------------------------------------ independent placement oracle

#[derive(Clone, Copy)]
struct Mode {
    w: usize,
    gran: usize,
    max: usize,
    rc256: bool,
    pair: bool,
}

fn mode_of(i: Interface, w: Width, n: u8) -> Mode {
    let pair = matches!(i, Interface::Cq | Interface::Cc | Interface::Rq);
    Mode { w: w.dws(), gran: if pair { 8 } else { 4 }, max: usize::from(n), rc256: i == Interface::Rc && w == Width::W256, pair }
}

#[derive(Clone, Default)]
struct Sim {
    starts: HashMap<usize, usize>,
    ends: HashMap<usize, usize>,
    disc_end: HashSet<usize>,
    prev_end: Option<usize>,
}

impl Sim {
    fn can_start(&self, m: &Mode, s: usize, len: usize, disc: bool) -> bool {
        let (b, e, pos) = (s / m.w, s + len - 1, s % m.w);
        let eb = e / m.w;
        let n_start = self.starts.get(&b).copied().unwrap_or(0);
        if !s.is_multiple_of(m.gran) ||self.prev_end.is_some_and(|pe| s <= pe) {
            return false;
        }
        if n_start >= m.max || self.ends.get(&eb).copied().unwrap_or(0) >= m.max {
            return false;
        }
        if self.disc_end.contains(&b) || (disc && n_start > 0) {
            return false;
        }
        let prev_same_beat = self.prev_end.map(|pe| pe / m.w) == Some(b);
        let upper = (m.pair && pos == 8) || (m.rc256 && pos == 4);
        if upper && !prev_same_beat {
            return false;
        }
        !(m.rc256 && pos == 4 && eb == b && n_start == 0)
    }

    fn start(&mut self, m: &Mode, s: usize, len: usize, disc: bool) {
        let e = s + len - 1;
        *self.starts.entry(s / m.w).or_default() += 1;
        *self.ends.entry(e / m.w).or_default() += 1;
        if disc {
            self.disc_end.insert(e / m.w);
        }
        self.prev_end = Some(e);
    }
}

fn greedy_min(m: &Mode, items: &[(usize, bool)]) -> usize {
    let mut sim = Sim::default();
    for &(len, disc) in items {
        let mut s = sim.prev_end.map_or(0, |pe| (pe + 1).div_ceil(m.gran) * m.gran);
        while !sim.can_start(m, s, len, disc) {
            s += m.gran;
        }
        sim.start(m, s, len, disc);
    }
    sim.prev_end.map_or(0, |e| e / m.w + 1)
}

fn brute_min(m: &Mode, sim: &Sim, items: &[(usize, bool)], best: &mut usize) {
    let Some(&(len, disc)) = items.first() else {
        *best = (*best).min(sim.prev_end.map_or(0, |e| e / m.w + 1));
        return;
    };
    let lo = sim.prev_end.map_or(0, |pe| pe + 1);
    for s in (lo.div_ceil(m.gran) * m.gran..lo + 3 * m.w).step_by(m.gran) {
        if sim.can_start(m, s, len, disc) {
            if (s + len - 1) / m.w + 1 >= *best {
                continue;
            }
            let mut n = sim.clone();
            n.start(m, s, len, disc);
            brute_min(m, &n, &items[1..], best);
        }
    }
}

// ------------------------------------------------------------------ item generators

fn payload(rng: &mut Rng, n: usize) -> Vec<u32> {
    (0..n).map(|_| rng.next() as u32).collect()
}

fn plen(rng: &mut Rng, max: u64) -> usize {
    if rng.below(5) == 0 { 0 } else { 1 + rng.below(max) as usize }
}

fn gen_cq(rng: &mut Rng, maxlen: u64) -> CqItem {
    let n = plen(rng, maxlen);
    CqItem {
        desc: [rng.next() as u32, rng.next() as u32, rng.next() as u32, rng.next() as u32],
        payload: payload(rng, n),
        first_be: rng.below(16) as u8,
        last_be: rng.below(16) as u8,
        tph: (rng.below(2) == 0).then(|| Tph { ty: rng.below(4) as u8, st_tag: rng.next() as u8, indirect: false }),
        discontinue: rng.below(7) == 0,
    }
}

fn gen_cc(rng: &mut Rng, maxlen: u64) -> CcItem {
    let n = plen(rng, maxlen);
    CcItem { desc: [rng.next() as u32, rng.next() as u32, rng.next() as u32], payload: payload(rng, n), discontinue: rng.below(7) == 0 }
}

fn gen_rq(rng: &mut Rng, maxlen: u64) -> RqItem {
    let n = plen(rng, maxlen);
    RqItem {
        desc: [rng.next() as u32, rng.next() as u32, rng.next() as u32, rng.next() as u32],
        payload: payload(rng, n),
        first_be: rng.below(16) as u8,
        last_be: rng.below(16) as u8,
        addr_offset: 0,
        tph: (rng.below(2) == 0).then(|| Tph { ty: rng.below(4) as u8, st_tag: rng.next() as u8, indirect: rng.below(2) == 0 }),
        seq_num: rng.below(64) as u8,
        discontinue: rng.below(7) == 0,
    }
}

fn gen_rc(rng: &mut Rng, maxlen: u64) -> RcItem {
    let n = plen(rng, maxlen);
    let lower = if n == 0 { 0 } else { rng.below(4) as u32 };
    let d0 = (rng.next() as u32 & !0x1fff_0003) | (rng.below(4096) as u32) << 16 | lower;
    RcItem { desc: [d0, rng.next() as u32, rng.next() as u32], payload: payload(rng, n), payload_dw_offset: 0, discontinue: rng.below(7) == 0 }
}

macro_rules! rt_fns {
    ($pack:ident, $unpack:ident, $item:ty, $packer:ty, $unpacker:ty, $gen:ident, $iface:expr) => {
        fn $pack(c: AxiConfig, items: &[$item]) -> Vec<Beat> {
            <$packer>::new(c).unwrap().pack_stream(items).unwrap()
        }
        fn $unpack(c: AxiConfig, beats: &[Beat]) -> Vec<$item> {
            let mut u = <$unpacker>::new(c).unwrap();
            let mut out = Vec::new();
            for b in beats {
                out.extend(u.push_all(b).unwrap());
            }
            assert!(u.is_idle(), "a TLP is still open at the end of the stream");
            out
        }
    };
}
rt_fns!(pack_cq, unpack_cq, CqItem, CqPacker, CqUnpacker, gen_cq, Interface::Cq);
rt_fns!(pack_cc, unpack_cc, CcItem, CcPacker, CcUnpacker, gen_cc, Interface::Cc);
rt_fns!(pack_rq, unpack_rq, RqItem, RqPacker, RqUnpacker, gen_rq, Interface::Rq);
rt_fns!(pack_rc, unpack_rc, RcItem, RcPacker, RcUnpacker, gen_rc, Interface::Rc);

/// Round-trip one random stream; returns (beats, per-item (len, disc)).
fn roundtrip(iface: Interface, w: Width, n: u8, parity: bool, rng: &mut Rng, count: usize, maxlen: u64) -> (Vec<Beat>, Vec<(usize, bool)>) {
    let c = scfg(w, n, parity);
    macro_rules! go {
        ($gen:ident, $pack:ident, $unpack:ident) => {{
            let items: Vec<_> = (0..count).map(|_| $gen(rng, maxlen)).collect();
            let beats = $pack(c, &items);
            let got = $unpack(c, &beats);
            assert_eq!(got, items, "{iface:?} {w:?} x{n} round trip");
            let lens = items.iter().map(|it| (desc_len(iface) + it.payload.len(), it.discontinue)).collect();
            (beats, lens)
        }};
    }
    match iface {
        Interface::Cq => go!(gen_cq, pack_cq, unpack_cq),
        Interface::Cc => go!(gen_cc, pack_cc, unpack_cc),
        Interface::Rq => go!(gen_rq, pack_rq, unpack_rq),
        Interface::Rc => go!(gen_rc, pack_rc, unpack_rc),
    }
}

#[test]
fn random_streams_round_trip_in_the_greedy_minimum_beats() {
    let mut rng = Rng(0x5EED_1234_ABCD_0001);
    for (iface, w, n) in MODES {
        for parity in [false, true] {
            for round in 0..60 {
                let count = 1 + rng.below(24) as usize;
                let (beats, lens) = roundtrip(iface, w, n, parity, &mut rng, count, 64);
                let m = mode_of(iface, w, n);
                assert_eq!(beats.len(), greedy_min(&m, &lens), "{iface:?} {w:?} x{n} round {round}: beat count");
                for b in &beats {
                    assert!(!b.tlast, "tlast must stay 0 in straddle mode");
                    assert_eq!(b.tkeep, 0xffff_u32 >> (16 - w.dws()), "tkeep must be all ones");
                }
            }
        }
    }
}

#[test]
fn greedy_is_the_true_minimum_by_exhaustive_search() {
    let mut rng = Rng(0xC0FF_EE00_1234_0007);
    for (iface, w, n) in MODES {
        let m = mode_of(iface, w, n);
        for _ in 0..150 {
            let count = 1 + rng.below(5) as usize;
            let items: Vec<(usize, bool)> = (0..count)
                .map(|_| (desc_len(iface) + rng.below(21) as usize, rng.below(5) == 0))
                .collect();
            let mut best = usize::MAX;
            brute_min(&m, &Sim::default(), &items, &mut best);
            assert_eq!(greedy_min(&m, &items), best, "{iface:?} {w:?} x{n} {items:?}");
            // and the real packers agree with the oracle on exactly these lengths
            let c = scfg(w, n, false);
            let beats = match iface {
                Interface::Cq => pack_cq(c, &items.iter().map(|&(l, d)| CqItem { desc: [1; 4], payload: vec![7; l - 4], discontinue: d, ..CqItem::default() }).collect::<Vec<_>>()),
                Interface::Cc => pack_cc(c, &items.iter().map(|&(l, d)| CcItem { desc: [1; 3], payload: vec![7; l - 3], discontinue: d }).collect::<Vec<_>>()),
                Interface::Rq => pack_rq(c, &items.iter().map(|&(l, d)| RqItem { desc: [1; 4], payload: vec![7; l - 4], discontinue: d, ..RqItem::default() }).collect::<Vec<_>>()),
                Interface::Rc => pack_rc(c, &items.iter().map(|&(l, d)| RcItem { desc: [0, 1, 1], payload: vec![7; l - 3], discontinue: d, ..RcItem::default() }).collect::<Vec<_>>()),
            };
            assert_eq!(beats.len(), best, "{iface:?} {w:?} x{n} {items:?}: packer vs exhaustive minimum");
        }
    }
}

#[test]
fn long_random_streams_at_every_mode() {
    let mut rng = Rng(0x0BAD_CAFE_0000_0003);
    for (iface, w, n) in MODES {
        let (beats, lens) = roundtrip(iface, w, n, false, &mut rng, 400, 64);
        assert_eq!(beats.len(), greedy_min(&mode_of(iface, w, n), &lens));
    }
}

// ------------------------------------------------------------------ hand-derived vectors

fn cq_item(count_dw: usize, fbe: u8, seed: u32) -> CqItem {
    CqItem {
        desc: [seed, seed + 1, seed + 2, seed + 3],
        payload: (0..count_dw as u32).map(|i| seed * 100 + i).collect(),
        first_be: fbe,
        last_be: 0,
        ..CqItem::default()
    }
}

#[test]
fn cq_two_one_dw_tlps_share_one_beat() {
    let c = scfg(Width::W512, 2, false);
    let a = cq_item(1, 0xf, 10);
    let b = cq_item(1, 0x3, 20);
    let beats = pack_cq(c, &[a.clone(), b.clone()]);
    assert_eq!(beats.len(), 1);
    let (i, w) = (Interface::Cq, Width::W512);
    let bt = &beats[0];
    // A: DW 0..3 descriptor, DW 4 payload; B: DW 8..11 descriptor, DW 12 payload.
    assert_eq!([dw(bt, 0), dw(bt, 3), dw(bt, 4)], [10, 13, 1000]);
    assert_eq!([dw(bt, 8), dw(bt, 11), dw(bt, 12)], [20, 23, 2000]);
    assert_eq!((dw(bt, 5), dw(bt, 7), dw(bt, 13), dw(bt, 15)), (0, 0, 0, 0));
    assert_eq!(tf(bt, i, w, "is_sop"), 0b11);
    assert_eq!((tf(bt, i, w, "is_sop0_ptr"), tf(bt, i, w, "is_sop1_ptr")), (0b00, 0b10));
    assert_eq!(tf(bt, i, w, "is_eop"), 0b11);
    assert_eq!((tf(bt, i, w, "is_eop0_ptr"), tf(bt, i, w, "is_eop1_ptr")), (4, 12));
    assert_eq!(tf(bt, i, w, "first_be"), 0x3f);
    // byte_en covers payload DWs only: A's payload is DW 4 (first_be 0xf), B's is DW 12 (first_be 0x3)
    assert_eq!(tf(bt, i, w, "byte_en"), 0xf << 16 | 0x3 << 48);
    assert_eq!(bt.tkeep, 0xffff);
    assert!(!bt.tlast);
}

#[test]
fn cq_tlp_ending_in_the_lower_half_then_next_starts_in_the_upper_half() {
    let c = scfg(Width::W512, 2, false);
    let x = cq_item(16, 0xf, 1); // 20 DWs: beat 0 position 0 .. beat 1 position 3
    let y = cq_item(1, 0x5, 2); // starts in beat 1 at position 8
    let z = cq_item(1, 0x9, 3); // would start at 16 (next beat), lane 0
    let beats = pack_cq(c, &[x.clone(), y.clone(), z.clone()]);
    assert_eq!(beats.len(), 3);
    let (i, w) = (Interface::Cq, Width::W512);
    assert_eq!(tf(&beats[0], i, w, "is_sop"), 0b01);
    assert_eq!(tf(&beats[0], i, w, "is_eop"), 0);
    assert_eq!(tf(&beats[1], i, w, "is_sop"), 0b01);
    assert_eq!(tf(&beats[1], i, w, "is_sop0_ptr"), 0b10);
    assert_eq!(tf(&beats[1], i, w, "is_eop"), 0b11);
    assert_eq!((tf(&beats[1], i, w, "is_eop0_ptr"), tf(&beats[1], i, w, "is_eop1_ptr")), (3, 12));
    assert_eq!(tf(&beats[1], i, w, "first_be") & 0xf, 0x5, "Y is the first start of beat 1, so it uses slot 0");
    assert_eq!(dw(&beats[1], 8), 2);
    // Y ended at position 12 (upper half): Z cannot start at lane 32 of that beat and goes to the next beat.
    assert_eq!(tf(&beats[2], i, w, "is_sop0_ptr"), 0);
    assert_eq!(dw(&beats[2], 0), 3);
    let got = unpack_cq(c, &beats);
    assert_eq!(got, vec![x, y, z]);
}

#[test]
fn rc_four_tlps_in_one_512_beat() {
    let c = scfg(Width::W512, 4, false);
    let rc = |tag: u8, dc: usize| {
        let d = RcDesc { byte_count: (dc * 4) as u16, dword_count: dc as u16, request_completed: true, tag, ..RcDesc::default() };
        RcItem { desc: d.pack(), payload: (0..dc as u32).map(|k| u32::from(tag) << 8 | k).collect(), ..RcItem::default() }
    };
    let items: Vec<RcItem> = (1..=4).map(|t| rc(t, 1)).collect();
    let beats = pack_rc(c, &items);
    assert_eq!(beats.len(), 1);
    let (i, w) = (Interface::Rc, Width::W512);
    let b = &beats[0];
    assert_eq!(tf(b, i, w, "is_sop"), 0b1111);
    assert_eq!(tf(b, i, w, "is_eop"), 0b1111);
    let sop: Vec<u64> = (0..4).map(|k| tf(b, i, w, &format!("is_sop{k}_ptr"))).collect();
    let eop: Vec<u64> = (0..4).map(|k| tf(b, i, w, &format!("is_eop{k}_ptr"))).collect();
    assert_eq!(sop, [0, 1, 2, 3]);
    assert_eq!(eop, [3, 7, 11, 15]);
    assert_eq!(dw(b, 3), 0x0100);
    assert_eq!(dw(b, 15), 0x0400);
    assert_eq!(tf(b, i, w, "byte_en"), 0xf << 12 | 0xf << 28 | 0xf << 44 | 0xf << 60);
    assert_eq!(unpack_rc(c, &beats), items);
    // Descriptor-only completions (3 DWs): four of them also fit one beat; ends at 2, 6, 10, 14 (the range minima).
    let bare: Vec<RcItem> = (1..=4).map(|t| rc(t, 0)).collect();
    let beats = pack_rc(c, &bare);
    assert_eq!(beats.len(), 1);
    let eop: Vec<u64> = (0..4).map(|k| tf(&beats[0], i, w, &format!("is_eop{k}_ptr"))).collect();
    assert_eq!(eop, [2, 6, 10, 14]);
    // A fifth does not: the 2-TLP mode splits four into two beats.
    let two = pack_rc(scfg(Width::W512, 2, false), &bare);
    assert_eq!(two.len(), 2);
}

#[test]
fn rc_256_two_tlps_in_one_beat_and_the_is_eof_1_literal_rule() {
    let c = scfg(Width::W256, 2, false);
    let (i, w) = (Interface::Rc, Width::W256);
    let d = |tag: u8, dc: usize| {
        RcDesc { byte_count: (dc * 4) as u16, dword_count: dc as u16, request_completed: true, tag, ..RcDesc::default() }.pack()
    };
    let a = RcItem { desc: d(1, 1), payload: vec![0xa1], ..RcItem::default() };
    let b = RcItem { desc: d(2, 1), payload: vec![0xb2], ..RcItem::default() };
    let beats = pack_rc(c, &[a.clone(), b.clone()]);
    assert_eq!(beats.len(), 1);
    let t = &beats[0];
    assert_eq!((tf(t, i, w, "is_sof_0"), tf(t, i, w, "is_sof_1")), (1, 1));
    assert_eq!((tf(t, i, w, "is_eof_0"), tf(t, i, w, "is_eof_1")), (1 | 3 << 1, 1 | 7 << 1));
    assert_eq!((dw(t, 3), dw(t, 7)), (0xa1, 0xb2));
    assert_eq!(unpack_rc(c, &beats), vec![a.clone(), b.clone()]);
    // X (7 DWs, 0..6) leaves no room behind it in the beat: Y (4 DWs) starts at lane 0 of the next beat.
    let x = RcItem { desc: d(3, 4), payload: vec![1, 2, 3, 4], ..RcItem::default() };
    let y = RcItem { desc: d(4, 1), payload: vec![9], ..RcItem::default() };
    let beats = pack_rc(c, &[x.clone(), y.clone()]);
    assert_eq!(beats.len(), 2);
    // X3 (3 DWs, 0..2) ends in the lower half and started in this beat: Y is the second start (lane 16) and may end at 7.
    let x3 = RcItem { desc: d(5, 0), payload: vec![], ..RcItem::default() };
    let beats = pack_rc(c, &[x3.clone(), y.clone()]);
    assert_eq!(beats.len(), 1);
    // After a continuing TLP: P (10 DWs) ends in beat 1 at position 1; Y at lane 16 would be flagged on is_sof_0 only and
    // end at 7 in that beat, which the literal is_eof_1 rule forbids, so it takes beat 2.
    let p = RcItem { desc: d(6, 7), payload: vec![5; 7], ..RcItem::default() }; // 10 DWs
    let beats = pack_rc(c, &[p.clone(), y.clone()]);
    assert_eq!(beats.len(), 3);
    assert_eq!(tf(&beats[2], i, w, "is_sof_0"), 1);
    assert_eq!(dw(&beats[2], 0), y.desc[0]);
    assert_eq!(unpack_rc(c, &beats), vec![p, y]);
}

// ------------------------------------------------------------------ Figure 1 acceptance vector (RC 512, 4 TLPs)

struct FigBuilder {
    beats: Vec<Beat>,
    stream: Vec<u32>,
    be: Vec<u8>,
    sops: Vec<Vec<usize>>,
    eops: Vec<Vec<usize>>,
}

fn figure1() -> (Vec<Beat>, Vec<RcItem>) {
    let (i, w) = (Interface::Rc, Width::W512);
    let mut fb = FigBuilder { beats: vec![], stream: vec![0; 5 * 16], be: vec![0; 5 * 16], sops: vec![vec![]; 5], eops: vec![vec![]; 5] };
    let mut items = Vec::new();
    // (start position in the stream, payload DWs); beat b spans [16b, 16b+16)
    let tlps: [(usize, usize); 10] = [
        (0, 16),        // COMPL 1: beat 1 pos 0 .. beat 2 pos 2
        (16 * 2 + 8, 0), // COMPL 3: beat 3 pos 8..10
        (16 * 2 + 12, 2), // COMPL 4: beat 3 pos 12 .. beat 4 pos 0
        (16 * 3 + 4, 0), // COMPL 5
        (16 * 3 + 8, 0), // COMPL 6
        (16 * 3 + 12, 0), // COMPL 7
        (16 * 4, 1),    // COMPL 8..11
        (16 * 4 + 4, 1),
        (16 * 4 + 8, 1),
        (16 * 4 + 12, 1),
    ];
    for (k, &(s, n)) in tlps.iter().enumerate() {
        let d = RcDesc { byte_count: (n * 4).max(4) as u16, dword_count: n as u16, request_completed: true, tag: k as u8 + 1, ..RcDesc::default() };
        let item = RcItem { desc: d.pack(), payload: (0..n as u32).map(|j| (k as u32) << 16 | j).collect(), ..RcItem::default() };
        let all: Vec<u32> = item.desc.iter().chain(item.payload.iter()).copied().collect();
        for (j, v) in all.iter().enumerate() {
            fb.stream[s + j] = *v;
            if j >= 3 {
                fb.be[s + j] = 0xf;
            }
        }
        let e = s + all.len() - 1;
        fb.sops[s / 16].push(s % 16);
        fb.eops[e / 16].push(e % 16);
        items.push(item);
    }
    for b in 0..5 {
        let mut beat = Beat { tdata: vec![0; 8], tkeep: 0xffff, tlast: false, tuser: vec![0; tuser_width(i, w).div_ceil(64)] };
        let mut be = 0u64;
        for j in 0..16 {
            beat.tdata[j / 2] |= u64::from(fb.stream[16 * b + j]) << (32 * (j % 2));
            be |= u64::from(fb.be[16 * b + j]) << (4 * j);
        }
        set_tf(&mut beat, i, w, "byte_en", be);
        set_tf(&mut beat, i, w, "is_sop", (1 << fb.sops[b].len()) - 1);
        set_tf(&mut beat, i, w, "is_eop", (1 << fb.eops[b].len()) - 1);
        for (k, p) in fb.sops[b].iter().enumerate() {
            set_tf(&mut beat, i, w, &format!("is_sop{k}_ptr"), (*p / 4) as u64);
        }
        for (k, p) in fb.eops[b].iter().enumerate() {
            set_tf(&mut beat, i, w, &format!("is_eop{k}_ptr"), *p as u64);
        }
        fb.beats.push(beat);
    }
    (fb.beats, items)
}

#[test]
fn figure_1_beats_decode_and_pass_the_checker() {
    let (beats, items) = figure1();
    let c = scfg(Width::W512, 4, false);
    assert_eq!(unpack_rc(c, &beats), items);
    let cc = rc_checker_cfg(c);
    let chk = feed(cc, Interface::Rc, &beats);
    assert!(chk.violations().is_empty(), "{}\n{:#?}", chk.summary(), chk.violations());
    // Beat 4 carries three new TLPs and four ends; beat 5 all four starts and ends (the figure's description).
    assert_eq!((tf(&beats[3], Interface::Rc, Width::W512, "is_sop"), tf(&beats[3], Interface::Rc, Width::W512, "is_eop")), (0b111, 0b1111));
    assert_eq!((tf(&beats[4], Interface::Rc, Width::W512, "is_sop"), tf(&beats[4], Interface::Rc, Width::W512, "is_eop")), (0b1111, 0b1111));
}

// ------------------------------------------------------------------ checker harness

fn rc_checker_cfg(rc: AxiConfig) -> CheckerConfig {
    let p = scfg(Width::W512, 2, false);
    CheckerConfig { cq: p, cc: p, rq: p, rc, client_tags: false }
}

fn feed(cfg: CheckerConfig, iface: Interface, beats: &[Beat]) -> Checker {
    let mut c = Checker::with_config(cfg).unwrap();
    let side = Sideband { pcie_cq_np_req: 3, cfg_max_payload: 3, cfg_max_read_req: 5, ..Sideband::default() };
    let step = |c: &mut Checker, f: &dyn Fn(&mut pcie4_axis::check::Sample)| {
        let mut s = c.idle_sample();
        s.side = side;
        f(&mut s);
        c.sample(&s);
    };
    for _ in 0..4 {
        step(&mut c, &|_| {});
    }
    for b in beats {
        step(&mut c, &|s| *s.axis_mut(iface) = AxisSample::with_beat(b, true));
    }
    for _ in 0..2 {
        step(&mut c, &|_| {});
    }
    c.finish();
    c
}

fn rules(c: &Checker) -> std::collections::BTreeSet<Rule> {
    c.violations().iter().map(|v| v.rule).collect()
}

fn cfg_for(iface: Interface, w: Width, n: u8) -> CheckerConfig {
    let p = scfg(Width::W512, 2, false);
    let mut cc = CheckerConfig { cq: p, cc: p, rq: p, rc: p, client_tags: false };
    if iface == Interface::Rc {
        cc.rc = scfg(w, n, false);
    }
    cc
}

// Valid-item streams per interface.

fn req_desc(rt: RequestType, addr: u64, count: usize, tag: u8) -> [u32; 4] {
    [addr as u32 & !3, (addr >> 32) as u32, count as u32 | u32::from(rt.bits()) << 11 | 0x0100 << 16, u32::from(tag)]
}

fn valid_cq(rng: &mut Rng, k: usize) -> CqItem {
    let n = 1 + rng.below(40) as usize;
    let (f, l) = if n == 1 { (0xf, 0) } else { (0xf, 0xf) };
    match rng.below(3) {
        0 => CqItem { desc: req_desc(RequestType::MemRead, 0x1000, n, 0), first_be: f, last_be: l, ..CqItem::default() },
        _ => CqItem {
            desc: req_desc(RequestType::MemWrite, 0x1000 + 4 * (k as u64 % 5), n, 0),
            payload: payload(rng, n),
            first_be: f,
            last_be: l,
            tph: k.is_multiple_of(3).then_some(Tph { ty: 1, st_tag: k as u8, indirect: false }),
            discontinue: rng.below(8) == 0,
        },
    }
}

fn valid_cc(rng: &mut Rng, k: usize) -> CcItem {
    let n = rng.below(40) as usize;
    let d = CcDesc { byte_count: (n.max(1) * 4) as u16, dword_count: n as u16, requester_id: 0x0100, tag: k as u8, ..CcDesc::default() };
    CcItem { desc: d.pack(), payload: payload(rng, n), discontinue: rng.below(8) == 0 }
}

fn valid_rq(rng: &mut Rng, k: usize) -> RqItem {
    let n = 1 + rng.below(40) as usize;
    let (f, l) = if n == 1 { (0xf, 0) } else { (0xf, 0xf) };
    if rng.below(3) == 0 {
        RqItem { desc: req_desc(RequestType::MemRead, 0x2000, n, k as u8), first_be: f, last_be: l, ..RqItem::default() }
    } else {
        RqItem {
            desc: req_desc(RequestType::MemWrite, 0x2000, n, 0),
            payload: payload(rng, n),
            first_be: f,
            last_be: l,
            seq_num: (k % 60) as u8,
            tph: k.is_multiple_of(4).then_some(Tph { ty: 2, st_tag: 5, indirect: true }),
            // RQ discontinue is invalid in the TLP's first beat: only long writes (they span two beats), see S14
            discontinue: n > 33 && rng.below(3) == 0,
            ..RqItem::default()
        }
    }
}

fn valid_rc(rng: &mut Rng, k: usize) -> RcItem {
    let n = rng.below(40) as usize;
    let d = RcDesc {
        byte_count: (n.max(1) * 4) as u16,
        dword_count: n as u16,
        request_completed: true,
        requester_id: 0x0100,
        tag: k as u8,
        ..RcDesc::default()
    };
    RcItem { desc: d.pack(), payload: payload(rng, n), discontinue: n > 0 && rng.below(8) == 0, ..RcItem::default() }
}

#[test]
fn checker_accepts_valid_straddled_streams_at_every_mode() {
    for (iface, w, n) in MODES {
        for parity in [false, true] {
            let mut rng = Rng(0xFACE_0000 + u64::from(n) + w.bits() as u64);
            let c = scfg(w, n, parity);
            let mut cc = cfg_for(iface, w, n);
            match iface {
                Interface::Cq => cc.cq = c,
                Interface::Cc => cc.cc = c,
                Interface::Rq => cc.rq = c,
                Interface::Rc => cc.rc = c,
            }
            let beats = match iface {
                Interface::Cq => pack_cq(c, &(0..60).map(|k| valid_cq(&mut rng, k)).collect::<Vec<_>>()),
                Interface::Cc => pack_cc(c, &(0..60).map(|k| valid_cc(&mut rng, k)).collect::<Vec<_>>()),
                Interface::Rq => pack_rq(c, &(0..60).map(|k| valid_rq(&mut rng, k)).collect::<Vec<_>>()),
                Interface::Rc => pack_rc(c, &(0..60).map(|k| valid_rc(&mut rng, k)).collect::<Vec<_>>()),
            };
            assert!(beats.len() > 20);
            let chk = feed(cc, iface, &beats);
            assert!(chk.violations().is_empty(), "{iface:?} {w:?} x{n} parity {parity}: {}\n{:#?}", chk.summary(), &chk.violations()[..chk.violations().len().min(4)]);
        }
    }
}

// ------------------------------------------------------------------ malformed beats

fn two_cq() -> (AxiConfig, Vec<Beat>) {
    let c = scfg(Width::W512, 2, false);
    let beats = pack_cq(c, &[cq_item(16, 0xf, 1), cq_item(1, 0x5, 2)]); // beat 0: start; beat 1: end(3) + start(8) + end(12)
    assert_eq!(beats.len(), 2);
    (c, beats)
}

fn push_cq(c: AxiConfig, beats: &[Beat]) -> Result<Vec<CqItem>, Error> {
    let mut u = CqUnpacker::new(c).unwrap();
    let mut out = Vec::new();
    for b in beats {
        out.extend(u.push_all(b)?);
    }
    Ok(out)
}

fn bad_reason(r: Result<Vec<CqItem>, Error>) -> &'static str {
    match r {
        Err(Error::BadBeat(m)) => m,
        other => panic!("expected BadBeat, got {other:?}"),
    }
}

#[test]
fn unpackers_reject_malformed_pointer_combinations() {
    let (c, good) = two_cq();
    let (i, w) = (Interface::Cq, Width::W512);
    assert!(push_cq(c, &good).is_ok());
    let edit = |f: &dyn Fn(&mut Vec<Beat>)| {
        let mut b = good.clone();
        f(&mut b);
        bad_reason(push_cq(c, &b))
    };
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_sop", 0b10)).contains("is_sop"));
    assert!(edit(&|b| set_tf(&mut b[0], i, w, "is_sop0_ptr", 0b01)).contains("reserved"));
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_sop0_ptr", 0b00)).contains("inside the previous"), "lane-0 start while X is open");
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_eop1_ptr", 9)).contains("minimum"));
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_eop1_ptr", 3)).contains("minimum"));
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_eop", 0b10)).contains("is_eop"));
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_eop0_ptr", 12)).contains("ascend"));
    // the lower-half end is X's; the second end (position 12) then finds nothing open
    assert!(edit(&|b| set_tf(&mut b[1], i, w, "is_sop", 0b00)).contains("none is open"));
    // a start while the previous TLP is open
    assert!(edit(&|b| {
        set_tf(&mut b[1], i, w, "is_sop", 0b11);
        set_tf(&mut b[1], i, w, "is_sop0_ptr", 0);
        set_tf(&mut b[1], i, w, "is_sop1_ptr", 2);
    })
    .contains("inside the previous"));
    // an end where no TLP is open (beat 0 has X open from position 0; ending at 0.. then ending again)
    assert!(edit(&|b| {
        set_tf(&mut b[0], i, w, "is_eop", 0b11);
        set_tf(&mut b[0], i, w, "is_eop0_ptr", 4);
        set_tf(&mut b[0], i, w, "is_eop1_ptr", 12);
    })
    .contains("none is open"));
    // discontinue where nothing ends is malformed
    assert!(edit(&|b| set_tf(&mut b[0], i, w, "discontinue", 1)).contains("discontinue"));
    // discontinue on the last TLP to end in a beat (here Y, which also started in it) is legal and marks Y only (S14)
    let mut b = good.clone();
    set_tf(&mut b[1], i, w, "discontinue", 1);
    let got = push_cq(c, &b).unwrap();
    assert_eq!((got[0].discontinue, got[1].discontinue), (false, true));
    // tkeep / tlast on a core-driven stream
    assert!(edit(&|b| b[0].tkeep = 0x7fff).contains("tkeep"));
    assert!(edit(&|b| b[0].tlast = true).contains("tkeep"));
}

#[test]
fn rc_marker_reservations_and_limits_are_rejected() {
    let c4 = scfg(Width::W512, 4, false);
    let c2 = scfg(Width::W512, 2, false);
    let (i, w) = (Interface::Rc, Width::W512);
    let d = |tag: u8| RcDesc { byte_count: 4, dword_count: 1, request_completed: true, tag, ..RcDesc::default() }.pack();
    let items: Vec<RcItem> = (0..4).map(|t| RcItem { desc: d(t), payload: vec![1], ..RcItem::default() }).collect();
    let good = pack_rc(c4, &items);
    let run = |c: AxiConfig, b: &[Beat]| {
        let mut u = RcUnpacker::new(c).unwrap();
        b.iter().map(|x| u.push_all(x)).collect::<Result<Vec<_>, _>>().map(|v| v.concat())
    };
    assert_eq!(run(c4, &good).unwrap(), items);
    let msg = |c: AxiConfig, f: &dyn Fn(&mut Beat)| {
        let mut b = good.clone();
        f(&mut b[0]);
        match run(c, &b) {
            Err(Error::BadBeat(m)) => m,
            o => panic!("{o:?}"),
        }
    };
    assert!(msg(c4, &|b| set_tf(b, i, w, "is_sop", 0b0101)).contains("is_sop"));
    assert!(msg(c4, &|b| set_tf(b, i, w, "is_sop1_ptr", 0)).contains("minimum"));
    assert!(msg(c4, &|b| set_tf(b, i, w, "is_sop3_ptr", 2)).contains("minimum"));
    assert!(msg(c4, &|b| set_tf(b, i, w, "is_eop1_ptr", 5)).contains("minimum"));
    assert!(msg(c4, &|b| set_tf(b, i, w, "is_eop3_ptr", 13)).contains("minimum"));
    // four starts are fine for the 4-TLP mode but not for the 2-TLP mode
    assert!(msg(c2, &|_| {}).contains("more TLP starts"));
}

// ------------------------------------------------------------------ checker negatives, one per rule

/// A valid two-beat RC 512 straddle stream with an RC descriptor set that passes the packet rules, broken by `f` on beat 1.
fn rc_two_beats() -> Vec<Beat> {
    let c = scfg(Width::W512, 4, false);
    let d = |tag: u8, n: usize| RcDesc { byte_count: (n * 4).max(4) as u16, dword_count: n as u16, request_completed: true, tag, ..RcDesc::default() }.pack();
    let a = RcItem { desc: d(1, 20), payload: vec![1; 20], ..RcItem::default() }; // 23 DWs: beat 0 pos 0 .. beat 1 pos 6
    let b = RcItem { desc: d(2, 10), payload: vec![2; 10], ..RcItem::default() }; // beat 1 pos 8 .. beat 2 pos 4
    let beats = pack_rc(c, &[a, b]);
    assert_eq!(beats.len(), 3);
    beats
}

fn neg(iface: Interface, w: Width, n: u8, beats: Vec<Beat>, want: Rule) {
    let chk = feed(cfg_for(iface, w, n), iface, &beats);
    assert!(rules(&chk).contains(&want), "want {want:?}: {}\n{:#?}", chk.summary(), chk.violations());
    assert_eq!(rules(&chk).len(), 1, "{}\n{:#?}", chk.summary(), chk.violations());
}

#[test]
fn rc_baseline_is_clean() {
    let chk = feed(cfg_for(Interface::Rc, Width::W512, 4), Interface::Rc, &rc_two_beats());
    assert!(chk.violations().is_empty(), "{:#?}", chk.violations());
}

#[test]
fn neg_straddle_tkeep_tlast() {
    let mut b = rc_two_beats();
    b[0].tlast = true;
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleTkeepTlast);
}

#[test]
fn neg_straddle_sop_encoding() {
    let mut b = rc_two_beats();
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_sop", 0b10);
    // the stray start flag is also a count mismatch for the stream; the rule under test fires first and alone
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleSopEncoding);
}

#[test]
fn neg_straddle_eop_encoding() {
    let mut b = rc_two_beats();
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_eop", 0b1010);
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleEopEncoding);
}

#[test]
fn neg_straddle_sop_pointer() {
    let mut b = rc_two_beats();
    // slot 0 of beat 1 is the start at position 8; an RC start pointer is any of 0..3, but ascending is required with two starts
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_sop", 0b11);
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_sop0_ptr", 2);
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_sop1_ptr", 2);
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleSopPointer);
}

#[test]
fn neg_straddle_eop_pointer() {
    let mut b = rc_two_beats();
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_eop", 0b11);
    set_tf(&mut b[1], Interface::Rc, Width::W512, "is_eop1_ptr", 5); // second end below its minimum 6
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleEopPointer);
}

#[test]
fn neg_straddle_upper_start() {
    // CQ: a TLP at lane 32 with no end in the lower half of the beat
    let c = scfg(Width::W512, 2, false);
    let mut b = pack_cq(c, &[cq_item(20, 0xf, 1), cq_item(1, 0x5, 2)]); // beat 0: X; beat 1: X ends at 7 (4+20=24 DWs), Y at 8
    assert_eq!(b.len(), 2);
    set_tf(&mut b[1], Interface::Cq, Width::W512, "is_eop", 0b01);
    set_tf(&mut b[1], Interface::Cq, Width::W512, "is_eop0_ptr", 12);
    neg_cq(b, Rule::StraddleUpperStart);
}

fn neg_cq(b: Vec<Beat>, want: Rule) {
    let chk = feed(cfg_for(Interface::Cq, Width::W512, 2), Interface::Cq, &b);
    assert!(rules(&chk).contains(&want), "want {want:?}: {}\n{:#?}", chk.summary(), chk.violations());
    assert_eq!(rules(&chk).len(), 1, "{}\n{:#?}", chk.summary(), chk.violations());
}

#[test]
fn neg_straddle_order() {
    let mut b = rc_two_beats();
    // beat 2 ends B at position 4; a second end at position 8 finds nothing open
    set_tf(&mut b[2], Interface::Rc, Width::W512, "is_eop", 0b11);
    set_tf(&mut b[2], Interface::Rc, Width::W512, "is_eop1_ptr", 8);
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleOrder);
}

#[test]
fn neg_straddle_count() {
    let c = scfg(Width::W512, 4, false);
    let d = |tag: u8| RcDesc { byte_count: 4, dword_count: 1, request_completed: true, tag, ..RcDesc::default() }.pack();
    let items: Vec<RcItem> = (0..4).map(|t| RcItem { desc: d(t), payload: vec![1], ..RcItem::default() }).collect();
    let beats = pack_rc(c, &items);
    neg(Interface::Rc, Width::W512, 2, beats, Rule::StraddleCount);
}

#[test]
fn neg_straddle_discontinue() {
    let mut b = rc_two_beats();
    set_tf(&mut b[1], Interface::Rc, Width::W512, "discontinue", 1); // beat 1 ends A (pos 6) and B starts at 8 after it
    neg(Interface::Rc, Width::W512, 4, b, Rule::StraddleDiscontinue);
}

#[test]
fn neg_tag_vld1_without_straddle() {
    // RQ straddle off: both tags valid at once is forbidden
    let p = AxiConfig { width: Width::W512, align: Alignment::DwordAligned, straddle: false, straddle_tlps: 2, parity: false };
    let mut c = Checker::with_config(CheckerConfig { cq: p, cc: p, rq: p, rc: p, client_tags: false }).unwrap();
    let mut s = c.idle_sample();
    s.side.pcie_rq_tag_vld0 = true;
    s.side.pcie_rq_tag_vld1 = true;
    s.side.pcie_rq_tag0 = 1;
    s.side.pcie_rq_tag1 = 2;
    c.sample(&s);
    assert_eq!(rules(&c), [Rule::TagVld1WithoutStraddle].into());
    // with RQ straddle on it is the normal two-tag report
    let q = scfg(Width::W512, 2, false);
    let mut c = Checker::with_config(CheckerConfig { cq: q, cc: q, rq: q, rc: q, client_tags: false }).unwrap();
    c.sample(&s);
    assert!(c.violations().is_empty());
}

#[test]
fn straddled_second_tlp_sequence_number_and_tags_are_tracked() {
    // Two posted writes in one beat: the second one's sequence number comes from seq_num1 and must be reported by the core.
    let c = scfg(Width::W512, 2, false);
    let mk = |seq: u8| RqItem { desc: req_desc(RequestType::MemWrite, 0x2000, 1, 0), payload: vec![1], first_be: 0xf, last_be: 0, seq_num: seq, ..RqItem::default() };
    let beats = pack_rq(c, &[mk(5), mk(9)]);
    assert_eq!(beats.len(), 1);
    assert_eq!(tf(&beats[0], Interface::Rq, Width::W512, "seq_num0"), 5);
    assert_eq!(tf(&beats[0], Interface::Rq, Width::W512, "seq_num1"), 9);
    let mut ck = Checker::with_config(cfg_for(Interface::Rq, Width::W512, 2)).unwrap();
    let mut s = ck.idle_sample();
    s.rq = AxisSample::with_beat(&beats[0], true);
    ck.sample(&s);
    for n in [5u8, 9] {
        let mut s = ck.idle_sample();
        s.side.pcie_rq_seq_num_vld0 = true;
        s.side.pcie_rq_seq_num0 = n;
        ck.sample(&s);
    }
    assert!(ck.violations().is_empty(), "{:#?}", ck.violations());
    // reporting 9 twice: the second TLP's number was only issued once
    let mut s = ck.idle_sample();
    s.side.pcie_rq_seq_num_vld0 = true;
    s.side.pcie_rq_seq_num0 = 9;
    ck.sample(&s);
    assert_eq!(rules(&ck), [Rule::SeqNumUnissued].into());
}

#[test]
fn per_tlp_payload_length_is_checked_across_straddled_beats() {
    // a CC TLP whose dword count says 20 but which carries 19 payload DWs
    let c = scfg(Width::W512, 2, false);
    let d = CcDesc { byte_count: 80, dword_count: 20, requester_id: 0x0100, tag: 1, ..CcDesc::default() };
    let good = CcItem { desc: d.pack(), payload: vec![3; 20], discontinue: false };
    let bad = CcItem { desc: d.pack(), payload: vec![3; 19], discontinue: false };
    let tail = CcItem { desc: CcDesc { byte_count: 4, dword_count: 1, requester_id: 0x0100, tag: 2, ..CcDesc::default() }.pack(), payload: vec![4], discontinue: false };
    let ok = feed(cfg_for(Interface::Cc, Width::W512, 2), Interface::Cc, &pack_cc(c, &[good.clone(), tail.clone()]));
    assert!(ok.violations().is_empty(), "{:#?}", ok.violations());
    let ko = feed(cfg_for(Interface::Cc, Width::W512, 2), Interface::Cc, &pack_cc(c, &[bad, tail]));
    assert_eq!(rules(&ko), [Rule::LengthMismatch].into(), "{:#?}", ko.violations());
}

// ------------------------------------------------------------------ straddle-path rules (mutation report docs/ref/pcie-tl/mutation-report.md)

fn straddle_rq(item: RqItem, parity: bool) -> Vec<Beat> {
    RqPacker::new(scfg(Width::W512, 2, parity)).unwrap().pack(&item).unwrap()
}

#[test]
fn straddle_rq_addr_offset_must_be_zero() {
    let item = RqItem { desc: req_desc(RequestType::MemRead, 0x2000, 4, 1), first_be: 0xf, last_be: 0xf, ..RqItem::default() };
    let good = straddle_rq(item.clone(), false);
    assert!(feed(cfg_for(Interface::Rq, Width::W512, 2), Interface::Rq, &good).violations().is_empty());
    let mut b = good;
    set_tf(&mut b[0], Interface::Rq, Width::W512, "addr_offset", 1);
    let chk = feed(cfg_for(Interface::Rq, Width::W512, 2), Interface::Rq, &b);
    assert!(rules(&chk).contains(&Rule::AddrOffsetRange), "{:#?}", chk.violations());
}

#[test]
fn straddle_parity_bit_is_checked() {
    let p = scfg(Width::W512, 2, true);
    let cfg = CheckerConfig { cq: p, cc: p, rq: p, rc: p, client_tags: false };
    let item = CqItem { desc: req_desc(RequestType::MemWrite, 0x1000, 4, 0), payload: vec![1, 2, 3, 4], first_be: 0xf, last_be: 0xf, ..CqItem::default() };
    let good = CqPacker::new(p).unwrap().pack(&item).unwrap();
    let chk = feed(cfg, Interface::Cq, &good);
    assert!(chk.violations().is_empty(), "{:#?}", chk.violations());
    let mut b = good;
    let old = tf(&b[0], Interface::Cq, Width::W512, "parity");
    set_tf(&mut b[0], Interface::Cq, Width::W512, "parity", old ^ 1);
    let chk = feed(cfg, Interface::Cq, &b);
    assert!(rules(&chk).contains(&Rule::ParityError), "{:#?}", chk.violations());
}

#[test]
fn straddle_rq_discontinue_in_the_only_beat_is_flagged() {
    let item = |disc: bool| RqItem {
        desc: req_desc(RequestType::MemWrite, 0x2000, 4, 0),
        payload: vec![1, 2, 3, 4],
        first_be: 0xf,
        last_be: 0xf,
        discontinue: disc,
        ..RqItem::default()
    };
    let chk = feed(cfg_for(Interface::Rq, Width::W512, 2), Interface::Rq, &straddle_rq(item(true), false));
    assert!(rules(&chk).contains(&Rule::RqDiscontinueFirstBeat), "{:#?}", chk.violations());
    let chk = feed(cfg_for(Interface::Rq, Width::W512, 2), Interface::Rq, &straddle_rq(item(false), false));
    assert!(!rules(&chk).contains(&Rule::RqDiscontinueFirstBeat), "{:#?}", chk.violations());
    // a CQ discontinue (the completer side) in a single beat is not this rule's business
    let p = scfg(Width::W512, 2, false);
    let cq = CqItem {
        desc: req_desc(RequestType::MemWrite, 0x1000, 4, 0),
        payload: vec![1, 2, 3, 4],
        first_be: 0xf,
        last_be: 0xf,
        discontinue: true,
        ..CqItem::default()
    };
    let b = CqPacker::new(p).unwrap().pack(&cq).unwrap();
    let chk = feed(cfg_for(Interface::Cq, Width::W512, 2), Interface::Cq, &b);
    assert!(!rules(&chk).contains(&Rule::RqDiscontinueFirstBeat), "{:#?}", chk.violations());
}
