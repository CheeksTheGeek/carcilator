// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SDIO 3.00 rule checker ([`SdioChecker`]): the rules `SDX-S1 .. SDX-S20` over the decoded bus events: CCCR and R4 / R5 content,
//! CMD5 / CMD52 / CMD53 argument fields, CIS validation of the bytes the host read, interrupts on DAT1, register access time, I/O
//! abort and suspend. Omissions of the simplified specification (the exact Interrupt Period, interrupt clear timing, read wait, resume
//! sequence) are listed in `docs/ref/sdx/README.md`; the 16-clock interrupt clear limit is "defined here".

use crate::cis;
use crate::dec::{Decoder, Dir, Ev};
use crate::link::{BusMon, Mon};
use crate::mutation::{lim, rule_off};
use crate::rules::Rule;
use crate::wire::*;
use periph::Violation;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
struct Cmd {
    idx: u8,
    arg: u32,
    t: Ps,
}

pub struct SdioChecker {
    /// SDIO revision code the bus is held to (CCCR 00h coding: 0 = 1.00, 1 = 1.10, 3 = 2.00, 4 = 3.00); IORx timeouts exist from 1.10.
    pub rev: u8,
    pub dec: Decoder,
    pub v: Vec<Violation<Rule>>,
    cur: Option<Cmd>,
    last: Option<Cmd>,
    nfunc: u8,
    c_seen: bool,
    smb: Option<bool>,
    shadow: BTreeMap<u32, u8>,
    ptr: [Option<u32>; 8],
    ptr_bytes: [[Option<u8>; 3]; 8],
    validated: [bool; 8],
    timeout: [Option<u16>; 8],
    ioe: u8,
    ioe_at: [Option<Ps>; 8],
    ien: u8,
    rz02: bool,
    rz04: bool,
    // interrupts
    irq_open: bool,
    irq_acc: bool,
    clear_edges: Option<u64>,
    // transfers
    xfer: Option<(u8, bool, bool, u32, u32)>, // function, read, fixed, address, offset
    fs: u8,
    br_req: Option<u8>,
    halted_at: Option<(Rule, Ps)>,
    rd_deadline: Option<Ps>,
    busy_check: bool,
    busy_reported: bool,
    trace: bool,
}

impl Default for SdioChecker {
    fn default() -> SdioChecker {
        SdioChecker::new()
    }
}

fn bit(v: u32, n: u32) -> bool {
    v >> n & 1 != 0
}

impl SdioChecker {
    pub fn new() -> SdioChecker {
        SdioChecker {
            rev: 4,
            dec: Decoder::new(),
            v: Vec::new(),
            cur: None,
            last: None,
            nfunc: 7,
            c_seen: false,
            smb: None,
            shadow: BTreeMap::new(),
            ptr: [None; 8],
            ptr_bytes: [[None; 3]; 8],
            validated: [false; 8],
            timeout: [None; 8],
            ioe: 0,
            ioe_at: [None; 8],
            ien: 0,
            rz02: false,
            rz04: false,
            irq_open: false,
            irq_acc: false,
            clear_edges: None,
            xfer: None,
            fs: 0,
            br_req: None,
            halted_at: None,
            rd_deadline: None,
            busy_check: false,
            busy_reported: false,
            trace: std::env::var_os("SDX_TRACE_EV").is_some(),
        }
    }

    fn viol(&mut self, rule: Rule, t: Ps, msg: String) {
        if rule_off(rule.id()) || (rule == Rule::IorTimeout && self.rev < 1) {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn tick(&mut self, t: Ps) {
        if let Some(since) = self.rd_deadline
            && t.saturating_sub(since) > lim("access", 1_000_000_000_000) {
                self.rd_deadline = None;
                self.viol(Rule::AccessTime, t, format!("no CMD53 read data {} ps after the command", t - since));
            }
        if self.busy_check && !self.busy_reported
            && let Some(b) = self.dec.busy_since
                && t.saturating_sub(b) > lim("access_busy", 1_000_000_000_000) {
                    self.busy_reported = true;
                    self.viol(Rule::AccessTime, t, "busy of a CMD53 write for more than 1 s".into());
                }
        if let Some(e) = self.clear_edges
            && self.irq_open && self.dec.edges.saturating_sub(e) > lim("irq_clear", 16) {
                self.clear_edges = None;
                self.viol(Rule::IntClear, t, "DAT1 still low after INTx read 0".into());
            }
    }

    pub fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        let mut out = Vec::new();
        self.dec.eval(t, bus, h, c, &mut out);
        for ev in out {
            self.on(ev);
        }
        self.tick(t);
    }

    pub fn on(&mut self, ev: Ev) {
        if self.trace {
            eprintln!("EV {ev:?}");
        }
        match ev {
            Ev::Cmd { t, idx, arg, app: false, crc_ok: true, .. } => self.on_cmd(t, idx, arg),
            Ev::Cmd { .. } => {}
            Ev::Resp { t0, t1, kind, arg, .. } => self.on_resp(t0, t1, kind, arg),
            Ev::NoResp { .. } => {
                self.last = self.cur.take();
            }
            Ev::Block { t0, dir, data, .. } => self.on_block(t0, dir, &data),
            Ev::Busy { t0, t1 } => {
                if self.busy_check && !self.busy_reported && t1.saturating_sub(t0) > lim("access_busy", 1_000_000_000_000) {
                    self.viol(Rule::AccessTime, t1, format!("CMD53 write busy {} ps", t1 - t0));
                }
                self.busy_reported = false;
            }
            Ev::Irq { t, low } => {
                if low {
                    if !(self.ien & 1 != 0 && self.ien & 0xfe != 0) {
                        self.viol(Rule::IntEnable, t, format!("interrupt signalled with IEN = {:#04x}", self.ien));
                    }
                    self.irq_open = true;
                    self.irq_acc = false;
                } else {
                    if self.irq_open && !self.irq_acc {
                        self.viol(Rule::IntHeld, t, "DAT1 released with no host access since the interrupt".into());
                    }
                    self.irq_open = false;
                    self.clear_edges = None;
                }
            }
            Ev::BusyStart { .. } | Ev::CrcSt { .. } | Ev::NoCrcSt { .. } => {}
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ commands

    fn on_cmd(&mut self, t: Ps, idx: u8, arg: u32) {
        let c = Cmd { idx, arg, t };
        match idx {
            0 => self.reset(),
            5 => {
                if arg >> 25 != 0 {
                    self.viol(Rule::Cmd5Fields, t, format!("CMD5 argument {arg:#x} has stuff bits set"));
                }
            }
            52 => {
                let (rw, f) = (bit(arg, 31), (arg >> 28) & 7);
                if bit(arg, 26) || bit(arg, 8) || (!rw && arg & 0xff != 0) {
                    self.viol(Rule::Cmd52Fields, t, format!("CMD52 argument {arg:#x}: stuff bits set"));
                }
                if f >= 1 || (rw && (arg >> 9) & 0x1ffff == 4) {
                    self.irq_acc = true;
                }
                if rw && f == 0 && (arg >> 9) & 0x1ffff == 4 {
                    // the enable registers act from the end of the command (the interrupt may rise before the R5 is complete)
                    self.ien = arg as u8;
                }
            }
            53 => {
                let f = ((arg >> 28) & 7) as usize;
                let block = bit(arg, 27);
                if block && (self.smb == Some(false) || self.dec.ctx.sdio_blk[f] == 0) {
                    self.viol(Rule::Cmd53Block, t, format!("CMD53 block mode for function {f}: SMB {:?}, block size {}", self.smb, self.dec.ctx.sdio_blk[f]));
                }
                if f >= 1 {
                    self.irq_acc = true;
                }
                self.xfer = Some((f as u8, !bit(arg, 31), !bit(arg, 26), (arg >> 9) & 0x1ffff, 0));
                self.halted_at = None;
                self.rd_deadline = None;
            }
            _ => {}
        }
        self.cur = Some(c);
    }

    fn reset(&mut self) {
        self.c_seen = false;
        self.ioe = 0;
        self.ien = 0;
        self.ioe_at = [None; 8];
        self.xfer = None;
        self.halted_at = None;
        self.br_req = None;
        self.dec.ctx.wide = false;
    }

    // ------------------------------------------------------------------------------------------------------------------ responses

    fn on_resp(&mut self, t0: Ps, t1: Ps, kind: RespKind, arg: u32) {
        let Some(c) = self.cur.take() else { return };
        self.last = Some(c);
        match kind {
            RespKind::R4 if c.idx == 5 => {
                if (arg >> 25) & 3 != 0 || arg & 0xff != 0 || (self.c_seen && !bit(arg, 31)) {
                    self.viol(Rule::R4Fields, t0, format!("R4 {arg:#x}: stuff / reserved bits or C dropped"));
                }
                self.c_seen |= bit(arg, 31);
                self.nfunc = ((arg >> 28) & 7) as u8;
            }
            RespKind::R5 if matches!(c.idx, 52 | 53) => self.on_r5(&c, t0, t1, arg),
            _ => {}
        }
    }

    fn on_r5(&mut self, c: &Cmd, t0: Ps, t1: Ps, arg: u32) {
        let (flags, data) = ((arg >> 8) as u8, arg as u8);
        if arg >> 16 != 0 || flags & 4 != 0 || (c.idx == 53 && data != 0) {
            self.viol(Rule::R5Flags, t0, format!("R5 {arg:#x}: stuff bits / RFU flag / CMD53 data set"));
        }
        let f = ((c.arg >> 28) & 7) as u8;
        if f > self.nfunc && flags & 2 == 0 {
            self.viol(Rule::FnError, t0, format!("function {f} of {} answered without FUNCTION_NUMBER", self.nfunc));
        }
        if f > self.nfunc {
            return;
        }
        if c.idx == 53 {
            if !bit(c.arg, 31) {
                self.rd_deadline = Some(c.t);
            } else {
                self.busy_check = true;
            }
            return;
        }
        let (rw, raw, addr, wdata) = (bit(c.arg, 31), bit(c.arg, 27), (c.arg >> 9) & 0x1ffff, c.arg as u8);
        if rw && !raw && data != wdata {
            self.viol(Rule::R5Raw, t0, format!("write {wdata:#04x} (RAW = 0) answered with {data:#04x}"));
        }
        if f != 0 {
            return;
        }
        if rw {
            self.on_reg_write(addr, wdata, t1);
        } else {
            self.on_reg_read(addr, data, t0, t1);
        }
    }

    fn on_reg_read(&mut self, addr: u32, v: u8, t0: Ps, t1: Ps) {
        let unimpl = !(((1u16 << (self.nfunc.min(7) + 1)) - 1) as u8);
        let rfu: u8 = match addr {
            0x01 => 0xF0,
            0x02 | 0x03 | 0x05 => 0x01 | unimpl,
            0x04 => unimpl,
            0x07 => 0x18,
            0x0C => 0xFC,
            0x0D => 0x70,
            0x12 => 0xFC,
            0x13 => 0xF0,
            0x14 => 0xF8,
            0x15 => 0xC8,
            0x16 => 0xFC,
            0x17..=0xEF => 0xFF,
            _ => 0,
        };
        if v & rfu != 0 {
            self.viol(Rule::RfuReadZero, t0, format!("CCCR {addr:#04x} reads {v:#04x} with reserved bits {:#04x} set", v & rfu));
        }
        match addr {
            0x00 => {
                if (v & 0xf) > 3 || (v >> 4) > 4 {
                    self.viol(Rule::CccrVersions, t0, format!("CCCR 00h = {v:#04x}"));
                }
                self.rev = (v >> 4).min(4);
            }
            0x01 => {
                if v >> 4 != 0 || (v & 0xf) > 3 {
                    self.viol(Rule::CccrVersions, t0, format!("CCCR 01h = {v:#04x}"));
                }
            }
            0x02 | 0x04 => {
                let flag = if addr == 2 { &mut self.rz02 } else { &mut self.rz04 };
                if std::mem::take(flag) && v & !rfu != 0 {
                    self.viol(Rule::ResetZero, t0, format!("CCCR {addr:#04x} reads {v:#04x} after the I/O card reset"));
                }
            }
            0x03 => {
                for f in 1..8usize {
                    if let Some(at) = self.ioe_at[f] {
                        if v >> f & 1 != 0 {
                            self.ioe_at[f] = None;
                        } else if let Some(to) = self.timeout[f]
                            && t0.saturating_sub(at) > lim("ior", 10_000_000_000) * u64::from(to) {
                                self.ioe_at[f] = None;
                                self.viol(Rule::IorTimeout, t0, format!("IOR{f} not set {} ps after IOE{f} (timeout {to} x 10 ms)", t0 - at));
                            }
                    }
                }
            }
            0x05 => {
                if v & 0xfe == 0 && self.irq_open {
                    self.clear_edges = Some(self.dec.edges);
                }
            }
            0x08 => self.smb = Some(v & 2 != 0),
            0x09..=0x0B => self.ptr_byte(0, addr - 9, v),
            0x0C => self.on_bus_status(v, t1),
            0x100..=0x7FF if (addr & 0xff) >= 9 && (addr & 0xff) <= 0x0B => self.ptr_byte((addr >> 8) as usize, (addr & 0xff) - 9, v),
            cis::CIS_LO..=cis::CIS_HI => {
                self.shadow.insert(addr, v);
                self.try_cis(t0);
            }
            _ => {}
        }
    }

    fn on_reg_write(&mut self, addr: u32, v: u8, t1: Ps) {
        match addr {
            0x02 => {
                for f in 1..8usize {
                    if v >> f & 1 != 0 && self.ioe >> f & 1 == 0 {
                        self.ioe_at[f] = Some(t1);
                    }
                    if v >> f & 1 == 0 {
                        self.ioe_at[f] = None;
                    }
                }
                self.ioe = v;
                self.rz02 = false;
            }
            0x04 => {
                self.ien = v;
                self.rz04 = false;
                self.irq_acc = true;
            }
            0x06 => {
                if v & 8 != 0 {
                    self.reset();
                    self.rz02 = true;
                    self.rz04 = true;
                } else if let Some((f, ..)) = self.xfer
                    && f == v & 7 {
                        self.halted_at = Some((Rule::AbortHalt, t1));
                    }
            }
            0x07 => self.dec.ctx.wide = v & 3 == 2,
            0x0C => {
                if v & 2 != 0 {
                    self.br_req = Some(self.fs);
                }
            }
            0x0D => self.fs = v & 0xf,
            0x10 | 0x11 => {
                let b = &mut self.dec.ctx.sdio_blk[0];
                *b = if addr == 0x10 { *b & 0xff00 | u16::from(v) } else { *b & 0x00ff | u16::from(v) << 8 };
            }
            0x100..=0x7FF if matches!(addr & 0xff, 0x10 | 0x11) => {
                let n = ((addr >> 8) & 7) as usize;
                let b = &mut self.dec.ctx.sdio_blk[n];
                *b = if addr & 0xff == 0x10 { *b & 0xff00 | u16::from(v) } else { *b & 0x00ff | u16::from(v) << 8 };
            }
            _ => {}
        }
    }

    fn on_bus_status(&mut self, v: u8, t1: Ps) {
        let Some(sel) = self.br_req else { return };
        let (bs, br) = (v & 1 != 0, v & 2 != 0);
        if sel == 0 {
            if !bs {
                self.viol(Rule::Fn0Suspend, t1, "BS cleared for a bus release request of function 0".into());
            }
            self.br_req = None;
        } else if !bs && !br {
            if self.xfer.is_some_and(|x| x.0 == sel) {
                self.halted_at = Some((Rule::SuspendHalt, t1));
            }
            self.br_req = None;
        } else if bs && !br {
            self.br_req = None;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ CIS

    fn ptr_byte(&mut self, slot: usize, i: u32, v: u8) {
        if slot > 7 {
            return;
        }
        self.ptr_bytes[slot][i as usize] = Some(v);
        if let [Some(a), Some(b), Some(c)] = self.ptr_bytes[slot] {
            let p = u32::from(a) | u32::from(b) << 8 | u32::from(c) << 16;
            if self.ptr[slot] != Some(p) {
                self.ptr[slot] = Some(p);
                self.validated[slot] = false;
            }
        }
    }

    fn try_cis(&mut self, t: Ps) {
        for slot in 0..8usize {
            let Some(p) = self.ptr[slot] else { continue };
            if self.validated[slot] {
                continue;
            }
            let kind = if slot == 0 { cis::Kind::Common } else { cis::Kind::Func };
            let shadow = &self.shadow;
            let res = cis::walk(&|a| shadow.get(&a).copied(), p, kind, self.rev);
            match res {
                cis::Res::Incomplete => {}
                cis::Res::Ok(info) => {
                    self.validated[slot] = true;
                    self.timeout[slot] = info.enable_timeout;
                }
                cis::Res::Chain(m) => {
                    self.validated[slot] = true;
                    self.viol(Rule::CisChain, t, m);
                }
                cis::Res::Tuples(m) => {
                    self.validated[slot] = true;
                    self.viol(Rule::CisTuples, t, m);
                }
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ data

    fn on_block(&mut self, t0: Ps, dir: Dir, data: &[u8]) {
        // the data of the last CMD53 (a background read keeps streaming while other commands are issued)
        if self.xfer.is_none() {
            return;
        }
        if dir == Dir::Rd {
            if self.rd_deadline.take().is_some_and(|since| t0.saturating_sub(since) > lim("access", 1_000_000_000_000)) {
                self.viol(Rule::AccessTime, t0, "CMD53 read data later than 1 s after the command".into());
            }
            if let Some((rule, th)) = self.halted_at
                && t0 > th {
                    self.halted_at = None;
                    self.viol(rule, t0, format!("a data block started at {t0} ps after the transfer was halted at {th} ps"));
                }
            if let Some((f, true, fixed, addr, off)) = self.xfer
                && f == 0 && !fixed {
                    for (i, &b) in data.iter().enumerate() {
                        self.shadow.insert(addr + off + i as u32, b);
                    }
                    self.xfer = Some((f, true, fixed, addr, off + data.len() as u32));
                    self.try_cis(t0);
                }
        }
    }
}

impl Mon for SdioChecker {
    fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        SdioChecker::eval(self, t, bus, h, c);
    }
}

impl BusMon for SdioChecker {
    fn take(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.v)
    }
}
