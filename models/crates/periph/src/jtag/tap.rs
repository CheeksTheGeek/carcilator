// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TAP model: the controller state machine with an instruction register and data registers (TI primer, chapter 3).
//!
//! * Instruction register of `ir_len` >= 2 bits: Capture-IR loads `...01` (the two least significant bits are always 01, TI primer
//!   p. 3-9), Shift-IR shifts LSB first, Update-IR latches the shifted value (on the falling TCK edge: defined here, widely
//!   documented). After reset the instruction is IDCODE when the device has one, otherwise BYPASS (p. 3-9, 3-14).
//! * Data registers: BYPASS (1 bit, captures 0), device identification (32 bits, p. 3-11), boundary-scan register of `bsr_len`
//!   bits (EXTEST all zeros, SAMPLE/PRELOAD: vendor codes, p. 3-12; the capture value is `bsr_in`, an update on EXTEST sets
//!   `bsr_out`), and one user register of 32 bits. An instruction code the device does not implement selects BYPASS (defined here).
//! * Registers capture on the rising TCK edge that leaves Capture-DR / Capture-IR and shift on every rising edge in a Shift
//!   state; TDO changes on the falling edge (after `tdo_delay`) and is high impedance outside Shift-DR and Shift-IR.

use super::{Pins, State, Tdo};
use crate::Ps;

#[derive(Clone, Copy, Debug)]
pub struct TapCfg {
    pub ir_len: u8,
    /// The device identification register, if any.
    pub idcode: Option<u32>,
    pub bsr_len: u8,
    pub extest: u32,
    pub sample: u32,
    pub idcode_code: u32,
    pub user: u32,
    /// Delay of TDO behind the falling TCK edge.
    pub tdo_delay: Ps,
}

impl TapCfg {
    /// The reference RTL (`rtl/periph_ref/jtag_tap.sv`): 4-bit IR, EXTEST 0, SAMPLE 1, IDCODE 2, USER 3, BYPASS 15, 8-bit BSR.
    pub fn reference(idcode: u32) -> TapCfg {
        TapCfg { ir_len: 4, idcode: Some(idcode), bsr_len: 8, extest: 0, sample: 1, idcode_code: 2, user: 3, tdo_delay: 0 }
    }
}

/// Build an IDCODE (TI primer Figure 3-8): version 31:28, part number 27:12, manufacturer 11:1, bit 0 = 1.
pub fn idcode(version: u8, part: u16, manufacturer: u16) -> u32 {
    u32::from(version & 0xF) << 28 | u32::from(part) << 12 | u32::from(manufacturer & 0x7FF) << 1 | 1
}

/// Extension data registers of a TAP (additive hook, used by the RISC-V debug transport module in `crates/riscv-debug`): the
/// extension claims some instruction codes and owns the data registers they select. Defined here: the extension sees every rising
/// TCK edge (with the state the TAP was in before the edge) so that a transport can count TCK cycles; data registers are at most
/// 64 bits (the shift register of [`Tap`]).
pub trait TapExt: std::fmt::Debug + Send {
    /// Does instruction `ir` select a data register of this extension?
    fn claims(&self, ir: u32) -> bool;
    /// Capture-DR with `ir` selected: the register length and its captured value.
    fn capture(&mut self, ir: u32) -> (u32, u64);
    /// Update-DR with `ir` selected: the shifted value (`len` bits).
    fn update(&mut self, ir: u32, len: u32, v: u64);
    /// A rising TCK edge at time `t`, `state` being the TAP state before it.
    fn tck(&mut self, t: Ps, state: State);
}

#[derive(Debug)]
pub struct Tap {
    pub cfg: TapCfg,
    pub state: State,
    ir_shift: u64,
    /// The latched instruction.
    pub ir: u32,
    dr_shift: u64,
    dr_len: u32,
    /// The parallel value captured by the boundary-scan register (the device's "pins").
    pub bsr_in: u64,
    /// The boundary-scan register after an EXTEST / SAMPLE-PRELOAD update.
    pub bsr_out: u64,
    /// The user register.
    pub user: u32,
    prev: Pins,
    out: Tdo,
    pending: Option<(Ps, Tdo)>,
    /// Updates of the IR / DR seen (statistics).
    pub ir_updates: u64,
    pub dr_updates: u64,
    /// Optional extension data registers (see [`TapExt`]).
    pub ext: Option<Box<dyn TapExt>>,
}

impl Tap {
    pub fn new(cfg: TapCfg) -> Tap {
        assert!(cfg.ir_len >= 2, "the instruction register has a minimum length of two bits (TI primer p. 3-9)");
        let mut t = Tap {
            cfg,
            state: State::TestLogicReset,
            ir_shift: 0,
            ir: 0,
            dr_shift: 0,
            dr_len: 1,
            bsr_in: 0,
            bsr_out: 0,
            user: 0,
            prev: Pins::default(),
            out: Tdo::default(),
            pending: None,
            ir_updates: 0,
            dr_updates: 0,
            ext: None,
        };
        t.reset();
        t
    }

    /// A TAP with extension data registers.
    pub fn with_ext(cfg: TapCfg, ext: Box<dyn TapExt>) -> Tap {
        let mut t = Tap::new(cfg);
        t.ext = Some(ext);
        t
    }

    fn ir_mask(&self) -> u64 {
        (1u64 << self.cfg.ir_len) - 1
    }

    fn bypass_code(&self) -> u32 {
        self.ir_mask() as u32
    }

    fn reset(&mut self) {
        self.state = State::TestLogicReset;
        self.ir = if self.cfg.idcode.is_some() { self.cfg.idcode_code } else { self.bypass_code() };
        self.dr_len = 1;
        self.dr_shift = 0;
        self.out = Tdo::default();
        self.pending = None;
    }

    /// The register the current instruction selects: its length and capture value.
    fn selected(&self) -> (u32, u64) {
        let c = &self.cfg;
        if self.ir == self.bypass_code() {
            (1, 0)
        } else if self.ir == c.extest || self.ir == c.sample {
            (u32::from(c.bsr_len), self.bsr_in & ((1u64 << c.bsr_len) - 1))
        } else if let (Some(id), true) = (c.idcode, self.ir == c.idcode_code) {
            (32, u64::from(id))
        } else if self.ir == c.user {
            (32, u64::from(self.user))
        } else {
            (1, 0)
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        self.pending.map(|(t, _)| t)
    }

    pub fn tdo(&self) -> Tdo {
        self.out
    }

    /// Run the TAP at `t` with the input pins.
    pub fn eval(&mut self, t: Ps, p: Pins) -> Tdo {
        if let Some((at, v)) = self.pending
            && t >= at
        {
            self.out = v;
            self.pending = None;
        }
        if !p.trst_n {
            self.reset();
            self.prev = p;
            return self.out;
        }
        let prev = self.prev;
        self.prev = p;
        if !prev.tck && p.tck {
            self.rising(t, p);
        } else if prev.tck && !p.tck {
            self.falling(t);
        }
        self.out
    }

    fn rising(&mut self, t: Ps, p: Pins) {
        match self.state {
            State::CaptureDr => {
                let ir = self.ir;
                let (len, v) = match self.ext.as_mut() {
                    Some(e) if e.claims(ir) => e.capture(ir),
                    _ => self.selected(),
                };
                self.dr_len = len;
                self.dr_shift = v;
            }
            State::ShiftDr => {
                self.dr_shift = (self.dr_shift >> 1) | (u64::from(p.tdi) << (self.dr_len - 1));
            }
            State::CaptureIr => {
                // the two least significant bits are 01; the rest are user-defined observability inputs (0 here)
                self.ir_shift = 0b01;
            }
            State::ShiftIr => {
                self.ir_shift = (self.ir_shift >> 1) | (u64::from(p.tdi) << (self.cfg.ir_len - 1));
            }
            _ => {}
        }
        if let Some(e) = self.ext.as_mut() {
            e.tck(t, self.state);
        }
        self.state = self.state.next(p.tms);
        if self.state == State::TestLogicReset {
            self.reset();
        }
    }

    fn falling(&mut self, t: Ps) {
        match self.state {
            State::UpdateIr => {
                self.ir = (self.ir_shift & self.ir_mask()) as u32;
                self.ir_updates += 1;
            }
            State::UpdateDr => {
                let c = self.cfg;
                let (ir, len, v) = (self.ir, self.dr_len, self.dr_shift);
                if let Some(e) = self.ext.as_mut()
                    && e.claims(ir)
                {
                    e.update(ir, len, if len >= 64 { v } else { v & ((1u64 << len) - 1) });
                } else if self.ir == c.extest || self.ir == c.sample {
                    self.bsr_out = self.dr_shift;
                } else if self.ir == c.user && self.ir != self.bypass_code() {
                    self.user = self.dr_shift as u32;
                }
                self.dr_updates += 1;
            }
            _ => {}
        }
        let v = match self.state {
            State::ShiftDr => Tdo { tdo: self.dr_shift & 1 != 0, oe: true },
            State::ShiftIr => Tdo { tdo: self.ir_shift & 1 != 0, oe: true },
            _ => Tdo { tdo: self.out.tdo, oe: false },
        };
        if self.cfg.tdo_delay == 0 {
            self.out = v;
        } else {
            self.pending = Some((t + self.cfg.tdo_delay, v));
        }
    }
}
