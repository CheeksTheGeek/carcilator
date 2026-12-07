// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The state shared by the two ports: the array, the Bank Allocation Register, the SPI registers (STATUS, BAR, TEMP_SENSE, IOR, ICR, ISR), the
//! embedded operations (program, erase, temperature sensing) with their busy times, and the interrupt output
//! (JESD326-4A §3.2.1, §4.19, §10.6, §11; docs/design/lpddr4x-nvm.md LD10).

use crate::config::Config;
use crate::memory::{Array, B4};

/// Register addresses (32 bit, defined here: READ-ID bytes 32..51 echo them).
pub const REG_STATUS: u32 = 0xFFFF_0000;
pub const REG_BAR: u32 = 0xFFFF_0004;
pub const REG_TEMP: u32 = 0xFFFF_0008;
pub const REG_IOR: u32 = 0xFFFF_000C;
pub const REG_ICR: u32 = 0xFFFF_0010;
pub const REG_ISR: u32 = 0xFFFF_0014;

/// STATUS bits (defined here).
pub const SR_BUSY: u8 = 1;
pub const SR_WEL: u8 = 2;
pub const SR_ERR: u8 = 4;

/// Interrupt source bits of ICR / ISR (Table 143; bit 0 is the mandatory one).
pub const INT_BAR: u8 = 1;
pub const INT_SPI: u8 = 2;
pub const INT_LP4: u8 = 4;

/// An embedded operation.
#[derive(Clone, Debug)]
pub enum Op {
    /// Program: bytes (address, four-state value) and ECC bytes (group address, value) to apply at completion.
    Program { data: Vec<(u64, B4)>, ecc: Vec<(u64, B4)>, poison: Option<(u64, u64)> },
    Erase { base: u64, len: u64 },
    Temp,
}

#[derive(Clone, Debug)]
pub struct Nvm {
    pub array: Array,
    pub bar: u8,
    pub ior: u8,
    pub icr: u8,
    pub isr: u8,
    pub wel: bool,
    pub err: bool,
    op: Option<(Op, u64, u64)>,
    /// Case temperature of the part (degrees C) and the last measured code.
    pub temp_c: i32,
    pub temp_valid: bool,
    int_due: Option<u64>,
    t_prog: u64,
    t_erase: u64,
    t_temp: u64,
    t_iot: u64,
}

impl Nvm {
    pub fn new(cfg: &Config) -> Nvm {
        Nvm {
            array: Array::new(cfg),
            bar: 0,
            ior: 0,
            icr: 0,
            isr: 0,
            wel: false,
            err: false,
            op: None,
            temp_c: 25,
            temp_valid: false,
            int_due: None,
            t_prog: cfg.nvm.t_prog_ns * 1000,
            t_erase: cfg.nvm.t_erase_ns * 1000,
            t_temp: cfg.nvm.t_temp_ns * 1000,
            t_iot: cfg.nvm.t_iot_ps,
        }
    }

    /// DEVRST_n: every register to its default; an embedded operation is terminated and its cells become unknown (LD10).
    pub fn reset(&mut self) {
        match self.op.take() {
            Some((Op::Program { data, ecc, poison }, ..)) => {
                for (a, _) in &data {
                    self.array.set(*a, B4 { val: 0, unk: 0xFF });
                }
                for (a, _) in &ecc {
                    self.array.set_ecc(*a, B4 { val: 0, unk: 0xFF });
                }
                if let Some((a, l)) = poison {
                    self.array.poison(a, l);
                }
            }
            Some((Op::Erase { base, len }, ..)) => self.array.poison(base, len),
            _ => {}
        }
        self.op = None;
        self.bar = 0;
        self.ior = 0;
        self.icr = 0;
        self.isr = 0;
        self.wel = false;
        self.err = false;
        self.temp_valid = false;
        self.int_due = None;
    }

    pub fn busy(&self, t: u64) -> bool {
        matches!(&self.op, Some((_, _, end)) if t < *end)
    }

    /// Complete the operation whose time has come; returns true when a temperature measurement finished.
    pub fn tick(&mut self, t: u64) -> bool {
        let done = matches!(&self.op, Some((_, _, end)) if t >= *end);
        if !done {
            return false;
        }
        let (op, _, _) = self.op.take().expect("checked");
        match op {
            Op::Program { data, ecc, poison } => {
                for (a, b) in data {
                    self.array.set(a, b);
                }
                for (a, b) in ecc {
                    self.array.set_ecc(a, b);
                }
                if let Some((a, l)) = poison {
                    self.array.poison(a, l);
                }
                false
            }
            Op::Erase { base, len } => {
                self.array.erase(base, len);
                false
            }
            Op::Temp => {
                self.temp_valid = true;
                true
            }
        }
    }

    pub fn start(&mut self, op: Op, t: u64) {
        let dur = match &op {
            Op::Program { .. } => self.t_prog,
            Op::Erase { .. } => self.t_erase,
            Op::Temp => self.t_temp,
        };
        if matches!(op, Op::Temp) {
            self.temp_valid = false;
        }
        self.op = Some((op, t, t + dur));
        self.wel = false;
    }

    /// Time the running operation ends.
    pub fn busy_until(&self) -> Option<u64> {
        self.op.as_ref().map(|(_, _, e)| *e)
    }

    pub fn temp_busy(&self, t: u64) -> bool {
        matches!(&self.op, Some((Op::Temp, _, end)) if t < *end)
    }

    pub fn status(&self, t: u64) -> u8 {
        (if self.busy(t) { SR_BUSY } else { 0 }) | if self.wel { SR_WEL } else { 0 } | if self.err { SR_ERR } else { 0 }
    }

    /// Whether the bank is allocated to the LPDDR4X port.
    pub fn bank_is_lpddr(&self, bank: u32) -> bool {
        (self.bar >> bank) & 1 == 1
    }

    /// An interrupt event of `src` at time `t` (§11): sticky ISR bit when enabled, INT_n low after tIOT.
    pub fn event(&mut self, src: u8, t: u64) {
        if self.icr & src != 0 {
            let was = self.isr & self.icr != 0;
            self.isr |= src;
            if !was {
                self.int_due = Some(t + self.t_iot);
            }
        }
    }

    /// INT_n driven low?
    pub fn int_low(&self, t: u64) -> bool {
        self.isr & self.icr != 0 && self.int_due.is_some_and(|d| t >= d)
    }

    pub fn read_reg(&self, addr: u32, t: u64) -> Option<u8> {
        Some(match addr {
            REG_STATUS => self.status(t),
            REG_BAR => self.bar,
            REG_TEMP => {
                if self.temp_busy(t) {
                    return None;
                }
                crate::mr::temp_code(self.temp_c)
            }
            REG_IOR => self.ior,
            REG_ICR => self.icr,
            REG_ISR => self.isr,
            _ => return None,
        })
    }

    /// Whether `addr` is a register.
    pub fn is_reg(addr: u32) -> bool {
        matches!(addr, REG_STATUS | REG_BAR | REG_TEMP | REG_IOR | REG_ICR | REG_ISR)
    }
}
