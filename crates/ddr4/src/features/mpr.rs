// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Multi-purpose register (JESD79-4C §4.10).
//!
//! MR3 A2 = 1 redirects reads and writes to the four 8-bit MPR locations of the page selected by MR3 A1:A0 (BA1:BA0 of
//! the command select the location). Allowed commands: MRS, RD(A), WR(A), DES, REF (1x only); anything else is
//! reported as STATE and ignored. Reads are BL8 or BC4-fixed (no BC4 on the fly), A1:A0 = 00, A2 = 1 only for BC4
//! (data UI4-7 first), RDA acts as RD, DBI is ignored, the data returns after RL = AL + CL + PL.
//!
//! Read formats (MR3 A12:A11, Tables 46-54): serial = the location's bits MPR[7] (UI0) .. MPR[0] (UI7) on every DQ;
//! parallel (page 0 only) = DQk carries MPR[7-k] in every UI (x4: MPR[7:4]; x16: the byte repeated on DQ15:8);
//! staggered (page 0 only) = a read of MPR j drives MPR((j+k) mod 4) serially on DQk (x8/x16: the nibble repeats).
//! Pages: 0 = training pattern (read/write, defaults 0x55 0x33 0x0F 0x00), 1 = CA parity error log + status (read
//! only), 2 = mode-register readout (read only), 3 = MAC (read only). WR to pages 1-3 is ignored; WR is 8 bits on
//! A7:A0 (A7 -> MPR[7]) with no data burst.
//!
//! Timing (checked here): tWR_MPR after a write before the next MPR RD/WR/REF/MRS, tMPRR between the end of a read
//! burst and an MRS (or a WR), REF 4 + 1 nCK after the burst (Fig 25), tCCD_L (not tCCD_S) between reads of pages 1-3.

use super::ca_parity::CaParity;
use super::vrefdq::VrefDq;
use crate::command::{BurstSel, Command};
use crate::config::Width;
use crate::datapath::ReadBurst;
use crate::feature::{CommandAction, Ctx};
use crate::mr::BurstMode;
use crate::pins::Bits;
use crate::rules::Rule;

/// One MPR byte with unknown bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mb {
    pub val: u8,
    pub unk: u8,
}

impl Mb {
    fn known(v: u8) -> Mb {
        Mb { val: v, unk: 0 }
    }
    fn bit(&self, n: u32) -> Option<bool> {
        if self.unk >> n & 1 == 1 {
            None
        } else {
            Some(self.val >> n & 1 == 1)
        }
    }
}

fn bit(op: u32, n: u32) -> u8 {
    (op >> n & 1) as u8
}

#[derive(Clone, Copy, Debug)]
struct Rd {
    cycle: u64,
    end: u64,
    page: u32,
}

/// The MPR module.
#[derive(Clone, Debug)]
pub struct Mpr {
    /// Page 0 content (MPR0..MPR3).
    pub page0: [u8; 4],
    /// MPR page 2 MPR0 \[7\]/\[6\]: hard / soft PPR supported (None = by density: hPPR is required from 8 Gb, §4.32).
    pub hppr_supported: Option<bool>,
    pub sppr_supported: Option<bool>,
    /// MPR page 3 MPR3\[3:0\] (MAC decode, Tables 57-58; 0 = not tested).
    pub mac: u8,
    /// MPR page 2 MPR0 \[4:3\] temperature sensor status (MR3 A5 = 1; None = from `Options::hot`: 2X refresh when hot,
    /// else 1X).
    pub temperature_status: Option<u8>,
    last_rd: Option<Rd>,
    last_wr: Option<u64>,
    bad_read: Option<u64>,
}

impl Default for Mpr {
    fn default() -> Self {
        Mpr {
            page0: [0x55, 0x33, 0x0f, 0x00],
            hppr_supported: None,
            sppr_supported: None,
            mac: 0,
            temperature_status: None,
            last_rd: None,
            last_wr: None,
            bad_read: None,
        }
    }
}

impl Mpr {
    pub(crate) fn on_reset(&mut self) {
        // RESET_n restarts the device as a power-up does (JESD79-4C 3.3.2): the page 0 training pattern is back at its default value
        // ("after power up, the content of MPR page 0 should have the default value", 4.10.5); found by the E2E run, where a test that had
        // written MPR1 left it behind for the next initialization.
        self.page0 = Mpr::default().page0;
        self.last_rd = None;
        self.last_wr = None;
        self.bad_read = None;
    }

    /// The content of MPR location `loc` of `page` as the device would return it now.
    pub fn byte(&self, ctx: &Ctx, parity: &CaParity, vref: &VrefDq, page: u32, loc: u32) -> Mb {
        let op = &ctx.mr.op;
        match page {
            0 => Mb::known(self.page0[loc as usize & 3]),
            1 => match loc & 3 {
                3 => {
                    let st = bit(op[5], 3) << 7 | bit(op[5], 4) << 6 | ((op[5] & 7) as u8) << 3;
                    Mb::known(st)
                }
                l => match parity.log() {
                    Some(g) => Mb::known(g.mpr_byte(l)),
                    None => Mb { val: 0, unk: 0xff },
                },
            },
            2 => {
                let dens8 = ctx.cfg.density.gb() >= 8;
                match loc & 3 {
                    0 => {
                        let hot = ctx.cfg.options.hot;
                        let temp = self.temperature_status.unwrap_or(if hot { 2 } else { 1 });
                        let temp = if bit(op[3], 5) == 1 { temp & 3 } else { 0 };
                        Mb::known(
                            (self.hppr_supported.unwrap_or(dens8) as u8) << 7
                                | (self.sppr_supported.unwrap_or(dens8) as u8) << 6
                                | bit(op[2], 11) << 5
                                | temp << 3
                                | bit(op[2], 12) << 2
                                | bit(op[2], 10) << 1
                                | bit(op[2], 9),
                        )
                    }
                    1 => {
                        let (range2, val) = vref.effective_or_mr(ctx.mr);
                        Mb::known((range2 as u8) << 7 | (val & 0x3f) << 1 | bit(op[3], 3))
                    }
                    2 => Mb::known(
                        bit(op[0], 6) << 7
                            | bit(op[0], 5) << 6
                            | bit(op[0], 4) << 5
                            | bit(op[0], 2) << 4
                            | bit(op[0], 12) << 3
                            | ((op[2] >> 3 & 7) as u8),
                    ),
                    _ => Mb::known(
                        bit(op[1], 10) << 7
                            | bit(op[1], 9) << 6
                            | bit(op[1], 8) << 5
                            | ((op[5] >> 6 & 7) as u8) << 2
                            | ((op[1] >> 1 & 3) as u8),
                    ),
                }
            }
            _ => match loc & 3 {
                3 => Mb::known(self.mac & 0xf),
                _ => Mb::known(0),
            },
        }
    }

    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr == 3 && ((old ^ new) >> 2) & 1 == 1 {
            self.last_rd = None;
            self.last_wr = None;
            let _ = ctx;
        }
    }

    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        if !ctx.mr.mpr() {
            return CommandAction::Core;
        }
        let now = ctx.cycle;
        let tm = ctx.timings;
        let lat = *ctx.latency;
        // tWR_MPR after an MPR write, for every command that follows it.
        let after_write = |ctx: &mut Ctx, what: &str, w: Option<u64>| {
            if let Some(w) = w {
                let need = tm.t_lat("tWR_MPR", &lat).nck;
                let have = now as i64 - w as i64;
                if have < need {
                    ctx.report(
                        Rule::tWR_MPR,
                        None,
                        None,
                        format!("MPR write to {what}: {have} nCK < tWR_MPR {need} nCK"),
                    );
                }
            }
        };
        match *cmd {
            Command::Rd {
                bg, ba, col, burst, ..
            } => {
                let bc4 = match burst {
                    BurstSel::Otf4 => true,
                    BurstSel::Otf8 => false,
                    BurstSel::Fixed => ctx.mr.burst_mode() == BurstMode::Bc4Fixed,
                };
                let page = ctx.mr.mpr_page();
                let mut bad = Vec::new();
                if burst == BurstSel::Otf4 {
                    bad.push("BC4 on the fly is not supported for MPR reads (A12/BC_n must be 1)");
                }
                if col & 3 != 0 {
                    bad.push("A1:A0 must be 00 for an MPR read");
                }
                if !bc4 && col & 4 != 0 {
                    bad.push("A2 = 1 is only supported with BC4");
                }
                if page != 0 && ctx.mr.mpr_format() != 0 {
                    bad.push("parallel/staggered formats are only allowed on page 0");
                }
                if !bad.is_empty() {
                    ctx.report(Rule::mpr_usage, None, Some((bg, ba)), bad.join("; "));
                    self.bad_read = Some(now);
                }
                after_write(ctx, "RD", self.last_wr);
                if page != 0
                    && let Some(r) = self.last_rd
                    && r.page != 0
                {
                    let need = tm.t("tCCD_L").nck;
                    let have = now as i64 - r.cycle as i64;
                    if have < need {
                        ctx.report(
                            Rule::tCCD_L,
                            None,
                            Some((bg, ba)),
                            format!("MPR page {page} read {have} nCK after the previous one < tCCD_L {need} nCK (tCCD_S is not allowed on pages 1-3)"),
                        );
                    }
                }
                let n = if bc4 { 4 } else { 8 };
                self.last_rd = Some(Rd {
                    cycle: now,
                    end: now + lat.rl() as u64 + n / 2,
                    page,
                });
                CommandAction::Core
            }
            Command::Wr { bg, ba, col, .. } => {
                if let Some(r) = self.last_rd {
                    let need = tm.t("tMPRR").nck;
                    let have = now as i64 - r.end as i64;
                    if have < need {
                        ctx.report(
                            Rule::tMPRR,
                            None,
                            Some((bg, ba)),
                            format!("MPR read burst end to WR {have} nCK < tMPRR {need} nCK"),
                        );
                    }
                }
                after_write(ctx, "WR", self.last_wr);
                if ctx.mr.write_crc() {
                    ctx.report(
                        Rule::mr_combination,
                        None,
                        Some((bg, ba)),
                        "MPR write with write CRC enabled is prohibited (§4.16.9)".into(),
                    );
                }
                if ctx.mr.mpr_page() == 0 {
                    self.page0[(ba & 3) as usize] = (col & 0xff) as u8;
                }
                self.last_wr = Some(now);
                CommandAction::Handled
            }
            Command::Mrs { .. } => {
                if let Some(r) = self.last_rd {
                    let need = tm.t("tMPRR").nck;
                    let have = now as i64 - r.end as i64;
                    if have < need {
                        ctx.report(
                            Rule::tMPRR,
                            None,
                            None,
                            format!("MPR read burst end to MRS {have} nCK < tMPRR {need} nCK"),
                        );
                    }
                }
                after_write(ctx, "MRS", self.last_wr);
                CommandAction::Core
            }
            Command::Ref { bg0 } => {
                if ctx.mr.fgr().ref_mode(bg0) != 1 {
                    ctx.report(
                        Rule::mpr_usage,
                        None,
                        None,
                        "only 1x refresh is allowed while MPR is enabled (§4.10.1)".into(),
                    );
                }
                if let Some(r) = self.last_rd {
                    // Fig 25: REF (4 + 1) clocks after RL.
                    let need = lat.rl() + 4 + 1;
                    let have = now as i64 - r.cycle as i64;
                    if have < need {
                        ctx.report(
                            Rule::state,
                            None,
                            None,
                            format!("REF {have} nCK after an MPR read < RL + 4 + 1 = {need} nCK: the read must complete first"),
                        );
                    }
                }
                after_write(ctx, "REF", self.last_wr);
                CommandAction::Core
            }
            Command::Act { .. }
            | Command::Pre { .. }
            | Command::Prea
            | Command::Zqcl
            | Command::Zqcs
            | Command::Sre
            | Command::Pde => {
                ctx.report(
                    Rule::state,
                    cmd.bank().map(|_| "MPR"),
                    cmd.bank(),
                    format!(
                        "{} is not allowed while MPR is enabled (§4.10.1)",
                        cmd.abbr()
                    ),
                );
                CommandAction::Handled
            }
            _ => CommandAction::Core,
        }
    }

    /// Replace the data of a read with the selected MPR location in the selected format.
    pub(crate) fn on_read_burst(
        &mut self,
        ctx: &mut Ctx,
        b: &mut ReadBurst,
        parity: &CaParity,
        vref: &VrefDq,
    ) {
        if !ctx.mr.mpr() {
            return;
        }
        b.drive_dbi = false;
        let bad = self.bad_read.take() == Some(b.cmd_cycle);
        let width = ctx.cfg.width;
        let nbits = width.dq_bits();
        let page = ctx.mr.mpr_page();
        let format = ctx.mr.mpr_format();
        let loc = b.ba & 3;
        let a2 = (b.col >> 2) & 1;
        let n = b.dq.len();
        let get = |p: u32, l: u32| self.byte(ctx, parity, vref, p, l);
        for (j, beat) in b.dq.iter_mut().enumerate() {
            let ui = if n == 4 { j as u32 + 4 * a2 } else { j as u32 };
            let sh = 7 - ui;
            let mut val = 0u32;
            let mut unk = 0u32;
            for k in 0..nbits {
                let src = if bad {
                    None
                } else {
                    match (page, format) {
                        // Parallel: DQk = MPR[7-k] (x4: MPR[7:4]); a x16 repeats the byte on DQ15:8.
                        (0, 1) => get(0, loc).bit(7 - (k % 8)),
                        // Staggered: DQk = MPR((loc + k) mod 4), serially.
                        (0, 2) => get(0, (loc + (k % 4)) & 3).bit(sh),
                        // Serial (and every page > 0).
                        _ => get(page, loc).bit(sh),
                    }
                };
                match src {
                    Some(true) => val |= 1 << k,
                    Some(false) => {}
                    None => unk |= 1 << k,
                }
            }
            *beat = Bits::new(val, unk);
        }
        if width == Width::X16 {
            // (the loops above already cover DQ15:8)
        }
    }
}
