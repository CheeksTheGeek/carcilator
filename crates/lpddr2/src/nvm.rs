// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR2-N software interface: the Overlay Window (JESD209-2F 4). Register map Table 23, command codes Table 35, status
//! register Table 32, block locking 4.7.1-4.7.3. Vendor-specific values are `NvmOptions` ("defined here").

use crate::config::NvmOptions;
use crate::memory::Memory;
use crate::rules::Rule;
use std::collections::HashSet;

pub const OFF_CMD_CODE: u32 = 0x080;
pub const OFF_CMD_DATA: u32 = 0x084;
pub const OFF_CMD_ADDR: u32 = 0x088;
pub const OFF_MULTI: u32 = 0x090;
pub const OFF_EXEC: u32 = 0x0C0;
pub const OFF_SUSPEND: u32 = 0x0C8;
pub const OFF_ABORT: u32 = 0x0CA;
pub const OFF_STATUS: u32 = 0x0CC;

/// Command codes of Table 35.
pub const CMD_NOP: u16 = 0x0000;
pub const CMD_PROGRAM: u16 = 0x0041;
pub const CMD_PROGRAM_ALT: u16 = 0x0040;
pub const CMD_OVERWRITE: u16 = 0x0042;
pub const CMD_BUF_PROGRAM: u16 = 0x00E9;
pub const CMD_BUF_OVERWRITE: u16 = 0x00EA;
pub const CMD_ERASE: u16 = 0x0020;
pub const CMD_LOCK: u16 = 0x0061;
pub const CMD_UNLOCK: u16 = 0x0062;
pub const CMD_LOCKDOWN: u16 = 0x0063;
pub const CMD_RESUME: u16 = 0x00D0;

/// Status register bits (Table 32).
pub const SR_DRB: u16 = 0x80;
pub const SR_ESSB: u16 = 0x40;
pub const SR_ESB: u16 = 0x20;
pub const SR_PSB: u16 = 0x10;
pub const SR_VSESB: u16 = 0x08;
pub const SR_PSSB: u16 = 0x04;
pub const SR_BLSB: u16 = 0x02;
const SR_W1C: u16 = 0x0300 | SR_ESB | SR_PSB | SR_VSESB | SR_BLSB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpKind {
    Program,
    Erase,
    Lock,
}

#[derive(Clone, Debug)]
struct Op {
    kind: OpKind,
    code: u16,
    end_t: u64,
    /// Remaining time while suspended.
    remaining: u64,
    suspended: bool,
    addr: u64,
    len: u64,
    data: Vec<u8>,
    first_block: u64,
    last_block: u64,
}

/// The overlay window state of one NVM device.
pub struct Overlay {
    opt: NvmOptions,
    shadow: [u8; 256],
    pbuf: Vec<u8>,
    status: u16,
    op: Option<Op>,
    /// Blocks unlocked by Block Unlock (everything is locked after power-up / reset).
    unlocked: HashSet<u64>,
    /// Blocks locked down (survive the MRW Reset, cleared by power cycling only: 4.7.3).
    lockdown: HashSet<u64>,
    /// Reads / writes that could not be applied (informational counters).
    pub ignored_writes: u64,
}

impl Overlay {
    pub fn new(opt: &NvmOptions) -> Overlay {
        let mut o = Overlay {
            opt: opt.clone(),
            shadow: [0; 256],
            pbuf: vec![0; opt.pbuf_size as usize],
            status: SR_DRB,
            op: None,
            unlocked: HashSet::new(),
            lockdown: HashSet::new(),
            ignored_writes: 0,
        };
        o.reset();
        o
    }

    /// Device Auto-Initialization: registers to their default values, embedded operations end, all blocks locked
    /// (4.7.1; lock-down is kept), the status register reads ready.
    pub fn reset(&mut self) {
        self.shadow = [0; 256];
        self.op = None;
        self.status = SR_DRB;
        self.unlocked.clear();
    }

    pub fn busy(&self) -> bool {
        self.op.as_ref().is_some_and(|o| !o.suspended)
    }

    pub fn status(&self) -> u16 {
        let mut s = self.status & !SR_DRB;
        if !self.busy() {
            s |= SR_DRB;
        }
        s
    }

    fn word(&self, off: u32) -> u16 {
        self.shadow[off as usize] as u16 | (self.shadow[off as usize + 1] as u16) << 8
    }
    fn dword(&self, off: u32) -> u32 {
        self.word(off) as u32 | (self.word(off + 2) as u32) << 16
    }

    /// The value of the byte at overlay offset `off`: (value, unknown mask).
    pub fn read_byte(&self, off: u32) -> (u8, u8) {
        let o = &self.opt;
        let w = |v: u16, off: u32| -> (u8, u8) { (if off & 1 == 0 { v as u8 } else { (v >> 8) as u8 }, 0) };
        match off {
            0x00..=0x01 => w(b'P' as u16, off),
            0x02..=0x03 => w(b'F' as u16, off),
            0x04..=0x05 => w(b'O' as u16, off),
            0x06..=0x07 => w(b'W' as u16, off),
            0x08..=0x09 => w(0x20, off),
            0x0A..=0x0B => w(o.ow_revision, off),
            0x0C..=0x0D => w(o.ow_size, off),
            0x10..=0x11 => w(o.pbuf_offset, off),
            0x12..=0x13 => w(o.pbuf_size, off),
            0x20..=0x21 => w(o.mfr_id, off),
            0x22..=0x23 => w(o.dev_id, off),
            // write-only / reserved: indeterminate
            0x80..=0x83 | 0x8C..=0x8F | 0xC0..=0xC1 | 0x3E..=0x3F => (0, 0xFF),
            0x84..=0x87 | 0x88..=0x8B | 0x90..=0x93 => (self.shadow[off as usize], 0),
            0xC8..=0xCB => {
                // suspend / abort registers read 0x0001 only while the request is being served: the model serves at once
                (0, 0)
            }
            0xCC | 0xCD => {
                let s = self.status();
                let byte = if off == 0xCC { s as u8 } else { (s >> 8) as u8 };
                // bits invalid while DRB = 0 (Table 32): 1, 2, 3, 4, 5, 6 (low byte) and 8, 9 (high byte)
                let unk = if self.busy() { if off == 0xCC { 0x7E } else { 0x03 } } else { 0 };
                (byte & !unk, unk)
            }
            _ => {
                let p0 = o.pbuf_offset as u32;
                if off >= p0 && off < p0 + o.pbuf_size as u32 {
                    (self.pbuf[(off - p0) as usize], 0)
                } else if off < 0x100 || off >= p0 + o.pbuf_size as u32 {
                    (0, 0xFF) // reserved / vendor: indeterminate
                } else {
                    (0, 0xFF)
                }
            }
        }
    }

    /// A write of one byte to overlay offset `off` (byte lane data of a write burst). Returns rule violations.
    pub fn write_byte(&mut self, off: u32, val: u8, t_ps: u64, mem: &mut Memory) -> Vec<(Rule, String)> {
        let mut v = Vec::new();
        let writable = matches!(off, 0x80..=0x81 | 0x84..=0x8B | 0x90..=0x93 | 0xC0..=0xC1 | 0xC8..=0xCD);
        let p0 = self.opt.pbuf_offset as u32;
        let in_pbuf = off >= p0 && off < p0 + self.opt.pbuf_size as u32;
        if self.busy() && !matches!(off, 0xC8..=0xCB) {
            v.push((Rule::ow_busy, format!("write to overlay offset {off:#05x} while the device is busy (DRB = 0)")));
            self.ignored_writes += 1;
            return v;
        }
        if in_pbuf {
            self.pbuf[(off - p0) as usize] = val;
            return v;
        }
        if !writable {
            let ro = off < 0x40 || matches!(off, 0x00..=0x23);
            if val != 0 && !ro {
                v.push((Rule::ow_state, format!("non-zero write to reserved overlay offset {off:#05x}")));
            }
            self.ignored_writes += 1;
            return v;
        }
        match off {
            0xC8..=0xCB => {
                self.shadow[off as usize] = val;
                // the register is complete with its second byte
                if off == 0xC9 || off == 0xCB {
                    let base = off - 1;
                    let w = self.word(base);
                    self.shadow[base as usize] = 0;
                    self.shadow[off as usize] = 0;
                    if w == 0 {
                        return v;
                    }
                    if w != 1 {
                        v.push((Rule::ow_command, format!("only 0x0001 may be written to the {} register, got {w:#06x}", if base == OFF_SUSPEND { "Suspend" } else { "Abort" })));
                        return v;
                    }
                    if base == OFF_SUSPEND { self.suspend(t_ps) } else { self.abort(mem) }
                }
            }
            0xCC | 0xCD => {
                // write-one-to-clear
                let mask = if off == 0xCC { val as u16 } else { (val as u16) << 8 };
                self.status &= !(mask & SR_W1C);
            }
            0xC0 | 0xC1 => {
                self.shadow[off as usize] = val;
                if off == 0xC1 {
                    let w = self.word(OFF_EXEC);
                    self.shadow[0xC0] = 0;
                    self.shadow[0xC1] = 0;
                    if w == 1 {
                        v.extend(self.execute(t_ps, mem));
                    } else if w != 0 {
                        v.push((Rule::ow_command, format!("only 0x0001 may be written to the Command Execute register, got {w:#06x}")));
                    }
                }
            }
            _ => self.shadow[off as usize] = val,
        }
        v
    }

    fn block(&self, addr: u64) -> u64 {
        addr / self.opt.block_bytes as u64
    }
    fn is_locked(&self, blk: u64) -> bool {
        self.lockdown.contains(&blk) || !self.unlocked.contains(&blk)
    }

    fn seq_error(&mut self) {
        self.status |= SR_PSB | SR_ESB;
    }

    fn execute(&mut self, t_ps: u64, mem: &mut Memory) -> Vec<(Rule, String)> {
        let mut v = Vec::new();
        let code = self.word(OFF_CMD_CODE);
        let addr = self.dword(OFF_CMD_ADDR) as u64;
        let multi = self.dword(OFF_MULTI) as u64;
        let data = (self.dword(OFF_CMD_DATA) & 0xFFFF) as u16;
        let susp_kind = self.op.as_ref().filter(|o| o.suspended).map(|o| o.kind);
        let o = &self.opt;
        match code {
            CMD_NOP => {}
            CMD_PROGRAM | CMD_PROGRAM_ALT | CMD_OVERWRITE => {
                if addr & 1 != 0 || susp_kind == Some(OpKind::Program) {
                    self.seq_error();
                } else if self.is_locked(self.block(addr)) {
                    self.status |= SR_BLSB | SR_PSB;
                } else {
                    let end = t_ps + o.t_prog_word_ps;
                    self.op = Some(Op { kind: OpKind::Program, code, end_t: end, remaining: 0, suspended: false, addr, len: 2, data: data.to_le_bytes().to_vec(), first_block: 0, last_block: 0 });
                }
            }
            CMD_BUF_PROGRAM | CMD_BUF_OVERWRITE => {
                let n = o.pbuf_size as u64;
                let start = addr % n;
                if multi == 0 || start + multi > n || susp_kind == Some(OpKind::Program) {
                    self.seq_error();
                } else if (self.block(addr)..=self.block(addr + multi - 1)).any(|b| self.is_locked(b)) {
                    self.status |= SR_BLSB | SR_PSB;
                } else {
                    let buf = self.pbuf[start as usize..(start + multi) as usize].to_vec();
                    let end = t_ps + o.t_prog_buf_ps;
                    self.op = Some(Op { kind: OpKind::Program, code, end_t: end, remaining: 0, suspended: false, addr, len: multi, data: buf, first_block: 0, last_block: 0 });
                }
            }
            CMD_ERASE => {
                if susp_kind.is_some() {
                    self.seq_error();
                } else if self.is_locked(self.block(addr)) {
                    self.status |= SR_BLSB | SR_ESB;
                } else {
                    let end = t_ps + o.t_erase_ps;
                    let b = self.block(addr);
                    self.op = Some(Op { kind: OpKind::Erase, code, end_t: end, remaining: 0, suspended: false, addr: b * o.block_bytes as u64, len: o.block_bytes as u64, data: vec![], first_block: b, last_block: b });
                }
            }
            CMD_LOCK | CMD_UNLOCK | CMD_LOCKDOWN => {
                let (a, b) = (self.block(addr), self.block(multi));
                if a > b {
                    self.seq_error();
                } else {
                    let end = t_ps + o.t_lock_ps;
                    self.op = Some(Op { kind: OpKind::Lock, code, end_t: end, remaining: 0, suspended: false, addr: 0, len: 0, data: vec![], first_block: a, last_block: b });
                }
            }
            CMD_RESUME => {
                if let Some(op) = self.op.as_mut().filter(|op| op.suspended) {
                    op.suspended = false;
                    op.end_t = t_ps + op.remaining;
                    self.status &= !(SR_ESSB | SR_PSSB);
                }
            }
            c => {
                self.seq_error();
                v.push((Rule::ow_command, format!("{c:#06x} is not a command code of Table 35")));
            }
        }
        let _ = mem;
        // the Command Code register returns to its default after the command has been accepted (4.1.1.1)
        self.shadow[OFF_CMD_CODE as usize] = 0;
        self.shadow[OFF_CMD_CODE as usize + 1] = 0;
        v
    }

    fn suspend(&mut self, t_ps: u64) {
        if !self.opt.suspend {
            return;
        }
        if let Some(op) = self.op.as_mut()
            && !op.suspended
            && matches!(op.kind, OpKind::Program | OpKind::Erase)
        {
            op.remaining = op.end_t.saturating_sub(t_ps);
            op.suspended = true;
            self.status |= if op.kind == OpKind::Erase { SR_ESSB } else { SR_PSSB };
        }
    }

    fn abort(&mut self, mem: &mut Memory) {
        if !self.opt.abort {
            return;
        }
        if let Some(op) = self.op.take() {
            // data integrity is not guaranteed when an operation is aborted (4.7.4-4.7.8): the region becomes unknown
            match op.kind {
                OpKind::Program => {
                    for i in 0..op.len {
                        mem.lose(op.addr + i);
                    }
                    self.status |= SR_PSB;
                }
                OpKind::Erase => {
                    for i in 0..op.len {
                        mem.lose(op.addr + i);
                    }
                    self.status |= SR_ESB;
                }
                _ => {}
            }
            self.status &= !(SR_ESSB | SR_PSSB);
        }
    }

    /// Advance the embedded controller to `t_ps`: completes the running operation.
    pub fn tick(&mut self, t_ps: u64, mem: &mut Memory) {
        let Some(op) = self.op.as_ref() else { return };
        if op.suspended || op.end_t > t_ps {
            return;
        }
        let op = self.op.take().unwrap();
        match op.kind {
            OpKind::Erase => {
                for i in 0..op.len {
                    mem.write(op.addr + i, 0xFF, 0);
                }
            }
            OpKind::Program => {
                let overwrite = matches!(op.code, CMD_OVERWRITE | CMD_BUF_OVERWRITE);
                for (i, d) in op.data.iter().enumerate() {
                    let a = op.addr + i as u64;
                    if overwrite {
                        mem.write(a, *d, 0);
                    } else {
                        // program clears bits (defined here): result bit = old AND new
                        let (v, u) = mem.read(a);
                        mem.write(a, v & d, u & d);
                    }
                }
            }
            OpKind::Lock => {
                for b in op.first_block..=op.last_block {
                    match op.code {
                        CMD_LOCK => {
                            self.unlocked.remove(&b);
                        }
                        CMD_UNLOCK => {
                            if !self.lockdown.contains(&b) {
                                self.unlocked.insert(b);
                            }
                        }
                        _ => {
                            self.lockdown.insert(b);
                        }
                    }
                }
            }
        }
    }

    pub fn locked(&self, addr: u64) -> bool {
        self.is_locked(self.block(addr))
    }
}
