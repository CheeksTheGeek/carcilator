// SPDX-License-Identifier: GPL-3.0-or-later
//! The spec-mode lane shim for 64.0 GT/s: 1b/1b coding, Flit Mode, PAM4 (PCIe Base 6.0 4.2.3, 4.2.5, 4.2.8.3), the counterpart of
//! [`super::link::SpecLink`] for rate 6.
//!
//! The engine's packets (`STP seq body END`, `SDP dllp END`) travel as a tunnel byte stream in the TL bytes of 256-byte flits (a
//! 2-byte count, then items `kind(1) len(2) data`): the legacy engine keeps its own LCRC / sequence numbers, so its TLPs cannot be
//! re-laid in the spec TLP formats of the flit. Everything below that is the specification: flit layout, DLP bytes, 8-byte CRC,
//! 3-way FEC ([`super::flitio`]), byte striping, the per-lane scrambler, Gray coding, precoding, PAM4 levels, EIEOS / SDS /
//! Control SKP / EIOS as 1b/1b Ordered Sets, and IDLE / NOP flits when there is no traffic. A wire symbol (the pin value) is the byte
//! of the four PAM4 levels of one symbol time ([`super::flitio::pack_levels`]).

use super::flit::{eieos_1b, eios_1b, infer_os, sds_1b, Os1b};
use super::flitio::{build_flit, parse_flit, Dlp, FlitError, LaneDecoder, LaneEncoder, TL_BYTES, USAGE_NOP, USAGE_PAYLOAD};
use super::stream::legacy;
use super::PhyMode;
use std::collections::VecDeque;

type Row = [u16; 16];

/// Flits between two SKP Ordered Sets at x16 with 1b/1b common clock (Table 4-21 p.392).
pub const SKP_INTERVAL_FLITS: u32 = 748;

const KIND_TLP: u8 = 1;
const KIND_TLP_NULL: u8 = 2;
const KIND_DLLP: u8 = 3;

/// Receiver findings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Err6 {
    Flit(FlitError),
    /// A tunnel item with a bad kind / length.
    Tunnel,
    /// A flit whose Flit Usage is reserved.
    Usage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Off,
    Start,
    Sds,
    Ctl,
    Flits,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rx6 {
    Legacy,
    Hunt,
    Aligned,
    Locked,
}

#[derive(Clone, Copy, Debug)]
enum Os6 {
    Eieos,
    Eios,
}

#[derive(Clone, Debug)]
enum Lp {
    Idle,
    Tlp(Vec<u8>),
    Dllp(Vec<u8>),
}

#[derive(Clone, Debug, Default)]
pub struct Stats6 {
    pub flits_tx: u64,
    pub payload_flits_tx: u64,
    pub flits_rx: u64,
    pub payload_flits_rx: u64,
    pub skp_tx: u64,
    pub skp_rx: u64,
    pub bad_flits: u64,
    pub ts_dropped: u64,
}

/// The shim.
pub struct Flit6Link {
    w: usize,
    mode: PhyMode,
    // ---- transmit
    enc: LaneEncoder,
    ph: Ph,
    lp: Lp,
    tbuf: VecDeque<u8>,
    seq: u16,
    prior: bool,
    any_payload: bool,
    fifo: Vec<VecDeque<u16>>,
    os_q: VecDeque<(u64, Os6)>,
    popped: u64,
    since_skp: u32,
    /// Flits between SKP Ordered Sets (default [`SKP_INTERVAL_FLITS`]).
    pub skp_interval: u32,
    acc: Option<(Vec<Row>, usize)>,
    ei_req: bool,
    // ---- receive
    dec: LaneDecoder,
    rx: Rx6,
    rq: Vec<VecDeque<u8>>,
    hist: VecDeque<Row>,
    rbuf: Vec<u8>,
    out_syms: VecDeque<u16>,
    rows: VecDeque<Row>,
    pub errors: Vec<Err6>,
    pub stats: Stats6,
    /// A deliberate defect of the transmitter for fault runs (test harness only): `(kind, index of the Payload flit that carries it)`.
    pub fault: Option<(FlitFault, u64)>,
}

/// A defect the transmitter can be told to build into one Payload flit (the fault runs of the Flit environment: the lane checker must
/// report the rule that exists only at Base 6.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlitFault {
    /// One bit of the TL bytes flipped before the FEC is computed: the CRC does not match, the ECC groups are consistent (`PHY6-FLT-01`).
    Crc,
    /// The Flit Sequence Number of a Payload flit with Replay Command 00b is 0 (`PHY6-DLP-02`).
    SeqZero,
}

impl FlitFault {
    /// `crc` or `seq0`.
    pub fn parse(s: &str) -> Option<FlitFault> {
        match s {
            "crc" => Some(FlitFault::Crc),
            "seq0" => Some(FlitFault::SeqZero),
            _ => None,
        }
    }
}

impl Flit6Link {
    pub fn new(w: usize) -> Self {
        assert!(matches!(w, 1 | 2 | 4 | 8 | 16), "a flit stripes over 1, 2, 4, 8 or 16 lanes");
        Flit6Link {
            w,
            mode: PhyMode::default(),
            enc: LaneEncoder::new(w, false),
            ph: Ph::Off,
            lp: Lp::Idle,
            tbuf: VecDeque::new(),
            seq: 0,
            prior: false,
            any_payload: false,
            fifo: vec![VecDeque::new(); w],
            os_q: VecDeque::new(),
            popped: 0,
            since_skp: 0,
            skp_interval: SKP_INTERVAL_FLITS,
            acc: None,
            ei_req: false,
            dec: LaneDecoder::new(w, false),
            rx: Rx6::Legacy,
            rq: vec![VecDeque::new(); w],
            hist: VecDeque::new(),
            rbuf: vec![],
            out_syms: VecDeque::new(),
            rows: VecDeque::new(),
            errors: vec![],
            stats: Stats6::default(),
            fault: None,
        }
    }

    pub fn on(&self) -> bool {
        self.mode.block && self.mode.flit && self.mode.rate_gen >= 6
    }

    pub fn set_mode(&mut self, m: PhyMode) {
        let was = self.on();
        self.mode = m;
        if self.on() {
            self.enc.set_precode(m.tx_precode);
            self.dec.set_precode(m.rx_precode);
            if !was {
                self.ph = Ph::Start;
            }
        } else if was {
            let (w, s) = (self.w, self.skp_interval);
            *self = Flit6Link::new(w);
            self.skp_interval = s;
        }
    }

    // =============================================================================================================
    // Transmit
    // =============================================================================================================

    pub fn tx_clock(&mut self, row: &Row, ei: bool) -> (Row, bool) {
        if self.ph == Ph::Off {
            self.ph = Ph::Start;
        }
        if ei && !self.ei_req {
            self.ei_req = true;
            if self.ph != Ph::Ended {
                self.queue_os(Os6::Eios);
            }
        }
        if !ei && self.ei_req {
            self.ei_req = false;
            self.ph = Ph::Start;
            self.since_skp = 0;
        }
        if !ei {
            self.feed(row);
        }
        let mut out = [0u16; 16];
        if self.ph == Ph::Ended && self.ei_req {
            return (out, true);
        }
        if self.fifo[0].is_empty() {
            self.gen_chunk();
        }
        for (l, o) in out.iter_mut().enumerate().take(self.w) {
            *o = self.fifo[l].pop_front().unwrap_or(0);
        }
        (out, false)
    }

    fn feed(&mut self, row: &Row) {
        if let Some((rows, need)) = &mut self.acc {
            rows.push(*row);
            if *need == 0 {
                *need = if matches!(row[0], legacy::SKP | legacy::IDL | 0x13c | 0x1fc) { 4 } else { 16 };
            }
            if rows.len() == *need {
                let (rows, need) = self.acc.take().unwrap();
                if need == 16 {
                    self.stats.ts_dropped += 1; // Recovery TS1/TS2 at 64 GT/s: not modelled (gap)
                } else {
                    match rows[1][0] {
                        legacy::IDL => self.queue_os(Os6::Eios),
                        0x1fc => self.queue_os(Os6::Eieos),
                        _ => {} // SKP: the shim schedules its own; FTS: unused in flit mode
                    }
                }
            }
            return;
        }
        if matches!(self.lp, Lp::Idle) && row[0] == legacy::COM {
            self.acc = Some((vec![*row], 0));
            return;
        }
        for &e in &row[..self.w] {
            match &mut self.lp {
                Lp::Idle => match e {
                    legacy::STP => self.lp = Lp::Tlp(vec![]),
                    legacy::SDP => self.lp = Lp::Dllp(vec![]),
                    _ => {}
                },
                Lp::Tlp(v) => match e {
                    legacy::END | legacy::EDB => {
                        let b = std::mem::take(v);
                        self.lp = Lp::Idle;
                        self.item(if e == legacy::EDB { KIND_TLP_NULL } else { KIND_TLP }, &b);
                    }
                    0..=0xFF => v.push(e as u8),
                    _ => self.lp = Lp::Idle,
                },
                Lp::Dllp(v) => match e {
                    legacy::END => {
                        let b = std::mem::take(v);
                        self.lp = Lp::Idle;
                        self.item(KIND_DLLP, &b);
                    }
                    0..=0xFF => v.push(e as u8),
                    _ => self.lp = Lp::Idle,
                },
            }
        }
    }

    /// An Ordered Set goes after the tunnel bytes already queued.
    fn queue_os(&mut self, o: Os6) {
        self.os_q.push_back((self.popped + self.tbuf.len() as u64, o));
    }

    fn item(&mut self, kind: u8, data: &[u8]) {
        self.tbuf.push_back(kind);
        self.tbuf.push_back((data.len() >> 8) as u8);
        self.tbuf.push_back(data.len() as u8);
        self.tbuf.extend(data.iter().copied());
    }

    fn push_os(&mut self, syms: &[u8], advance: bool) {
        for l in 0..self.w {
            for &s in syms {
                let b = self.enc.os_symbol(l, s, advance);
                self.fifo[l].push_back(b as u16);
            }
        }
    }

    fn gen_chunk(&mut self) {
        match self.ph {
            Ph::Off | Ph::Ended => {
                if self.ph == Ph::Ended && !self.tbuf.is_empty() {
                    self.ph = Ph::Start;
                    return self.gen_chunk();
                }
                for f in &mut self.fifo {
                    f.push_back(0);
                }
            }
            Ph::Start => {
                self.push_os(&eieos_1b(), true);
                self.enc.reset_lfsr();
                self.ph = Ph::Sds;
            }
            Ph::Sds => {
                // sent twice back to back (Table 4-43 p.439)
                self.push_os(&sds_1b(), true);
                self.push_os(&sds_1b(), true);
                self.ph = Ph::Ctl;
            }
            Ph::Ctl => {
                self.skp();
                self.ph = Ph::Flits;
            }
            Ph::Flits => {
                if self.os_q.front().is_some_and(|(at, _)| *at <= self.popped) {
                    let (_, o) = self.os_q.pop_front().unwrap();
                    match o {
                        Os6::Eieos => {
                            self.push_os(&eieos_1b(), true);
                            self.enc.reset_lfsr();
                        }
                        Os6::Eios => {
                            self.push_os(&eios_1b(), true);
                            self.ph = Ph::Ended;
                        }
                    }
                } else if self.since_skp >= self.skp_interval {
                    self.skp();
                    self.since_skp = 0;
                } else {
                    self.emit_flit();
                    self.since_skp += 1;
                }
            }
        }
    }

    fn skp(&mut self) {
        self.stats.skp_tx += 1;
        for l in 0..self.w {
            for b in self.enc.control_skp(l) {
                let p = self.enc.os_symbol(l, b, false);
                self.fifo[l].push_back(p as u16);
            }
        }
    }

    fn emit_flit(&mut self) {
        let n = self.tbuf.len().min(TL_BYTES - 2);
        let mut tl = vec![0u8; TL_BYTES];
        let dlp;
        let mut fdlp = None;
        if n > 0 {
            tl[0] = (n >> 8) as u8;
            tl[1] = n as u8;
            for t in tl.iter_mut().skip(2).take(n) {
                *t = self.tbuf.pop_front().unwrap();
            }
            self.popped += n as u64;
            self.seq = if self.seq >= 1023 { 1 } else { self.seq + 1 };
            dlp = Dlp { usage: USAGE_PAYLOAD, prior_payload: self.prior, seq: self.seq, ..Default::default() };
            if let Some((FlitFault::SeqZero, at)) = self.fault {
                if self.stats.payload_flits_tx == at {
                    fdlp = Some(Dlp { seq: 0, ..dlp });
                }
            }
            self.prior = true;
            self.any_payload = true;
            self.stats.payload_flits_tx += 1;
        } else if self.any_payload {
            // NOP flit: Flit Usage 00b, the Flit Sequence Number is NEXT_TX_FLIT_SEQ_NUM - 1 (Table 4-16)
            dlp = Dlp { usage: USAGE_NOP, prior_payload: self.prior, seq: self.seq, ..Default::default() };
            self.prior = false;
        } else {
            // IDLE flit: all-zero DLP bytes
            dlp = Dlp::default();
        }
        if let Some((FlitFault::Crc, at)) = self.fault {
            if n > 0 && self.stats.payload_flits_tx == at + 1 {
                // flip a TL bit and let the FEC be computed over the flipped flit: the CRC fails, the ECC groups are consistent
                tl[100] ^= 0x40;
                let mut f = build_flit(&tl, &dlp);
                // build_flit computed the CRC over the flipped bytes: put the CRC of the original bytes back, then the FEC again
                tl[100] ^= 0x40;
                let good = build_flit(&tl, &dlp);
                f[super::flitio::CRC_OFF..super::flitio::CRC_OFF + 8].copy_from_slice(&good[super::flitio::CRC_OFF..super::flitio::CRC_OFF + 8]);
                crate::flit6_codec::flit6_ecc_encode(&mut f);
                self.stats.flits_tx += 1;
                let lanes = self.enc.flit(&f);
                for (l, v) in lanes.iter().enumerate() {
                    self.fifo[l].extend(v.iter().map(|&b| b as u16));
                }
                return;
            }
        }
        let f = build_flit(&tl, &fdlp.as_ref().unwrap_or(&dlp));
        self.stats.flits_tx += 1;
        let lanes = self.enc.flit(&f);
        for (l, v) in lanes.iter().enumerate() {
            self.fifo[l].extend(v.iter().map(|&b| b as u16));
        }
    }

    // =============================================================================================================
    // Receive
    // =============================================================================================================

    pub fn rx_clock(&mut self, pins: &Row, wire_ei: bool) -> (Row, bool) {
        if self.rx == Rx6::Legacy {
            return self.rx_legacy(pins, wire_ei);
        }
        if !wire_ei {
            for l in 0..self.w {
                self.rq[l].push_back(pins[l] as u8);
            }
            self.rx_run();
        }
        let row = self.rows.pop_front().unwrap_or([0; 16]);
        let ei = wire_ei && self.rows.is_empty();
        if ei && self.rx != Rx6::Hunt {
            self.rx = Rx6::Hunt;
            for q in &mut self.rq {
                q.clear();
            }
        }
        (row, ei)
    }

    fn is_eieos(rows: &[Row], w: usize) -> bool {
        rows.len() == 16 && rows.iter().enumerate().all(|(i, r)| r[..w].iter().all(|&p| p == if i < 8 { 0x00 } else { 0xFF }))
    }

    fn rx_legacy(&mut self, pins: &Row, wire_ei: bool) -> (Row, bool) {
        self.hist.push_back(*pins);
        if self.hist.len() >= 16 {
            let v: Vec<Row> = self.hist.iter().skip(self.hist.len() - 16).copied().collect();
            if Self::is_eieos(&v, self.w) {
                // the EIEOS is consumed; everything before it was already delivered
                self.hist.clear();
                self.dec.reset_lfsr();
                self.rx = Rx6::Aligned;
                return ([0; 16], wire_ei);
            }
        }
        if self.hist.len() > 16 {
            return (self.hist.pop_front().unwrap(), wire_ei);
        }
        ([0; 16], wire_ei)
    }

    fn peek(&self, n: usize) -> Option<Vec<u8>> {
        if self.rq[0].len() < n {
            return None;
        }
        Some(self.rq[0].iter().take(n).copied().collect())
    }

    fn take_os(&mut self, n: usize, advance: bool) {
        for l in 0..self.w {
            for _ in 0..n {
                let b = self.rq[l].pop_front().unwrap();
                self.dec.os_symbol(l, b, advance);
            }
        }
    }

    fn rx_run(&mut self) {
        loop {
            match self.rx {
                Rx6::Legacy => return,
                Rx6::Hunt => {
                    let Some(p) = self.peek(16) else { return };
                    if p == eieos_1b() {
                        self.take_os(16, true);
                        self.dec.reset_lfsr();
                        self.rx = Rx6::Aligned;
                    } else {
                        for q in &mut self.rq {
                            q.pop_front();
                        }
                    }
                }
                Rx6::Aligned => {
                    let Some(p) = self.peek(16) else { return };
                    if p == sds_1b() {
                        if self.rq[0].len() < 32 {
                            return;
                        }
                        self.take_os(32, true);
                        self.rx = Rx6::Locked;
                    } else if p == eieos_1b() {
                        self.take_os(16, true);
                        self.dec.reset_lfsr();
                    } else {
                        self.rx = Rx6::Hunt;
                    }
                }
                Rx6::Locked => {
                    let Some(p) = self.peek(8) else { return };
                    let first8: [u8; 8] = p.try_into().unwrap();
                    match infer_os(&first8) {
                        Os1b::Skp => {
                            if self.rq[0].len() < 40 {
                                return;
                            }
                            self.take_os(40, false);
                            self.stats.skp_rx += 1;
                        }
                        Os1b::Eios => {
                            if self.rq[0].len() < 16 {
                                return;
                            }
                            self.take_os(16, true);
                            self.flush_syms(true);
                            for s in [legacy::COM, legacy::IDL, legacy::IDL, legacy::IDL] {
                                self.rows.push_back(row_all(s, self.w));
                            }
                            self.rx = Rx6::Hunt;
                        }
                        Os1b::Eieos => {
                            if self.rq[0].len() < 16 {
                                return;
                            }
                            self.take_os(16, true);
                            self.dec.reset_lfsr();
                            self.flush_syms(true);
                            for s in [legacy::COM, 0x1fc, 0x1fc, 0x4a] {
                                self.rows.push_back(row_all(s, self.w));
                            }
                        }
                        Os1b::Other => {
                            let n = 256 / self.w;
                            if self.rq[0].len() < n {
                                return;
                            }
                            let lanes: Vec<Vec<u8>> = (0..self.w).map(|l| self.rq[l].drain(..n).collect()).collect();
                            let f = self.dec.flit(&lanes);
                            self.flit(&f);
                        }
                    }
                }
            }
        }
    }

    fn flit(&mut self, f: &[u8; 256]) {
        self.stats.flits_rx += 1;
        let p = match parse_flit(f) {
            Ok(p) => p,
            Err(e) => {
                self.stats.bad_flits += 1;
                self.errors.push(Err6::Flit(e));
                return;
            }
        };
        match p.dlp.usage {
            USAGE_NOP => {}
            USAGE_PAYLOAD => {
                self.stats.payload_flits_rx += 1;
                let n = (((p.tl[0] as usize) << 8) | p.tl[1] as usize).min(TL_BYTES - 2);
                self.rbuf.extend_from_slice(&p.tl[2..2 + n]);
                self.items();
            }
            _ => self.errors.push(Err6::Usage),
        }
    }

    fn items(&mut self) {
        loop {
            if self.rbuf.len() < 3 {
                return;
            }
            let (kind, len) = (self.rbuf[0], ((self.rbuf[1] as usize) << 8) | self.rbuf[2] as usize);
            if self.rbuf.len() < 3 + len {
                return;
            }
            let d: Vec<u8> = self.rbuf[3..3 + len].to_vec();
            self.rbuf.drain(..3 + len);
            self.pad_row();
            match kind {
                KIND_TLP | KIND_TLP_NULL if len >= 2 => {
                    self.out_syms.push_back(legacy::STP);
                    self.out_syms.extend(d.iter().map(|&b| b as u16));
                    self.out_syms.push_back(if kind == KIND_TLP { legacy::END } else { legacy::EDB });
                }
                KIND_DLLP if len == 6 => {
                    self.out_syms.push_back(legacy::SDP);
                    self.out_syms.extend(d.iter().map(|&b| b as u16));
                    self.out_syms.push_back(legacy::END);
                }
                _ => self.errors.push(Err6::Tunnel),
            }
            self.flush_syms(true);
        }
    }

    fn pad_row(&mut self) {
        while !self.out_syms.len().is_multiple_of(self.w) {
            self.out_syms.push_back(legacy::PAD);
        }
    }

    fn flush_syms(&mut self, force: bool) {
        if force {
            self.pad_row();
        }
        while self.out_syms.len() >= self.w {
            let mut r = [0u16; 16];
            for x in r.iter_mut().take(self.w) {
                *x = self.out_syms.pop_front().unwrap();
            }
            self.rows.push_back(r);
        }
    }
}

fn row_all(s: u16, w: usize) -> Row {
    let mut r = [0u16; 16];
    r[..w].fill(s);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(pre: bool) -> PhyMode {
        PhyMode { block: true, rate_gen: 6, flit: true, tx_precode: pre, rx_precode: pre }
    }

    fn tlp(seq: u16, dw: usize, fill: u8, null: bool) -> Vec<u16> {
        let mut v = vec![legacy::STP, (seq >> 8) & 0xF, seq & 0xFF];
        v.extend((0..dw * 4).map(|i| fill.wrapping_add(i as u8) as u16));
        v.push(if null { legacy::EDB } else { legacy::END });
        v
    }

    fn dllp(fill: u8) -> Vec<u16> {
        let mut v = vec![legacy::SDP];
        v.extend((0..6).map(|i| (fill + i) as u16));
        v.push(legacy::END);
        v
    }

    fn run(w: usize, pre: bool, s: &[u16], skp: u32) -> (Vec<u16>, Flit6Link, Flit6Link) {
        let (mut a, mut b) = (Flit6Link::new(w), Flit6Link::new(w));
        a.skp_interval = skp;
        let m = mode(pre);
        let mut rows: Vec<Row> = s
            .chunks(w)
            .map(|c| {
                let mut r = [0u16; 16];
                r[..c.len()].copy_from_slice(c);
                r
            })
            .collect();
        // an EIOS at the end
        for sym in [legacy::COM, legacy::IDL, legacy::IDL, legacy::IDL] {
            rows.push(row_all(sym, w));
        }
        let mut got = vec![];
        for t in 0..rows.len() + 3000 {
            a.set_mode(m);
            b.set_mode(m);
            let row = rows.get(t).copied().unwrap_or([0; 16]);
            let (wire, _) = a.tx_clock(&row, false);
            let (out, _) = b.rx_clock(&wire, false);
            got.extend_from_slice(&out[..w]);
        }
        (got, a, b)
    }

    #[test]
    fn packets_cross_the_pam4_flit_wire_for_every_width() {
        for w in [1usize, 2, 4, 8, 16] {
            for pre in [false, true] {
                let mut s: Vec<u16> = vec![];
                for k in 0..30u8 {
                    s.extend(tlp(k as u16 * 7, 3 + (k as usize % 11), k.wrapping_mul(29), k % 9 == 4));
                    s.extend(dllp(k));
                }
                let (got, a, b) = run(w, pre, &s, 1);
                assert!(b.errors.is_empty(), "w {w}: {:?}", b.errors);
                assert!(a.stats.skp_tx > 2 && b.stats.skp_rx + 1 >= a.stats.skp_tx, "w {w} pre {pre}: {:?} {:?} {:?}", a.stats, b.stats, b.rx);
                assert!(b.stats.payload_flits_rx > 1);
                // the packets come back symbol for symbol (alignment padding and idle dropped); the EIOS closes the stream
                let keep = |v: &[u16]| v.iter().copied().filter(|&x| x != legacy::PAD && x != 0 && x != legacy::COM && x != legacy::IDL).collect::<Vec<_>>();
                assert_eq!(keep(&got), keep(&s), "w {w} precode {pre}");
                assert!(got.windows(4 * w).any(|x| x[0] == legacy::COM && x[w] == legacy::IDL), "EIOS rows");
            }
        }
    }
}
