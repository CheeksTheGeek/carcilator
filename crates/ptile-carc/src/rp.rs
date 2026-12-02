// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The P-tile shell in ROOT PORT mode (guide 683059 3.1 Tbl 10: Configuration Mode 2, four x4 cores, Root Port only): the user's logic is the root port, this
//! model is the device behind it.
//!
//! * The Avalon-ST interface is the one of the endpoint shell with the roles reversed: the application's TX TLPs (configuration requests, memory
//!   requests to the device's BARs, completions of the device's upstream requests) go out on the link through the root-complex engine of the inner
//!   core, which runs the `rp_tunnel` host program: it forwards every TLP the application queues and hands every TLP the link delivers to the
//!   shell instead of serving it ([`pcie4_carc::host::RpTunnel`]);
//! * the device is a pcie4 endpoint engine (its own configuration space, BARs, link) behind the inner core's CQ / CC / RQ / RC streams, with a
//!   simple endpoint function in Rust ([`RpDevice`]): a 64 KiB BAR0 RAM, a register window at 0xF000 with a DMA engine that reads memory of the
//!   root port, writes it back and sends a message-signalled interrupt (a memory write to the address the root port programmed);
//! * the Root Port's own configuration space (a Type 1 header and a PCI Express capability) is the one the application reaches through the Hard
//!   IP reconfiguration interface ("In Root Port mode, the application logic uses the Hard IP reconfiguration interface to access its PCIe
//!   configuration space", guide 4.12); `tl_cfg_*` reports it;
//! * the verdict comes from the device: the application ends the test by writing the TEST_DONE register (errors in bits [15:0], checks in [31:16]).
//!
//! `[I]` points: the credit limits the application sees are infinite (the model does not track the device's receive credits: the engines flow-control
//! the link); the Root Port's requester ID is inserted by the IP, the application sends 0 (PT-RP-01).

use crate::bridge::{trace_line, Bridge};
use crate::core::{PtileCfg, PtileIn, PtileOut};
use pcie4_axis::tlp as t;
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Outputs};
use pcie4_carc::host::HostMail;
use ptile_axis::check::{CheckCfg, Checker, Sample};
use ptile_axis::credit::{cost, CdtsModel};
use ptile_axis::{Cycle, Packer, Tlp};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

/// Name of the registered host program that tunnels the application's TLPs.
pub const PROGRAM: &str = "rp_tunnel";

fn tunnel_entry(h: &mut pcie4_carc::host::Host) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + '_>> {
    Box::pin(h.rp_pump())
}

/// Register the tunnel program with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    pcie4_carc::programs::register(PROGRAM, tunnel_entry as pcie4_carc::programs::ExtraFn);
}
/// Register window of the device in BAR0 (dword index of 0xF000) and its registers.
const REG0: usize = 0x3c00;
pub const R_SRC_LO: usize = 0;
pub const R_SRC_HI: usize = 1;
pub const R_LEN: usize = 2;
pub const R_DST: usize = 3;
pub const R_CTRL: usize = 4;
pub const R_STATUS: usize = 5;
pub const R_IRQ_LO: usize = 6;
pub const R_IRQ_HI: usize = 7;
pub const R_IRQ_DATA: usize = 8;
pub const R_TEST_DONE: usize = 9;
pub const R_ID: usize = 10;
/// Writing 1 / 2 / 3 makes the device send ERR_COR / ERR_NONFATAL / ERR_FATAL to the root port (BAR0 + 0xF02C).
pub const R_ERR: usize = 11;
/// Writing 1 / 0 asserts / deasserts the device's legacy interrupt INTA with an Assert_INTx / Deassert_INTx message (BAR0 + 0xF030).
pub const R_INTX: usize = 12;
/// Reads: the PME_Turn_Off messages the device received (it answers each with PME_TO_Ack).
pub const R_PM: usize = 13;
/// Read completion boundary of the device's completions of the root port's reads (bytes).
const RCB: u64 = 64;
/// `coreclkout_hip` cycles from an accepted `hip_reconfig` access to its data / the end of waitrequest `[I]`.
const RC_LATENCY: u32 = 4;
const RC_WAIT: u32 = 2;
/// The TX credits the IP gets from the link partner in Root Port mode: header P / NP / Cpl, data P / NP / Cpl (16-byte units), 0 = infinite (a Completion header credit of 0xFFF and
/// data credit of 0xFFFF, guide 4.4.7). The guide gives no number for the partner's receive buffer; the model's device is read as a P-tile Endpoint of the same port, whose
/// advertised credits are the guide's Table 54 ("Credits Advertised by the P-tile PCIe Hard IP", Scaled Flow Control disabled: core_x16 (Port 0) PH 127 PD 1456 NPH 127 NPD 392,
/// core_x8 (Port 1) 127 / 760 / 127 / 196, core_x4 (Ports 2 / 3) 127 / 396 / 127 / 112). The Completion credits of an Endpoint partner are infinite (Tbl 59 / 4.4.8.1: "In Endpoint
/// mode, when Completion credits are infinite"). `small`: a partner with a tiny receive buffer ([`SMALL_PARTNER_CREDITS`], `+PTILE_PARTNER_CREDITS=small`).
pub fn partner_credits(port: u8, small: bool) -> [u32; 6] {
    if small {
        return SMALL_PARTNER_CREDITS;
    }
    match port {
        0 => [127, 127, 0, 1456, 392, 0],
        1 => [127, 127, 0, 760, 196, 0],
        _ => [127, 127, 0, 396, 112, 0],
    }
}
/// A link partner with a tiny receive buffer `[I]` (defined here, not from the guide): header P / NP 4, data P 32 (512 B) / NP 4.
pub const SMALL_PARTNER_CREDITS: [u32; 6] = [4, 4, 0, 32, 4, 0];
/// `coreclkout_hip` cycles from the link taking a TLP to its credits coming back (UpdateFC round trip): defined here `[I]` (PCIe Base 6.0 2.6.1 only bounds the interval of the
/// UpdateFC DLLPs from above: 30 us (-0%/+50%); the guide's flow control protocol error is the 200 us limit).
pub const CREDIT_RTT: u64 = 48;

fn dw0(fmt: u32, ty: u32, len: usize) -> u32 {
    fmt << 29 | ty << 24 | (len as u32 & 0x3ff)
}

/// Wire-order payload DWs (byte 0 in bits 31:24) <-> the interface's (byte 0 in bits 7:0).
fn swap(v: &[u32]) -> Vec<u32> {
    v.iter().map(|d| d.swap_bytes()).collect()
}

fn byte_range(addr: u64, ndw: usize, fbe: u8, lbe: u8) -> (u64, u64) {
    let first = if fbe == 0 { 0 } else { u64::from(fbe.trailing_zeros()) };
    let lbe = if ndw == 1 { fbe } else { lbe };
    let last_hi = if lbe == 0 { 0 } else { 3 - u64::from(lbe.leading_zeros().saturating_sub(4)) };
    let start = addr + first;
    let end = if ndw == 1 && fbe == 0 { addr + 1 } else { addr + 4 * (ndw as u64 - 1) + last_hi + 1 };
    (start, end)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// the device
// ---------------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    Read,
    Write,
    Irq,
}

/// The simple endpoint function behind the root port.
pub struct RpDevice {
    ram: Vec<u32>,
    reg: [u32; 16],
    ph: Ph,
    src: u64,
    len: u32,
    dst: u32,
    off: u32,
    rd_pending: Option<(u64, u32, u32)>, // (address, bytes of the chunk, byte offset in RAM of the chunk's start)
    rd_got: u32,
    next_tag: u8,
    pub out: VecDeque<Tlp>,
    pub dma_reads: u64,
    pub dma_writes: u64,
    pub pio_reads: u64,
    pub pio_writes: u64,
    pub irqs: u64,
    pub errors: u64,
    /// Error messages the device sent (`R_ERR`).
    pub err_msgs: u64,
    /// PME_Turn_Off messages received.
    pub turnoffs: u64,
    pub done: Option<(u32, u32)>,
    id: u32,
}

impl RpDevice {
    pub fn new(port: u8) -> RpDevice {
        let mut d = RpDevice {
            ram: vec![0; 16384],
            reg: [0; 16],
            ph: Ph::Idle,
            src: 0,
            len: 0,
            dst: 0,
            off: 0,
            rd_pending: None,
            rd_got: 0,
            next_tag: 0,
            out: VecDeque::new(),
            dma_reads: 0,
            dma_writes: 0,
            pio_reads: 0,
            pio_writes: 0,
            irqs: 0,
            errors: 0,
            err_msgs: 0,
            turnoffs: 0,
            done: None,
            id: 0xd0e5_0000 | u32::from(port),
        };
        d.reg[R_ID] = d.id;
        d
    }

    /// A hot reset (the Root Port's `app_init_rst_i`): the device's registers return to their reset values (the BAR RAM is kept).
    pub fn hot_reset(&mut self) {
        let (id, done) = (self.id, self.done);
        self.reg = [0; 16];
        self.reg[R_ID] = id;
        self.ph = Ph::Idle;
        self.rd_pending = None;
        self.rd_got = 0;
        self.out.clear();
        self.turnoffs = 0;
        self.done = done;
    }

    /// A PME_Turn_Off message arrived: count it and answer with PME_TO_Ack (Fmt 001, Type 10101: routed to the Root Complex, code 0x1b).
    pub fn pme_turn_off(&mut self) {
        self.turnoffs += 1;
        self.reg[R_PM] = self.turnoffs as u32;
        self.out.push_back(Tlp { hdr: vec![0x3500_0000, 0x1b, 0, 0], ..Default::default() });
    }

    fn rd(&self, idx: usize) -> u32 {
        if (REG0..REG0 + 16).contains(&idx) {
            let r = idx - REG0;
            match r {
                R_STATUS => self.reg[R_STATUS],
                R_ID => self.id,
                R_TEST_DONE | R_CTRL => 0,
                _ => self.reg[r],
            }
        } else {
            self.ram.get(idx).copied().unwrap_or(0)
        }
    }

    fn wr(&mut self, idx: usize, v: u32, be: u8) {
        let m = (0..4).filter(|b| be >> b & 1 != 0).fold(0u32, |a, b| a | 0xff << (8 * b));
        if (REG0..REG0 + 16).contains(&idx) {
            let r = idx - REG0;
            let v = v & m | self.reg[r] & !m;
            match r {
                R_CTRL => {
                    if v & 1 != 0 && self.ph == Ph::Idle {
                        self.start(&mut Vec::new());
                    }
                }
                R_STATUS => self.reg[R_STATUS] &= !(v & 3),
                R_TEST_DONE => self.done = Some((v & 0xffff, v >> 16)),
                R_ID => {}
                R_ERR => {
                    // 1 / 2 / 3: ERR_COR / ERR_NONFATAL / ERR_FATAL messages; 4: a poisoned memory write (the Root Port logs Poisoned TLP Received); 5: a completion nobody asked for
                    // (Unexpected Completion)
                    match v & 7 {
                        4 => {
                            let mut t = self.mwr(0x1000_2000, vec![0xdead_0001]);
                            t.hdr[0] |= 1 << 14;
                            self.out.push_back(t);
                            self.err_msgs += 1;
                        }
                        5 => {
                            self.out.push_back(Tlp { hdr: vec![dw0(2, 0b01010, 1), 4, 0xee << 8], data: vec![0xdead_0002], ..Default::default() });
                            self.err_msgs += 1;
                        }
                        _ => {}
                    }
                    let code = match v & 7 {
                        1 => 0x30,
                        2 => 0x31,
                        3 => 0x33,
                        _ => 0,
                    };
                    if code != 0 {
                        // an error message: Fmt 001 (no data), Type 10000 (routed to the Root Complex), the code in DW1 [7:0]
                        self.out.push_back(Tlp { hdr: vec![0x3000_0000, code, 0, 0], ..Default::default() });
                        self.err_msgs += 1;
                    }
                }
                R_INTX => {
                    // Assert_INTA (0x20) / Deassert_INTA (0x24): Type 10100, local, terminate at receiver
                    self.out.push_back(Tlp { hdr: vec![0x3400_0000, if v & 1 != 0 { 0x20 } else { 0x24 }, 0, 0], ..Default::default() });
                }
                _ => self.reg[r] = v,
            }
        } else if let Some(w) = self.ram.get_mut(idx) {
            *w = *w & !m | v & m;
        }
    }

    fn start(&mut self, _log: &mut Vec<String>) {
        self.src = u64::from(self.reg[R_SRC_HI]) << 32 | u64::from(self.reg[R_SRC_LO]);
        self.len = self.reg[R_LEN];
        self.dst = self.reg[R_DST];
        self.off = 0;
        self.reg[R_STATUS] = 4; // BUSY
        self.ph = Ph::Read;
        self.dma_reads = 0;
    }

    /// A TLP the root port sent to the device (or a completion for the device's reads).
    pub fn on_tlp(&mut self, tl: &Tlp, out_cpl: &mut Vec<Tlp>) {
        let dw = tl.hdr[0];
        let ty = t::typ(dw);
        let fmt = t::fmt(dw);
        if matches!(ty, 0b01010 | 0b01011) {
            // completion of the device's DMA read
            let Some((addr, bytes, ram_off)) = self.rd_pending else {
                self.errors += 1;
                return;
            };
            let status = (tl.hdr[1] >> 13 & 7) as u8;
            let bc = tl.hdr[1] & 0xfff;
            let bc = if bc == 0 { 4096 } else { bc };
            let lower = tl.hdr[2] & 3;
            if status != 0 {
                self.errors += 1;
                self.reg[R_STATUS] = 2;
                self.ph = Ph::Idle;
                self.rd_pending = None;
                return;
            }
            let n = (tl.data.len() as u32 * 4).saturating_sub(lower).min(bc);
            let bytes_of: Vec<u8> = tl.data.iter().flat_map(|d| d.to_le_bytes()).skip(lower as usize).take(n as usize).collect();
            for (i, b) in bytes_of.iter().enumerate() {
                let at = ram_off + self.rd_got + i as u32;
                if let Some(w) = self.ram.get_mut((at / 4) as usize) {
                    let sh = 8 * (at % 4);
                    *w = *w & !(0xff << sh) | u32::from(*b) << sh;
                }
            }
            self.rd_got += n;
            if bc == n && self.rd_got >= bytes {
                self.off += bytes;
                self.rd_pending = None;
                self.rd_got = 0;
                let _ = addr;
            } else if bc == n {
                self.rd_pending = None;
                self.rd_got = 0;
                self.errors += 1;
            }
            return;
        }
        // requests: only BAR0 (the core decoded `bar`); memory reads and writes
        if ty != 0 || tl.bar != 0 {
            if fmt & 2 == 0 && ty != 0b10000 {
                // a non-posted request that is not a BAR0 memory read: Unsupported Request
                let rid = tl.hdr[1] >> 16;
                out_cpl.push(Tlp { hdr: vec![dw0(0, 0b01010, 0), 1 << 13 | 4, rid << 16 | (tl.hdr[1] >> 8 & 0xff) << 8], ..Default::default() });
            }
            self.errors += u64::from(ty != 0b10000);
            return;
        }
        let addr = if t::fmt(dw) & 1 != 0 { u64::from(tl.hdr[2]) << 32 | u64::from(tl.hdr[3] & !3) } else { u64::from(tl.hdr[2] & !3) };
        let ndw = if fmt & 2 != 0 { tl.data.len() } else { match (dw & 0x3ff) as usize { 0 => 1024, n => n } };
        let (fbe, lbe) = ((tl.hdr[1] & 0xf) as u8, (tl.hdr[1] >> 4 & 0xf) as u8);
        let base = (addr & 0xffff) as usize / 4;
        if fmt & 2 != 0 {
            self.pio_writes += 1;
            for (i, d) in tl.data.iter().enumerate() {
                let be = if i == 0 { fbe } else if i + 1 == ndw { lbe } else { 0xf };
                self.wr(base + i, *d, be);
            }
        } else {
            self.pio_reads += 1;
            let (start, end) = byte_range(addr & 0xffff, ndw, fbe, lbe);
            let rid = tl.hdr[1] >> 16;
            let tag = tl.hdr[1] >> 8 & 0xff;
            let mut a = start;
            while a < end {
                let lim = (a / RCB + 1) * RCB;
                let b = lim.min(end);
                let (ds, de) = (a & !3, (b + 3) & !3);
                let words: Vec<u32> = (ds / 4..de / 4).map(|i| self.rd(i as usize)).collect();
                let bc = (end - a) as u32;
                out_cpl.push(Tlp {
                    hdr: vec![dw0(2, 0b01010, words.len()), bc & 0xfff, rid << 16 | tag << 8 | (a & 0x7f) as u32],
                    data: words,
                    ..Default::default()
                });
                a = b;
            }
        }
    }

    fn mrd(&mut self, addr: u64, bytes: u32) -> Tlp {
        let tag = self.next_tag;
        self.next_tag = (self.next_tag + 1) % 16;
        let a64 = addr >> 32 != 0;
        let ndw = (bytes / 4) as usize;
        let mut hdr = vec![dw0(u32::from(a64), 0, ndw), u32::from(tag) << 8 | 0xf | if ndw > 1 { 0xf0 } else { 0 }];
        if a64 {
            hdr.push((addr >> 32) as u32);
        }
        hdr.push(addr as u32 & !3);
        Tlp { hdr, ..Default::default() }
    }

    fn mwr(&self, addr: u64, data: Vec<u32>) -> Tlp {
        let a64 = addr >> 32 != 0;
        let ndw = data.len();
        let mut hdr = vec![dw0(2 | u32::from(a64), 0, ndw), 0xf | if ndw > 1 { 0xf0 } else { 0 }];
        if a64 {
            hdr.push((addr >> 32) as u32);
        }
        hdr.push(addr as u32 & !3);
        Tlp { hdr, data, ..Default::default() }
    }

    /// One cycle of the DMA engine; `mps` / `mrrs` in bytes, `bme` the endpoint's Bus Master Enable.
    pub fn step(&mut self, mps: u64, mrrs: u64, bme: bool, room: bool) {
        if !room {
            return;
        }
        match self.ph {
            Ph::Idle => {}
            Ph::Read => {
                if !bme || self.len == 0 || !self.len.is_multiple_of(4) || !self.src.is_multiple_of(4) || !self.dst.is_multiple_of(4) || u64::from(self.dst) + u64::from(self.len) > 0x10000 {
                    self.reg[R_STATUS] = 2;
                    self.errors += 1;
                    self.ph = Ph::Idle;
                    return;
                }
                if self.rd_pending.is_none() {
                    if self.off >= self.len {
                        self.off = 0;
                        self.ph = Ph::Write;
                        return;
                    }
                    let a = self.src + u64::from(self.off);
                    let chunk = u64::from(self.len - self.off).min(mrrs).min(4096 - (a & 0xfff)) as u32;
                    let tl = self.mrd(a, chunk);
                    self.out.push_back(tl);
                    self.rd_pending = Some((a, chunk, self.dst + self.off));
                    self.rd_got = 0;
                    self.dma_reads += 1;
                }
            }
            Ph::Write => {
                if self.off >= self.len {
                    self.ph = Ph::Irq;
                    return;
                }
                let a = self.src + u64::from(self.len) + u64::from(self.off);
                let chunk = u64::from(self.len - self.off).min(mps).min(4096 - (a & 0xfff)) as u32;
                let first = ((self.dst + self.off) / 4) as usize;
                let data: Vec<u32> = (0..(chunk / 4) as usize).map(|i| self.ram[first + i]).collect();
                let tl = self.mwr(a, data);
                self.out.push_back(tl);
                self.off += chunk;
                self.dma_writes += 1;
            }
            Ph::Irq => {
                let a = u64::from(self.reg[R_IRQ_HI]) << 32 | u64::from(self.reg[R_IRQ_LO]);
                if a != 0 {
                    let tl = self.mwr(a, vec![self.reg[R_IRQ_DATA]]);
                    self.out.push_back(tl);
                    self.irqs += 1;
                }
                self.reg[R_STATUS] = 1; // DONE
                self.ph = Ph::Idle;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// the Root Port's configuration space
// ---------------------------------------------------------------------------------------------------------------------------------------------------

/// Type 1 header and a PCI Express capability at 0x60, byte addressed (the Hard IP reconfiguration interface is 8 bits wide).
pub struct RpCfg {
    b: Vec<u8>,
    rw: Vec<u8>,
    /// Write-1-to-clear bits (Slot Status events, AER status registers, Root Error Status).
    w1c: Vec<u8>,
    slot: bool,
    /// The IP has the `*_chged_i` inputs (P-tile): the Changed bits follow them, not the states.
    pub explicit_chg: bool,
    chg_prev: [bool; 2],
    hot_prev: [bool; 6],
    dll_prev: bool,
    /// Legacy interrupt lines the device asserted (INTA..INTD).
    intx: u8,
    /// Error messages received: ERR_COR, ERR_NONFATAL, ERR_FATAL.
    pub err_rx: [u64; 3],
    /// The Root Port's own requester ID (its routing ID on the link as the device sees it: 00:0<port>.0).
    rid: u16,
    /// Non-posted requests the application sent whose completions are outstanding (8-bit tags): a completion for another tag is an Unexpected Completion.
    out_tags: HashSet<u8>,
    /// A Slot Control write changed an indicator, the power controller or the interlock control and the hot plug controller has not completed the command.
    cmd_pending: bool,
    pub slot_cmds: u64,
    /// PME_TO_Ack messages received.
    pub pme_acks: u64,
    /// Errors the Root Port itself detected: uncorrectable (poisoned TLP, unexpected completion) and correctable (advisory non-fatal).
    pub ue_logged: u64,
    pub ce_logged: u64,
}

/// The hot plug inputs (R-tile Tbl 64; the P-tile's `sys_*_chged_i` pulses are derived from the states): attention button, power fault, command completed
/// (pulses), presence detect, MRL sensor and electromechanical interlock states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotIn {
    pub atten: bool,
    pub pwr_fault: bool,
    pub cmd_cpled: bool,
    pub pre_det: bool,
    pub mrl: bool,
    pub emi: bool,
    /// The P-tile's `sys_mrl_sensor_chged_i` / `sys_pre_det_chged_i` (Tbl 70): the R-tile has the states only.
    pub mrl_chged: bool,
    pub pre_chged: bool,
}

/// Why `irq_status_o` is high.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrqSrc {
    pub hot_plug: bool,
    pub aer: bool,
    pub intx: bool,
}

impl IrqSrc {
    pub fn any(self) -> bool {
        self.hot_plug || self.aer || self.intx
    }
}

/// Slot Status register offset and the bits of the PCI Express capability the hot plug and AER logic use.
pub const SLOT_CTL: usize = 0x78;
pub const SLOT_STATUS: usize = 0x7a;
pub const AER_BASE: usize = 0x100;
pub const ROOT_ERR_CMD: usize = 0x12c;
pub const ROOT_ERR_STATUS: usize = 0x130;
pub const ERR_SRC_ID: usize = 0x134;

impl RpCfg {
    pub fn new(port: u8) -> RpCfg {
        let mut c = RpCfg { b: vec![0; 4096], rw: vec![0; 4096], w1c: vec![0; 4096], slot: false, explicit_chg: false, chg_prev: [false; 2], hot_prev: [false; 6], dll_prev: false, intx: 0, err_rx: [0; 3], rid: u16::from(port) << 3, out_tags: HashSet::new(), cmd_pending: false, slot_cmds: 0, pme_acks: 0, ue_logged: 0, ce_logged: 0 };
        let set = |c: &mut RpCfg, off: usize, v: &[u8]| c.b[off..off + v.len()].copy_from_slice(v);
        set(&mut c, 0x00, &[0x72, 0x11, port, 0xe1]); // vendor 0x1172, device 0xe1<port>
        set(&mut c, 0x08, &[0x01, 0x00, 0x04, 0x06]); // revision 1, class 0x060400 PCI-to-PCI bridge
        c.b[0x0e] = 0x01; // header type 1
        c.b[0x34] = 0x60; // capability pointer
        set(&mut c, 0x60, &[0x10, 0x00, 0x42, 0x00]); // PCI Express capability, version 2, Root Port
        set(&mut c, 0x64, &[0x02, 0x00, 0x00, 0x00]); // Device Capabilities: MPS 512
        set(&mut c, 0x6c, &[0x04, 0x00, 0x04, 0x00]); // Link Capabilities
        for (off, m) in [
            (0x04, 0x47u8), (0x05, 0x05), // Command: I/O, memory, bus master, parity / SERR; INTx disable
            (0x0c, 0xff), (0x18, 0xff), (0x19, 0xff), (0x1a, 0xff), // cache line; primary, secondary, subordinate bus
            (0x1c, 0xf0), (0x1d, 0xf0), (0x20, 0xf0), (0x21, 0xff), (0x22, 0xf0), (0x23, 0xff), // I/O base / limit, memory base / limit
            (0x24, 0xf0), (0x25, 0xff), (0x26, 0xf0), (0x27, 0xff), // prefetchable base / limit
            (0x68, 0xef), (0x69, 0x7f), // Device Control: MPS, MRRS, relaxed ordering ...
            (0x70, 0x5b), (0x71, 0x0b), // Link Control
        ] {
            c.rw[off] = m;
        }
        // Root Control (system error enables), Slot Control (every enable and indicator bit) are writable; the Slot registers read 0 until `enable_slot`
        for (off, m) in [(0x7c, 0x1fu8), (SLOT_CTL, 0xff), (SLOT_CTL + 1, 0x1f)] {
            c.rw[off] = m;
        }
        // Advanced Error Reporting (extended capability 0x0001, version 2) with the Root Error Command / Status
        set(&mut c, AER_BASE, &[0x01, 0x00, 0x02, 0x00]);
        set(&mut c, AER_BASE + 0x0c, &[0x30, 0x20, 0x46, 0x00]); // Uncorrectable Error Severity default 0x00462030
        set(&mut c, AER_BASE + 0x15, &[0x20]); // Correctable Error Mask default 0x2000
        for o in 0..4 {
            c.w1c[AER_BASE + 4 + o] = 0xff; // Uncorrectable Error Status
            c.rw[AER_BASE + 8 + o] = 0xff; // mask
            c.rw[AER_BASE + 0x0c + o] = 0xff; // severity
            c.w1c[AER_BASE + 0x10 + o] = 0xff; // Correctable Error Status
            c.rw[AER_BASE + 0x14 + o] = 0xff; // mask
        }
        c.rw[AER_BASE + 0x19] = 0x01; // ECRC Check Enable
        c.rw[AER_BASE + 0x18] = 0x40; // ECRC Generation Enable
        c.rw[ROOT_ERR_CMD] = 0x07;
        c.w1c[ROOT_ERR_STATUS] = 0x7f;
        c.w1c[0x6a] = 0x0f; // Device Status: error detected bits (RW1C)
        c
    }

    /// A slot is implemented (PCI Express capability bit 8) with the capabilities of the hot plug interface: attention button, MRL sensor, hot-plug capable,
    /// electromechanical interlock, slot number `port + 1`; Link Capabilities report Data Link Layer Link Active.
    pub fn enable_slot(&mut self, port: u8) {
        self.slot = true;
        self.b[0x63] |= 0x01;
        // Slot Capabilities: attention button, power controller, MRL sensor, attention and power indicators, hot-plug capable, electromechanical interlock, slot number
        let cap = 0x0002_005fu32 | (u32::from(port) + 1) << 19;
        self.b[0x74..0x78].copy_from_slice(&cap.to_le_bytes());
        self.b[0x6e] |= 0x10;
        self.w1c[SLOT_STATUS] = 0x1f;
        self.w1c[SLOT_STATUS + 1] = 0x01;
    }

    pub fn has_slot(&self) -> bool {
        self.slot
    }

    /// One edge of the hot plug inputs and the data link layer state: events set their Slot Status bits (whatever Slot Control enables: the enables only gate the
    /// interrupt), the sensor states follow the inputs (PCIe Base 7.5.3.11).
    pub fn step_hot(&mut self, h: &HotIn, dll_up: bool) {
        if !self.slot {
            return;
        }
        let cur = [h.atten, h.pwr_fault, h.cmd_cpled, h.pre_det, h.mrl, h.emi];
        let p = self.hot_prev;
        let st = SLOT_STATUS;
        if h.atten && !p[0] {
            self.b[st] |= 0x01;
        }
        if h.pwr_fault && !p[1] {
            self.b[st] |= 0x02;
        }
        if self.explicit_chg {
            if h.mrl_chged && !self.chg_prev[0] {
                self.b[st] |= 0x04;
            }
            if h.pre_chged && !self.chg_prev[1] {
                self.b[st] |= 0x08;
            }
            self.chg_prev = [h.mrl_chged, h.pre_chged];
        } else {
            if h.mrl != p[4] {
                self.b[st] |= 0x04;
            }
            if h.pre_det != p[3] {
                self.b[st] |= 0x08;
            }
        }
        if h.cmd_cpled && !p[2] {
            self.b[st] |= 0x10;
            self.cmd_pending = false;
        }
        if dll_up != self.dll_prev {
            self.b[st + 1] |= 0x01;
        }
        self.b[st] = self.b[st] & !0xe0 | u8::from(h.mrl) << 5 | u8::from(h.pre_det) << 6 | u8::from(h.emi) << 7;
        self.b[0x73] = self.b[0x73] & !0x20 | u8::from(dll_up) << 5; // Link Status: Data Link Layer Link Active
        self.hot_prev = cur;
        self.dll_prev = dll_up;
    }

    /// A message the link delivered to the root port: error messages are logged in the Root Error Status (and terminate there), Assert / Deassert INTx set / clear the
    /// legacy interrupt line; returns true when the message was consumed.
    pub fn on_message(&mut self, hdr: &[u32]) -> bool {
        if hdr.len() < 2 || hdr[0] >> 29 != 1 || (hdr[0] >> 27) & 3 != 2 {
            return false;
        }
        let (code, src) = ((hdr[1] & 0xff) as u8, (hdr[1] >> 16) as u16);
        let (rs, id) = (ROOT_ERR_STATUS, ERR_SRC_ID);
        let mut st = self.b[rs] as u32 | (self.b[rs + 1] as u32) << 8;
        match code {
            0x30 => {
                self.err_rx[0] += 1;
                if st & 1 == 0 {
                    self.b[id..id + 2].copy_from_slice(&src.to_le_bytes());
                    st |= 0x01;
                } else {
                    st |= 0x02;
                }
                self.b[0x6a] |= 0x01; // Device Status: Correctable Error Detected
            }
            0x31 | 0x33 => {
                let fatal = code == 0x33;
                self.err_rx[if fatal { 2 } else { 1 }] += 1;
                if st & 0x04 == 0 {
                    st |= 0x04;
                    self.b[id + 2..id + 4].copy_from_slice(&src.to_le_bytes());
                    if fatal {
                        st |= 0x10; // First Uncorrectable Fatal
                    }
                } else {
                    st |= 0x08;
                }
                st |= if fatal { 0x40 } else { 0x20 };
                self.b[0x6a] |= if fatal { 0x04 } else { 0x02 };
            }
            0x20..=0x23 => {
                self.intx |= 1 << (code & 3);
                return true;
            }
            0x24..=0x27 => {
                self.intx &= !(1 << (code & 3));
                return true;
            }
            _ => return false,
        }
        self.b[rs] = st as u8;
        self.b[rs + 1] = (st >> 8) as u8;
        true
    }

    /// The sources of `irq_status_o`: a hot plug event whose Slot Control enable and the Hot-Plug Interrupt Enable are set, an AER root error whose Root Error Command
    /// enable is set, a legacy interrupt line of the device that is asserted.
    pub fn irq_src(&self) -> IrqSrc {
        let (ctl, ss) = (u16::from_le_bytes([self.b[SLOT_CTL], self.b[SLOT_CTL + 1]]), u16::from_le_bytes([self.b[SLOT_STATUS], self.b[SLOT_STATUS + 1]]));
        let hp = self.slot && ctl >> 5 & 1 != 0 && (ss & ctl & 0x1f != 0 || ss >> 8 & 1 != 0 && ctl >> 12 & 1 != 0);
        let (cmd, st) = (self.b[ROOT_ERR_CMD], self.b[ROOT_ERR_STATUS]);
        let aer = cmd & 1 != 0 && st & 0x01 != 0 || cmd & 2 != 0 && st & 0x20 != 0 || cmd & 4 != 0 && st & 0x40 != 0;
        IrqSrc { hot_plug: hp, aer, intx: self.intx != 0 }
    }

    pub fn read(&self, addr: u32) -> u8 {
        self.b.get((addr & 0xfff) as usize).copied().unwrap_or(0)
    }

    pub fn write(&mut self, addr: u32, v: u8) {
        let i = (addr & 0xfff) as usize;
        let before = self.slot_ctl();
        self.b[i] = (self.b[i] & !self.rw[i] | v & self.rw[i]) & !(v & self.w1c[i]);
        // a Slot Control write that changes the Attention / Power Indicator Control, the Power Controller Control or the Electromechanical Interlock Control is a hot plug command
        // (PCIe Base 6.0 7.5.3.10): it stays pending until the hot plug controller completes it (`sys_cmd_cpled_int_i`, which sets Command Completed)
        if self.slot && (SLOT_CTL..SLOT_CTL + 2).contains(&i) && (self.slot_ctl() ^ before) & 0x0fc0 != 0 {
            self.cmd_pending = true;
            self.slot_cmds += 1;
        }
    }

    /// Slot Control.
    pub fn slot_ctl(&self) -> u16 {
        u16::from_le_bytes([self.b[SLOT_CTL], self.b[SLOT_CTL + 1]])
    }

    /// A hot plug command (indicators, power controller, interlock) was written and has not been completed.
    pub fn cmd_pending(&self) -> bool {
        self.cmd_pending
    }

    /// The application's non-posted request (`hdr` the TX header): its completion is expected.
    pub fn track_request(&mut self, hdr: &[u32]) {
        let (fmt, ty) = (hdr[0] >> 29, (hdr[0] >> 24 & 0x1f) as u8);
        let np = matches!(ty, 0b00000 | 0b00001) && fmt & 2 == 0 || matches!(ty, 0b00010 | 0b00100 | 0b00101 | 0b01100..=0b01110);
        if np && hdr.len() > 1 {
            self.out_tags.insert((hdr[1] >> 8) as u8);
        }
    }

    /// What the link delivered to the Root Port: `false` = it terminates here (error messages, INTx, PME_TO_Ack, an Unexpected Completion). Errors the Root Port detects set its AER
    /// status registers: a Poisoned TLP Received (Uncorrectable bit 12), an Unexpected Completion (bit 16); a completion with Unsupported Request or Completer Abort status is an
    /// Advisory Non-Fatal Error (Correctable bit 13, masked by default so no ERR_COR is sent) and sets Device Status Unsupported Request Detected.
    pub fn on_arrival(&mut self, hdr: &[u32]) -> bool {
        if hdr.len() >= 2 && hdr[0] >> 29 == 1 && (hdr[0] >> 27) & 3 == 2 && (hdr[1] & 0xff) == 0x1b {
            self.pme_acks += 1;
            return false;
        }
        if self.on_message(hdr) {
            return false;
        }
        if hdr[0] >> 14 & 1 != 0 {
            self.log_ue(12, hdr);
        }
        if matches!(hdr[0] >> 24 & 0x1f, 0b01010 | 0b01011) && hdr.len() >= 3 {
            let tag = (hdr[2] >> 8) as u8;
            if !self.out_tags.contains(&tag) {
                self.log_ue(16, hdr);
                return false;
            }
            let status = hdr[1] >> 13 & 7;
            let n = ((hdr[0] & 0x3ff).max(1) * 4).saturating_sub(hdr[2] & 3) * (hdr[0] >> 30 & 1);
            let bc = if hdr[1] & 0xfff == 0 { 4096 } else { hdr[1] & 0xfff };
            if status == 1 || status == 4 {
                self.log_ce(13);
                if status == 1 {
                    self.b[0x6a] |= 0x08;
                }
            }
            if status != 0 || hdr[0] >> 30 & 1 == 0 || bc <= n {
                self.out_tags.remove(&tag);
            }
        }
        true
    }

    /// An uncorrectable error the Root Port detected: status bit, First Error Pointer and header log of the first, and (unless masked) ERR_NONFATAL / ERR_FATAL by severity.
    pub fn log_ue(&mut self, bit: u32, hdr: &[u32]) {
        let at = AER_BASE + 4;
        let st = self.word(at);
        if st >> bit & 1 != 0 {
            return;
        }
        self.ue_logged += 1;
        if st == 0 {
            let cap = self.word(AER_BASE + 0x18) & !0x1f | bit;
            self.b[AER_BASE + 0x18..AER_BASE + 0x1c].copy_from_slice(&cap.to_le_bytes());
            for (k, d) in hdr.iter().take(4).enumerate() {
                self.b[AER_BASE + 0x1c + 4 * k..AER_BASE + 0x20 + 4 * k].copy_from_slice(&d.to_be_bytes());
            }
        }
        self.b[at..at + 4].copy_from_slice(&(st | 1 << bit).to_le_bytes());
        if self.word(AER_BASE + 8) >> bit & 1 == 0 {
            let fatal = self.word(AER_BASE + 0x0c) >> bit & 1 != 0;
            self.on_message(&[0x3000_0000, u32::from(self.rid) << 16 | if fatal { 0x33 } else { 0x31 }]);
        }
    }

    /// A correctable error: status bit and, unless masked, ERR_COR.
    pub fn log_ce(&mut self, bit: u32) {
        let at = AER_BASE + 0x10;
        let st = self.word(at);
        if st >> bit & 1 != 0 {
            return;
        }
        self.ce_logged += 1;
        self.b[at..at + 4].copy_from_slice(&(st | 1 << bit).to_le_bytes());
        if self.word(AER_BASE + 0x14) >> bit & 1 == 0 {
            self.on_message(&[0x3000_0000, u32::from(self.rid) << 16 | 0x30]);
        }
    }

    pub fn word(&self, off: usize) -> u32 {
        u32::from_le_bytes([self.b[off], self.b[off + 1], self.b[off + 2], self.b[off + 3]])
    }

    /// Link Status (speed, width) from the link as it is.
    pub fn set_link(&mut self, speed: u8, width: u8) {
        let w = u16::from(width & 0x3f) << 4 | u16::from(speed & 0xf);
        self.b[0x72] = w as u8;
        self.b[0x73] = (w >> 8) as u8;
    }

    pub fn sec_bus(&self) -> u8 {
        self.b[0x19]
    }

    /// Memory Base and Limit (bits 31:20 of the window ends, `0` limit < base = closed).
    pub fn mem_window(&self) -> (u16, u16) {
        (u16::from_le_bytes([self.b[0x20], self.b[0x21]]), u16::from_le_bytes([self.b[0x22], self.b[0x23]]))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// the shell core
// ---------------------------------------------------------------------------------------------------------------------------------------------------

pub struct RpCore {
    pub cfg: PtileCfg,
    br: Bridge,
    mail: Rc<RefCell<HostMail>>,
    pub dev: RpDevice,
    pub rpcfg: RpCfg,
    /// TLP Bypass Downstream (`cfg.bp == 2`): the Lite PCIe configuration space behind `hip_reconfig` instead of the Root Port's own configuration space.
    lite: crate::bp::LiteCfg,
    /// TLP Bypass Downstream: the receive filter of Appendix D (the TLPs of the device and the probes go through it); Retrain Link / Link Disable of the Lite space act on the link.
    bpx: crate::bpf::BpRx,
    probes: crate::bpf::Probes,
    retrain_left: u32,
    link_resets: u64,
    was_disabled: bool,
    /// The cycle the probes were all delivered (the run ends a few cycles later).
    probes_end: Option<u64>,
    check: Option<Checker>,
    tx_unpack: ptile_axis::Unpacker,
    packer: Packer,
    cdts: CdtsModel,
    cons: [[u32; 4]; 3],
    /// The limits the IP reports (cumulative, `TX_CREDITS` plus what came back) and the credits on their way back (due cycle, class, header credits, data credits).
    tx_lim: [u32; 6],
    tx_back: VecDeque<(u64, usize, u32, u32)>,
    /// The costs of the TLPs queued for the link, in order (they leave the tunnel's queue when the link takes them).
    tx_pend: VecDeque<Option<(usize, u32, u32)>>,
    cyc: u64,
    rx_hist: VecDeque<bool>,
    last: PtileOut,
    release: Option<u64>,
    dl_obs: (u8, u8, u8),
    rc_state: Option<(u32, u8)>,
    rc_wait_left: u32,
    irq_hp: bool,
    irq_aer: bool,
    seg1_tx: u64,
    seg1_rx: u64,
    pub violations: usize,
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    finished: bool,
}

impl RpCore {
    pub fn new(cfg: PtileCfg, core: Core) -> Result<RpCore, String> {
        let c: &CoreCfg = &cfg.core;
        let mut ck = CheckCfg::new(cfg.mode);
        ck.bars = 0x01;
        ck.funcs = 1;
        ck.port = cfg.port;
        ck.lanes = c.link_width as u8;
        ck.rp = true;
        ck.bp = cfg.bp == 2;
        if cfg.bp == 2 {
            ck.bp_role = Some(pcie4_axis::bypass::Role::Dn);
            ck.bp_strip = cfg.strip_ecrc;
        }
        ck.cpl_hdr_depth = match cfg.mode {
            ptile_axis::Mode::X16 => 1144,
            ptile_axis::Mode::X8 => 572,
            ptile_axis::Mode::X4 => 286,
        };
        ck.credit_slack = [0, 0];
        ck.infinite_cpl = true;
        let mail = core.host_mail().clone();
        let mut rpcfg = RpCfg::new(cfg.port);
        rpcfg.explicit_chg = true;
        if cfg.hot_plug {
            rpcfg.enable_slot(cfg.port);
        }
        let mut p = RpCore {
            br: Bridge::new(c, core)?,
            mail,
            dev: RpDevice::new(cfg.port),
            rpcfg,
            lite: crate::bp::LiteCfg::new(crate::bp::P_ERR_STATUS, crate::bp::P_ERR_EN).downstream(),
            bpx: crate::bpf::BpRx::new(crate::bpf::BpCfg { role: pcie4_axis::bypass::Role::Dn, strip: cfg.strip_ecrc, fault: cfg.bp_fault, serr_cycles: 1 }),
            probes: crate::bpf::Probes::new(pcie4_axis::bypass::Role::Dn, cfg.strip_ecrc),
            retrain_left: 0,
            link_resets: 0,
            was_disabled: false,
            probes_end: None,
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: ptile_axis::Unpacker::for_mode(cfg.mode, true),
            packer: Packer::new(cfg.mode),
            cdts: CdtsModel::default(),
            cons: [[0; 4]; 3],
            tx_lim: partner_credits(cfg.port, cfg.small_credits),
            tx_back: VecDeque::new(),
            tx_pend: VecDeque::new(),
            cyc: 0,
            rx_hist: VecDeque::new(),
            last: PtileOut::idle(cfg.mode),
            release: None,
            dl_obs: (0, 0, 0),
            rc_state: None,
            rc_wait_left: 0,
            irq_hp: false,
            irq_aer: false,
            seg1_tx: 0,
            seg1_rx: 0,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            finished: false,
            cfg,
        };
        p.br.trace = p.cfg.trace;
        p.br.tag = "PTILE-TRACE";
        Ok(p)
    }

    fn violation(&mut self, v: &ptile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("PTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("PTILE-CHK {}", v.rule))
    }

    /// `tl_cfg_ctl_o` for address `add` (guide Tbl 74) from the Root Port's own configuration space.
    fn tl_value(&self, add: u8, o: &Outputs) -> u16 {
        let w = |off: usize| self.rpcfg.word(off);
        let (cmd, devctl) = (w(0x04), w(0x68));
        let bit = |v: u32, i: u32| u16::from(v >> i & 1 != 0);
        match add {
            0x00 => {
                bit(cmd, 1) << 15 | bit(cmd, 6) << 13 | bit(cmd, 8) << 12 | bit(devctl, 2) << 11 | bit(devctl, 1) << 10 | bit(devctl, 0) << 9 | bit(devctl, 3) << 8
                    | bit(cmd, 2) << 7 | bit(devctl, 8) << 6 | ((devctl >> 12 & 7) as u16) << 3 | (devctl >> 5 & 7) as u16
            }
            0x01 => u16::from(self.rpcfg.sec_bus()) | bit(devctl, 11) << 14 | bit(devctl, 4) << 13,
            0x02 => bit(cmd, 10) << 13 | bit(w(0x70), 3) << 14,
            0x05 => (1u16 << o.speed.min(3)) << 12,
            0x18 => 0x30,
            0x1c => 0x0100 | (1u16 << o.neg_width.min(4)),
            _ => 0,
        }
    }

    fn mps_mrrs(&self) -> (u64, u64) {
        let dc = self.br.core().cfg_word(0x68);
        (128u64 << (dc >> 5 & 7).min(5), 128u64 << (dc >> 12 & 7).min(5))
    }

    pub fn tick(&mut self, i: &PtileIn) -> PtileOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        let mode = self.cfg.mode;
        let (sec, (mb, ml)) = (self.rpcfg.sec_bus(), self.rpcfg.mem_window());
        // ---- the Avalon-ST checker on what is on the wires now
        if self.check.is_some() {
            let l = &self.last;
            let mut s = Sample::idle(mode);
            s.rx = l.rx.clone();
            s.rx_ready = i.rx_ready;
            s.tx = i.tx.clone();
            s.tx_ready = l.tx_ready;
            s.x_tx_ctl = i.x_tx_ctl && l.link_up;
            s.x_rx_ctl = i.x_rx_ctl && l.link_up;
            s.x_err = i.x_err && l.link_up;
            s.cdts_limit = l.cdts_limit;
            s.cdts_idx = l.cdts_idx;
            s.link_up = l.link_up;
            s.dl_up = l.dl_up;
            s.reset_n = l.reset_status_n;
            s.perst_n = i.sys_reset_n;
            s.ltssm = l.ltssm;
            s.tl_add = l.tl_add;
            s.tl_ctl = l.tl_ctl;
            s.tl_func = l.tl_func;
            s.dl_timer_update = l.dl_timer_update;
            s.err_valid = i.app_err_valid;
            s.rp_sec_bus = sec;
            s.rp_mem_base = mb;
            s.rp_mem_limit = ml;
            s.irq_src = u8::from(self.irq_hp) | u8::from(self.irq_aer) << 1;
            s.rc_write = i.rc_write;
            s.rc_wait = l.rc_wait;
            s.tx_par_bad = i.tx_par_bad && l.link_up;
            s.rx_par_err = i.rx_par_err;
            s.bp_arrivals = self.bpx.take_arrivals();
            s.serr = l.serr;
            s.bp_status = l.bp_status;
            s.rc_wr = (i.rc_write && !l.rc_wait).then_some((i.rc_addr, i.rc_wdata));
            let ck = self.check.as_mut().expect("checker");
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        if mode.segs() > 1 {
            self.seg1_tx += u64::from(i.tx.0[1].valid && i.tx.0[1].sop);
            self.seg1_rx += u64::from(self.last.rx.0[1].valid && self.last.rx.0[1].sop);
        }
        // ---- TLPs the application completed this edge go to the link through the tunnel
        let sent: Vec<Tlp> = match self.check.as_ref() {
            Some(ck) => ck.tx_done.clone(),
            None => {
                let mut u = std::mem::take(&mut self.tx_unpack);
                let v = u.push(&i.tx);
                self.tx_unpack = u;
                v
            }
        };
        for tl in sent {
            self.tx_tlps += 1;
            if self.cfg.trace {
                log.push(trace_line("PTILE-TRACE", self.cyc, "TX app", &tl, &[]));
            }
            if tl.err {
                continue;
            }
            if let Some((c, h, d)) = cost(tl.hdr[0], tl.data.len()) {
                self.cons[c][1] = self.cons[c][1].wrapping_add(h);
                self.cons[c][3] = self.cons[c][3].wrapping_add(d);
            }
            if self.cfg.bp == 0 {
                self.rpcfg.track_request(&tl.hdr);
            }
            self.tx_pend.push_back(cost(tl.hdr[0], tl.data.len()));
            self.mail.borrow_mut().rp.tx.push_back((tl.hdr.clone(), swap(&tl.data)));
        }
        // ---- what the link delivered to the root port goes to the application
        let arrived: Vec<(Vec<u32>, Vec<u32>)> = self.mail.borrow_mut().rp.rx.drain(..).collect();
        for (h, p) in arrived {
            if self.cfg.bp == 0 && !self.rpcfg.on_arrival(&h) {
                continue; // error messages, INTx, PME_TO_Ack and unexpected completions terminate in the Root Port (logged in its AER / interrupt registers)
            }
            if self.cfg.bp == 2 {
                // TLP Bypass: every TLP of the link goes through the receive filter of Appendix D
                if let Some(tl) = self.bpx.accept(&mut self.lite, h, swap(&p), pcie4_axis::bypass::Corr::None) {
                    self.rx_tlps += 1;
                    self.packer.push(&tl);
                }
                continue;
            }
            self.rx_tlps += 1;
            let tl = Tlp { hdr: h, data: swap(&p), ..Default::default() };
            self.packer.push(&tl);
        }
        if self.cfg.bp == 2 && self.cfg.bp_probes {
            if let Some(p) = self.probes.step(self.cyc, self.last.link_up, self.lite.err_en()) {
                if let Some(tl) = self.bpx.accept(&mut self.lite, p.hdr, p.body, p.mism) {
                    self.rx_tlps += 1;
                    self.packer.push(&tl);
                }
            }
        }
        // ---- the device behind the link
        let st = self.br.step_ex(i.sys_reset_n, false, Default::default(), 0, &mut log, &mut fatal);
        let mut o = st.out;
        // Retrain Link written back into Link Control: the link retrains (`RETRAIN_CYCLES`); Link Disable holds it down until it is cleared (the P-tile has no credit handshake to restart: the
        // cumulative limits of `tx_cdts_limit_o` go on)
        if self.cfg.bp == 2 {
            if self.lite.take_retrain() {
                self.retrain_left = crate::lite::RETRAIN_CYCLES;
                self.link_resets += 1;
            }
            if self.lite.link_disabled() {
                if !self.was_disabled {
                    self.link_resets += 1;
                }
                self.retrain_left = self.retrain_left.max(2);
            }
            self.was_disabled = self.lite.link_disabled();
        }
        self.retrain_left = self.retrain_left.saturating_sub(1);
        self.lite.set_training(if self.lite.link_disabled() { 0 } else { self.retrain_left });
        o.lnk_up = o.lnk_up && self.retrain_left == 0;
        self.lite.set_link(o.speed.min(4), o.neg_width, o.lnk_up);
        let mut cpl = Vec::new();
        for tl in st.rx {
            self.dev.on_tlp(&tl, &mut cpl);
        }
        // the link took the TLPs that left the tunnel's queue: their credits come back one round trip later
        let queued = self.mail.borrow().rp.tx.len();
        while self.tx_pend.len() > queued {
            if let Some(Some((c, h, d))) = self.tx_pend.pop_front() {
                self.tx_back.push_back((self.cyc + CREDIT_RTT, c, h, d));
            }
        }
        while self.tx_back.front().is_some_and(|b| b.0 <= self.cyc) {
            let (_, c, h, d) = self.tx_back.pop_front().expect("front");
            if self.tx_lim[c] != 0 {
                self.tx_lim[c] = self.tx_lim[c].wrapping_add(h);
            }
            if self.tx_lim[3 + c] != 0 {
                self.tx_lim[3 + c] = self.tx_lim[3 + c].wrapping_add(d);
            }
        }
        let (mps, mrrs) = self.mps_mrrs();
        let bme = self.br.core().cfg_word(0x04) & 4 != 0;
        let room = st.backlog < 16 && o.lnk_up;
        self.dev.step(mps, mrrs, bme, room);
        for tl in cpl.into_iter().chain(self.dev.out.drain(..)) {
            if let Err(e) = self.br.queue_tx(&tl, &mut log) {
                fatal.get_or_insert(format!("rp device: cannot send TLP {:08x?}: {e}", tl.hdr));
            }
        }
        // ---- RX: segments, throttled by the application's ready
        self.rx_hist.push_front(i.rx_ready);
        self.rx_hist.truncate(32);
        let lat = self.cfg.rx_lat.min(27) as usize;
        let allowed = self.rx_hist.get(lat.saturating_sub(1)).copied().unwrap_or(false) && o.lnk_up;
        let rx = self.packer.pop(if allowed { mode.segs() } else { 0 });
        // ---- TX ready, credits (infinite: the engines flow-control the link), configuration output, status
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = o.lnk_up && self.mail.borrow().rp.tx.len() < self.cfg.tx_backlog && !stalled;
        let l = self.tx_lim;
        self.cdts.set_engine([[l[0], self.cons[0][1], l[3], self.cons[0][3]], [l[1], self.cons[1][1], l[4], self.cons[1][3]], [l[2], self.cons[2][1], l[5], self.cons[2][3]]]);
        let (cdts_limit, cdts_idx) = self.cdts.step();
        self.rpcfg.set_link(o.speed, o.neg_width);
        self.rpcfg.step_hot(&i.hp, o.lnk_up);
        let irq = self.rpcfg.irq_src();
        self.irq_hp = irq.hot_plug;
        self.irq_aer = irq.aer;
        let sweep = self.cyc % 0x1e;
        let (tl_add, tl_func) = (sweep as u8, 0u8);
        let tl_ctl = self.tl_value(tl_add, &o);
        let obs = ((self.rpcfg.word(0x68) >> 5 & 7) as u8, o.speed, o.neg_width);
        let dl_timer_update = obs != self.dl_obs;
        self.dl_obs = obs;
        // ---- Hard IP reconfiguration: the Root Port's configuration space, one byte per access, not pipelined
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
                if self.cfg.bp != 0 {
                    self.lite.write(i.rc_addr, i.rc_wdata);
                } else {
                    self.rpcfg.write(i.rc_addr, i.rc_wdata);
                }
            } else if self.rc_state.is_none() && !rc_valid {
                let b = if self.cfg.bp != 0 { self.lite.read(i.rc_addr) } else { self.rpcfg.read(i.rc_addr) };
                self.rc_state = Some((RC_LATENCY, b));
            }
            self.rc_wait_left = RC_WAIT;
            rc_wait = true;
        }
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        // TL Bypass Downstream: the run ends once the probes of the receive filter are all sent (they take longer than the application's own test)
        if self.cfg.bp == 2 && self.cfg.bp_probes && self.probes.done() && self.packer.is_empty() {
            self.probes_end.get_or_insert(self.cyc);
        }
        let probes_over = !(self.cfg.bp == 2 && self.cfg.bp_probes) || self.probes_end.is_some_and(|c| self.cyc >= c + 16);
        let done = if !probes_over { None } else { self.dev.done.map(|(e, _)| e == 0) };
        let mut res = PtileOut {
            rx,
            tx_ready,
            cdts_limit,
            cdts_idx,
            link_up: o.lnk_up,
            dl_up: o.lnk_up,
            ltssm: if o.lnk_up { 0x11 } else if o.phy_link_status == 0 { 0 } else { 1 },
            reset_status_n,
            tl_add,
            tl_ctl,
            tl_func,
            dl_timer_update,
            pm_state: 0,
            pm_dstate: 1,
            rc_data,
            rc_valid,
            rc_wait,
            int_status: irq.any(),
            serr: self.bpx.serr_level(),
            bp_status: self.lite.status(),
            log,
            done,
            fatal,
            ..PtileOut::idle(mode)
        };
        if let Some(d) = done {
            if !self.finished {
                self.finished = true;
                let (errs, checks) = self.dev.done.unwrap_or((0, 0));
                if self.cfg.bp != 0 {
                    res.log.push(format!(
                        "PTILE: TLP Bypass Downstream: {} TLP(s) from the application sent as they are, {} to it, link downs by Link Control {}, byte parity {}",
                        self.tx_tlps,
                        self.rx_tlps,
                        self.link_resets,
                        if self.cfg.parity { "on" } else { "off" }
                    ));
                    res.log.push(self.bpx.summary("PTILE"));
                    res.log.push(format!(
                        "PTILE: TLP Bypass probes (Dn port): {} of {} sent, TLPBYPASS_ERR_EN windows: malformed {} ECRC {}, hip_reconfig writes {}",
                        self.probes.sent, self.probes.total, self.probes.windows[0], self.probes.windows[1], self.lite.writes
                    ));
                } else {
                res.log.push(format!(
                    "PTILE: Root Port: error messages received ERR_COR {} ERR_NONFATAL {} ERR_FATAL {}, hot plug interface {}, byte parity {}, {} TX TLP(s) and {} RX TLP(s) started in segment 1 ({} segments)",
                    self.rpcfg.err_rx[0],
                    self.rpcfg.err_rx[1],
                    self.rpcfg.err_rx[2],
                    if self.cfg.hot_plug { "on" } else { "off" },
                    if self.cfg.parity { "on" } else { "off" },
                    self.seg1_tx,
                    self.seg1_rx,
                    mode.segs()
                ));
                }
                res.log.push(format!(
                    "PCIE4: {} (rp_ref: {checks} checks, {errs} error(s); device: {} PIO reads, {} PIO writes, {} DMA reads, {} DMA writes, {} interrupt(s))",
                    if d { "PASS" } else { "FAIL" },
                    self.dev.pio_reads,
                    self.dev.pio_writes,
                    self.dev.dma_reads,
                    self.dev.dma_writes,
                    self.dev.irqs
                ));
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
                        "PTILE-CHK: {} ({} cycles, {} rules, {} violation(s), {} TLPs from the application, {} to it)",
                        if n == 0 { "PASS" } else { "FAIL" },
                        self.cyc,
                        ptile_axis::check::RULES.len(),
                        n,
                        self.tx_tlps,
                        self.rx_tlps
                    ));
                    if n != 0 {
                        res.fatal.get_or_insert("PTILE-CHK: violations".to_string());
                    }
                }
            } else {
                res.done = None;
            }
        }
        let _: Cycle = res.rx.clone();
        self.last = res.clone();
        res
    }
}
