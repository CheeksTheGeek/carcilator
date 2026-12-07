// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pure (no I/O, no simulator) codecs for the Avalon-ST TLP interface of the Intel P-tile Avalon-ST IP for PCI Express
//! (Intel/Altera 683059 v26.1.1, `docs/ref/intel_ptile_ports.md`, `docs/ref/intel_ptile_rules.md`).
//!
//! The interface carries a TLP as `prefix` (32 bits), `hdr` (128 bits, DW0 in bits [127:96]) and `data` (256 bits = 8 DWs per
//! segment) per segment; an x16 core has two segments per cycle, an x8 core one. A TLP's data runs through the segments in
//! index order, then segment 0 of the next cycle; `sop` marks the segment where the TLP (header + first data) starts, `eop` the
//! segment of its last data DW. Conventions (shared with `pcie4-axis`): a TLP header is `[u32]` DWs, DW0 first, each DW the value of
//! its four wire bytes read big endian (Fmt/Type in the top byte of DW0); a payload is `[u32]` DWs with wire byte 0 in bits [7:0]
//! (the first byte of a data DW is the least significant byte on the data bus, guide 4.4.1).

pub mod check;
pub mod credit;

pub use pcie4_axis::tlp;

/// DWs per segment of the data bus.
pub const SEG_DWS: usize = 8;

/// Core configuration of the interface: how many segments a cycle has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 1x16: two 256-bit segments (512-bit data, 256-bit header, 64-bit prefix).
    X16,
    /// 1x8 (and the x8 core): one 256-bit segment.
    X8,
    /// An x4 core (Ports 1..3 of a 4x4 bifurcation, guide Tbl 51): one segment of 128-bit data, 128-bit header, 32-bit prefix.
    X4,
}

impl Mode {
    pub fn segs(self) -> usize {
        match self {
            Mode::X16 => 2,
            Mode::X8 | Mode::X4 => 1,
        }
    }

    /// Data DWs of one segment (256 bits = 8; the x4 core's 128-bit bus = 4).
    pub fn seg_dws(self) -> usize {
        match self {
            Mode::X16 | Mode::X8 => SEG_DWS,
            Mode::X4 => SEG_DWS / 2,
        }
    }
}

/// One segment of one cycle, as on the wires.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seg {
    pub valid: bool,
    pub sop: bool,
    pub eop: bool,
    /// DWs ignored, from the MSB end (valid with `eop`).
    pub empty: u8,
    /// Header bus: `hdr[3]` = bits [127:96] = TLP DW0, ..., `hdr[0]` = bits [31:0].
    pub hdr: [u32; 4],
    pub prfx: u32,
    /// Data bus: `data[k]` = bits [32k+31:32k].
    pub data: [u32; SEG_DWS],
    /// RX sideband (EP): BAR (3 bits), function, VF active and number; TX: `err` (nullify).
    pub bar: u8,
    pub func: u8,
    pub vf_active: bool,
    pub vf_num: u16,
    pub err: bool,
    /// RX, TLP Bypass: `rx_st_tlp_abort_o` of this segment ("indicates to the application logic to drop a TLP because of an ECRC error", Tbl 52): set on every slot of a TLP whose digest failed.
    pub abort: bool,
}

/// One cycle: one entry per segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle(pub Vec<Seg>);

impl Cycle {
    pub fn idle(mode: Mode) -> Cycle {
        Cycle(vec![Seg::default(); mode.segs()])
    }
    pub fn any_valid(&self) -> bool {
        self.0.iter().any(|s| s.valid)
    }
}

/// A TLP as the application sees it on the interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tlp {
    /// 32-bit prefix (0 = none).
    pub prfx: u32,
    /// Header DWs, 3 or 4, DW0 first.
    pub hdr: Vec<u32>,
    pub data: Vec<u32>,
    /// RX sideband of its `sop` segment.
    pub bar: u8,
    pub func: u8,
    pub vf_active: bool,
    pub vf_num: u16,
    pub err: bool,
}

/// Header DW count from the Fmt field (bit 0 of Fmt = 4 DW header).
pub fn hdr_dws(dw0: u32) -> usize {
    if tlp::fmt(dw0) & 1 != 0 { 4 } else { 3 }
}

/// Does a TLP with this DW0 carry data (Fmt bit 1)?
pub fn has_data(dw0: u32) -> bool {
    tlp::fmt(dw0) & 2 != 0 && tlp::fmt(dw0) != 4
}

/// TLP header DWs -> the 128-bit header bus (`hdr[3]` = DW0); a 3-DW header leaves bits [31:0] zero (guide: open, `I`).
pub fn hdr_to_bus(h: &[u32]) -> [u32; 4] {
    let mut b = [0u32; 4];
    for (i, &d) in h.iter().take(4).enumerate() {
        b[3 - i] = d;
    }
    b
}

/// The header bus -> TLP header DWs (length from the Fmt of DW0).
pub fn bus_to_hdr(b: &[u32; 4]) -> Vec<u32> {
    let n = hdr_dws(b[3]);
    (0..n).map(|i| b[3 - i]).collect()
}

/// Data DWs of the TLP's last slot of `w` DWs.
fn tail_dws(n: usize, w: usize) -> usize {
    if n == 0 { 0 } else { (n - 1) % w + 1 }
}

/// Slots (segments) a TLP occupies: one per 8 data DWs, at least one.
pub fn slots(t: &Tlp) -> usize {
    slots_w(t, SEG_DWS)
}

/// [`slots`] for a segment of `w` data DWs.
pub fn slots_w(t: &Tlp, w: usize) -> usize {
    t.data.len().div_ceil(w).max(1)
}

/// Lay a TLP into consecutive segment slots (the order of the bus): the segments in a [`Cycle`] sense are numbered by slot.
pub fn tlp_slots(t: &Tlp) -> Vec<Seg> {
    tlp_slots_w(t, SEG_DWS)
}

/// [`tlp_slots`] for a segment of `w` data DWs (8; the x4 core's 128-bit bus: 4).
pub fn tlp_slots_w(t: &Tlp, w: usize) -> Vec<Seg> {
    let n = slots_w(t, w);
    let mut v = Vec::with_capacity(n);
    for k in 0..n {
        let mut s = Seg { valid: true, sop: k == 0, eop: k + 1 == n, ..Default::default() };
        let chunk = &t.data[(k * w).min(t.data.len())..((k + 1) * w).min(t.data.len())];
        s.data[..chunk.len()].copy_from_slice(chunk);
        if s.eop {
            // `empty` counts the ignored DWs; a TLP without data has none valid (the field's maximum, 7 on a 256-bit segment) [I]
            s.empty = if t.data.is_empty() { (w - 1) as u8 } else { (w - tail_dws(t.data.len(), w)) as u8 };
        }
        if k == 0 {
            s.hdr = hdr_to_bus(&t.hdr);
            s.prfx = t.prfx;
            s.bar = t.bar;
            s.func = t.func;
            s.vf_active = t.vf_active;
            s.vf_num = t.vf_num;
            s.err = t.err;
        }
        v.push(s);
    }
    v
}

/// Packs TLPs into cycles of `mode.segs()` segments, slot after slot (so a TLP that ends in segment 0 is followed in segment 1
/// by the next one, rule PT-FR-04) and lets the caller throttle: `pop(max_slots)` fills at most that many slots of one cycle.
#[derive(Debug)]
pub struct Packer {
    mode: Mode,
    q: std::collections::VecDeque<Seg>,
    /// Slots of the TLP in flight must continue to be sent in index order: the next cycle starts at segment 0.
    pub tlps: u64,
}

impl Packer {
    pub fn new(mode: Mode) -> Self {
        Packer { mode, q: Default::default(), tlps: 0 }
    }
    /// A TLP with `err` set is an RX TLP the IP flags with `rx_st_tlp_abort_o` (TLP Bypass, ECRC error): the flag goes on every slot of it.
    pub fn push(&mut self, t: &Tlp) {
        self.tlps += 1;
        let mut slots = tlp_slots_w(t, self.mode.seg_dws());
        if t.err {
            for s in slots.iter_mut() {
                s.err = false;
                s.abort = true;
            }
        }
        self.q.extend(slots);
    }
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
    pub fn pending_slots(&self) -> usize {
        self.q.len()
    }
    /// Next cycle with at most `max_slots` slots filled (0 = an idle cycle).
    pub fn pop(&mut self, max_slots: usize) -> Cycle {
        let mut c = Cycle::idle(self.mode);
        for slot in c.0.iter_mut().take(max_slots.min(self.mode.segs())) {
            match self.q.pop_front() {
                Some(s) => *slot = s,
                None => break,
            }
        }
        c
    }
}

/// Decodes cycles back into TLPs (the same state machine the checker runs; errors are the checker's business, this one trusts
/// well-formed input and is used by codec round-trip tests and the shell's RX scoreboard).
#[derive(Debug, Default)]
pub struct Unpacker {
    open: Option<Tlp>,
    /// TX direction: there is no `empty` on the TX interface, the Length field says how many DWs the last data cycle holds.
    pub tx: bool,
    /// Data DWs of one segment (0 = 8).
    pub dws: usize,
}

impl Unpacker {
    /// An unpacker for the TX interface (no `empty`).
    pub fn tx() -> Unpacker {
        Unpacker { open: None, tx: true, dws: 0 }
    }

    /// An unpacker for the interface of `mode`, TX direction or RX.
    pub fn for_mode(mode: Mode, tx: bool) -> Unpacker {
        Unpacker { open: None, tx, dws: mode.seg_dws() }
    }

    pub fn push(&mut self, c: &Cycle) -> Vec<Tlp> {
        let mut out = Vec::new();
        for s in c.0.iter().filter(|s| s.valid) {
            if s.sop {
                self.open = Some(Tlp {
                    prfx: s.prfx,
                    hdr: bus_to_hdr(&s.hdr),
                    bar: s.bar,
                    func: s.func,
                    vf_active: s.vf_active,
                    vf_num: s.vf_num,
                    err: s.err,
                    ..Default::default()
                });
            }
            let Some(t) = self.open.as_mut() else { continue };
            if has_data(t.hdr[0]) {
                let w = if self.dws == 0 { SEG_DWS } else { self.dws };
                let rem = usize::from(tlp::length_dw(t.hdr[0])).saturating_sub(t.data.len());
                let n = if self.tx { rem.min(w) } else if s.eop { w - usize::from(s.empty & 7).min(w) } else { w };
                t.data.extend_from_slice(&s.data[..n]);
            }
            if s.eop {
                out.extend(self.open.take());
            }
        }
        out
    }
}
