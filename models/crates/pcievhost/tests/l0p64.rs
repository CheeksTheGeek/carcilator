// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! L0p at 64.0 GT/s (1b/1b), PCI Express Base 6.0 4.2.6.7 pp.445-450: the 1b/1b lane checker (`Checker64`) on the transmit pins of a real x8 node through a
//! down-size and an up-size, and one defect per rule put into that recording (the negatives: each must raise its own id).

use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::specphy::checker::Checker64;
use pcievhost::specphy::flit::{eieos_1b, eios_1b, sds_1b};
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::{FlitPort, TrainNode};

type Row = [u16; 16];

/// A Flit Mode Port that sends IDLE flits and drops what it receives.
struct Idle;

impl FlitPort for Idle {
    fn tx(&mut self) -> [u8; 242] {
        [0; 242]
    }
    fn rx(&mut self, _: &[u8; 242], _: bool) {}
}

/// What the recorded run did: the rows of the DSP's transmit pins from the start of the 64.0 GT/s stream (row, electrical idle mask), and the index of the first
/// row of each width change.
struct Rec {
    rows: Vec<(Row, u16)>,
    /// (first row after the request, width asked for)
    marks: Vec<(usize, usize)>,
    /// The Transmitter Precoding setting at the first row and the rows (relative to it) where it changed: the node's own checker starts over at each.
    pre0: bool,
    flips: Vec<(usize, bool)>,
}

fn record(plan: &[usize]) -> Rec {
    let (mut cd, mut cu) = (Cfg::new(Role::Dsp, 8, 5), Cfg::new(Role::Usp, 8, 5));
    for c in [&mut cd, &mut cu] {
        c.flit = true;
        c.l0p = true;
    }
    let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
    d.set_flit_port(Box::new(Idle));
    u.set_flit_port(Box::new(Idle));
    d.request_speed(5);
    let (mut dp, mut up) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
    let mut rows: Vec<(Row, u16)> = vec![];
    let mut start = 0usize;
    let mut prev_idle = true;
    let mut flips: Vec<(usize, bool)> = vec![];
    let mut pre_now = false;
    let mut pre0 = false;
    let step = |d: &mut TrainNode, u: &mut TrainNode, dp: &mut PinsOut, up: &mut PinsOut| {
        let a = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out, rx_detect: 0, not_reset: true });
        let b = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
        *dp = a;
        *up = b;
    };
    let mut l0 = false;
    for _ in 0..8_000_000u64 {
        step(&mut d, &mut u, &mut dp, &mut up);
        let idle = dp.elec_idle_out == 0xffff;
        // the stream the checker sees starts at the last electrical idle exit before L0 at 64.0 GT/s (the rows before it are other rates and training phases)
        if d.core.tx_precode != pre_now {
            pre_now = d.core.tx_precode;
            flips.push((rows.len(), pre_now));
        }
        if d.rate() == 5 && prev_idle && !idle {
            start = rows.len();
            pre0 = pre_now;
        }
        rows.push((dp.link_out, dp.elec_idle_out));
        prev_idle = idle;
        if d.core.is_l0() && u.core.is_l0() && d.rate() == 5 && u.rate() == 5 && d.core.stats.slots > 100 {
            l0 = true;
            break;
        }
    }
    rows.drain(..start);
    assert!(l0, "no L0 at 64.0 GT/s");
    let mut marks = vec![];
    let mut width = 8;
    for (n, &to) in plan.iter().enumerate() {
        for _ in 0..40_000 {
            step(&mut d, &mut u, &mut dp, &mut up);
            rows.push((dp.link_out, dp.elec_idle_out));
        }
        let (a, b) = if n % 2 == 0 { (&mut d, &mut u) } else { (&mut u, &mut d) };
        a.l0p_resize(to, true).unwrap();
        b.l0p_resize(to, false).unwrap();
        marks.push((rows.len(), to));
        for _ in 0..400_000u64 {
            step(&mut d, &mut u, &mut dp, &mut up);
            rows.push((dp.link_out, dp.elec_idle_out));
            if d.l0p_width() == (to, to) && u.l0p_width() == (to, to) {
                break;
            }
        }
        assert_eq!(d.l0p_width(), (to, to), "{:?}", d.l0p_log);
        width = to;
    }
    let _ = width;
    for _ in 0..40_000 {
        step(&mut d, &mut u, &mut dp, &mut up);
        rows.push((dp.link_out, dp.elec_idle_out));
    }
    let flips: Vec<(usize, bool)> = flips.into_iter().filter(|f| f.0 > start).map(|f| (f.0 - start, f.1)).collect();
    Rec { rows, marks, pre0, flips }
}

impl Rec {
    /// The lane checker over `rows` (a prefix of the recording, possibly with defects): like the node's own, it starts over when Transmitter Precoding changes.
    fn check(&self, rows: &[(Row, u16)]) -> Checker64 {
        let mut c = Checker64::new(8, self.pre0, false);
        let mut old = vec![];
        let mut next = 0;
        for (i, (r, m)) in rows.iter().enumerate() {
            if next < self.flips.len() && self.flips[next].0 == i {
                old.extend(std::mem::take(&mut c.violations));
                c = Checker64::new(8, self.flips[next].1, false);
                next += 1;
            }
            if *m == 0xffff {
                c.idle();
            } else {
                c.clock_masked(r, *m);
            }
        }
        old.extend(std::mem::take(&mut c.violations));
        c.violations = old;
        c
    }
}

/// The row of the first partially idle row at or after `from` (a SKP OS time in which some lanes send an EIOS), and the lanes that are idle in it.
fn first_partial(rows: &[(Row, u16)], from: usize, active: usize) -> (usize, u16) {
    let live: u16 = ((1u32 << active) - 1) as u16;
    for (i, (_, m)) in rows.iter().enumerate().skip(from) {
        // lanes of the active width that are idle while others are not: the EIOS lanes' remaining 24 symbols
        if *m & live != 0 && *m & live != live {
            return (i, *m & live);
        }
    }
    panic!("no down-size SKP OS time");
}

#[test]
fn a_real_down_and_up_size_is_clean_and_the_checker_follows_the_width() {
    let rec = record(&[4, 8]);
    let c = rec.check(&rec.rows);
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(5).collect::<Vec<_>>());
    assert_eq!(c.active_width(), 8);
    assert!(c.flits > 100, "{} flits", c.flits);
    // after the down-size alone it is x4
    let (cut, _) = first_partial(&rec.rows, rec.marks[0].0, 8);
    let c = rec.check(&rec.rows[..cut + 200]);
    assert!(c.violations.is_empty(), "{:?}", c.violations);
    assert_eq!(c.active_width(), 4);
}

#[test]
fn neg_phy6_l0p_10_eios_lanes_not_a_contiguous_set_at_the_top() {
    let rec = record(&[4]);
    let (i, _) = first_partial(&rec.rows, rec.marks[0].0, 8);
    // the first row of the SKP OS time is 16 rows before the first idle row of the EIOS lanes' 24 spare symbols
    let start = i - 16;
    let mut rows = rec.rows[..start + 40 + 300].to_vec();
    // lanes 3 and 4 swap their roles: lane 3 sends the EIOS, lane 4 the SKP OS content of lane 3
    for t in 0..40 {
        let (a, b) = (rows[start + t].0[3], rows[start + t].0[4]);
        // lane 4 would carry lane 3's SKP symbols and lane 3 the EIOS: swap the two columns
        rows[start + t].0[3] = b;
        rows[start + t].0[4] = a;
        let m = rows[start + t].1;
        let (m3, m4) = ((m >> 3) & 1, (m >> 4) & 1);
        rows[start + t].1 = (m & !0b11000) | (m4 << 3) | (m3 << 4);
    }
    let c = rec.check(&rows);
    assert_eq!(c.ids(), vec!["PHY6-L0P-10"], "{:?}", c.violations);
}

#[test]
fn neg_phy6_l0p_11_eios_pattern_of_a_lane_being_turned_off() {
    let rec = record(&[4]);
    let (i, _) = first_partial(&rec.rows, rec.marks[0].0, 8);
    let start = i - 16;
    let mut rows = rec.rows[..start + 40 + 300].to_vec();
    // symbols 12 and 13 of lane 6's EIOS are wrong: still an EIOS by the 5-of-8 rule on the first eight symbols, but not the 1b/1b EIOS pattern
    rows[start + 12].0[6] ^= 0x55;
    rows[start + 13].0[6] ^= 0x55;
    let c = rec.check(&rows);
    assert_eq!(c.ids(), vec!["PHY6-L0P-11"], "{:?}", c.violations);
}

#[test]
fn neg_phy6_l0p_02_a_down_size_leaves_a_width_that_is_not_x1_x2_x4_x8_x16() {
    let rec = record(&[4]);
    let (i, _) = first_partial(&rec.rows, rec.marks[0].0, 8);
    let start = i - 16;
    // lanes 4, 5 and 6 keep sending (the symbols of lane 0, which are SKP symbols), only lane 7 sends the EIOS: a x7 Link
    let mut rows = rec.rows[..start + 40 + 4].to_vec();
    for t in 0..40 {
        for l in 4..7 {
            rows[start + t].0[l] = rows[start + t].0[0];
        }
        rows[start + t].1 &= !0b0111_0000;
        if t >= 16 {
            rows[start + t].1 |= 1 << 7;
        } else {
            rows[start + t].1 &= !(1 << 7);
        }
        rows[start + t].0[7] = rec.rows[start + t].0[7];
    }
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-02"), "{:?}", c.violations);
}

/// The rows of the recording from the request of the up-size on: the lane that starts first, the row index of its first unit, and its first row after the SKP OS.
fn up_episode(rec: &Rec) -> (usize, usize) {
    let from = rec.marks[1].0;
    // the first row at or after the request in which a lane above x4 is not idle
    let live: u16 = 0b1111_0000;
    for (i, (_, m)) in rec.rows.iter().enumerate().skip(from) {
        if *m & live != live {
            let lane = (4..8).find(|l| (m >> l) & 1 == 0).unwrap();
            return (i, lane);
        }
    }
    panic!("no lane started");
}

#[test]
fn neg_phy6_l0p_03_and_04_a_lane_that_is_driven_silent_or_restarts_too_early() {
    let rec = record(&[4, 8]);
    let (i, lane) = up_episode(&rec);
    // the first unit of the lane is its EIEOS (8 x 00h, 8 x FFh): 16 rows
    assert_eq!(rec.rows[i].0[lane], 0x00);
    assert_eq!(rec.rows[i + 15].0[lane], 0xFF);
    // L0P-03: the lane is not marked idle and carries 16 silent symbols
    let mut rows = rec.rows[..i + 100].to_vec();
    for t in 0..16 {
        rows[i + t].0[lane] = 0;
    }
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-03"), "{:?}", c.violations);
    // L0P-04: the lane's idle time ends 10 ns (80 rows) after the EIOS' idle began: its EIEOS is moved to the row 80 after the down-size
    let (j, _) = first_partial(&rec.rows, rec.marks[0].0, 8);
    let k = j + 80;
    let mut rows = rec.rows[..k + 100].to_vec();
    for t in 0..16 {
        rows[k + t].0[lane] = rec.rows[i + t].0[lane];
        rows[k + t].1 &= !(1 << lane);
    }
    let c = rec.check(&rows);
    assert_eq!(c.ids(), vec!["PHY6-L0P-04"], "{:?}", c.violations);
    // the same restart after 200 rows (25 ns) is clean
    let k = j + 200;
    let mut rows = rec.rows[..k + 100].to_vec();
    for t in 0..16 {
        rows[k + t].0[lane] = rec.rows[i + t].0[lane];
        rows[k + t].1 &= !(1 << lane);
    }
    let c = rec.check(&rows);
    assert!(c.violations.is_empty(), "{:?}", c.violations);
}

/// The units of the lane that started the up-size, as (row of the first symbol, first symbol): the lane is not idle in them.
fn units(rec: &Rec, lane: usize, from: usize) -> Vec<(usize, u8)> {
    let mut v = vec![];
    let mut i = from;
    while i < rec.rows.len() && rec.rows[i].1 >> lane & 1 == 0 {
        let first = rec.rows[i].0[lane] as u8;
        // a SKP OS is 40 symbols, the other units 16
        let n = if first == 0xF0 { 40 } else { 16 };
        v.push((i, first));
        i += n;
        if n == 40 {
            break;
        }
    }
    v
}

#[test]
fn neg_phy6_l0p_05_06_12_the_activation_sequence_of_a_lane() {
    let rec = record(&[4, 8]);
    let (i, lane) = up_episode(&rec);
    let us = units(&rec, lane, i);
    // E, TS1 ..., TS2 ..., SDS, SDS, SKP
    assert_eq!(us[0].1, 0x00);
    let k = us.len();
    assert_eq!(us[k - 1].1, 0xF0, "{:02x?}", us.iter().map(|x| x.1).collect::<Vec<_>>());
    assert_eq!((us[k - 2].1, us[k - 3].1), (0xB1, 0xB1));
    assert!(us[1].1 == 0x1B && us[k - 4].1 == 0x39);
    // clean
    let end = us[k - 1].0 + 40 + 2000;
    let c = rec.check(&rec.rows[..end.min(rec.rows.len())]);
    assert!(c.violations.is_empty(), "{:?}", c.violations.iter().take(4).collect::<Vec<_>>());
    assert_eq!(c.active_width(), 8);
    // L0P-05: a TS1 where a TS2 was (after TS2 units)
    let ts2 = us.iter().position(|x| x.1 == 0x39).unwrap();
    let ts1 = us[1].0;
    let mut rows = rec.rows[..us[k - 1].0 + 40].to_vec();
    let at = us[ts2 + 3].0;
    for t in 0..16 {
        rows[at + t].0[lane] = rec.rows[ts1 + t].0[lane];
    }
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-05"), "{:?}", c.violations);
    // L0P-05: no EIEOS first (the lane starts with a TS1)
    let mut rows = rec.rows[..us[3].0 + 16].to_vec();
    for t in 0..16 {
        rows[us[0].0 + t].0[lane] = rec.rows[us[1].0 + t].0[lane];
    }
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-05"), "{:?}", c.violations);
    // L0P-06: a TS2 where the SKP OS is due after the SDS pair
    let mut rows = rec.rows[..us[k - 1].0 + 40].to_vec();
    for t in 0..16 {
        rows[us[k - 1].0 + t].0[lane] = rec.rows[us[ts2].0 + t].0[lane];
    }
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-06"), "{:?}", c.violations);
    // L0P-12: the SDS pair is not the Table 4-43 pattern (a symbol of the second SDS is wrong)
    let mut rows = rec.rows[..us[k - 1].0 + 40 + 1000].to_vec();
    rows[us[k - 2].0 + 9].0[lane] ^= 0x01;
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-12"), "{:?}", c.violations);
    // L0P-12: a single SDS before the SKP OS (the second SDS is a TS2 unit)
    let mut rows = rec.rows[..us[k - 1].0 + 40].to_vec();
    for t in 0..16 {
        rows[us[k - 2].0 + t].0[lane] = rec.rows[us[ts2].0 + t].0[lane];
    }
    let c = rec.check(&rows);
    assert!(c.ids().contains(&"PHY6-L0P-12") || c.ids().contains(&"PHY6-L0P-05"), "{:?}", c.violations);
    // the patterns the test relied on
    assert_eq!(eieos_1b().len() + eios_1b().len() + sds_1b().len(), 48);
}
