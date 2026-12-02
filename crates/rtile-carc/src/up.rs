// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The R-tile shell in TL BYPASS UPSTREAM mode (guide 683501 3.3, Tbl 42 "UP"): the user's logic is the Transaction Layer of an upstream port (a Function or a Switch
//! upstream port); the model is the link partner above it, a root complex. "When the TL Bypass feature is enabled, the R-Tile Avalon-ST IP does not process received TLPs
//! internally but outputs them to the user application (this includes the processing of Configuration TLPs, which are forwarded to the application logic)" (3.3.1) and "All
//! TLPs transmitted by the application through the TX streaming interface are sent out as-is, without any tracking for completion" (3.3.4.2): the TLPs of the two sides go
//! straight to each other here (there is no inner endpoint engine: the engine would answer the Configuration TLPs itself).
//!
//! * [`RcModel`] is the root complex: it enumerates the application with Type 0 Configuration TLPs (Vendor / Device ID, class code, BAR0 sizing and assignment, Command),
//!   writes and reads the application's BAR0 (PIO), serves its DMA reads from a host memory of 64 KiB, takes its DMA writes and its message-signalled interrupt (a memory
//!   write), and gives the verdict;
//! * the interfaces around it are those of every R-tile shell: segments, the RX / TX credit handshakes, `hip_reconfig` (here the Lite PCIe Configuration Space,
//!   [`crate::lite`]);
//! * the Avalon-ST checker runs with `bp` (no TLP semantics: the IP checks none; the credit and framing rules and RT-BP-01 apply).

use crate::core::{RtileCfg, RtileIn, RtileOut, PAR_STATUS_ADDR, RC_LATENCY, RC_WAIT};
use crate::lite::LiteCfg;
use crate::rp::{partner_credits, CREDIT_RTT};
use rtile_axis::check::{CfgSnap, CheckCfg, Checker, Sample};
use rtile_axis::credit::{cost, RxGrant, TxGen};
use rtile_axis::{Cycle, RxPacker, Tlp, Unpacker};
use std::collections::VecDeque;

/// `coreclkout_hip` cycles from the release of PERST# to the link being up `[I]` (training is not modelled).
const LINK_UP_CYCLES: u64 = 200;
/// The application's Vendor ID and the base of its Device ID (Port k: + k): what the reference application (`rtl/ptile_up_ref`) answers.
pub const VENDOR_ID: u32 = 0x1172;
pub const DEVICE_ID: u32 = 0xe0b0;
/// BAR0 of Port k is assigned `BAR_BASE + (k << 20)`; the host memory the application's DMA reaches: its source, the write-back area and the interrupt address.
const BAR_BASE: u64 = 0x8000_0000;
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
    msi_data: Option<u32>,
    pub done: Option<bool>,
}

fn dw0(fmt: u32, ty: u32, len: usize) -> u32 {
    fmt << 29 | ty << 24 | (len as u32 & 0x3ff)
}

impl RcModel {
    pub fn new(port: u8) -> RcModel {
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

pub struct RtileUpCore {
    pub cfg: RtileCfg,
    check: Option<Checker>,
    tx_unpack: Unpacker,
    packer: RxPacker,
    grant: RxGrant,
    txgen: TxGen,
    tx_lim: [u32; 6],
    tx_back: VecDeque<(u64, usize, u32, u32)>,
    rc: RcModel,
    lite: LiteCfg,
    last: RtileOut,
    release: Option<u64>,
    cyc: u64,
    rc_state: Option<(u32, u8)>,
    rc_wait_left: u32,
    pub violations: usize,
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    cfg_forwarded: u64,
    finished: bool,
}

impl RtileUpCore {
    pub fn new(cfg: RtileCfg) -> RtileUpCore {
        let mut ck = CheckCfg::new(cfg.mode);
        ck.funcs = 1;
        ck.credit_slack = [0, 0];
        ck.lanes = cfg.core.link_width as u8;
        ck.rp = true;
        ck.bp = true;
        let tx_lim = partner_credits(cfg.port, cfg.small_credits);
        RtileUpCore {
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: Unpacker::for_mode(cfg.mode, true),
            packer: RxPacker::new(cfg.mode),
            grant: RxGrant::default(),
            txgen: TxGen::default(),
            tx_lim,
            tx_back: VecDeque::new(),
            rc: RcModel::new(cfg.port),
            lite: LiteCfg::default(),
            last: RtileOut::idle(cfg.mode),
            release: None,
            cyc: 0,
            rc_state: None,
            rc_wait_left: 0,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            cfg_forwarded: 0,
            finished: false,
            cfg,
        }
    }

    fn violation(&mut self, v: &rtile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("RTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("RTILE-CHK {}", v.rule))
    }

    pub fn tick(&mut self, i: &RtileIn) -> RtileOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        let mode = self.cfg.mode;
        let lanes = self.cfg.core.link_width as u8;
        if let Some(ck) = self.check.as_mut() {
            let l = &self.last;
            let s = Sample {
                rx: l.rx.clone(),
                rx_ready: i.rx_ready,
                tx: i.tx.clone(),
                tx_ready: l.tx_ready,
                x_tx_ctl: i.x_tx_ctl && l.link_up,
                rx_init: i.rx_init,
                rx_update: i.rx_update,
                rx_cnt: i.rx_cnt,
                rx_ack: l.rx_ack,
                tx_init: l.tx_init,
                tx_update: l.tx_update,
                tx_cnt: l.tx_cnt,
                tx_ack: i.tx_ack,
                link_up: l.link_up,
                reset_n: l.reset_status_n,
                rc_read: i.rc_read,
                rc_write: i.rc_write,
                rc_wait: l.rc_wait,
                rc_valid: l.rc_valid,
                tx_par_bad: i.tx_par_bad && l.link_up,
                par_st: i.par_status,
                cfg: CfgSnap { mps: 256, mrrs: 512, neg_width: lanes, ..Default::default() },
                ..Sample::idle(mode)
            };
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        // ---- TLPs the application completed this edge go as they are to the root complex
        let sent: Vec<Tlp> = match self.check.as_ref() {
            Some(ck) => ck.tx_done.clone(),
            None => self.tx_unpack.push(&i.tx),
        };
        for tl in sent {
            self.tx_tlps += 1;
            if let Some((c, h, d)) = cost(tl.hdr[0], tl.data.len()) {
                self.tx_back.push_back((self.cyc + CREDIT_RTT, c, h, d));
            }
            self.rc.on_tlp(&tl);
        }
        // ---- link
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        let lnk_up = self.release.is_some_and(|r| self.cyc - r >= LINK_UP_CYCLES);
        // ---- the root complex
        self.rc.step(self.cyc, lnk_up);
        if let Some(t) = self.rc.out.pop_front() {
            if matches!(t.hdr[0] >> 24 & 0x1f, 0b00100 | 0b00101) {
                self.cfg_forwarded += 1;
            }
            self.rx_tlps += 1;
            self.packer.push(t);
        }
        log.append(&mut self.rc.log);
        while self.tx_back.front().is_some_and(|b| b.0 <= self.cyc) {
            let (_, c, h, d) = self.tx_back.pop_front().expect("front");
            if self.tx_lim[c] != 0 {
                self.tx_lim[c] = self.tx_lim[c].wrapping_add(h);
            }
            if self.tx_lim[3 + c] != 0 {
                self.tx_lim[3 + c] = self.tx_lim[3 + c].wrapping_add(d);
            }
        }
        // ---- RX credits (the application is the sink) and the RX interface
        let rx_ack = self.grant.step(i.rx_init, i.rx_update, i.rx_cnt);
        let rx = if lnk_up {
            let grant = &mut self.grant;
            self.packer.pop(&mut |t: &Tlp| grant.take(t.hdr[0], t.data.len()))
        } else {
            Cycle::idle(mode)
        };
        // ---- TX ready and credits
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = lnk_up && !stalled;
        let t = self.txgen.step(lnk_up, self.tx_lim, i.tx_ack);
        // ---- Hard IP reconfiguration: the Lite PCIe configuration space, one byte per access, not pipelined
        let mut rc_valid = false;
        let mut rc_data = 0u8;
        if let Some((left, byte)) = self.rc_state {
            if left <= 1 {
                rc_valid = true;
                rc_data = byte;
                self.rc_state = None;
            } else {
                self.rc_state = Some((left - 1, byte));
            }
        }
        let accepted = (i.rc_read || i.rc_write) && !self.last.rc_wait;
        let mut rc_wait = self.rc_wait_left > 0;
        self.rc_wait_left = self.rc_wait_left.saturating_sub(1);
        if accepted {
            if i.rc_write {
                self.lite.write(i.rc_addr, i.rc_wdata);
            } else if self.rc_state.is_none() && !rc_valid {
                let b = if i.rc_addr == PAR_STATUS_ADDR { i.par_status } else { self.lite.read(i.rc_addr) };
                self.rc_state = Some((RC_LATENCY, b));
            }
            self.rc_wait_left = RC_WAIT;
            rc_wait = true;
        }
        let done = self.rc.done;
        let mut res = RtileOut {
            rx,
            tx_ready,
            rx_ack,
            tx_init: t.init,
            tx_update: t.update,
            tx_cnt: t.cnt,
            link_up: lnk_up,
            dl_up: lnk_up,
            ltssm: if lnk_up { 0x11 } else if self.release.is_some() { 1 } else { 0 },
            reset_status_n,
            rc_wait,
            rc_valid,
            rc_data,
            log,
            done,
            fatal,
            ..RtileOut::idle(mode)
        };
        if let Some(d) = done {
            if !self.finished {
                self.finished = true;
                let r = &self.rc;
                res.log.push(format!(
                    "PCIE4: {} (bp_up: {} checks, {} error(s); host: {} configuration reads, {} configuration writes, {} PIO reads, {} PIO writes, {} DMA read DWs served, {} DMA write DWs, {} interrupt(s))",
                    if d { "PASS" } else { "FAIL" },
                    r.checks,
                    r.errors,
                    r.cfg_rd,
                    r.cfg_wr,
                    r.pio_rd,
                    r.pio_wr,
                    r.dma_rd_dw,
                    r.dma_wr_dw,
                    r.msi
                ));
                res.log.push(format!("RTILE: TL Bypass Upstream: {} Configuration request(s) forwarded to the application, {} TLP(s) from it, {} to it", self.cfg_forwarded, self.tx_tlps, self.rx_tlps));
                if let Some(ck) = self.check.as_mut() {
                    ck.finish();
                    let vs = ck.take();
                    for v in vs {
                        if let Some(f) = self.violation(&v, &mut res.log) {
                            res.fatal.get_or_insert(f);
                        }
                    }
                    let n = self.violations;
                    res.log.push(format!(
                        "RTILE-CHK: {} ({} cycles, {} rules, {} violation(s), {} TLPs from the application, {} to it)",
                        if n == 0 { "PASS" } else { "FAIL" },
                        self.cyc,
                        rtile_axis::check::RULES.len(),
                        n,
                        self.tx_tlps,
                        self.rx_tlps
                    ));
                    if n != 0 {
                        res.fatal.get_or_insert("RTILE-CHK: violations".to_string());
                    }
                }
            } else {
                res.done = None;
            }
        }
        self.last = res.clone();
        res
    }
}
