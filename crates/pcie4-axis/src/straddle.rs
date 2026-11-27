// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The straddle engine: placement (planning) of TLPs into a continuous beat stream, the tuser markers
//! (`is_sop*`/`is_eop*`/pointers, `is_sof_*`/`is_eof_*`), and the stream deframer. Every rule is numbered in
//! `STRADDLE.md`; the comments cite them as `S<n>`.

use crate::bits::{get_bits, set_bits};
use crate::tuser::{field, fl};
use crate::{Alignment, AxiConfig, Beat, Error, Interface, Width};

/// Which marker scheme an interface/width uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// CQ/CC/RQ 512: 2-bit `is_sop`/`is_eop`, starts at DW 0/8.
    Pair512,
    /// RC 512: 4-bit `is_sop`/`is_eop`, starts at DW 0/4/8/12.
    Rc512,
    /// RC 256: `is_sof_0/1`, `is_eof_0/1`, starts at DW 0/4.
    Rc256,
}

/// Geometry of one straddle-enabled interface (S3-S7).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Geo {
    pub iface: Interface,
    pub kind: Kind,
    /// DWs per beat.
    pub w: usize,
    /// Start granule in DWs.
    pub gran: usize,
    pub max_starts: usize,
    pub max_ends: usize,
    /// Smallest legal `is_eop1_ptr` (Pair512, S7).
    pub eop1_min: usize,
    pub desc: usize,
}

/// Validate a straddle configuration and return its geometry. `Err(StraddleUnsupported)` where PG213 defines no straddle
/// form for the interface/width; `BadField` for a bad combination of options (S1, S3).
pub(crate) fn geo(cfg: &AxiConfig, iface: Interface) -> Result<Geo, Error> {
    let kind = match (iface, cfg.width) {
        (Interface::Cq | Interface::Cc | Interface::Rq, Width::W512) => Kind::Pair512,
        (Interface::Rc, Width::W512) => Kind::Rc512,
        (Interface::Rc, Width::W256) => Kind::Rc256,
        _ => return Err(Error::StraddleUnsupported(iface)),
    };
    if cfg.align != Alignment::DwordAligned {
        return Err(Error::BadField("straddle works only in Dword-aligned mode"));
    }
    let n = usize::from(cfg.straddle_tlps);
    let ok = match kind {
        Kind::Pair512 | Kind::Rc256 => n == 2,
        Kind::Rc512 => n == 2 || n == 4,
    };
    if !ok {
        return Err(Error::BadField("straddle_tlps must be 2 (4 is allowed for RC 512 only)"));
    }
    let (gran, eop1_min) = match (kind, iface) {
        (Kind::Pair512, Interface::Cq) => (8, 11),
        (Kind::Pair512, _) => (8, 10),
        (Kind::Rc512 | Kind::Rc256, _) => (4, 0),
    };
    Ok(Geo {
        iface,
        kind,
        w: cfg.width.dws(),
        gran,
        max_starts: n,
        max_ends: n,
        eop1_min,
        desc: if matches!(iface, Interface::Cq | Interface::Rq) { 4 } else { 3 },
    })
}

// ------------------------------------------------------------------ planning (S11)

/// One TLP to place: its length in DWs and whether it is discontinued.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tlp {
    pub len: usize,
    pub disc: bool,
}

/// What happens in one beat: `(position in beat, tlp index)` of every start and end, in ascending position.
#[derive(Clone, Debug, Default)]
pub(crate) struct BeatLay {
    pub starts: Vec<(usize, usize)>,
    pub ends: Vec<(usize, usize)>,
    pub disc: bool,
}

/// Greedy placement: each TLP starts at the earliest granule boundary at or after the end of the previous one at which the
/// per-beat rules still hold (S11). The result is the minimum number of beats, because every constraint depends only on
/// the TLPs already placed and a later start never allows an earlier end.
pub(crate) fn plan(g: &Geo, tlps: &[Tlp]) -> Vec<BeatLay> {
    let mut beats: Vec<BeatLay> = Vec::new();
    let mut pos = 0usize;
    for (i, t) in tlps.iter().enumerate() {
        let mut s = pos.div_ceil(g.gran) * g.gran;
        loop {
            let (b, e) = (s / g.w, s + t.len - 1);
            let eb = e / g.w;
            while beats.len() <= eb {
                beats.push(BeatLay::default());
            }
            if admissible(g, &beats, s, t) {
                beats[b].starts.push((s % g.w, i));
                beats[eb].ends.push((e % g.w, i));
                beats[eb].disc |= t.disc;
                pos = e + 1;
                break;
            }
            s += g.gran;
        }
    }
    while beats.last().is_some_and(|b| b.starts.is_empty() && b.ends.is_empty()) {
        beats.pop();
    }
    beats
}

fn admissible(g: &Geo, beats: &[BeatLay], s: usize, t: &Tlp) -> bool {
    let (b, e) = (s / g.w, s + t.len - 1);
    let eb = e / g.w;
    let cur = &beats[b];
    cur.starts.len() < g.max_starts
        && !cur.disc // S14: nothing starts after a discontinued TLP ended in this beat
        && !(t.disc && !cur.starts.is_empty()) // S14: a discontinued TLP is never a second start
        && beats[eb].ends.len() < g.max_ends
        && !(g.kind == Kind::Rc256 && eb == b && s % g.w == g.gran && cur.starts.is_empty()) // S9
}

// ------------------------------------------------------------------ markers

fn put_at(tuser: &mut [u64], g: &Geo, w: Width, name: &str, off: usize, n: usize, val: u64) {
    let (lo, width) = fl(g.iface, w, name);
    debug_assert!(off + n <= width);
    set_bits(tuser, lo + off, n, val);
}

/// Write the sop/eop markers of one beat (S6, S7, S9).
pub(crate) fn write_markers(g: &Geo, w: Width, tuser: &mut [u64], lay: &BeatLay) {
    match g.kind {
        Kind::Pair512 | Kind::Rc512 => {
            let nb = if g.kind == Kind::Pair512 { 2 } else { 4 };
            put_at(tuser, g, w, "is_sop", 0, nb, (1u64 << lay.starts.len()) - 1);
            put_at(tuser, g, w, "is_eop", 0, nb, (1u64 << lay.ends.len()) - 1);
            for (k, &(pos, _)) in lay.starts.iter().enumerate() {
                put_at(tuser, g, w, &format!("is_sop{k}_ptr"), 0, 2, (pos / 4) as u64);
            }
            for (k, &(pos, _)) in lay.ends.iter().enumerate() {
                put_at(tuser, g, w, &format!("is_eop{k}_ptr"), 0, 4, pos as u64);
            }
        }
        Kind::Rc256 => {
            put_at(tuser, g, w, "is_sof_0", 0, 1, u64::from(!lay.starts.is_empty()));
            put_at(tuser, g, w, "is_sof_1", 0, 1, u64::from(lay.starts.len() == 2));
            for (k, &(pos, _)) in lay.ends.iter().enumerate() {
                put_at(tuser, g, w, &format!("is_eof_{k}"), 0, 4, 1 | (pos as u64) << 1);
            }
        }
    }
    if lay.disc {
        put_at(tuser, g, w, "discontinue", 0, 1, 1);
    }
}

/// The marker content of one beat, decoded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ev {
    pub starts: Vec<usize>,
    pub ends: Vec<usize>,
    pub disc: bool,
}

/// Which family of rule a malformed beat violates (the checker maps these to [`crate::check::Rule`]s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BadKind {
    SopEncoding,
    SopPointer,
    EopEncoding,
    EopPointer,
    UpperStart,
    Order,
    Count,
    Discontinue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bad {
    pub kind: BadKind,
    pub msg: &'static str,
}

fn bad<T>(kind: BadKind, msg: &'static str) -> Result<T, Bad> {
    Err(Bad { kind, msg })
}

fn count_thermo(v: u64, nbits: usize) -> Option<usize> {
    let n = v.count_ones() as usize;
    (v < (1 << nbits) && v == (1u64 << n) - 1).then_some(n)
}

/// Decode and validate the markers of one beat (S4-S9, S14). `open` tells whether a TLP continues into this beat.
pub(crate) fn read_events(g: &Geo, w: Width, tuser: &[u64], open: bool) -> Result<Ev, Bad> {
    let rd = |name: &str| {
        let (lo, width) = fl(g.iface, w, name);
        get_bits(tuser, lo, width)
    };
    let mut ev = Ev { disc: rd("discontinue") != 0, ..Ev::default() };
    match g.kind {
        Kind::Pair512 | Kind::Rc512 => {
            let nb = if g.kind == Kind::Pair512 { 2 } else { 4 };
            let Some(ns) = count_thermo(rd("is_sop"), nb) else {
                return bad(BadKind::SopEncoding, "is_sop is not 00/01/11 (CQ/CC/RQ) or 0000/0001/0011/0111/1111 (RC)");
            };
            let Some(ne) = count_thermo(rd("is_eop"), nb) else {
                return bad(BadKind::EopEncoding, "is_eop is not 00/01/11 (CQ/CC/RQ) or 0000/0001/0011/0111/1111 (RC)");
            };
            if ns > g.max_starts {
                return bad(BadKind::Count, "more TLP starts in the beat than the straddle mode allows");
            }
            if ne > g.max_ends {
                return bad(BadKind::Count, "more TLP ends in the beat than the straddle mode allows");
            }
            for k in 0..ns {
                let p = rd(&format!("is_sop{k}_ptr")) as usize;
                if g.kind == Kind::Pair512 && p & 1 != 0 {
                    return bad(BadKind::SopPointer, "is_sop*_ptr 01/11 is reserved on CQ/CC/RQ (lanes 0 and 32 only)");
                }
                if g.kind == Kind::Rc512 && p < k {
                    return bad(BadKind::SopPointer, "is_sop*_ptr below its minimum (is_sop1_ptr>=1, is_sop2_ptr>=2, is_sop3_ptr=3)");
                }
                if ev.starts.last().is_some_and(|&l| p * 4 <= l) {
                    return bad(BadKind::SopPointer, "start pointers must ascend");
                }
                ev.starts.push(p * 4);
            }
            for k in 0..ne {
                let p = rd(&format!("is_eop{k}_ptr")) as usize;
                let min = match (g.kind, k) {
                    (Kind::Pair512, 1) => g.eop1_min,
                    (Kind::Rc512, 1) => 6,
                    (Kind::Rc512, 2) => 10,
                    (Kind::Rc512, 3) => 14,
                    _ => 0,
                };
                if p < min {
                    return bad(BadKind::EopPointer, "is_eop*_ptr below its minimum for that slot");
                }
                if ev.ends.last().is_some_and(|&l| p <= l) {
                    return bad(BadKind::EopPointer, "end pointers must ascend");
                }
                ev.ends.push(p);
            }
            if g.kind == Kind::Pair512 && ev.starts.contains(&8) && !ev.ends.first().is_some_and(|&e| e <= 7) {
                return bad(BadKind::UpperStart, "a TLP starts at lane 32 but no TLP ends in lanes 0..31 of the beat");
            }
        }
        Kind::Rc256 => {
            let (s0, s1) = (rd("is_sof_0") != 0, rd("is_sof_1") != 0);
            let (e0, e1) = (rd("is_eof_0"), rd("is_eof_1"));
            if s1 && !(s0 && e0 & 1 != 0) {
                return bad(BadKind::SopEncoding, "is_sof_1 without is_sof_0 and is_eof_0[0]");
            }
            if e1 & 1 != 0 && !(e0 & 1 != 0 && s1) {
                return bad(BadKind::EopEncoding, "is_eof_1[0] without is_eof_0[0] and is_sof_1");
            }
            if s0 {
                if open {
                    if e0 & 1 == 0 {
                        return bad(BadKind::UpperStart, "a TLP starts at lane 16 but the previous TLP does not end in the beat");
                    }
                    if s1 {
                        return bad(BadKind::SopEncoding, "is_sof_1 while a TLP continues into the beat");
                    }
                    ev.starts.push(4);
                } else {
                    ev.starts.push(0);
                    if s1 {
                        ev.starts.push(4);
                    }
                }
            }
            if e0 & 1 != 0 {
                ev.ends.push((e0 >> 1) as usize);
            }
            if e1 & 1 != 0 {
                let p = (e1 >> 1) as usize;
                if p != 6 && p != 7 {
                    return bad(BadKind::EopPointer, "is_eof_1[3:1] must be 6 or 7");
                }
                ev.ends.push(p);
            }
        }
    }
    if ev.disc {
        let Some(&last) = ev.ends.last() else {
            return bad(BadKind::Discontinue, "discontinue in a beat where no TLP ends");
        };
        if ev.starts.len() > 1 || ev.starts.iter().any(|&s| s > last) {
            return bad(BadKind::Discontinue, "a TLP starts in the beat in which discontinue terminated a TLP");
        }
    }
    Ok(ev)
}

// ------------------------------------------------------------------ deframer (S2, S15)

/// A TLP the deframer has completed.
#[derive(Clone, Debug)]
pub(crate) struct Closed {
    pub dws: Vec<u32>,
    /// Byte-valid nibble per DW (all 0 on interfaces without `byte_en`).
    pub bm: Vec<u8>,
    /// The tuser of the beat the TLP started in.
    pub tuser: Vec<u64>,
    /// Ordinal of the TLP among the starts of that beat (selects the second-TLP tuser fields).
    pub slot: usize,
    pub disc: bool,
    /// Descriptor DWs at the start of the TLP (the TLP may be shorter: checkers report that).
    pub start_beat: usize,
    pub end_beat: usize,
}

#[derive(Clone, Debug)]
struct Open {
    dws: Vec<u32>,
    bm: Vec<u8>,
    tuser: Vec<u64>,
    slot: usize,
    start_beat: usize,
}

/// Turns a stream of straddled beats into TLPs.
#[derive(Clone, Debug)]
pub(crate) struct Decoder {
    pub geo: Geo,
    width: Width,
    open: Option<Open>,
    beat: usize,
    desc_mask: u32,
    /// A malformed beat dropped the open TLP; ends that belong to it are skipped until the next start.
    lost: bool,
}

impl Decoder {
    pub fn new(cfg: &AxiConfig, iface: Interface) -> Result<Self, Error> {
        Ok(Decoder { geo: geo(cfg, iface)?, width: cfg.width, open: None, beat: 0, desc_mask: 0, lost: false })
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn beats_in(&self) -> usize {
        self.beat
    }

    /// Beat index in which the still-open TLP started.
    pub fn open_start_beat(&self) -> Option<usize> {
        self.open.as_ref().map(|o| o.start_beat)
    }

    /// Bit j set: DW j of the most recently pushed beat belongs to a descriptor (first `geo.desc` DWs of a TLP).
    pub fn desc_mask(&self) -> u32 {
        self.desc_mask
    }

    pub fn reset(&mut self) {
        self.open = None;
        self.lost = false;
        self.beat = 0;
    }

    /// Consume one beat; returns the TLPs that end in it. A malformed beat resets the deframer.
    pub fn push(&mut self, b: &Beat) -> Result<Vec<Closed>, Bad> {
        let r = self.try_push(b);
        if r.is_err() {
            self.open = None;
            self.lost = true;
        }
        self.beat += 1;
        r
    }

    fn try_push(&mut self, b: &Beat) -> Result<Vec<Closed>, Bad> {
        let g = self.geo;
        self.desc_mask = 0;
        let ev = read_events(&g, self.width, &b.tuser, self.open.is_some())?;
        let be = field(g.iface, self.width, "byte_en").map(|f| get_bits(&b.tuser, f.lo, 4 * g.w));
        let mut out = Vec::new();
        let (mut si, mut ei) = (0, 0);
        for p in 0..g.w {
            if ev.starts.get(si) == Some(&p) {
                if self.open.is_some() {
                    return bad(BadKind::Order, "a TLP starts inside the previous TLP");
                }
                self.lost = false;
                self.open =
                    Some(Open { dws: Vec::new(), bm: Vec::new(), tuser: b.tuser.clone(), slot: si, start_beat: self.beat });
                si += 1;
            }
            if let Some(o) = self.open.as_mut() {
                if o.dws.len() < g.desc {
                    self.desc_mask |= 1 << p;
                }
                o.dws.push((b.tdata[p / 2] >> (32 * (p % 2))) as u32);
                o.bm.push(be.map_or(0, |v| ((v >> (4 * p)) & 0xf) as u8));
            }
            if ev.ends.get(ei) == Some(&p) {
                let Some(o) = self.open.take() else {
                    if self.lost {
                        // The TLP this end belongs to was lost with an earlier malformed beat: report it once, not per end.
                        ei += 1;
                        continue;
                    }
                    return bad(BadKind::Order, "a TLP ends where none is open");
                };
                out.push(Closed {
                    dws: o.dws,
                    bm: o.bm,
                    tuser: o.tuser,
                    slot: o.slot,
                    disc: false,
                    start_beat: o.start_beat,
                    end_beat: self.beat,
                });
                ei += 1;
            }
        }
        if ev.disc
            && let Some(l) = out.last_mut()
        {
            l.disc = true;
        }
        Ok(out)
    }
}

// ------------------------------------------------------------------ packing

/// A TLP's DW stream and per-DW byte-valid nibbles.
#[derive(Clone, Debug)]
pub(crate) struct StTlp {
    pub dws: Vec<u32>,
    pub bm: Vec<u8>,
    pub disc: bool,
}

/// Lay TLPs out as beats (markers set, everything else for the caller to fill using the returned layout).
pub(crate) fn pack(cfg: &AxiConfig, g: &Geo, tlps: &[StTlp]) -> (Vec<Beat>, Vec<BeatLay>) {
    let lens: Vec<Tlp> = tlps.iter().map(|t| Tlp { len: t.dws.len(), disc: t.disc }).collect();
    let lay = plan(g, &lens);
    let mut stream = vec![0u32; lay.len() * g.w];
    let mut masks = vec![0u8; lay.len() * g.w];
    // Reconstruct start positions from the layout: the k-th start overall is TLP k.
    let mut starts = vec![0usize; tlps.len()];
    for (bi, bl) in lay.iter().enumerate() {
        for &(pos, ti) in &bl.starts {
            starts[ti] = bi * g.w + pos;
        }
    }
    for (ti, t) in tlps.iter().enumerate() {
        stream[starts[ti]..starts[ti] + t.dws.len()].copy_from_slice(&t.dws);
        masks[starts[ti]..starts[ti] + t.dws.len()].copy_from_slice(&t.bm);
    }
    let byte_en = field(g.iface, cfg.width, "byte_en");
    let mut beats = Vec::with_capacity(lay.len());
    for (bi, bl) in lay.iter().enumerate() {
        let mut tdata = vec![0u64; cfg.width.bits() / 64];
        let mut be = 0u64;
        for j in 0..g.w {
            tdata[j / 2] |= u64::from(stream[bi * g.w + j]) << (32 * (j % 2));
            be |= u64::from(masks[bi * g.w + j]) << (4 * j);
        }
        let mut tuser = vec![0u64; crate::tuser::tuser_width(g.iface, cfg.width).div_ceil(64)];
        if let Some(f) = byte_en {
            set_bits(&mut tuser, f.lo, 4 * g.w, be);
        }
        write_markers(g, cfg.width, &mut tuser, bl);
        if cfg.parity {
            let (lo, _) = fl(g.iface, cfg.width, "parity");
            set_bits(&mut tuser, lo, cfg.width.bits() / 8, crate::beats::parity_bits(&tdata, cfg.width.bits() / 8));
        }
        beats.push(Beat { tdata, tkeep: ((1u64 << g.w) - 1) as u32, tlast: false, tuser });
    }
    (beats, lay)
}
