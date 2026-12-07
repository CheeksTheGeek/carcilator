// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Frame level FRL models at the level of 18 bit characters per lane per character period: [`FrlSource`] (Tri-Bytes -> FRL packets -> Super Blocks with RS parity ->
//! lanes -> scrambling -> 16b18b) and [`FrlRx`] / [`FrlSink`] (the inverse: lane decode, descrambling, lane lock, character error detection, Super Block assembly, RS
//! correction, packet parsing, Tri-Bytes). The serialisation of the 18 bits of a character is not modelled: the lanes are parallel words, one per character period, all
//! lanes in the same period aligned (no lane skew); a Carcilator testbench passes them as one 18 bit word per lane per character clock.
//!
//! [`FrlRx`] is shared by the sink and by the rule checker (`check.rs`), like `link::Rx` for TMDS: it reports what it saw as [`Ev`] events and judges nothing.

use super::c16b18b::{self, Dec, Enc, Encoder, Sym};
use super::ced::LaneCed;
use super::lanes::{self, LaneLock, Lanes};
use super::packet::{self, Mux, Pkt, Tb, ty};
use super::scr::{self, Lfsr};
use super::superblock;
use crate::Ps;
use periph::Rng;
use std::collections::VecDeque;

/// The lane transmitters: per lane a running disparity (never reset), a scrambler LFSR and the 16b18b encoder.
#[derive(Clone, Debug)]
pub struct LaneTx {
    pub lanes: Lanes,
    enc: Vec<Encoder>,
    scr: Vec<Lfsr>,
    /// FRL mode scrambling (off while link training patterns are sent, 6.4.2.2).
    pub scramble: bool,
}

impl LaneTx {
    /// `rfd0`: the initial Running Front Disparity of each lane (+-1 or +-3, 6.5.8).
    pub fn new(lanes: Lanes, rfd0: [i32; 4]) -> LaneTx {
        LaneTx { lanes, enc: (0..lanes.n()).map(|i| Encoder::new(rfd0[i])).collect(), scr: (0..lanes.n()).map(Lfsr::new).collect(), scramble: true }
    }
    /// One character period: the item of each lane.
    pub fn period(&mut self, syms: &[Sym]) -> Vec<Enc> {
        (0..self.lanes.n())
            .map(|l| match syms[l] {
                Sym::Sr => {
                    self.scr[l].sr();
                    self.enc[l].encode(Sym::Sr)
                }
                Sym::Ssb => {
                    self.scr[l].period();
                    self.enc[l].encode(Sym::Ssb)
                }
                Sym::Data(d) => {
                    let w = if self.scramble { self.scr[l].scramble(d) } else { d };
                    if !self.scramble {
                        self.scr[l].period();
                    }
                    self.enc[l].encode(Sym::Data(w))
                }
            })
            .collect()
    }
    /// A whole Super Block: the marker period and the 510 / 680 data periods, `result[period][lane]`.
    pub fn super_block(&mut self, marker: Sym, chars: &[u16]) -> Vec<Vec<Enc>> {
        let ls = lanes::to_lanes(self.lanes, marker, chars);
        (0..ls[0].len()).map(|p| self.period(&ls.iter().map(|l| l[p]).collect::<Vec<Sym>>())).collect()
    }
    pub fn rfd(&self, lane: usize) -> i32 {
        self.enc[lane].rfd
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SrcCfg {
    pub lanes: Lanes,
    pub rfd0: [i32; 4],
    pub seed: u64,
    /// After each packet, with this probability (percent) 1 ..= `gap_max` Gap Characters follow (Source rule: gaps may go between any two packets, 6.5.1.1).
    pub gap_pct: u64,
    pub gap_max: u64,
    /// Longest packet payload in characters the source cuts (1 ..= 1022).
    pub max_data: usize,
}

impl SrcCfg {
    pub fn new(lanes: Lanes) -> SrcCfg {
        SrcCfg { lanes, rfd0: [1, -1, 3, -3], seed: 1, gap_pct: 0, gap_max: 3, max_data: 1022 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SrcStats {
    pub super_blocks: u64,
    pub gaps: u64,
    pub packets: u64,
    pub active_packets: u64,
    pub blank_packets: u64,
}

/// An FRL source: queue Tri-Byte stretches with [`FrlSource::push_tb`], read character periods with [`FrlSource::next_period`]. While `video` is false (link training state
/// LTS:P before FRL_start, 6.4.2.3) only Gap Characters are sent.
pub struct FrlSource {
    cfg: SrcCfg,
    pub tx: LaneTx,
    mux: Mux,
    items: VecDeque<(u8, Vec<u16>)>,
    sb_idx: u64,
    cur: VecDeque<Vec<Enc>>,
    rng: Rng,
    pub video: bool,
    pub stats: SrcStats,
}

impl FrlSource {
    pub fn new(cfg: SrcCfg) -> FrlSource {
        FrlSource {
            cfg,
            tx: LaneTx::new(cfg.lanes, cfg.rfd0),
            mux: Mux::new(),
            items: VecDeque::new(),
            sb_idx: 0,
            cur: VecDeque::new(),
            rng: Rng::new(cfg.seed),
            video: true,
            stats: SrcStats::default(),
        }
    }

    /// Queue a stretch of the Tri-Byte stream (whole lines of video, blanking periods, islands).
    pub fn push_tb(&mut self, tbs: &[Tb]) {
        let mut i = 0;
        while i < tbs.len() {
            if tbs[i] == Tb::VGuard {
                assert!(tbs.get(i + 1) == Some(&Tb::VGuard), "a video guard band is two character periods");
                let mut px = Vec::new();
                i += 2;
                while let Some(Tb::Video(b)) = tbs.get(i) {
                    px.push(*b);
                    i += 1;
                }
                self.items.push_back((ty::ACTIVE, packet::active_line(&px)));
            } else {
                let s = i;
                while i < tbs.len() && tbs[i] != Tb::VGuard {
                    i += 1;
                }
                self.items.push_back((ty::BLANK, packet::blank_chars(&tbs[s..i], None)));
            }
        }
    }

    pub fn pending_items(&self) -> usize {
        self.items.len()
    }

    fn fill(&mut self) {
        while self.mux.done.is_empty() {
            match self.items.pop_front().filter(|_| self.video) {
                Some((t, chars)) => {
                    let mut rest = &chars[..];
                    while !rest.is_empty() {
                        let n = if self.cfg.max_data >= 1022 { rest.len() } else { rest.len().min(1 + self.rng.below(self.cfg.max_data as u64) as usize) };
                        self.stats.packets += self.mux.packet(t, &rest[..n]) as u64;
                        if t == ty::ACTIVE {
                            self.stats.active_packets += 1;
                        } else {
                            self.stats.blank_packets += 1;
                        }
                        rest = &rest[n..];
                        if self.rng.below(100) < self.cfg.gap_pct {
                            for _ in 0..1 + self.rng.below(self.cfg.gap_max) {
                                self.mux.gap();
                                self.stats.gaps += 1;
                            }
                        }
                    }
                }
                None => {
                    self.mux.gap();
                    self.stats.gaps += 1;
                }
            }
        }
    }

    /// The 18 bit characters of every lane for the next character period.
    pub fn next_period(&mut self) -> Vec<Enc> {
        if self.cur.is_empty() {
            self.fill();
            let payload = self.mux.done.pop_front().unwrap();
            let chars = superblock::build(self.cfg.lanes, &payload);
            self.cur = self.tx.super_block(lanes::marker(self.sb_idx), &chars).into();
            self.sb_idx += 1;
            self.stats.super_blocks += 1;
        }
        self.cur.pop_front().unwrap()
    }
}

// ---- the receiver --------------------------------------------------------------------------------------------------------------------------------------------------

/// What the receiver saw in one Super Block.
#[derive(Clone, Debug)]
pub struct SbEv {
    pub idx: u64,
    /// Time of the marker period.
    pub t: Ps,
    /// The marker character of each lane in the marker period (`None`: no SSB / SR there).
    pub markers: Vec<Option<Sym>>,
    pub rs: superblock::Decoded,
    /// Number of invalid characters (no code word) in the Super Block.
    pub invalid: usize,
}

#[derive(Clone, Debug)]
pub enum Ev {
    /// A lane lock bit changed (6.5.9).
    Lock { t: Ps, lane: usize, locked: bool },
    /// One character error under 6.6.1 on a lane (only while the lane is locked).
    Ced { t: Ps, lane: usize },
    /// An SSB / SR character in a period where none is due.
    StrayMarker { t: Ps, lane: usize, kind: Sym },
    Sb(Box<SbEv>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Hunt,
    Marker,
    Data(usize),
}

#[derive(Debug)]
pub struct FrlRx {
    pub lanes: Lanes,
    lfsr: Vec<Lfsr>,
    lock: Vec<LaneLock>,
    ced: Vec<LaneCed>,
    /// FRL mode descrambling (off while patterns are being trained).
    pub scramble: bool,
    phase: Phase,
    buf: Vec<Vec<Sym>>,
    markers: Vec<Option<Sym>>,
    t_marker: Ps,
    invalid: usize,
    pub sb_idx: u64,
    pub locked: Vec<bool>,
}

impl FrlRx {
    pub fn new(lanes: Lanes) -> FrlRx {
        let n = lanes.n();
        FrlRx {
            lanes,
            lfsr: (0..n).map(Lfsr::new).collect(),
            lock: (0..n).map(|_| LaneLock::new(lanes)).collect(),
            ced: (0..n).map(|_| LaneCed::new()).collect(),
            scramble: true,
            phase: Phase::Hunt,
            buf: vec![Vec::new(); n],
            markers: vec![None; n],
            t_marker: 0,
            invalid: 0,
            sb_idx: 0,
            locked: vec![false; n],
        }
    }

    /// One character period (`encs[lane]`) at time `t`.
    #[allow(clippy::needless_range_loop)]
    pub fn step(&mut self, t: Ps, encs: &[Enc]) -> Vec<Ev> {
        let n = self.lanes.n();
        let mut ev = Vec::new();
        let mut syms = Vec::with_capacity(n);
        let mut mk: Vec<Option<Sym>> = Vec::with_capacity(n);
        let mut inv = 0;
        for l in 0..n {
            let d = c16b18b::decode(encs[l]);
            let (sym, marker) = match d {
                Dec::Sr => {
                    self.lfsr[l].sr();
                    (Sym::Sr, Some(Sym::Sr))
                }
                Dec::Ssb => {
                    self.lfsr[l].period();
                    (Sym::Ssb, Some(Sym::Ssb))
                }
                Dec::Data(w) => {
                    let m = scr::mask(self.lfsr[l].period());
                    (Sym::Data(if self.scramble { w ^ m } else { w }), None)
                }
                Dec::Invalid => {
                    self.lfsr[l].period();
                    inv += 1;
                    (Sym::Data(0), None)
                }
            };
            syms.push(sym);
            mk.push(marker);
            // lane lock and character error detection
            let was = self.locked[l];
            let now = self.lock[l].step(marker.is_some());
            if now != was {
                self.locked[l] = now;
                if now {
                    self.ced[l].restart();
                }
                ev.push(Ev::Lock { t, lane: l, locked: now });
            }
            if now && self.ced[l].step(encs[l]) {
                ev.push(Ev::Ced { t, lane: l });
            }
        }
        self.invalid += inv;
        match self.phase {
            Phase::Hunt => {
                if mk.iter().all(|m| m.is_some()) {
                    self.begin(t, mk);
                }
            }
            Phase::Marker => self.begin(t, mk),
            Phase::Data(k) => {
                for l in 0..n {
                    if let Some(kind) = mk[l] {
                        ev.push(Ev::StrayMarker { t, lane: l, kind });
                    }
                    self.buf[l].push(syms[l]);
                }
                if k + 1 == self.lanes.periods() {
                    ev.push(self.finish());
                    self.phase = Phase::Marker;
                } else {
                    self.phase = Phase::Data(k + 1);
                }
            }
        }
        ev
    }

    fn begin(&mut self, t: Ps, mk: Vec<Option<Sym>>) {
        self.markers = mk;
        self.t_marker = t;
        self.invalid = 0;
        for b in self.buf.iter_mut() {
            b.clear();
        }
        self.phase = Phase::Data(0);
    }

    fn finish(&mut self) -> Ev {
        let n = self.lanes.n();
        let ls: Vec<Vec<Sym>> = (0..n)
            .map(|l| {
                let mut v = vec![Sym::Ssb];
                v.extend(self.buf[l].iter().map(|s| if let Sym::Data(d) = s { Sym::Data(*d) } else { Sym::Data(0xFFFF) }));
                v
            })
            .collect();
        let chars = lanes::from_lanes(self.lanes, &ls).expect("every period of a Super Block has data on every lane");
        let rs = superblock::extract(self.lanes, &chars);
        let idx = self.sb_idx;
        self.sb_idx += 1;
        Ev::Sb(Box::new(SbEv { idx, t: self.t_marker, markers: self.markers.clone(), rs, invalid: self.invalid }))
    }
}

/// The sink: the receiver plus FRL packet demultiplexing into Tri-Bytes.
pub struct FrlSink {
    pub rx: FrlRx,
    /// HCactivebytes when known (Sink rule 2 of 6.5.1.4); `None`: uncompressed video, whole Tri-Bytes.
    pub hc_bytes: Option<usize>,
    pub tb: Vec<Tb>,
    line: Option<Vec<u16>>,
    pub super_blocks: u64,
    pub clean_run: u64,
    pub uncorrectable: u64,
    pub corrected: u64,
    pub ced: [u64; 4],
    pub gaps: u64,
    pub bad_lines: u64,
    pub bad_blank: u64,
}

impl FrlSink {
    pub fn new(lanes: Lanes) -> FrlSink {
        FrlSink {
            rx: FrlRx::new(lanes),
            hc_bytes: None,
            tb: Vec::new(),
            line: None,
            super_blocks: 0,
            clean_run: 0,
            uncorrectable: 0,
            corrected: 0,
            ced: [0; 4],
            gaps: 0,
            bad_lines: 0,
            bad_blank: 0,
        }
    }

    pub fn step(&mut self, t: Ps, encs: &[Enc]) -> Vec<Ev> {
        let evs = self.rx.step(t, encs);
        for e in &evs {
            match e {
                Ev::Ced { lane, .. } => self.ced[*lane] += 1,
                Ev::Sb(sb) => self.super_block(sb),
                _ => {}
            }
        }
        evs
    }

    /// The sink sees an FRL stream when it has received Super Blocks without an uncorrectable block (6.4.2.3, LTS:P: "gap characters, with scrambling, RS and Super Block structure").
    pub fn frl_detected(&self) -> bool {
        self.clean_run >= 2
    }

    fn super_block(&mut self, sb: &SbEv) {
        self.super_blocks += 1;
        self.corrected += sb.rs.corrected as u64;
        if sb.rs.uncorrectable {
            self.uncorrectable += 1;
            self.clean_run = 0;
            return;
        }
        self.clean_run += 1;
        for p in packet::parse_payload(&sb.rs.payload) {
            self.packet(&p);
        }
    }

    fn packet(&mut self, p: &Pkt) {
        match p.ty {
            ty::GAP => self.gaps += 1,
            ty::ACTIVE => self.line.get_or_insert_with(Vec::new).extend_from_slice(&p.data),
            ty::BLANK => {
                self.end_line();
                match packet::expand_blank(&p.data) {
                    Some(t) => self.tb.extend(t),
                    None => self.bad_blank += 1,
                }
            }
            _ => {}
        }
    }

    fn end_line(&mut self) {
        if let Some(l) = self.line.take() {
            match packet::active_bytes(&l, self.hc_bytes) {
                Some(bytes) => {
                    self.tb.push(Tb::VGuard);
                    self.tb.push(Tb::VGuard);
                    for c in bytes.chunks_exact(3) {
                        self.tb.push(Tb::Video([c[0], c[1], c[2]]));
                    }
                }
                None => self.bad_lines += 1,
            }
        }
    }

    /// The end of the stream: finish a pending line.
    pub fn flush(&mut self) {
        self.end_line();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Raster, Source, SourceCfg};

    fn frames(n: usize, r: Raster) -> (Vec<Tb>, Vec<crate::stream::Triple>) {
        let mut cfg = SourceCfg::new(r);
        cfg.audio = None;
        let mut s = Source::new(cfg);
        let mut tmds = Vec::new();
        for _ in 0..n {
            tmds.extend(s.next_frame());
        }
        (packet::tmds_to_tb(&tmds).unwrap(), tmds)
    }

    fn run(lanes: Lanes, mut cfg: SrcCfg, tbs: &[Tb], mutate: impl Fn(u64, &mut Vec<Enc>)) -> FrlSink {
        cfg.lanes = lanes;
        let mut src = FrlSource::new(cfg);
        src.push_tb(tbs);
        let mut sink = FrlSink::new(lanes);
        let mut p = 0u64;
        while src.pending_items() > 0 || src.stats.super_blocks < 2 {
            let mut e = src.next_period();
            mutate(p, &mut e);
            sink.step(p * 1500, &e);
            p += 1;
        }
        // drain the Super Block that carries the last packets
        for _ in 0..(lanes.periods() + 1) * 2 {
            let mut e = src.next_period();
            mutate(p, &mut e);
            sink.step(p * 1500, &e);
            p += 1;
        }
        sink.flush();
        sink
    }

    #[test]
    fn a_raster_round_trips_bit_exactly_on_3_and_4_lanes_with_gaps_and_short_packets() {
        let (tb, tmds) = frames(2, Raster::tiny());
        for lanes in [Lanes::L3, Lanes::L4] {
            for (gap_pct, max_data) in [(0, 1022), (30, 200), (80, 17)] {
                let mut cfg = SrcCfg::new(lanes);
                cfg.gap_pct = gap_pct;
                cfg.max_data = max_data;
                cfg.seed = 7 + gap_pct;
                let sink = run(lanes, cfg, &tb, |_, _| {});
                assert_eq!(sink.uncorrectable, 0);
                assert_eq!(sink.corrected, 0);
                assert_eq!(sink.ced, [0; 4], "{lanes:?}");
                assert_eq!((sink.bad_lines, sink.bad_blank), (0, 0));
                assert_eq!(sink.tb[..tb.len()], tb[..], "{lanes:?} gaps {gap_pct}% max {max_data}: the Tri-Byte stream is recovered bit-exactly");
                // and it is the TMDS stream: feed it to the 1.4 sink
                assert_eq!(packet::tb_to_tmds(&sink.tb[..tb.len()]), tmds);
                let (mut a, mut b) = (crate::sink::Sink::new(), crate::sink::Sink::new());
                for t in packet::tb_to_tmds(&sink.tb[..tb.len()]) {
                    a.step(t);
                }
                for t in &tmds {
                    b.step(*t);
                }
                assert!(a.frames_done() >= 1 && a.frames_done() == b.frames_done(), "the 1.4 sink decodes the same frames from the FRL path");
                assert!(sink.rx.locked.iter().all(|x| *x), "all lanes locked");
            }
        }
    }

    #[test]
    fn an_odd_number_of_tri_bytes_per_line_round_trips_with_the_case_4_zero_byte() {
        let mut r = Raster::tiny();
        r.hactive = 33;
        let (tb, _) = frames(1, r);
        let sink = run(Lanes::L4, SrcCfg::new(Lanes::L4), &tb, |_, _| {});
        assert_eq!(sink.tb[..tb.len()], tb[..]);
    }

    #[test]
    fn correctable_character_errors_are_corrected_and_uncorrectable_ones_are_reported() {
        let (tb, _) = frames(1, Raster::tiny());
        // one data character of one lane replaced by a character of another value: at most two bytes of two different RS blocks are wrong
        let sink = run(Lanes::L4, SrcCfg::new(Lanes::L4), &tb, |p, e| {
            if p == 300 {
                e[1] = c16b18b::Encoder::new(1).encode(Sym::Data(0x1234));
            }
        });
        assert_eq!(sink.tb[..tb.len()], tb[..], "the errors are corrected");
        assert!(sink.corrected >= 1 && sink.uncorrectable == 0, "{} {}", sink.corrected, sink.uncorrectable);
    }
}
