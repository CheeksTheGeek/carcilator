// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI4 slave front end of the MIG shell: AXI4 bursts (FIXED / INCR / WRAP, any size up to the 512-bit data width) become
//! native commands of the controller, one 64-byte word per AXI beat (a narrow beat writes its bytes with the byte mask and
//! reads the whole word, the master finds the beat in its lanes). Read data returns in order (a single internal tag stream,
//! so reads with different IDs are not reordered, which AXI permits); the write response follows the last accepted beat.

use crate::app::{AppIn, AppOut, CMD_READ, CMD_WR_BYTES, CMD_WRITE, WORD};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub struct AxiIn {
    pub awvalid: bool,
    pub awid: u32,
    pub awaddr: u64,
    pub awlen: u8,
    pub awsize: u8,
    pub awburst: u8,
    pub wvalid: bool,
    pub wdata: [u8; WORD],
    /// Unknown (X/Z) bits of `wdata`: carried to the DRAM pins as unknowns (never read as 0).
    pub wdata_x: [u8; WORD],
    pub wstrb: u64,
    pub wlast: bool,
    pub bready: bool,
    pub arvalid: bool,
    pub arid: u32,
    pub araddr: u64,
    pub arlen: u8,
    pub arsize: u8,
    pub arburst: u8,
    pub rready: bool,
    /// An unknown (X/Z) bit on a sampled AXI control input of this cycle (a valid / ready, or the address-channel fields, wstrb
    /// or wlast of a channel whose valid is set; set by the simulator glue, D4). Reported as `MIG-X-2`; the affected channel
    /// is then treated as idle (never read as 0).
    pub x_ctrl: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct AxiOut {
    pub awready: bool,
    pub wready: bool,
    pub bvalid: bool,
    pub bid: u32,
    pub bresp: u8,
    pub arready: bool,
    pub rvalid: bool,
    pub rid: u32,
    pub rdata: [u8; WORD],
    pub rdata_x: [u8; WORD],
    pub rresp: u8,
    pub rlast: bool,
}

#[derive(Clone, Debug)]
struct Burst {
    id: u32,
    addrs: Vec<u64>,
    done: usize,
}

impl Default for AxiIn {
    fn default() -> AxiIn {
        AxiIn {
            awvalid: false,
            awid: 0,
            awaddr: 0,
            awlen: 0,
            awsize: 0,
            awburst: 0,
            wvalid: false,
            wdata: [0; WORD],
            wdata_x: [0; WORD],
            wstrb: 0,
            wlast: false,
            bready: false,
            arvalid: false,
            arid: 0,
            araddr: 0,
            arlen: 0,
            arsize: 0,
            arburst: 0,
            rready: false,
            x_ctrl: false,
        }
    }
}

impl Default for AxiOut {
    fn default() -> AxiOut {
        AxiOut {
            awready: false,
            wready: false,
            bvalid: false,
            bid: 0,
            bresp: 0,
            arready: false,
            rvalid: false,
            rid: 0,
            rdata: [0; WORD],
            rdata_x: [0; WORD],
            rresp: 0,
            rlast: false,
        }
    }
}

/// Beat byte addresses of an AXI burst.
pub fn beat_addrs(addr: u64, len: u8, size: u8, burst: u8) -> Vec<u64> {
    let n = len as u64 + 1;
    let sz = 1u64 << size.min(6);
    let mut v = Vec::new();
    match burst {
        0 => v.resize(n as usize, addr),
        2 => {
            let total = sz * n;
            let lo = (addr / total) * total;
            let mut a = addr;
            for _ in 0..n {
                v.push(a);
                a += sz;
                if a >= lo + total {
                    a = lo;
                }
            }
        }
        _ => {
            let mut a = addr;
            v.push(a);
            a = (a / sz) * sz;
            for _ in 1..n {
                a += sz;
                v.push(a);
            }
        }
    }
    v
}

/// A read beat waiting for the master: (data, unknown bits, id, last, rresp).
type RBeat = ([u8; WORD], [u8; WORD], u32, bool, u8);

#[derive(Debug, Default)]
pub struct AxiAdapter {
    /// x72 channel: a write with partial strobes is issued as `wr_bytes` (read-modify-write).
    ecc: bool,
    cmd_bytes: bool,
    aw: VecDeque<Burst>,
    w: VecDeque<([u8; WORD], [u8; WORD], u64, bool)>,
    ar: VecDeque<Burst>,
    b: VecDeque<u32>,
    r_tags: VecDeque<(u32, bool)>,
    r_out: VecDeque<RBeat>,
    // the native command / data being presented
    cmd: Option<(bool, u64)>,
    data: Option<([u8; WORD], [u8; WORD], u64)>,
    cmd_last: bool,
    cmd_last_id: u32,
    last: AppIn,
    last_out: AxiOut,
    outstanding_reads: usize,
    pub stats: (u64, u64),
    /// `app_correct_en` of the commands (ECC decode enabled; the MIG always decodes).
    pub correct_en: bool,
    /// Answer a read beat whose word had an uncorrectable error with SLVERR (PG353 Chapter 5, ECC: "SLVERR response is seen on the read response bus").
    pub ue_slverr: bool,
}

impl AxiAdapter {
    pub fn new(ecc: bool) -> AxiAdapter {
        AxiAdapter {
            ecc,
            correct_en: true,
            ..AxiAdapter::default()
        }
    }

    /// One `ui_clk`: `axi` as driven by the master (against the outputs of the previous cycle), `nat` the controller's outputs
    /// visible before this edge. Returns the AXI outputs and the native inputs for the next cycle.
    pub fn step(&mut self, axi: &AxiIn, nat: &AppOut) -> (AxiOut, AppIn) {
        // channel handshakes of the previous cycle
        if axi.awvalid && self.last_out.awready {
            self.aw.push_back(Burst {
                id: axi.awid,
                addrs: beat_addrs(axi.awaddr, axi.awlen, axi.awsize, axi.awburst),
                done: 0,
            });
        }
        if axi.wvalid && self.last_out.wready {
            self.w.push_back((axi.wdata, axi.wdata_x, axi.wstrb, axi.wlast));
        }
        if axi.arvalid && self.last_out.arready {
            self.ar.push_back(Burst {
                id: axi.arid,
                addrs: beat_addrs(axi.araddr, axi.arlen, axi.arsize, axi.arburst),
                done: 0,
            });
        }
        if self.last_out.bvalid && axi.bready {
            self.b.pop_front();
        }
        if self.last_out.rvalid && axi.rready {
            self.r_out.pop_front();
        }
        // native handshakes of the previous cycle
        let cmd_acc = self.last.en && nat.rdy;
        let data_acc = self.last.wdf_wren && nat.wdf_rdy;
        if cmd_acc {
            if let Some((write, _)) = self.cmd.take()
                && write
                && self.cmd_last
            {
                self.b.push_back(self.cmd_last_id);
            }
            self.stats.0 += 1;
        }
        if data_acc {
            self.data = None;
        }
        if nat.rd_valid {
            if let Some((id, last)) = self.r_tags.pop_front() {
                let resp = if self.ue_slverr && nat.ecc_multiple != 0 { 2 } else { 0 };
                self.r_out.push_back((nat.rd_data, nat.rd_x, id, last, resp));
            }
            self.outstanding_reads -= 1;
        }

        // choose the next native command
        if self.cmd.is_none() && nat.calib_complete {
            // writes first when a data beat is waiting, else reads
            if self.data.is_none()
                && !self.w.is_empty()
                && let Some(b) = self.aw.front_mut()
            {
                let (d, dx, strb, _) = self.w.pop_front().unwrap();
                let a = b.addrs[b.done];
                self.cmd = Some((true, (a >> 3) & !7));
                self.data = Some((d, dx, !strb));
                self.cmd_bytes = self.ecc && strb != u64::MAX;
                b.done += 1;
                self.cmd_last = b.done == b.addrs.len();
                if self.cmd_last {
                    // the response goes out when the last beat's command is accepted
                    self.cmd_last_id = self.aw.pop_front().unwrap().id;
                }
            } else if self.outstanding_reads < 12
                && let Some(b) = self.ar.front_mut()
            {
                let a = b.addrs[b.done];
                self.cmd = Some((false, (a >> 3) & !7));
                self.r_tags.push_back((b.id, b.done + 1 == b.addrs.len()));
                self.outstanding_reads += 1;
                b.done += 1;
                if b.done == b.addrs.len() {
                    self.ar.pop_front();
                }
            }
        }
        let mut app = AppIn { correct_en: self.correct_en, ..AppIn::default() };
        if let Some((write, a)) = self.cmd {
            app.en = true;
            app.cmd = if !write {
                CMD_READ
            } else if self.cmd_bytes {
                CMD_WR_BYTES
            } else {
                CMD_WRITE
            };
            app.addr = a;
        }
        if let Some((d, dx, m)) = self.data {
            app.wdf_wren = true;
            app.wdf_end = true;
            app.wdf_data = d;
            app.wdf_x = dx;
            app.wdf_mask = m;
        }
        app.x_axi = axi.x_ctrl;
        self.last = app;

        let mut out = AxiOut {
            awready: self.aw.len() < 2,
            wready: self.w.len() < 4,
            arready: self.ar.len() < 2,
            ..AxiOut::default()
        };
        if let Some(&id) = self.b.front() {
            out.bvalid = true;
            out.bid = id;
        }
        if let Some(&(d, dx, id, last, resp)) = self.r_out.front() {
            out.rvalid = true;
            out.rdata = d;
            out.rdata_x = dx;
            out.rid = id;
            out.rlast = last;
            out.rresp = resp;
        }
        self.last_out = out;
        (out, app)
    }
}
