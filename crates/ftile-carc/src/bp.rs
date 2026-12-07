// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TL Bypass (R-tile guide 683501 3.3 / Tbl 42, F-tile guide 683140 3.3 / Tbl 41): what the two tiles share. The IP does not process the TLPs it receives: it forwards them
//! (Configuration TLPs included) to the application, which is the Transaction Layer, and sends what the application sends "as-is, without any tracking for completion"
//! (R-tile 3.3.4.2). The model of an UPSTREAM port is the root complex above it: [`RcModel`] enumerates the application with Type 0 Configuration TLPs (Vendor / Device ID, class
//! code, BAR0 sizing and assignment, Command), writes and reads its BAR0, serves its DMA from a host memory of 64 KiB, takes its DMA writes and its interrupt (a memory write) and
//! gives the verdict; [`LiteCfg`] is the "Lite PCIe Configuration Space" behind the Hard IP reconfiguration interface of both tiles (PM capability, TLPBYPASS_ERR_EN / _STATUS).
//! The tile cores (`rtile_carc::up`, `ftile_carc::up`) put the interfaces around them.

use ftile_axis::Tlp;
use std::collections::VecDeque;

/// The application's Vendor ID and the base of its Device ID (Port k: + k): what the reference application (`rtl/ptile_up_ref`) answers.
pub const VENDOR_ID: u32 = 0x1172;
pub const DEVICE_ID: u32 = 0xe0b0;
/// BAR0 of Port k is assigned `BAR_BASE + (k << 20)`; the host memory the application's DMA reaches: its source, the write-back area and the interrupt address.
pub const BAR_BASE: u64 = 0x8000_0000;
const SYS: u64 = 0x1000_1000;
const WB: u64 = 0x1000_5000;
const MSI_ADDR: u64 = 0xFEE0_0000;
/// The registers of the reference application behind BAR0 + 0xF000 (rtl/ptile_up_ref): DMA source (lo, hi), length (bytes), RAM destination, write-back address (lo, hi),
/// control (1 = start), status (1 = done), interrupt address (lo, hi) and data, the checks the application made on the Lite space (errors << 16 | checks).
const R_SRC: u64 = 0xF000;
const R_LEN: u64 = 0xF008;
const R_DST: u64 = 0xF00C;
const R_WB: u64 = 0xF010;
const R_CTRL: u64 = 0xF018;
const R_STATUS: u64 = 0xF01C;
const R_IRQ: u64 = 0xF020;
const R_IRQD: u64 = 0xF028;
const R_HIPCHK: u64 = 0xF030;
/// Application RAM at BAR0 + 0 (16 KiB); the DMA destination.
const RAM_DST: u64 = 0x2000;
/// Cycles an operation of the script may take before it is an error.
const OP_TIMEOUT: u64 = 60_000;
/// Read Completion Boundary of the host (bytes) for the completions to the application's reads.
const RCB: u64 = 64;

/// One step of the root complex's script.
#[derive(Clone, Debug)]
enum Op {
    Delay(u64),
    CfgRd { reg: u16, mask: u32, val: u32, what: &'static str },
    CfgWr { reg: u16, data: u32, be: u8 },
    MemWr { addr: u64, data: Vec<u32> },
    MemRd { addr: u64, ndw: usize, expect: Vec<u32>, what: &'static str },
    Fill { addr: u64, data: Vec<u32> },
    CheckHost { addr: u64, data: Vec<u32>, what: &'static str },
    WaitMsi { data: u32 },
    HipChk,
}

/// The non-posted request the root complex waits for.
#[derive(Clone, Debug)]
struct Pend {
    tag: u8,
    ndw: usize,
    got: Vec<u32>,
    status: u32,
    /// A completion (with or without data) has come.
    cpl: bool,
}

/// The root complex above the application's TL Bypass Upstream port.
pub struct RcModel {
    port: u8,
    ops: VecDeque<Op>,
    cur: Option<Op>,
    cur_since: u64,
    pend: Option<Pend>,
    tag: u8,
    mem: Vec<u32>,
    /// TLPs for the application, one per cycle.
    pub out: VecDeque<Tlp>,
    /// Lines for the log.
    pub log: Vec<String>,
    pub checks: u32,
    pub errors: u32,
    pub cfg_rd: u32,
    pub cfg_wr: u32,
    pub pio_rd: u32,
    pub pio_wr: u32,
    pub dma_rd_dw: u32,
    pub dma_wr_dw: u32,
    pub msi: u32,
    /// Completions the application sent to the probes of the receive filter.
    pub probe_cpl: u32,
    msi_data: Option<u32>,
    pub done: Option<bool>,
}

fn dw0(fmt: u32, ty: u32, len: usize) -> u32 {
    fmt << 29 | ty << 24 | (len as u32 & 0x3ff)
}

impl RcModel {
    pub fn new(port: u8) -> RcModel {
        RcModel::new_cfg(port, false)
    }

    /// `strip`: the Strip ECRC option of the IP (the ECRC errors the probes provoke are then logged in the AER capability).
    pub fn new_cfg(port: u8, strip: bool) -> RcModel {
        let bar = (BAR_BASE + (u64::from(port) << 20)) as u32;
        let mut ops: Vec<Op> = vec![Op::Delay(400)];
        ops.push(Op::CfgRd { reg: 0x00, mask: 0xffff_ffff, val: (DEVICE_ID + u32::from(port)) << 16 | VENDOR_ID, what: "the application's Vendor ID / Device ID" });
        ops.push(Op::CfgRd { reg: 0x08, mask: 0xffff_ff00, val: 0x0580_0000, what: "the application's class code" });
        ops.push(Op::CfgWr { reg: 0x10, data: 0xffff_ffff, be: 0xf });
        ops.push(Op::CfgRd { reg: 0x10, mask: 0xffff_ffff, val: 0xffff_0000, what: "BAR0 reads back its size mask (64 KiB, 32-bit memory)" });
        ops.push(Op::CfgWr { reg: 0x10, data: bar, be: 0xf });
        ops.push(Op::CfgRd { reg: 0x10, mask: 0xffff_ffff, val: bar, what: "BAR0 assigned" });
        ops.push(Op::CfgWr { reg: 0x04, data: 0x0006, be: 0x3 });
        ops.push(Op::CfgRd { reg: 0x04, mask: 0x0006, val: 0x0006, what: "Command: memory space and bus master enabled" });
        ops.push(Op::Delay(40));
        // the capabilities the application links and the registers of the Lite space behind them (R-tile Tbl 45 / F-tile 3.3.3): written, read back, the application writes every one of them back
        // through the Hard IP reconfiguration interface; Link Disable and Retrain Link are reserved in an Upstream port
        let cap = |reg: u16, mask: u32, val: u32, what: &'static str| Op::CfgRd { reg, mask, val, what };
        ops.push(cap(0x34, 0xff, 0x40, "the Capabilities Pointer"));
        ops.push(cap(0x40, 0xffff, 0x6001, "the Power Management capability (ID 01h, next 60h)"));
        ops.push(cap(0x60, 0xffff, 0x0010, "the PCI Express capability (ID 10h)"));
        ops.push(cap(0x100, 0xffff_ffff, 0x0002_0001, "the AER extended capability header"));
        for (reg, data, be, mask, exp, what) in [
            (0x44u16, 0x0103u32, 0x3u8, 0x0103u32, 0x0103u32, "PMCSR: D3hot and PME_En written back and read through the Lite space"),
            (0x44, 0x0000, 0x3, 0x0103, 0, "PMCSR: D0 written back"),
            (0x70, 0x0033, 0x3, 0x0fff, 0x0003, "Link Control: ASPM written back, Link Disable / Retrain Link reserved in an Upstream port"),
            (0x108, 0x0004_0000, 0xf, 0xffff_ffff, 0x0004_0000, "AER Uncorrectable Error Mask written back"),
            (0x108, 0, 0xf, 0xffff_ffff, 0, "AER Uncorrectable Error Mask cleared"),
            (0x114, 0x0000_00c1, 0xf, 0xffff_ffff, 0x0000_00c1, "AER Correctable Error Mask written back"),
            (0x150, 0xa5a5_5a5a, 0xf, 0xffff_ffff, 0xa5a5_5a5a, "a register of the Secondary PCI Express / Data Link Feature / Physical Layer 16.0 GT/s store written back"),
        ] {
            ops.push(Op::CfgWr { reg, data, be });
            ops.push(Op::CfgRd { reg, mask, val: exp, what });
        }
        let b = u64::from(bar);
        let pat = |seed: u32, n: usize| (0..n).map(|k| seed + k as u32).collect::<Vec<u32>>();
        let wr = |a: u64, v: u32| Op::MemWr { addr: a, data: vec![v] };
        // BAR0 PIO: a 24-DW write and its read back
        let p = pat(0xA5A5_0000 + (u32::from(port) << 12), 24);
        ops.push(Op::MemWr { addr: b + 0x120, data: p.clone() });
        ops.push(Op::MemRd { addr: b + 0x120, ndw: 24, expect: p, what: "BAR0 read back" });
        // DMA, twice (256 and 2048 bytes): the application reads host memory, writes it back behind its source and interrupts
        for (round, len) in [256usize, 2048].into_iter().enumerate() {
            let src = pat(0xC0DE_0000 + (u32::from(port) << 12) + ((round as u32) << 10), len / 4);
            ops.push(Op::Fill { addr: SYS, data: src.clone() });
            for (off, v) in [(R_SRC, SYS as u32), (R_SRC + 4, (SYS >> 32) as u32), (R_LEN, len as u32), (R_DST, RAM_DST as u32), (R_WB, WB as u32), (R_WB + 4, (WB >> 32) as u32),
                             (R_IRQ, MSI_ADDR as u32), (R_IRQ + 4, (MSI_ADDR >> 32) as u32), (R_IRQD, 0x4000 + u32::from(port))] {
                ops.push(wr(b + off, v));
            }
            ops.push(wr(b + R_CTRL, 1));
            ops.push(Op::WaitMsi { data: 0x4000 + u32::from(port) });
            ops.push(Op::MemRd { addr: b + R_STATUS, ndw: 1, expect: vec![1], what: "DMA status: done" });
            ops.push(Op::CheckHost { addr: WB, data: src.clone(), what: "the data the application wrote back to host memory" });
            ops.push(Op::MemRd { addr: b + RAM_DST, ndw: 16, expect: src[..16].to_vec(), what: "the data in the application's RAM" });
        }
        // the errors the IP logged while the probes ran (malformed TLPs, with Strip ECRC the ECRC errors) are in the AER capability of the Lite space: the application reads them from there; the
        // First Error Pointer names the first one (Malformed TLP, bit 18); the status is write-1-to-clear and the application writes the clear back
        let want = 1u32 << 18 | u32::from(strip) << 19;
        ops.push(Op::CfgRd { reg: 0x104, mask: want, val: want, what: "AER Uncorrectable Error Status: Malformed TLP (and ECRC Error with Strip ECRC) logged by the IP" });
        ops.push(Op::CfgRd { reg: 0x118, mask: 0x1f, val: 18, what: "AER First Error Pointer: the first error was a malformed TLP" });
        ops.push(Op::CfgWr { reg: 0x104, data: want, be: 0xf });
        ops.push(Op::CfgRd { reg: 0x104, mask: 0xffff_ffff, val: 0, what: "AER Uncorrectable Error Status cleared by the write-back" });
        ops.push(Op::HipChk);
        RcModel {
            port,
            ops: ops.into(),
            cur: None,
            cur_since: 0,
            pend: None,
            tag: 0,
            mem: vec![0; 16384],
            out: VecDeque::new(),
            log: Vec::new(),
            checks: 0,
            errors: 0,
            cfg_rd: 0,
            cfg_wr: 0,
            pio_rd: 0,
            pio_wr: 0,
            dma_rd_dw: 0,
            dma_wr_dw: 0,
            msi: 0,
            probe_cpl: 0,
            msi_data: None,
            done: None,
        }
    }

    fn chk(&mut self, ok: bool, what: &str) {
        self.checks += 1;
        if !ok {
            self.errors += 1;
            self.log.push(format!("PCIE4: ***Error --- bp_up (port {}): {what}", self.port));
        }
    }

    fn next_tag(&mut self) -> u8 {
        self.tag = self.tag.wrapping_add(1);
        self.tag
    }

    fn mem_idx(addr: u64) -> usize {
        ((addr & 0xffff) >> 2) as usize
    }

    /// A TLP the application sent: completions of the root complex's requests, memory requests of its DMA, its interrupt.
    pub fn on_tlp(&mut self, t: &Tlp) {
        let h0 = t.hdr[0];
        let (fmt, ty, len) = (h0 >> 29 & 7, h0 >> 24 & 0x1f, if h0 & 0x3ff == 0 { 1024 } else { (h0 & 0x3ff) as usize });
        let four = fmt & 1 != 0;
        let addr = if four { u64::from(t.hdr[2]) << 32 | u64::from(t.hdr[3]) } else { u64::from(t.hdr[2]) };
        match ty {
            0b01010 | 0b01011 => {
                // a completion: the status is in DW1 [15:13]
                let (rtag, status) = ((t.hdr[2] >> 8 & 0xff) as u8, t.hdr[1] >> 13 & 7);
                match self.pend.as_mut() {
                    Some(p) if p.tag == rtag => {
                        p.got.extend_from_slice(&t.data);
                        p.status = status;
                        p.cpl = true;
                    }
                    // the completions of the application to the probes of the receive filter (`bpf::Probes`: tags 0xF0..) are not the script's business
                    _ if u32::from(rtag) >= crate::bpf::PROBE_TAG => self.probe_cpl += 1,
                    _ => self.chk(false, &format!("a completion with tag {rtag} nobody asked for")),
                }
            }
            0b00000 if fmt & 2 != 0 => {
                // memory write: the application's DMA write-back, its interrupt
                if addr == MSI_ADDR {
                    self.msi += 1;
                    self.msi_data = t.data.first().copied();
                } else {
                    let i = Self::mem_idx(addr);
                    for (k, d) in t.data.iter().enumerate() {
                        { let n = self.mem.len(); self.mem[(i + k) % n] = *d; }
                    }
                    self.dma_wr_dw += t.data.len() as u32;
                }
            }
            0b00000 => {
                // memory read: the DMA's source, completions split at the Read Completion Boundary
                let (rid, tag) = ((t.hdr[1] >> 16) as u16, (t.hdr[1] >> 8 & 0xff) as u8);
                let (mut rem, mut a) = (len as u64 * 4, addr);
                self.dma_rd_dw += len as u32;
                while rem > 0 {
                    let ch = (RCB - (a & (RCB - 1))).min(rem);
                    let i = Self::mem_idx(a);
                    let data: Vec<u32> = (0..ch / 4).map(|k| self.mem[(i + k as usize) % self.mem.len()]).collect();
                    let bc = if rem >= 4096 { 0 } else { rem as u32 };
                    self.out.push_back(Tlp { hdr: vec![dw0(0b010, 0b01010, data.len()), bc & 0xfff, u32::from(rid) << 16 | u32::from(tag) << 8 | (a & 0x7f) as u32], data, ..Default::default() });
                    a += ch;
                    rem -= ch;
                }
            }
            0b10000..=0b10111 => {} // messages: not interesting here
            _ => self.chk(false, &format!("an unexpected TLP of type {ty:#x} from the application")),
        }
    }

    fn cfg_tlp(&mut self, wr: bool, reg: u16, data: u32, be: u8) -> Tlp {
        let tag = self.next_tag();
        let rid = 0u32;
        let hdr = vec![dw0(if wr { 0b010 } else { 0b000 }, 0b00100, 1), rid << 16 | u32::from(tag) << 8 | u32::from(be), 1 << 24 | u32::from(reg & 0xffc)];
        self.pend = Some(Pend { tag, ndw: usize::from(!wr), got: Vec::new(), status: 0, cpl: false });
        Tlp { hdr, data: if wr { vec![data] } else { Vec::new() }, ..Default::default() }
    }

    fn mem_tlp(&mut self, wr: bool, addr: u64, ndw: usize, data: Vec<u32>) -> Tlp {
        let (fmt4, tag) = (addr >> 32 != 0, if wr { 0 } else { self.next_tag() });
        let fmt = u32::from(fmt4) | if wr { 2 } else { 0 };
        let lbe = if ndw == 1 { 0 } else { 0xf };
        let mut hdr = vec![dw0(fmt, 0, ndw), u32::from(tag) << 8 | lbe << 4 | 0xf];
        if fmt4 {
            hdr.push((addr >> 32) as u32);
        }
        hdr.push(addr as u32 & !3);
        if !wr {
            self.pend = Some(Pend { tag, ndw, got: Vec::new(), status: 0, cpl: false });
        }
        Tlp { hdr, data, ..Default::default() }
    }

    /// One cycle of the script.
    pub fn step(&mut self, now: u64, link_up: bool) {
        if self.done.is_some() || !link_up {
            return;
        }
        if self.cur.is_none() {
            let Some(op) = self.ops.pop_front() else {
                self.done = Some(self.errors == 0);
                return;
            };
            self.cur_since = now;
            let port = u64::from(self.port);
            match &op {
                Op::CfgRd { reg, .. } => {
                    self.cfg_rd += 1;
                    let t = self.cfg_tlp(false, *reg, 0, 0xf);
                    self.out.push_back(t);
                }
                Op::CfgWr { reg, data, be } => {
                    self.cfg_wr += 1;
                    let t = self.cfg_tlp(true, *reg, *data, *be);
                    self.out.push_back(t);
                }
                Op::MemWr { addr, data } => {
                    self.pio_wr += 1;
                    let t = self.mem_tlp(true, *addr, data.len(), data.clone());
                    self.out.push_back(t);
                }
                Op::MemRd { addr, ndw, .. } => {
                    self.pio_rd += 1;
                    let t = self.mem_tlp(false, *addr, *ndw, Vec::new());
                    self.out.push_back(t);
                }
                Op::Fill { addr, data } => {
                    let i = Self::mem_idx(*addr);
                    for (k, d) in data.iter().enumerate() {
                        { let n = self.mem.len(); self.mem[(i + k) % n] = *d; }
                    }
                }
                Op::HipChk => {
                    let t = self.mem_tlp(false, BAR_BASE + (port << 20) + R_HIPCHK, 1, Vec::new());
                    self.out.push_back(t);
                }
                Op::Delay(_) | Op::CheckHost { .. } | Op::WaitMsi { .. } => {}
            }
            self.cur = Some(op);
        }
        let op = self.cur.clone().expect("op");
        let finished = match &op {
            Op::Delay(n) => now - self.cur_since >= *n,
            Op::MemWr { .. } | Op::Fill { .. } => true,
            Op::CheckHost { addr, data, what } => {
                let i = Self::mem_idx(*addr);
                let ok = data.iter().enumerate().all(|(k, d)| self.mem[(i + k) % self.mem.len()] == *d);
                self.chk(ok, what);
                true
            }
            Op::WaitMsi { data } => {
                if self.msi_data == Some(*data) {
                    self.msi_data = None;
                    true
                } else {
                    false
                }
            }
            Op::CfgWr { .. } | Op::CfgRd { .. } | Op::MemRd { .. } | Op::HipChk => self.pend.as_ref().is_some_and(|p| p.cpl && (p.got.len() >= p.ndw || p.status != 0)),
        };
        if finished {
            match &op {
                Op::CfgRd { mask, val, what, .. } => {
                    let p = self.pend.take().expect("pend");
                    let v = p.got.first().copied().unwrap_or(0);
                    self.chk(p.status == 0 && v & mask == *val, &format!("{what} (read {v:#010x}, want {val:#010x} under {mask:#010x}, status {})", p.status));
                }
                Op::MemRd { expect, what, .. } => {
                    let p = self.pend.take().expect("pend");
                    self.chk(p.status == 0 && p.got == *expect, &format!("{what} (got {:08x?}, want {:08x?})", &p.got[..p.got.len().min(4)], &expect[..expect.len().min(4)]));
                }
                Op::HipChk => {
                    let p = self.pend.take().expect("pend");
                    let v = p.got.first().copied().unwrap_or(0);
                    self.chk(v >> 16 == 0 && v & 0xffff >= 8, &format!("the application's checks of the Lite configuration space through hip_reconfig: errors {} checks {}", v >> 16, v & 0xffff));
                }
                Op::CfgWr { .. } => {
                    let p = self.pend.take().expect("pend");
                    self.chk(p.status == 0, "the application completed the configuration write with Successful Completion");
                }
                _ => {}
            }
            self.cur = None;
        } else if now - self.cur_since > OP_TIMEOUT {
            self.chk(false, &format!("timeout in {:?}", op).chars().take(160).collect::<String>());
            self.pend = None;
            self.cur = None;
            self.ops.clear();
        }
    }

}


// the Lite PCIe configuration space moved to `crate::lite` (it grew the PCI Express and AER capabilities); the names stay where the shells import them from
pub use crate::lite::*;
