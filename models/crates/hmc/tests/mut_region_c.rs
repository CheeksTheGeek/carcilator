// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that kill the region-mode mutation survivors of pkt.rs, phy.rs and chk.rs (lane hmcsurvC).
//! pkt.rs: bit-exact field positions of the packet header and tail (HMC 2.1 Figures 15 .. 18, Tables 12 .. 15; revision 1.1 layout: docs/ref/hmc/README.md section 2).
//! phy.rs: line-level known answers (Table 3 serialization, Table 6 scrambler, Table 7 TS1 characters, Lane Run Length Limitation) with a scrambler written independently of `Tx`.
//! chk.rs: rule-boundary tests (section at the end).
mod common;
use hmc::phy::{self, LANES, LineChk, Lfsr, Poly, Tx, UIS, lane_bit, pack, poly, ts1_lane_field};
use hmc::pkt::{Flit, Packet, Rev, rtc_code_for};
use hmc::rules::Rule;

// ======================================================================== pkt.rs
fn blank(rev: Rev) -> Packet {
    Packet { rev, hdr: 0, data: vec![], tail: 0 }
}

type WordSel = fn(&mut Packet) -> &mut u64;
type Setter = fn(&mut Packet, u64);
type Getter = fn(&Packet) -> u64;
/// (name, revision, in the tail, lowest bit, width, setter, getter)
type Field = (&'static str, Rev, bool, u32, u32, Setter, Getter);

fn fields() -> Vec<Field> {
    let v21 = Rev::V2_1;
    let v11 = Rev::V1_1;
    vec![
        // request / response header, Tables 12 / 14: CMD[6:0], LNG[11:7], TAG[22:12], ADRS[57:24], CUB[63:61], AF[33], SLID[41:39]
        ("cmd 2.1", v21, false, 0, 7, |p, v| p.set_cmd(v as u8), |p| p.cmd() as u64),
        ("tag 2.1", v21, false, 12, 11, |p, v| p.set_tag(v as u16), |p| p.tag() as u64),
        ("adrs", v21, false, 24, 34, |p, v| p.set_adrs(v), |p| p.adrs()),
        ("adrs 1.1", v11, false, 24, 34, |p, v| p.set_adrs(v), |p| p.adrs()),
        ("cub", v21, false, 61, 3, |p, v| p.set_cub(v as u8), |p| p.cub() as u64),
        ("af", v21, false, 33, 1, |p, v| p.set_af(v != 0), |p| p.af() as u64),
        ("rsp_slid", v21, false, 39, 3, |p, v| p.set_rsp_slid(v as u8), |p| p.rsp_slid() as u64),
        // tails, Tables 13 / 15: CRC[63:32], RTC[31:29], SLID[28:26] / ERRSTAT[28:22], Pb / DINV[21], SEQ[20:18], FRP[17:9], RRP[8:0]
        ("crc", v21, true, 32, 32, |p, v| p.set_crc(v as u32), |p| p.crc() as u64),
        ("crc 1.1", v11, true, 32, 32, |p, v| p.set_crc(v as u32), |p| p.crc() as u64),
        ("rtc 2.1", v21, true, 29, 3, |p, v| p.set_rtc(v as u8), |p| p.rtc() as u64),
        ("seq 2.1", v21, true, 18, 3, |p, v| p.set_seq(v as u8), |p| p.seq() as u64),
        ("frp 2.1", v21, true, 9, 9, |p, v| p.set_frp(v as u16), |p| p.frp() as u64),
        ("rrp 2.1", v21, true, 0, 9, |p, v| p.set_rrp(v as u16), |p| p.rrp() as u64),
        ("errstat 2.1", v21, true, 22, 7, |p, v| p.set_errstat(v as u8), |p| p.errstat() as u64),
        ("dinv", v21, true, 21, 1, |p, v| p.set_dinv(v != 0), |p| p.dinv() as u64),
        ("pb", v21, true, 21, 1, |p, v| p.set_pb(v != 0), |p| p.pb() as u64),
        ("req_slid", v21, true, 26, 3, |p, v| p.set_req_slid(v as u8), |p| p.req_slid() as u64),
        // revision 1.1 (openHMC layout): CMD[5:0], TAG[23:15], tail RRP[7:0], FRP[15:8], SEQ[18:16], ERRSTAT[26:20], RTC[31:27]
        ("cmd 1.1", v11, false, 0, 6, |p, v| p.set_cmd(v as u8), |p| p.cmd() as u64),
        ("tag 1.1", v11, false, 15, 9, |p, v| p.set_tag(v as u16), |p| p.tag() as u64),
        ("dln 1.1", v11, false, 11, 4, |p, v| p.set_dln(v as u8), |p| p.dln() as u64),
        ("rtc 1.1", v11, true, 27, 5, |p, v| p.set_rtc(v as u8), |p| p.rtc() as u64),
        ("seq 1.1", v11, true, 16, 3, |p, v| p.set_seq(v as u8), |p| p.seq() as u64),
        ("frp 1.1", v11, true, 8, 8, |p, v| p.set_frp(v as u16), |p| p.frp() as u64),
        ("rrp 1.1", v11, true, 0, 8, |p, v| p.set_rrp(v as u16), |p| p.rrp() as u64),
        ("errstat 1.1", v11, true, 20, 7, |p, v| p.set_errstat(v as u8), |p| p.errstat() as u64),
    ]
}

#[test]
fn pkt_every_header_and_tail_field_sits_at_its_figure_bits() {
    for (name, rev, tail, lo, n, set, get) in fields() {
        let m = ((1u128 << n) - 1) as u64;
        let (sel, other): (WordSel, WordSel) =
            if tail { (|p| &mut p.tail, |p| &mut p.hdr) } else { (|p| &mut p.hdr, |p| &mut p.tail) };
        // writing an over-wide value from zero sets exactly the field's bits (width and position)
        let mut p = blank(rev);
        set(&mut p, u64::MAX);
        assert_eq!(*sel(&mut p), m << lo, "{name}: set all ones");
        assert_eq!(*other(&mut p), 0, "{name}: other word untouched");
        // writing zero into all ones clears exactly the field's bits (no neighbour disturbed)
        let mut p = blank(rev);
        p.hdr = u64::MAX;
        p.tail = u64::MAX;
        set(&mut p, 0);
        assert_eq!(*sel(&mut p), !(m << lo), "{name}: set zero");
        assert_eq!(*other(&mut p), u64::MAX, "{name}: other word untouched (ones)");
        // reading: the field's bits give the maximum, all other bits give zero
        let mut p = blank(rev);
        *sel(&mut p) = m << lo;
        assert_eq!(get(&p), m, "{name}: get ones");
        *sel(&mut p) = !(m << lo);
        assert_eq!(get(&p), 0, "{name}: get zero");
        *sel(&mut p) = 0;
        *other(&mut p) = u64::MAX;
        assert_eq!(get(&p), 0, "{name}: other word is not read");
    }
}

#[test]
fn pkt_lng_and_dln_by_revision() {
    // 2.1: LNG[11:7] (5 bits); DLN is LNG and set_dln writes nothing (Table 12)
    let mut p = blank(Rev::V2_1);
    p.set_lng(0xFF);
    assert_eq!(p.hdr, 0x1F << 7);
    p.hdr = u64::MAX;
    p.set_lng(0);
    assert_eq!(p.hdr, !(0x1Fu64 << 7));
    p.hdr = 0x1F << 7;
    assert_eq!(p.lng(), 31);
    p.hdr = !(0x1Fu64 << 7);
    assert_eq!(p.lng(), 0);
    p.hdr = 5 << 7;
    assert_eq!(p.dln(), 5);
    let mut p = blank(Rev::V2_1);
    p.set_dln(0xF);
    assert_eq!(p.hdr, 0, "revision 2.1 has no DLN field");
    // 1.1: LNG[10:7] and DLN[14:11]; set_lng writes DLN = LNG too
    let mut p = blank(Rev::V1_1);
    p.set_lng(0xFF);
    assert_eq!(p.hdr, (0xF << 7) | (0xF << 11));
    p.hdr = u64::MAX;
    p.set_lng(0);
    assert_eq!(p.hdr, !((0xFu64 << 7) | (0xF << 11)));
    p.hdr = 0xF << 7;
    assert_eq!(p.lng(), 15);
    p.hdr = !(0xFu64 << 7);
    assert_eq!(p.lng(), 0);
    let mut p = blank(Rev::V1_1);
    p.set_dln(0xFF);
    assert_eq!(p.hdr, 0xF << 11);
}

#[test]
fn pkt_new_lengths_nul_flit_and_read_response() {
    use hmc::cmd;
    for rev in [Rev::V2_1, Rev::V1_1] {
        // NULL: LNG 0 (Table 102); a read response starts as header + tail (1 FLIT); WR16 is 2 FLITs; RD64 request 1 FLIT
        let n = Packet::new(rev, cmd::NULL);
        assert_eq!((n.lng(), n.flits(), n.hdr, n.tail), (0, 1, 0, 0));
        let r = Packet::new(rev, cmd::RD_RS);
        assert_eq!((r.lng(), r.flits(), r.cmd()), (1, 1, cmd::RD_RS));
        let w = Packet::new(rev, cmd::by_name("WR16").code);
        assert_eq!((w.lng(), w.flits()), (2, 2));
        let w = Packet::new(rev, cmd::by_name("WR128").code);
        assert_eq!((w.lng(), w.flits(), w.data.len()), (9, 9, 128));
        let rd = Packet::new(rev, cmd::by_name("RD64").code);
        assert_eq!((rd.lng(), rd.flits()), (1, 1));
        // a write response is one FLIT as well (Table 100)
        let wr = Packet::new(rev, cmd::WR_RS);
        assert_eq!((wr.lng(), wr.flits()), (1, 1));
    }
}

#[test]
fn pkt_bytes_and_flit_round_trip_use_the_wire_layout() {
    let mut p = Packet::new(Rev::V2_1, hmc::cmd::by_name("WR32").code);
    p.set_tag(0x155);
    p.set_adrs(0x2_AAAA_AAAA);
    for (i, b) in p.data.iter_mut().enumerate() {
        *b = i as u8;
    }
    p.seal();
    let b = p.bytes();
    assert_eq!(b.len(), 16 * p.flits(), "header + data + tail");
    assert_eq!(b[..8], p.hdr.to_le_bytes());
    assert_eq!(b[8..8 + 32], p.data[..]);
    assert_eq!(b[8 + 32..], p.tail.to_le_bytes());
    assert_eq!(Packet::from_flits(Rev::V2_1, &p.to_flits()), p);
    assert_eq!(p.to_flits().len(), 3);
}

#[test]
fn pkt_irtry_flag_bits_and_rtc_code_for() {
    // StartRetry = FRP[0], ClearErrorAbort = FRP[1] (IRTRY, Table 102 / README)
    let mut p = blank(Rev::V2_1);
    p.set_frp(1);
    assert!(p.start_retry() && !p.clear_error_abort());
    p.set_frp(2);
    assert!(!p.start_retry() && p.clear_error_abort());
    p.set_frp(0x1FC);
    assert!(!p.start_retry() && !p.clear_error_abort());
    // Table 16: the code of the largest token count that does not exceed n
    for (n, want) in [(0u16, 0u8), (1, 1), (2, 2), (3, 2), (4, 3), (8, 4), (16, 5), (32, 6), (63, 6), (64, 7), (500, 7)] {
        assert_eq!(rtc_code_for(n), want, "n = {n}");
    }
}

// ======================================================================== phy.rs
/// An independent transmit-side scrambler: the register of each lane from `phy::seed`, one step per unit interval.
struct Gen {
    l: Vec<Lfsr>,
}

impl Gen {
    fn new(rev: Rev) -> Gen {
        Gen { l: (0..LANES).map(|l| Lfsr::new(poly(rev), phy::seed(rev, l))).collect() }
    }
    fn beat(&mut self, plain: Flit) -> Flit {
        let mut line: Flit = 0;
        for u in 0..UIS {
            for l in 0..LANES {
                let s = self.l[l].step();
                line |= ((lane_bit(plain, l, u) ^ s) as Flit) << (u * LANES + l);
            }
        }
        line
    }
}

const CLK: u64 = 640;

/// A checker that has seen its 5 PRBS beats (the first 32 digits of every lane fix the register and the polarity).
fn trained() -> (LineChk, Gen, u64) {
    let mut c = LineChk::new(Rev::V2_1, CLK);
    let mut g = Gen::new(Rev::V2_1);
    let mut t = 0;
    for _ in 0..5 {
        let line = g.beat(0);
        c.beat(t, 1, line, true);
        t += CLK;
    }
    (c, g, t)
}

/// TS1 character of every lane: `field` per lane, sequence `seq` (first half) then the 0xF0 half.
fn ts1_pair(c: &mut LineChk, g: &mut Gen, t: &mut u64, field: impl Fn(usize) -> u8, seq: u8) {
    let b: [u8; LANES] = std::array::from_fn(|l| (field(l) << 4) | seq);
    let line = g.beat(pack(&b));
    c.beat(*t, 2, line, false);
    *t += CLK;
    let line = g.beat(pack(&[0xF0; LANES]));
    c.beat(*t, 2, line, false);
    *t += CLK;
}

fn std_field(l: usize) -> u8 {
    ts1_lane_field(l)
}

#[test]
fn phy_ts1_lane_field_table_7_note_1() {
    assert_eq!(ts1_lane_field(0), 0x3);
    assert_eq!(ts1_lane_field(15), 0xC);
    for l in 1..15 {
        assert_eq!(ts1_lane_field(l), 0x5, "lane {l}");
    }
}

#[test]
fn phy_lfsr_state_mask_covers_32_bits() {
    // a 32-bit register keeps every bit of its seed (mask(32) = all ones)
    let r = Lfsr::new(Poly { n: 32, tap: 1 }, 0xFFFF_FFFF);
    assert_eq!(r.state(), 0xFFFF_FFFF);
    let r = Lfsr::new(Poly { n: 31, tap: 28 }, 0xFFFF_FFFF);
    assert_eq!(r.state(), 0x7FFF_FFFF);
}

#[test]
fn phy_seeds_are_nonzero_distinct_and_within_the_register() {
    for rev in [Rev::V2_1, Rev::V1_1] {
        let n = poly(rev).n;
        let mut all = vec![];
        for l in 0..LANES {
            let s = phy::seed(rev, l);
            assert!(s != 0 && s >> n == 0 && s & 1 == 1, "lane {l}: seed {s:#x} must be nonzero and fit in {n} bits");
            all.push(s);
        }
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), LANES);
    }
}

#[test]
fn phy_new_transmitter_and_checker_start_from_zero() {
    let t = Tx::new(Rev::V2_1);
    assert_eq!((t.trainings, t.hold), (0, 1));
    let c = LineChk::new(Rev::V2_1, CLK);
    assert_eq!((c.trainings, c.ts1_chars, c.inverted_lanes, c.reversed), (0, 0, 0, false));
}

#[test]
fn phy_transmitter_idle_beat_is_zero_and_prbs_beat_ignores_data() {
    let mut a = Tx::new(Rev::V2_1);
    assert_eq!(a.beat(0, 0xFFFF), 0, "an idle beat puts nothing on the lanes");
    let mut x = Tx::new(Rev::V2_1);
    let mut y = Tx::new(Rev::V2_1);
    for _ in 0..3 {
        // PRBS beats carry no data (all-zero data through the scrambler): the data argument is ignored
        assert_eq!(x.beat(1, u128::MAX), y.beat(1, 0));
    }
    // while a FLIT beat does carry it
    assert_ne!(x.beat(3, 1), y.beat(3, 0));
    assert_eq!(x.trainings, 1);
}

#[test]
fn phy_trainings_count_and_orientation_quirks_toggle_from_the_second_training() {
    let mut t = Tx::new(Rev::V2_1);
    t.quirks.flip_reversal_on_retrain = true;
    t.quirks.flip_polarity_on_retrain = true;
    t.beat(1, 0);
    assert_eq!(t.trainings, 1);
    assert!(!t.orient.reversed && t.orient.invert == 0, "the first training keeps the board's orientation");
    t.beat(0, 0);
    t.beat(1, 0);
    assert_eq!(t.trainings, 2);
    assert!(t.orient.reversed);
    assert_eq!(t.orient.invert, 1 << 3, "lane 3 polarity toggles");
    t.beat(0, 0);
    t.beat(1, 0);
    assert_eq!(t.trainings, 3);
    assert!(!t.orient.reversed);
    assert_eq!(t.orient.invert, 0);
}

#[test]
fn phy_same_seed_quirk_makes_lanes_0_and_1_equal_and_is_reported_for_exactly_them() {
    let mut t = Tx::new(Rev::V2_1);
    t.quirks.same_seed = true;
    let mut c = LineChk::new(Rev::V2_1, CLK);
    for i in 0..6 {
        let line = t.beat(1, 0);
        c.beat(i * CLK, 1, line, true);
    }
    let seeds: Vec<_> = c.findings.iter().filter(|f| f.rule == Rule::PhySeeds).collect();
    assert_eq!(seeds.len(), 1, "{:?}", c.findings);
    assert!(seeds[0].msg.contains("lanes 0 and 1 "), "{}", seeds[0].msg);
}

#[test]
fn phy_ts1_bad_field_quirk_is_lane_5_with_field_9() {
    let mut t = Tx::new(Rev::V2_1);
    t.quirks.ts1_bad_field = true;
    let mut c = LineChk::new(Rev::V2_1, CLK);
    let mut i = 0;
    for _ in 0..5 {
        let line = t.beat(1, 0);
        c.beat(i * CLK, 1, line, true);
        i += 1;
    }
    for _ in 0..4 {
        let line = t.beat(2, 0);
        c.beat(i * CLK, 2, line, false);
        i += 1;
    }
    let ts: Vec<_> = c.findings.iter().filter(|f| f.rule == Rule::PhyTs1).collect();
    assert_eq!(ts.len(), 2, "one lane field finding per TS1 character: {:?}", c.findings);
    for f in ts {
        assert!(f.msg.starts_with("lane 5: TS1 lane field 0x9, expected 0x5"), "{}", f.msg);
    }
}

#[test]
fn phy_ts1_sequence_skip_quirk_after_the_5th_character() {
    let mut t = Tx::new(Rev::V2_1);
    t.quirks.ts1_seq_skip = true;
    let mut c = LineChk::new(Rev::V2_1, CLK);
    let mut i = 0;
    for _ in 0..5 {
        let line = t.beat(1, 0);
        c.beat(i * CLK, 1, line, true);
        i += 1;
    }
    for _ in 0..14 {
        let line = t.beat(2, 0);
        c.beat(i * CLK, 2, line, false);
        i += 1;
    }
    // characters 0..4 are in sequence; from character 5 on every value is one too high: 7 characters judged wrong (5..6 judged), 16 lanes each
    let seq: Vec<_> = c.findings.iter().filter(|f| f.rule == Rule::PhyTs1).collect();
    assert_eq!(seq.len(), 2 * LANES, "characters 5 and 6 differ on all lanes: {:?}", seq.len());
    assert!(seq.iter().all(|f| f.msg.contains("TS1 sequence 6, expected 5") || f.msg.contains("TS1 sequence 7, expected 6")));
}

#[test]
fn phy_poly_tap_quirk_leaves_flit_beats_before_any_ts1_descramblable() {
    // the defective generator only takes the training stream (PRBS beats and zero beats); a data FLIT before any TS1 uses the specified scrambler
    let mut t = Tx::new(Rev::V2_1);
    t.quirks.poly_tap = Some(27);
    let mut c = LineChk::new(Rev::V2_1, CLK);
    let mut i = 0;
    // 12 beats: the wrong tap reaches the output bit only 31 unit intervals after the register was taken over (beat 5)
    for _ in 0..12 {
        let line = t.beat(1, 0);
        c.beat(i * CLK, 1, line, true);
        i += 1;
    }
    assert!(c.findings.iter().any(|f| f.rule == Rule::PhyScramble), "the defective generator is visible on the PRBS beats");
    let data: Flit = 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210;
    let line = t.beat(3, data);
    let got = c.beat(i * CLK, 3, line, false);
    assert_eq!(got, data);
}

#[test]
fn phy_checker_default_ts1_hold_is_one_and_set_hold_floors_at_one() {
    let (mut c, mut g, mut t) = trained();
    for seq in 0..4u8 {
        ts1_pair(&mut c, &mut g, &mut t, std_field, seq);
    }
    assert!(c.findings.is_empty(), "{:?}", c.findings);
    assert_eq!(c.ts1_chars, 4);
    // a hold of 0 is raised to 1 (no division by zero) and then judges like the default
    let (mut c, mut g, mut t) = trained();
    c.set_hold(0);
    for seq in 0..4u8 {
        ts1_pair(&mut c, &mut g, &mut t, std_field, seq);
    }
    assert!(c.findings.is_empty(), "{:?}", c.findings);
    // hold 2: the sequence field changes every second character
    let (mut c, mut g, mut t) = trained();
    c.set_hold(2);
    for seq in [0u8, 0, 1, 1, 2] {
        ts1_pair(&mut c, &mut g, &mut t, std_field, seq);
    }
    assert!(c.findings.is_empty(), "{:?}", c.findings);
}

#[test]
fn phy_ts1_sequence_starts_where_the_first_character_says_and_wraps_mod_16() {
    // Table 7: the sequence field of a character is the first character's plus the count (here from 7 through 15 to 0 and 1, every lane)
    let (mut c, mut g, mut t) = trained();
    for seq in [7u8, 8, 9, 10, 11, 12, 13, 14, 15, 0, 1] {
        ts1_pair(&mut c, &mut g, &mut t, std_field, seq);
    }
    assert!(c.findings.is_empty(), "{:?}", c.findings);
    assert_eq!(c.ts1_chars, 11);
    // a repeated value is a sequence error on every lane
    let (mut c, mut g, mut t) = trained();
    for seq in [7u8, 7] {
        ts1_pair(&mut c, &mut g, &mut t, std_field, seq);
    }
    let n = c.findings.iter().filter(|f| f.rule == Rule::PhyTs1 && f.msg.contains("TS1 sequence 7, expected 8")).count();
    assert_eq!(n, LANES, "{:?}", c.findings);
}

#[test]
fn phy_ts1_lane_0_and_lane_15_are_judged_like_the_others() {
    // a wrong lane field on lane 0 only (0x9 instead of 0x3) is reported for lane 0
    let (mut c, mut g, mut t) = trained();
    ts1_pair(&mut c, &mut g, &mut t, |l| if l == 0 { 0x9 } else { std_field(l) }, 0);
    let f: Vec<_> = c.findings.iter().filter(|f| f.rule == Rule::PhyTs1).collect();
    assert_eq!(f.len(), 1, "{:?}", c.findings);
    assert!(f[0].msg.starts_with("lane 0: TS1 lane field 0x9, expected 0x3"), "{}", f[0].msg);
    // a wrong upper byte on lane 0 only (0xF1) is reported for lane 0 (bits 15:12 = 0xF, 11:8 = 0x0)
    let (mut c, mut g, mut t) = trained();
    let b: [u8; LANES] = std::array::from_fn(|l| std_field(l) << 4);
    let line = g.beat(pack(&b));
    c.beat(t, 2, line, false);
    t += CLK;
    let mut up = [0xF0u8; LANES];
    up[0] = 0xF1;
    let line = g.beat(pack(&up));
    c.beat(t, 2, line, false);
    let f: Vec<_> = c.findings.iter().filter(|f| f.rule == Rule::PhyTs1).collect();
    assert_eq!(f.len(), 1, "{:?}", c.findings);
    assert!(f[0].msg.starts_with("lane 0: TS1 upper byte 0xf1"), "{}", f[0].msg);
}

#[test]
fn phy_lane_reversal_needs_both_ends_of_the_lane_fields() {
    // normal board: lane 0 carries 0x3, lane 15 carries 0xC -> not reversed
    let (mut c, mut g, mut t) = trained();
    ts1_pair(&mut c, &mut g, &mut t, std_field, 0);
    assert!(!c.reversed);
    // reversed board: lane 0 carries 0xC AND lane 15 carries 0x3
    let (mut c, mut g, mut t) = trained();
    ts1_pair(&mut c, &mut g, &mut t, |l| std_field(15 - l), 0);
    assert!(c.reversed);
    assert!(c.findings.is_empty(), "{:?}", c.findings);
    // lane 0 carries 0xC but lane 15 does not carry 0x3: not a reversal (only a wrong lane field)
    let (mut c, mut g, mut t) = trained();
    ts1_pair(&mut c, &mut g, &mut t, |l| if l == 0 { 0xC } else { std_field(l) }, 0);
    assert!(!c.reversed, "reversal requires 0xC on lane 0 and 0x3 on lane 15");
    // lane 15 carries 0x3 but lane 0 does not carry 0xC
    let (mut c, mut g, mut t) = trained();
    ts1_pair(&mut c, &mut g, &mut t, |l| if l == 15 { 0x3 } else { std_field(l) }, 0);
    assert!(!c.reversed);
}

#[test]
fn phy_idle_beat_returns_zero_and_ends_the_training_phase() {
    let (mut c, mut g, mut t) = trained();
    assert_eq!(c.trainings, 1);
    assert_eq!(c.beat(t, 0, 0xFFFF, false), 0);
    t += CLK;
    // the next beat starts a new training (a new seeding)
    let mut g2 = Gen::new(Rev::V2_1);
    for _ in 0..5 {
        let line = g2.beat(0);
        c.beat(t, 1, line, true);
        t += CLK;
    }
    assert_eq!(c.trainings, 2);
    let _ = &mut g;
}

#[test]
fn phy_run_length_101st_digit_is_the_violation_and_other_lanes_are_independent() {
    // Lane Run Length Limitation: 101 or more consecutive identical digits must not be generated. A scrambler seeded with zero never changes: its lane is stuck.
    let mut tx = Tx::new(Rev::V2_1);
    tx.quirks.zero_lane = Some(2);
    let mut c = LineChk::new(Rev::V2_1, CLK);
    let mut hits = vec![];
    for i in 0..20u64 {
        let line = tx.beat(1, 0);
        c.beat(i * CLK, 1, line, true);
        hits.push(c.findings.iter().filter(|f| f.rule == Rule::PhyRunLength).count());
    }
    // 8 digits per beat: the 101st digit is in beat 12 (digits 96..103)
    assert_eq!(hits[11], 0);
    assert_eq!(hits[12], 1);
    assert!(c.findings.iter().all(|f| f.rule != Rule::PhyRunLength || f.msg.starts_with("lane 2: 101 consecutive 0")));
}

// ---- pkt.rs: constructor, classification, CRC
#[test]
fn pkt_new_lengths_of_every_command_follow_the_table_except_the_read_response() {
    use hmc::cmd;
    for rev in [Rev::V2_1, Rev::V1_1] {
        for name in ["MD_RD_RS", "ERROR", "WR_RS", "MD_WR_RS", "WR256", "P_WR256", "RD256", "PRET", "TRET"] {
            let info = cmd::by_name(name);
            if rev == Rev::V1_1 && info.lng > 15 {
                continue; // 17-FLIT packets exist from revision 2 on (LNG is 4 bits in 1.1)
            }
            let p = Packet::new(rev, info.code);
            assert_eq!(p.lng(), info.lng, "{name}");
            assert_eq!(p.flits(), info.lng.max(1) as usize, "{name}");
            assert_eq!(p.tail, 0, "{name}: tail starts at zero");
            assert!(p.data.iter().all(|b| *b == 0), "{name}: data FLITs start at zero");
        }
        assert_eq!(Packet::new(rev, cmd::MD_RD_RS).lng(), 2, "MD_RD_RS is 2 FLITs");
        assert_eq!(Packet::new(rev, cmd::ERROR).lng(), 1);
    }
    // WR256 is 17 FLITs: 256 data bytes
    let w = Packet::new(Rev::V2_1, cmd::by_name("WR256").code);
    assert_eq!((w.lng(), w.flits(), w.data.len()), (17, 17, 256));
}

#[test]
fn pkt_classification_and_crc_states() {
    use hmc::cmd;
    let w = Packet::new(Rev::V2_1, cmd::by_name("WR16").code);
    assert!(!w.is_flow() && !w.is_response());
    let r = Packet::new(Rev::V2_1, cmd::RD_RS);
    assert!(r.is_response() && !r.is_flow());
    let f = Packet::new(Rev::V2_1, cmd::IRTRY);
    assert!(f.is_flow() && !f.is_response());
    // the NULL FLIT is all zeros and its CRC is zero (README section 2: initial value 0, no final XOR)
    let n = Packet::new(Rev::V2_1, cmd::NULL);
    assert_eq!(n.compute_crc(), 0);
    assert_eq!(n.crc_state(), hmc::pkt::CrcState::Good);
    // the CRC field itself is not part of the CRC: any value in it gives the same computed CRC (all 4 bytes zeroed, no more)
    let mut p = Packet::new(Rev::V2_1, cmd::by_name("WR16").code);
    p.set_tag(0x2AA);
    let c0 = p.compute_crc();
    for v in [0x1u32, 0x100, 0x1_0000, 0x8000_0000, u32::MAX] {
        p.set_crc(v);
        assert_eq!(p.compute_crc(), c0, "crc field {v:#x}");
    }
    // the byte just below the CRC field (tail bits 31:24: RTC, SLID, RES) is covered
    let mut q = p.clone();
    q.set_crc(0);
    q.set_rtc(7);
    assert_ne!(q.compute_crc(), c0);
    let mut q = p.clone();
    q.set_req_slid(5);
    assert_ne!(q.compute_crc(), c0);
    // Good / Poisoned / Bad
    let mut p = Packet::new(Rev::V2_1, cmd::by_name("WR16").code);
    p.seal();
    assert_eq!(p.crc_state(), hmc::pkt::CrcState::Good);
    p.poison();
    assert_eq!(p.crc_state(), hmc::pkt::CrcState::Poisoned);
    p.set_crc(p.crc() ^ 1);
    assert_eq!(p.crc_state(), hmc::pkt::CrcState::Bad);
    p.seal();
    assert_eq!(p.crc(), p.compute_crc());
}

#[test]
fn pkt_rtc_token_codes_table_16() {
    for (c, w) in [0u16, 1, 2, 4, 8, 16, 32, 64].iter().enumerate() {
        assert_eq!(hmc::pkt::rtc_tokens(c as u8), *w);
        assert_eq!(hmc::pkt::rtc_tokens(c as u8 | 8), *w, "only the low 3 bits are the code");
    }
}

// ======================================================================== chk.rs
use hmc::chk::{C2H, Checker, ChkCfg, H2C, Pin};
use hmc::cmd;

const CK_CLK: u64 = 640;

/// A checker driven directly, beat by beat, by hand-built packets (the test is both link partners).
struct Ck {
    c: Checker,
    rev: Rev,
    n: u64,
    seq: [u8; 2],
    frp: [u32; 2],
}

impl Ck {
    fn new(rev: Rev) -> Ck {
        Ck::with(ChkCfg::new(rev))
    }
    fn with(cfg: ChkCfg) -> Ck {
        Ck { rev: cfg.rev, c: Checker::new(cfg), n: 0, seq: [0; 2], frp: [0; 2] }
    }
    fn t(&self) -> u64 {
        self.n * CK_CLK
    }
    fn beat(&mut self, d: usize, k: u8, f: Flit) {
        let t = self.t();
        self.c.beat(t, d, k, f);
    }
    /// one clock of both directions
    fn clock(&mut self, hk: u8, ck: u8) {
        self.beat(H2C, hk, 0);
        self.beat(C2H, ck, 0);
        self.n += 1;
    }
    /// Power-on, the training of both directions with the lags of Sim::train (cube NULL after 50 clocks, TS1 10 clocks later, NULLs after TS1 20 clocks), 50 NULLs more.
    fn train(&mut self) {
        self.c.pin(0, Pin::Rst, false);
        self.c.pin(100_000, Pin::Rst, true);
        self.n = 200;
        self.train_beats();
    }
    fn train_beats(&mut self) {
        for i in 0..290u64 {
            let hk = if i < 100 { 3 } else if i < 200 { 2 } else { 3 };
            let ck = if i < 50 { 1 } else if i < 110 { 3 } else if i < 220 { 2 } else { 3 };
            self.clock(hk, ck);
        }
    }
    fn idle(&mut self, n: u64) {
        for _ in 0..n {
            self.clock(0, 0);
        }
    }
    fn nulls_h2c(&mut self, n: u64) {
        for _ in 0..n {
            self.clock(3, 0);
        }
    }
    fn send(&mut self, d: usize, p: &Packet) {
        for f in p.to_flits() {
            self.beat(d, 3, f);
            self.n += 1;
        }
    }
    /// Fill in SEQ, FRP (retry buffer position), RRP 0 and the CRC as a link master does.
    fn link(&mut self, d: usize, p: &mut Packet) {
        self.seq[d] = (self.seq[d] + 1) & 7;
        self.frp[d] = (self.frp[d] + p.flits() as u32) % self.c.cfg.cube.link.frp_mod();
        p.set_seq(self.seq[d]);
        p.set_frp(self.frp[d] as u16);
        p.set_rrp(0);
        p.seal();
    }
    fn tret(&mut self, d: usize) -> Packet {
        let mut p = Packet::new(self.rev, cmd::TRET);
        self.link(d, &mut p);
        self.send(d, &p);
        p
    }
    /// `n` IRTRY packets with the flag FRP bit (1 StartRetry, 2 ClearErrorAbort) and the RRP `rrp`.
    fn irtry(&mut self, d: usize, flag: u16, rrp: u16, n: usize) {
        for _ in 0..n {
            let mut p = Packet::new(self.rev, cmd::IRTRY);
            p.set_frp(flag);
            p.set_rrp(rrp);
            p.seal();
            self.send(d, &p);
        }
    }
    fn times(&self, r: Rule) -> Vec<u64> {
        self.c.violations.iter().filter(|v| v.rule == r).map(|v| v.t).collect()
    }
    fn msgs(&self, r: Rule) -> Vec<String> {
        self.c.violations.iter().filter(|v| v.rule == r).map(|v| v.msg.clone()).collect()
    }
}

#[test]
fn chk_default_configuration_is_the_documented_one() {
    for rev in [Rev::V2_1, Rev::V1_1] {
        let c = ChkCfg::new(rev);
        assert_eq!(c.rev, rev);
        // "defined here": 6 IRTRY packets per stream, 128 token input buffer, largest response 9 FLITs (FC3: grant 9 + 6), 640 ps clock (HMC-30G-VSR 128 bit / 16 lanes),
        // LK5 / LK8 window 64 clocks, response watchdog 2 us, TS1 hold 1
        assert_eq!(c.irtry_tx, [6, 6]);
        assert_eq!(c.rx_cap, [128, 128]);
        assert_eq!(c.max_resp_flits, 9);
        assert_eq!(c.clk_ps, 640);
        assert_eq!(c.retry_window, 64);
        assert_eq!(c.watchdog_ps, 2_000_000);
        assert_eq!(c.ts1_hold, [1, 1]);
        assert!(c.functional && !c.open_loop && !c.stress_invalid);
        assert_eq!(c.cube_id, hmc::cube::CubeCfg::new(rev).cube_id);
        assert_eq!(Checker::new(c).stats.packets.len(), 2);
    }
}

// ---- line level: known-zero beats, per-direction TS1 hold
struct Lb {
    c: Checker,
    tx: [Tx; 2],
    t: u64,
}

impl Lb {
    fn new(cfg: ChkCfg, hold: [u32; 2]) -> Lb {
        let rev = cfg.rev;
        let mut tx = [Tx::new(rev), Tx::new(rev)];
        tx[0].hold = hold[0];
        tx[1].hold = hold[1];
        Lb { c: Checker::new(cfg), tx, t: 100_000 }
    }
    fn beat(&mut self, d: usize, k: u8, data: Flit) {
        let line = self.tx[d].beat(k, data);
        self.c.beat_line(self.t, d, k, line);
        self.t += CK_CLK;
    }
    fn train(&mut self, d: usize, prbs: usize, ts1: usize, nulls: usize) {
        for _ in 0..prbs {
            self.beat(d, 1, 0);
        }
        for _ in 0..2 {
            self.beat(d, 3, 0);
        }
        for _ in 0..ts1 {
            self.beat(d, 2, 0);
        }
        for _ in 0..nulls {
            self.beat(d, 3, 0);
        }
    }
    fn n(&self, r: Rule) -> usize {
        self.c.violations.iter().filter(|v| v.rule == r).count()
    }
}

#[test]
fn chk_ts1_hold_of_each_direction_is_applied_to_that_direction() {
    // HMC 2.1 Training Sequence: the sequence field increments every 1, 2 or 4 characters (programmable at the HMC transmitter), per direction
    let mut cfg = ChkCfg::new(Rev::V2_1);
    cfg.ts1_hold = [2, 4];
    let mut b = Lb::new(cfg, [2, 4]);
    for d in [H2C, C2H] {
        b.train(d, 6, 24, 40);
    }
    assert_eq!(b.n(Rule::PhyTs1), 0, "{:?}", b.c.violations.iter().map(|v| (&v.msg, v.t)).take(3).collect::<Vec<_>>());
    // control: a checker left at hold 1 reports both directions
    let mut b = Lb::new(ChkCfg::new(Rev::V2_1), [2, 4]);
    b.train(H2C, 6, 24, 40);
    let h = b.n(Rule::PhyTs1);
    b.train(C2H, 6, 24, 40);
    assert!(h > 0 && b.n(Rule::PhyTs1) > h, "each direction is judged with its own hold");
}

#[test]
fn chk_known_zero_beats_are_prbs_and_the_first_32_nulls_but_never_ts1() {
    // PRBS beats carry zero data through the scrambler: a defective generator is found on them alone
    let mut b = Lb::new(ChkCfg::new(Rev::V2_1), [1, 1]);
    b.tx[H2C].quirks.poly_tap = Some(27);
    for _ in 0..14 {
        b.beat(H2C, 1, 0);
    }
    assert!(b.n(Rule::PhyScramble) >= 1, "PH1 on PRBS beats");
    // TS1 beats carry data: a correct scrambler is never reported
    let mut b = Lb::new(ChkCfg::new(Rev::V2_1), [1, 1]);
    b.train(H2C, 6, 20, 40);
    assert_eq!(b.n(Rule::PhyScramble), 0);
}

#[test]
fn chk_first_packet_is_zero_data_only_within_the_first_32_nulls_after_ts1() {
    // the flit of a 1-FLIT TRET (a nonzero first packet)
    let mut p = Packet::new(Rev::V2_1, cmd::TRET);
    p.seal();
    let flit = p.to_flits()[0];
    // n NULL beats after TS1 (the first of them ends the TS1 phase) then the packet: with 31 NULLs before it the beat is still judged as zero data (PH1 + IN3), with 32 it is not
    for (n, zero) in [(30usize, true), (31, true), (32, false), (33, false)] {
        let mut b = Lb::new(ChkCfg::new(Rev::V2_1), [1, 1]);
        b.train(H2C, 6, 8, n); // 2 NULLs before the TS1, n after it
        b.beat(H2C, 3, flit);
        assert_eq!(b.n(Rule::PhyScramble) > 0, zero, "{n} NULLs after TS1: {:?}", b.c.violations.iter().map(|v| v.rule.id()).collect::<Vec<_>>());
    }
}

// ---- training order, timing
#[test]
fn chk_ts1_on_an_active_link_is_in_order_and_ts1_deadline_uses_the_first_host_ts1() {
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    k.beat(H2C, 2, 0);
    assert!(k.msgs(Rule::InOrder).iter().any(|m| m == "TS1 on an active link"), "{:?}", k.msgs(Rule::InOrder));

    // IN timing: the cube's TS1 must start within tRESP2 (4 us) of the host's FIRST TS1, not of its last: the host keeps sending TS1 for a long time
    let mut k = Ck::new(Rev::V2_1);
    k.c.pin(0, Pin::Rst, false);
    k.c.pin(100_000, Pin::Rst, true);
    k.n = 200;
    k.clock(1, 1);
    k.clock(3, 3);
    let t0 = k.t();
    let limit = hmc::timing_gen::TRESP2_MAX;
    // host TS1 from t0 on; the cube starts its TS1 one clock after the limit
    let late = limit / CK_CLK + 1;
    for i in 0..=late {
        k.beat(H2C, 2, 0);
        if i == late {
            k.beat(C2H, 2, 0);
        } else {
            k.beat(C2H, 3, 0);
        }
        k.n += 1;
    }
    let ts1_t = t0 + late * CK_CLK;
    assert!(ts1_t > t0 + limit);
    let direct: Vec<_> = k.c.violations.iter().filter(|v| v.rule == Rule::InTiming && v.msg == "cube TS1 later than tRESP2").map(|v| v.t).collect();
    assert_eq!(direct, vec![ts1_t], "judged at the cube's TS1 against the first host TS1: {:?}", k.msgs(Rule::InTiming));
    // and exactly at the limit it is on time
    let mut k = Ck::new(Rev::V2_1);
    k.c.pin(0, Pin::Rst, false);
    k.c.pin(100_000, Pin::Rst, true);
    k.n = 200;
    k.clock(1, 1);
    k.clock(3, 3);
    let on_time = limit / CK_CLK - 1;
    for i in 0..=on_time {
        k.beat(H2C, 2, 0);
        k.beat(C2H, if i == on_time { 2 } else { 3 }, 0);
        k.n += 1;
    }
    assert!(k.times(Rule::InTiming).is_empty(), "{:?}", k.msgs(Rule::InTiming));
}

#[test]
fn chk_pending_deadlines_are_deduplicated_per_rule_and_condition() {
    // host: PRBS, NULL (arms "cube NULL within tRESP1", due 1 ms), TS1 (arms "cube TS1 within tRESP2", due 4 us after the TS1), NULLs after TS1 (would arm the tRESP3 deadline for
    // the same condition, which is still pending: not armed twice). The cube is silent. Only the TS1 deadline expires, once, at the first beat after it.
    let mut k = Ck::new(Rev::V2_1);
    k.c.pin(0, Pin::Rst, false);
    k.c.pin(100_000, Pin::Rst, true);
    k.n = 200;
    k.clock(1, 0);
    k.clock(3, 0);
    let t_ts1 = k.t();
    for _ in 0..10 {
        k.clock(2, 0);
    }
    k.nulls_h2c(7000);
    let v: Vec<_> = k.c.violations.iter().filter(|v| v.rule == Rule::InTiming).collect();
    assert_eq!(v.len(), 1, "{:?}", v.iter().map(|v| (&v.msg, v.t)).collect::<Vec<_>>());
    assert_eq!(v[0].msg, "cube TS1 later than tRESP2 after the host's");
    let due = t_ts1 + hmc::timing_gen::TRESP2_MAX;
    assert_eq!(v[0].t, (due / CK_CLK + 1) * CK_CLK, "first C2H beat after the deadline");
}

#[test]
fn chk_pending_deadlines_are_all_examined_in_one_pass() {
    // two deadlines pending: the cube NULL one (due much later) and a retry window of one clock. The short one must be reported by the first beat after it, not one beat later.
    let mut cfg = ChkCfg::new(Rev::V2_1);
    cfg.retry_window = 1;
    let mut k = Ck::with(cfg);
    k.c.pin(0, Pin::Rst, false);
    k.c.pin(100_000, Pin::Rst, true);
    k.n = 200;
    k.clock(1, 0);
    k.clock(3, 0);
    for _ in 0..5 {
        k.clock(3, 0);
    }
    let mut p = Packet::new(Rev::V2_1, cmd::TRET);
    k.link(H2C, &mut p);
    let tp = k.t();
    k.c.wire_hit(tp, H2C);
    k.send(H2C, &p);
    for _ in 0..6 {
        k.clock(3, 0);
    }
    assert_eq!(k.times(Rule::LkRetryStart), vec![tp + 2 * CK_CLK], "due at tp + 1 clock, reported by the first C2H beat after it");
}

// ---- IRTRY streams and retransmission
#[test]
fn chk_irtry_stream_of_six_is_accepted_in_both_revisions() {
    for rev in [Rev::V2_1, Rev::V1_1] {
        let mut k = Ck::new(rev);
        k.train();
        k.irtry(C2H, 1, 0, 6);
        k.beat(C2H, 3, 0);
        k.irtry(H2C, 2, 0, 6);
        k.beat(H2C, 3, 0);
        assert!(k.times(Rule::LkIrtryStream).is_empty(), "{rev:?}: {:?}", k.msgs(Rule::LkIrtryStream));
        // a stream of 5 is reported
        k.irtry(C2H, 1, 0, 5);
        k.beat(C2H, 3, 0);
        assert_eq!(k.msgs(Rule::LkIrtryStream), vec!["IRTRY stream of 5 packets, 6 programmed".to_string()], "{rev:?}");
    }
}

#[test]
fn chk_irtry_kind_change_ends_the_stream_even_after_one_packet() {
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    k.irtry(C2H, 1, 0, 1);
    k.irtry(C2H, 2, 0, 6);
    k.beat(C2H, 3, 0);
    assert_eq!(k.msgs(Rule::LkIrtryStream), vec!["IRTRY stream of 1 packets, 6 programmed".to_string()]);
}

/// H2C sends `n` TRETs, the cube asks for a retry with RRP `rrp`, the host clears; returns what the host sent.
fn retry_run(n: usize, rrp: u16) -> (Ck, Vec<Packet>) {
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    let sent: Vec<Packet> = (0..n).map(|_| k.tret(H2C)).collect();
    k.irtry(C2H, 1, rrp, 6);
    k.beat(C2H, 3, 0);
    k.irtry(H2C, 2, 0, 6);
    k.beat(H2C, 3, 0);
    (k, sent)
}

#[test]
fn chk_replay_starts_after_the_packet_the_rrp_retires() {
    // RRP 1 retires the first packet (FRP 1): the retransmission is the packets after it
    let (mut k, sent) = retry_run(3, 1);
    for p in &sent[1..] {
        k.send(H2C, p);
    }
    assert!(k.times(Rule::LkReplay).is_empty() && k.times(Rule::LkReplayFirst).is_empty(), "{:?}", k.msgs(Rule::LkReplay));
    assert_eq!(k.c.stats.replayed, 2);
    // RRP 0 retires nothing: everything saved is retransmitted
    let (mut k, sent) = retry_run(3, 0);
    for p in &sent {
        k.send(H2C, p);
    }
    assert!(k.times(Rule::LkReplay).is_empty(), "{:?}", k.msgs(Rule::LkReplay));
    assert_eq!(k.c.stats.replayed, 3);
}

#[test]
fn chk_retry_buffer_holds_511_minus_one_flits_of_saved_packets() {
    // 512 retry buffer positions (FRP is 9 bits): the transmitter keeps packets while the saved FLITs plus one stay below 512, i.e. 510 one-FLIT packets
    let (mut k, sent) = retry_run(600, 0);
    for p in &sent[sent.len() - 510..] {
        k.send(H2C, p);
    }
    assert!(k.times(Rule::LkReplay).is_empty() && k.times(Rule::LkReplayFirst).is_empty(), "{:?}", k.msgs(Rule::LkReplay));
    assert_eq!(k.c.stats.replayed, 510);
}

#[test]
fn chk_first_tret_is_judged_at_the_first_training_only() {
    // IN: the cube's first packet after reset is a TRET; later retrainings do not repeat the requirement
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    let mut p = Packet::new(Rev::V2_1, cmd::PRET);
    k.link(C2H, &mut p);
    k.send(C2H, &p);
    assert_eq!(k.times(Rule::InFirstTret).len(), 1, "a first packet that is not a TRET");
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    k.tret(C2H);
    assert!(k.times(Rule::InFirstTret).is_empty());
    k.idle(5);
    k.train_beats();
    let mut p = Packet::new(Rev::V2_1, cmd::PRET);
    k.link(C2H, &mut p);
    k.send(C2H, &p);
    assert!(k.times(Rule::InFirstTret).is_empty(), "{:?}", k.msgs(Rule::InFirstTret));
}

#[test]
fn chk_reset_returns_both_directions_to_the_power_on_state() {
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    for _ in 0..3 {
        k.tret(H2C);
        k.tret(C2H);
    }
    let t_fall = k.t() + CK_CLK;
    k.c.pin(t_fall, Pin::Rst, false);
    k.c.pin(t_fall + 1_000_000, Pin::Rst, true);
    k.n = (t_fall + 1_000_000) / CK_CLK + 1;
    k.seq = [0; 2];
    k.frp = [0; 2];
    k.train_beats();
    k.tret(H2C);
    k.tret(C2H);
    let after: Vec<_> = k.c.violations.iter().filter(|v| v.rule == Rule::LkSeq && v.t > t_fall).collect();
    assert!(after.is_empty(), "SEQ restarts at 1 after P_RST_N: {:?}", after.iter().map(|v| (v.t, &v.msg)).collect::<Vec<_>>());
}

// ---- pins
#[test]
fn chk_a_txps_rise_needs_prbs_not_idle_or_ts1_within_ttxd() {
    let due = hmc::timing_gen::TTXD_MAX;
    for (kk, expect) in [(0u8, true), (2, true), (1, false)] {
        let mut k = Ck::new(Rev::V2_1);
        k.c.pin(0, Pin::Rst, false);
        k.c.pin(100_000, Pin::Rst, true);
        k.n = 200;
        let t0 = k.t();
        k.c.pin(t0, Pin::Txps, true);
        for _ in 0..(due / CK_CLK + 10) {
            k.n += 1;
            k.beat(C2H, kk, 0);
        }
        assert_eq!(!k.times(Rule::PwTtxd).is_empty(), expect, "cube sends k={kk} after LxTXPS rose");
    }
}

// ---- transaction layer
#[test]
fn chk_a_mode_request_stays_outstanding_until_its_own_response() {
    let rev = Rev::V2_1;
    let mut k = Ck::new(rev);
    k.train();
    let mk = |name: &str, tag: u16, k: &mut Ck| {
        let mut p = Packet::new(rev, cmd::by_name(name).code);
        p.set_tag(tag);
        p.set_cub(k.c.cfg.cube_id);
        k.link(H2C, &mut p);
        p
    };
    let rd = mk("RD16", 5, &mut k);
    k.send(H2C, &rd);
    let md = mk("MD_RD", 6, &mut k);
    k.send(H2C, &md);
    // the response to the read (not to the MODE request) arrives
    let mut r = Packet::new(rev, cmd::RD_RS);
    r.set_tag(5);
    r.set_cub(k.c.cfg.cube_id);
    r.data = vec![0; 16];
    r.set_lng(2);
    k.link(C2H, &mut r);
    k.send(C2H, &r);
    assert!(k.times(Rule::TxMode).is_empty());
    // a second MODE request is still a request while one is outstanding
    let md2 = mk("MD_RD", 7, &mut k);
    k.send(H2C, &md2);
    assert_eq!(k.times(Rule::TxMode).len(), 1, "{:?}", k.msgs(Rule::TxMode));
}

#[test]
fn chk_without_the_functional_model_responses_still_match_their_requests() {
    let rev = Rev::V2_1;
    let mut cfg = ChkCfg::new(rev);
    cfg.functional = false;
    let mut k = Ck::with(cfg);
    k.train();
    let mut p = Packet::new(rev, cmd::by_name("RD16").code);
    p.set_tag(9);
    k.link(H2C, &mut p);
    k.send(H2C, &p);
    let mut r = Packet::new(rev, cmd::RD_RS);
    r.set_tag(9);
    r.set_cub(k.c.cfg.cube_id);
    r.data = vec![0; 16];
    r.set_lng(2);
    k.link(C2H, &mut r);
    k.send(C2H, &r);
    assert!(k.times(Rule::PkResponseMatch).is_empty(), "{:?}", k.msgs(Rule::PkResponseMatch));
    // a posted write is not outstanding: a response with its tag matches nothing
    let mut w = Packet::new(rev, cmd::by_name("P_WR16").code);
    w.set_tag(10);
    k.link(H2C, &mut w);
    k.send(H2C, &w);
    let mut r = Packet::new(rev, cmd::WR_RS);
    r.set_tag(10);
    r.set_cub(k.c.cfg.cube_id);
    k.link(C2H, &mut r);
    k.send(C2H, &r);
    assert_eq!(k.times(Rule::PkResponseMatch).len(), 1);
}

#[test]
fn chk_statistics_count_every_packet_request_response_atomic_and_checked_read() {
    use hmc::cmd::Kind;
    let s = run_clean(Rev::V2_1, 300);
    let st = s.chk.stats.clone();
    let h = s.packets(H2C);
    let c = s.packets(C2H);
    assert!(s.chk.violations.is_empty(), "{:?}", s.ids());
    assert_eq!(st.packets[H2C], h.len() as u64);
    assert_eq!(st.packets[C2H], c.len() as u64);
    let reqs: Vec<_> = h.iter().filter(|(_, _, p)| cmd::by_code(p.cmd()).is_some_and(|i| i.kind == Kind::Request)).collect();
    let resps: Vec<_> = c.iter().filter(|(_, _, p)| cmd::by_code(p.cmd()).is_some_and(|i| i.kind == Kind::Response)).collect();
    assert_eq!(st.requests, reqs.len() as u64);
    assert_eq!(st.responses, resps.len() as u64);
    let atomics = reqs.iter().filter(|(_, _, p)| cmd::by_code(p.cmd()).is_some_and(|i| i.atomic && !i.posted)).count() as u64;
    assert!(atomics > 0);
    assert_eq!(st.atomics, atomics);
    assert_eq!(st.reads_checked, st.responses - atomics);
    assert!(st.reads_checked > 0);
}

fn run_clean(rev: Rev, total: usize) -> common::Sim {
    let mut s = common::Sim::new(rev, 1, total);
    s.train();
    s.run_until_done(40_000);
    s
}

#[test]
fn chk_invariants_behind_the_equivalence_arguments() {
    // no revision 2 command has a code below 0x40 (a revision 1.1 header only carries 6 bits), and no command is newer than revision 2
    for c in cmd::CMDS {
        assert!(c.since <= 2, "{}", c.name);
        if c.since == 2 && c.kind == cmd::Kind::Request {
            assert!(c.code >= 0x40, "{}: a revision 1.1 header could not carry it", c.name);
        }
    }
    // a posted request has no response, the only reason a golden execution of one is none
    let mut g = hmc::cube::Cube::new(hmc::cube::CubeCfg::new(Rev::V2_1));
    for c in cmd::CMDS.iter().filter(|c| c.posted) {
        let mut p = Packet::new(Rev::V2_1, c.code);
        p.set_cub(hmc::cube::CubeCfg::new(Rev::V2_1).cube_id);
        p.seal();
        assert!(g.execute_golden(p).is_none(), "{}", c.name);
    }
}

#[test]
fn chk_a_corrupted_packet_during_error_abort_starts_no_second_retry() {
    // HMC 2.1 Error Abort Mode: after the receiver's StartRetry stream (cube to host here) the host's receiver of the other direction is not in abort; the stream marks the
    // direction of the packets that follow (host to cube): a corrupted packet in it is discarded without a new StartRetry
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    k.tret(H2C);
    k.irtry(C2H, 1, 0, 6);
    k.beat(C2H, 3, 0);
    let t = k.t();
    k.c.wire_hit(t, H2C);
    k.tret(H2C);
    for _ in 0..200 {
        k.clock(3, 3);
    }
    assert!(k.times(Rule::LkRetryStart).is_empty(), "{:?}", k.msgs(Rule::LkRetryStart));
    // control: without the StartRetry stream the same corrupted packet demands one
    let mut k = Ck::new(Rev::V2_1);
    k.train();
    k.tret(H2C);
    let t = k.t();
    k.c.wire_hit(t, H2C);
    k.tret(H2C);
    for _ in 0..200 {
        k.clock(3, 3);
    }
    assert_eq!(k.times(Rule::LkRetryStart).len(), 1);
}
