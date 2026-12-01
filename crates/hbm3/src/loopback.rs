// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The loopback test modes (JESD238B.01 §6.8) and the IEEE 1500 instructions that read and write their registers (§13.5.7 DWORD_MISR, §13.5.8 AWORD_MISR,
//! §13.5.10 AWORD_MISR_CONFIG, §13.5.14 READ_LFSR_COMPARE_STICKY).
//!
//! The engine is the Galois MISR / LFSR of Figure 68, stage `i` having the input `In_i` and the function table of Table 54 (Register = the inputs, LFSR = the shifted
//! feedback only, MISR = both; the preset replaces the reset). DWORD: one 40-bit register per byte, f(x) = X40 + X38 + X21 + X19 + 1 (§6.8.1.2), clocked once per four UI
//! (Q0..Q3 of the signals DBI, DQ7..DQ0, ECC / SEV of the byte, register bit 39 - 4 j - q = signal j at UI q, Table 116). AWORD: one 38-bit register,
//! f(x) = X38 + X6 + X5 + X + 1 (§6.8.1.1), clocked once per CK cycle (rising and falling sample of R1 R2 R3 R0 R4..R9 ARFU C7..C0, bit 37 - 2 j - (0 rise, 1 fall), Table 117).
//!
//! Defined here (the text leaves them open): the stage `i` input is the register bit `i` of the table order; the Register mode keeps UI 4-7 of the most recent write
//! (Table 19 note 2 allows either half or all of it); MISR, compare and register-mode reads return the register UI 0-3 repeated at UI 4-7; a DWORD_MISR /
//! AWORD_MISR capture leaves the register unchanged; unknown (X) write data is captured as 0 (the X write data are reported by rule x_data); DPAR on a sticky read is
//! DQ2 like the other loopback reads; tSMISR (Table 134 note 11) and tCMISR (note 16) are blank in the table: 100 ns each.

use crate::datapath::{Burst, OutUi};
use crate::device::{Channel, Mode};
use crate::pins::PinsIn;
use crate::port1500::op;
use crate::rules::Rule;

pub const DW_BITS: u32 = 40;
pub const AW_BITS: u32 = 38;
/// The preset of the DWORD register: Rise bit 1, Fall bit 0 on every signal (§6.8.2 i): AAAAAAAAAAh.
pub const DW_PRESET: u64 = 0xAA_AAAA_AAAA;
/// The preset of the AWORD register: 2AAAAAAAAAh.
pub const AW_PRESET: u64 = 0x2A_AAAA_AAAA;
/// The terms below X^n of f(x), including the constant 1.
pub const DW_POLY: u64 = 1 << 38 | 1 << 21 | 1 << 19 | 1;
pub const AW_POLY: u64 = 1 << 6 | 1 << 5 | 1 << 1 | 1;
/// tSMISR and tCMISR (ps): blank in Table 134, defined here.
pub const T_SMISR_PS: u64 = 100_000;
pub const T_CMISR_PS: u64 = 100_000;

/// The function of Table 54 selected through M1 M0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Lfsr,
    Register,
    Misr,
}

/// One clock of the Galois register of `n` stages with the feedback terms `poly` (Figure 68): the register shifts up, the stage of every term takes the old MSB.
pub fn galois(s: u64, n: u32, poly: u64) -> u64 {
    let mask = (1u64 << n) - 1;
    let msb = s >> (n - 1) & 1;
    ((s << 1) & mask) ^ if msb == 1 { poly } else { 0 }
}

/// One clock with the parallel inputs `input` under the function table.
pub fn step(s: u64, n: u32, poly: u64, f: Func, input: u64) -> u64 {
    match f {
        Func::Lfsr => galois(s, n, poly),
        Func::Register => input,
        Func::Misr => galois(s, n, poly) ^ input,
    }
}

/// The 40-bit input of one byte from the ten signals (DBI, DQ7..DQ0, ECC / SEV) at four UI: `sig[j]` bit q = signal j at UI q.
pub fn dword_input(sig: &[u8; 10]) -> u64 {
    let mut v = 0u64;
    for (j, s) in sig.iter().enumerate() {
        for q in 0..4 {
            v |= (u64::from(s >> q & 1)) << (39 - 4 * j - q);
        }
    }
    v
}

/// The ten signals (bit q = UI q) of a 40-bit register: the inverse of [`dword_input`].
pub fn dword_signals(reg: u64) -> [u8; 10] {
    let mut sig = [0u8; 10];
    for (j, s) in sig.iter_mut().enumerate() {
        for q in 0..4 {
            *s |= ((reg >> (39 - 4 * j - q) & 1) as u8) << q;
        }
    }
    sig
}

/// The AWORD signals in register order (Table 117): R1 R2 R3 R0 R4..R9, ARFU, C7..C0.
pub fn aword_signals(p: &PinsIn) -> [bool; 19] {
    let r = |i: u32| p.r.get(i).unwrap_or(false);
    let c = |i: u32| p.c.get(i).unwrap_or(false);
    [r(1), r(2), r(3), r(0), r(4), r(5), r(6), r(7), r(8), r(9), p.arfu.get(0).unwrap_or(false), c(7), c(6), c(5), c(4), c(3), c(2), c(1), c(0)]
}

/// The 38-bit AWORD input of the rising and falling samples.
pub fn aword_input(rise: &[bool; 19], fall: &[bool; 19]) -> u64 {
    let mut v = 0u64;
    for j in 0..19 {
        v |= (rise[j] as u64) << (37 - 2 * j) | (fall[j] as u64) << (36 - 2 * j);
    }
    v
}

/// State of the loopback logic of one channel.
#[derive(Clone, Debug)]
pub struct Loopback {
    /// DWORD registers [DWORD][byte], 40 bits each; the sticky bits per byte in the layout of Table 123 (bit 9 DBI, 8..1 DQ7..DQ0, 0 ECC / SEV).
    pub misr: [[u64; 4]; 2],
    pub sticky: [[u16; 4]; 2],
    /// AWORD_MISR_CONFIG: ENABLE, MODE, the 38-bit register, the sticky bits (bit 18 = R1 ... bit 0 = C0), the first-cycle filter.
    pub aw_en: bool,
    pub aw_mode: u8,
    pub aw_misr: u64,
    pub aw_sticky: u32,
    pub aw_filter: bool,
    pub aw_rise: [bool; 19],
    pub aw_have_rise: bool,
    /// Time (ps) of the last AWORD_MISR_CONFIG update with ENABLE (tCMISR) and of the last register clock (tSMISR).
    pub cfg_ps: Option<u64>,
    pub clk_ps: Option<u64>,
}

impl Default for Loopback {
    fn default() -> Self {
        Loopback {
            misr: [[DW_PRESET; 4]; 2],
            sticky: [[0; 4]; 2],
            aw_en: false,
            aw_mode: 0,
            aw_misr: AW_PRESET,
            aw_sticky: 0,
            aw_filter: false,
            aw_rise: [false; 19],
            aw_have_rise: false,
            cfg_ps: None,
            clk_ps: None,
        }
    }
}

impl Loopback {
    pub fn dword_preset(&mut self) {
        self.misr = [[DW_PRESET; 4]; 2];
        self.sticky[0] = [0; 4];
        self.sticky[1] = [0; 4];
    }
}

/// Table 18 MR7 fields: OP0 loopback enable, OP[5:3] control, OP1 read mux.
impl crate::mr::ModeRegisters {
    pub fn lb_en(&self) -> bool {
        self.f(7, 0, 1) == 1
    }
    pub fn lb_ctl(&self) -> u32 {
        self.f(7, 3, 3)
    }
    pub fn lb_mux(&self) -> bool {
        self.f(7, 1, 1) == 1
    }
}

impl Channel {
    /// Is a DWORD loopback mode enabled (MR7 OP0)?
    pub(crate) fn lb_dword(&self) -> bool {
        self.mr.lb_en()
    }

    /// MR7 was written: a Preset code with the loopback enabled presets the registers and clears the sticky bits (Table 18).
    pub(crate) fn lb_mr7_written(&mut self) {
        if self.mr.lb_en() {
            if self.lb.aw_en {
                self.report(Rule::lb_both, Some("MRS"), None, "DWORD loopback enabled while the AWORD MISR modes are on (§6.8.2 a)".into());
            }
            if self.mr.lb_ctl() == 0 {
                self.lb.dword_preset();
            }
        }
    }

    /// The read data of one DWORD for the current MR7 setting (Table 19); LFSR reads advance the registers, two steps per burst.
    pub(crate) fn lb_read_outs(&mut self, pc: usize) -> [OutUi; 8] {
        let mut out = [OutUi::default(); 8];
        let (mux, ctl) = (self.mr.lb_mux(), self.mr.lb_ctl());
        for byte in 0..4usize {
            let mut sig = [[0u8; 10]; 2];
            if mux {
                let st = self.lb.sticky[pc][byte];
                for (j, s) in sig[0].iter_mut().enumerate() {
                    *s = if st >> (9 - j) & 1 == 1 { 0xf } else { 0 };
                }
                sig[1] = sig[0];
            } else if ctl == 1 {
                let r0 = self.lb.misr[pc][byte];
                let r1 = galois(r0, DW_BITS, DW_POLY);
                sig = [dword_signals(r0), dword_signals(r1)];
                self.lb.misr[pc][byte] = galois(r1, DW_BITS, DW_POLY);
            } else {
                let s = dword_signals(self.lb.misr[pc][byte]);
                sig = [s, s];
            }
            for (k, o) in out.iter_mut().enumerate() {
                let (g, q) = (k / 4, k % 4);
                let bit = |j: usize| (sig[g][j] >> q & 1) as u32;
                o.dbi |= (bit(0) as u8) << byte;
                for dq in 0..8usize {
                    o.dq |= bit(8 - dq) << (8 * byte + dq);
                }
                match byte {
                    0 | 1 => o.ecc |= (bit(9) as u8) << byte,
                    _ => o.sev |= (bit(9) as u8) << (byte - 2),
                }
            }
        }
        for o in out.iter_mut() {
            // DPAR carries a copy of DQ2 without the parity latency (§6.8.2 g)
            o.dpar = o.dq >> 2 & 1 == 1;
        }
        out
    }

    /// A write burst completed in a DWORD loopback mode: clock the byte registers twice (UI 0-3, UI 4-7).
    pub(crate) fn lb_commit_write(&mut self, d: usize, b: &Burst) {
        let ctl = self.mr.lb_ctl();
        if self.mr.lb_mux() && ctl > 4 {
            return;
        }
        let func = match ctl {
            2 => Func::Register,
            3 => Func::Misr,
            4 => Func::Lfsr,
            _ => return,
        };
        for g in 0..2usize {
            for byte in 0..4usize {
                let mut sig = [0u8; 10];
                for q in 0..4usize {
                    let k = 4 * g + q;
                    let dbi = if b.wdbi { b.dbi[k] >> byte & 1 } else { 0 };
                    sig[0] |= dbi << q;
                    for dq in 0..8usize {
                        sig[8 - dq] |= ((b.dq[k] >> (8 * byte + dq) & 1) as u8) << q;
                    }
                    let e = if byte < 2 { b.ecc[k] >> byte & 1 } else { b.sevin[k] >> (byte - 2) & 1 };
                    sig[9] |= e << q;
                }
                let input = dword_input(&sig);
                let s = self.lb.misr[d][byte];
                if ctl == 4 {
                    // LFSR compare: the register predicts the four UI of every signal; a mismatch sets the sticky bit of the signal
                    let exp = dword_signals(s);
                    let mut st = self.lb.sticky[d][byte];
                    for j in 0..10 {
                        if exp[j] != sig[j] {
                            st |= 1 << (9 - j);
                        }
                    }
                    self.lb.sticky[d][byte] = st;
                }
                self.lb.misr[d][byte] = step(s, DW_BITS, DW_POLY, func, input);
            }
        }
        self.lb.clk_ps = Some(self.now);
    }

    /// Column bus in power-down / self refresh / initialisation with the DWORD loopback enabled (§6.8.2 c): RD, WR, CNOP and the MR7 / MR15 MRS only.
    pub(crate) fn lb_col_beat(&mut self, t: u64, rising: bool, p: &PinsIn) {
        use crate::command::{ColCmd, ColKind, decode_col, decode_col_first};
        if !p.c.is_known(0xff) {
            self.report(Rule::x_cmd, None, None, "column bus unknown at a CK edge in a DWORD loopback mode".into());
            self.col_first = None;
            return;
        }
        let c = p.c.val as u16;
        let hc = self.hc;
        if rising {
            self.col_first = None;
            match decode_col_first(c) {
                Ok(ColKind::Cnop) | Err(_) => {}
                Ok(ColKind::Rd { ap: true }) => {
                    self.report(Rule::lb_cmd, Some("RDA"), None, "RDA in a DWORD loopback mode (only RD, WR, CNOP and the MR7 / MR15 MRS are allowed)".into())
                }
                Ok(ColKind::Wr { ap: true }) => {
                    self.report(Rule::lb_cmd, Some("WRA"), None, "WRA in a DWORD loopback mode (only RD, WR, CNOP and the MR7 / MR15 MRS are allowed)".into())
                }
                Ok(_) => self.col_first = Some((c, hc, t, true)),
            }
        } else if let Some((first, h0, t0, _)) = self.col_first.take() {
            match decode_col(first, c) {
                Ok(ColCmd::Rd { bank, col, ap: false }) => self.exec_rd(bank, col, false, h0, t0),
                Ok(ColCmd::Wr { bank, col, ap: false }) => self.exec_wr(bank, col, false, h0, t0),
                Ok(ColCmd::Mrs { ma, op }) => {
                    if ma == 7 || ma == 15 {
                        self.exec_mrs(ma, op, h0, t0);
                    } else {
                        self.report(Rule::lb_cmd, Some("MRS"), None, format!("MRS to MR{ma} in a DWORD loopback mode (only MR7 and MR15 are allowed)"));
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------ AWORD
    /// A CK edge with the AWORD MISR modes on (§6.8.2 d, n, o): command decode is off, every cycle after the filtered first one is processed.
    pub(crate) fn lb_aword_edge(&mut self, t: u64, rising: bool, p: &PinsIn) {
        if !(p.r.is_known(0x3ff) && p.c.is_known(0xff) && p.arfu.is_known(1)) {
            self.report(Rule::x_cmd, None, None, "AWORD signal unknown at a CK edge in an AWORD MISR mode".into());
        }
        let hc = self.hc;
        if self.mr.capar() {
            let sum = p.r.val.count_ones() + p.c.val.count_ones() + p.apar.val.count_ones() + p.arfu.val.count_ones();
            if sum % 2 == 1 {
                self.report(Rule::ca_parity_error, None, None, format!("odd parity on R/C/ARFU/APAR at hc {hc} (AWORD MISR mode)"));
                let d = (2 * self.cfg.vendor.tparac_ps).div_ceil(self.cfg.tck_ps as u64);
                self.aerr_win.push((hc + d, hc + d + 2));
            }
        }
        let sig = aword_signals(p);
        if rising {
            if let Some(c) = self.lb.cfg_ps.take() {
                let lim = self.lit("tCMISR", T_CMISR_PS);
                if t - c < lim {
                    self.report(Rule::tCMISR, None, None, format!("CK edge {} ps after the AWORD_MISR_CONFIG update, tCMISR = {lim} ps", t - c));
                }
            }
            self.lb.aw_rise = sig;
            self.lb.aw_have_rise = true;
            return;
        }
        if !self.lb.aw_have_rise {
            return;
        }
        self.lb.aw_have_rise = false;
        if self.lb.aw_filter {
            // the first received CK cycle is a preamble: nothing is processed (Figure 69)
            self.lb.aw_filter = false;
            return;
        }
        let input = aword_input(&self.lb.aw_rise, &sig);
        let s = self.lb.aw_misr;
        match self.lb.aw_mode {
            1 => {
                let exp = s;
                let mut st = self.lb.aw_sticky;
                for j in 0..19 {
                    let e = exp >> (36 - 2 * j) & 3;
                    let g = input >> (36 - 2 * j) & 3;
                    if e != g {
                        st |= 1 << (18 - j);
                    }
                }
                self.lb.aw_sticky = st;
                self.lb.aw_misr = galois(s, AW_BITS, AW_POLY);
            }
            2 => self.lb.aw_misr = input,
            3 => self.lb.aw_misr = step(s, AW_BITS, AW_POLY, Func::Misr, input),
            _ => {}
        }
        self.lb.clk_ps = Some(t);
    }

    /// The AWORD_MISR_CONFIG update (Table 119).
    fn lb_aword_config(&mut self) {
        let w = self.wsp.wdr.clone();
        let en = w.get(2).copied().unwrap_or(false);
        let mode = (w.first().copied().unwrap_or(false) as u8) | (w.get(1).copied().unwrap_or(false) as u8) << 1;
        if en {
            if !matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh | Mode::PdInit) || self.lb_ck_toggling() {
                self.report(Rule::aword_entry, None, None, "AWORD MISR modes enabled outside precharge power-down / self refresh / initialisation or with CK toggling (§6.8.2 b)".into());
            }
            if self.lb_dword() {
                self.report(Rule::lb_both, None, None, "AWORD MISR modes enabled while the DWORD loopback is enabled (§6.8.2 a)".into());
            }
            self.lb.cfg_ps = Some(self.now);
        }
        self.lb.aw_en = en;
        self.lb.aw_mode = mode;
        if en && mode == 0 {
            self.lb.aw_misr = AW_PRESET;
            self.lb.aw_sticky = 0;
            self.lb.aw_filter = true;
            self.lb.aw_have_rise = false;
        }
    }

    /// CK is toggling when its last edge is less than two clock periods old.
    fn lb_ck_toggling(&self) -> bool {
        self.last_edge_t.is_some_and(|e| self.now.saturating_sub(e) < 2 * self.cfg.tck_ps as u64)
    }

    // ------------------------------------------------------------------------------------------------------ IEEE 1500
    pub(crate) fn lb_len(instr: u8) -> Option<usize> {
        Some(match instr {
            op::DWORD_MISR => 320,
            op::AWORD_MISR => 38,
            op::AWORD_MISR_CONFIG => 8,
            op::READ_LFSR_COMPARE_STICKY => 99,
            _ => return None,
        })
    }

    pub(crate) fn lb_capture(&mut self, instr: u8) -> Vec<bool> {
        let n = Self::lb_len(instr).unwrap_or(1);
        let mut b = vec![false; n];
        if matches!(instr, op::DWORD_MISR | op::AWORD_MISR)
            && let Some(c) = self.lb.clk_ps
        {
            let lim = self.lit("tSMISR", T_SMISR_PS);
            if self.now.saturating_sub(c) < lim {
                self.report(Rule::tSMISR, None, None, format!("MISR captured {} ps after the last data capture, tSMISR = {lim} ps", self.now.saturating_sub(c)));
            }
        }
        match instr {
            op::DWORD_MISR => {
                for d in 0..2 {
                    for byte in 0..4 {
                        let r = self.lb.misr[d][byte];
                        for i in 0..40 {
                            b[160 * d + 40 * byte + i] = r >> i & 1 == 1;
                        }
                    }
                }
            }
            op::AWORD_MISR => {
                for (i, x) in b.iter_mut().enumerate() {
                    *x = self.lb.aw_misr >> i & 1 == 1;
                }
            }
            op::READ_LFSR_COMPARE_STICKY => {
                for byte in 0..4 {
                    for i in 0..10 {
                        b[10 * byte + i] = self.lb.sticky[0][byte] >> i & 1 == 1;
                        b[59 + 10 * byte + i] = self.lb.sticky[1][byte] >> i & 1 == 1;
                    }
                }
                // the AWORD bit of signal j (R1 first) is at WDR bit 58 - j
                for j in 0..19 {
                    b[58 - j] = self.lb.aw_sticky >> (18 - j) & 1 == 1;
                }
            }
            _ => {}
        }
        b
    }

    pub(crate) fn lb_update(&mut self, instr: u8) {
        match instr {
            op::DWORD_MISR => {
                let w = self.wsp.wdr.clone();
                for d in 0..2 {
                    for byte in 0..4 {
                        let mut r = 0u64;
                        for i in 0..40 {
                            r |= (w[160 * d + 40 * byte + i] as u64) << i;
                        }
                        self.lb.misr[d][byte] = r;
                    }
                }
            }
            op::AWORD_MISR_CONFIG => self.lb_aword_config(),
            _ => {}
        }
    }

    /// RESET_n low or WRST_n low: the registers return to the preset; WRST_n alone ends the AWORD modes (§6.8.2 b).
    pub(crate) fn lb_reset(&mut self) {
        self.lb = Loopback::default();
    }

    pub(crate) fn lb_wrst(&mut self) {
        self.lb.aw_en = false;
        self.lb.aw_mode = 0;
    }
}
