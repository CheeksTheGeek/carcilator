// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPI checker. SPI has no standard, so the rules are of two kinds: chip-select and clock-idle framing rules that follow from
//! the clock-mode definition (`defined here`; the flash datasheet states them for modes 0 and 3 in 6.1), and timing rules whose
//! numbers are the Winbond W25Q128JV revision F AC characteristics (9.6), configurable through [`CheckerCfg`].
//!
//! Same-instant changes (defined here): an SCLK edge is processed before an IO lane change at the same instant, so a controller
//! lane that changes together with its sample edge has hold time 0 (rule `Tchdx`), never negative set-up.

use super::{Mode, Pins};
use crate::{NS, Ps, Violation, rule_enum};

rule_enum! {
    /// An SPI rule. `SPI-S*` framing, `SPI-T*` timing, `SPI-X*` electrical.
    pub enum Rule {
        IdleAtCsFall => ("SPI-S1", "defined here (W25Q128JV 6.1 for modes 0 and 3)", "SCLK is at its idle level (CPOL) when chip select falls"),
        IdleAtCsRise => ("SPI-S2", "defined here (W25Q128JV 6.1 for modes 0 and 3)", "SCLK is at its idle level (CPOL) when chip select rises"),
        ClockWhileDeselected => ("SPI-S3", "defined here (W25Q128JV 4.1)", "SCLK does not toggle while chip select is HIGH (an edge closer than tSHCH to the chip-select rise is SPI-T11)"),
        WholeBytes => ("SPI-S4", "defined here (W25Q128JV 8: writes must end on a byte boundary), enabled by `whole_bytes`", "a single-lane transfer contains a multiple of 8 SCLK cycles (counts cycles, so only meaningful when every phase is single-lane)"),
        Tslch => ("SPI-T1", "W25Q128JV 9.6 tSLCH (3 ns)", "the first SCLK edge follows the chip-select fall by at least tSLCH"),
        Tchsl => ("SPI-T2", "W25Q128JV 9.6 tCHSL (3 ns)", "chip select falls at least tCHSL after the previous SCLK edge"),
        Tchsh => ("SPI-T3", "W25Q128JV 9.6 tCHSH (3 ns)", "chip select rises at least tCHSH after the last SCLK edge"),
        Tshsl => ("SPI-T4", "W25Q128JV 9.6 tSHSL1 (10 ns, reads) / tSHSL2 (50 ns, erase, program, write)", "chip select stays HIGH at least tSHSL between transfers"),
        Tdvch => ("SPI-T5", "W25Q128JV 9.6 tDVCH (1 ns)", "a controller-driven lane is stable at least tDVCH before the sample edge"),
        Tchdx => ("SPI-T6", "W25Q128JV 9.6 tCHDX (2 ns)", "a controller-driven lane does not change within tCHDX after the sample edge"),
        Tclqv => ("SPI-T7", "W25Q128JV 9.6 tCLQV (6 ns)", "a target-driven lane changes only within tCLQV after the shift edge (after /HOLD returns HIGH, from that edge: defined here, revision F gives no /HOLD timing)"),
        Tshqz => ("SPI-T8", "W25Q128JV 9.6 tSHQZ (7 ns), 4.1", "the target releases its lanes within tSHQZ after chip select rises"),
        MinPeriod => ("SPI-T9", "W25Q128JV 9.6 FR (133 MHz)", "the SCLK period is at least 1 / FR"),
        Duty => ("SPI-T10", "W25Q128JV 9.6 tCLH, tCLL (45 % of the period)", "SCLK HIGH and LOW times are each at least 45 % of the period"),
        Tshch => ("SPI-T11", "W25Q128JV 9.6 tSHCH (3 ns), reading defined here", "an SCLK edge follows the chip-select rise by at least tSHCH (read as the setup of the deselect against the clock; a later edge while deselected is SPI-S3)"),
        Tclqx => ("SPI-T12", "W25Q128JV 9.6 tCLQX (1.5 ns)", "a target-driven lane does not change earlier than tCLQX after the shift edge (output hold); disabled with tCLQX = 0"),
        Twhsl => ("SPI-T13", "W25Q128JV 9.6 tWHSL (20 ns), note 3; 9.9", "with SRP = 1 (`srp`), /WP (IO2, driven by the controller) is stable from at least tWHSL before chip select falls through a Write Status Register instruction (01h, 31h, 11h)"),
        Tshwl => ("SPI-T14", "W25Q128JV 9.6 tSHWL (100 ns), note 3; 9.9", "with SRP = 1 (`srp`), /WP does not change within tSHWL after the chip-select rise that ended a Write Status Register instruction"),
        Contention => ("SPI-X1", "defined here (W25Q128JV 4.2)", "the controller and the target do not drive the same lane at the same time"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CheckerCfg {
    pub mode: Mode,
    pub tslch: Ps,
    pub tchsl: Ps,
    pub tchsh: Ps,
    /// tSHCH: chip-select rise to the next SCLK edge (0 disables SPI-T11).
    pub tshch: Ps,
    /// tCLQX: output hold after the shift edge (0 disables SPI-T12: a zero-delay model would violate it).
    pub tclqx: Ps,
    /// CS high time for every transfer, or for read transfers when `flash_aware`.
    pub tshsl1: Ps,
    /// CS high time after an erase, program or write transfer (only with `flash_aware`).
    pub tshsl2: Ps,
    pub tdvch: Ps,
    pub tchdx: Ps,
    pub tclqv: Ps,
    pub tshqz: Ps,
    /// Shortest SCLK period (1 / FR).
    pub min_period: Ps,
    /// Minimum duty in percent of the period (high and low each).
    pub duty_pct: u64,
    pub whole_bytes: bool,
    /// tWHSL: /WP setup before chip select falls (0 disables SPI-T13).
    pub twhsl: Ps,
    /// tSHWL: /WP hold after chip select rises (0 disables SPI-T14).
    pub tshwl: Ps,
    /// SRP = 1 in the target: the datasheet's note 3 applies tWHSL / tSHWL only then, so a checker told `srp = false` does not assert SPI-T13 / T14.
    pub srp: bool,
    /// Classify the opcode (first 8 bits on IO0, MSB first) to choose tSHSL1 or tSHSL2 (W25Q instruction set).
    pub flash_aware: bool,
}

impl CheckerCfg {
    /// The W25Q128JV numbers (3.0-3.6 V, FR = 133 MHz).
    pub fn w25q(mode: Mode) -> CheckerCfg {
        CheckerCfg {
            mode,
            tslch: 3 * NS,
            tchsl: 3 * NS,
            tchsh: 3 * NS,
            tshch: 3 * NS,
            tclqx: 1_500,
            tshsl1: 10 * NS,
            tshsl2: 50 * NS,
            tdvch: NS,
            tchdx: 2 * NS,
            tclqv: 6 * NS,
            tshqz: 7 * NS,
            min_period: 7_519,
            duty_pct: 45,
            whole_bytes: false,
            twhsl: 20 * NS,
            tshwl: 100 * NS,
            srp: false,
            flash_aware: true,
        }
    }
}

/// Opcodes of the W25Q instruction set that program, erase or write a register (tSHSL2 applies after them).
fn is_write_class(op: u8) -> bool {
    matches!(op, 0x02 | 0x32 | 0x20 | 0x52 | 0xD8 | 0xC7 | 0x60 | 0x01 | 0x31 | 0x11 | 0x42 | 0x44)
}

/// Write Status Register (01h, 31h, 11h): the instructions tWHSL / tSHWL constrain.
fn is_wrsr(op: u8) -> bool {
    matches!(op, 0x01 | 0x31 | 0x11)
}

#[derive(Debug)]
pub struct Checker {
    pub cfg: CheckerCfg,
    prev: Pins,
    c_oe: u8,
    t_oe: u8,
    cs_fall: Option<Ps>,
    cs_rise: Option<Ps>,
    last_sclk_edge: Option<Ps>,
    first_edge_seen: bool,
    last_sample: Option<Ps>,
    last_shift: Option<Ps>,
    last_rise: Option<Ps>,
    last_fall: Option<Ps>,
    last_change: [Option<Ps>; 4],
    clocks: u64,
    op: u8,
    op_bits: u32,
    prev_write_class: bool,
    /// the time a chip-select rise ended a Write Status Register instruction
    wrsr_rise: Option<Ps>,
    /// the last time /WP (IO2) changed while the controller drove it before and after
    wp_change: Option<Ps>,
    prev_c_oe: u8,
    wp_checked: bool,
    /// the instant /HOLD last returned HIGH (the held output bit reappears at once: no clock-to-output timing applies to that change)
    hold_rel: Option<Ps>,
    shqz_reported: bool,
    contention: bool,
    init: bool,
    pub violations: Vec<Violation<Rule>>,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        Checker {
            cfg,
            prev: Pins { sclk: cfg.mode.cpol, cs_n: true, io: 0 },
            c_oe: 0,
            t_oe: 0,
            cs_fall: None,
            cs_rise: None,
            last_sclk_edge: None,
            first_edge_seen: false,
            last_sample: None,
            last_shift: None,
            last_rise: None,
            last_fall: None,
            last_change: [None; 4],
            clocks: 0,
            op: 0,
            op_bits: 0,
            prev_write_class: false,
            wrsr_rise: None,
            wp_change: None,
            prev_c_oe: 0,
            wp_checked: false,
            hold_rel: None,
            shqz_reported: false,
            contention: false,
            init: false,
            violations: Vec::new(),
        }
    }

    fn v(&mut self, rule: Rule, t: Ps, msg: String) {
        self.violations.push(Violation { rule, t, msg });
    }

    fn gap(&mut self, rule: Rule, t: Ps, since: Option<Ps>, min: Ps, what: &str) {
        if let Some(s) = since {
            let d = t.saturating_sub(s);
            if d < min {
                self.v(rule, t, format!("{what}: {d} ps < min {min} ps"));
            }
        }
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.violations)
    }

    /// Observe the pins and the lanes each side drives (`c_oe`, `t_oe`) at time `t`.
    pub fn eval(&mut self, t: Ps, pins: &Pins, c_oe: u8, t_oe: u8) {
        if !self.init {
            // the first observation defines the starting levels (chip select is assumed deselected)
            self.init = true;
            self.prev = Pins { sclk: pins.sclk, cs_n: true, io: pins.io };
        }
        let p = self.prev;
        self.c_oe = c_oe;
        self.t_oe = t_oe;
        if p.cs_n && !pins.cs_n {
            self.cs_fall_event(t);
        }
        if pins.sclk != p.sclk {
            self.sclk_event(t, pins);
        }
        if !p.cs_n && pins.cs_n {
            self.cs_rise_event(t, pins);
        }
        // a /WP level change: the lane changes while the controller drives it, before and after (starting or stopping to drive is not a change)
        if (pins.io ^ p.io) & 0b0100 != 0
            && self.c_oe & 0b0100 != 0
            && self.prev_c_oe & 0b0100 != 0
            && (pins.cs_n || self.op_bits < 8 || is_wrsr(self.op))
        {
            self.wp_change = Some(t);
            if pins.cs_n
                && self.cfg.srp
                && self.cfg.tshwl > 0
                && let Some(r) = self.wrsr_rise
                && t.saturating_sub(r) < self.cfg.tshwl
            {
                self.v(Rule::Tshwl, t, format!("/WP changed {} ps after a Write Status Register instruction ended < min {} ps", t - r, self.cfg.tshwl));
            }
        }
        // /HOLD (IO3, driven by the controller) returning HIGH while selected: the held output bit reappears, timed from that edge
        if pins.io & 8 != 0 && p.io & 8 == 0 && !pins.cs_n && c_oe & 8 != 0 {
            self.last_shift = Some(t);
            self.hold_rel = Some(t);
        }
        if pins.io != p.io {
            for l in 0..4 {
                if (pins.io ^ p.io) >> l & 1 != 0 {
                    self.lane_event(t, l, pins);
                }
            }
        }
        if pins.cs_n {
            if self.t_oe != 0
                && !self.shqz_reported
                && let Some(r) = self.cs_rise
                && t.saturating_sub(r) > self.cfg.tshqz
            {
                self.shqz_reported = true;
                let m = self.t_oe;
                self.v(Rule::Tshqz, t, format!("target still drives lanes {m:#06b} {} ps after chip select rose", t - r));
            }
        } else {
            let both = self.c_oe & self.t_oe & 0xf;
            if both != 0 && !self.contention {
                self.contention = true;
                self.v(Rule::Contention, t, format!("lanes {both:#06b} driven by both sides"));
            } else if both == 0 {
                self.contention = false;
            }
        }
        self.prev = *pins;
        self.prev_c_oe = c_oe;
    }

    fn cs_fall_event(&mut self, t: Ps) {
        let cfg = self.cfg;
        if self.prev.sclk != cfg.mode.cpol {
            self.v(Rule::IdleAtCsFall, t, "SCLK not at its idle level when chip select fell".into());
        }
        self.gap(Rule::Tchsl, t, self.last_sclk_edge, cfg.tchsl, "SCLK edge to chip-select fall");
        let need = if cfg.flash_aware && self.prev_write_class { cfg.tshsl2 } else { cfg.tshsl1 };
        self.gap(Rule::Tshsl, t, self.cs_rise, need, "chip select HIGH time");
        self.cs_fall = Some(t);
        self.first_edge_seen = false;
        self.clocks = 0;
        self.op = 0;
        self.op_bits = 0;
        self.last_sample = None;
        self.last_shift = None;
        self.last_rise = None;
        self.last_fall = None;
        self.contention = false;
        self.wp_checked = false;
    }

    fn cs_rise_event(&mut self, t: Ps, pins: &Pins) {
        let cfg = self.cfg;
        if pins.sclk != cfg.mode.cpol {
            self.v(Rule::IdleAtCsRise, t, "SCLK not at its idle level when chip select rose".into());
        }
        self.gap(Rule::Tchsh, t, self.last_sclk_edge.filter(|_| self.first_edge_seen), cfg.tchsh, "last SCLK edge to chip-select rise");
        if cfg.whole_bytes && !self.clocks.is_multiple_of(8) {
            self.v(Rule::WholeBytes, t, format!("{} SCLK cycles in the transfer", self.clocks));
        }
        self.prev_write_class = is_write_class(self.op);
        self.wrsr_rise = (self.op_bits == 8 && is_wrsr(self.op)).then_some(t);
        self.cs_rise = Some(t);
        self.shqz_reported = false;
    }

    fn sclk_event(&mut self, t: Ps, pins: &Pins) {
        let cfg = self.cfg;
        if pins.cs_n {
            match self.cs_rise {
                Some(r) if cfg.tshch > 0 && t.saturating_sub(r) < cfg.tshch => {
                    self.v(Rule::Tshch, t, format!("SCLK edge {} ps after chip select rose < min {} ps", t - r, cfg.tshch));
                }
                _ => self.v(Rule::ClockWhileDeselected, t, "SCLK edge while chip select is HIGH".into()),
            }
            self.last_sclk_edge = Some(t);
            return;
        }
        if !self.first_edge_seen {
            self.first_edge_seen = true;
            self.gap(Rule::Tslch, t, self.cs_fall, cfg.tslch, "chip-select fall to the first SCLK edge");
        }
        self.last_sclk_edge = Some(t);
        let rising = pins.sclk;
        // clock shape
        if rising {
            if let (Some(pr), Some(f)) = (self.last_rise, self.last_fall) {
                let period = t - pr;
                if period < cfg.min_period {
                    self.v(Rule::MinPeriod, t, format!("SCLK period {period} ps < min {} ps", cfg.min_period));
                }
                let (high, low) = (f.saturating_sub(pr), t.saturating_sub(f));
                if high * 100 < cfg.duty_pct * period || low * 100 < cfg.duty_pct * period {
                    self.v(Rule::Duty, t, format!("SCLK high {high} ps / low {low} ps of a {period} ps period"));
                }
            }
            self.last_rise = Some(t);
        } else {
            self.last_fall = Some(t);
        }
        if rising == cfg.mode.sample_on_rising() {
            // sample edge
            self.clocks += 1;
            self.sample_edge(t, pins);
        } else {
            self.last_shift = Some(t);
        }
    }

    fn sample_edge(&mut self, t: Ps, pins: &Pins) {
        let cfg = self.cfg;
        for l in 0..4u8 {
            let bit = 1 << l;
            if self.c_oe & bit != 0
                && let Some(c) = self.last_change[l as usize]
                && t.saturating_sub(c) < cfg.tdvch
                && c <= t
            {
                self.v(Rule::Tdvch, t, format!("lane {l} changed {} ps before the sample edge < min {} ps", t - c, cfg.tdvch));
            }
        }
        if self.op_bits < 8 {
            self.op = (self.op << 1) | (pins.io & 1);
            self.op_bits += 1;
            if self.op_bits == 8 && is_wrsr(self.op) && self.cfg.srp && self.cfg.twhsl > 0 && !self.wp_checked {
                // the instruction is known now: /WP must have been stable since tWHSL before chip select fell
                self.wp_checked = true;
                if let (Some(ch), Some(fall)) = (self.wp_change, self.cs_fall)
                    && ch + self.cfg.twhsl > fall
                {
                    self.v(Rule::Twhsl, t, format!("/WP changed {} ps before chip select fell (or after it) < min {} ps", fall.saturating_sub(ch), self.cfg.twhsl));
                }
            }
        }
        self.last_sample = Some(t);
    }

    fn lane_event(&mut self, t: Ps, l: u32, pins: &Pins) {
        let cfg = self.cfg;
        let resumed = self.hold_rel == Some(t);
        if !pins.cs_n
            && !resumed
            && self.t_oe >> l & 1 != 0
            && let Some(s) = self.last_shift
            && t.saturating_sub(s) > cfg.tclqv
        {
            self.v(Rule::Tclqv, t, format!("lane {l} changed {} ps after the shift edge > max {} ps", t - s, cfg.tclqv));
        }
        if !pins.cs_n
            && !resumed
            && cfg.tclqx > 0
            && self.t_oe >> l & 1 != 0
            && let Some(s) = self.last_shift
            && t.saturating_sub(s) < cfg.tclqx
        {
            self.v(Rule::Tclqx, t, format!("lane {l} changed {} ps after the shift edge < min {} ps", t - s, cfg.tclqx));
        }
        if !pins.cs_n
            && self.c_oe >> l & 1 != 0
            && let Some(s) = self.last_sample
            && t.saturating_sub(s) < cfg.tchdx
        {
            self.v(Rule::Tchdx, t, format!("lane {l} changed {} ps after the sample edge < min {} ps", t - s, cfg.tchdx));
        }
        self.last_change[l as usize] = Some(t);
    }
}
