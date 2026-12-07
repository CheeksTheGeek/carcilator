// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Post package repair: hard (hPPR, §4.32) and soft (sPPR, §4.33).
//!
//! **Sequence** (hPPR WRA case §4.32.1, WR case §4.32.2, sPPR §4.33.1): all banks precharged, DBI and CRC disabled;
//! MR4 A13 = 1 (hPPR) or A5 = 1 (sPPR); wait tMOD; the four MR0 guard keys of Table 100, each tMOD after the
//! previous command and with nothing in between but DES; ACT of the failing row (bank group, bank, row); WR/WRA
//! after tRCD - the column is ignored; from WL on the data of the target DRAM must be all LOW for 4 tCK (a BL8
//! burst of zeros; all HIGH for 2 tCK or more = not selected, the DRAM does not repair; anything else = unknown
//! execution, reported); the write data never reach the array; wait tPGM, PRE; wait tPGM_Exit; MR4 bit = 0; any
//! valid command after tPGMPST; MR0 must be re-programmed before the DRAM is accessed (Table 100 note 3: the guard
//! keys are MR0 writes). An interrupted or out-of-order guard key aborts the sequence without error indication
//! from the DRAM (reported here as `PPR(sequence)`); later ACT/WR are normal commands.
//!
//! **Repair**: the failed row of the bank then maps to a spare row (`Memory::repair_row`): reads and writes of the
//! failed row address reach the spare, which starts uninitialised (X). One repair element per bank group; hPPR
//! is permanent (survives RESET_n), sPPR volatile (lost at the next reset, a second sPPR in the same bank group
//! replaces the first); once hPPR is used in a bank group both kinds of sequence to it are ignored; sPPR must be
//! cleared (reset) before an hPPR. Data: WRA case - the two banks holding the repaired row (BA0 don't care) lose
//! their data, other banks keep it if REF is issued; WR case - no refresh is possible, retention is lost
//! everywhere; sPPR - only the seed row and its associated rows (Table 104: the rows that differ in BA0, A17, A16,
//! A15, A14, A13, A1, A0; both BA0 states) lose their data.
//!
//! **Timing**: tPGM (hPPR): Table 102 gives tPGMa = 1000 ms (x4/x8) and tPGMb = 2000 ms (x16), Figures 185/186
//! draw tPGM(min) = 200 ms (UNRESOLVED): the table is normative and the default; [`Tpgm::Figure185`] selects 200 ms
//! and [`Tpgm::Custom`] any value (fast simulation, like `Options::fast_init`). sPPR tPGM = WL + 4 tCK + tWR.
//! tPGM_Exit 15 ns (hPPR, Table 102) / 20 ns (sPPR, §4.33.1 step 8); tPGMPST 50 us (hPPR) / tMOD (sPPR, step 9).
//! The A13/A5 conflict (Fig 187 labels the sPPR exit MRS "A13 = 0", the prose says "A5 = 0"): the prose is used, the
//! exit is the write of 0 to the MR4 bit that entered. The WRA case may issue REF from PL + WL + BL/2 + tWR + tRP
//! after the WRA, at least tREFI/4 apart; the WR case and sPPR allow no REF between entry and exit. During the hPPR
//! WR case the core is told the clock and refresh are a don't care (`Ctx::set_dormant`).
//!
//! The write command and the PRE are executed by the core (bank state, tRCD, tRAS, tWR); the guard keys are
//! claimed by this feature (they must not become MR0 writes).

use crate::command::Command;
use crate::config::{Density, Width};
use crate::datapath::WriteBurst;
use crate::feature::{CommandAction, Ctx, Feature, WriteAction};
use crate::memory::SPARE_ROW_BASE;
use crate::rules::Rule;

/// How tPGM of an hPPR sequence is chosen (JESD79-4C Table 102 vs Figures 185/186).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tpgm {
    /// Table 102: tPGMa = 1000 ms (x4/x8), tPGMb = 2000 ms (x16). Default.
    Table102,
    /// Figures 185/186: tPGM(min) = 200 ms.
    Figure185,
    /// An explicit minimum in ps (fast simulation).
    Custom(u64),
}

/// Which rows lose their data on an sPPR (Table 104 is only a list of column headers, UNRESOLVED 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Associated {
    /// The seed row and every row that differs in any of BA0, A17, A16, A15, A14, A13, A1, A0 (both BA0 states).
    Table104,
    /// Only the seed row.
    SeedOnly,
}

/// (hPPR supported, sPPR supported) by density: hPPR is optional for 4 Gb and required from 8 Gb up, sPPR optional
/// for 4 and 8 Gb and required above (§4.32, §4.33); 2 Gb parts have neither. This is what MPR page 2 MPR0 bits
/// [7] and [6] report (§4.32.4).
pub fn support(density: Density) -> (bool, bool) {
    let s = density.gb() >= 4;
    (s, s)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sel {
    Low,
    High,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    bg: u32,
    ba: u32,
    row: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seq {
    Idle,
    /// Entry MRS seen, `next` guard keys of 4 done; `last` = cycle of the previous MRS.
    Keys { hard: bool, next: u8, last: u64 },
    /// Four keys done, waiting for the ACT.
    Armed { hard: bool, last: u64 },
    Activated { hard: bool, t: Target },
    Written {
        hard: bool,
        ap: bool,
        t: Target,
        wr_cycle: u64,
        wr_t: u64,
        sel: Option<Sel>,
        last_ref: Option<u64>,
    },
    /// PRE seen at `pre_t` ps (`tpgm_ok` = tPGM was satisfied).
    Pre {
        hard: bool,
        ap: bool,
        t: Target,
        sel: Option<Sel>,
        pre_t: u64,
        tpgm_ok: bool,
        last_ref: Option<u64>,
    },
    /// Interrupted: waits for the MR4 bit to be written 0.
    Aborted,
    /// Exit MRS at `t` ps: valid commands only after `until` ps.
    Exited { until: u64 },
}

#[derive(Clone, Debug)]
pub struct Ppr {
    tpgm: Tpgm,
    associated: Associated,
    /// Override [`support`] (None = by density).
    hard_supported: Option<bool>,
    soft_supported: Option<bool>,
    seq: Seq,
    /// hPPR used per bank group (permanent).
    hard_used: [bool; 4],
    /// sPPR outstanding per bank group: (bank, row) (volatile).
    soft: [Option<(u32, u32)>; 4],
    /// MR0 holds the guard-key garbage until it is re-programmed.
    mr0_stale: bool,
}

impl Default for Ppr {
    fn default() -> Self {
        Ppr {
            tpgm: Tpgm::Table102,
            associated: Associated::Table104,
            hard_supported: None,
            soft_supported: None,
            seq: Seq::Idle,
            hard_used: [false; 4],
            soft: [None; 4],
            mr0_stale: false,
        }
    }
}

/// The bits of MR0 the four guard keys fix: (A11, A10, A9, A8, A7) of Table 100.
const KEYS: [[bool; 5]; 4] = [
    [true, true, false, false, true],
    [false, true, true, true, true],
    [true, false, true, true, true],
    [false, false, true, true, true],
];

impl Ppr {
    /// The hPPR programming time to enforce (default [`Tpgm::Table102`]).
    pub fn tpgm(mut self, t: Tpgm) -> Self {
        self.tpgm = t;
        self
    }
    /// Which rows an sPPR destroys (default [`Associated::Table104`]).
    pub fn associated(mut self, a: Associated) -> Self {
        self.associated = a;
        self
    }
    /// Override the support by density ([`support`]): `Some(false)` makes the sequences of that kind ignored.
    pub fn support_override(mut self, hard: Option<bool>, soft: Option<bool>) -> Self {
        self.hard_supported = hard;
        self.soft_supported = soft;
        self
    }
}

fn guard_key_ok(key: usize, op: u32, bg1: bool, width: Width, density: Density) -> bool {
    let k = KEYS[key];
    let bit = |n: u32| (op >> n) & 1 == 1;
    let a = [bit(11), bit(10), bit(9), bit(8), bit(7)];
    if a != k {
        return false;
    }
    // BG1 is a don't care on x16 only.
    if bg1 && width != Width::X16 {
        return false;
    }
    // A6:A0 = 1111111, or a don't care on 4 Gb and 8 Gb dies.
    density.gb() <= 8 || op & 0x7f == 0x7f
}

/// The rows whose data an sPPR destroys besides the seed row (Table 104).
fn associated_rows(row: u32, row_bits: u32) -> Vec<u32> {
    let vars: Vec<u32> = [17u32, 16, 15, 14, 13, 1, 0]
        .into_iter()
        .filter(|&b| b < row_bits)
        .collect();
    let clear: u32 = vars.iter().fold(0, |m, b| m | (1 << b));
    (0..1u32 << vars.len())
        .map(|m| {
            let mut r = row & !clear;
            for (i, b) in vars.iter().enumerate() {
                if (m >> i) & 1 == 1 {
                    r |= 1 << b;
                }
            }
            r
        })
        .collect()
}

fn classify(b: &WriteBurst, lane_masks: &[u32]) -> Sel {
    let mut low = b.nbeats >= 8;
    let mut high = b.nbeats >= 4;
    for (l, lane) in b.beats.iter().enumerate() {
        for (i, beat) in lane.iter().enumerate() {
            let Some(beat) = beat else {
                low = false;
                if i < 4 {
                    high = false;
                }
                continue;
            };
            let m = lane_masks[l];
            let known = beat.dq.unk & m == 0;
            if !(known && beat.dq.val & m == 0) {
                low = false;
            }
            if i < 4 && !(known && beat.dq.val & m == m) {
                high = false;
            }
        }
    }
    if low {
        Sel::Low
    } else if high {
        Sel::High
    } else {
        Sel::Unknown
    }
}

impl Ppr {
    fn tpgm_ps(&self, width: Width) -> u64 {
        super::lit("tPGM", self.tpgm_ps_raw(width))
    }

    fn tpgm_ps_raw(&self, width: Width) -> u64 {
        match self.tpgm {
            Tpgm::Table102 => {
                if width == Width::X16 {
                    2_000_000_000_000
                } else {
                    1_000_000_000_000
                }
            }
            Tpgm::Figure185 => 200_000_000_000,
            Tpgm::Custom(ps) => ps,
        }
    }

    fn supported(&self, ctx: &Ctx, hard: bool) -> bool {
        let (h, s) = support(ctx.cfg.density);
        if hard {
            self.hard_supported.unwrap_or(h)
        } else {
            self.soft_supported.unwrap_or(s)
        }
    }

    fn abort(&mut self, ctx: &mut Ctx, cmd: &Command, why: &str) {
        ctx.report(
            Rule::ppr_seq,
            Some(cmd.abbr()),
            cmd.bank(),
            format!("{why}: the PPR sequence is not executed"),
        );
        self.seq = Seq::Aborted;
        ctx.set_dormant(false);
    }

    fn lane_masks(ctx: &Ctx) -> Vec<u32> {
        match ctx.cfg.width {
            Width::X4 => vec![0xf],
            Width::X8 => vec![0xff],
            Width::X16 => vec![0xff, 0xff00],
        }
    }

    /// The WRA-case REF rules (§4.32.1): not before PL + WL + BL/2 + tWR + tRP after the WRA, at least tREFI/4
    /// apart.
    fn check_wra_ref(&self, ctx: &mut Ctx, wr_cycle: u64, last_ref: Option<u64>) {
        let lat = ctx.latency;
        let need = lat.pl + lat.wl() + 4 + ctx.timings.t("tWR").nck + ctx.timings.core.trp.nck;
        let have = (ctx.cycle - wr_cycle) as i64;
        if have < need {
            ctx.report(
                Rule::ppr_seq,
                Some("REF"),
                None,
                format!("REF {have} nCK after the WRA < PL + WL + BL/2 + tWR + tRP = {need} nCK (§4.32.1)"),
            );
        }
        if let Some(l) = last_ref {
            let gap = ctx.t_ps - l;
            let min = super::lit("ppr.trefi4", ctx.timings.t("tREFI1").ps as u64 / 4);
            if gap < min {
                ctx.report(
                    Rule::ppr_seq,
                    Some("REF"),
                    None,
                    format!("back-to-back REF {gap} ps apart < tREFI/4 = {min} ps in hPPR mode (§4.32.1)"),
                );
            }
        }
    }

    /// The exit MRS: complete the repair if every step was clean.
    fn exit(&mut self, ctx: &mut Ctx, hard_bit: bool) {
        let seq = self.seq;
        self.seq = Seq::Idle;
        ctx.set_dormant(false);
        match seq {
            Seq::Pre {
                hard,
                ap,
                t,
                sel,
                pre_t,
                tpgm_ok,
                ..
            } if hard == hard_bit => {
                let exit_need = super::lit("tPGM_Exit", if hard { 15_000 } else { 20_000 });
                let since = ctx.t_ps - pre_t;
                let mut ok = tpgm_ok;
                if since < exit_need {
                    ok = false;
                    ctx.report(
                        Rule::tPGM_Exit,
                        Some("MRS"),
                        None,
                        format!("PPR exit MRS {since} ps after PRE < tPGM_Exit {exit_need} ps"),
                    );
                }
                let tmod = ctx.timings.t("tMOD");
                let post = super::lit("tPGMPST", if hard { 50_000_000 } else { tmod.ps as u64 });
                self.seq = Seq::Exited {
                    until: ctx.t_ps + post,
                };
                self.mr0_stale = true;
                if ok && sel == Some(Sel::Low) {
                    self.commit(ctx, hard, ap, t);
                } else if hard && !ap {
                    // WR case: no refresh happened, retention is lost either way.
                    ctx.mem.lose_contents();
                }
            }
            Seq::Idle => {}
            _ => {
                // Exit of an aborted / incomplete sequence: nothing is repaired; MR0 is stale once the four keys
                // were consumed.
                if matches!(
                    seq,
                    Seq::Armed { .. } | Seq::Activated { .. } | Seq::Written { .. } | Seq::Pre { .. }
                ) {
                    self.mr0_stale = true;
                }
            }
        }
    }

    fn commit(&mut self, ctx: &mut Ctx, hard: bool, ap: bool, t: Target) {
        let bgi = (t.bg & 3) as usize;
        let spare = |hard: bool| SPARE_ROW_BASE + (hard as u32) * 0x100 + t.bg * 4 + t.ba;
        if hard {
            if self.hard_used[bgi] {
                return; // PPR resource unavailable: ignored (§4.33).
            }
            self.hard_used[bgi] = true;
            if ap {
                // WRA case: the two banks that hold the repaired row (BA0 don't care) lose their data.
                ctx.mem.poison_bank(t.bg, t.ba & !1);
                ctx.mem.poison_bank(t.bg, t.ba | 1);
            } else {
                ctx.mem.lose_contents();
            }
            ctx.mem.repair_row(t.bg, t.ba, t.row, spare(true), true);
        } else {
            if self.hard_used[bgi] {
                return;
            }
            if let Some((ba, row)) = self.soft[bgi].take() {
                ctx.mem.unrepair_row(t.bg, ba, row, false);
            }
            self.soft[bgi] = Some((t.ba, t.row));
            let rows = match self.associated {
                Associated::Table104 => {
                    associated_rows(t.row, ctx.cfg.geometry().row_bits)
                }
                Associated::SeedOnly => vec![t.row],
            };
            for r in rows {
                ctx.mem.poison_row_if_written(t.bg, t.ba, r);
                if self.associated == Associated::Table104 {
                    ctx.mem.poison_row_if_written(t.bg, t.ba ^ 1, r);
                }
            }
            ctx.mem.repair_row(t.bg, t.ba, t.row, spare(false), false);
        }
    }
}

impl Feature for Ppr {
    fn name(&self) -> &'static str {
        "ppr"
    }
    crate::features::feature_any!();

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr == 0 {
            self.mr0_stale = false;
            return;
        }
        if mr != 4 {
            return;
        }
        let ch = old ^ new;
        let rose = |bit: u32| (ch >> bit) & 1 == 1 && (new >> bit) & 1 == 1;
        if (rose(13) || rose(5)) && (new >> 13 & 1) + (new >> 5 & 1) > 1 {
            ctx.report(
                Rule::ppr_seq,
                Some("MRS"),
                None,
                "hPPR (A13) and sPPR (A5) enabled together: the first PPR mode must be exited (MR4 bit 0) before another is entered (§4.33)".into(),
            );
            self.seq = Seq::Aborted;
            return;
        }
        for (bit, hard) in [(13u32, true), (5, false)] {
            let was = (old >> bit) & 1 == 1;
            let now = (new >> bit) & 1 == 1;
            if ch >> bit & 1 == 0 {
                continue;
            }
            if now && !was {
                if !self.supported(ctx, hard) {
                    self.seq = Seq::Aborted;
                    continue;
                }
                if ctx.mr.write_dbi() || ctx.mr.read_dbi() || ctx.mr.write_crc() {
                    ctx.report(
                        Rule::ppr_seq,
                        Some("MRS"),
                        None,
                        "DBI and CRC must be disabled before entering PPR (§4.32.1 step 1)".into(),
                    );
                }
                if hard && self.soft.iter().any(|s| s.is_some()) {
                    ctx.report(
                        Rule::ppr_seq,
                        Some("MRS"),
                        None,
                        "an outstanding sPPR must be cleared (power cycle or RESET_n) before an hPPR (Table 103)".into(),
                    );
                    self.seq = Seq::Aborted;
                    continue;
                }
                self.seq = Seq::Keys {
                    hard,
                    next: 0,
                    last: ctx.cycle,
                };
            } else if was && !now {
                self.exit(ctx, hard);
            }
        }
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        let c = ctx.cycle;
        // MR0 stale after the guard keys: accessing the DRAM before re-programming it.
        if self.mr0_stale
            && matches!(
                cmd,
                Command::Act { .. } | Command::Rd { .. } | Command::Wr { .. }
            )
            && !matches!(self.seq, Seq::Armed { .. } | Seq::Activated { .. } | Seq::Written { .. })
        {
            ctx.report(
                Rule::ppr_seq,
                Some(cmd.abbr()),
                cmd.bank(),
                "MR0 was overwritten by the guard keys and not re-programmed before the access (Table 100 note 3)".into(),
            );
        }
        if let Seq::Exited { until } = self.seq
            && !cmd.is_des()
            && !matches!(cmd, Command::Nop) // NOP is not a command for a spacing rule
            && !matches!(cmd, Command::Pde | Command::Pdx)
        {
            if ctx.t_ps < until {
                ctx.report(
                    Rule::tPGMPST,
                    Some(cmd.abbr()),
                    cmd.bank(),
                    format!("{} {} ps before tPGMPST elapsed after the PPR exit", cmd.abbr(), until - ctx.t_ps),
                );
            } else {
                self.seq = Seq::Idle;
            }
        }
        let tmod = ctx.timings.t("tMOD").nck;
        match self.seq {
            Seq::Keys { hard, next, last } => match cmd {
                Command::Des | Command::CkeLow => {}
                Command::Mrs { mr: 0, op, bg1 }
                    if guard_key_ok(next as usize, *op, *bg1, ctx.cfg.width, ctx.cfg.density) =>
                {
                    let have = (c - last) as i64;
                    if have < tmod {
                        ctx.report(
                            Rule::tMOD,
                            Some("MRS"),
                            None,
                            format!("guard key {} registered {have} nCK after the previous MRS < tMOD {tmod} nCK", next + 1),
                        );
                    }
                    self.seq = if next == 3 {
                        Seq::Armed { hard, last: c }
                    } else {
                        Seq::Keys {
                            hard,
                            next: next + 1,
                            last: c,
                        }
                    };
                    return CommandAction::Handled;
                }
                // The exit MRS of an unfinished sequence passes (on_mrs aborts it).
                Command::Mrs { mr: 4, .. } => {}
                _ => self.abort(
                    ctx,
                    cmd,
                    &format!("guard key {} of 4 expected, got {}", next + 1, cmd.abbr()),
                ),
            },
            Seq::Armed { hard, last } => match cmd {
                Command::Des | Command::CkeLow => {}
                Command::Act { bg, ba, row } => {
                    let have = (c - last) as i64;
                    if have < tmod {
                        ctx.report(
                            Rule::tMOD,
                            Some("ACT"),
                            cmd.bank(),
                            format!("ACT {have} nCK after the last guard key < tMOD {tmod} nCK"),
                        );
                    }
                    let mask = (1u32 << ctx.cfg.geometry().row_bits) - 1;
                    self.seq = Seq::Activated {
                        hard,
                        t: Target {
                            bg: *bg,
                            ba: *ba,
                            row: *row & mask,
                        },
                    };
                }
                Command::Mrs { mr: 4, .. } => {}
                _ => self.abort(ctx, cmd, &format!("ACT expected after the guard keys, got {}", cmd.abbr())),
            },
            Seq::Activated { hard, t, .. } => match cmd {
                Command::Des | Command::CkeLow => {}
                Command::Wr { ap, .. } => {
                    self.seq = Seq::Written {
                        hard,
                        ap: *ap,
                        t,
                        wr_cycle: c,
                        wr_t: ctx.t_ps,
                        sel: None,
                        last_ref: None,
                    };
                    if hard && !*ap {
                        // WR case: no refresh in the sequence, tPGM lasts hundreds of ms.
                        ctx.set_dormant(true);
                    }
                }
                Command::Mrs { mr: 4, .. } => {}
                _ => self.abort(ctx, cmd, &format!("WR expected after the ACT, got {}", cmd.abbr())),
            },
            Seq::Written {
                hard,
                ap,
                t,
                wr_cycle,
                wr_t,
                sel,
                last_ref,
            } => match cmd {
                Command::Des | Command::CkeLow => {}
                Command::Ref { .. } => {
                    if hard && ap {
                        self.check_wra_ref(ctx, wr_cycle, last_ref);
                        self.seq = Seq::Written {
                            hard,
                            ap,
                            t,
                            wr_cycle,
                            wr_t,
                            sel,
                            last_ref: Some(ctx.t_ps),
                        };
                    } else {
                        ctx.report(
                            Rule::ppr_seq,
                            Some("REF"),
                            None,
                            "no refresh is allowed between PPR entry and exit in the WR case and sPPR (§4.32.2, §4.33.1)".into(),
                        );
                    }
                }
                Command::Pre { .. } | Command::Prea => {
                    let lat = *ctx.latency;
                    let data_end = wr_t + ((lat.wl() + 4) * ctx.cfg.tck_ps as i64) as u64;
                    let (need, label) = if hard {
                        (self.tpgm_ps(ctx.cfg.width), "tPGM")
                    } else {
                        (
                            (ctx.timings.t("tWR").nck * ctx.cfg.tck_ps as i64) as u64,
                            "tPGM = WL + 4 tCK + tWR",
                        )
                    };
                    let have = ctx.t_ps.saturating_sub(data_end);
                    let tpgm_ok = have >= need;
                    if !tpgm_ok {
                        ctx.report(
                            Rule::tPGM,
                            Some(cmd.abbr()),
                            cmd.bank(),
                            format!("PRE {have} ps after the end of the data window < {label} {need} ps"),
                        );
                    }
                    self.seq = Seq::Pre {
                        hard,
                        ap,
                        t,
                        sel,
                        pre_t: ctx.t_ps,
                        tpgm_ok,
                        last_ref,
                    };
                }
                Command::Mrs { mr: 4, .. } => {}
                _ => self.abort(ctx, cmd, &format!("{} between the WR and the PRE of a PPR sequence (only DES and PRE; REF in the hPPR WRA case)", cmd.abbr())),
            },
            Seq::Pre {
                hard,
                ap,
                t,
                sel,
                pre_t,
                tpgm_ok,
                last_ref,
            } => match cmd {
                Command::Des | Command::CkeLow => {}
                Command::Ref { .. } if hard && ap => {
                    self.seq = Seq::Pre {
                        hard,
                        ap,
                        t,
                        sel,
                        pre_t,
                        tpgm_ok,
                        last_ref: Some(ctx.t_ps),
                    };
                    if let Some(l) = last_ref {
                        let gap = ctx.t_ps - l;
                        let min = super::lit("ppr.trefi4", ctx.timings.t("tREFI1").ps as u64 / 4);
                        if gap < min {
                            ctx.report(
                                Rule::ppr_seq,
                                Some("REF"),
                                None,
                                format!("back-to-back REF {gap} ps apart < tREFI/4 = {min} ps in hPPR mode (§4.32.1)"),
                            );
                        }
                    }
                }
                Command::Mrs { mr: 4, .. } => {}
                _ => self.abort(ctx, cmd, &format!("{} between the PRE and the exit MRS of a PPR sequence", cmd.abbr())),
            },
            Seq::Idle | Seq::Aborted | Seq::Exited { .. } => {}
        }
        CommandAction::Core
    }

    fn on_write_burst(&mut self, ctx: &mut Ctx, burst: &mut WriteBurst) -> WriteAction {
        if let Seq::Written {
            hard,
            ap,
            t,
            wr_cycle,
            wr_t,
            last_ref,
            ..
        } = self.seq
            && burst.cmd_cycle == wr_cycle
        {
            let sel = classify(burst, &Self::lane_masks(ctx));
            if sel == Sel::Unknown {
                ctx.report(
                    Rule::ppr_seq,
                    Some("WR"),
                    Some((t.bg, t.ba)),
                    "the DQs are neither all LOW for 4 tCK nor all HIGH for the first 2 tCK: PPR execution is unknown (§4.32.1 step 6)".into(),
                );
            }
            self.seq = Seq::Written {
                hard,
                ap,
                t,
                wr_cycle,
                wr_t,
                sel: Some(sel),
                last_ref,
            };
            return WriteAction::Drop;
        }
        WriteAction::Commit
    }

    fn on_reset(&mut self) {
        // hPPR is permanent; everything volatile is lost.
        self.seq = Seq::Idle;
        self.soft = [None; 4];
        self.mr0_stale = false;
    }
}
