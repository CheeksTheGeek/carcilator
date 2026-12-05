// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eARC (HDMI 2.1 section 9.5): the Common Mode Data Channel (CMDC) line model and checker ([`CmChecker`], [`EarcRule`]), the eARC TX (Master, in the sink) and eARC RX
//! (Slave, in the source) nodes with the discovery / disconnect state machines of Figures 9-22 and 9-23, the COMMA sequence, the packet / command / transaction layer,
//! the heartbeat and status registers, latency control and the RX Capabilities Data Structure ([`cds`]); the Differential Mode Audio Channel is [`dmac`].
//!
//! Line abstraction (defined here, the text has no digital pin model): the CMDC is one wire whose level is driven by at most one side at a time. Each side
//! presents `Option<bool>` (`None`: high impedance); the resolved level is the driven level or the idle level high. A burst is biphase-mark coded: the level toggles at
//! the start of every bit and in the middle of a 1 bit ([`Burst`]). Physical HPD is a separate wire driven by the eARC TX. All times are picoseconds.

pub mod cds;
pub mod dmac;
pub mod nodes;

pub use nodes::*;

use crate::earc_rules::EarcRule;
use crate::mutation::{enabled, lim};
use crate::rev::Rev;
use crate::{MS, Ps, US, Violation};
use std::collections::VecDeque;

/// Nominal CMDC bit time (Table 9-30 typical: 1 us) and the toggle time of a 1 bit (0.5 us).
pub const T_BIT: Ps = US;
pub const T_TGL: Ps = US / 2;
/// Idle gap after which a packet is over (3 bit times, defined here).
pub const QUIET: Ps = 3 * US;
pub const OP_READ: u8 = 0x01;
pub const OP_WRITE: u8 = 0x02;
pub const OP_ACK: u8 = 0x04;
pub const OP_NACK: u8 = 0x08;
pub const OP_CONT: u8 = 0x10;
pub const OP_STOP: u8 = 0x20;
pub const OP_RETRY: u8 = 0x40;
pub const DEV_STATUS: u8 = 0x74;
pub const DEV_CDS: u8 = 0xA0;
pub const REG_RX_STAT: u8 = 0xD0;
pub const REG_TX_STAT: u8 = 0xD1;
pub const REG_LATENCY: u8 = 0xD2;
pub const REG_LATENCY_REQ: u8 = 0xD3;

/// EARC_RX_STAT / EARC_TX_STAT bits (Table 9-37).
pub mod stat {
    pub const EARC_HPD: u8 = 0x01;
    pub const CAP_CHNG: u8 = 0x08;
    pub const STAT_CHNG: u8 = 0x10;
    pub const HDMI_HPD: u8 = 0x01;
    pub const CAP_CHNG_CONF: u8 = 0x08;
    pub const STAT_CHNG_CONF: u8 = 0x10;
    pub const EARC_VALID: u8 = 0x80;
    pub const RX_RESERVED: u8 = 0xE6;
    pub const TX_RESERVED: u8 = 0x66;
}

pub fn is_command_op(op: u8) -> bool {
    matches!(op, OP_READ | OP_WRITE | OP_ACK | OP_NACK | OP_CONT | OP_STOP | OP_RETRY)
}

/// The 5 ECC bits of Figure 9-27: BCH(15,10), G(x) = x^5 + x^4 + x^2 + 1, over C/D, Rsvd and the payload (most significant first).
pub fn ecc5(cd: bool, rsvd: bool, payload: u8) -> u8 {
    let d = (cd as u16) << 9 | (rsvd as u16) << 8 | payload as u16;
    let mut r = d << 5;
    for i in (5..15).rev() {
        if r & (1 << i) != 0 {
            r ^= 0b11_0101 << (i - 5);
        }
    }
    (r & 0x1F) as u8
}

/// A command / data packet (Figure 9-26) with its derived fields kept apart so that tests can corrupt each of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pkt {
    pub cd: bool,
    pub rsvd: bool,
    pub payload: u8,
    pub ecc: u8,
    pub parity: bool,
}

impl Pkt {
    pub fn new(cd: bool, payload: u8) -> Pkt {
        let ecc = ecc5(cd, false, payload);
        let mut p = Pkt { cd, rsvd: false, payload, ecc, parity: false };
        p.parity = p.parity_ok_value();
        p
    }
    pub fn cmd(op: u8) -> Pkt {
        Pkt::new(true, op)
    }
    pub fn data(b: u8) -> Pkt {
        Pkt::new(false, b)
    }
    fn parity_ok_value(&self) -> bool {
        (u32::from(self.cd) + u32::from(self.rsvd) + self.payload.count_ones() + self.ecc.count_ones()) % 2 == 1
    }
    /// The 26 bits: preamble 111111, sync 0000, C/D, Rsvd, payload (MSB first), ECC (MSB first), parity.
    pub fn bits(&self) -> Vec<bool> {
        let mut v = vec![true; 6];
        v.extend([false; 4]);
        v.push(self.cd);
        v.push(self.rsvd);
        v.extend((0..8).rev().map(|i| self.payload >> i & 1 != 0));
        v.extend((0..5).rev().map(|i| self.ecc >> i & 1 != 0));
        v.push(self.parity);
        v
    }
    /// A packet with the ECC replaced by a wrong value and the parity recomputed over it (so that only the ECC is wrong).
    pub fn bad_ecc(mut self) -> Pkt {
        self.ecc ^= 0x01;
        self.parity = self.parity_ok_value();
        self
    }
    /// A packet with only the parity bit wrong.
    pub fn bad_parity(mut self) -> Pkt {
        self.parity = !self.parity;
        self
    }
    fn from_bits(b: &[bool]) -> Pkt {
        let n = |r: std::ops::Range<usize>| b[r].iter().fold(0u8, |a, x| a << 1 | u8::from(*x));
        Pkt { cd: b[10], rsvd: b[11], payload: n(12..20), ecc: n(20..25), parity: b[25] }
    }
}

/// Timing of the bits of a burst (fault injection: the specified values by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitTime {
    pub bit: Ps,
    pub tgl: Ps,
    /// How long after the end of the last bit the sender releases the line.
    pub drive_stop: Ps,
}

impl Default for BitTime {
    fn default() -> BitTime {
        BitTime { bit: T_BIT, tgl: T_TGL, drive_stop: T_BIT }
    }
}

/// A driven burst: level changes (the first is the start of bit 0) and the release time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Burst {
    pub edges: Vec<Ps>,
    pub end: Ps,
    pub release: Ps,
}

impl Burst {
    /// The biphase-mark burst of `bits` starting at `t0`.
    pub fn bits(bits: &[bool], t0: Ps, bt: BitTime) -> Burst {
        let mut edges = Vec::new();
        for (i, b) in bits.iter().enumerate() {
            let s = t0 + i as Ps * bt.bit;
            edges.push(s);
            if *b {
                edges.push(s + bt.tgl);
            }
        }
        let end = t0 + bits.len() as Ps * bt.bit;
        Burst { edges, end, release: end + bt.drive_stop }
    }

    pub fn packet(p: &Pkt, t0: Ps, bt: BitTime) -> Burst {
        Burst::bits(&p.bits(), t0, bt)
    }

    /// COMMA ON of length `dur`: the alternating bits 1 0 1 0 ... (Figure 9-24) biphase-mark coded.
    pub fn comma_on(t0: Ps, dur: Ps, bt: BitTime) -> Burst {
        let mut edges = Vec::new();
        let mut t = t0;
        while t < t0 + dur {
            edges.push(t);
            edges.push(t + bt.tgl);
            edges.push(t + bt.bit);
            t += 2 * bt.bit;
        }
        edges.retain(|e| *e < t0 + dur);
        Burst { edges, end: t0 + dur, release: t0 + dur }
    }

    /// The level driven at `t` (`None` outside the burst). The line idles high, the first change goes low.
    pub fn level(&self, t: Ps) -> Option<bool> {
        if t < self.edges[0] || t >= self.release {
            return None;
        }
        Some(self.edges.partition_point(|e| *e <= t) % 2 == 0)
    }

    /// The next time the driven level changes or the burst ends after `t`.
    pub fn next(&self, t: Ps) -> Option<Ps> {
        let i = self.edges.partition_point(|e| *e <= t);
        let n = self.edges.get(i).copied();
        let r = (self.release > t).then_some(self.release);
        n.into_iter().chain(r).min()
    }
}

/// The result of decoding level changes into bits.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub bits: Vec<bool>,
    /// Intervals judged as a logical-0 bit time that were outside Table 9-30, and toggle times of 1 bits that were.
    pub bit_time_bad: Vec<Ps>,
    pub tgl_bad: Vec<Ps>,
    /// A half interval not followed by a second half (broken coding).
    pub broken: bool,
    /// End of the last decoded bit (nominal bit time).
    pub end: Ps,
    /// Number of edges consumed by the decoded bits (the rest are extra bits).
    pub used: usize,
}

/// Decode the biphase-mark bits of a burst from its edge times (the first edge is the start of bit 0). At most `max` bits.
pub fn decode_edges(e: &[Ps], max: usize) -> Decoded {
    let mut d = Decoded::default();
    let n = e.len();
    let thr = 750_000;
    let in_bit = |v: Ps| (lim("V21.cm_bit.min", 950_000)..=lim("V21.cm_bit.max", 1_050_000)).contains(&(v as i64));
    let in_tgl = |v: Ps| (lim("V21.cm_tgl.min", 475_000)..=lim("V21.cm_tgl.max", 525_000)).contains(&(v as i64));
    let mut i = 0;
    while i < n && d.bits.len() < max {
        if i + 1 >= n {
            d.bits.push(false);
            d.end = e[i] + T_BIT;
            i = n;
            break;
        }
        let iv = e[i + 1] - e[i];
        if iv >= thr {
            if !in_bit(iv) {
                d.bit_time_bad.push(iv);
            }
            d.bits.push(false);
            d.end = e[i + 1];
            i += 1;
        } else {
            if !in_tgl(iv) {
                d.tgl_bad.push(iv);
            }
            if i + 2 < n {
                let iv2 = e[i + 2] - e[i + 1];
                if iv2 >= thr {
                    if d.bits.len() + 1 == max {
                        // the final 1 bit followed by the release edge of the line
                        d.bits.push(true);
                        d.end = e[i] + T_BIT;
                        i = n;
                    } else {
                        d.broken = true;
                    }
                    break;
                }
                if !in_bit(iv + iv2) {
                    d.bit_time_bad.push(iv + iv2);
                }
                d.bits.push(true);
                d.end = e[i + 2];
                i += 2;
            } else {
                d.bits.push(true);
                d.end = e[i] + T_BIT;
                i = n;
                break;
            }
        }
    }
    d.used = i;
    d
}

/// Read / write transaction phase (Table 9-36).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    CmdSent,
    CmdAck,
    DevSent,
    DevAck,
    OffSent,
    Ready,
    ContSent,
    RdData,
    DataSent,
    WrAck,
    StopSent,
}

#[derive(Clone, Copy, Debug)]
struct Expect {
    end: Ps,
    responded: bool,
    /// The absence of a response was already reported (a later start is then only a late response, judged at its start).
    late: bool,
}

#[derive(Clone, Debug, Default)]
struct Side {
    edges: Vec<Ps>,
    lvl: bool,
    open: bool,
}

#[derive(Clone, Debug, Default)]
struct Attempt {
    last_on_start: Ps,
    last_on_end: Ps,
    count: u32,
    open: bool,
}

/// Behaviour the checker cannot know: whether the eARC TX supports more than Basic Audio (reads the Capabilities Data Structure, 9.5.3.6).
#[derive(Clone, Copy, Debug, Default)]
pub struct CmCfg {
    pub tx_reads_cds: bool,
}

/// The CMDC checker. Feed it `eval(t, hpd, master level, slave level)` at every change of any of them and regularly in between (a missing response is detected by time).
#[derive(Clone, Debug)]
pub struct CmChecker {
    pub violations: Vec<Violation<EarcRule>>,
    rev: Rev,
    pub cfg: CmCfg,
    t: Ps,
    hpd: Option<bool>,
    hpd_fall: Option<Ps>,
    hpd_rise: Option<Ps>,
    first_attempt: bool,
    m: Side,
    s: Side,
    expect: Option<Expect>,
    lenient: bool,
    ph: Ph,
    read: bool,
    dev: u8,
    off: u8,
    nbytes: u8,
    txn_start: Ps,
    last_master: Option<Pkt>,
    cds_buf: Vec<u8>,
    att: Attempt,
    linked: bool,
    last_hb_start: Option<Ps>,
    last_hb_ok: Ps,
    comma_since_hb: bool,
    earc_hpd: Option<bool>,
    earc_hpd_clear: Option<Ps>,
    hdmi_hpd: Option<bool>,
    hdmi_hpd_clear: Option<Ps>,
    cap_pending: Option<(Ps, bool)>,
    stat_pending: Option<(Ps, bool)>,
    cap_conf: Option<bool>,
    cds_pending: Option<Ps>,
    upd_cap: Option<Ps>,
    upd_stat: Option<Ps>,
    pending_write: Vec<u8>,
    /// Counters for the end-to-end runs.
    pub packets: u32,
    pub heartbeats: u32,
    pub commas: u32,
    pub cds_reads: u32,
    /// Every decoded packet: (start, from the Master, C/D, payload).
    pub trace: Vec<(Ps, bool, bool, u8)>,
}

impl CmChecker {
    pub fn new(rev: Rev) -> CmChecker {
        CmChecker {
            violations: Vec::new(),
            rev,
            cfg: CmCfg::default(),
            t: 0,
            hpd: None,
            hpd_fall: None,
            hpd_rise: None,
            first_attempt: false,
            m: Side::default(),
            s: Side::default(),
            expect: None,
            lenient: false,
            ph: Ph::Idle,
            read: false,
            dev: 0,
            off: 0,
            nbytes: 0,
            txn_start: 0,
            last_master: None,
            cds_buf: Vec::new(),
            att: Attempt::default(),
            linked: false,
            last_hb_start: None,
            last_hb_ok: 0,
            comma_since_hb: false,
            earc_hpd: None,
            earc_hpd_clear: None,
            hdmi_hpd: None,
            hdmi_hpd_clear: None,
            cap_pending: None,
            stat_pending: None,
            cap_conf: None,
            cds_pending: None,
            upd_cap: None,
            upd_stat: None,
            pending_write: Vec::new(),
            packets: 0,
            heartbeats: 0,
            commas: 0,
            cds_reads: 0,
            trace: Vec::new(),
        }
    }

    pub fn rules(&self) -> Vec<EarcRule> {
        let mut v: Vec<EarcRule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: EarcRule, msg: String) {
        if self.rev.applies(Rev::V21) && enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// The eARC RX updated its Capabilities Data Structure at `t` / its ERX_LATENCY register (the side channel for [`EarcRule::StatUpdate`]).
    pub fn note_cap_update(&mut self, t: Ps) {
        self.upd_cap = Some(t);
    }
    pub fn note_latency_update(&mut self, t: Ps) {
        self.upd_stat = Some(t);
    }

    /// Observe the wires at time `t`.
    pub fn eval(&mut self, t: Ps, hpd: bool, m: Option<bool>, s: Option<bool>) {
        self.t = t;
        self.hpd_edge(t, hpd);
        self.side(t, true, m);
        self.side(t, false, s);
        self.deadlines(t);
    }

    fn hpd_edge(&mut self, t: Ps, hpd: bool) {
        if self.hpd == Some(hpd) {
            return;
        }
        let first = self.hpd.is_none();
        self.hpd = Some(hpd);
        if first && !hpd {
            // the state at power-up is not a "setting low"
            return;
        }
        if hpd {
            if let Some(f) = self.hpd_fall
                && ((t - f) as i64) < lim("V21.hpd_low.min", 100 * MS as i64)
            {
                self.flag(EarcRule::HpdLow, format!("HPD low for {} ps", t - f));
            }
            self.hpd_rise = Some(t);
            self.first_attempt = true;
            self.att = Attempt::default();
        } else {
            self.hpd_fall = Some(t);
            self.hpd_rise = None;
            self.linked = false;
            self.ph = Ph::Idle;
            self.expect = None;
            self.att.open = false;
        }
    }

    fn side(&mut self, t: Ps, master: bool, lvl: Option<bool>) {
        let cur = if master { &mut self.m } else { &mut self.s };
        match (cur.open, lvl) {
            (false, Some(l)) => {
                cur.open = true;
                cur.lvl = l;
                cur.edges = vec![t];
                if master {
                    self.open_master(t);
                } else {
                    self.open_slave(t);
                }
            }
            (true, Some(l)) => {
                if l != cur.lvl {
                    cur.lvl = l;
                    cur.edges.push(t);
                }
            }
            (true, None) => {
                cur.open = false;
                let e = std::mem::take(&mut cur.edges);
                if master {
                    self.close_master(e, t);
                } else {
                    self.close_slave(e, t);
                }
            }
            (false, None) => {}
        }
    }

    fn disconnected(&self, t: Ps, limit_key_ms: i64) -> bool {
        self.hpd == Some(false) && self.hpd_fall.is_some_and(|f| t as i64 > f as i64 + limit_key_ms)
    }

    fn open_master(&mut self, t: Ps) {
        if self.disconnected(t, lim("V21.tx_disconn.max", 50 * MS as i64)) {
            self.flag(EarcRule::TxDisconn, "eARC TX drives the line more than 50 ms after HPD went low".into());
        }
        if self.s.open {
            self.flag(EarcRule::MasterQuiet, "Master starts while the Slave drives".into());
            self.expect = None;
            self.lenient = true;
            self.ph = Ph::Idle;
        } else if let Some(e) = self.expect
            && !e.responded
            && e.late
        {
            // the Master gave up waiting for a Slave that never answered
            self.expect = None;
            self.ph = Ph::Idle;
        } else if let Some(e) = self.expect
            && !e.responded
            && t as i64 <= e.end as i64 + lim("V21.cm_response.max", 27 * US as i64)
        {
            self.flag(EarcRule::MasterQuiet, "Master starts inside the Slave response window".into());
            self.expect = None;
            self.lenient = true;
            self.ph = Ph::Idle;
        }
    }

    fn open_slave(&mut self, t: Ps) {
        if self.disconnected(t, lim("V21.rx_disconn.max", 50 * MS as i64)) {
            self.flag(EarcRule::RxDisconn, "eARC RX drives the line more than 50 ms after HPD went low".into());
        }
        if let Some(e) = &mut self.expect {
            if !e.responded {
                e.responded = true;
                let end = e.end;
                if e.late {
                    // reported when the window closed
                } else if (t as i64) < end as i64 + lim("V21.cm_turnover.min", 7 * US as i64) {
                    self.flag(EarcRule::Turnover, format!("response {} ps after the parity bit", t - end));
                } else if t as i64 > end as i64 + lim("V21.cm_response.max", 27 * US as i64) {
                    self.flag(EarcRule::Response, format!("response {} ps after the parity bit", t - end));
                }
            }
        } else if self.linked {
            // not a response: a new COMMA sequence (the RX lost the heartbeat)
            if (t as i64) < self.last_hb_ok as i64 + lim("V21.lost_hb.min", 120 * MS as i64) {
                self.flag(EarcRule::LostHeartbeat, format!("COMMA restarts {} ps after the last heartbeat", t - self.last_hb_ok));
            }
            self.linked = false;
            self.comma_since_hb = true;
            self.att = Attempt::default();
        }
    }

    fn close_slave(&mut self, e: Vec<Ps>, release: Ps) {
        if release - e[0] >= MS {
            self.comma(&e, release);
        } else {
            self.packet(false, &e, release);
        }
    }

    fn close_master(&mut self, e: Vec<Ps>, release: Ps) {
        self.packet(true, &e, release);
    }

    fn comma(&mut self, e: &[Ps], release: Ps) {
        self.commas += 1;
        if self.hpd == Some(false) {
            return;
        }
        let (start, dur) = (e[0], release - e[0]);
        if !(lim("V21.comma_on.min", 9 * MS as i64)..=lim("V21.comma_on.max", 11 * MS as i64)).contains(&(dur as i64)) {
            self.flag(EarcRule::CommaOn, format!("COMMA ON {dur} ps"));
        }
        // timing of the biphase-mark edges and the 1 0 1 0 pattern: intervals half, half, full, ...
        let (mut bad_t, mut bad_p) = (false, false);
        for (k, w) in e.windows(2).enumerate() {
            let iv = w[1] - w[0];
            let full = iv >= 750_000;
            if full != (k % 3 == 2) {
                bad_p = true;
            }
            let ok = if full {
                (lim("V21.cm_bit.min", 950_000)..=lim("V21.cm_bit.max", 1_050_000)).contains(&(iv as i64))
            } else {
                (lim("V21.cm_tgl.min", 475_000)..=lim("V21.cm_tgl.max", 525_000)).contains(&(iv as i64))
            };
            if !ok {
                bad_t = true;
            }
        }
        if bad_p {
            self.flag(EarcRule::CommaPattern, "COMMA ON is not the coding of 1 0 1 0 ...".into());
        } else if bad_t {
            self.flag(EarcRule::CmBitTime, "COMMA ON bit timing".into());
        }
        if !self.att.open {
            self.att = Attempt { last_on_start: start, last_on_end: release, count: 1, open: true };
            if let Some(r) = self.hpd_rise
                && self.first_attempt
                && start as i64 - r as i64 > lim("V21.rx_conn_start.max", 200 * MS as i64)
            {
                self.flag(EarcRule::RxConnStart, format!("first COMMA {} ps after HPD", start - r));
            }
            self.first_attempt = false;
        } else {
            let off = start - self.att.last_on_end;
            if !(lim("V21.comma_off.min", 9 * MS as i64)..=lim("V21.comma_off.max", 11 * MS as i64)).contains(&(off as i64)) {
                self.flag(EarcRule::CommaOff, format!("COMMA OFF {off} ps"));
            }
            self.att.count += 1;
            self.att.last_on_start = start;
            self.att.last_on_end = release;
            if self.att.count as i64 > lim("V21.comma_count.max", 11) {
                self.flag(EarcRule::CommaCount, format!("{} COMMA ON intervals", self.att.count));
            }
        }
    }

    fn deadlines(&mut self, t: Ps) {
        if let Some(e) = &mut self.expect
            && !e.responded
            && !e.late
            && t as i64 > e.end as i64 + lim("V21.cm_response.max", 27 * US as i64)
        {
            e.late = true;
            self.flag(EarcRule::Response, "no response from the Slave".into());
        }
        // end of a discovery attempt without heartbeat: the number of intervals sent
        if self.att.open && !self.linked && !self.s.open && t as i64 > self.att.last_on_end as i64 + 50 * MS as i64 {
            if (self.att.count as i64) < lim("V21.comma_count.min", 9) {
                self.flag(EarcRule::CommaCount, format!("only {} COMMA ON intervals", self.att.count));
            }
            self.att.open = false;
        }
        if self.linked && !self.comma_since_hb && !self.s.open && t as i64 > self.last_hb_ok as i64 + lim("V21.lost_hb.max", 130 * MS as i64) {
            self.flag(EarcRule::LostHeartbeat, "no COMMA 130 ms after the last heartbeat".into());
            self.linked = false;
        }
        for (pend, rule) in [(&mut self.cap_pending, EarcRule::ConfCopy), (&mut self.stat_pending, EarcRule::ConfCopy)] {
            if let Some((tc, _)) = *pend
                && t as i64 > tc as i64 + lim("V21.conf_copy.max", 200 * MS as i64)
            {
                *pend = None;
                self.violations.push(Violation { rule, t, msg: "CAP_CHNG / STAT_CHNG not copied within 200 ms".into() });
                if !enabled(rule.id()) || !self.rev.applies(Rev::V21) {
                    self.violations.pop();
                }
            }
        }
        for u in [&mut self.upd_cap, &mut self.upd_stat] {
            if let Some(tu) = *u
                && t as i64 > tu as i64 + lim("V21.stat_upd.max", 100 * MS as i64)
            {
                *u = None;
                if enabled(EarcRule::StatUpdate.id()) && self.rev.applies(Rev::V21) {
                    self.violations.push(Violation { rule: EarcRule::StatUpdate, t, msg: "CAP_CHNG / STAT_CHNG not set within 100 ms of the update".into() });
                }
            }
        }
        if let Some(tw) = self.cds_pending
            && self.ph == Ph::Idle
            && !self.m.open
            && !self.s.open
            && t as i64 > tw as i64 + lim("V21.cds_rd.max", 2_000 * MS as i64)
        {
            self.cds_pending = None;
            self.flag(EarcRule::CdsRead, "Capabilities Data Structure not read within 2 s".into());
        }
    }

    fn packet(&mut self, master: bool, e: &[Ps], release: Ps) {
        let who = if master { "Master" } else { "Slave" };
        let max = 26;
        let d = decode_edges(e, max);
        self.packets += 1;
        if !d.bit_time_bad.is_empty() {
            self.flag(EarcRule::CmBitTime, format!("{who} bit time {:?}", d.bit_time_bad));
        }
        if !d.tgl_bad.is_empty() {
            self.flag(EarcRule::CmToggle, format!("{who} toggle time {:?}", d.tgl_bad));
        }
        let framing_ok = d.bits.len() == max && !d.broken && d.bits[..6].iter().all(|b| *b) && d.bits[6..10].iter().all(|b| !*b) && !d.bits[11];
        if !framing_ok || d.used != e.len() {
            self.flag(EarcRule::PktFraming, format!("{who} packet of {} bits ({} of {} edges used)", d.bits.len(), d.used, e.len()));
        }
        if !framing_ok {
            self.expect = None;
            self.ph = Ph::Idle;
            return;
        }
        let p = Pkt::from_bits(&d.bits);
        if p.ecc != ecc5(p.cd, p.rsvd, p.payload) {
            self.flag(EarcRule::PktEcc, format!("{who} ECC {:#04x}", p.ecc));
        }
        if p.parity != p.parity_ok_value() {
            self.flag(EarcRule::PktParity, format!("{who} parity bit"));
        }
        if release as i64 - d.end as i64 > lim("V21.drive_stop.max", 2 * US as i64) {
            self.flag(EarcRule::DriveStop, format!("{who} drives {} ps after the parity bit", release - d.end));
        }
        self.trace.push((e[0], master, p.cd, p.payload));
        let t_end = d.end;
        if master {
            self.master_pkt(e[0], t_end, p);
        } else {
            self.slave_pkt(e[0], t_end, p);
        }
    }

    fn master_pkt(&mut self, t0: Ps, t_end: Ps, p: Pkt) {
        self.last_master = Some(p);
        let ph = self.ph;
        let mut seq_ok = true;
        if p.cd {
            match p.payload {
                OP_READ | OP_WRITE => {
                    self.read = p.payload == OP_READ;
                    self.ph = Ph::CmdSent;
                    self.txn_start = t0;
                    self.cds_buf.clear();
                    self.nbytes = 0;
                }
                OP_CONT if self.read && matches!(ph, Ph::Ready | Ph::RdData) => self.ph = Ph::ContSent,
                OP_RETRY if self.read && ph == Ph::RdData => self.ph = Ph::ContSent,
                OP_STOP if matches!(ph, Ph::CmdAck | Ph::DevAck | Ph::Ready | Ph::RdData | Ph::WrAck) => self.ph = Ph::StopSent,
                OP_CONT | OP_RETRY | OP_STOP => seq_ok = false,
                OP_ACK | OP_NACK => {
                    self.flag(EarcRule::CmdIssuer, format!("Master issued {:#04x}", p.payload));
                    self.expect = None;
                    return;
                }
                op => {
                    self.flag(EarcRule::CmdOpcode, format!("op code {op:#04x}"));
                    self.expect = None;
                    return;
                }
            }
        } else {
            match ph {
                Ph::CmdAck => {
                    self.dev = p.payload;
                    self.ph = Ph::DevSent;
                }
                Ph::DevAck => {
                    self.off = p.payload;
                    self.ph = Ph::OffSent;
                }
                Ph::Ready | Ph::WrAck if !self.read => {
                    self.pending_write.push(p.payload);
                    self.ph = Ph::DataSent;
                }
                _ => seq_ok = false,
            }
        }
        if !seq_ok && std::mem::take(&mut self.lenient) {
            // a packet that already broke the response window is not judged again for its place in the transaction
            self.ph = Ph::Idle;
            self.expect = None;
            return;
        }
        self.lenient = false;
        if !seq_ok {
            self.flag(EarcRule::Sequence, format!("Master packet {:#04x} (cd {}) in phase {ph:?}", p.payload, p.cd));
            self.ph = Ph::Idle;
            self.expect = None;
            return;
        }
        self.expect = Some(Expect { end: t_end, responded: false, late: false });
    }

    fn slave_pkt(&mut self, _t0: Ps, t_end: Ps, p: Pkt) {
        let ph = self.ph;
        let had = self.expect.take().is_some();
        if p.cd && matches!(p.payload, OP_READ | OP_WRITE | OP_CONT | OP_STOP | OP_RETRY) {
            self.flag(EarcRule::CmdIssuer, format!("Slave issued {:#04x}", p.payload));
            self.ph = Ph::Idle;
            return;
        }
        if p.cd && !is_command_op(p.payload) {
            self.flag(EarcRule::CmdOpcode, format!("op code {:#04x}", p.payload));
            self.ph = Ph::Idle;
            return;
        }
        let ack = p.cd && p.payload == OP_ACK;
        let nack = p.cd && p.payload == OP_NACK;
        let data = !p.cd;
        let mut ok = had;
        match ph {
            Ph::CmdSent if ack => self.ph = Ph::CmdAck,
            Ph::DevSent if ack || nack => {
                let supported = matches!(self.dev, DEV_STATUS | DEV_CDS);
                if ack && !supported {
                    self.flag(EarcRule::NackUnsupported, format!("Device ID {:#04x} acknowledged", self.dev));
                }
                self.ph = if ack { Ph::DevAck } else { Ph::Idle };
            }
            Ph::OffSent if ack || nack => {
                if ack {
                    self.ph = Ph::Ready;
                    if self.read && self.dev == DEV_STATUS && self.off == REG_RX_STAT {
                        self.heartbeat_start();
                    }
                    if self.read && self.dev == DEV_CDS {
                        self.cds_reads += 1;
                        if let Some(tw) = self.cds_pending.take()
                            && self.txn_start as i64 > tw as i64 + lim("V21.cds_rd.max", 2_000 * MS as i64)
                        {
                            self.flag(EarcRule::CdsRead, "Capabilities Data Structure read later than 2 s".into());
                        }
                    }
                } else {
                    self.ph = Ph::Idle;
                }
            }
            Ph::ContSent if data => {
                self.ph = Ph::RdData;
                self.read_byte(t_end, p.payload);
            }
            Ph::ContSent if nack => self.ph = Ph::Ready,
            Ph::DataSent if ack => {
                self.ph = Ph::WrAck;
                let v = self.pending_write.pop().unwrap_or(0);
                self.pending_write.clear();
                self.write_byte(t_end, v);
            }
            Ph::DataSent if nack => {
                self.pending_write.clear();
                self.ph = Ph::Ready;
            }
            Ph::StopSent if ack => {
                self.ph = Ph::Idle;
                self.stop(t_end);
            }
            _ => ok = false,
        }
        if !ok {
            self.flag(EarcRule::Sequence, format!("Slave packet {:#04x} (cd {}) in phase {ph:?}", p.payload, p.cd));
            self.ph = Ph::Idle;
        }
    }

    fn reg(&self) -> u8 {
        self.off.wrapping_add(self.nbytes)
    }

    fn read_byte(&mut self, t: Ps, v: u8) {
        let r = self.reg();
        self.nbytes = self.nbytes.wrapping_add(1);
        if self.dev == DEV_CDS {
            self.cds_buf.push(v);
        } else if self.dev == DEV_STATUS && r == REG_RX_STAT {
            if v & stat::RX_RESERVED != 0 {
                self.flag(EarcRule::StatReserved, format!("EARC_RX_STAT {v:#04x}"));
            }
            let mut late_upd = false;
            let hpd = v & stat::EARC_HPD != 0;
            if let Some(prev) = self.earc_hpd {
                if prev && !hpd {
                    self.earc_hpd_clear = Some(t);
                } else if !prev
                    && hpd
                    && let Some(c) = self.earc_hpd_clear
                    && (t as i64) < c as i64 + lim("V21.earc_hpd_low.min", 100 * MS as i64)
                {
                    self.flag(EarcRule::EarcHpdLow, format!("EARC_HPD set {} ps after it was cleared", t - c));
                }
            }
            self.earc_hpd = Some(hpd);
            let cap = v & stat::CAP_CHNG != 0;
            let st = v & stat::STAT_CHNG != 0;
            for (set, upd) in [(cap, &mut self.upd_cap), (st, &mut self.upd_stat)] {
                if set && let Some(tu) = upd.take() && (t as i64) > tu as i64 + lim("V21.stat_upd.max", 100 * MS as i64) {
                    late_upd = true;
                }
            }
            match (self.cap_conf, cap) {
                (Some(c), true) if !c => self.cap_pending = self.cap_pending.or(Some((t, true))),
                (None, true) => self.cap_pending = self.cap_pending.or(Some((t, true))),
                _ => {}
            }
            if st {
                self.stat_pending = self.stat_pending.or(Some((t, true)));
            }
            if late_upd {
                self.flag(EarcRule::StatUpdate, "CAP_CHNG / STAT_CHNG set later than 100 ms after the update".into());
            }
        }
    }

    fn write_byte(&mut self, t: Ps, v: u8) {
        let r = self.reg();
        self.nbytes = self.nbytes.wrapping_add(1);
        if self.dev != DEV_STATUS {
            return;
        }
        if r == REG_TX_STAT {
            if v & stat::TX_RESERVED != 0 {
                self.flag(EarcRule::StatReserved, format!("EARC_TX_STAT {v:#04x}"));
            }
            if v & stat::EARC_VALID == 0 {
                self.flag(EarcRule::EarcValid, "EARC_TX_STAT written without EARC_VALID".into());
            }
            let cap = v & stat::CAP_CHNG_CONF != 0;
            let mut late = false;
            if let Some((tc, want)) = self.cap_pending
                && want == cap
            {
                self.cap_pending = None;
                late |= (t as i64) > tc as i64 + lim("V21.conf_copy.max", 200 * MS as i64);
            }
            if let Some((tc, _)) = self.stat_pending
                && v & stat::STAT_CHNG_CONF != 0
            {
                self.stat_pending = None;
                late |= (t as i64) > tc as i64 + lim("V21.conf_copy.max", 200 * MS as i64);
            }
            if late {
                self.flag(EarcRule::ConfCopy, "CAP_CHNG / STAT_CHNG copied later than 200 ms".into());
            }
            if self.cap_conf == Some(true) && !cap && self.cfg.tx_reads_cds {
                self.cds_pending = Some(t);
            }
            self.cap_conf = Some(cap);
            let h = v & stat::HDMI_HPD != 0;
            if let Some(prev) = self.hdmi_hpd {
                if prev && !h {
                    self.hdmi_hpd_clear = Some(t);
                } else if !prev
                    && h
                    && let Some(c) = self.hdmi_hpd_clear
                    && (t as i64) < c as i64 + lim("V21.hdmi_hpd_low.min", 155 * MS as i64)
                {
                    self.flag(EarcRule::HdmiHpdLow, format!("HDMI_HPD set {} ps after it was cleared", t - c));
                }
            }
            self.hdmi_hpd = Some(h);
            self.last_hb_ok = t;
        } else if r == REG_LATENCY_REQ && ((lim("V21.latency_reserved.min", 251)..=lim("V21.latency_reserved.max", 253)).contains(&(v as i64))) {
            self.flag(EarcRule::LatencyReq, format!("ERX_LATENCY_REQ {v}"));
        }
    }

    fn heartbeat_start(&mut self) {
        let t0 = self.txn_start;
        if !self.linked {
            // the first heartbeat of a discovery attempt
            if self.att.open {
                let d = t0 as i64 - self.att.last_on_end as i64;
                if !(lim("V21.hb_window.min", MS as i64)..=lim("V21.hb_window.max", 7 * MS as i64)).contains(&d) {
                    self.flag(EarcRule::HbWindow, format!("first heartbeat {d} ps after the start of COMMA OFF"));
                }
                if (self.att.count as i64) < lim("V21.tx_comma_count.min", 3) {
                    self.flag(EarcRule::TxCommaCount, format!("heartbeat after {} COMMA ON intervals", self.att.count));
                }
                self.att.open = false;
            }
            self.linked = true;
            self.last_hb_ok = t0;
            self.comma_since_hb = false;
        } else if let Some(p) = self.last_hb_start
            && (t0 - p) as i64 > lim("V21.heartbeat.max", 55 * MS as i64)
        {
            self.flag(EarcRule::Heartbeat, format!("heartbeat {} ps after the previous one", t0 - p));
        }
        self.last_hb_start = Some(t0);
        self.heartbeats += 1;
    }

    fn stop(&mut self, t: Ps) {
        if self.read && self.dev == DEV_CDS && cds::complete(&self.cds_buf) {
            let buf = std::mem::take(&mut self.cds_buf);
            for r in cds::check(&buf) {
                self.flag(r, "Capabilities Data Structure".into());
            }
        }
        if !self.read && self.dev == DEV_STATUS && self.off == REG_TX_STAT {
            self.last_hb_ok = t;
        }
    }
}

/// A queue of bursts a node sends, in time order.
#[derive(Clone, Debug, Default)]
pub struct Tx {
    q: VecDeque<Burst>,
}

impl Tx {
    pub fn push(&mut self, b: Burst) {
        self.q.push_back(b);
    }
    pub fn level(&mut self, t: Ps) -> Option<bool> {
        while self.q.front().is_some_and(|b| t >= b.release) {
            self.q.pop_front();
        }
        self.q.front().and_then(|b| b.level(t))
    }
    pub fn busy(&self, t: Ps) -> bool {
        self.q.iter().any(|b| t < b.release)
    }
    pub fn next(&self, t: Ps) -> Option<Ps> {
        self.q.iter().filter_map(|b| if t < b.edges[0] { Some(b.edges[0]) } else { b.next(t) }).min()
    }
    pub fn clear(&mut self) {
        self.q.clear();
    }
}
