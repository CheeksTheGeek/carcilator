// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pin-level decoder of JTAG scans: follows the TAP state machine from TMS at the rising TCK edges (like the `periph` JTAG checker:
//! five TMS-high clocks reach Test-Logic-Reset) and reports every instruction-register and data-register scan with the bits shifted in
//! (TDI) and out (TDO). The RISC-V DTM rules of [`crate::checker`] are judged on these scans, so the same checker serves the Rust
//! bench (via `periph::jtag::Rig::on_pins`) and the Carcilator foreign monitor (via the TCK / TMS / TDI / TDO pins).

use periph::Ps;
use periph::jtag::State;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanEv {
    /// The TAP went through Test-Logic-Reset (TMS high for five clocks): the instruction is IDCODE again.
    TapReset { t: Ps },
    /// An instruction register scan: `len` bits shifted; `shifted` is the new instruction, `captured` what came out.
    Ir { t: Ps, len: usize, shifted: u64, captured: u64 },
    /// A data register scan with the instruction `ir` selected (None: unknown, no TAP reset or IR scan seen yet). `rti_before`: rising TCK edges spent in Run-Test/Idle since the previous scan (defined here: the edge that leaves
    /// Run-Test/Idle counts, so "enter and leave immediately" is 1, matching spec 6.1.4 `idle`).
    Dr { t: Ps, ir: Option<u32>, len: usize, dr_in: u64, dr_out: u64, rti_before: u32 },
}

fn pack(bits: &[bool]) -> u64 {
    bits.iter().take(64).enumerate().fold(0u64, |a, (i, b)| a | u64::from(*b) << i)
}

#[derive(Debug, Default)]
pub struct ScanMonitor {
    init: bool,
    tck: bool,
    state: Option<State>,
    ones: u32,
    ir_in: Vec<bool>,
    ir_out: Vec<bool>,
    dr_in: Vec<bool>,
    dr_out: Vec<bool>,
    cur_ir: Option<u32>,
    rti: u32,
    scan_rti: u32,
    pub events: Vec<ScanEv>,
}

impl ScanMonitor {
    pub fn new() -> ScanMonitor {
        ScanMonitor::default()
    }

    /// Observe the pins at `t`. An unknown (X) TCK or TMS must not be passed: skip those evaluations.
    pub fn eval(&mut self, t: Ps, tck: bool, tms: bool, tdi: bool, tdo: bool) {
        if !self.init {
            self.init = true;
            self.tck = tck;
            return;
        }
        if tck == self.tck {
            return;
        }
        self.tck = tck;
        if !tck {
            return;
        }
        // rising edge: the shift bits belong to the state before the edge
        if let Some(s) = self.state {
            match s {
                State::ShiftDr => {
                    self.dr_in.push(tdi);
                    self.dr_out.push(tdo);
                }
                State::ShiftIr => {
                    self.ir_in.push(tdi);
                    self.ir_out.push(tdo);
                }
                State::RunTestIdle => self.rti += 1,
                _ => {}
            }
        }
        if tms {
            self.ones += 1;
        } else {
            self.ones = 0;
        }
        let next = match self.state {
            _ if self.ones >= 5 => Some(State::TestLogicReset),
            Some(s) => Some(s.next(tms)),
            None => None,
        };
        let Some(n) = next else { return };
        let prev = self.state;
        self.state = Some(n);
        match n {
            State::TestLogicReset if prev != Some(State::TestLogicReset) => {
                self.cur_ir = Some(crate::regs::ir::IDCODE); // spec 6.1.2: IR defaults to IDCODE after a TAP reset
                self.rti = 0;
                self.events.push(ScanEv::TapReset { t });
            }
            State::CaptureDr => {
                self.dr_in.clear();
                self.dr_out.clear();
                self.scan_rti = self.rti;
                self.rti = 0;
            }
            State::CaptureIr => {
                self.ir_in.clear();
                self.ir_out.clear();
                self.rti = 0;
            }
            State::UpdateDr => {
                let len = self.dr_in.len();
                self.events.push(ScanEv::Dr { t, ir: self.cur_ir, len, dr_in: pack(&self.dr_in), dr_out: pack(&self.dr_out), rti_before: self.scan_rti });
            }
            State::UpdateIr => {
                let shifted = pack(&self.ir_in);
                self.cur_ir = Some(shifted as u32);
                self.events.push(ScanEv::Ir { t, len: self.ir_in.len(), shifted, captured: pack(&self.ir_out) });
            }
            _ => {}
        }
    }

    pub fn take(&mut self) -> Vec<ScanEv> {
        std::mem::take(&mut self.events)
    }
}
