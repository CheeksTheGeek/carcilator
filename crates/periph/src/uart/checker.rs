// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UART line checker (one line, known format and baud) and the rules of the 16550 register model.
//!
//! The checker decodes characters from the edges of the line: each bit is the level at the middle of the bit relative to the start
//! edge. Tolerances are "defined here": an edge inside a character is at its ideal position within `tol_ppm` of the elapsed time
//! plus one 16x oversampling tick.

use super::{Format, Parity};
use crate::{Ps, Violation, rule_enum};

rule_enum! {
    /// A UART rule. `UART-R*` are line rules, `UART-S*` software-interface rules of the 16550 model.
    pub enum Rule {
        StopBit => ("UART-R1", "TL16C550D 10 (stop bit), LCR Table 7", "the stop bit of a character is HIGH (a LOW stop bit is a framing error)"),
        Parity => ("UART-R2", "TL16C550D LCR bits 3-5 (parity)", "the parity bit matches the data bits for the configured parity (odd, even, mark, space)"),
        BitTime => ("UART-R3", "defined here (tolerance `tol_ppm` + one 16x tick)", "every edge inside a character is at a whole number of bit times from the start edge"),
        StopTime => ("UART-R4", "TL16C550D LCR Table 7 (1, 1.5, 2 stop bits)", "the next start bit does not begin before the configured stop-bit time has elapsed"),
        BreakUnexpected => ("UART-R5", "TL16C550D LSR bit 4 (break)", "the line is not held LOW for a whole character time (a break) unless breaks are allowed"),
        ThrOverflow => ("UART-S1", "TL16C550D 3 (THR / transmit FIFO), LSR bit 5", "a byte is not written to the transmitter holding register / FIFO while it is full"),
        RbrUnderrun => ("UART-S2", "TL16C550D LSR bit 0 (data ready)", "the receiver buffer is not read while LSR bit 0 (data ready) is clear"),
        DivisorZero => ("UART-S3", "TL16C550D divisor latches (baud rate generator)", "a character is not transmitted or received with a baud divisor of zero"),
        ThreEarly => ("UART-S4", "TL16C550D FIFO interrupt mode operation (transmitter, rule 2)", "in FIFO mode the THRE interrupt is not raised earlier than one character time minus the last stop bit time after the transmit FIFO emptied, unless two bytes were in the FIFO at once or it is the first one after FCR0 changed (observed against `Mirror16550`, tolerance `tol`)"),
        ThreLate => ("UART-S5", "TL16C550D FIFO interrupt mode operation (transmitter, rule 1), tolerance defined here", "the THRE interrupt that is due is raised within the tolerance of its due time"),
        IntrIdentification => ("UART-S6", "TL16C550D Table 5 (interrupt control), FIFO interrupt mode operation", "INTRPT and the IIR report the highest-priority enabled pending condition (line status, received data available at the trigger level, character time-out, THRE, modem status), within the tolerance"),
        StatusRegisters => ("UART-S7", "TL16C550D LSR and MSR descriptions", "LSR (DR OE PE FE BI THRE TEMT, FIFO error) and MSR (levels, delta bits, trailing-edge RI) report what the 16550 model reports for the same bus operations and serial input"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CheckerCfg {
    pub bit_ps: Ps,
    pub format: Format,
    /// Edge position tolerance in ppm of the elapsed time.
    pub tol_ppm: u64,
    /// A break (a whole character of LOW) is not a violation.
    pub allow_break: bool,
}

impl CheckerCfg {
    pub fn new(bit_ps: Ps, format: Format) -> CheckerCfg {
        CheckerCfg { bit_ps, format, tol_ppm: 30_000, allow_break: false }
    }
}

#[derive(Debug)]
pub struct Checker {
    pub cfg: CheckerCfg,
    level: bool,
    /// Start edge of the character in progress.
    start: Option<Ps>,
    /// Edges since the start edge (including it).
    edges: Vec<(Ps, bool)>,
    /// Next bit whose middle has not been judged yet (0 = start bit).
    next_bit: u32,
    data: u8,
    par: bool,
    decoded: bool,
    /// The character had all bits LOW including the stop bit: a framing error unless the line stays LOW for the whole frame.
    pending_break: bool,
    pub chars: Vec<(Ps, u8)>,
    pub violations: Vec<Violation<Rule>>,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        Checker {
            cfg,
            level: true,
            start: None,
            edges: Vec::new(),
            next_bit: 0,
            data: 0,
            par: false,
            decoded: false,
            pending_break: false,
            chars: Vec::new(),
            violations: Vec::new(),
        }
    }

    fn v(&mut self, rule: Rule, t: Ps, msg: String) {
        self.violations.push(Violation { rule, t, msg });
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.violations)
    }

    fn level_at(&self, tau: Ps) -> bool {
        let mut l = true;
        for &(t, lv) in &self.edges {
            if t <= tau {
                l = lv;
            } else {
                break;
            }
        }
        l
    }

    fn frame_len(&self) -> Ps {
        self.cfg.format.char_ps(self.cfg.bit_ps)
    }

    /// Observe the line at `t` (call on every change and, for prompt judgement, periodically).
    pub fn eval(&mut self, t: Ps, level: bool) {
        let f = self.cfg.format;
        let bit = self.cfg.bit_ps;
        // judge every bit whose middle has passed, from the edges seen before this one
        self.advance(t);
        self.settle_break(t, level);
        if level != self.level {
            if !level {
                // a start edge inside the stop-bit region of a character whose line is HIGH: the stop bit was HIGH and the next
                // character started early (the stop bit is judged here, before `advance` could sample it inside the new start bit)
                if let Some(s) = self.start
                    && !self.decoded
                    && self.level
                    && t + bit / 16 >= s + f.bits_before_stop() * bit
                {
                    self.advance(s + f.bits_before_stop() * bit);
                    if self.next_bit as u64 >= f.bits_before_stop() {
                        self.complete_stop(t, true);
                    }
                }
                // a falling edge: a new character, unless one is in progress (a LOW inside a character is a data edge)
                if let Some(s) = self.start {
                    let in_frame = t < s + self.frame_len();
                    if !in_frame || self.decoded {
                        // after the frame's stop bit has been judged: this is the next start bit
                        let early = (s + self.frame_len()).saturating_sub(t);
                        let slack = bit / 16 + (self.frame_len() * self.cfg.tol_ppm / 1_000_000);
                        if early > slack {
                            self.v(Rule::StopTime, t, format!("start bit {early} ps before the configured stop time ended"));
                        }
                        self.start = None;
                    }
                }
                if self.start.is_none() {
                    self.start = Some(t);
                    self.edges.clear();
                    self.next_bit = 0;
                    self.data = 0;
                    self.par = false;
                    self.decoded = false;
                    self.pending_break = false;
                }
            }
            self.edges.push((t, level));
            self.level = level;
            // bit-time rule for edges inside the character (up to the start of the stop bit)
            if let Some(s) = self.start
                && t > s
                && !self.decoded
            {
                let rel = (t - s) as f64 / bit as f64;
                let k = rel.round();
                if k as u64 <= f.bits_before_stop() {
                    let dev = ((t - s) as f64 - k * bit as f64).abs();
                    let allowed = k * bit as f64 * self.cfg.tol_ppm as f64 / 1e6 + bit as f64 / 16.0;
                    if dev > allowed {
                        self.v(Rule::BitTime, t, format!("edge {dev:.0} ps off the bit boundary {k} (allowed {allowed:.0} ps)"));
                    }
                }
            }
        }
        self.advance(t);
    }

    /// The stop bit of the character in progress has level `lv`: record the character and judge it.
    fn complete_stop(&mut self, t: Ps, lv: bool) {
        let data = self.data & self.cfg.format.mask();
        self.chars.push((t, data));
        self.decoded = true;
        if !lv && data == 0 && !self.par {
            // all LOW so far: a break if the line stays LOW through the whole frame, otherwise a framing error
            self.pending_break = true;
        } else {
            self.judge_stop(t, lv);
        }
    }

    /// The stop-bit and parity judgement of the character just decoded (`stop` is the stop-bit level).
    fn judge_stop(&mut self, t: Ps, stop: bool) {
        let f = self.cfg.format;
        let data = self.data & f.mask();
        if !stop {
            self.v(Rule::StopBit, t, format!("LOW stop bit after data {data:#04x}"));
        }
        if let Some(p) = f.parity_bit(data)
            && p != self.par
        {
            self.v(Rule::Parity, t, format!("parity bit {} for data {data:#04x} (expected {p})", self.par));
        }
    }

    /// Decide a pending break at `t` (before the line level changes to `new_level`).
    fn settle_break(&mut self, t: Ps, new_level: bool) {
        if !self.pending_break {
            return;
        }
        let Some(s) = self.start else { return };
        let slack = self.cfg.bit_ps / 16 + self.frame_len() * self.cfg.tol_ppm / 1_000_000;
        if t > s + self.frame_len() + slack {
            // LOW for longer than a whole character time (TL16C550D: break): a break
            self.pending_break = false;
            if !self.cfg.allow_break {
                self.v(Rule::BreakUnexpected, t, "the line is LOW for a whole character time".into());
            }
        } else if new_level {
            // the line returned HIGH before the frame was over: a framing error of a zero character
            self.pending_break = false;
            self.judge_stop(t, false);
        }
    }

    fn advance(&mut self, t: Ps) {
        let Some(s) = self.start else { return };
        let f = self.cfg.format;
        let bit = self.cfg.bit_ps;
        let n = u32::from(f.data_bits);
        let has_par = f.parity != Parity::None;
        loop {
            if self.decoded {
                return;
            }
            let tau = s + ((f64::from(self.next_bit) + 0.5) * bit as f64).round() as Ps;
            if t < tau {
                return;
            }
            let lv = self.level_at(tau);
            let k = self.next_bit;
            if k == 0 {
                // the start bit
            } else if k <= n {
                self.data |= u8::from(lv) << (k - 1);
            } else if has_par && k == n + 1 {
                self.par = lv;
            } else {
                // the stop bit
                self.complete_stop(t, lv);
                return;
            }
            self.next_bit += 1;
        }
    }
}
