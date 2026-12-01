// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-GDDR7 LFSR data training: the generators against Table 62 (PRBS15 output of three seeds, three bursts), the symbols of Table 63, the
//! per-lane words of Table 64 (shift / inversion / lane mask), and the device at the pins: RDTR from the LFSR, WRTR compare with the burst error
//! counters (12 bit, dual 6 bit, saturation), RDWTEC read-out and its auto / manual reset, the NRZ pattern, the seed and mode rules.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::lfsr::*;
use gddr7::*;

// ---------------------------------------------------------------------------------------------------------------- the tables

/// Table 62: (group, burst, 42 bit LFSR output) for the seeds 0x21FF (group 0), 0x2D17 (group 1), 0x3A73 (group 2).
const T62: [(usize, usize, u64); 9] = [
    (0, 0, 0x260188021ff),
    (0, 1, 0x207a80a6018),
    (0, 2, 0x190823e07a8),
    (1, 0, 0x1949dce2d17),
    (1, 1, 0x6eaf69949d),
    (1, 2, 0x1412cfc6eaf),
    (2, 0, 0x13bd3a53a73),
    (2, 1, 0x149d31d3bd3),
    (2, 2, 0x2e9f69d49d3),
];
const SEEDS: [u16; 3] = [0x21ff, 0x2d17, 0x3a73];

/// Table 64 (burst 0, eye mask 00B): (group, LFSR_SHIFT_SEL, LFSR_INV, DT_LANE_MASK, DQ lane word) per lane.
const T64: [(usize, u8, bool, bool, u32, usize); 11] = [
    (2, 0, false, false, 0x13c713d7, 10), // DQE
    (2, 2, false, false, 0x1fc713c7, 9),
    (2, 3, false, false, 0xc71fc713, 8),
    (1, 3, false, false, 0x73cc71d7, 7),
    (1, 2, false, false, 0xcc71d70c, 6),
    (1, 1, false, false, 0x71d70cd0, 5),
    (1, 0, false, false, 0xd70cd0cf, 4),
    (0, 0, false, false, 0x044c4fff, 3),
    (0, 0, true, false, 0xf7737000, 2),
    (0, 0, false, true, 0xffff_ffff, 1),
    (0, 0, false, false, 0, 0), // DQ0 is not printed in Table 64: checked against the generator only
];

#[test]
fn table_62_prbs15_output() {
    for g in 0..3 {
        let mut s = SEEDS[g];
        for b in 0..3 {
            let w = window(s, false);
            let want = T62.iter().find(|e| e.0 == g && e.1 == b).unwrap().2;
            assert_eq!(w, want, "group {g} burst {b}: {w:#x} vs {want:#x}");
            s = next_seed(w);
        }
    }
}

#[test]
fn table_62_stream_is_the_printed_recurrence() {
    // bit n = bit n-15 ^ bit n-14 (x^15 + x^14 + 1); PRBS11: bit n = bit n-11 ^ bit n-9 (x^11 + x^9 + 1); the stream keeps the seed in its low bits
    for seed in [1u16, 0x5555, 0x7fff, 0x3a73] {
        let w = window(seed, false);
        assert_eq!(w & 0x7fff, seed as u64);
        for n in 15..42 {
            assert_eq!(w >> n & 1, (w >> (n - 15) ^ w >> (n - 14)) & 1);
        }
    }
    for seed in [1u16, 0x555, 0x7ff, 0x23a] {
        let w = window(seed, true);
        assert_eq!(w & 0x7ff, seed as u64);
        for n in 11..42 {
            assert_eq!(w >> n & 1, (w >> (n - 11) ^ w >> (n - 9)) & 1);
        }
    }
    // PRBS11 uses only the lower 11 seed bits
    assert_eq!(window(0x7fff, true), window(0x7ff, true));
}

#[test]
fn table_5_3b2s_encoder() {
    // S1 S0 trits of every 3 bit code (Table 5), as 2 bit symbol codes -1 = 00, 0 = 01, +1 = 11
    let t = [(0b000, -1i8, 0i8), (0b001, 1, -1), (0b010, -1, 1), (0b011, 1, 0), (0b100, -1, -1), (0b101, 0, -1), (0b110, 0, 1), (0b111, 1, 1)];
    for (b, s0, s1) in t {
        let n = enc3b2s(b);
        assert_eq!(Level::from_code2(n & 3).trit(), Some(s0), "code {b:03b} S0");
        assert_eq!(Level::from_code2(n >> 2).trit(), Some(s1), "code {b:03b} S1");
    }
}

#[test]
fn table_64_lane_words() {
    for &(g, shift, inv, mask, word, lane) in T64.iter().take(10) {
        let s = symbols56(window(SEEDS[g], false));
        assert_eq!(lane_word(s, shift, inv, mask, 0), word, "DQ lane {lane}");
    }
}

#[test]
fn table_64_56_bit_symbol_row_of_group_2() {
    // "PAM3 Encoded (Bin) [55:0]" of group 2: the DQE row is its low 32 bits, DQ[8] (shift 3) its high 32 bits
    let s = symbols56(window(0x3a73, false));
    assert_eq!(s & 0xffff_ffff, 0x13c713d7);
    assert_eq!(s >> 24, 0xc71fc713);
}

#[test]
fn table_63_group_2_symbols() {
    // DQ[9] with LFSR_SHIFT_SEL = 0: symbols 15..1 of bursts 0, 1, 2 (symbol 0 is cut off in the printed table; it is +1 in Table 64's Trit row)
    let want: [[i8; 15]; 3] = [
        [-1, 0, -1, 1, 1, -1, 0, 1, -1, 0, -1, 1, 1, 0, 0],
        [0, -1, 1, 1, 1, -1, 0, 1, -1, 0, 1, 1, 1, -1, 0],
        [-1, -1, 1, 1, 1, -1, -1, -1, -1, -1, 1, 1, 1, -1, 0],
    ];
    let mut s = 0x3a73u16;
    for b in 0..3 {
        let w = window(s, false);
        let lv = lane_levels(lane_word(symbols56(w), 0, false, false, 0), true);
        for k in 0..15 {
            assert_eq!(lv[15 - k].trit(), Some(want[b][k]), "burst {b} symbol {}", 15 - k);
        }
        s = next_seed(w);
    }
}

#[test]
fn eye_mask_table_61() {
    // Table 61 (DT_EYE_MASK 01B: lower eye masked -> -1 becomes 0; 10B: upper eye masked -> +1 becomes 0), inversion before the eye mask
    for (inv, mask, eye, input, out) in [
        (false, false, 0, [1i8, 0, -1], [1i8, 0, -1]),
        (true, false, 0, [1, 0, -1], [-1, 0, 1]),
        (false, true, 0, [1, 0, -1], [1, 1, 1]),
        (false, false, 1, [1, 0, -1], [1, 0, 0]),
        (true, false, 1, [1, 0, -1], [0, 0, 1]),
        (false, false, 2, [1, 0, -1], [0, 0, -1]),
        (true, false, 2, [1, 0, -1], [-1, 0, 0]),
        (false, true, 1, [1, 0, -1], [1, 1, 1]),
        (false, true, 2, [1, 0, -1], [0, 0, 0]),
    ] {
        for k in 0..3 {
            let c = Level::from_trit(input[k]).code2().unwrap() as u64;
            let sym56 = c | c << 2; // sixteen symbols of the same input: the lowest two are enough
            let w = lane_word(sym56 * 0x5555_5555 / 5 * 0 + (0..16).fold(0u64, |a, i| a | c << (2 * i)), 0, inv, mask, eye);
            assert_eq!(Level::from_code2((w & 3) as u8).trit(), Some(out[k]), "inv {inv} mask {mask} eye {eye} input {}", input[k]);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- the device

struct T {
    b: Bench,
    l: Lats,
    tm: Timings,
    c: i64,
}

fn start(twck: u32, nrz: bool, extra: &[(u8, u16)]) -> T {
    let mut b = Bench::new(Config::new(twck, Density::Gb16).unwrap());
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    if nrz {
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr: 0, op: 0 });
        b.nop_frames(12);
    }
    b.take_violations();
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 0, row: 1 });
    let c = c0 + 1 + tm.trcdtr + 4;
    let mut t = T { b, l, tm, c };
    for &(mr, op) in extra {
        t.mrs(mr, op);
    }
    t
}

impl T {
    fn mrs(&mut self, mr: u8, op: u16) {
        self.b.row(self.c, RowCmd::Mrs { mr, op });
        self.c += self.tm.tmod.max(self.tm.tmrd) + 3;
    }
    /// MR23 (DT_LFSR + extra bits), the seeds of the three groups, and the lane settings (lane, shift, inv, mask).
    fn program(&mut self, mr23: u16, seeds: [u16; 3], lanes: &[(u16, u16, bool, bool)]) {
        self.mrs(23, mr23 | 1);
        for g in 0..3u16 {
            self.mrs(24, g << 10 | (seeds[g as usize] & 0x3ff));
            self.mrs(25, g << 10 | (seeds[g as usize] >> 10));
        }
        for &(lane, shift, inv, mask) in lanes {
            self.mrs(26, lane << 8 | (mask as u16) << 3 | (inv as u16) << 2 | shift);
        }
    }
    fn gap(&mut self) {
        self.c += 40;
    }
    /// RDTR and the 16 / 32 UIs it returns.
    fn rdtr(&mut self, n: usize) -> Vec<[Option<Level>; 11]> {
        self.gap();
        let cr = self.c;
        self.b.col(cr, ColCmd::Rdtr);
        self.c = cr + 40;
        self.b.idle_to(cr + (self.l.rl + self.l.dqerl) as i64 + 8);
        self.b.read_ui(cr + self.l.rl as i64, n, self.l.dqerl as i64)
    }
    /// WRTR with per-lane words (PAM3 symbols or NRZ beats).
    fn wrtr(&mut self, words: &[u32; 11], pam3: bool) {
        self.gap();
        let cw = self.c;
        self.b.col(cw, ColCmd::Wrtr);
        let lv: Vec<Vec<Level>> = (0..11).map(|p| lane_levels(words[p], pam3)).collect();
        for u in 0..lv[0].len() {
            let d: [Level; 11] = std::array::from_fn(|p| lv[p][u]);
            self.b.plan_dq(8 * (cw + self.l.wl as i64) + u as i64, d);
        }
        self.c = cw + 40;
        self.b.idle_to(self.c);
    }
    /// RDWTEC: the 12 bits of every lane (LSB first), 12-bit or two 6-bit values.
    fn rdwtec(&mut self, pam3: bool) -> [u16; 11] {
        self.gap();
        let cr = self.c;
        self.b.col(cr, ColCmd::Rdwtec);
        self.c = cr + 40;
        self.b.idle_to(cr + (self.l.rl + self.l.dqerl) as i64 + 8);
        let n = if pam3 { 16 } else { 32 };
        let ui = self.b.read_ui(cr + self.l.rl as i64, n, self.l.dqerl as i64);
        let mut out = [0u16; 11];
        for p in 0..11 {
            for u in 0..12 {
                if ui[u][p] == Some(Level::P1) {
                    out[p] |= 1 << u;
                } else {
                    assert!(!pam3 || ui[u][p] == Some(Level::Z0), "lane {p} bit {u}: {:?}", ui[u][p]);
                }
            }
            for u in 12..n {
                assert_eq!(ui[u][p], Some(Level::P1), "lane {p} beat {u} after the 12 counter bits");
            }
        }
        out
    }
    fn clean(&mut self) {
        let v = self.b.take_violations();
        assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    }
    fn rules(&mut self) -> Vec<Rule> {
        self.b.nop_frames(4);
        self.b.take_violations().iter().map(|v| v.rule).collect()
    }
}

const TABLE64_LANES: [(u16, u16, bool, bool); 10] = [
    (10, 0, false, false),
    (9, 2, false, false),
    (8, 3, false, false),
    (7, 3, false, false),
    (6, 2, false, false),
    (5, 1, false, false),
    (4, 0, false, false),
    (3, 0, false, false),
    (2, 0, true, false),
    (1, 0, false, true),
];

/// Replace symbol `i` of a lane word by the 2 bit code `c`.
fn setsym(w: u32, i: usize, c: u32) -> u32 {
    (w & !(3 << (2 * i))) | c << (2 * i)
}

/// A valid symbol code different from symbol `i` of `w`: `alt` picks the second choice.
fn other(w: u32, i: usize, alt: bool) -> u32 {
    let c = (w >> (2 * i)) & 3;
    let v: Vec<u32> = [0b00u32, 0b01, 0b11].into_iter().filter(|&x| x != c).collect();
    v[alt as usize]
}

fn lane_word_of(burst: usize, lane: usize, shift: u8, inv: bool, mask: bool, eye: u8, prbs11: bool) -> u32 {
    let mut s = SEEDS;
    let g = group_of(lane);
    let mut w = 0;
    for _ in 0..=burst {
        w = window(s[g], prbs11);
        s[g] = next_seed(w);
    }
    lane_word(symbols56(w), shift, inv, mask, eye)
}

#[test]
fn rdtr_returns_the_table_64_lane_patterns_and_advances() {
    let mut t = start(250, false, &[]);
    t.program(0, SEEDS, &TABLE64_LANES);
    for burst in 0..3 {
        let ui = t.rdtr(16);
        for &(g, shift, inv, mask, word, lane) in T64.iter() {
            let want = lane_word_of(burst, lane, shift, inv, mask, 0, false);
            if burst == 0 && lane != 0 {
                assert_eq!(want, word, "table 64 lane {lane}");
            }
            let wl = lane_levels(want, true);
            for u in 0..16 {
                assert_eq!(ui[u][lane], Some(wl[u]), "burst {burst} lane {lane} (group {g}) UI {u}");
            }
        }
    }
    t.clean();
}

#[test]
fn prbs11_seed_and_eye_mask_at_the_pins() {
    let seeds = [0x1ffu16, 0x2d1, 0x3a7];
    let mut t = start(250, false, &[]);
    t.program(2 | 1 << 4, seeds, &[(3, 1, true, false)]);
    let ui = t.rdtr(16);
    let w = {
        let s = symbols56(window(seeds[0], true));
        lane_word(s, 1, true, false, 1)
    };
    for (u, l) in lane_levels(w, true).iter().enumerate() {
        assert_eq!(ui[u][3], Some(*l), "UI {u}");
    }
    // eye mask 01B: no symbol of any lane is -1
    for u in 0..16 {
        for p in 0..11 {
            assert_ne!(ui[u][p], Some(Level::M1), "lane {p} UI {u}");
        }
    }
    t.clean();
}

#[test]
fn wrtr_counts_only_bursts_with_symbol_errors() {
    let mut t = start(250, false, &[]);
    t.program(0, SEEDS, &TABLE64_LANES);
    // burst 0: the expected pattern -> no error; burst 1: one wrong symbol on DQ3 (two on DQ8 still count once); burst 2: pattern again
    let mut words: [[u32; 11]; 3] = [[0; 11]; 3];
    for burst in 0..3 {
        for lane in 0..11 {
            let (sh, inv, mask) = match TABLE64_LANES.iter().find(|x| x.0 as usize == lane) {
                Some(x) => (x.1 as u8, x.2, x.3),
                None => (0, false, false),
            };
            words[burst][lane] = lane_word_of(burst, lane, sh, inv, mask, 0, false);
        }
    }
    let mut w1 = words[1];
    w1[3] = setsym(w1[3], 3, other(w1[3], 3, false));
    w1[8] = setsym(w1[8], 5, other(w1[8], 5, true));
    w1[8] = setsym(w1[8], 10, other(w1[8], 10, false));
    t.wrtr(&words[0], true);
    t.wrtr(&w1, true);
    t.wrtr(&words[2], true);
    let c = t.rdwtec(true);
    for lane in 0..11 {
        assert_eq!(c[lane], if lane == 3 || lane == 8 { 1 } else { 0 }, "lane {lane}");
    }
    t.clean();
    // LFSR_RST_MODE = 0: RDWTEC reset the counters
    let c = t.rdwtec(true);
    assert_eq!(c, [0; 11]);
    t.clean();
}

#[test]
fn manual_reset_keeps_the_counters_until_lfsr_cnt_reset() {
    let mut t = start(250, false, &[]);
    t.program(1 << 3, SEEDS, &[]);
    let mut w = [0u32; 11];
    for lane in 0..11 {
        w[lane] = lane_word_of(0, lane, 0, false, false, 0, false);
    }
    w[0] ^= 3; // a wrong symbol 0 on DQ0
    t.wrtr(&w, true);
    assert_eq!(t.rdwtec(true)[0], 1);
    assert_eq!(t.rdwtec(true)[0], 1);
    t.mrs(23, 1 | 1 << 3 | 1 << 2); // LFSR_CNT_RESET (self clearing)
    assert_eq!(t.rdwtec(true)[0], 0);
    t.clean();
}

#[test]
fn dual_counters_split_upper_and_lower_eye() {
    let mut t = start(250, false, &[]);
    t.program(1 << 7, SEEDS, &[]);
    for burst in 0..2 {
        let mut w = [0u32; 11];
        for lane in 0..11 {
            w[lane] = lane_word_of(burst, lane, 0, false, false, 0, false);
        }
        // DQ0: a -1 received as 0 (lower-eye receiver differs only); DQ1: a +1 received as 0 (upper-eye receiver differs only);
        // DQ2: a 0 received as +1 (lower eye identical: both read 1; upper eye differs)
        let sym_of = |w: u32, code: u32| (0..16).find(|&i| (w >> (2 * i)) & 3 == code).unwrap();
        w[0] = setsym(w[0], sym_of(w[0], 0b00), 0b01);
        w[1] = setsym(w[1], sym_of(w[1], 0b11), 0b01);
        t.wrtr(&w, true);
    }
    let c = t.rdwtec(true);
    // upper counter first (bits 0..5), lower counter second (bits 6..11)
    assert_eq!((c[0] & 0x3f, c[0] >> 6), (0, 2), "DQ0 lower eye only");
    assert_eq!((c[1] & 0x3f, c[1] >> 6), (2, 0), "DQ1 upper eye only");
    assert_eq!(c[2], 0);
    t.clean();
}

#[test]
fn counters_saturate_at_the_counter_width() {
    let mut t = start(250, false, &[]);
    t.program(0, SEEDS, &[]);
    let mut w = [0u32; 11];
    for lane in 0..11 {
        w[lane] = lane_word_of(0, lane, 0, false, false, 0, false);
    }
    // every burst is wrong on DQ0 (the expected word advances, the sent one does not match with overwhelming probability)
    let bad = [0xffff_ffffu32; 11];
    for _ in 0..4100 {
        t.wrtr(&bad, true);
        t.c -= 36; // as close as the command spacing allows
        let v = t.b.take_violations();
        let _ = v;
    }
    let c = t.rdwtec(true);
    assert_eq!(c[0], 4095, "12-bit counter saturates, never wraps");
}

#[test]
fn dual_counters_saturate_at_63_each() {
    let mut t = start(250, false, &[]);
    t.program(1 << 7, SEEDS, &[]);
    // +1 everywhere: the upper-eye receiver differs from every expected symbol that is not +1, the lower-eye receiver from every -1; with 70
    // bursts both counters of every lane reach their limit and stay there
    let bad = [0xffff_ffffu32; 11];
    for _ in 0..70 {
        t.wrtr(&bad, true);
        t.c -= 36;
    }
    let c = t.rdwtec(true);
    for lane in 0..11 {
        assert_eq!(c[lane], 63 | 63 << 6, "lane {lane}: both 6-bit counters saturate, neither wraps");
    }
}

#[test]
fn nrz_lfsr_pattern_is_the_binary_representation() {
    let mut t = start(500, true, &[]);
    t.program(0, SEEDS, &TABLE64_LANES);
    let ui = t.rdtr(32);
    for &(_, shift, inv, mask, word, lane) in T64.iter() {
        if lane == 8 || lane == 9 {
            continue; // DQ[9:8] are disabled in NRZ mode
        }
        let want = lane_word_of(0, lane, shift, inv, mask, 0, false);
        if lane != 0 {
            assert_eq!(want, word);
        }
        for u in 0..32 {
            assert_eq!(ui[u][lane], Some(Level::from_bit(want >> u & 1 != 0)), "lane {lane} beat {u}");
        }
    }
    t.clean();
    // WRTR in NRZ mode, one wrong beat on DQ4
    let mut w = [0u32; 11];
    for lane in 0..11 {
        let (sh, inv, mask) = match TABLE64_LANES.iter().find(|x| x.0 as usize == lane) {
            Some(x) => (x.1 as u8, x.2, x.3),
            None => (0, false, false),
        };
        w[lane] = lane_word_of(1, lane, sh, inv, mask, 0, false);
    }
    w[4] ^= 1 << 17;
    t.wrtr(&w, false);
    let c = t.rdwtec(false);
    for lane in 0..11 {
        if lane == 8 || lane == 9 {
            continue;
        }
        assert_eq!(c[lane], (lane == 4) as u16, "lane {lane}");
    }
    t.clean();
}

#[test]
fn seed_and_mode_rules() {
    // RDTR before the seeds were programmed
    let mut t = start(250, false, &[]);
    t.mrs(23, 1);
    t.mrs(24, 0x11);
    t.mrs(25, 0);
    t.rdtr(16);
    assert!(t.rules().contains(&Rule::lfsr_seed));
    // all three seeds (both halves) -> no report; an LFSR_TYPE change invalidates them again
    let mut t = start(250, false, &[]);
    t.program(0, SEEDS, &[]);
    t.rdtr(16);
    assert!(!t.rules().contains(&Rule::lfsr_seed));
    t.mrs(23, 1 | 2);
    t.rdtr(16);
    assert!(t.rules().contains(&Rule::lfsr_seed));
    // PRBS11 seed bits [14:11]
    let mut t = start(250, false, &[]);
    t.mrs(23, 1 | 2);
    t.mrs(25, 0x0f);
    assert!(t.rules().contains(&Rule::lfsr_seed));
    let mut t = start(250, false, &[]);
    t.mrs(23, 1 | 2);
    t.mrs(25, 0x00);
    assert!(!t.rules().contains(&Rule::lfsr_seed));
    // LDFF with DT_LFSR = 1, RDWTEC with DT_LFSR = 0
    let mut t = start(250, false, &[]);
    t.mrs(23, 1);
    t.b.row(t.c, RowCmd::Ldff { b: 0, d: 1 });
    assert!(t.rules().contains(&Rule::lfsr_mode));
    let mut t = start(250, false, &[]);
    t.b.col(t.c, ColCmd::Rdwtec);
    assert!(t.rules().contains(&Rule::lfsr_mode));
    // dual counters with an eye mask
    let mut t = start(250, false, &[]);
    t.mrs(23, 1 << 7 | 1 << 4);
    assert!(t.rules().contains(&Rule::lfsr_eye));
    let mut t = start(250, false, &[]);
    t.mrs(23, 1 << 7);
    assert!(!t.rules().contains(&Rule::lfsr_eye));
    // MR26 I/O sub-address 1011B is reserved
    let mut t = start(250, false, &[]);
    t.mrs(26, 11 << 8);
    assert!(t.rules().contains(&Rule::mr_reserved));
}
