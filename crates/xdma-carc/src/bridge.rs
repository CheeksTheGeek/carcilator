// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AXI Bridge functional mode of the `xdma` IP and the AXI Bridge for PCI Express Gen3 (`axi_pcie3`): behaviour from PG194 v3.0, whose
//! rules (`A3-*`, docs/ref/axipcie3/rules.md) live in the pure crate `axipcie3` and are called from here:
//!
//! * PCIe -> AXI: a memory request to a PCIe BAR n becomes AXI4 INCR bursts on the master port at `C_PCIEBAR2AXIBAR_n + offset`
//!   (`axipcie3::master::plan`: Table 54, "the size of the data burst ... will always equal the width of the AXI data bus", 1 DW = one beat of size 2).
//! * AXI -> PCIe: an AXI4 burst on the slave port inside AXI BAR n becomes MemWr / MemRd TLPs at the translation value plus the offset,
//!   split at MPS / MRRS / 4 KB; abnormal conditions answer as Table 55 (`axipcie3::resp`), a link going down as "Link Down Behavior".
//! * The bridge registers (Tables 13-36) are `axipcie3::regs::Regs` on the AXI4-Lite control port; `interrupt_out` is `decode & mask != 0`
//!   unless Global Disable is set.

use crate::cfg::BridgeCfg;
use crate::io::{Ar, Aw, AxiSIn, AxiSOut, W};
use crate::req::Requester;
use axipcie3::master;
use axipcie3::order;
use axipcie3::regs::{Cause, Regs};
use axipcie3::resp::{self, CplStatus, SlvCpl};
use axipcie3::xlate::{self, AxiBar};
use std::collections::VecDeque;

pub use axipcie3::regs::LinkInfo;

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
    Fetch { ar: AwInfo, pcie: u64, total: usize, issued: usize, reads: Vec<(u64, usize, usize)>, next: usize, data: Vec<u8>, outcome: Option<(u8, Option<Cause>)> },
    /// Completion data (or an error response) ready, held until earlier PCIe writes to AXI have their bresp (A3-ORD-3).
    Hold { beats: VecDeque<(Vec<u8>, u8, bool, u8)> },
    Send { beats: VecDeque<(Vec<u8>, u8, bool, u8)> },
}

pub struct Bridge {
    pub cfg: BridgeCfg,
    pub regs: Regs,
    beat: usize,
    out: AxiSOut,
    wr: Wr,
    rd: Rd,
    /// The link was seen down (reset by the next link up).
    down: bool,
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
        let regs = Regs::new(true, true, cfg.axibars.iter().map(|a| a.to_pcie).collect());
        Bridge { cfg, regs, beat, out: AxiSOut::default(), wr: Wr::Idle, rd: Rd::Idle, down: false }
    }

    /// FLR / reset: registers back to their reset values.
    pub fn reset(&mut self) {
        *self = Bridge::new(self.cfg.clone(), self.beat);
    }

    pub fn interrupt_out(&self) -> bool {
        self.regs.interrupt_out()
    }

    pub fn note_link(&mut self, up: bool) {
        self.regs.note_link(up);
    }

    pub fn raise(&mut self, c: Cause) {
        self.regs.raise(c);
    }

    // ------------------------------------------------------------------ registers (PG194 Tables 13-36)

    pub fn reg_read(&self, off: u32, link: LinkInfo, ids: (u32, u32)) -> u32 {
        self.regs.read(off, link, &|o| match o {
            0x00 => ids.0,
            0x08 => ids.1,
            _ => 0,
        })
    }

    pub fn reg_write(&mut self, off: u32, v: u32) {
        self.regs.write(off, v);
    }

    // ------------------------------------------------------------------ PCIe -> AXI

    /// The AXI address for offset `off` of PCIe BAR `bar`.
    pub fn pcie_to_axi(&self, bar: usize, off: u64) -> u64 {
        xlate::pcie_to_axi(&self.cfg.pcie2axi, bar, off)
    }

    /// The AXI bursts for one memory request TLP: `dc` DWs starting at BAR offset `off` (DW aligned), first / last byte enables.
    /// Writes carry `payload`; reads ask whole DWs.
    #[allow(clippy::too_many_arguments)]
    pub fn master_request(&self, bar: usize, off: u64, write: bool, dc: usize, fbe: u8, lbe: u8, payload: &[u32]) -> MasterReq {
        let mut req = MasterReq { writes: Vec::new(), reads: Vec::new(), chunks: VecDeque::new() };
        for b in master::plan(self.pcie_to_axi(bar, off), write, dc, fbe, lbe, payload, self.beat) {
            let n = b.beats.len();
            if write {
                let beats = b.beats.into_iter().enumerate().map(|(k, (data, strb))| W { data, strb, last: k + 1 == n }).collect();
                req.writes.push((Aw { addr: b.addr, len: b.len, size: b.size, burst: b.burst, id: 0 }, beats));
            } else {
                req.reads.push(Ar { addr: b.addr, len: b.len, size: b.size, burst: b.burst, id: 0 });
                req.chunks.push_back(b.want);
            }
        }
        req
    }

    // ------------------------------------------------------------------ AXI -> PCIe

    fn bars(&self) -> Vec<AxiBar> {
        self.cfg.axibars.iter().map(|a| AxiBar { base: a.base, high: a.high, to_pcie: a.to_pcie }).collect()
    }

    /// AXI address -> PCIe address through the AXI BAR windows and the translation registers.
    pub fn axi_to_pcie(&self, addr: u64) -> Option<u64> {
        xlate::axi_to_pcie(&self.bars(), &self.regs.xlat, addr)
    }

    fn aw_info(id: u8, addr: u64, len: u8, size: u8, burst: u8) -> AwInfo {
        AwInfo { id, addr, len: usize::from(len) + 1, size: 1usize << size.min(7), burst }
    }

    /// The link went down: transactions in flight are answered with SLVERR and their data discarded (A3-LD-1, A3-LD-2).
    fn link_went_down(&mut self) {
        self.wr = match std::mem::replace(&mut self.wr, Wr::Idle) {
            Wr::Data { aw, .. } => Wr::Resp { id: aw.id, resp: resp::link_down(true) },
            Wr::Emit { runs, id, resp: r } => {
                // MemWr TLPs not yet handed on are discarded (A3-LD-3): unless the faulty model keeps them
                let keep = if resp::link_down_keeps_memwr() { runs } else { VecDeque::new() };
                if keep.is_empty() { Wr::Resp { id, resp: resp::link_down(true).max(r) } } else { Wr::Emit { runs: keep, id, resp: r } }
            }
            other => other,
        };
        self.rd = match std::mem::replace(&mut self.rd, Rd::Idle) {
            Rd::Fetch { ar, .. } => Rd::Send { beats: Self::read_beats(&ar, &[], self.beat, resp::link_down(false)) },
            other => other,
        };
    }

    /// One `axi_aclk` edge of the slave port: handshakes of what was driven last, then the new outputs. `unacked` = AXI writes of the
    /// PCIe -> AXI direction whose bresp has not come back (A3-ORD-3).
    pub fn tick_slave(&mut self, i: &AxiSIn, req: &mut Requester, link_up: bool, unacked: usize) -> AxiSOut {
        let bus = self.beat;
        if link_up {
            self.down = false;
        } else if !self.down {
            self.down = true;
            self.link_went_down();
        }
        let live = link_up && !self.down;
        // ---- write address
        if self.out.aw_ready && i.aw_valid && matches!(self.wr, Wr::Idle) {
            let aw = Self::aw_info(i.aw_id, i.aw_addr, i.aw_len, i.aw_size, i.aw_burst);
            if aw.size > bus {
                self.regs.raise(Cause::SlvIb);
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
                    let (mut resp_code, cause) = resp::slave_burst(burst);
                    let mut runs: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
                    if let Some(c) = cause {
                        self.regs.raise(c);
                    }
                    if burst == 1 {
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
                                        None => resp_code = resp::SLVERR,
                                    }
                                }
                            }
                        }
                        if let Some((p, _, v)) = cur.take() {
                            runs.push_back((p, v));
                        }
                        if resp_code != 0 {
                            runs.clear();
                        }
                    }
                    self.wr = Wr::Emit { runs, id, resp: resp_code };
                }
            }
        // ---- write: hand the runs to the requester, then answer once the MemWr TLPs are queued ahead of any later TX (A3-ORD-1)
        if let Wr::Emit { runs, id, resp } = &mut self.wr {
            while let Some((a, v)) = runs.front() {
                if !req.tx_room() || !live {
                    break;
                }
                req.write(*a, v);
                runs.pop_front();
            }
            if runs.is_empty() && order::may_issue_bresp(true) {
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
            let (burst_resp, cause) = resp::slave_burst(ar.burst);
            let bad_burst = burst_resp != 0 || ar.size > bus;
            let pcie = self.axi_to_pcie(ar.addr).filter(|_| !bad_burst && self.axi_to_pcie(last).is_some());
            if bad_burst {
                self.regs.raise(cause.unwrap_or(Cause::SlvIb));
            }
            self.rd = match pcie {
                Some(pcie) => Rd::Fetch { ar, pcie, total, issued: 0, reads: Vec::new(), next: 0, data: Vec::new(), outcome: None },
                None => Rd::Send { beats: Self::read_beats(&ar, &[], bus, resp::SLVERR) },
            };
        }
        // ---- read: issue and collect the MRds
        let gen3 = self.cfg.gen3;
        let mut unexpected_hold = None;
        if let Rd::Fetch { ar, pcie, total, issued, reads, next, data, outcome } = &mut self.rd {
            while live && *issued < *total && req.reads_open() < resp::max_outstanding_reads() {
                let (start, span, skip, take) = req.plan_read(*pcie + *issued as u64, (*total - *issued) as u64);
                reads.push((req.read(start, span), skip, take));
                *issued += take;
            }
            while *next < reads.len() {
                let (h, skip, take) = reads[*next];
                let Some(res) = req.take(h) else { break };
                if res.err && outcome.is_none() {
                    let c = if res.timeout {
                        SlvCpl::Timeout
                    } else if res.status == 0 && !res.poisoned {
                        // an error code without a status (byte count, address, requester mismatch): treated as a completer abort
                        SlvCpl::Cpl { status: CplStatus::Ca, poisoned: false }
                    } else {
                        SlvCpl::Cpl { status: CplStatus::from_code(res.status), poisoned: res.poisoned }
                    };
                    let o = resp::slave_read(c);
                    // PG194 Table 55: a completion timeout is SLVERR on the Gen3 core, OKAY with zero data on the DMA/Bridge Subsystem
                    let r = if res.timeout && !gen3 { resp::OKAY } else { o.resp.unwrap_or(resp::SLVERR) };
                    *outcome = Some((r, o.cause));
                } else if !res.err {
                    data.extend_from_slice(&res.data[skip..skip + take]);
                }
                *next += 1;
            }
            if *next == reads.len() && *issued == *total {
                let (r, cause) = outcome.unwrap_or((resp::OKAY, None));
                let beats = Self::read_beats(ar, if r == resp::OKAY { data } else { &[] }, bus, r);
                unexpected_hold = Some((beats, cause));
            }
        }
        if let Some((beats, cause)) = unexpected_hold {
            if let Some(c) = cause {
                self.regs.raise(c);
            }
            self.rd = Rd::Hold { beats };
        }
        if let Rd::Hold { beats } = &mut self.rd
            && order::may_present_completion(unacked) {
                self.rd = Rd::Send { beats: std::mem::take(beats) };
            }
        if self.out.r_valid && i.r_ready
            && let Rd::Send { beats } = &mut self.rd {
                beats.pop_front();
                if beats.is_empty() {
                    self.rd = Rd::Idle;
                }
            }
        // completions that matched no outstanding request: SUC, discarded (A3-SLV-3)
        while req.unexpected > 0 {
            req.unexpected -= 1;
            let o = resp::slave_read(SlvCpl::Unexpected);
            if let Some(c) = o.cause {
                self.regs.raise(c);
            }
        }
        // ---- outputs
        let mut o = AxiSOut { aw_ready: live && matches!(self.wr, Wr::Idle), w_ready: matches!(self.wr, Wr::Data { .. }), ar_ready: live && matches!(self.rd, Rd::Idle), ..Default::default() };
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
