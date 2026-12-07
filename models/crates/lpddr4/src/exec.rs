// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command sampling, decode (JESD209-4E §4.46.1 Table 175) and execution with the timing checker.

use crate::device::{Dec, Device, Ev, Half, K, NEVER, ONLY_DES};
use crate::mr;
use crate::pins::ChanIn;
use crate::rules::Rule;
use crate::spec::geometry;

/// A fully assembled command.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Cmd {
    Des,
    Act { bank: u8, row: u32 },
    Pre { bank: u8, all: bool },
    Ref { bank: u8, all: bool, rfm: bool },
    Sre,
    Srx,
    Rd { bank: u8, col: u32, bl: u32, ap: bool },
    Wr { bank: u8, col: u32, bl: u32, ap: bool },
    Mwr { bank: u8, col: u32, ap: bool },
    Mrw { ma: u8, op: u8 },
    Mrr { ma: u8 },
    Mpc { op: u8 },
}

impl Cmd {
    fn kind(&self) -> K {
        match self {
            Cmd::Des => K::Des,
            Cmd::Act { .. } => K::Act,
            Cmd::Pre { .. } => K::Pre,
            Cmd::Ref { .. } => K::Ref,
            Cmd::Sre => K::Sre,
            Cmd::Srx => K::Srx,
            Cmd::Rd { .. } => K::Rd,
            Cmd::Wr { .. } => K::Wr,
            Cmd::Mwr { .. } => K::Mwr,
            Cmd::Mrw { .. } => K::Mrw,
            Cmd::Mrr { .. } => K::Mrr,
            Cmd::Mpc { .. } => K::Mpc,
        }
    }
}

pub(crate) const MPC_RD_FIFO: u8 = 0b1000001;
pub(crate) const MPC_RD_CAL: u8 = 0b1000011;
pub(crate) const MPC_WR_FIFO: u8 = 0b1000111;
pub(crate) const MPC_DQS_START: u8 = 0b1001011;
pub(crate) const MPC_DQS_STOP: u8 = 0b1001101;
pub(crate) const MPC_ZQ_START: u8 = 0b1001111;
pub(crate) const MPC_ZQ_LATCH: u8 = 0b1010001;

fn decode(c1: u8) -> Dec {
    let b = |i: u8| (c1 >> i) & 1;
    if b(0) == 1 {
        return if b(1) == 0 { Dec::Act1 } else { Dec::Act2 };
    }
    match (b(1), b(2), b(3), b(4)) {
        (0, 0, 0, 0) => Dec::Mpc,
        (0, 0, 0, 1) => Dec::Pre,
        (0, 0, 1, 0) => Dec::Ref,
        (0, 0, 1, 1) => Dec::Sre,
        (0, 1, 0, 0) => Dec::Wr1,
        (0, 1, 0, 1) => Dec::Srx,
        (0, 1, 1, 0) => Dec::Mwr1,
        (1, 0, 0, 0) => Dec::Rd1,
        (1, 0, 0, 1) => Dec::Cas2,
        (1, 1, 0, 0) => Dec::Mrw1,
        (1, 1, 0, 1) => Dec::Mrw2,
        (1, 1, 1, 0) => Dec::Mrr1,
        _ => Dec::Rfu,
    }
}

impl Device {
    /// CK_t rising edge: sample CS / CA as they were before this time step.
    pub(crate) fn sample_cmd(&mut self, c: usize, t: i64) {
        let s: ChanIn = self.ch[c].settled;
        if s.cke.level() != Some(true) {
            self.cbt_edge(c, t, &s);
            return;
        }
        let cs = match s.cs.level() {
            Some(b) => b,
            None => {
                self.v(c, Rule::x_cmd, t, None, None, "CS is unknown at a rising CK edge".into());
                return;
            }
        };
        if let Some((c1, _t1)) = self.ch[c].pend.take() {
            if !cs {
                let c2 = if s.ca.is_known(0x3F) {
                    (s.ca.val & 0x3F) as u8
                } else {
                    self.v(c, Rule::x_cmd, t, None, None, "CA is unknown in the second cycle of a command".into());
                    0
                };
                self.finish(c, t, c1, c2);
                return;
            }
            self.v(c, Rule::cmd_seq, t, None, None, "CS HIGH in the second cycle of a command (CS is LOW there, Table 175)".into());
            self.ch[c].expect = None;
        }
        if cs {
            if !s.ca.is_known(0x3F) {
                self.v(c, Rule::x_cmd, t, None, None, "CA is unknown while CS is HIGH".into());
                self.ch[c].expect = None;
                return;
            }
            if self.ch[c].des_need > 0 {
                self.ch[c].des_need = 0;
                self.v(c, Rule::cmd_seq, t, None, None, "command within two cycles after an MPC that needs two DES (Table 175 note 9)".into());
            }
            self.ch[c].pend = Some(((s.ca.val & 0x3F) as u8, t));
        } else {
            if self.ch[c].expect.take().is_some() {
                self.v(c, Rule::cmd_seq, t, None, None, "a DES cycle between the two halves of a command (Table 175 notes 9-12)".into());
            }
            if self.ch[c].des_need > 0 {
                self.ch[c].des_need -= 1;
            }
            self.on_cmd(c, t, Cmd::Des);
        }
    }

    fn finish(&mut self, c: usize, t: i64, c1: u8, c2: u8) {
        let dec = decode(c1);
        let exp = self.ch[c].expect.take();
        let b = |x: u8, i: u8| ((x >> i) & 1) as u32;
        let bank = c2 & 7;
        let bad_seq = |s: &mut Device, what: &str| {
            s.v(c, Rule::cmd_seq, t, None, None, what.to_string());
        };
        match dec {
            Dec::Act1 => {
                if exp.is_some() {
                    bad_seq(self, "ACT-1 while another two-part command is incomplete");
                }
                let r_hi = (((c1 >> 2) & 0xF) as u32) << 12 | b(c2, 3) << 16 | b(c2, 4) << 10 | b(c2, 5) << 11;
                self.ch[c].expect = Some(Half::Act1 { bank, r_hi });
            }
            Dec::Act2 => match exp {
                Some(Half::Act1 { bank, r_hi }) => {
                    let row = r_hi | (c2 & 0x3F) as u32 | (((c1 >> 2) & 0xF) as u32) << 6;
                    self.on_cmd(c, t, Cmd::Act { bank, row });
                }
                _ => bad_seq(self, "ACT-2 without ACT-1 directly before it"),
            },
            Dec::Wr1 | Dec::Mwr1 | Dec::Rd1 | Dec::Mrr1 => {
                if exp.is_some() {
                    bad_seq(self, "a column command while another two-part command is incomplete");
                }
                let kind = match dec {
                    Dec::Wr1 => K::Wr,
                    Dec::Mwr1 => K::Mwr,
                    Dec::Rd1 => K::Rd,
                    _ => K::Mrr,
                };
                if matches!(dec, Dec::Mwr1) && b(c1, 5) != 0 {
                    self.v(c, Rule::cmd_illegal, t, Some("MWR"), None, "MWR-1 with CA5 HIGH (Table 175 note 5: CA5 must be LOW)".into());
                }
                self.ch[c].expect = Some(Half::Cas {
                    kind,
                    bank,
                    bl: b(c1, 5),
                    ap: b(c2, 5) != 0,
                    c9: b(c2, 4),
                    mpc: if kind == K::Mrr { c2 & 0x3F } else { 0 },
                });
            }
            Dec::Mpc => {
                if exp.is_some() {
                    bad_seq(self, "MPC while another two-part command is incomplete");
                }
                let op = (c2 & 0x3F) | (((c1 >> 5) & 1) << 6);
                if op >> 6 == 0 {
                    self.on_cmd(c, t, Cmd::Mpc { op });
                } else if matches!(op, MPC_RD_FIFO | MPC_RD_CAL | MPC_WR_FIFO) {
                    self.ch[c].expect = Some(Half::Cas { kind: K::Mpc, bank: 0, bl: 0, ap: false, c9: 0, mpc: op });
                } else if matches!(op, MPC_DQS_START | MPC_DQS_STOP | MPC_ZQ_START | MPC_ZQ_LATCH) {
                    self.on_cmd(c, t, Cmd::Mpc { op });
                    self.ch[c].des_need = 2;
                } else {
                    self.v(c, Rule::cmd_illegal, t, Some("MPC"), None, format!("MPC operand {op:07b} is reserved (Table 156)"));
                }
            }
            Dec::Cas2 => match exp {
                Some(Half::Cas { kind, bank, bl, ap, c9, mpc, .. }) => {
                    let c8 = b(c1, 5);
                    let c27 = (c2 & 0x3F) as u32;
                    let col = c9 << 9 | c8 << 8 | c27 << 2;
                    match kind {
                        K::Rd => {
                            let bl = self.bl_of(c, bl);
                            self.on_cmd(c, t, Cmd::Rd { bank, col, bl, ap })
                        }
                        K::Wr => {
                            if c27 & 3 != 0 {
                                self.v(c, Rule::cmd_illegal, t, Some("WR"), Some(bank as u32), "CAS-2 of a write with C[3:2] HIGH (Table 175 note 8)".into());
                            }
                            let bl = self.bl_of(c, bl);
                            self.on_cmd(c, t, Cmd::Wr { bank, col, bl, ap })
                        }
                        K::Mwr => {
                            if c27 & 3 != 0 {
                                self.v(c, Rule::cmd_illegal, t, Some("MWR"), Some(bank as u32), "CAS-2 of a masked write with C[3:2] HIGH (Table 175 note 8)".into());
                            }
                            self.on_cmd(c, t, Cmd::Mwr { bank, col, ap })
                        }
                        K::Mrr => self.on_cmd(c, t, Cmd::Mrr { ma: mpc }),
                        _ => {
                            if c8 != 0 || c27 != 0 {
                                self.v(c, Rule::cmd_illegal, t, Some("MPC"), None, "CAS-2 operands after an MPC must be LOW (Table 156 note 6)".into());
                            }
                            self.on_cmd(c, t, Cmd::Mpc { op: mpc })
                        }
                    }
                }
                _ => bad_seq(self, "CAS-2 without a column command directly before it"),
            },
            Dec::Mrw1 => {
                if exp.is_some() {
                    bad_seq(self, "MRW-1 while another two-part command is incomplete");
                }
                self.ch[c].expect = Some(Half::Mrw1 { ma: c2 & 0x3F, op7: b(c1, 5) as u8 });
            }
            Dec::Mrw2 => match exp {
                Some(Half::Mrw1 { ma, op7 }) => {
                    let op = op7 << 7 | (b(c1, 5) as u8) << 6 | (c2 & 0x3F);
                    self.on_cmd(c, t, Cmd::Mrw { ma, op });
                }
                _ => bad_seq(self, "MRW-2 without MRW-1 directly before it"),
            },
            Dec::Pre => {
                if exp.is_some() {
                    bad_seq(self, "PRE while another two-part command is incomplete");
                }
                self.on_cmd(c, t, Cmd::Pre { bank, all: b(c1, 5) != 0 });
            }
            Dec::Ref => {
                if exp.is_some() {
                    bad_seq(self, "REF while another two-part command is incomplete");
                }
                self.on_cmd(c, t, Cmd::Ref { bank, all: b(c1, 5) != 0, rfm: b(c2, 3) != 0 });
            }
            Dec::Sre | Dec::Srx => {
                if exp.is_some() {
                    bad_seq(self, "SRE/SRX while another two-part command is incomplete");
                }
                self.on_cmd(c, t, if matches!(dec, Dec::Sre) { Cmd::Sre } else { Cmd::Srx });
            }
            Dec::Rfu => {
                if exp.is_some() {
                    bad_seq(self, "RFU command while another two-part command is incomplete");
                }
                self.v(c, Rule::cmd_rfu, t, None, None, format!("RFU command encoding CA[5:0] = {c1:06b} (Table 175)"));
            }
        }
    }

    /// The burst length of a column command (MR1 OP[1:0]: 00 BL16, 01 BL32, 10 on-the-fly by the command's BL bit).
    fn bl_of(&self, c: usize, bit: u32) -> u32 {
        match self.ch[c].mr.bl_mode() {
            1 => 32,
            2
                if bit != 0 => { 32 }
            _ => 16,
        }
    }

    fn derate(&self, c: usize, name: &str) -> i64 {
        if self.temp_c > 85 { self.tm.min_ps(name, self.ch[c].tck) } else { 0 }
    }

    fn lat(&self, c: usize) -> mr::Latencies {
        let ch = &self.ch[c];
        mr::latencies(&ch.mr, self.cfg.byte_mode, crate::spec::band_of_tck(ch.tck))
    }

    /// All banks idle (no open row, no auto-precharge in progress)?
    pub(crate) fn all_idle(&self, c: usize, t: i64) -> bool {
        self.ch[c].banks.iter().all(|b| b.row.is_none() && !(b.ap_busy && t < b.ap_ready))
    }

    pub(crate) fn on_cmd(&mut self, c: usize, t: i64, cmd: Cmd) {
        let k = cmd.kind();
        let kn = Some(k.name());
        let tck = self.ch[c].tck;
        if k != K::Des {
            self.ch[c].cmd_t = t;
        }
        // gates (tINIT5, tXP, tXSR, tMRD, tFC, ...)
        let gates: Vec<_> = self.ch[c].gates.iter().copied().filter(|g| g.until > t).collect();
        self.ch[c].gates.retain(|g| g.until > t);
        for g in gates {
            if g.allow & k.bit() == 0 {
                self.v(c, g.rule, t, kn, None, format!("{} {} ps before the gate opens ({}) at tCK {tck} ps", k.name(), g.until - t, g.what));
            }
        }
        if k != K::Des && self.ch[c].freq_chg_t > NEVER / 2 {
            let (f, lim) = (self.ch[c].freq_chg_t, self.min_ps(c, "tCKFSPX"));
            self.need(c, Rule::tCKFSPX, "tCKFSPX", f, lim, t, Some(k), None, "command after a clock frequency change");
        }
        // channel state
        let (sr, wl, rpt) = (self.ch[c].sr, self.ch[c].mr.write_leveling(), self.ch[c].mr.rpt());
        if sr && !matches!(cmd, Cmd::Des | Cmd::Mrr { .. } | Cmd::Mrw { .. } | Cmd::Mpc { .. } | Cmd::Srx) {
            self.v(c, Rule::state, t, kn, None, "command not allowed in self refresh (only MRR, MRW, MPC, DES and SRX; §4.20.1)".into());
        }
        if wl && !matches!(cmd, Cmd::Des | Cmd::Mrw { .. }) {
            self.v(c, Rule::wl_mode, t, kn, None, "only an MRW clearing MR2 OP7 is allowed in write leveling mode".into());
        }
        if rpt && !matches!(cmd, Cmd::Des | Cmd::Mrw { .. } | Cmd::Mpc { op: MPC_RD_CAL }) {
            self.v(c, Rule::rpt_mode, t, kn, None, "only RD DQ calibration (and the MRW leaving the mode) in read preamble training".into());
        }
        if k != K::Des {
            // MR4 temperature registers need no refresh-state tracking here
            self.ch[c].last[k as usize] = Some(Ev { t });
        }
        match cmd {
            Cmd::Des => {}
            Cmd::Act { bank, row } => self.do_act(c, t, bank as usize, row),
            Cmd::Pre { bank, all } => self.do_pre(c, t, bank as usize, all),
            Cmd::Ref { bank, all, rfm } => self.do_ref(c, t, bank as usize, all, rfm),
            Cmd::Sre => self.do_sre(c, t),
            Cmd::Srx => self.do_srx(c, t),
            Cmd::Rd { bank, col, bl, ap } => self.do_col(c, t, K::Rd, bank as usize, col, bl, ap),
            Cmd::Wr { bank, col, bl, ap } => self.do_col(c, t, K::Wr, bank as usize, col, bl, ap),
            Cmd::Mwr { bank, col, ap } => self.do_col(c, t, K::Mwr, bank as usize, col, 16, ap),
            Cmd::Mrw { ma, op } => self.do_mrw(c, t, ma as usize, op),
            Cmd::Mrr { ma } => self.do_mrr(c, t, ma as usize),
            Cmd::Mpc { op } => self.do_mpc(c, t, op),
        }
    }

    // ---------------------------------------------------------------- ACT
    fn do_act(&mut self, c: usize, t: i64, b: usize, row: u32) {
        let g = geometry(self.cfg.density_gb).expect("density");
        let bk = self.ch[c].banks[b];
        if row >= g.rows || (matches!(g.gb, 3 | 6 | 12) && (row >> (g.row_bits - 1)) & 1 == 1 && (row >> (g.row_bits - 2)) & 1 == 1) {
            self.v(c, Rule::cmd_illegal, t, Some("ACT"), Some(b as u32), format!("row {row:#x} is outside the density ({} rows, Table 3 note 3)", g.rows));
        }
        if bk.row.is_some() {
            self.v(c, Rule::state, t, Some("ACT"), Some(b as u32), "ACT to a bank that is not precharged".into());
        }
        if bk.ap_busy {
            let lim = bk.ap_ready - bk.t_pre.min(bk.ap_ready);
            let _ = lim;
            if t < self.lim(c, "AP(precharge)", bk.ap_ready) {
                self.v(c, Rule::ap_precharge, t, Some("ACT"), Some(b as u32), format!("ACT {} ps before the auto-precharge completes (nRTP/nWR + tRPpb)", bk.ap_ready - t));
            }
        } else {
            let (name, lim) = if bk.pre_all { ("tRPab", self.min_ps(c, "tRPab")) } else { ("tRPpb", self.min_ps(c, "tRPpb")) };
            let rule = if bk.pre_all { Rule::tRPab } else { Rule::tRPpb };
            let lim = lim + self.derate(c, "tRP_derate");
            self.need(c, rule, name, bk.t_pre, lim, t, Some(K::Act), Some(b as u32), "ACT after PRECHARGE");
        }
        // tRC = tRAS + tRP
        let trp = if bk.pre_all { self.min_ps(c, "tRPab") } else { self.min_ps(c, "tRPpb") };
        let trc = self.min_ps(c, "tRAS") + trp + self.derate(c, "tRC_derate");
        self.need(c, Rule::tRC, "tRC", bk.t_act, trc, t, Some(K::Act), Some(b as u32), "ACT to ACT of the same bank");
        // tRRD (to the previous ACT or REFpb of another bank) and tFAW
        let last_act = self.ch[c].act_log.back().copied().unwrap_or(NEVER);
        let rrd = self.min_ps(c, "tRRD") + self.derate(c, "tRRD_derate");
        self.need(c, Rule::tRRD, "tRRD", last_act, rrd, t, Some(K::Act), Some(b as u32), "ACT after an ACT/REFpb");
        if self.ch[c].act_log.len() >= 4 {
            let oldest = self.ch[c].act_log[self.ch[c].act_log.len() - 4];
            let lim = self.min_ps(c, "tFAW");
            self.need(c, Rule::tFAW, "tFAW", oldest, lim, t, Some(K::Act), Some(b as u32), "fifth ACT/REFpb inside tFAW");
        }
        let (rab, rpb) = (self.ch[c].last_refab, bk.ref_t);
        let (rule_ab, name_ab, trfcab) = self.cycle_ab(c);
        let (rule_pb, name_pb, trfcpb) = self.cycle_pb(c, bk.ref_rfm);
        self.need(c, rule_ab, name_ab, rab, trfcab, t, Some(K::Act), Some(b as u32), "ACT after REFab / RFMab");
        self.need(c, rule_pb, name_pb, rpb, trfcpb, t, Some(K::Act), Some(b as u32), "ACT after REFpb / RFMpb of the same bank");
        if let Some((raaimt, mult, _)) = self.cfg.opts.rfm {
            let mmt = self.lim(c, "RAAMMT", (raaimt * [2, 4, 6, 8][mult as usize & 3]) as i64);
            if bk.raa as i64 >= mmt {
                self.v(c, Rule::rfm_raa, t, Some("ACT"), Some(b as u32), format!("RAA counter {} reached RAAMMT {mmt}", bk.raa));
            }
        }
        let ch = &mut self.ch[c];
        let bank = &mut ch.banks[b];
        bank.row = Some(row);
        bank.t_act = t;
        bank.ap_busy = false;
        bank.rd = None;
        bank.wr = None;
        bank.pre_ok_rd = NEVER;
        bank.pre_ok_wr = NEVER;
        bank.raa += 1;
        ch.act_log.push_back(t);
        while ch.act_log.len() > 4 {
            ch.act_log.pop_front();
        }
    }

    // ---------------------------------------------------------------- PRE
    fn do_pre(&mut self, c: usize, t: i64, b: usize, all: bool) {
        let ppd = self.min_ps(c, "tPPD");
        let last_pre = self.ch[c].last_pre;
        self.need(c, Rule::tPPD, "tPPD", last_pre, ppd, t, Some(K::Pre), if all { None } else { Some(b as u32) }, "PRE to PRE");
        let range: Vec<usize> = if all { (0..8).collect() } else { vec![b] };
        for i in range {
            let bk = self.ch[c].banks[i];
            if bk.row.is_some() {
                let tras = self.min_ps(c, "tRAS") + self.derate(c, "tRAS_derate");
                self.need(c, Rule::tRAS, "tRAS", bk.t_act, tras, t, Some(K::Pre), Some(i as u32), "PRE after ACT");
                if bk.rd.is_some()
                    && t < self.lim(c, "tRTP", bk.pre_ok_rd) {
                        self.v(c, Rule::tRTP, t, Some("PRE"), Some(i as u32), format!("PRE {} ps before tRTP after the READ", bk.pre_ok_rd - t));
                    }
                if bk.wr.is_some() && t < self.lim(c, "tWR", bk.pre_ok_wr) {
                    self.v(c, Rule::tWR, t, Some("PRE"), Some(i as u32), format!("PRE {} ps before WL + 1 + BL/2 + tWR after the WRITE", bk.pre_ok_wr - t));
                }
            }
            let bank = &mut self.ch[c].banks[i];
            bank.row = None;
            bank.t_pre = t;
            bank.pre_all = all;
            bank.rd = None;
            bank.wr = None;
        }
        self.ch[c].last_pre = t;
    }

    // ---------------------------------------------------------------- REF
    /// The cycle time of the last all-bank refresh-type command: tRFCab after a REFab, tRFMab after an RFMab (Table 176; where the table says TBD the
    /// REF cycle time applies, §4.47.1 "same minimum separation requirements as those for the REF command").
    fn cycle_ab(&self, c: usize) -> (Rule, &'static str, i64) {
        if self.ch[c].last_refab_rfm && self.tm.row("tRFMab", false).is_some() {
            (Rule::tRFMab, "tRFMab", self.min_ps(c, "tRFMab"))
        } else {
            (Rule::tRFCab, "tRFCab", self.min_ps(c, "tRFCab"))
        }
    }

    /// The same for a per bank refresh-type command (`rfm`: it was an RFMpb).
    fn cycle_pb(&self, c: usize, rfm: bool) -> (Rule, &'static str, i64) {
        if rfm && self.tm.row("tRFMpb", false).is_some() {
            (Rule::tRFMpb, "tRFMpb", self.min_ps(c, "tRFMpb"))
        } else {
            (Rule::tRFCpb, "tRFCpb", self.min_ps(c, "tRFCpb"))
        }
    }

    /// RAA decrement of a refresh-type command: RAAIMT for a REF, RAAIMT x RAADEC (x1, x1.5, x2: MR36 OP[1:0], Table 83) for an RFM.
    fn raa_dec(&self, c: usize, rfm: bool) -> u32 {
        let n = match self.cfg.opts.rfm {
            Some((raaimt, _, dec)) if rfm => raaimt * (2 + (dec as u32 & 3)) / 2,
            Some((raaimt, ..)) => raaimt,
            None => return 0,
        };
        self.lim(c, "RAA_dec", n as i64).max(0) as u32
    }

    fn do_ref(&mut self, c: usize, t: i64, b: usize, all: bool, rfm: bool) {
        let kn = Some(K::Ref);
        // CA3 = H is an RFMab / RFMpb only when the device requires RFM (MR24 OP[0] = 1); otherwise it is ignored (§4.47.1 p.270)
        let is_rfm = rfm && self.cfg.opts.rfm.is_some();
        let tpb = self.min_ps(c, "tpbR2pbR");
        let (rab, rpb) = (self.ch[c].last_refab, self.ch[c].last_refpb);
        let (rule_ab, name_ab, trfcab) = self.cycle_ab(c);
        self.need(c, rule_ab, name_ab, rab, trfcab, t, kn, None, "REF after REFab / RFMab");
        if all {
            if !self.all_idle(c, t) {
                self.v(c, Rule::state, t, Some("REF"), None, "REFab with a bank not idle".into());
            }
            let (rule_pb, name_pb, trfcpb) = self.cycle_pb(c, self.ch[c].last_refpb_rfm);
            self.need(c, rule_pb, name_pb, rpb, trfcpb, t, kn, None, "REFab after REFpb / RFMpb");
            for i in 0..8 {
                let bk = self.ch[c].banks[i];
                let trp = self.min_ps(c, "tRPab");
                self.need(c, Rule::tRPab, "tRPab", bk.t_pre, trp, t, kn, Some(i as u32), "REFab after PRECHARGE");
            }
            let ch = &mut self.ch[c];
            ch.last_refab = t;
            ch.last_refab_rfm = is_rfm;
            if !is_rfm {
                // an RFM does not replace a periodic REF (§4.47.1 p.271): it is not counted as refresh
                ch.refpb_mask = 0;
                self.account_ref(c, t, 8);
            }
            let dec = self.raa_dec(c, is_rfm);
            for bk in self.ch[c].banks.iter_mut() {
                bk.raa = bk.raa.saturating_sub(dec);
            }
        } else {
            let bk = self.ch[c].banks[b];
            if bk.row.is_some() || (bk.ap_busy && t < bk.ap_ready) {
                self.v(c, Rule::state, t, Some("REF"), Some(b as u32), "REFpb to a bank that is not idle".into());
            }
            let (rule_pb, name_pb, trfcpb) = self.cycle_pb(c, bk.ref_rfm);
            self.need(c, rule_pb, name_pb, bk.ref_t, trfcpb, t, kn, Some(b as u32), "REFpb after REFpb / RFMpb of the same bank");
            if self.ch[c].last_refpb_bank != b as i32 {
                self.need(c, Rule::tpbR2pbR, "tpbR2pbR", rpb, tpb, t, kn, Some(b as u32), "REFpb after REFpb of another bank");
            }
            let trp = self.min_ps(c, "tRPpb");
            self.need(c, Rule::tRPpb, "tRPpb", bk.t_pre, trp, t, kn, Some(b as u32), "REFpb after PRECHARGE");
            let last_act = self.ch[c].act_log.back().copied().unwrap_or(NEVER);
            let rrd = self.min_ps(c, "tRRD");
            self.need(c, Rule::tRRD, "tRRD", last_act, rrd, t, kn, Some(b as u32), "REFpb after ACT");
            if self.ch[c].act_log.len() >= 4 {
                let oldest = self.ch[c].act_log[self.ch[c].act_log.len() - 4];
                let lim = self.min_ps(c, "tFAW");
                self.need(c, Rule::tFAW, "tFAW", oldest, lim, t, kn, Some(b as u32), "fifth ACT/REFpb inside tFAW");
            }
            if !is_rfm && self.ch[c].refpb_mask & (1 << b) != 0 {
                self.v(c, Rule::refpb_order, t, Some("REF"), Some(b as u32), "REFpb to a bank already refreshed in this round of eight".into());
            }
            let ch = &mut self.ch[c];
            if !is_rfm {
                ch.refpb_mask |= 1 << b;
                if ch.refpb_mask == 0xFF {
                    ch.refpb_mask = 0;
                }
            }
            ch.banks[b].ref_t = t;
            ch.banks[b].ref_rfm = is_rfm;
            ch.last_refpb = t;
            ch.last_refpb_rfm = is_rfm;
            ch.last_refpb_bank = b as i32;
            ch.act_log.push_back(t);
            while ch.act_log.len() > 4 {
                ch.act_log.pop_front();
            }
            if !is_rfm {
                self.account_ref(c, t, 1);
            }
            let dec = self.raa_dec(c, is_rfm);
            let bk = &mut self.ch[c].banks[b];
            bk.raa = bk.raa.saturating_sub(dec);
        }
        if !is_rfm {
            self.ch[c].sr_ref_needed = false;
        }
    }

    // ---------------------------------------------------------------- SR
    fn do_sre(&mut self, c: usize, t: i64) {
        if !self.all_idle(c, t) {
            self.v(c, Rule::state, t, Some("SRE"), None, "SRE with a bank not idle".into());
        }
        if self.ch[c].rd_q.iter().any(|b| b.start + b.beats.len() as u64 + 4 > self.ch[c].half) || !self.ch[c].wr_q.is_empty() {
            self.v(c, Rule::state, t, Some("SRE"), None, "SRE while a data burst is in progress (§4.20.1)".into());
        }
        if self.ch[c].sr_ref_needed {
            self.v(c, Rule::srx_ref, t, Some("SRE"), None, "SRE before the REFRESH required after the previous self refresh exit".into());
        }
        let ch = &mut self.ch[c];
        ch.sr = true;
        ch.sre_t = t;
    }

    fn do_srx(&mut self, c: usize, t: i64) {
        if !self.ch[c].sr {
            self.v(c, Rule::state, t, Some("SRX"), None, "SRX outside self refresh".into());
            return;
        }
        let sre = self.ch[c].sre_t;
        let tsr = self.min_ps(c, "tSR");
        self.need(c, Rule::tSR, "tSR", sre, tsr, t, Some(K::Srx), None, "self refresh duration");
        let abort = self.ch[c].mr.shared[4] & 8 != 0 && self.cfg.density_gb >= 6;
        let (rule, name, lim) = if abort {
            (Rule::tXSR_abort, "tXSR_abort", self.min_ps(c, "tRFCpb") + self.min_ps(c, "tXSR_abort_add"))
        } else {
            (Rule::tXSR, "tXSR", (self.min_ps(c, "tRFCab") + self.min_ps(c, "tXSR_base")).max(2 * self.ch[c].tck))
        };
        let lim = self.lim(c, name, lim);
        self.gate(c, rule, t + lim, K::Des.bit() | K::Mrr.bit() | K::Mrw.bit() | K::Mpc.bit(), "command after self refresh exit");
        let ch = &mut self.ch[c];
        ch.sr = false;
        ch.srx_t = t;
        ch.sr_ref_needed = true;
        ch.ref_t0 = t;
        ch.ref_units = 0;
        ch.ref_log.clear();
        for b in ch.banks.iter_mut() {
            b.ref_t = NEVER;
        }
        ch.refpb_mask = 0;
        ch.last_refpb_bank = -1;
    }

    // ---------------------------------------------------------------- refresh accounting
    fn account_ref(&mut self, c: usize, t: i64, units: u32) {
        let tref = self.trefi_eff(c);
        let ch = &mut self.ch[c];
        ch.ref_units += units as i64;
        // pulling in more than 8 REFab does not reduce the requirement further (§4.19.2)
        let owed = if ch.ref_t0 > NEVER / 2 && tref > 0 { (t - ch.ref_t0) / tref } else { 0 };
        let cap = 8 * (owed + 8);
        if ch.ref_units > cap {
            ch.ref_units = cap;
        }
        ch.ref_log.push_back((t, units));
        let win = (2 * tref).max(16 * self.tm.min_ps("tRFCab", ch.tck));
        while let Some(&(t0, _)) = self.ch[c].ref_log.front() {
            if t - t0 > win {
                self.ch[c].ref_log.pop_front();
            } else {
                break;
            }
        }
        let sum: u32 = self.ch[c].ref_log.iter().map(|x| x.1).sum();
        let lim = self.lim(c, "tREFI(burst)", 128);
        if sum as i64 > lim {
            self.v(c, Rule::tREFI_burst, t, Some("REF"), None, format!("{sum} refresh units (8 = REFab) within max(2 x tREFI, 16 x tRFCab), limit {lim}"));
        }
    }

    /// Refresh postponement (per rising edge): at most 8 REFab postponed.
    pub(crate) fn refresh_tick(&mut self, c: usize, t: i64) {
        let tref = self.trefi_eff(c);
        let ch = &self.ch[c];
        if ch.ref_t0 <= NEVER / 2 || ch.sr || tref <= 0 || !ch.init_done {
            return;
        }
        let max_post = if self.cfg.opts.modified_refresh_only { match ch.temp_code { 0b001 => 2, 0b010 => 4, _ => 8 } } else { 8 };
        let owed = (t - ch.ref_t0) / tref;
        let post_units = 8 * owed - ch.ref_units;
        let lim = self.lim(c, "tREFI(postpone)", 8 * max_post);
        if post_units > lim && !ch.pd_ref_reported {
            self.ch[c].pd_ref_reported = true;
            self.v(c, Rule::tREFI_postpone, t, None, None, format!("{} refresh units postponed, at most {lim} (= {max_post} REFab, 9 x tREFI between two REFab)", post_units));
        } else if post_units <= lim && ch.pd_ref_reported {
            self.ch[c].pd_ref_reported = false;
        }
    }

    // ---------------------------------------------------------------- column commands
    #[allow(clippy::too_many_arguments)] // the decoded fields of one column command, all distinct
    fn do_col(&mut self, c: usize, t: i64, k: K, b: usize, col: u32, bl: u32, ap: bool) {
        let kn = Some(k);
        let bk = self.ch[c].banks[b];
        let tck = self.ch[c].tck;
        let kname = k.name();
        if bk.row.is_none() {
            self.v(c, Rule::state, t, Some(kname), Some(b as u32), format!("{kname} to a bank with no open row"));
        }
        let trcd = self.min_ps(c, "tRCD") + self.derate(c, "tRCD_derate");
        self.need(c, Rule::tRCD, "tRCD", bk.t_act, trcd, t, kn, Some(b as u32), "column command after ACT");
        let lat = self.lat(c);
        if !lat.in_band {
            let tk = self.ch[c].tck;
            self.v(c, Rule::mr_freq, t, Some(kname), None, format!("RL/WL/nWR codes of MR1/MR2 are not those of the {tk} ps clock band (Tables 100/101 note 1)"));
        }
        let is_wr = matches!(k, K::Wr | K::Mwr);
        self.ch[c].fifo_dirty = true;
        if k == K::Mwr && self.ch[c].mr.dm_disabled() {
            self.v(c, Rule::mr_dm, t, Some("MWR"), Some(b as u32), "MWR with MR13 OP5 = 1 (data mask disabled)".into());
        }
        // column-to-column spacing
        let ccd_ready = self.ch[c].ccd_ready;
        if t < self.lim(c, "tCCD", ccd_ready) {
            self.v(c, Rule::tCCD, t, Some(kname), Some(b as u32), format!("{kname} {} ps before tCCD after the previous column command (BL/2 clocks)", ccd_ready - t));
        }
        if is_wr {
            let wr_ready = self.ch[c].wr_ready;
            if t < self.lim(c, "tRTW", wr_ready) {
                self.v(c, Rule::tRTW, t, Some(kname), Some(b as u32), format!("{kname} {} ps before the READ-to-WRITE turnaround", wr_ready - t));
            }
            if k == K::Mwr {
                let mw = bk.mwr_ready;
                if t < self.lim(c, "tCCDMW", mw) {
                    self.v(c, Rule::tCCDMW, t, Some("MWR"), Some(b as u32), format!("MWR {} ps before tCCDMW after a write to the same bank", mw - t));
                }
            }
        } else {
            let rd_ready = self.ch[c].rd_ready;
            if t < self.lim(c, "tWTR", rd_ready) {
                self.v(c, Rule::tWTR, t, Some(kname), Some(b as u32), format!("RD {} ps before WL + 1 + BL/2 + tWTR after a write", rd_ready - t));
            }
            self.mpc_turnaround(c, t, "RD", b);
        }
        let _ = col;
        // record and schedule
        let half = self.ch[c].half;
        let ccd = (self.min_ps(c, "tCCD") as f64 * 0.0) as i64 + (bl as i64 / 2).max(self.tm.min_ps("tCCD", tck) / tck.max(1)) * tck;
        self.ch[c].ccd_ready = t + ccd;
        let tdqsck_clk = (self.max_ps(c, "tDQSCK") + tck - 1) / tck;
        if is_wr {
            let wl = lat.wl as i64;
            let twr = self.min_ps(c, "tWR");
            let twtr = self.min_ps(c, "tWTR");
            let data_end = t + (wl + 1 + bl as i64 / 2) * tck;
            let pre_ok = data_end + twr;
            let bank = &mut self.ch[c].banks[b];
            bank.wr = Some(Ev { t });
            bank.rd = None;
            bank.pre_ok_wr = pre_ok;
            if bank.row.is_some() {
                // MWR / WR: tCCDMW to the next MWR of this bank
            }
            bank.mwr_ready = t + 32 * tck;
            self.ch[c].rd_ready = data_end + twtr;
            self.ch[c].wr_ready = NEVER;
            self.ch[c].last_wr_cmd = t;
            self.ch[c].last_wr_bl = bl;
            self.ch[c].last_wr_wl = wl;
            self.sched_write(c, t, b, col, bl, k == K::Mwr, false);
            self.odt_schedule(c, t, bl);
            if ap {
                let tras_end = bk.t_act + self.min_ps(c, "tRAS");
                let pre_start = (data_end + lat.nwr as i64 * tck).max(tras_end);
                self.set_ap(c, b, pre_start);
            }
        } else {
            let rl = lat.rl as i64;
            // READ to WRITE: RL + RU(tDQSCK(max)/tCK) + BL/2 + RD(tRPST) - WL + tWPRE (Table 105); with DQ ODT on, Table 106
            let rd_post = if self.ch[c].mr.rpst_ext() { 1 } else { 0 };
            let mut r2w = rl + tdqsck_clk + bl as i64 / 2 + rd_post - lat.wl as i64 + 2;
            if self.ch[c].mr.dq_odt() != 0 {
                let odtl = self.odtl_on(c, lat.wl).unwrap_or(0);
                let ton = (self.tm.min_ps("tODTon", tck, ) + tck - 1) / tck;
                r2w = rl + tdqsck_clk + bl as i64 / 2 + rd_post - odtl - ton + 1;
            }
            let trtp = self.min_ps(c, "tRTP") + if bl == 32 { 8 * tck } else { 0 };
            let bank = &mut self.ch[c].banks[b];
            bank.rd = Some(Ev { t });
            bank.pre_ok_rd = t + trtp;
            self.ch[c].wr_ready = t + r2w * tck;
            self.ch[c].last_rd_cmd = t;
            self.ch[c].last_rd_bl = bl;
            self.sched_read(c, half, b, col, bl);
            if ap {
                let tras_end = bk.t_act + self.min_ps(c, "tRAS");
                let pre_start = (t + lat.nrtp as i64 * tck + if bl == 32 { 8 * tck } else { 0 }).max(tras_end);
                self.set_ap(c, b, pre_start);
            }
        }
        let _ = ap;
    }

    fn set_ap(&mut self, c: usize, b: usize, pre_start: i64) {
        let trp = self.min_ps(c, "tRPpb");
        let bank = &mut self.ch[c].banks[b];
        bank.row = None;
        bank.ap_busy = true;
        bank.ap_ready = pre_start + trp;
        bank.t_pre = pre_start;
        bank.pre_all = false;
    }

    // ---------------------------------------------------------------- mode registers
    fn do_mrw(&mut self, c: usize, t: i64, ma: usize, op: u8) {
        let (tmrd, tmrw) = (self.min_ps(c, "tMRD"), self.min_ps(c, "tMRW"));
        let (tmrd, tmrw) = (self.lim(c, "tMRD", tmrd), self.lim(c, "tMRW", tmrw));
        self.gate(c, Rule::tMRD, t + tmrd, K::Des.bit() | K::Mrw.bit(), "command after MRW");
        self.gate(c, Rule::tMRW, t + tmrw, ONLY_DES, "MRW after MRW");
        if !mr::assigned(ma) {
            self.v(c, Rule::mr_reserved, t, Some("MRW"), None, format!("MRW to unassigned register MR{ma}"));
            return;
        }
        if self.ch[c].sr && (ma == 16 || ma == 17 || (ma == 4 && op & 8 != 0)) {
            self.v(c, Rule::state, t, Some("MRW"), None, "PASR bank/segment and self refresh abort settings are not writable during self refresh (§4.20.1)".into());
        }
        self.apply_mrw(c, t, ma, op);
    }

    fn reserved(&self, ma: usize, op: u8) -> Option<String> {
        match ma {
            1 if op & 3 == 3 => Some("MR1 OP[1:0] = 11 is reserved".into()),
            3 if matches!((op >> 3) & 7, 0 | 7) => Some(format!("MR3 PDDS code {:03b} is reserved/RFU", (op >> 3) & 7)),
            9 if op != 0 => Some("only 00H may be written to MR9".into()),
            11 if op & 7 == 7 || (op >> 4) & 7 == 7 => Some("MR11 ODT code 111 is RFU".into()),
            12 | 14 if mr::vref_permille(op).is_none() => Some(format!("MR{ma} VREF code {:06b} is reserved (above 110010)", op & 0x3F)),
            14 if op & 0x80 != 0 => Some("MR14 OP7 is RFU".into()),
            _ => None,
        }
    }

    fn apply_mrw(&mut self, c: usize, t: i64, ma: usize, op: u8) {
        if let Some(m) = self.reserved(ma, op) {
            self.v(c, Rule::mr_reserved, t, Some("MRW"), None, m);
            return;
        }
        match ma {
            13 => return self.mrw13(c, t, op),
            2 => {
                let was = self.ch[c].mr.write_leveling();
                self.ch[c].mr.write(2, op);
                let now = self.ch[c].mr.write_leveling();
                if now && !was {
                    self.wl_enter(c, t);
                } else if !now && was {
                    self.wl_exit(c, t);
                }
                return;
            }
            3 => {
                let mut o = op;
                if self.ch[c].ppr_protect {
                    o |= 4;
                }
                if o & 4 != 0 {
                    self.ch[c].ppr_protect = true;
                }
                self.ch[c].mr.write(3, o);
                // the PU-CAL point is a die-level setting shared by the channels (Table 23 note 4)
                return;
            }
            4 => {
                let keep = self.ch[c].mr.shared[4];
                self.ch[c].mr.shared[4] = (keep & 0x87) | (op & 0x78);
                return;
            }
            10 => {
                if op & 1 != 0 {
                    let lim = self.lim(c, "tZQRESET", self.min_ps(c, "tZQRESET"));
                    self.gate(c, Rule::tZQRESET, t + lim, ONLY_DES, "command after ZQ reset");
                    self.ch[c].zq_start = NEVER;
                    self.ch[c].zq_latched = false;
                }
                return;
            }
            23 => {
                self.ch[c].mr.write(23, op);
                return;
            }
            12 | 14 => {
                if ma == 12 && op & 0x80 != 0 && !self.cfg.byte_mode {
                    self.v(c, Rule::mr_reserved, t, Some("MRW"), None, "MR12 OP7 = 1 (CBT mode 2) is only allowed for a byte mode (x8) die".into());
                }
                self.ch[c].mr.write(ma, op);
                if ma == 12 && self.ch[c].mr.shared[13] & 1 != 0 && self.ch[c].cbt_active {
                    self.v(c, Rule::cbt_mode, t, Some("MRW"), None, "MR12 written while in command bus training".into());
                }
                return;
            }
            _ => {}
        }
        if mr::writable(ma) {
            self.ch[c].mr.write(ma, op);
        }
    }

    fn mrw13(&mut self, c: usize, t: i64, op: u8) {
        let old = self.ch[c].mr.shared[13];
        let old_op = self.ch[c].mr.fsp_op();
        self.ch[c].mr.shared[13] = op;
        let new_op = self.ch[c].mr.fsp_op();
        if old & 1 != op & 1 && op & 1 == 0 && self.ch[c].cbt_active {
            self.v(c, Rule::cbt_mode, t, Some("MRW"), None, "CBT cleared while CKE is LOW".into());
        }
        if old & 1 == 1 && op & 1 == 0 {
            // CBT exit MRW: the next command waits tXCBT (classified like the FSP switch of Table 142)
            let which = self.ch[c].cbt_class;
            let nm = ["tXCBT_Short", "tXCBT_Middle", "tXCBT_Long"][which];
            let tm = self.lim(c, nm, self.min_ps(c, nm));
            self.gate(c, Rule::tXCBT, t + tm, ONLY_DES, "command after leaving command bus training");
        }
        if old & 2 != op & 2 {
            if op & 2 != 0 {
                self.ch[c].rpt_t = t;
            } else {
                self.ch[c].rpt_t = NEVER;
            }
        }
        if old & 8 != op & 8 {
            let nm = if op & 8 != 0 { "tVRCG_ENABLE" } else { "tVRCG_DISABLE" };
            let lim = self.lim(c, nm, self.max_ps(c, nm));
            self.gate(c, Rule::tVRCG, t + lim, K::Des.bit(), "VREF high current mode transition");
        }
        if old_op != new_op {
            self.ch[c].fsp_mrw_t = t;
            self.ch[c].fsp_clk_chk = true;
            let which = self.vref_class(c, old_op, new_op);
            let nm = ["tFC_Short", "tFC_Middle", "tFC_Long"][which];
            let lim = self.lim(c, nm, self.min_ps(c, nm));
            self.gate(c, Rule::tFC, t + lim, ONLY_DES, "command after a frequency set point switch");
        }
    }

    /// Table 142 (p.209): 0 = tFC_Short (VREF(CA) unchanged or a single step), 1 = tFC_Middle (two or more steps), 2 = tFC_Long (range change).
    pub(crate) fn vref_class(&self, c: usize, a: usize, b: usize) -> usize {
        let (x, y) = (self.ch[c].mr.of(12, a), self.ch[c].mr.of(12, b));
        if (x ^ y) & 0x40 != 0 {
            return 2;
        }
        let d = ((x & 0x3F) as i32 - (y & 0x3F) as i32).abs();
        if d <= 1 { 0 } else { 1 }
    }

    fn do_mrr(&mut self, c: usize, t: i64, ma: usize) {
        if !mr::assigned(ma) {
            self.v(c, Rule::mr_reserved, t, Some("MRR"), None, format!("MRR of unassigned register MR{ma}"));
        }
        let tmrr = self.min_ps(c, "tMRR");
        let (lr, lm) = (self.ch[c].last_rd_cmd, self.ch[c].last_mrr);
        self.need(c, Rule::tMRR, "tMRR", lm, tmrr, t, Some(K::Mrr), None, "MRR after MRR");
        self.need(c, Rule::tMRR, "tMRR", lr, tmrr, t, Some(K::Mrr), None, "MRR after RD");
        let rd_ready = self.ch[c].rd_ready;
        if t < self.lim(c, "tWTR", rd_ready) {
            self.v(c, Rule::tWTR, t, Some("MRR"), None, format!("MRR {} ps before WL + 1 + BL/2 + tWTR after a write", rd_ready - t));
        }
        self.ch[c].fifo_dirty = true;
        let lat = self.lat(c);
        let half = self.ch[c].half;
        let tck = self.ch[c].tck;
        let v = self.read_mr(c, t, ma);
        let tdqsck_clk = (self.max_ps(c, "tDQSCK") + tck - 1) / tck;
        let rd_post = if self.ch[c].mr.rpst_ext() { 1 } else { 0 };
        self.ch[c].wr_ready = t + (lat.rl as i64 + tdqsck_clk + 8 + rd_post - lat.wl as i64 + 2) * tck;
        self.ch[c].ccd_ready = t + 8 * tck;
        self.ch[c].last_mrr = t;
        self.sched_mrr(c, half, lat.rl, v);
    }

    fn read_mr(&mut self, c: usize, t: i64, ma: usize) -> Option<u8> {
        let ch = &mut self.ch[c];
        Some(match ma {
            4 => {
                let v = ch.temp_code | (ch.mr.shared[4] & 0x78) | if ch.tuf { 0x80 } else { 0 };
                ch.tuf = false;
                v
            }
            18 | 19 => {
                let (running, stop_t) = (ch.osc_start.is_some(), ch.osc_stop_t);
                let lim = self.tm.min_ps("tOSCO", self.ch[c].tck);
                let lim = self.lim(c, "tOSCO", lim);
                if running || t - stop_t < lim {
                    let what = if running { "the oscillator is still running" } else { "tOSCO after the stop has not elapsed" };
                    self.v(c, Rule::tOSCO, t, Some("MRR"), None, format!("MR{ma} read while {what}"));
                    return None;
                }
                let n = self.ch[c].osc_count.unwrap_or(0);
                if ma == 18 { n as u8 } else { (n >> 8) as u8 }
            }
            0 | 5 | 6 | 7 | 8 | 24 | 25 | 26 | 36 => ch.mr.shared[ma],
            _ if mr::assigned(ma) => ch.mr.read_stored(ma),
            _ => return None,
        })
    }

    // ---------------------------------------------------------------- MPC
    fn do_mpc(&mut self, c: usize, t: i64, op: u8) {
        let tck = self.ch[c].tck;
        let lat = self.lat(c);
        let half = self.ch[c].half;
        match op {
            o if o >> 6 == 0 => {}
            MPC_RD_FIFO | MPC_RD_CAL => {
                let (pd, lim) = (self.ch[c].pd_exit_t, self.min_ps(c, "tXP") + self.min_ps(c, "tRCD") + self.tm.min_ps("tMRRI_add", tck));
                self.need(c, Rule::tMRRI, "tMRRI", pd, lim, t, Some(K::Mpc), None, "MPC read training after power-down exit (tXP + tRCD + 3 nCK)");
                let k = if op == MPC_RD_FIFO { "RD FIFO" } else { "RD DQ calibration" };
                self.mpc_turnaround(c, t, k, 0);
                let ccd_ready = self.ch[c].ccd_ready;
                if t < self.lim(c, "tCCD", ccd_ready) {
                    self.v(c, Rule::tCCD, t, Some("MPC"), None, format!("{k} {} ps before tCCD", ccd_ready - t));
                }
                if op == MPC_RD_FIFO && self.ch[c].fifo_dirty && self.ch[c].last_wrfifo > NEVER / 2 {
                    self.v(c, Rule::fifo_usage, t, Some("MPC"), None, "RD FIFO after a READ/WRITE/MRR since the MPC WR FIFO (Table 157: not allowed)".into());
                }
                if op == MPC_RD_CAL && self.ch[c].fifo_pending {
                    self.v(c, Rule::fifo_usage, t, Some("MPC"), None, "RD DQ calibration between MPC WR FIFO and MPC RD FIFO (Table 157: not allowed)".into());
                }
                if op == MPC_RD_FIFO {
                    self.ch[c].fifo_pending = false;
                }
                let rd_ready = self.ch[c].rd_ready;
                let lim = self.lim(c, "tWRWTR", rd_ready);
                if t < lim {
                    self.v(c, Rule::tWRWTR, t, Some("MPC"), None, format!("{k} {} ps before WL + tDQSS(max) + BL/2 + tWTR after a write", lim - t));
                }
                self.ch[c].last_mpc_rd = t;
                self.ch[c].ccd_ready = t + 8 * tck;
                let rd_post = if self.ch[c].mr.rpst_ext() { 1 } else { 0 };
                let tdqsck_clk = (self.max_ps(c, "tDQSCK") + tck - 1) / tck;
                self.ch[c].wr_ready = t + (lat.rl as i64 + tdqsck_clk + 8 + rd_post - lat.wl as i64 + 2) * tck;
                if op == MPC_RD_FIFO {
                    self.sched_rd_fifo(c, half, lat.rl);
                } else {
                    self.sched_rd_cal(c, half, lat.rl);
                }
            }
            MPC_WR_FIFO => {
                let (pd, lim) = (self.ch[c].pd_exit_t, self.min_ps(c, "tXP") + self.min_ps(c, "tRCD") + self.tm.min_ps("tMPCWR_add", tck));
                self.need(c, Rule::tMPCWR, "tMPCWR", pd, lim, t, Some(K::Mpc), None, "MPC WR FIFO after power-down exit (tXP + tRCD + 3 nCK)");
                let wr_ready = self.ch[c].wr_ready;
                if t < self.lim(c, "tRTW", wr_ready) {
                    self.v(c, Rule::tRTW, t, Some("MPC"), None, format!("WR FIFO {} ps before the READ-to-WRITE turnaround", wr_ready - t));
                }
                let ccd_ready = self.ch[c].ccd_ready;
                if t < self.lim(c, "tCCD", ccd_ready) {
                    self.v(c, Rule::tCCD, t, Some("MPC"), None, format!("WR FIFO {} ps before tCCD", ccd_ready - t));
                }
                // after a normal write: tWRWTR (Table 157 note 1)
                let (lw, wl, bl) = (self.ch[c].last_wr_cmd, self.ch[c].last_wr_wl, self.ch[c].last_wr_bl);
                if lw > NEVER / 2 {
                    let tdqss_max = (self.tm.max_ps("tDQSS", tck) + tck - 1) / tck;
                    let add = self.tm.min_ps("tWRWTR_add", tck).max(8 * tck);
                    let lim = (wl + bl as i64 / 2 + tdqss_max) * tck + add;
                    self.need(c, Rule::tWRWTR, "tWRWTR", lw, lim, t, Some(K::Mpc), None, "MPC WR FIFO after a WRITE");
                }
                self.ch[c].ccd_ready = t + 8 * tck;
                self.ch[c].last_wrfifo = t;
                {
                    let tdqss = (self.tm.max_ps("tDQSS", tck) + tck - 1) / tck;
                    let twtr = self.min_ps(c, "tWTR");
                    self.ch[c].rd_ready = t + (lat.wl as i64 + tdqss + 8) * tck + twtr;
                }
                self.ch[c].fifo_dirty = false;
                self.ch[c].fifo_pending = true;
                self.ch[c].last_wr_cmd = NEVER; // the FIFO write is not an array write
                self.sched_write(c, t, 0, 0, 16, false, true);
            }
            MPC_DQS_START => {
                self.ch[c].osc_start = Some(t);
                self.ch[c].osc_count = None;
                let run = self.ch[c].mr.shared[23];
                if run != 0 {
                    self.ch[c].osc_run_clk = Some(match run >> 6 {
                        0 => (run as i64 & 0x3F) * 16,
                        1 => 2048,
                        2 => 4096,
                        _ => 8192,
                    });
                } else {
                    self.ch[c].osc_run_clk = None;
                }
            }
            MPC_DQS_STOP => {
                if self.ch[c].mr.shared[23] != 0 {
                    self.v(c, Rule::dqsosc_usage, t, Some("MPC"), None, "Stop DQS Osc with a non-zero MR23 run time".into());
                } else if self.ch[c].osc_start.is_none() {
                    self.v(c, Rule::dqsosc_usage, t, Some("MPC"), None, "Stop DQS Osc without a started oscillator".into());
                } else {
                    self.osc_finish(c, t);
                }
            }
            MPC_ZQ_START => self.zq_start_cmd(c, t),
            MPC_ZQ_LATCH => self.zq_latch_cmd(c, t),
            _ => {}
        }
        let _ = (lat, half);
    }

    /// Table 157: spacing between array reads/writes and the MPC training commands.
    fn mpc_turnaround(&mut self, c: usize, t: i64, what: &str, _b: usize) {
        // READ / MRR after MPC RD FIFO / RD DQ calibration: tRTRRD
        let tck = self.ch[c].tck;
        let lat = self.lat(c);
        let tdqsck_clk = (self.max_ps(c, "tDQSCK") + tck - 1) / tck;
        let rd_post = if self.ch[c].mr.rpst_ext() { 1 } else { 0 };
        let add = self.tm.min_ps("tRTRRD_add", tck).max(8 * tck);
        let lim = (lat.rl as i64 + tdqsck_clk + 8 + rd_post) * tck + add;
        let (mr, rd) = (self.ch[c].last_mpc_rd, self.ch[c].last_rd_cmd);
        if what == "RD" {
            self.need(c, Rule::tRTRRD, "tRTRRD", mr, lim, t, Some(K::Rd), None, "READ after MPC RD FIFO / RD DQ calibration");
        } else {
            self.need(c, Rule::tRTRRD, "tRTRRD", rd, lim, t, Some(K::Mpc), None, "MPC read training after a READ");
        }
    }
}

