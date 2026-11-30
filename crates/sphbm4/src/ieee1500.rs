// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The IEEE 1500 test access port of a quad channel (JESD330-4 §13.2-§13.7, Tables 96-130, docs/ref/sphbm4/ieee1500.md).
//!
//! The port is independent of the channel cores: it owns the 14-bit WIR, the shift/update stages and the port timing checks, and talks
//! to the device through [`Wrapped`]. Capture on a rising WRCK edge, shift on rising edges, update on the falling edge (Fig 99).

use crate::mutation;
use crate::rules::Rule;

/// Instruction codes WIR[7:0] (Table 102).
pub mod instr {
    pub const BYPASS: u8 = 0x00;
    pub const EXTEST_RX: u8 = 0x01;
    pub const EXTEST_TX: u8 = 0x02;
    pub const HBM_RESET: u8 = 0x05;
    pub const MBIST: u8 = 0x06;
    pub const SOFT_REPAIR: u8 = 0x07;
    pub const HARD_REPAIR: u8 = 0x08;
    pub const DWORD_MISR: u8 = 0x09;
    pub const AWORD_MISR: u8 = 0x0A;
    pub const CHANNEL_ID: u8 = 0x0B;
    pub const AWORD_MISR_CONFIG: u8 = 0x0D;
    pub const DEVICE_ID: u8 = 0x0E;
    pub const TEMPERATURE: u8 = 0x0F;
    pub const MODE_REGISTER_DUMP_SET: u8 = 0x10;
    pub const READ_LFSR_COMPARE_STICKY: u8 = 0x11;
    pub const CHANNEL_DISABLE: u8 = 0x14;
    pub const CHANNEL_TEMPERATURE: u8 = 0x15;
    pub const WOSC_RUN: u8 = 0x16;
    pub const WOSC_COUNT: u8 = 0x17;
    pub const ECS_ERROR_LOG: u8 = 0x18;
    pub const HS_REP_CAP: u8 = 0x19;
    pub const SELF_REP: u8 = 0x1A;
    pub const SELF_REP_RESULTS: u8 = 0x1B;
    pub const TRAINING_CONTROL: u8 = 0x3D;
    pub const LANE_TIMING: u8 = 0x3E;
    pub const LANE_OFFSET: u8 = 0x3F;
}

/// Length in bits of the wrapper data register of an instruction (Table 102); `None` = unsupported code (BYPASS).
pub fn wdr_len(i: u8) -> Option<usize> {
    use instr::*;
    Some(match i {
        BYPASS => 1,
        EXTEST_RX | EXTEST_TX => 120,
        HBM_RESET => 1,
        MBIST => 1,
        SOFT_REPAIR | HARD_REPAIR => 25,
        DWORD_MISR => 320,
        AWORD_MISR => 38,
        CHANNEL_ID => 1,
        AWORD_MISR_CONFIG => 8,
        DEVICE_ID => 182,
        TEMPERATURE => 9,
        MODE_REGISTER_DUMP_SET => 160,
        READ_LFSR_COMPARE_STICKY => 99,
        CHANNEL_DISABLE => 1,
        CHANNEL_TEMPERATURE => 36,
        WOSC_RUN => 1,
        WOSC_COUNT => 25,
        ECS_ERROR_LOG => 216,
        HS_REP_CAP => 256,
        SELF_REP => 9,
        SELF_REP_RESULTS => 8,
        TRAINING_CONTROL => 16,
        LANE_TIMING | LANE_OFFSET => 664,
        _ => return None,
    })
}

/// The device side of the port.
pub trait Wrapped {
    /// HBM channel numbers of this quad (choice M9).
    fn channels(&self) -> [u8; 4];
    /// Capture event: the bits (LSB first) the WDR of `instr` loads for local channel `k` (`k` = 0 for quad-level WDRs).
    fn capture(&mut self, instr: u8, k: usize) -> Vec<bool>;
    /// Update event with the shifted-in bits (LSB first).
    fn update(&mut self, instr: u8, k: usize, bits: &[bool]);
    fn report(&mut self, rule: Rule, detail: String);
    /// The internal CK has started (the first frame was decoded): CHANNEL_DISABLE is no longer allowed (§13.5.16).
    fn ck_started(&self) -> bool {
        false
    }
}

/// Port state.
#[derive(Clone, Debug)]
pub struct Port {
    wrck: bool,
    wrck_rise_fs: Option<u64>,
    wrck_fall_fs: Option<u64>,
    wrst_low_fs: Option<u64>,
    wrst_n: bool,
    wrst_rise_fs: Option<u64>,
    /// 14-bit instruction (shift stage and update stage).
    wir_shift: u16,
    pub wir: u16,
    /// WDR shift stage (LSB first: index 0 is shifted out first).
    shift: Vec<bool>,
    selected_wir: bool,
    prev_sel: bool,
    prev_cap: bool,
    prev_shift: bool,
    prev_upd: bool,
    pub wso: bool,
    pub disabled: [bool; 4],
    /// All-channels flag of the last decoded WIR.
    pub reset_asserted: bool,
    last_reset_set_fs: Option<u64>,
    pub tck_min_fs: u64,
    pub tckh_frac_min: f64,
    pub tckl_frac_min: f64,
    /// tWRSTL, tRES (tPW_RESET) and tWINIT1 (in tCKTP) of Table 130
    pub twrstl_fs: u64,
    pub tres_fs: u64,
    pub twinit1_cycles: u64,
}

fn t130(id: &str) -> &'static crate::generated::TimingRow {
    crate::timing::row(id, "*").unwrap_or_else(|| panic!("timing.toml has no row {id}"))
}

impl Default for Port {
    fn default() -> Self {
        Port::new()
    }
}

impl Port {
    pub fn new() -> Port {
        Port {
            wrck: false,
            wrck_rise_fs: None,
            wrck_fall_fs: None,
            wrst_low_fs: Some(0),
            wrst_n: false,
            wrst_rise_fs: None,
            wir_shift: 0,
            wir: 0,
            shift: vec![false],
            selected_wir: false,
            prev_sel: false,
            prev_cap: false,
            prev_shift: false,
            prev_upd: false,
            wso: false,
            disabled: [false; 4],
            reset_asserted: false,
            last_reset_set_fs: None,
            tck_min_fs: crate::timing::ns_fs(t130("tCKTP").min.unwrap()) as u64,
            tckh_frac_min: t130("tCKTPH").min.unwrap(),
            tckl_frac_min: t130("tCKTPL").min.unwrap(),
            twrstl_fs: crate::timing::ns_fs(t130("tWRSTL").min.unwrap()) as u64,
            tres_fs: (t130("tRES").min.unwrap() * 1.0e9).round() as u64,
            twinit1_cycles: t130("tWINIT1").min.unwrap().round() as u64,
        }
    }

    pub fn instruction(&self) -> u8 {
        let i = (self.wir & 0xFF) as u8;
        if wdr_len(i).is_some() { i } else { instr::BYPASS }
    }

    /// Channels (local indices) selected by WIR[13:8] for per-channel instructions (Tables 99-100).
    pub fn selected(&self, chans: &[u8; 4]) -> [bool; 4] {
        let sel = ((self.wir >> 8) & 0x3F) as u8;
        let mut s = [false; 4];
        for k in 0..4 {
            let ch = chans[k];
            s[k] = match sel {
                0x00..=0x1F => sel == ch,
                0x38 => ch < 16,
                0x39 => ch >= 16,
                0x3A..=0x3D => (ch / 8) == sel - 0x3A,
                _ => true,
            } && !self.disabled[k];
        }
        s
    }

    /// Asynchronous reset by WRST_n LOW (§13.3.4): WIR to BYPASS, WDR stages cleared; disabled channels re-enable only through RESET_n and WRST_n.
    pub fn reset(&mut self) {
        self.wir = 0;
        self.wir_shift = 0;
        self.shift = vec![false];
        self.reset_asserted = false;
        self.wso = false;
    }

    /// Both RESET_n and WRST_n LOW again re-enable disabled channels (§13.5.16).
    pub fn reenable(&mut self) {
        self.disabled = [false; 4];
    }

    /// Evaluate the port at `t_fs`. `dev` receives capture/update events.
    #[allow(clippy::too_many_arguments)]
    pub fn eval(&mut self, t_fs: u64, wrck: Option<bool>, wrst_n: Option<bool>, wsi: Option<bool>, sel: Option<bool>, cap: Option<bool>, shift: Option<bool>, upd: Option<bool>, dev: &mut dyn Wrapped) {
        // WRST_n
        if let Some(w) = wrst_n {
            if !w && self.wrst_n {
                self.wrst_low_fs = Some(t_fs);
                self.reset();
            }
            if w && !self.wrst_n {
                if let Some(l) = self.wrst_low_fs
                    && l != 0
                    && ((t_fs - l) as i64) < mutation::adjust(Rule::tWRSTL, self.twrstl_fs as i64)
                {
                    dev.report(Rule::tWRSTL, format!("WRST_n LOW for {} fs, minimum {} fs", t_fs - l, self.twrstl_fs));
                }
                self.wrst_rise_fs = Some(t_fs);
            }
            self.wrst_n = w;
        }
        if !self.wrst_n {
            self.reset();
        }
        let Some(clk) = wrck else { return };
        if clk == self.wrck {
            return;
        }
        let sel_v = sel.unwrap_or(false);
        let cap_v = cap.unwrap_or(false);
        let shift_v = shift.unwrap_or(false);
        let upd_v = upd.unwrap_or(false);
        let wsi_v = wsi.unwrap_or(false);
        if clk {
            // rising edge: period, init time after WRST_n, then capture / shift
            if let Some(p) = self.wrck_rise_fs {
                if ((t_fs - p) as i64) < mutation::adjust(Rule::tCKTP, self.tck_min_fs as i64) {
                    dev.report(Rule::tCKTP, format!("WRCK period {} fs, minimum {} fs", t_fs - p, self.tck_min_fs));
                }
                if let Some(f) = self.wrck_fall_fs {
                    // Table 130 gives the pulse widths in units of tCKTP: relative to its minimum, because the test clock is gated
                    // (idle low) between sequences and a measured-period duty would flag every pause (defined here)
                    let low = t_fs - f;
                    let per = t_fs - p;
                    if (low as i64) < mutation::adjust(Rule::tCKTPL, (self.tckl_frac_min * self.tck_min_fs as f64).round() as i64) {
                        dev.report(Rule::tCKTPL, format!("WRCK low {low} fs of period {per}"));
                    }
                    let high = f - p;
                    if (high as i64) < mutation::adjust(Rule::tCKTPH, (self.tckh_frac_min * self.tck_min_fs as f64).round() as i64) && f > p {
                        dev.report(Rule::tCKTPH, format!("WRCK high {high} fs of period {per}"));
                    }
                }
            }
            if let Some(r) = self.wrst_rise_fs
                && self.wrck_rise_fs.is_none_or(|p| p < r)
                && self.wrst_n
            {
                // tWINIT1 counted on WRCK cycles after WRST_n HIGH
                let need = mutation::adjust(Rule::tWINIT1, (self.twinit1_cycles * self.tck_min_fs) as i64);
                if ((t_fs - r) as i64) < need {
                    dev.report(Rule::tWINIT1, format!("first WRCK edge {} fs after WRST_n HIGH, need {need} fs ({} x tCKTP)", t_fs - r, self.twinit1_cycles));
                }
            }
            self.wrck_rise_fs = Some(t_fs);
            self.wrck = true;
            if !self.wrst_n {
                return;
            }
            // Fig 99: SelectWIR must not change coincident with CaptureWR / ShiftWR (sampled at the rising edge; UpdateWR is
            // only sampled at the falling edge, defined here)
            if sel_v != self.prev_sel && (cap_v != self.prev_cap || shift_v != self.prev_shift) {
                dev.report(Rule::ieee1500_seq, "SelectWIR changed coincident with CaptureWR/ShiftWR (Fig 99)".into());
            }
            self.selected_wir = sel_v;
            if cap_v {
                if sel_v {
                    // WIR does not capture (§13.4)
                } else {
                    self.capture(dev);
                }
            }
            if shift_v {
                if sel_v {
                    let out = self.wir_shift & 1 == 1;
                    self.wir_shift = (self.wir_shift >> 1) | ((wsi_v as u16) << 13);
                    self.wso = out;
                } else {
                    let out = self.shift[0];
                    self.shift.remove(0);
                    self.shift.push(wsi_v);
                    self.wso = out;
                }
            }
            self.prev_sel = sel_v;
            self.prev_cap = cap_v;
            self.prev_shift = shift_v;
        } else {
            self.wrck_fall_fs = Some(t_fs);
            self.wrck = false;
            if !self.wrst_n {
                return;
            }
            if upd_v && !self.prev_upd || upd_v {
                if sel_v {
                    self.wir = self.wir_shift & 0x3FFF;
                    let i = self.instruction();
                    self.shift = vec![false; wdr_len(i).unwrap()];
                    self.apply_wir_change(t_fs, dev);
                } else {
                    self.update(t_fs, dev);
                }
            }
            self.prev_upd = upd_v;
        }
    }

    fn apply_wir_change(&mut self, _t_fs: u64, _dev: &mut dyn Wrapped) {}

    fn per_channel(&self, i: u8) -> bool {
        use instr::*;
        !matches!(i, BYPASS | HBM_RESET | TRAINING_CONTROL | LANE_TIMING | LANE_OFFSET)
    }

    fn capture(&mut self, dev: &mut dyn Wrapped) {
        let i = self.instruction();
        let n = wdr_len(i).unwrap_or(1);
        let chans = dev.channels();
        let sel = self.selected(&chans);
        let k = if self.per_channel(i) { sel.iter().position(|&b| b) } else { Some(0) };
        let mut bits = match k {
            Some(k) => dev.capture(i, k),
            None => vec![false; n],
        };
        bits.resize(n, false);
        self.shift = bits;
    }

    fn update(&mut self, t_fs: u64, dev: &mut dyn Wrapped) {
        let i = self.instruction();
        let chans = dev.channels();
        let sel = self.selected(&chans);
        let bits = self.shift.clone();
        if i == instr::HBM_RESET {
            let on = bits.first().copied().unwrap_or(false);
            if on {
                self.last_reset_set_fs = Some(t_fs);
            } else if let Some(s) = self.last_reset_set_fs.take()
                && ((t_fs - s) as i64) < mutation::adjust(Rule::tRES, self.tres_fs as i64)
            {
                dev.report(Rule::tRES, format!("HBM_RESET active {} fs, minimum {} fs", t_fs - s, self.tres_fs));
            }
            self.reset_asserted = on;
        }
        if i == instr::CHANNEL_DISABLE && bits.first().copied().unwrap_or(false) {
            if dev.ck_started() {
                dev.report(Rule::ieee1500_seq, "CHANNEL_DISABLE after the CK clock has started (§13.5.16)".into());
            }
            #[allow(clippy::needless_range_loop)]
            for k in 0..4 {
                if sel[k] {
                    self.disabled[k] = true;
                }
            }
        }
        if self.per_channel(i) {
            #[allow(clippy::needless_range_loop)]
            for k in 0..4 {
                if sel[k] {
                    dev.update(i, k, &bits);
                }
            }
        } else {
            dev.update(i, 0, &bits);
        }
    }
}

/// Pack LSB-first bits into bytes (bit 0 of byte 0 first).
pub fn bits_to_bytes(b: &[bool]) -> Vec<u8> {
    let mut o = vec![0u8; b.len().div_ceil(8)];
    for (i, &x) in b.iter().enumerate() {
        if x {
            o[i / 8] |= 1 << (i % 8);
        }
    }
    o
}
pub fn u128_to_bits(v: u128, n: usize) -> Vec<bool> {
    (0..n).map(|i| (v >> i) & 1 == 1).collect()
}
pub fn bits_to_u128(b: &[bool]) -> u128 {
    b.iter().enumerate().fold(0u128, |a, (i, &x)| a | ((x as u128) << i))
}
