// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A simple RV32 hart for testing the debugger without RTL: 32 GPRs, a handful of machine CSRs, the core debug CSRs (`dcsr`, `dpc`,
//! `dscratch0/1`, spec 4.8) and an interpreter for an RV32I subset plus Zicsr, enough to run small programs, single-step them and
//! execute the Program Buffer (spec 3.7). It is a model "defined here": the RISC-V ISA text (riscv-spec 2019-12-13) defines the
//! instruction encodings used below; nothing about timing is claimed (one instruction per [`crate::dm::DebugModule::tick`]).

use crate::regs::{Dcsr, cause, csr};
use std::collections::BTreeMap;

/// Base of the RAM (defined here).
pub const MEM_BASE: u32 = 0x8000_0000;

/// A byte-addressed RAM.
#[derive(Clone, Debug)]
pub struct Mem {
    pub base: u32,
    pub data: Vec<u8>,
}

impl Mem {
    pub fn new(base: u32, size: usize) -> Mem {
        Mem { base, data: vec![0; size] }
    }
    fn idx(&self, a: u32, n: u32) -> Option<usize> {
        let off = a.checked_sub(self.base)? as usize;
        (off + n as usize <= self.data.len()).then_some(off)
    }
    /// Little-endian read of `n` (1, 2, 4) bytes; `None` outside the RAM.
    pub fn read(&self, a: u32, n: u32) -> Option<u32> {
        let o = self.idx(a, n)?;
        Some((0..n as usize).fold(0u32, |v, i| v | u32::from(self.data[o + i]) << (8 * i)))
    }
    pub fn write(&mut self, a: u32, n: u32, v: u32) -> bool {
        let Some(o) = self.idx(a, n) else { return false };
        for i in 0..n as usize {
            self.data[o + i] = (v >> (8 * i)) as u8;
        }
        true
    }
    /// Load a program of 32-bit words at `a`.
    pub fn load_words(&mut self, a: u32, words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            assert!(self.write(a + 4 * i as u32, 4, *w));
        }
    }
}

/// What a hart's loads and stores see.
pub trait Bus {
    fn load(&mut self, addr: u32, size: u32) -> Result<u32, u32>;
    fn store(&mut self, addr: u32, size: u32, v: u32) -> Result<(), u32>;
}

/// Exception causes (privileged spec table 3.6).
pub mod exc {
    pub const ILLEGAL: u32 = 2;
    pub const BREAKPOINT: u32 = 3;
    pub const LOAD_MISALIGNED: u32 = 4;
    pub const LOAD_FAULT: u32 = 5;
    pub const STORE_MISALIGNED: u32 = 6;
    pub const STORE_FAULT: u32 = 7;
    pub const ECALL_M: u32 = 11;
}

/// How an instruction ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Next(u32),
    Ebreak,
}

#[derive(Clone, Debug)]
pub struct Hart {
    pub id: u32,
    pub x: [u32; 32],
    pub pc: u32,
    pub csrs: BTreeMap<u16, u32>,
    pub dcsr: u32,
    pub dpc: u32,
    pub dscratch: [u32; 2],
    pub halted: bool,
    pub instret: u64,
    /// The reset vector (defined here).
    pub reset_pc: u32,
}

pub const MISA_RV32I: u32 = 0x4000_0100;

impl Hart {
    pub fn new(id: u32, reset_pc: u32) -> Hart {
        let mut h = Hart { id, x: [0; 32], pc: reset_pc, csrs: BTreeMap::new(), dcsr: 0, dpc: 0, dscratch: [0; 2], halted: false, instret: 0, reset_pc };
        h.reset();
        h
    }

    /// Hart reset: architectural state to its reset values. dcsr takes xdebugver = 4 and prv = 3 (spec 4.8.1).
    pub fn reset(&mut self) {
        self.x = [0; 32];
        self.pc = self.reset_pc;
        self.csrs.clear();
        for c in [csr::MSTATUS, csr::MTVEC, csr::MSCRATCH, csr::MEPC, csr::MCAUSE] {
            self.csrs.insert(c, 0);
        }
        self.dcsr = 4 << 28 | 3;
        self.dpc = 0;
        self.halted = false;
    }

    /// Enter Debug Mode (spec 4.1): `dpc` = `dpc_val`, dcsr.cause = `why`.
    pub fn enter_debug(&mut self, why: u32, dpc_val: u32) {
        self.dpc = dpc_val;
        self.dcsr = self.dcsr & !(7 << 6) | why << 6;
        self.halted = true;
    }

    /// Does a CSR exist (for an abstract or program-buffer access)?
    pub fn csr_exists(&self, c: u16) -> bool {
        matches!(c, csr::MISA | csr::MHARTID | csr::DCSR | csr::DPC | csr::DSCRATCH0 | csr::DSCRATCH1) || self.csrs.contains_key(&c)
    }

    pub fn csr_read(&self, c: u16) -> Option<u32> {
        match c {
            csr::MISA => Some(MISA_RV32I),
            csr::MHARTID => Some(self.id),
            csr::DCSR => Some(self.dcsr),
            csr::DPC => Some(self.dpc),
            csr::DSCRATCH0 => Some(self.dscratch[0]),
            csr::DSCRATCH1 => Some(self.dscratch[1]),
            _ => self.csrs.get(&c).copied(),
        }
    }

    /// Write a CSR; read-only CSRs ignore the write; dcsr is WARL (spec 4.8.1): only ebreakm/s/u, step and prv (kept at 3: only M-mode exists).
    pub fn csr_write(&mut self, c: u16, v: u32) -> bool {
        match c {
            csr::MISA | csr::MHARTID => true,
            csr::DCSR => {
                let mask = Dcsr::EBREAKM | 1 << 13 | 1 << 12 | Dcsr::STEP;
                self.dcsr = (self.dcsr & !mask) | (v & mask);
                true
            }
            csr::DPC => {
                self.dpc = v;
                true
            }
            csr::DSCRATCH0 => {
                self.dscratch[0] = v;
                true
            }
            csr::DSCRATCH1 => {
                self.dscratch[1] = v;
                true
            }
            _ => match self.csrs.get_mut(&c) {
                Some(r) => {
                    *r = v;
                    true
                }
                None => false,
            },
        }
    }

    fn wr(&mut self, rd: u32, v: u32) {
        if rd != 0 {
            self.x[rd as usize] = v;
        }
    }

    /// Execute one instruction at `pc`. `debug`: Program-Buffer execution (the core debug CSRs are accessible; the caller keeps the
    /// pc). Errors carry the exception cause; the hart's registers are unchanged by the failing instruction.
    pub fn exec(&mut self, inst: u32, pc: u32, bus: &mut dyn Bus, debug: bool) -> Result<Flow, u32> {
        if inst & 0xffff == 0x9002 {
            return Ok(Flow::Ebreak);
        }
        let (rd, rs1, rs2) = (inst >> 7 & 31, inst >> 15 & 31, inst >> 20 & 31);
        let (f3, f7) = (inst >> 12 & 7, inst >> 25);
        let a = self.x[rs1 as usize];
        let b = self.x[rs2 as usize];
        let imm_i = ((inst as i32) >> 20) as u32;
        let next = pc.wrapping_add(4);
        match inst & 0x7f {
            0x37 => self.wr(rd, inst & 0xffff_f000),
            0x17 => self.wr(rd, pc.wrapping_add(inst & 0xffff_f000)),
            0x6f => {
                let imm = ((inst >> 31) << 20 | (inst >> 12 & 0xff) << 12 | (inst >> 20 & 1) << 11 | (inst >> 21 & 0x3ff) << 1) as i32;
                let imm = (imm << 11) >> 11;
                self.wr(rd, next);
                return Ok(Flow::Next(pc.wrapping_add(imm as u32)));
            }
            0x67 => {
                let t = a.wrapping_add(imm_i) & !1;
                self.wr(rd, next);
                return Ok(Flow::Next(t));
            }
            0x63 => {
                let imm = ((inst >> 31) << 12 | (inst >> 7 & 1) << 11 | (inst >> 25 & 0x3f) << 5 | (inst >> 8 & 0xf) << 1) as i32;
                let imm = (imm << 19) >> 19;
                let take = match f3 {
                    0 => a == b,
                    1 => a != b,
                    4 => (a as i32) < (b as i32),
                    5 => (a as i32) >= (b as i32),
                    6 => a < b,
                    7 => a >= b,
                    _ => return Err(exc::ILLEGAL),
                };
                return Ok(Flow::Next(if take { pc.wrapping_add(imm as u32) } else { next }));
            }
            0x03 => {
                let ad = a.wrapping_add(imm_i);
                let (n, sext) = match f3 {
                    0 => (1, true),
                    1 => (2, true),
                    2 => (4, true),
                    4 => (1, false),
                    5 => (2, false),
                    _ => return Err(exc::ILLEGAL),
                };
                if !ad.is_multiple_of(n) {
                    return Err(exc::LOAD_MISALIGNED);
                }
                let v = bus.load(ad, n)?;
                let v = if sext && n < 4 { (((v << (32 - 8 * n)) as i32) >> (32 - 8 * n)) as u32 } else { v };
                self.wr(rd, v);
            }
            0x23 => {
                let imm = (((inst >> 25) << 5 | (inst >> 7 & 31)) as i32) << 20 >> 20;
                let ad = a.wrapping_add(imm as u32);
                let n = match f3 {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => return Err(exc::ILLEGAL),
                };
                if !ad.is_multiple_of(n) {
                    return Err(exc::STORE_MISALIGNED);
                }
                bus.store(ad, n, b)?;
            }
            0x13 => {
                let sh = rs2;
                let v = match f3 {
                    0 => a.wrapping_add(imm_i),
                    1 if f7 == 0 => a << sh,
                    2 => u32::from((a as i32) < (imm_i as i32)),
                    3 => u32::from(a < imm_i),
                    4 => a ^ imm_i,
                    5 if f7 == 0 => a >> sh,
                    5 if f7 == 0x20 => ((a as i32) >> sh) as u32,
                    6 => a | imm_i,
                    7 => a & imm_i,
                    _ => return Err(exc::ILLEGAL),
                };
                self.wr(rd, v);
            }
            0x33 => {
                let v = match (f7, f3) {
                    (0, 0) => a.wrapping_add(b),
                    (0x20, 0) => a.wrapping_sub(b),
                    (0, 1) => a << (b & 31),
                    (0, 2) => u32::from((a as i32) < (b as i32)),
                    (0, 3) => u32::from(a < b),
                    (0, 4) => a ^ b,
                    (0, 5) => a >> (b & 31),
                    (0x20, 5) => ((a as i32) >> (b & 31)) as u32,
                    (0, 6) => a | b,
                    (0, 7) => a & b,
                    _ => return Err(exc::ILLEGAL),
                };
                self.wr(rd, v);
            }
            0x0f => {}
            0x73 => {
                if f3 == 0 {
                    return match inst {
                        0x0010_0073 => Ok(Flow::Ebreak),
                        0x0000_0073 => Err(exc::ECALL_M),
                        0x1050_0073 => Ok(Flow::Next(next)),
                        _ => Err(exc::ILLEGAL),
                    };
                }
                let c = (inst >> 20) as u16;
                let core = matches!(c, csr::DCSR | csr::DPC | csr::DSCRATCH0 | csr::DSCRATCH1);
                if (core && !debug) || !self.csr_exists(c) {
                    return Err(exc::ILLEGAL);
                }
                let old = self.csr_read(c).unwrap_or(0);
                let src = if f3 >= 5 { rs1 } else { a };
                let (new, write) = match f3 & 3 {
                    1 => (src, true),
                    2 => (old | src, rs1 != 0),
                    3 => (old & !src, rs1 != 0),
                    _ => return Err(exc::ILLEGAL),
                };
                if write {
                    self.csr_write(c, new);
                }
                self.wr(rd, old);
            }
            _ => return Err(exc::ILLEGAL),
        }
        Ok(Flow::Next(next))
    }

    /// Take an exception outside Debug Mode (privileged spec 3.1.7: mepc, mcause, pc = mtvec).
    pub fn trap(&mut self, c: u32, pc: u32) {
        self.csrs.insert(csr::MEPC, pc);
        self.csrs.insert(csr::MCAUSE, c);
        self.pc = self.csrs.get(&csr::MTVEC).copied().unwrap_or(0) & !3;
    }
}

/// The dcsr.cause values this hart reports, for documentation of the checker (spec 4.8.1).
pub const CAUSES: [u32; 4] = [cause::EBREAK, cause::HALTREQ, cause::STEP, cause::RESETHALTREQ];
