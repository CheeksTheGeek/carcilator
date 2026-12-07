// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Auto-negotiation for backplane and copper cable assembly (IEEE 802.3-2022 Clause 73): DME pages at the pins (73.5: 106 transition positions of 3.2 ns, the Manchester violation
//! delimiter, clock and data transitions, Table 73-2 timing), the base page and next page encodings (73.6, 73.7.7.1), the priority and FEC resolution functions (73.7.6, 73.6.5),
//! the page exchange rules (nonce, acknowledge) and the arbitration state diagram (Figure 73-11) with the timers of Table 73-7.
//!
//! `DmeChecker` takes the transition times of a DME signal and judges structure and timing (ETH-A1 .. A8); `AnChecker` judges the pages of both directions (A9, A10, A11, A15).
//! A page is 48 bits, `bit i` = D(i), D0 transmitted first.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::rules::{AnRule, Log};
use periph::{MS, NS, Ps};

/// T1: the transition position period (73.5.3).
pub const T1: Ps = 3200;
/// Transition positions of a page (73.5.2).
pub const POSITIONS: u64 = 106;
/// Table 73-2 (ps).
pub const T2: (u64, u64) = (6_200, 6_600);
pub const T3: (u64, u64) = (3_000, 3_400);
pub const T4: (u64, u64) = (51, 100);
pub const T5: (u64, u64) = (338_800, 339_600);
pub const T6: (u64, u64) = (12_600, 13_000);
/// T1 tolerance, +-0.01 % of the 104 periods between the first and the last clock transition (ps).
pub const T1_SPAN_TOL: u64 = 33;

/// The transition times of a page that starts with its first transition at `start`: the delimiter, 49 clock transitions, and a data transition for every one bit among the 48 page
/// bits and the pseudo-random bit `rnd`.
pub fn page_edges(bits: u64, rnd: bool, start: Ps) -> Vec<Ps> {
    let p = |pos: u64| start + (pos - 1) * T1;
    let mut v = vec![p(1), p(5)];
    for i in 0..49u64 {
        v.push(p(9 + 2 * i));
        let one = if i < 48 { bits >> i & 1 == 1 } else { rnd };
        if one {
            v.push(p(10 + 2 * i));
        }
    }
    v
}

/// The DME page randomizer of Figure 73-2: a 7-bit LFSR (x^7 + x^3 + 1 or x^7 + x^6 + 1) that advances once per page; returns the bit sequence for `n` pages from a non-zero seed.
pub fn randomizer(seed: u8, taps: u8, n: usize) -> Vec<bool> {
    let mut s = seed & 0x7F;
    (0..n)
        .map(|_| {
            let out = s & 1 == 1;
            let fb = (s ^ (s >> (7 - taps))) & 1; // s[n+7] = s[n] ^ s[n + 7 - taps]
            s = (s >> 1) | (fb << 6);
            out
        })
        .collect()
}

/// A decoded DME page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub start: Ps,
    pub bits: u64,
    pub rnd: bool,
    pub transitions: u32,
}

enum St {
    Sync,
    /// p1 seen, waiting for p5
    D1(Ps),
    /// p1, p5 seen, waiting for the first clock
    D2(Ps, Ps),
    /// inside a page
    InPage,
}

struct Cur {
    p1: Ps,
    p5: Ps,
    clocks: Vec<Ps>,
    data: Vec<Option<Ps>>,
}

/// Judges the structure and timing of a DME signal from its transition times (rules ETH-A1 .. A8).
pub struct DmeChecker {
    pub log: Log<AnRule>,
    st: St,
    last: Option<Ps>,
    last2: Option<Ps>,
    cur: Option<Cur>,
    pub pages: Vec<Page>,
    last_start: Option<Ps>,
    pub rnd_bits: Vec<bool>,
}

impl Default for DmeChecker {
    fn default() -> Self {
        DmeChecker::new()
    }
}

impl DmeChecker {
    pub fn new() -> DmeChecker {
        DmeChecker { log: Log::default(), st: St::Sync, last: None, last2: None, cur: None, pages: Vec::new(), last_start: None, rnd_bits: Vec::new() }
    }

    fn delim_like(g: u64) -> bool {
        (10 * NS..=16 * NS).contains(&g)
    }

    fn fail(&mut self, t: Ps, why: &str) {
        self.log.report(AnRule::Structure, t, why.to_string());
        self.st = St::Sync;
        self.cur = None;
        // the pages lost with the structure also break the sequence of the 49th bits
        self.rnd_bits.clear();
    }

    /// One transition of the signal at time `t`.
    pub fn edge(&mut self, t: Ps) {
        let (l1, l2) = (self.last, self.last2);
        self.last2 = self.last;
        self.last = Some(t);
        match std::mem::replace(&mut self.st, St::Sync) {
            St::Sync => {
                if let (Some(a), Some(b)) = (l2, l1) {
                    if Self::delim_like(b - a) && Self::delim_like(t - b) {
                        self.begin(t, a, b, t);
                    }
                }
            }
            St::D1(p1) => {
                // the second transition of the delimiter (position 5)
                if Self::delim_like(t - p1) {
                    self.st = St::D2(p1, t);
                } else {
                    self.fail(t, "the transition after a page start is not 4 positions later (delimiter)");
                    // maybe this edge is the first of a delimiter
                }
            }
            St::D2(p1, p5) => {
                if Self::delim_like(t - p5) {
                    self.begin(t, p1, p5, t);
                } else {
                    self.fail(t, "the first clock transition does not follow the delimiter by 4 positions");
                }
            }
            St::InPage => self.in_page(t),
        }
    }

    fn begin(&mut self, _t: Ps, p1: Ps, p5: Ps, c0: Ps) {
        self.cur = Some(Cur { p1, p5, clocks: vec![c0], data: vec![None] });
        self.st = St::InPage;
    }

    fn in_page(&mut self, t: Ps) {
        let cur = self.cur.as_mut().unwrap();
        let c = *cur.clocks.last().unwrap();
        let n = cur.clocks.len();
        let gap = t - c;
        let have_data = cur.data[n - 1].is_some();
        self.st = St::InPage;
        if !have_data && gap < 4_800 {
            // a data transition (a one)
            cur.data[n - 1] = Some(t);
            return;
        }
        if gap > 8_000 && n < 49 {
            self.fail(t, "no clock transition within 8 ns of the previous one inside a page");
            return;
        }
        if n < 49 {
            cur.clocks.push(t);
            cur.data.push(None);
            return;
        }
        // n == 49: the 49th data cell is done: this edge is the first transition of the next page
        self.finish_page(t);
        // the edge is position 1 of the next page
        self.st = St::D1(t);
    }

    fn finish_page(&mut self, next_p1: Ps) {
        let cur = self.cur.take().unwrap();
        let mut bits = 0u64;
        for i in 0..48 {
            if cur.data[i].is_some() {
                bits |= 1 << i;
            }
        }
        let rnd = cur.data[48].is_some();
        let ones = cur.data.iter().filter(|d| d.is_some()).count() as u32;
        let transitions = 2 + 49 + ones;
        let t = next_p1;
        // T6: delimiter
        for g in [cur.p5 - cur.p1, cur.clocks[0] - cur.p5] {
            if !crate::within!(g, "A2", T6) {
                self.log.report(AnRule::Delimiter, t, format!("delimiter distance of {g} ps, 12.6 to 13.0 ns required"));
            }
        }
        // T2: clock spacing
        for w in cur.clocks.windows(2) {
            let g = w[1] - w[0];
            if !crate::within!(g, "A3", T2) {
                self.log.report(AnRule::ClockSpacing, t, format!("clock transitions {g} ps apart, 6.2 to 6.6 ns required"));
                break;
            }
        }
        // T3: clock to data
        for (c, d) in cur.clocks.iter().zip(&cur.data) {
            if let Some(d) = d {
                let g = d - c;
                if !crate::within!(g, "A4", T3) {
                    self.log.report(AnRule::DataSpacing, t, format!("data transition {g} ps after its clock transition, 3.0 to 3.4 ns required"));
                    break;
                }
            }
        }
        // T4: transitions
        if !crate::within!(transitions, "A5", T4) {
            self.log.report(AnRule::Transitions, t, format!("{transitions} transitions in a page, 51 to 100 required"));
        }
        // T5: start to start
        let width = next_p1 - cur.p1;
        if !crate::within!(width, "A6", T5) {
            self.log.report(AnRule::PageWidth, t, format!("{width} ps from the start of a page to the start of the next, 338.8 to 339.6 ns required"));
        }
        // T1: the period over the 104 positions from the first to the last clock transition
        let span = cur.clocks[48] - cur.p1;
        let dev = span.abs_diff(104 * T1);
        if dev > crate::mutation::lim("A7.span", T1_SPAN_TOL as i64) as u64 {
            self.log.report(AnRule::BitPeriod, t, format!("{span} ps over 104 positions: the period is {:.3} ps, 3200 ps +- 0.01 % required", span as f64 / 104.0));
        }
        self.last_start = Some(cur.p1);
        self.rnd_bits.push(rnd);
        self.pages.push(Page { start: cur.p1, bits, rnd, transitions });
        self.randomizer(t);
    }

    /// The 49th bits of the pages follow one of the two generators once enough pages were seen.
    fn randomizer(&mut self, t: Ps) {
        let n = self.rnd_bits.len();
        if n < 16 || !n.is_multiple_of(8) {
            return;
        }
        let r = &self.rnd_bits;
        let ok = |back: usize| (0..n - 7).all(|i| r[i + 7] == (r[i] ^ r[i + 7 - back]));
        if !(ok(4) || ok(1)) {
            self.log.report(AnRule::Randomizer, t, format!("the 49th bits of {n} pages are not the output of x^7 + x^3 + 1 or x^7 + x^6 + 1"));
        }
    }
}

/// The base page (Figure 73-6) and its bit positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BasePage {
    pub selector: u8,
    pub echoed: u8,
    pub c: u8,
    pub rf: bool,
    pub ack: bool,
    pub np: bool,
    pub nonce: u8,
    pub tech: u32,
    /// F0 .. F3 as bits 0..3
    pub fec: u8,
}

impl BasePage {
    pub fn bits(&self) -> u64 {
        let f = u64::from(self.fec);
        u64::from(self.selector & 0x1F)
            | u64::from(self.echoed & 0x1F) << 5
            | u64::from(self.c & 7) << 10
            | u64::from(self.rf) << 13
            | u64::from(self.ack) << 14
            | u64::from(self.np) << 15
            | u64::from(self.nonce & 0x1F) << 16
            | u64::from(self.tech & 0x7F_FFFF) << 21
            | (f >> 2 & 1) << 44
            | (f >> 3 & 1) << 45
            | (f & 1) << 46
            | (f >> 1 & 1) << 47
    }
    pub fn from_bits(b: u64) -> BasePage {
        BasePage {
            selector: (b & 0x1F) as u8,
            echoed: (b >> 5 & 0x1F) as u8,
            c: (b >> 10 & 7) as u8,
            rf: b >> 13 & 1 == 1,
            ack: b >> 14 & 1 == 1,
            np: b >> 15 & 1 == 1,
            nonce: (b >> 16 & 0x1F) as u8,
            tech: (b >> 21 & 0x7F_FFFF) as u32,
            fec: ((b >> 46 & 1) | (b >> 47 & 1) << 1 | (b >> 44 & 1) << 2 | (b >> 45 & 1) << 3) as u8,
        }
    }
}

/// Selector field values of Annex 28A that may be sent (S4..S0 = 00001 IEEE Std 802.3, 00010 802.9, 00011 802.5, 00100 1394, 00101 INCITS 230).
pub const SELECTORS: [u8; 5] = [1, 2, 3, 4, 5];

/// Technology ability bits in priority order, highest first (Table 73-5): A15, A14, A8, A7, A6, A5, A13, A4, A3, A10, A9, A2, A1, A12, A11, A0.
pub const PRIORITY: [u8; 16] = [15, 14, 8, 7, 6, 5, 13, 4, 3, 10, 9, 2, 1, 12, 11, 0];

/// The highest common denominator technology (the ability bit) of two Technology Ability fields, reserved bits ignored (73.7.6).
pub fn hcd(local: u32, lp: u32) -> Option<u8> {
    let common = local & lp & 0xFFFF;
    PRIORITY.iter().copied().find(|&b| common >> b & 1 == 1)
}

/// The FEC mode a link comes up with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fec {
    None,
    BaseR,
    Rs,
}

/// FEC resolution (73.6.5.1, 73.6.5.2): `hcd` is the technology ability bit, `local` / `lp` the F0..F3 bits (bit 0 = F0, bit 1 = F1, bit 2 = F2, bit 3 = F3).
pub fn fec_resolve(hcd: u8, local: u8, lp: u8) -> Fec {
    let either = |m: u8| (local | lp) & m != 0;
    match hcd {
        // 25GBASE-KR / CR: RS-FEC if either end requests it, else BASE-R if either requests it
        10 => {
            if either(1 << 2) {
                Fec::Rs
            } else if either(1 << 3) {
                Fec::BaseR
            } else {
                Fec::None
            }
        }
        // 25GBASE-KR-S / CR-S: BASE-R when either end requests RS-FEC or BASE-R FEC
        9 => {
            if either(0b1100) {
                Fec::BaseR
            } else {
                Fec::None
            }
        }
        // 10GBASE-KR, 40GBASE-KR4, 40GBASE-CR4, 100GBASE-CR10: both advertise F0 and one requests F1
        2..=5 => {
            if local & 1 != 0 && lp & 1 != 0 && either(1 << 1) {
                Fec::BaseR
            } else {
                Fec::None
            }
        }
        _ => Fec::None,
    }
}

/// Judges the base pages of both directions of an auto-negotiation exchange (ETH-A9 .. A11): `base` is called for every base page an end sends, `finish` at the end of the
/// exchange or when the pages change over to next pages.
pub struct AnChecker {
    pub log: Log<AnRule>,
    /// the last base page of each end
    last: [Option<u64>; 2],
    base: [Option<BasePage>; 2],
    /// consecutive consistent pages (ignoring Ack) sent by each end
    consistent: [u32; 2],
    /// consecutive pages with Ack set (and the same content) sent by each end
    ack_run: [u32; 2],
    pub pages: [u64; 2],
}

impl Default for AnChecker {
    fn default() -> Self {
        AnChecker::new()
    }
}

const ACK: u64 = 1 << 14;

impl AnChecker {
    pub fn new() -> AnChecker {
        AnChecker { log: Log::default(), last: [None; 2], base: [None; 2], consistent: [0; 2], ack_run: [0; 2], pages: [0; 2] }
    }

    /// A base page sent by end `who` (0 or 1) at time `t`.
    pub fn base(&mut self, t: Ps, who: usize, bits: u64) {
        let other = 1 - who;
        self.pages[who] += 1;
        let b = BasePage::from_bits(bits);
        // content checks (A9)
        if !SELECTORS.contains(&b.selector) {
            self.log.report(AnRule::BasePage, t, format!("end {who}: selector field {:05b} is reserved", b.selector));
        }
        if b.c & 4 != 0 || b.tech >> 16 != 0 {
            self.log.report(AnRule::BasePage, t, format!("end {who}: a reserved bit of the base page is set (C2 {} A16..A22 {:#x})", b.c >> 2 & 1, b.tech >> 16));
        }
        // nonce (A10)
        if !b.ack && b.echoed != 0 {
            self.log.report(AnRule::Nonce, t, format!("end {who}: echoed nonce {:#x} with Ack = 0, zero required", b.echoed));
        }
        if let Some(o) = self.base[other] {
            if b.ack && b.echoed != o.nonce {
                self.log.report(AnRule::Nonce, t, format!("end {who}: echoed nonce {:#x}, the partner's transmitted nonce is {:#x}", b.echoed, o.nonce));
            }
        }
        if let Some(p) = self.base[who] {
            if p.nonce != b.nonce && (p.ack || b.ack) {
                self.log.report(AnRule::Nonce, t, format!("end {who}: the transmitted nonce changes from {:#x} to {:#x} while acknowledging", p.nonce, b.nonce));
            }
        }
        // acknowledge (A11): consistency of what each end has received from the other
        // consistent: the same page ignoring the Acknowledge bit and the echoed nonce, which change when the acknowledgement starts (73.10.1 ability_match)
        let mask = !(ACK | 0x1F << 5);
        match self.last[who] {
            Some(p) if p & mask == bits & mask => self.consistent[who] += 1,
            _ => self.consistent[who] = 1,
        }
        let first_ack = b.ack && self.base[who].is_none_or(|p| !p.ack);
        if first_ack && self.consistent[other] < crate::mutation::lim("A11.three", 3) as u32 {
            self.log.report(AnRule::Acknowledge, t, format!("end {who}: Ack set after {} consistent pages received, at least three required", self.consistent[other]));
        }
        if b.ack {
            let same = self.last[who].is_some_and(|p| p & ACK != 0 && p == bits);
            self.ack_run[who] = if same { self.ack_run[who] + 1 } else { 1 };
        } else {
            self.moved_on(t, who);
        }
        self.last[who] = Some(bits);
        self.base[who] = Some(b);
    }

    /// The acknowledging codeword of `who` must have been sent at least six times when the exchange moves on (73.6.8).
    fn moved_on(&mut self, t: Ps, who: usize) {
        let run = self.ack_run[who];
        if run > 0 && run < crate::mutation::lim("A11.six", 6) as u32 {
            self.log.report(AnRule::Acknowledge, t, format!("the acknowledging codeword of end {who} was sent {run} times, at least six required"));
        }
        self.ack_run[who] = 0;
    }

    /// End of the exchange at `t`.
    pub fn finish(&mut self, t: Ps) {
        for who in 0..2 {
            self.moved_on(t, who);
        }
    }
}

/// The message / unformatted next page (Figures 73-7, 73-8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NextPage {
    pub code: u16,
    pub t: bool,
    pub ack2: bool,
    pub mp: bool,
    pub ack: bool,
    pub np: bool,
    pub unformatted: u32,
}

impl NextPage {
    pub fn bits(&self) -> u64 {
        u64::from(self.code & 0x7FF) | u64::from(self.t) << 11 | u64::from(self.ack2) << 12 | u64::from(self.mp) << 13 | u64::from(self.ack) << 14 | u64::from(self.np) << 15 | u64::from(self.unformatted) << 16
    }
    pub fn from_bits(b: u64) -> NextPage {
        NextPage { code: (b & 0x7FF) as u16, t: b >> 11 & 1 == 1, ack2: b >> 12 & 1 == 1, mp: b >> 13 & 1 == 1, ack: b >> 14 & 1 == 1, np: b >> 15 & 1 == 1, unformatted: (b >> 16) as u32 }
    }
}

/// The Null message code (Annex 28C: message code 1).
pub const NULL_MESSAGE: u16 = 1;

/// Judges the next pages sent by one end: the toggle bit of the first is the inverse of D11 of its base page, it toggles with each new page; an end without more information sends
/// Null message pages (MP = 1, M = 1, NP = 0) while the partner continues (`partner_np`).
pub struct NextPageChecker {
    pub log: Log<AnRule>,
    base_d11: bool,
    prev: Option<NextPage>,
    /// a page with NP = 0 was sent: the pages after it are Null pages
    ended: bool,
}

impl NextPageChecker {
    pub fn new(base: &BasePage) -> NextPageChecker {
        NextPageChecker { log: Log::default(), base_d11: base.c >> 1 & 1 == 1, prev: None, ended: false }
    }

    pub fn page(&mut self, t: Ps, p: &NextPage, partner_np: bool) {
        match self.prev {
            None => {
                if p.t == self.base_d11 {
                    self.log.report(AnRule::NextPage, t, "the toggle bit of the first next page equals D11 of the base page, its inverse required".into());
                }
            }
            Some(q) => {
                let same = q.bits() & !(1 << 14 | 1 << 12 | 1 << 11) == p.bits() & !(1 << 14 | 1 << 12 | 1 << 11);
                if same && q.t != p.t {
                    self.log.report(AnRule::NextPage, t, "the toggle bit changed although the page did not".into());
                }
                if !same && q.t == p.t {
                    self.log.report(AnRule::NextPage, t, "a new next page keeps the toggle bit of the previous one".into());
                }
            }
        }
        if !p.np {
            // a page that repeats the last page (pages are sent until they are acknowledged) is not a page after it
            let repeat = self.prev.is_some_and(|q| q.bits() & !(1 << 14 | 1 << 12 | 1 << 11) == p.bits() & !(1 << 14 | 1 << 12 | 1 << 11));
            if self.ended && !repeat && partner_np && !(p.mp && p.code == NULL_MESSAGE) {
                self.log.report(AnRule::NextPage, t, "an end without further pages sends something else than Null message pages while the partner continues".into());
            }
            self.ended = true;
        }
        self.prev = Some(*p);
    }
}

// ---- the arbitration state diagram (Figure 73-11) ----

/// States of the arbitration diagram (without parallel detection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArbState {
    Enable,
    AbilityDetect,
    AckDetect,
    CompleteAck,
    NextPageWait,
    GoodCheck,
    Good,
    TransmitDisable,
}

/// Inputs of the arbitration diagram at one evaluation.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArbInput {
    pub ability_match: bool,
    pub acknowledge_match: bool,
    pub consistency_match: bool,
    pub nonce_match: bool,
    pub ack_nonce_match: bool,
    pub ack_finished: bool,
    pub np_rx: bool,
    pub np_tx: bool,
    pub an_receive_idle: bool,
    pub hcd_link_ok: bool,
    pub restart: bool,
}

#[derive(Clone)]
/// The arbitration state diagram with break_link_timer (60 .. 75 ms; the model uses 60 ms: the checker accepts the range by comparing against the earliest) and
/// link_fail_inhibit_timer.
pub struct Arbitration {
    pub state: ArbState,
    entered: Ps,
    pub transmit_ack: bool,
    pub transmit_disable: bool,
    pub an_link_good: bool,
    pub base_page: bool,
}

impl Default for Arbitration {
    fn default() -> Self {
        Arbitration::new()
    }
}

impl Arbitration {
    pub fn new() -> Arbitration {
        Arbitration { state: ArbState::Enable, entered: 0, transmit_ack: false, transmit_disable: false, an_link_good: false, base_page: true }
    }

    /// Time spent in the current state at `t`.
    pub fn time_in_state(&self, t: Ps) -> Ps {
        t - self.entered
    }

    /// Put the model into `s` at `t` (a judge that follows the device under test after a report).
    pub fn force(&mut self, t: Ps, s: ArbState) {
        self.go(t, s);
    }

    fn go(&mut self, t: Ps, s: ArbState) {
        self.state = s;
        self.entered = t;
        self.transmit_ack = matches!(s, ArbState::AckDetect | ArbState::CompleteAck);
        self.transmit_disable = s == ArbState::TransmitDisable;
        self.an_link_good = matches!(s, ArbState::Good | ArbState::GoodCheck);
    }

    pub fn step(&mut self, t: Ps, i: &ArbInput) {
        use ArbState::*;
        let d = t - self.entered;
        if i.restart && self.state != Enable {
            self.go(t, TransmitDisable);
            return;
        }
        match self.state {
            Enable => {
                self.base_page = true;
                self.go(t, AbilityDetect);
            }
            AbilityDetect => {
                if i.ability_match && i.nonce_match {
                    self.go(t, TransmitDisable);
                } else if i.ability_match && !i.nonce_match {
                    self.go(t, AckDetect);
                }
            }
            AckDetect => {
                if i.acknowledge_match && i.consistency_match {
                    self.go(t, CompleteAck);
                } else if i.acknowledge_match && !i.consistency_match || i.an_receive_idle {
                    self.go(t, TransmitDisable);
                }
            }
            CompleteAck => {
                if i.ack_finished && !i.np_tx && !i.np_rx {
                    self.go(t, GoodCheck);
                } else if i.ack_finished {
                    self.base_page = false;
                    self.go(t, NextPageWait);
                }
            }
            NextPageWait => {
                if i.ack_finished && !i.np_tx && !i.np_rx {
                    self.go(t, GoodCheck);
                } else if i.ability_match {
                    self.go(t, CompleteAck);
                }
            }
            GoodCheck => {
                if i.hcd_link_ok {
                    self.go(t, Good);
                } else if d >= crate::mutation::lim("A14.inhibit", 500 * MS as i64) as u64 {
                    self.go(t, TransmitDisable);
                }
            }
            Good => {
                if !i.hcd_link_ok {
                    self.go(t, TransmitDisable);
                }
            }
            TransmitDisable => {
                if d >= crate::mutation::lim("A14.break", 60 * MS as i64) as u64 {
                    self.go(t, Enable);
                }
            }
        }
    }
}

/// Compares the technology and FEC a device comes up with with the resolution functions (rules ETH-A12 and ETH-A13).
pub struct ResolutionJudge {
    pub log: Log<AnRule>,
}

impl Default for ResolutionJudge {
    fn default() -> Self {
        ResolutionJudge::new()
    }
}

impl ResolutionJudge {
    pub fn new() -> ResolutionJudge {
        ResolutionJudge { log: Log::default() }
    }

    /// `local` / `lp`: the technology ability fields, `fec_l` / `fec_p` the F0..F3 bits; `dut_hcd` / `dut_fec` what the device under test enabled.
    pub fn judge(&mut self, t: Ps, local: u32, lp: u32, fec_l: u8, fec_p: u8, dut_hcd: Option<u8>, dut_fec: Fec) {
        let want = hcd(local, lp);
        if want != dut_hcd {
            self.log.report(AnRule::Priority, t, format!("the link comes up with technology {dut_hcd:?}, the highest common denominator is {want:?}"));
        }
        // the FEC mode follows from the technology the device came up with: a wrong technology is ETH-A12 only
        if let Some(h) = want.filter(|_| dut_hcd == want) {
            let f = fec_resolve(h, fec_l, fec_p);
            if f != dut_fec {
                self.log.report(AnRule::Fec, t, format!("FEC {dut_fec:?} enabled, 73.6.5 resolves {f:?}"));
            }
        }
    }
}

/// Compares the state of an arbitration state machine with the diagram (rule ETH-A14).
pub struct ArbJudge {
    pub log: Log<AnRule>,
    pub model: Arbitration,
}

impl Default for ArbJudge {
    fn default() -> Self {
        ArbJudge::new()
    }
}

impl ArbJudge {
    pub fn new() -> ArbJudge {
        ArbJudge { log: Log::default(), model: Arbitration::new() }
    }

    /// One evaluation at `t` and the state the device shows after it. The diagram leaves TRANSMIT DISABLE after break_link_timer (60 .. 75 ms, Table 73-7) and AN GOOD CHECK after
    /// link_fail_inhibit_timer (500 .. 510 ms for the 10 Gb/s per lane technologies): the model leaves at the minimum, the device may follow up to the maximum.
    pub fn step(&mut self, t: Ps, i: &ArbInput, dut: ArbState) {
        let mut next = self.model.clone();
        next.step(t, i);
        if next.state == dut {
            self.model = next;
            return;
        }
        if dut == self.model.state {
            let d = self.model.time_in_state(t);
            let late_ok = match (self.model.state, next.state) {
                (ArbState::TransmitDisable, ArbState::Enable) => d < crate::mutation::lim("A14.break_max", 75 * MS as i64) as u64,
                (ArbState::GoodCheck, ArbState::TransmitDisable) => !i.hcd_link_ok && d < crate::mutation::lim("A14.inhibit_max", 510 * MS as i64) as u64,
                _ => false,
            };
            if late_ok {
                return;
            }
        }
        self.log.report(AnRule::Arbitration, t, format!("the state machine is in {dut:?}, the diagram is in {:?} (next {:?})", self.model.state, next.state));
        self.model.force(t, dut);
    }
}
