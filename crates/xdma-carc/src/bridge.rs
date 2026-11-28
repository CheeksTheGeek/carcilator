// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AXI Bridge functional mode of the `xdma` IP ("DMA/Bridge Subsystem for PCI Express" with `functional_mode AXI_Bridge`; behaviour
//! from PG194 "AXI Bridge for PCI Express Gen3 Subsystem", which PG195 points to for bridge mode):
//!
//! * PCIe -> AXI: a memory request to a PCIe BAR n becomes an AXI4 INCR burst on the master port `m_axib_*` at
//!   `C_PCIEBAR2AXIBAR_n + offset in the BAR` ("the size of the data burst on the Master AXI interface will always equal the width of
//!   the AXI data bus"; the request's byte enables become `wstrb`).
//! * AXI -> PCIe: an AXI4 burst on the slave port `s_axib_*` inside AXI BAR n (`axibar_n ..= axibar_high_n`) becomes MemWr / MemRd
//!   TLPs at `AXIBAR2PCIEBAR_n | (address & (window - 1))`, split at MPS / MRRS / 4 KB; a burst outside every window gets SLVERR
//!   (PG194 "BAR and Address Translation"). The AXIBAR2PCIEBAR_n values are the runtime registers 0x208 + 8n (U) / 0x20C + 8n (L).
//! * The bridge registers (PG194 Table 19) are on the AXI4-Lite slave `s_axil_*`: Bridge Info 0x130, Status/Control 0x134,
//!   Interrupt Decode 0x138 (RW1C) / Mask 0x13C, Bus Location 0x140, PHY Status 0x144, AXI base address translation 0x208..0x234;
//!   `interrupt_out` is `decode & mask != 0` unless Global Disable (0x134 bit 8) is set.

use crate::cfg::BridgeCfg;
use crate::io::{Ar, Aw, AxiSIn, AxiSOut, W};
use crate::req::Requester;
use std::collections::VecDeque;

pub const INT_LINK_DOWN: u32 = 1;
pub const INT_SLV_UNSUPPORTED: u32 = 1 << 20;
pub const INT_SLV_POISON: u32 = 1 << 23;
pub const INT_SLV_CA: u32 = 1 << 24;
pub const INT_SLV_ILLEGAL_BURST: u32 = 1 << 25;
pub const INT_MST_DECERR: u32 = 1 << 26;
pub const INT_MST_SLVERR: u32 = 1 << 27;
/// Bits of the Interrupt Mask register an endpoint can write (PG194 Table 23: link down, hot reset, slave and master errors).
const MASK_WRITABLE: u32 = 0x0fb0_0009;

/// What the register file reports about the link (from the core).
#[derive(Clone, Copy, Debug, Default)]
pub struct LinkInfo {
    pub up: bool,
    pub speed: u32,
    pub width: u32,
    pub bus: u8,
}

#[derive(Clone, Debug)]
struct AwInfo {
    id: u8,
    addr: u64,
    len: usize,
    size: usize,
    burst: u8,
}

enum Wr {
    Idle,
    /// Collecting W beats: (AXI byte address, value) of every strobed byte, in order.
    Data { aw: AwInfo, got: usize, bytes: Vec<(u64, u8)> },
    /// Posted writes being handed to the requester, then the B response.
    Emit { runs: VecDeque<(u64, Vec<u8>)>, id: u8, resp: u8 },
    Resp { id: u8, resp: u8 },
}

enum Rd {
    Idle,
    Fetch { ar: AwInfo, pcie: u64, total: usize, issued: usize, reads: Vec<(u64, usize, usize)>, next: usize, data: Vec<u8>, err: bool },
    Send { beats: VecDeque<(Vec<u8>, u8, bool, u8)> },
}

pub struct Bridge {
    pub cfg: BridgeCfg,
    /// AXIBAR2PCIEBAR_n as the registers 0x208.. hold them.
    pub axibar2pcie: Vec<u64>,
    pub ctrl: u32,
    pub decode: u32,
    pub mask: u32,
    beat: usize,
    out: AxiSOut,
    wr: Wr,
    rd: Rd,
    was_up: bool,
}

/// What the PCIe -> AXI direction hands the master port for one request TLP.
pub struct MasterReq {
    pub writes: Vec<(Aw, Vec<W>)>,
    pub reads: Vec<Ar>,
    /// Per read burst: (offset of the first wanted byte in the first beat, wanted bytes).
    pub chunks: VecDeque<(usize, usize)>,
}

impl Bridge {
    pub fn new(cfg: BridgeCfg, beat: usize) -> Bridge {
        let axibar2pcie = cfg.axibars.iter().map(|a| a.to_pcie).collect();
        Bridge { cfg, axibar2pcie, ctrl: 0, decode: 0, mask: 0, beat, out: AxiSOut::default(), wr: Wr::Idle, rd: Rd::Idle, was_up: false }
    }

    /// FLR / reset: registers back to their reset values.
    pub fn reset(&mut self) {
        *self = Bridge::new(self.cfg.clone(), self.beat);
    }

    pub fn interrupt_out(&self) -> bool {
        self.ctrl & 0x100 == 0 && self.decode & self.mask != 0
    }

    pub fn note_link(&mut self, up: bool) {
        if self.was_up && !up {
            self.decode |= INT_LINK_DOWN;
        }
        self.was_up = up;
    }

    pub fn flag(&mut self, bits: u32) {
        self.decode |= bits;
    }

    // ------------------------------------------------------------------ registers (PG194 Table 19)

    pub fn reg_read(&self, off: u32, link: LinkInfo, ids: (u32, u32)) -> u32 {
        let n = ((off.wrapping_sub(0x208)) / 8) as usize;
        match off & !3 {
            // the endpoint's configuration header, read-only through the control port (PG194 "PCIe Configuration Space Header")
            0x00 => ids.0,
            0x08 => ids.1,
            0x130 => u32::from(link.speed >= 2) | u32::from(link.speed >= 3) << 3,
            0x134 => self.ctrl & 0x100,
            0x138 => self.decode,
            0x13c => self.mask,
            0x140 => u32::from(link.bus) << 8,
            0x144 => {
                let w = match link.width {
                    0 | 1 => 0,
                    2 => 1,
                    4 => 2,
                    _ => 3,
                };
                u32::from(link.speed == 2) | w << 1 | u32::from(link.up) << 11 | u32::from(link.speed >= 3) << 12 | u32::from(link.width == 16) << 13
            }
            o @ 0x208..=0x234 if n < self.axibar2pcie.len() => {
                let v = self.axibar2pcie[n];
                if o & 4 == 0 { (v >> 32) as u32 } else { v as u32 }
            }
            _ => 0,
        }
    }

    pub fn reg_write(&mut self, off: u32, v: u32) {
        let n = ((off.wrapping_sub(0x208)) / 8) as usize;
        match off & !3 {
            0x134 => self.ctrl = v & 0x100,
            0x138 => self.decode &= !v,
            0x13c => self.mask = v & MASK_WRITABLE,
            o @ 0x208..=0x234 if n < self.axibar2pcie.len() => {
                let r = &mut self.axibar2pcie[n];
                if o & 4 == 0 {
                    *r = *r & 0xffff_ffff | u64::from(v) << 32;
                } else {
                    *r = *r & !0xffff_ffff | u64::from(v);
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ PCIe -> AXI

    /// The AXI address for offset `off` of PCIe BAR `bar`.
    pub fn pcie_to_axi(&self, bar: usize, off: u64) -> u64 {
        self.cfg.pcie2axi.get(bar).copied().unwrap_or(0).wrapping_add(off)
    }

    /// The AXI bursts for one memory request TLP: `dc` DWs starting at BAR offset `off` (DW aligned), first / last byte enables.
    /// Writes carry `payload`; reads ask whole DWs.
    #[allow(clippy::too_many_arguments)]
    pub fn master_request(&self, bar: usize, off: u64, write: bool, dc: usize, fbe: u8, lbe: u8, payload: &[u32]) -> MasterReq {
        let beat = self.beat;
        let a0 = self.pcie_to_axi(bar, off);
        let n = dc * 4;
        let en = |k: usize, b: usize| -> bool {
            let be = if k == 0 { fbe } else if k + 1 == dc { lbe } else { 0xf };
            be >> b & 1 != 0
        };
        let mut req = MasterReq { writes: Vec::new(), reads: Vec::new(), chunks: VecDeque::new() };
        let mut pos = 0usize;
        while pos < n {
            let a = a0 + pos as u64;
            let ob = (a % beat as u64) as usize;
            let take = (256 * beat - ob).min(4096 - (a % 4096) as usize).min(n - pos);
            let nbeats = (ob + take).div_ceil(beat);
            let size = beat.trailing_zeros() as u8;
            if write {
                let mut beats = Vec::with_capacity(nbeats);
                for kb in 0..nbeats {
                    let mut data = vec![0u8; beat];
                    let mut strb = 0u64;
                    for (lane, d) in data.iter_mut().enumerate() {
                        let idx = (kb * beat + lane) as isize - ob as isize;
                        if idx < 0 || idx as usize >= take {
                            continue;
                        }
                        let p = pos + idx as usize;
                        *d = payload[p / 4].to_le_bytes()[p % 4];
                        if en(p / 4, p % 4) {
                            strb |= 1 << lane;
                        }
                    }
                    beats.push(W { data, strb, last: kb + 1 == nbeats });
                }
                req.writes.push((Aw { addr: a, len: (nbeats - 1) as u8, size, burst: 1, id: 0 }, beats));
            } else {
                req.reads.push(Ar { addr: a, len: (nbeats - 1) as u8, size, burst: 1, id: 0 });
                req.chunks.push_back((ob, take));
            }
            pos += take;
        }
        req
    }

    // ------------------------------------------------------------------ AXI -> PCIe

    /// AXI address -> PCIe address through the AXI BAR windows.
    pub fn axi_to_pcie(&self, addr: u64) -> Option<u64> {
        for (n, a) in self.cfg.axibars.iter().enumerate() {
            if addr >= a.base && addr <= a.high {
                let mask = a.high - a.base;
                return Some((self.axibar2pcie[n] & !mask) | (addr & mask));
            }
        }
        None
    }

    fn aw_info(id: u8, addr: u64, len: u8, size: u8, burst: u8) -> AwInfo {
        AwInfo { id, addr, len: usize::from(len) + 1, size: 1usize << size.min(7), burst }
    }

    /// One `axi_aclk` edge of the slave port: handshakes of what was driven last, then the new outputs.
    pub fn tick_slave(&mut self, i: &AxiSIn, req: &mut Requester) -> AxiSOut {
        let bus = self.beat;
        // ---- write address
        if self.out.aw_ready && i.aw_valid && matches!(self.wr, Wr::Idle) {
            let aw = Self::aw_info(i.aw_id, i.aw_addr, i.aw_len, i.aw_size, i.aw_burst);
            if aw.size > bus {
                self.decode |= INT_SLV_ILLEGAL_BURST;
            }
            self.wr = Wr::Data { aw, got: 0, bytes: Vec::new() };
        }
        // ---- write data
        if self.out.w_ready && i.w_valid
            && let Wr::Data { aw, got, bytes } = &mut self.wr {
                let a_k = if *got == 0 { aw.addr } else { (aw.addr & !(aw.size as u64 - 1)) + (*got * aw.size) as u64 };
                let lane_base = a_k & !(bus as u64 - 1);
                for j in 0..bus {
                    if i.w_strb >> j & 1 != 0 {
                        bytes.push((lane_base + j as u64, i.w_data.get(j).copied().unwrap_or(0)));
                    }
                }
                *got += 1;
                if i.w_last || *got == aw.len {
                    let (id, burst) = (aw.id, aw.burst);
                    let bytes = std::mem::take(bytes);
                    let mut resp = 0u8;
                    let mut runs: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
                    if burst != 1 {
                        self.decode |= INT_SLV_ILLEGAL_BURST;
                        resp = 2;
                    } else {
                        let mut cur: Option<(u64, u64, Vec<u8>)> = None; // (pcie start, next axi address, bytes)
                        for (a, b) in bytes {
                            match &mut cur {
                                Some((_, next, v)) if *next == a => {
                                    v.push(b);
                                    *next += 1;
                                }
                                _ => {
                                    if let Some((p, _, v)) = cur.take() {
                                        runs.push_back((p, v));
                                    }
                                    match self.axi_to_pcie(a) {
                                        Some(p) => cur = Some((p, a + 1, vec![b])),
                                        None => resp = 2,
                                    }
                                }
                            }
                        }
                        if let Some((p, _, v)) = cur.take() {
                            runs.push_back((p, v));
                        }
                        if resp != 0 {
                            runs.clear();
                        }
                    }
                    self.wr = Wr::Emit { runs, id, resp };
                }
            }
        // ---- write: hand the runs to the requester, then answer
        if let Wr::Emit { runs, id, resp } = &mut self.wr {
            while let Some((a, v)) = runs.front() {
                if !req.tx_room() {
                    break;
                }
                req.write(*a, v);
                runs.pop_front();
            }
            if runs.is_empty() {
                self.wr = Wr::Resp { id: *id, resp: *resp };
            }
        }
        if self.out.b_valid && i.b_ready {
            self.wr = Wr::Idle;
        }
        // ---- read address
        if self.out.ar_ready && i.ar_valid && matches!(self.rd, Rd::Idle) {
            let ar = Self::aw_info(i.ar_id, i.ar_addr, i.ar_len, i.ar_size, i.ar_burst);
            let total = ar.len * ar.size - (ar.addr % ar.size as u64) as usize;
            let last = ar.addr + total as u64 - 1;
            let bad_burst = ar.burst != 1 || ar.size > bus;
            let pcie = self.axi_to_pcie(ar.addr).filter(|_| !bad_burst && self.axi_to_pcie(last).is_some());
            if bad_burst {
                self.decode |= INT_SLV_ILLEGAL_BURST;
            }
            self.rd = match pcie {
                Some(pcie) => Rd::Fetch { ar, pcie, total, issued: 0, reads: Vec::new(), next: 0, data: Vec::new(), err: false },
                None => Rd::Send { beats: Self::read_beats(&ar, &[], bus, 2) },
            };
        }
        // ---- read: issue and collect the MRds
        if let Rd::Fetch { ar, pcie, total, issued, reads, next, data, err } = &mut self.rd {
            while *issued < *total && req.reads_open() < 8 {
                let (start, span, skip, take) = req.plan_read(*pcie + *issued as u64, (*total - *issued) as u64);
                reads.push((req.read(start, span), skip, take));
                *issued += take;
            }
            while *next < reads.len() {
                let (h, skip, take) = reads[*next];
                let Some(res) = req.take(h) else { break };
                if res.err {
                    *err = true;
                }
                data.extend_from_slice(&res.data[skip..skip + take]);
                *next += 1;
            }
            if *next == reads.len() && *issued == *total {
                let resp = if *err { 2 } else { 0 };
                if *err {
                    self.decode |= INT_SLV_CA;
                }
                let beats = Self::read_beats(ar, data, bus, resp);
                self.rd = Rd::Send { beats };
            }
        }
        if self.out.r_valid && i.r_ready
            && let Rd::Send { beats } = &mut self.rd {
                beats.pop_front();
                if beats.is_empty() {
                    self.rd = Rd::Idle;
                }
            }
        // ---- outputs
        let mut o = AxiSOut { aw_ready: matches!(self.wr, Wr::Idle), w_ready: matches!(self.wr, Wr::Data { .. }), ar_ready: matches!(self.rd, Rd::Idle), ..Default::default() };
        if let Wr::Resp { id, resp } = self.wr {
            o.b_valid = true;
            o.b_id = id;
            o.b_resp = resp;
        }
        if let Rd::Send { beats } = &self.rd
            && let Some((d, resp, last, id)) = beats.front() {
                o.r_valid = true;
                o.r_data = d.clone();
                o.r_resp = *resp;
                o.r_last = *last;
                o.r_id = *id;
            }
        self.out = o.clone();
        o
    }

    /// The R beats of a read burst: `data` holds the bytes from the burst's first address on (empty on an error response).
    fn read_beats(ar: &AwInfo, data: &[u8], bus: usize, resp: u8) -> VecDeque<(Vec<u8>, u8, bool, u8)> {
        let mut out = VecDeque::new();
        let base = ar.addr & !(ar.size as u64 - 1);
        for k in 0..ar.len {
            let s = if k == 0 { ar.addr } else { base + (k * ar.size) as u64 };
            let e = base + ((k + 1) * ar.size) as u64;
            let lane_base = s & !(bus as u64 - 1);
            let mut d = vec![0u8; bus];
            for a in s..e {
                let idx = (a - ar.addr) as usize;
                d[(a - lane_base) as usize] = data.get(idx).copied().unwrap_or(0);
            }
            out.push_back((d, resp, k + 1 == ar.len, ar.id));
        }
        out
    }
}
