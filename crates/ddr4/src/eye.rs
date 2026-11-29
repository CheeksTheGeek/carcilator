// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DQ data eye (JESD79-4C §13.6 Table 171 "DRAMs DQs in receive mode" and §13.4 Tables 169/170 tDQSQ / tQH).
//!
//! # Write side: the Rx mask
//!
//! The specification defines the receiver mask in the time and voltage plane around the strobe edge (Figure 229): the mask is
//! `TdIVW` wide (timing window) and `VdIVW` tall (pk-pk), centred on `DQS edge + tDQS2DQ` (a per DRAM, per bit offset in
//! `-tDQS2DQ(max)..+tDQS2DQ(max)`, `tDQ2DQ` apart between the bits of a nibble / word) and on `Vcent_DQ`, the midpoint of the
//! data eye "after VrefDQ training is completed" (Table 171 note 1). A DQ waveform that enters the mask is a violation; the bit
//! captured at that edge is unknown. The specification gives the mask as a rectangle in time and voltage, so the model needs a
//! waveform, and the voltage axis has to be mapped into time. **Defined here** (the specification gives no timing-only
//! formulation of the effect of VrefDQ; voltage is not simulated electrically):
//!
//! * a DQ transition is a ramp of constant slew `SR` (mV/ns; default: the Table 171 minimum slew `srr1`/`srf1`, 1.0 V/ns up
//!   to DDR4-2133, 1.25 V/ns from DDR4-2400; overridable) that crosses `Vcent_DQ` at the time the pin changed (the time given
//!   to `Device::eval`);
//! * the mask is the band `Vref +- VdIVW/2` where `Vref` is the device's *effective VrefDQ* (the value trained through MR6,
//!   `VrefDq::effective_or_mr`: range 1 = 60 % + 0.65 % x code, range 2 = 45 % + 0.65 % x code, of VDDQ) and `Vcent_DQ` is the
//!   board's `vcent_pct_x100` % of VDDQ (`EyeCfg`): `e = Vref - Vcent` in mV;
//! * a transition is therefore inside the voltage band of the mask during `[tau + s - h, tau + s + h]` for a rising edge and
//!   `[tau - s - h, tau - s + h]` for a falling edge, with `h = VdIVW / 2 / SR` and `s = e / SR` (a wrong VrefDQ moves the two
//!   edge polarities in opposite directions: the textbook eye closure of a VrefDQ error);
//! * it violates the mask when that interval overlaps the open time window `(m - TdIVW/2, m + TdIVW/2)` with
//!   `m = t_DQS + tDQS2DQ(bit)`; touching the window is allowed (the at-limit positive case). All arithmetic is in femtoseconds.
//!
//! A transition that is entirely before the mask (after the strobe edge for a positive offset) or entirely after it (before the
//! strobe edge for a negative offset) changes which value the receiver latches accordingly. `TdIPW` is the minimum pulse width of
//! a bit at `Vcent_DQ`: two consecutive transitions of one bit closer than `TdIPW` are a violation, and a beat whose sample point
//! lies inside the pulse is unknown.
//!
//! `tDQS2DQ` and `tDQ2DQ` are device parameters (the offsets of [`EyeCfg`]); [`crate::Device::set_eye`] rejects an offset beyond
//! the limits of the speed grade (`tDQ2DQ` is "tbd" up to DDR4-2400 in Table 171: unchecked there).
//!
//! # Read side
//!
//! The device drives read data edge aligned with DQS; per bit the data of a beat is final `tDQSQ` after the strobe edge at the
//! latest and stays valid until `tQH` after it (Tables 169/170, per bit here: `rd_late_ps` / `rd_hold_ps` of [`EyeCfg`], limited
//! by `tDQSQ(max)` and `tQH(min)`). Outside that window (between the hold of one beat and the arrival of the next) a bit is
//! unknown. The device's outputs change only at CK crossings, so the skew is applied where the board delays are: the shell
//! (`ddr4-carc`) and the bench of `ddr4-dfi` call [`EyeCfg::read_bit`].

/// Number of eye bits: DQ15..DQ0 then DM_n/DBI_n of lane 0 and lane 1.
pub const NBITS: usize = 18;

/// Index of lane `l`'s DM_n/DBI_n in the per-bit arrays.
pub const fn dm_index(lane: usize) -> usize {
    16 + lane
}

/// VdIVW (mV, pk-pk) per speed grade (Table 171: DDR4-1600 / 1866 / 2133 share one column).
pub const VDIVW_MV: [u32; 7] = [136, 136, 136, 130, 120, 115, 110];
/// Minimum input slew over VdIVW (mV/ns, Table 171 srr1 / srf1: 1.0 V/ns for tCK >= 0.937 ns, 1.25 V/ns below).
pub const SLEW_MIN_MV_NS: [u32; 7] = [1000, 1000, 1000, 1250, 1250, 1250, 1250];

/// The eye of one DRAM: the per bit receiver offsets, the board's eye centre and the read output skews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EyeCfg {
    /// tDQS2DQ of every bit (ps; DQ0..DQ15, then DM_n of lane 0 and lane 1): where the Rx mask of the bit sits relative to the
    /// strobe edge.
    pub rx_offset_ps: [i32; NBITS],
    /// VDDQ in mV (1200 for DDR4).
    pub vddq_mv: u32,
    /// The board's eye centre `Vcent_DQ` as a percentage of VDDQ times 100 (default 70.40 % = range 1 code 16).
    pub vcent_pct_x100: u32,
    /// Slew of the DQ transitions in mV/ns; 0 selects the Table 171 minimum of the grade.
    pub slew_mv_per_ns: u32,
    /// Per DQ bit: the read data of a beat is final this long after the DQS edge (<= tDQSQ(max)).
    pub rd_late_ps: [u32; 16],
    /// Per DQ bit: the read data of a beat stays valid until this long after the DQS edge (>= tQH(min)); 0 = never unknown.
    pub rd_hold_ps: [u32; 16],
}

impl Default for EyeCfg {
    fn default() -> EyeCfg {
        EyeCfg {
            rx_offset_ps: [0; NBITS],
            vddq_mv: 1200,
            vcent_pct_x100: 7040,
            slew_mv_per_ns: 0,
            rd_late_ps: [0; 16],
            rd_hold_ps: [0; 16],
        }
    }
}

impl EyeCfg {
    /// Is read data bit `bit` valid `age_ps` after the DQS edge of its beat? `ui_ps` is the beat time. With no hold configured
    /// the bit is always valid. A beat is unknown from its hold time to the arrival (late time) of the next beat.
    pub fn read_bit_valid(&self, bit: usize, age_ps: i64, ui_ps: i64) -> bool {
        let hold = self.rd_hold_ps[bit] as i64;
        if hold == 0 {
            return true;
        }
        let late = self.rd_late_ps[bit] as i64;
        // the age within the beat time: [late, hold] valid; [hold, ui + late) unknown (the next beat's data is arriving)
        let a = age_ps.rem_euclid(ui_ps);
        a >= late && a <= hold
    }

    /// Mask the four-state read byte of `lane` (`val`, `unk`, DQ bits 8*lane..) by the validity of every bit at `age_ps`.
    pub fn read_byte(&self, lane_lsb: usize, val: u8, unk: u8, age_ps: i64, ui_ps: i64) -> (u8, u8) {
        let mut u = unk;
        for b in 0..8 {
            if !self.read_bit_valid(lane_lsb + b, age_ps, ui_ps) {
                u |= 1 << b;
            }
        }
        (val & !u, u)
    }
}

/// The resolved mask of a device at a moment: all lengths in femtoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rx {
    /// TdIVW / 2.
    pub half_mask_fs: i64,
    /// VdIVW / 2 / SR.
    pub half_band_fs: i64,
    /// (VrefDQ - Vcent_DQ) / SR: rising edges cross the band this much later, falling edges earlier.
    pub shift_fs: i64,
    /// TdIPW.
    pub min_pulse_fs: i64,
}

fn div_round(a: i128, b: i128) -> i64 {
    let r = if (a >= 0) == (b > 0) { (a + b / 2) / b } else { (a - b / 2) / b };
    r as i64
}

impl Rx {
    /// `tdivw_micro` / `tdipw_micro`: the rows' values in millionths of tCK (a UI is half a tCK), `tck_ps` the grade's tCK(avg)min.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tdivw_micro: i64,
        tdipw_micro: i64,
        tck_ps: i64,
        vdivw_mv: i64,
        slew_mv_ns: i64,
        vref_pct_x100: i64,
        vcent_pct_x100: i64,
        vddq_mv: i64,
    ) -> Rx {
        let slew = slew_mv_ns.max(1) as i128;
        // micro * ps / 1e6 = ps; x 1000 = fs; half of it
        let half_mask_fs = div_round(tdivw_micro as i128 * tck_ps as i128, 2000);
        let min_pulse_fs = div_round(tdipw_micro as i128 * tck_ps as i128, 1000);
        // mV / (mV/ns) = ns = 1e6 fs
        let half_band_fs = div_round(vdivw_mv as i128 * 500_000, slew);
        // pct_x100 * mV / 10000 = mV
        let shift_fs = div_round((vref_pct_x100 - vcent_pct_x100) as i128 * vddq_mv as i128 * 100, slew);
        Rx { half_mask_fs, half_band_fs, shift_fs, min_pulse_fs }
    }

    /// The time interval (relative to the crossing of Vcent_DQ) during which a transition is inside the voltage band of the mask.
    pub fn span_fs(&self, rising: bool) -> (i64, i64) {
        let s = if rising { self.shift_fs } else { -self.shift_fs };
        (s - self.half_band_fs, s + self.half_band_fs)
    }

    /// The open interval of `k` = (transition time - strobe edge time) in fs in which a transition of polarity `rising` violates
    /// the mask of a bit whose tDQS2DQ is `offset_fs`.
    pub fn bad_k_fs(&self, offset_fs: i64, rising: bool) -> (i64, i64) {
        let (lo, hi) = self.span_fs(rising);
        (offset_fs - self.half_mask_fs - hi, offset_fs + self.half_mask_fs - lo)
    }

    /// Where a transition at `k` fs from the strobe edge lies relative to the mask: -1 entirely before the mask, 0 inside
    /// (violation), +1 entirely after it.
    pub fn place(&self, k_fs: i64, offset_fs: i64, rising: bool) -> i8 {
        let (lo, hi) = self.bad_k_fs(offset_fs, rising);
        if k_fs <= lo {
            -1
        } else if k_fs >= hi {
            1
        } else {
            0
        }
    }
}

/// A recorded transition of one bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tr {
    pub t: u64,
    pub rising: bool,
    /// The bit was unknown before (the driver turned on): the value before the transition is not known.
    pub from_x: bool,
}

/// Run-time eye state of a device.
#[derive(Clone, Debug)]
pub(crate) struct EyeState {
    pub cfg: EyeCfg,
    /// The last transition of every bit (None: none seen).
    pub last: [Option<Tr>; NBITS],
}

impl EyeState {
    pub fn new(cfg: EyeCfg) -> EyeState {
        EyeState { cfg, last: [None; NBITS] }
    }
}
