// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The loopback test modes of JESD235D §6.9 and the IEEE 1500 instructions that read and write their registers (§13.2.3.10 DWORD_MISR, §13.2.3.11 AWORD_MISR, §13.2.3.13 MISR_MASK,
//! §13.2.3.14 AWORD_MISR_CONFIG, §13.2.3.18 READ_LFSR_COMPARE_STICKY).
//!
//! The engine is the Galois MISR / LFSR of Figure 84 / Table 47. DWORD: one 20-bit register per byte, f(x) = X20 + X17 + 1, clocked once per DDR cycle (two UI: a Rise and a Fall bit per signal of
//! DBI, DQ7 .. DQ0, DM; register bit 18 - 2 j + u = signal j at UI u, so Fall at 19 - 2 j and Rise at 18 - 2 j, Table 94); the four DWORDs of a channel give 320 bits. AWORD: 30 bits, f(x) = X30 + X6 + X4 + X + 1,
//! or 34 bits, f(x) = X34 + X27 + X2 + X + 1 (POLYNOMIAL_SELECT, devices with R6 and C8), one clock per CK cycle over R5 .. R0 (R6), C7 .. C4, CKE, C3 .. C0 (C8) (Table 95). Presets: 0xAAAAA (Rise bit 0, Fall bit 1),
//! 0x2AAAAAAA and 0x2AAAAAAAA. CKE is an SDR signal: it is sampled on the rising edge only and fed to both of its register bits; the LFSR compare looks at the Rise bit only (§6.9.2 e).
//! MISR_MASK forces the masked inputs of the MISR and Register modes to 0 (§6.9.3; one signal per byte, one R or CKE and one C of the AWORD, Table 97): the LFSR compare modes are not masked (defined here).
//!
//! Defined here (the text leaves them open): the stage input of bit i is register bit i; Register mode keeps the last DDR cycle; MISR / compare / register reads return the register once per DDR cycle; the Rx path sampler
//! holds the last DDR cycle of the most recent write (every mode); unknown write data count as 0; DBI is assumed 0 when WDBI is off; the Mode 1 lane repair DBI zero rule (§6.9.2 i) is not modelled; tSMISR
//! (Table 105 note 11) is blank in the table: 100 ns, tCMISR (note 16) is the 100 ns of the timing table.

use crate::data::WriteBurst;
use crate::device::{Channel, Life, Pwr};
use crate::pins::Bits;
use crate::rules::Rule;

pub const DW_BITS: u32 = 20;
pub const DW_PRESET: u64 = 0xAAAAA;
pub const DW_POLY: u64 = 1 << 17 | 1;
pub const AW30: (u32, u64, u64) = (30, 1 << 6 | 1 << 4 | 1 << 1 | 1, 0x2AAA_AAAA);
pub const AW34: (u32, u64, u64) = (34, 1 << 27 | 1 << 2 | 1 << 1 | 1, 0x2_AAAA_AAAA);
/// tSMISR (ps): blank in Table 105 note 11, defined here.
pub const T_SMISR_PS: u64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Lfsr,
    Register,
    Misr,
}

/// One clock of the Galois register of `n` stages (Figure 84): the register shifts up, the stages of the feedback terms `poly` take the old MSB.
pub fn galois(s: u64, n: u32, poly: u64) -> u64 {
    let mask = (1u64 << n) - 1;
    let msb = s >> (n - 1) & 1;
    ((s << 1) & mask) ^ if msb == 1 { poly } else { 0 }
}

pub fn step(s: u64, n: u32, poly: u64, f: Func, input: u64) -> u64 {
    match f {
        Func::Lfsr => galois(s, n, poly),
        Func::Register => input,
        Func::Misr => galois(s, n, poly) ^ input,
    }
}

/// The 20-bit input of a byte from its ten signals (DBI, DQ7 .. DQ0, DM): `sig[j]` bit u = signal j at UI u (0 Rise, 1 Fall).
pub fn dword_input(sig: &[u8; 10]) -> u64 {
    let mut v = 0u64;
    for (j, s) in sig.iter().enumerate() {
        for u in 0..2 {
            v |= (u64::from(s >> u & 1)) << (18 - 2 * j + u);
        }
    }
    v
}

pub fn dword_signals(reg: u64) -> [u8; 10] {
    let mut sig = [0u8; 10];
    for (j, s) in sig.iter_mut().enumerate() {
        for u in 0..2 {
            *s |= ((reg >> (18 - 2 * j + u) & 1) as u8) << u;
        }
    }
    sig
}

/// The AWORD input of `n_sig` signals with their Rise / Fall samples: bit n - 2 - 2 j Rise, n - 1 - 2 j Fall.
pub fn aword_input(n: u32, rise: &[bool], fall: &[bool]) -> u64 {
    let mut v = 0u64;
    for j in 0..rise.len() {
        v |= (rise[j] as u64) << (n - 2 - 2 * j as u32) | (fall[j] as u64) << (n - 1 - 2 * j as u32);
    }
    v
}

/// State of the loopback logic of one channel.
#[derive(Clone, Debug)]
pub struct Loopback {
    pub misr: [[u64; 4]; 4],
    pub sticky: [[u16; 4]; 4],
    /// The Rx path sampler: the last DDR cycle of the most recent write.
    pub rx: [[u64; 4]; 4],
    pub aw_en: bool,
    pub aw_mode: u8,
    pub aw34: bool,
    pub aw_misr: u64,
    pub aw_sticky: u32,
    pub aw_filter: bool,
    pub cfg_ps: Option<u64>,
    pub clk_ps: Option<u64>,
}

impl Default for Loopback {
    fn default() -> Self {
        Loopback { misr: [[DW_PRESET; 4]; 4], sticky: [[0; 4]; 4], rx: [[DW_PRESET; 4]; 4], aw_en: false, aw_mode: 0, aw34: false, aw_misr: AW30.2, aw_sticky: 0, aw_filter: false, cfg_ps: None, clk_ps: None }
    }
}

impl Loopback {
    pub fn aword(&self) -> (u32, u64, u64) {
        if self.aw34 { AW34 } else { AW30 }
    }
}

impl Channel {
    pub(crate) fn lb_active(&self) -> bool {
        self.cfg.variant == crate::config::Variant::Hbm2
    }

    pub(crate) fn lb_dword(&self) -> bool {
        self.lb_active() && self.mr.v[7] & 1 == 1
    }

    fn lb_ctl(&self) -> u8 {
        self.mr.misr_ctl(self.cfg.variant)
    }

    /// MR7 was written (an MRS or MODE_REGISTER_DUMP_SET): the Preset code with the loopback enabled presets the registers and clears the sticky bits.
    pub(crate) fn lb_mr7_written(&mut self) {
        if !self.lb_dword() {
            return;
        }
        if self.lb.aw_en {
            self.viol(Rule::lb_both, "DWORD loopback enabled while the AWORD MISR modes are on (§6.9.2 a)");
        }
        if self.lb_ctl() == 0 {
            self.lb.misr = [[DW_PRESET; 4]; 4];
            self.lb.sticky = [[0; 4]; 4];
        }
    }

    /// The mask code of byte `byte` of DWORD `d` in MISR_MASK (Table 97): the index of the masked signal (0 = DBI .. 9 = DM) or None.
    fn lb_mask_signal(&self, d: usize, byte: usize) -> Option<usize> {
        let m = self.wsp.misr_mask;
        let field = match d {
            0 => m & 0xffff,
            1 => (m >> 16) & 0xffff,
            2 => (m >> 40) & 0xffff,
            _ => (m >> 56) & 0xffff,
        };
        match (field >> (4 * byte)) & 0xf {
            0 => Some(9),
            c @ 1..=8 => Some(9 - c as usize),
            9 => Some(0),
            _ => None,
        }
    }

    // ------------------------------------------------------------------------------------------------------ DWORD
    /// The read data of a DWORD loopback read: per beat the DQ bytes, the DM bits, the DBI bits of the DWORDs `ds`; LFSR reads advance the registers one step per DDR cycle.
    pub(crate) fn lb_read_beats(&mut self, bl: usize, ds: std::ops::Range<usize>) -> (Vec<(Bits, Bits)>, Vec<u32>) {
        let (ctl, mux) = (self.lb_ctl(), self.mr.read_mux());
        let mut beats: Vec<(Bits, Bits)> = vec![(Bits::known(0), Bits::known(0)); bl];
        let mut dbi = vec![0u32; bl];
        for d in ds {
            for byte in 0..4usize {
                let g = 4 * d + byte;
                for c in 0..bl / 2 {
                    let sig: [u8; 10] = if mux == 3 {
                        let st = self.lb.sticky[d][byte];
                        std::array::from_fn(|j| if st >> (9 - j) & 1 == 1 { 3 } else { 0 })
                    } else if mux == 2 {
                        dword_signals(self.lb.rx[d][byte])
                    } else if ctl == 1 {
                        let s = self.lb.misr[d][byte];
                        self.lb.misr[d][byte] = galois(s, DW_BITS, DW_POLY);
                        dword_signals(s)
                    } else {
                        dword_signals(self.lb.misr[d][byte])
                    };
                    for u in 0..2 {
                        let i = 2 * c + u;
                        dbi[i] |= u32::from(sig[0] >> u & 1) << g;
                        for dq in 0..8usize {
                            beats[i].0.val |= u128::from(sig[8 - dq] >> u & 1) << (8 * g + dq);
                        }
                        beats[i].1.val |= u128::from(sig[9] >> u & 1) << g;
                    }
                }
            }
        }
        (beats, dbi)
    }

    /// A write burst completed in a DWORD loopback mode: clock the byte registers once per DDR cycle and update the Rx path sampler.
    pub(crate) fn lb_commit(&mut self, b: &WriteBurst) {
        let ctl = self.lb_ctl();
        let func = match ctl {
            2 => Some(Func::Register),
            3 => Some(Func::Misr),
            4 => Some(Func::Lfsr),
            _ => None,
        };
        if b.pl != 0 && ctl == 2 {
            self.viol(Rule::lb_pl, format!("Register mode write with PL = {} (only PL = 0 is allowed, §6.9.4.2)", b.pl));
        }
        let ds = self.cfg.dwords_of(b.pc);
        let mut last = 0u64;
        for d in ds {
            for byte in 0..4usize {
                let g = 4 * d + byte;
                let mask = self.lb_mask_signal(d, byte);
                for c in 0..b.beats.len() / 2 {
                    let mut sig = [0u8; 10];
                    for u in 0..2 {
                        let beat = &b.beats[2 * c + u];
                        let bit = |bits: &Bits, i: u32| (bits.val >> i & 1 == 1 && bits.unk >> i & 1 == 0) as u8;
                        sig[0] |= (if b.dbi_en { bit(&beat.dbi, g as u32) } else { 0 }) << u;
                        for dq in 0..8usize {
                            sig[8 - dq] |= bit(&beat.dq, (8 * g + dq) as u32) << u;
                        }
                        sig[9] |= bit(&beat.dm, g as u32) << u;
                    }
                    self.lb.rx[d][byte] = dword_input(&sig);
                    if let Some(f) = func {
                        let s = self.lb.misr[d][byte];
                        if f == Func::Lfsr {
                            let exp = dword_signals(s);
                            let mut st = self.lb.sticky[d][byte];
                            for j in 0..10 {
                                if exp[j] != sig[j] {
                                    st |= 1 << (9 - j);
                                }
                            }
                            self.lb.sticky[d][byte] = st;
                        }
                        let mut sig_in = sig;
                        if let Some(j) = mask {
                            sig_in[j] = 0;
                        }
                        self.lb.misr[d][byte] = step(s, DW_BITS, DW_POLY, f, dword_input(&sig_in));
                    }
                }
            }
            last = last.max(self.last_dqs_for_hold[d].max(0) as u64);
        }
        self.lb.clk_ps = Some(last);
    }

    /// A cycle in power-down / self refresh with the DWORD loopback enabled, after tCPDED (§6.9.2 c): RNOP on the row bus, RD, WR, CNOP and the MR7 MRS on the column bus.
    pub(crate) fn lb_pd_cmds(&mut self, rr: &Bits, fr: &Bits, rc: &Bits, fc: &Bits) {
        use crate::command::{ColCmd, RowCmd};
        let row = crate::command::decode_row(&self.cfg, rr, fr, false, false);
        if row != RowCmd::Rnop {
            self.viol(Rule::lb_cmd, format!("row command {row:?} in a DWORD loopback mode (only RNOP is allowed)"));
        }
        let col = crate::command::decode_col(&self.cfg, rc, fc);
        match col {
            ColCmd::Cnop => {}
            ColCmd::Rd { ap: true, .. } | ColCmd::Wr { ap: true, .. } => self.viol(Rule::lb_cmd, "RDA / WRA in a DWORD loopback mode (only RD, WR, CNOP and the MR7 MRS are allowed)"),
            ColCmd::Mrs { mr, .. } if mr != 7 => self.viol(Rule::lb_cmd, format!("MRS to MR{mr} in a DWORD loopback mode (only MR7 is allowed)")),
            c => self.exec_col(c, rc, fc),
        }
    }

    // ------------------------------------------------------------------------------------------------------ AWORD
    /// One CK cycle with the AWORD modes on (§6.9.2 f, r, s): command decode is off, every cycle after the filtered first one is processed.
    pub(crate) fn lb_aword_cycle(&mut self, rr: &Bits, fr: &Bits, rc: &Bits, fc: &Bits, cke: bool) {
        let (nr, nc) = self.bus_widths();
        self.check_parity_inner(rr, fr, rc, fc, nr, nc);
        if let Some(c) = self.lb.cfg_ps.take() {
            let lim = self.need(Rule::tCMISR, self.t.ps("tCMISR"));
            if (self.t_rise as i64) - (c as i64) < lim {
                self.viol(Rule::tCMISR, format!("CK edge {} ps after the AWORD_MISR_CONFIG update, tCMISR = {lim} ps", self.t_rise as i64 - c as i64));
            }
        }
        self.lb.clk_ps = Some(self.now);
        if self.lb.aw_filter {
            self.lb.aw_filter = false;
            return;
        }
        let (n, poly, _) = self.lb.aword();
        // the signals in register order: R5 .. R0, (R6), C7 .. C4, CKE, C3 .. C0, (C8)
        let has34 = self.lb.aw34 && self.wsp.has_r6();
        let mut order: Vec<(bool, u32)> = (0..=5).rev().map(|i| (true, i)).collect(); // (is_row, bit)
        if has34 {
            order.push((true, 6));
        }
        order.extend((4..=7).rev().map(|i| (false, i)));
        order.push((false, 100)); // CKE
        order.extend((0..=3).rev().map(|i| (false, i)));
        if has34 {
            order.push((false, 8));
        }
        let mask = self.wsp.misr_mask;
        let (ra, ca) = ((mask >> 36 & 0xf) as u32, (mask >> 32 & 0xf) as u32);
        let masked = |is_row: bool, bit: u32| -> bool {
            if bit == 100 {
                return ra == 6;
            }
            if is_row {
                (bit <= 5 && ra == bit) || (bit == 6 && ra == 7)
            } else {
                ca == bit && bit <= 8
            }
        };
        let get = |is_row: bool, bit: u32, row: &Bits, col: &Bits| -> bool {
            if bit == 100 {
                return cke;
            }
            let b = if is_row { row } else { col };
            b.val >> bit & 1 == 1 && b.unk >> bit & 1 == 0
        };
        let (mut rise, mut fall) = (Vec::new(), Vec::new());
        for &(is_row, bit) in &order {
            rise.push(get(is_row, bit, rr, rc));
            fall.push(if bit == 100 { cke } else { get(is_row, bit, fr, fc) });
        }
        let mode = self.lb.aw_mode;
        let s = self.lb.aw_misr;
        match mode {
            4 => {
                let mut st = self.lb.aw_sticky;
                let nsig = order.len();
                for (j, &(_, bit)) in order.iter().enumerate() {
                    let rbit = s >> (n - 2 - 2 * j as u32) & 1 == 1;
                    let fbit = s >> (n - 1 - 2 * j as u32) & 1 == 1;
                    let bad = rise[j] != rbit || (bit != 100 && fall[j] != fbit);
                    if bad {
                        st |= 1 << (nsig - 1 - j);
                    }
                }
                self.lb.aw_sticky = st;
                self.lb.aw_misr = galois(s, n, poly);
            }
            2 | 3 => {
                for (j, &(is_row, bit)) in order.iter().enumerate() {
                    if masked(is_row, bit) {
                        rise[j] = false;
                        fall[j] = false;
                    }
                }
                let input = aword_input(n, &rise, &fall);
                self.lb.aw_misr = if mode == 2 { input } else { step(s, n, poly, Func::Misr, input) };
            }
            _ => {}
        }
    }

    /// The AWORD_MISR_CONFIG update (Table 98).
    pub(crate) fn lb_aword_config(&mut self, v: u8) {
        let en = v & 0x08 != 0;
        let mode = v & 7;
        if en {
            let toggling = (self.now as i64) - self.last_ck_edge_t < 2 * self.t.tck;
            if !(self.pwr != Pwr::Active || self.life == Life::Init) || toggling {
                self.viol(Rule::aword_entry, "AWORD MISR modes enabled outside precharge power-down / self refresh / initialisation or with CK toggling (§6.9.2 b)");
            }
            if self.lb_dword() {
                self.viol(Rule::lb_both, "AWORD MISR modes enabled while the DWORD loopback is enabled (§6.9.2 a)");
            }
            self.lb.cfg_ps = Some(self.now);
        }
        self.lb.aw_en = en;
        self.lb.aw_mode = mode;
        self.lb.aw34 = v & 0x80 != 0 && self.wsp.has_r6();
        if en && mode == 0 {
            self.lb.aw_misr = self.lb.aword().2;
            self.lb.aw_sticky = 0;
            self.lb.aw_filter = true;
        }
    }

    // ------------------------------------------------------------------------------------------------------ IEEE 1500
    /// WDR length of the loopback instructions.
    pub(crate) fn lb_len(&self, instr: u8) -> Option<usize> {
        let r6 = self.wsp.has_r6();
        Some(match instr {
            crate::port1500::op::DWORD_MISR => 320,
            crate::port1500::op::AWORD_MISR => self.lb.aword().0 as usize,
            crate::port1500::op::READ_LFSR_COMPARE_STICKY => {
                if r6 && self.lb.aw34 { 177 } else { 175 }
            }
            _ => return None,
        })
    }

    pub(crate) fn lb_capture(&mut self, instr: u8) -> Vec<bool> {
        use crate::port1500::op;
        let n = self.lb_len(instr).unwrap_or(1);
        let mut b = vec![false; n];
        if matches!(instr, op::DWORD_MISR | op::AWORD_MISR)
            && let Some(c) = self.lb.clk_ps
        {
            let lim = self.need(Rule::tSMISR, T_SMISR_PS as i64);
            if (self.now as i64) - (c as i64) < lim {
                self.viol(Rule::tSMISR, format!("MISR captured {} ps after the last data capture, tSMISR = {lim} ps", self.now as i64 - c as i64));
            }
        }
        match instr {
            op::DWORD_MISR => {
                for d in 0..4 {
                    for byte in 0..4 {
                        for i in 0..20 {
                            b[80 * d + 20 * byte + i] = self.lb.misr[d][byte] >> i & 1 == 1;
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
                let nsig = if n == 177 { 17 } else { 15 };
                let dw = |d: usize| -> usize {
                    match d {
                        0 => 0,
                        1 => 40,
                        2 => 80 + nsig,
                        _ => 120 + nsig,
                    }
                };
                for d in 0..4 {
                    for byte in 0..4 {
                        for i in 0..10 {
                            b[dw(d) + 10 * byte + i] = self.lb.sticky[d][byte] >> i & 1 == 1;
                        }
                    }
                }
                for j in 0..nsig {
                    b[80 + nsig - 1 - j] = self.lb.aw_sticky >> (nsig - 1 - j) & 1 == 1;
                }
            }
            _ => {}
        }
        b
    }

    /// UpdateWR of DWORD_MISR (the optional seed load) or AWORD_MISR_CONFIG.
    pub(crate) fn lb_update(&mut self, instr: u8, wdr: &[bool]) {
        use crate::port1500::op;
        match instr {
            op::DWORD_MISR => {
                for d in 0..4 {
                    for byte in 0..4 {
                        let mut r = 0u64;
                        for i in 0..20 {
                            r |= (wdr.get(80 * d + 20 * byte + i).copied().unwrap_or(false) as u64) << i;
                        }
                        self.lb.misr[d][byte] = r;
                    }
                }
            }
            op::AWORD_MISR_CONFIG => {
                let v = (0..8).fold(0u8, |a, i| a | (wdr.get(i).copied().unwrap_or(false) as u8) << i);
                self.lb_aword_config(v);
            }
            _ => {}
        }
    }

    /// WRST_n low ends the AWORD modes (§6.9.2 b).
    pub(crate) fn lb_wrst(&mut self) {
        self.lb.aw_en = false;
        self.lb.aw_mode = 0;
    }
}
