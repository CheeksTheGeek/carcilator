// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pure (no I/O, no simulator) codecs for the Avalon-ST TLP interface of the Intel R-tile Avalon-ST IP for PCI Express (Intel/Altera
//! 683501 v26.1.1, `docs/ref/intel_rtile_ports.md`, `docs/ref/intel_rtile_rules.md`).
//!
//! Differences from the P-tile (`ptile-axis`, whose [`Tlp`] and header helpers are reused): up to four segments of 256 bits of data,
//! 128 of header and 32 of prefix; each segment has separate `hvalid`, `dvalid` and `pvalid`; the RX interface has no ready (it is
//! tied high) and is flow-controlled by credits the application grants; the credits of both directions are an init / ack / update
//! handshake ([`credit`]). A TLP's header and first 8 data DWs are in its `sop` segment; the data continues in segment order.

pub mod check;
pub mod credit;

pub use ptile_axis::{bus_to_hdr, has_data, hdr_to_bus, tlp, Tlp, SEG_DWS};

/// Segments per cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// One 256-bit segment (x8 single-width, Gen3/4).
    X8,
    /// Two segments (x16 single-width, x8 double-width).
    X16,
    /// Four segments (x16 double-width; guide Tbl 49-51).
    X16W,
    /// One 128-bit segment: the x4 ports of the 4x4 bifurcation (guide Tbl 50, single-width), four data DWs.
    X4,
    /// Two 256-bit segments of an x8 port of the 2x8 bifurcation in double-width mode (guide Tbl 50/51); a TLP may also start in segment 1 (Tbl 60).
    X8W,
    /// Two 128-bit segments of an x4 port of the 4x4 bifurcation in double-width mode.
    X4W,
}

impl Mode {
    pub fn segs(self) -> usize {
        match self {
            Mode::X8 | Mode::X4 => 1,
            Mode::X16 | Mode::X8W | Mode::X4W => 2,
            Mode::X16W => 4,
        }
    }
    /// Data DWs of one segment (8 = 256 bits; 4 = the x4 ports' 128 bits).
    pub fn seg_dws(self) -> usize {
        if matches!(self, Mode::X4 | Mode::X4W) { 4 } else { SEG_DWS }
    }
    /// May a TLP start in segment `s` on the TX interface? The guide (4.3.1.4) allows `sop` only in segments 0 and 2 of the four-segment
    /// mode; the two- and one-segment modes are not spelled out: segment 0 only `[I]`.
    pub fn tx_sop_ok(self, s: usize) -> bool {
        s == 0 || (self == Mode::X16W && s == 2) || (self.bif_wide() && s == 1)
    }
    /// The double-width bifurcated ports: the only two-segment modes where a TLP may start in segment 1, and then only as Tbl 60 allows.
    pub fn bif_wide(self) -> bool {
        matches!(self, Mode::X8W | Mode::X4W)
    }
}

/// One segment of one cycle, as on the wires.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seg {
    pub hvalid: bool,
    pub dvalid: bool,
    pub pvalid: bool,
    pub sop: bool,
    pub eop: bool,
    /// DWs ignored, from the MSB end (valid with `eop`).
    pub empty: u8,
    /// Header bus: `hdr[3]` = bits [127:96] = TLP DW0 (`[I]`: the "PCIe Header format" option is not modelled, the layout is the P-tile's).
    pub hdr: [u32; 4],
    pub prfx: u32,
    pub data: [u32; SEG_DWS],
    pub bar: u8,
    pub func: u8,
    pub vf_active: bool,
    pub vf_num: u16,
}

impl Seg {
    /// The P-tile-compatible global valid (guide 4.3.1.1): header valid ORed with data valid (and prefix valid).
    pub fn valid(&self) -> bool {
        self.hvalid || self.dvalid || self.pvalid
    }
}

/// One cycle: one entry per segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle(pub Vec<Seg>);

impl Cycle {
    pub fn idle(mode: Mode) -> Cycle {
        Cycle(vec![Seg::default(); mode.segs()])
    }
    pub fn any_valid(&self) -> bool {
        self.0.iter().any(Seg::valid)
    }
}

fn tail_dws(n: usize, dws: usize) -> usize {
    if n == 0 { 0 } else { (n - 1) % dws + 1 }
}

/// A TLP as consecutive segment slots of 256 bits: slot 0 carries header, prefix and the first 8 data DWs.
pub fn tlp_slots(t: &Tlp) -> Vec<Seg> {
    tlp_slots_n(t, SEG_DWS)
}

/// [`tlp_slots`] for segments of `dws` data DWs (8, or 4 on the x4 ports).
pub fn tlp_slots_n(t: &Tlp, dws: usize) -> Vec<Seg> {
    let n = t.data.len().div_ceil(dws).max(1);
    let mut v = Vec::with_capacity(n);
    for k in 0..n {
        let mut s = Seg { sop: k == 0, eop: k + 1 == n, dvalid: !t.data.is_empty(), ..Default::default() };
        let chunk = &t.data[(k * dws).min(t.data.len())..((k + 1) * dws).min(t.data.len())];
        s.data[..chunk.len()].copy_from_slice(chunk);
        if s.eop && !t.data.is_empty() {
            s.empty = (dws - tail_dws(t.data.len(), dws)) as u8;
        }
        if k == 0 {
            s.hvalid = true;
            s.pvalid = t.prfx != 0;
            s.hdr = hdr_to_bus(&t.hdr);
            s.prfx = t.prfx;
            s.bar = t.bar;
            s.func = t.func;
            s.vf_active = t.vf_active;
            s.vf_num = t.vf_num;
        }
        v.push(s);
    }
    v
}

/// The RX side of the IP: TLPs wait in a queue; each cycle fills segments from the cursor on (a TLP's slots follow each other in segment
/// order, wrapping to segment 0 of the next cycle; a TLP starts in the segment after the previous one ended), at most three `sop` per cycle
/// (Tbl 57). A TLP starts only if `may_start` accepts it (the application's credits).
#[derive(Debug)]
pub struct RxPacker {
    mode: Mode,
    q: std::collections::VecDeque<Tlp>,
    cur: std::collections::VecDeque<Seg>,
    cursor: usize,
}

impl RxPacker {
    pub fn new(mode: Mode) -> Self {
        RxPacker { mode, q: Default::default(), cur: Default::default(), cursor: 0 }
    }
    pub fn push(&mut self, t: Tlp) {
        self.q.push_back(t);
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty() && self.cur.is_empty()
    }
    pub fn queued(&self) -> usize {
        self.q.len() + usize::from(!self.cur.is_empty())
    }
    /// Next cycle. `may_start` is asked for the TLP at the head of the queue each time a new TLP would start (and consumes the credits when it says yes).
    pub fn pop(&mut self, may_start: &mut dyn FnMut(&Tlp) -> bool) -> Cycle {
        let n = self.mode.segs();
        let mut c = Cycle::idle(self.mode);
        let mut sops = 0;
        let mut s = self.cursor;
        while s < n {
            if self.cur.is_empty() {
                let go = sops < 3 && self.q.front().is_some_and(&mut *may_start);
                if !go {
                    break;
                }
                let t = self.q.pop_front().expect("head");
                self.cur.extend(tlp_slots_n(&t, self.mode.seg_dws()));
            }
            let slot = self.cur.pop_front().expect("slot");
            sops += usize::from(slot.sop);
            c.0[s] = slot;
            s += 1;
        }
        if s > self.cursor {
            self.cursor = s % n;
        }
        c
    }
}

/// Decodes cycles into TLPs (TX: the Length field says where the data ends; RX: `empty` does).
#[derive(Debug)]
pub struct Unpacker {
    open: Option<Tlp>,
    pub tx: bool,
    dws: usize,
}

impl Default for Unpacker {
    fn default() -> Self {
        Unpacker::rx()
    }
}

impl Unpacker {
    pub fn tx() -> Unpacker {
        Unpacker { open: None, tx: true, dws: SEG_DWS }
    }
    pub fn rx() -> Unpacker {
        Unpacker { open: None, tx: false, dws: SEG_DWS }
    }
    /// An unpacker for the segments of `mode` (x4 ports: four data DWs per segment).
    pub fn for_mode(mode: Mode, tx: bool) -> Unpacker {
        Unpacker { open: None, tx, dws: mode.seg_dws() }
    }
    pub fn push(&mut self, c: &Cycle) -> Vec<Tlp> {
        let mut out = Vec::new();
        for s in c.0.iter().filter(|s| s.valid()) {
            if s.sop {
                self.open = Some(Tlp {
                    prfx: if s.pvalid { s.prfx } else { 0 },
                    hdr: bus_to_hdr(&s.hdr),
                    bar: s.bar,
                    func: s.func,
                    vf_active: s.vf_active,
                    vf_num: s.vf_num,
                    ..Default::default()
                });
            }
            let Some(t) = self.open.as_mut() else { continue };
            if s.dvalid && has_data(t.hdr[0]) {
                let rem = usize::from(tlp::length_dw(t.hdr[0])).saturating_sub(t.data.len());
                let n = if self.tx { rem.min(self.dws) } else if s.eop { self.dws - usize::from(s.empty & 7) } else { self.dws };
                t.data.extend_from_slice(&s.data[..n]);
            }
            if s.eop {
                out.extend(self.open.take());
            }
        }
        out
    }
}
