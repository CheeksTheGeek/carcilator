// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write CRC (JESD79-4C §4.16).
//!
//! * Polynomial x^8 + x^2 + x + 1 (ATM-8 HEC, 0x07), initial value 0, the first serial data bit is D\[71\] (§4.16.1).
//!   [`crc8_d72`] is the bitwise division; the test `crc_matches_the_spec_equations` checks it against the eight
//!   XOR equations printed on p.71.
//! * Frame (§4.16.2-4.16.4, Figs 48-50): ten transfers. DQk carries D\[8k+i\] at UI i (i < 8), CRC at UI8 (x4: UI8 =
//!   CRC\[3:0\], UI9 = CRC\[7:4]; x8/x16: UI9 = 1). DM_n/DBI_n carries D\[64+i\] and is 1 at UI8/UI9. A x16 has two trees
//!   (DQ\[7:0\] + DML_n/DBIL_n, DQ\[15:8\] + DMU_n/DBIU_n). Tree inputs that are not carried (x4: D\[71:32\]; DM/DBI
//!   disabled: D\[71:64\]) are 1.
//! * BC4 (§4.16.7, Figs 52-56): the frame is still ten UI; UI4-7 are 1; the tree sees transfers 0-3 at D\[8k+0..3\]
//!   (D\[64..67\] for DM/DBI) and 1 elsewhere. A2 only selects which half of the burst the transfers carry; the CRC
//!   over the transfers as they arrive is the same for A2 = 0 and 1 (the A2 = 1 equations on p.76 are the A2 = 0 ones with
//!   every D\[n\] replaced by D\[n+4\], which is what the labels of Fig 56 do).
//! * The CRC is computed over the data as received, before any DBI inversion (§4.16.7).
//! * On a mismatch: ALERT_n pulse (tCRC_ALERT after the end of the burst, CRC ALERT_PW wide), MR5 A3 = 1 (CRC error
//!   status, MPR page 1 MPR3\[7\]), a `CRC(error)` report; with DM enabled the DRAM computes the CRC before writing and
//!   blocks the write (only the failing byte lane, or the whole x16 with `mask_all_lanes`, §4.16.8); without DM the
//!   data may or may not have been written (§4.16.5): the affected lane stores X.

use super::{AlertPulses, max_time};
use crate::command::Command;
use crate::config::Width;
use crate::datapath::WriteBurst;
use crate::feature::{Ctx, WriteAction};
use crate::pins::Bits;
use crate::rules::Rule;

/// The CRC polynomial x^8 + x^2 + x + 1 without the x^8 term.
pub const POLY: u8 = 0x07;

/// CRC-8 of the 72-bit tree input `d` (bit n = D\[n\]), first serial bit D\[71\], initial value 0 (§4.16.1).
pub fn crc8_d72(d: u128) -> u8 {
    let mut crc = 0u8;
    for i in (0..72).rev() {
        let fb = (crc >> 7) ^ ((d >> i) as u8 & 1);
        crc <<= 1;
        if fb & 1 == 1 {
            crc ^= POLY;
        }
    }
    crc
}

/// The tree input D\[71:0\] of one CRC tree: `nbits` DQ pins (4 for x4, else 8), `ui_n` data transfers (8 for BL8, 4
/// for BC4), `dm_used` = DM or write DBI enabled. `dq(k, ui)` = level of tree DQk at transfer `ui`, `dm(ui)` = level of
/// the DM_n/DBI_n pin. Positions that carry no data are 1.
pub fn tree_input(
    nbits: u32,
    ui_n: u32,
    dm_used: bool,
    dq: impl Fn(u32, u32) -> bool,
    dm: impl Fn(u32) -> bool,
) -> u128 {
    let mut d: u128 = (1u128 << 72) - 1;
    let mut put = |pos: u32, v: bool| {
        if v {
            d |= 1u128 << pos;
        } else {
            d &= !(1u128 << pos);
        }
    };
    for k in 0..nbits {
        for ui in 0..ui_n {
            put(8 * k + ui, dq(k, ui));
        }
    }
    if dm_used {
        for ui in 0..ui_n {
            put(64 + ui, dm(ui));
        }
    }
    d
}

/// The ten transfers of a write frame as a controller must send them (Figs 48-54): `data[ui]` = the DQ word of
/// transfer `ui` (bit n = DQn, 4 beats for BC4, 8 for BL8), `dm_n[ui]` = DM_n/DBI_n per byte lane (bit 0 = lane 0).
/// Returns (DQ word, DM_n/DBI_n word) for UI0..UI9.
pub fn write_frame(
    width: Width,
    bc4: bool,
    dm_used: bool,
    data: &[u32],
    dm_n: &[u32],
) -> Vec<(u32, u32)> {
    let ui_n = if bc4 { 4 } else { 8 };
    assert_eq!(data.len(), ui_n as usize, "data beats");
    let lanes = if width == Width::X16 { 2 } else { 1 };
    let nbits = if width == Width::X4 { 4 } else { 8 };
    let dm_lanes = width.dm_bits();
    let all_dq = (1u32 << width.dq_bits()) - 1;
    let all_dm = (1u32 << dm_lanes) - 1;
    let mut out: Vec<(u32, u32)> = (0..10).map(|_| (all_dq, all_dm)).collect();
    for ui in 0..ui_n as usize {
        out[ui] = (data[ui] & all_dq, dm_n.get(ui).map_or(all_dm, |x| x & all_dm));
    }
    for lane in 0..lanes {
        let d = tree_input(
            nbits,
            ui_n,
            dm_used && dm_lanes > 0,
            |k, ui| data[ui as usize] >> (8 * lane + k) & 1 == 1,
            |ui| dm_n.get(ui as usize).map_or(true, |x| x >> lane & 1 == 1),
        );
        let crc = crc8_d72(d) as u32;
        let set = |w: &mut u32, bit: u32, v: u32| *w = (*w & !(1 << bit)) | (v << bit);
        if width == Width::X4 {
            for k in 0..4 {
                set(&mut out[8].0, k, crc >> k & 1);
                set(&mut out[9].0, k, crc >> (k + 4) & 1);
            }
        } else {
            for k in 0..8 {
                set(&mut out[8].0, 8 * lane + k, crc >> k & 1);
            }
        }
    }
    out
}

#[derive(Clone, Debug)]
struct Inflight {
    cmd_cycle: u64,
    bc4: bool,
}

/// The write-CRC module.
#[derive(Clone, Debug)]
pub struct Crc {
    /// x16 with DM and CRC: mask all 16 DQ on a CRC error instead of only the failing byte lane (both valid, §4.16.8).
    pub mask_all_lanes: bool,
    inflight: Vec<Inflight>,
    alerts: AlertPulses,
    last_rise_t: u64,
    /// MR5 A3 as the device holds it.
    flag: bool,
    /// (cycle, bg) of the last write command and the end of its internal write (WL + 4 / WL + 2) per bank.
    last_wr: Option<(u64, u32, i64)>,
    wr_end: [Option<u64>; 16],
    errors: u64,
}

impl Default for Crc {
    fn default() -> Self {
        Crc {
            mask_all_lanes: false,
            inflight: Vec::new(),
            alerts: AlertPulses::default(),
            last_rise_t: 0,
            flag: false,
            last_wr: None,
            wr_end: [None; 16],
            errors: 0,
        }
    }
}

impl Crc {
    /// MR5 A3 (CRC error status) as held by the device.
    pub fn error_status(&self) -> bool {
        self.flag
    }
    /// Number of CRC errors detected since reset.
    pub fn errors(&self) -> u64 {
        self.errors
    }
    pub(crate) fn alert_low(&self) -> bool {
        self.alerts.low()
    }

    pub(crate) fn on_reset(&mut self) {
        let mask = self.mask_all_lanes;
        *self = Crc {
            mask_all_lanes: mask,
            ..Crc::default()
        };
    }

    pub(crate) fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        if rising {
            self.last_rise_t = ctx.t_ps;
        }
        self.alerts.on_edge(ctx.t_ps);
    }

    /// A WR is registered: the burst becomes 10 UI (§4.16.7), tCCD for the longer burst.
    pub(crate) fn on_write_command(&mut self, ctx: &mut Ctx, b: &mut WriteBurst) {
        let bc4 = b.nbeats == 4;
        let bank = ((b.bg & 3) * 4 + (b.ba & 3)) as usize;
        let half = if b.bc4_fixed { 2 } else { 4 };
        self.wr_end[bank] = Some(b.internal_end_cycle());
        let prev = self.last_wr.replace((b.cmd_cycle, b.bg, half));
        if !ctx.mr.write_crc() {
            return;
        }
        b.nbeats = 10;
        self.inflight.push(Inflight {
            cmd_cycle: b.cmd_cycle,
            bc4,
        });
        // Two 10-UI bursts cannot overlap on the bus: tCCD >= 5 (Figs 152-155 show 5 and 6; with a 2 tCK preamble 6 is
        // not allowed, Fig 155).
        if let Some((pc, pbg, _)) = prev {
            let gap = b.cmd_cycle - pc;
            let tccd_s = ctx.timings.t("tCCD_S").nck as u64;
            let bank = Some((b.bg, b.ba));
            if gap < 5 && gap >= tccd_s && pbg != b.bg {
                ctx.report(
                    Rule::tCCD_S,
                    None,
                    bank,
                    format!("WR to WR {gap} nCK with write CRC: the 10 UI burst needs 5 nCK"),
                );
            }
            if ctx.latency.wpre == 2 && gap == 6 {
                ctx.report(
                    Rule::tCCD_pre2,
                    None,
                    bank,
                    "WR to WR at tCCD = 6 with write CRC and a 2 tCK preamble (Fig 155)".into(),
                );
            }
        }
    }

    /// Recovery times that replace tWR / tWTR when CRC and DM are both enabled (Table 170 notes 9-11, 28-30).
    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) {
        if !(ctx.mr.write_crc() && ctx.mr.dm()) {
            return;
        }
        let now = ctx.cycle;
        match *cmd {
            Command::Pre { bg, ba } => {
                let bank = ((bg & 3) * 4 + (ba & 3)) as usize;
                self.check_twr(ctx, bank, now, Some((bg, ba)));
            }
            Command::Prea => {
                for bank in 0..16 {
                    self.check_twr(ctx, bank, now, None);
                }
            }
            Command::Rd { bg, ba, .. } => {
                if let Some((wc, wbg, half)) = self.last_wr {
                    let (name, rule) = if wbg == (bg & 3) {
                        ("tWTR_L_CRC_DM", Rule::tWTR_L_CRC_DM)
                    } else {
                        ("tWTR_S_CRC_DM", Rule::tWTR_S_CRC_DM)
                    };
                    let extra = if ctx.latency.wpre == 2 { 1 } else { 0 };
                    let need = ctx.latency.cwl + half + ctx.timings.t(name).nck + extra;
                    let have = now as i64 - wc as i64;
                    if have < need {
                        ctx.report(
                            rule,
                            None,
                            Some((bg, ba)),
                            format!("WR to RD {have} nCK < CWL + {half} + {name} = {need} nCK"),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn check_twr(&mut self, ctx: &mut Ctx, bank: usize, now: u64, bk: Option<(u32, u32)>) {
        let Some(end) = self.wr_end[bank] else { return };
        let need = ctx.timings.t("tWR_CRC_DM").nck;
        let have = now as i64 - end as i64;
        if have < need {
            ctx.report(
                Rule::tWR_CRC_DM,
                Some("PRE"),
                bk.or(Some(((bank / 4) as u32, (bank % 4) as u32))),
                format!("write data end to PRE {have} nCK < tWR_CRC_DM {need} nCK"),
            );
        }
        self.wr_end[bank] = None;
    }

    /// Mode-register checks: the CRC/DM/PDA/write-command-latency combinations (§4.16.9, Table 24) and the programmed
    /// WR against tWR_CRC_DM.
    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, _old: u32, new: u32) {
        if mr == 5 {
            // MR5 A3: only a 0 can be written (the DRAM blocks a 1).
            let want = (new >> 3) & 1 == 1;
            if !want {
                self.flag = false;
            } else if !self.flag {
                ctx.request(crate::feature::Request::MrBits {
                    mr: 5,
                    mask: 1 << 3,
                    val: 0,
                });
            }
        }
        if !matches!(mr, 0 | 2 | 3 | 5) {
            return;
        }
        let crc = ctx.mr.write_crc();
        if crc && ctx.mr.pda() && matches!(mr, 2 | 3) {
            ctx.report(
                Rule::mr_combination,
                None,
                None,
                "write CRC with per-DRAM addressability is prohibited (§4.16.9)".into(),
            );
        }
        if crc && ctx.mr.dm() {
            let rate = ctx.timings.column.rate();
            let want = if rate <= 1600 {
                0
            } else if rate <= 2666 {
                1
            } else {
                2
            };
            let got = (ctx.mr.op[3] >> 9) & 3;
            if matches!(mr, 2 | 3 | 5) && got != want {
                ctx.report(
                    Rule::mr_combination,
                    None,
                    None,
                    format!(
                        "MR3 A10:A9 (write command latency with CRC and DM) = {got:02b}, DDR4-{rate} needs {want:02b} (Table 24)"
                    ),
                );
            }
            if let (Some((wr, _)), true) = (ctx.mr.wr_rtp(), matches!(mr, 0 | 2 | 5)) {
                let need = ctx.timings.t("tWR_CRC_DM").nck;
                if (wr as i64) < need {
                    ctx.report(
                        Rule::mr_wr,
                        None,
                        None,
                        format!("WR {wr} < tWR_CRC_DM {need} nCK (CRC and DM both enabled)"),
                    );
                }
            }
        }
    }

    /// The burst was captured with its CRC beats: check, strip, signal.
    pub(crate) fn on_write_burst(&mut self, ctx: &mut Ctx, b: &mut WriteBurst) -> WriteAction {
        let Some(i) = self.inflight.iter().position(|f| f.cmd_cycle == b.cmd_cycle) else {
            return WriteAction::Commit;
        };
        let f = self.inflight.remove(i);
        let ui_n: u32 = if f.bc4 { 4 } else { 8 };
        let width = ctx.cfg.width;
        let lanes = b.beats.len();
        let nbits = if width == Width::X4 { 4 } else { 8 };
        let dm_used = (ctx.mr.dm() || ctx.mr.write_dbi()) && width != Width::X4;
        let complete = b.beats.iter().all(|l| l.len() >= 10 && l.iter().all(|x| x.is_some()));
        let mut bad_lane = vec![false; lanes];
        let mut detail = String::new();
        if complete {
            for (lane, bad) in bad_lane.iter_mut().enumerate() {
                let beat = |ui: u32| b.beats[lane][ui as usize].unwrap();
                let dq_of = |ui: u32| -> Bits { beat(ui).dq };
                let dmbit = |ui: u32| -> Bits { beat(ui).dm_n };
                let lane_shift = if width == Width::X16 { 8 * lane as u32 } else { 0 };
                let dm_pos = lane as u32;
                let unk = std::cell::Cell::new(false);
                let d = tree_input(
                    nbits,
                    ui_n,
                    dm_used,
                    |k, ui| {
                        let v = dq_of(ui).get(lane_shift + k);
                        unk.set(unk.get() | v.is_none());
                        v.unwrap_or(true)
                    },
                    |ui| {
                        let v = dmbit(ui).get(dm_pos);
                        unk.set(unk.get() | v.is_none());
                        v.unwrap_or(true)
                    },
                );
                let mut unknown = unk.get();
                let want = crc8_d72(d);
                let mut got = 0u8;
                if width == Width::X4 {
                    for k in 0..4 {
                        for (ui, off) in [(8u32, 0u32), (9, 4)] {
                            match dq_of(ui).get(k) {
                                Some(v) => got |= (v as u8) << (k + off),
                                None => unknown = true,
                            }
                        }
                    }
                } else {
                    for k in 0..8 {
                        match dq_of(8).get(lane_shift + k) {
                            Some(v) => got |= (v as u8) << k,
                            None => unknown = true,
                        }
                    }
                }
                if unknown || got != want {
                    *bad = true;
                    detail.push_str(&format!(
                        "tree {lane}: received CRC {} computed {want:#04x}; ",
                        if unknown {
                            "X".to_string()
                        } else {
                            format!("{got:#04x}")
                        }
                    ));
                }
            }
        }
        // Strip the CRC beats; the core commits ui_n beats.
        b.nbeats = ui_n;
        for l in b.beats.iter_mut() {
            l.truncate(ui_n as usize);
        }
        if bad_lane.iter().any(|x| *x) {
            self.errors += 1;
            let dm_on = ctx.mr.dm();
            let any = bad_lane.iter().any(|x| *x);
            for (lane, l) in b.beats.iter_mut().enumerate() {
                let hit = bad_lane[lane] || (self.mask_all_lanes && any);
                if !hit {
                    continue;
                }
                for beat in l.iter_mut().flatten() {
                    if dm_on && width != Width::X4 {
                        // DM + CRC: the DRAM blocks the write (§4.16.8) -> DM_n low for the lane.
                        beat.dm_n = Bits::new(beat.dm_n.val & !(1 << lane), beat.dm_n.unk & !(1 << lane));
                    } else {
                        beat.setup_hold = true;
                    }
                }
            }
            self.flag = true;
            ctx.request(crate::feature::Request::MrBits {
                mr: 5,
                mask: 1 << 3,
                val: 1 << 3,
            });
            let tck = ctx.cfg.tck_ps as u64;
            let min = ctx.timings.t("tCRC_ALERT").ps as u64;
            let (pw_min, pw_max) = (
                ctx.timings.t("tCRC_ALERT_PW").nck,
                max_time(ctx.timings, "tCRC_ALERT_PW").map_or(10, |t| t.nck),
            );
            let width_nck = ((pw_min + pw_max) / 2) as u64;
            // tCRC_ALERT runs from the end of the burst (the CK edge ending UI9, Fig 51).
            self.alerts.schedule(self.last_rise_t + min, width_nck * tck);
            ctx.report(
                Rule::crc_error,
                Some(if f.bc4 { "WRS4" } else { "WR" }),
                Some((b.bg, b.ba)),
                format!("{}write CRC mismatch (ALERT_n pulse follows)", detail),
            );
        }
        WriteAction::Commit
    }
}
