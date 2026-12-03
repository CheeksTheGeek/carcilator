// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 8b/10b FEC rule checker (rules `DP-F1` .. `DP-F11`): it watches the 10-bit code groups of every lane, one group per lane per symbol clock cycle (after the inter-lane skew
//! was removed: the FEC encoder sits before the skew insertion, Figure 3-17), finds the FEC_DECODE_EN sequence, verifies every interleaved FEC block (parity, CD_ADJ, FEC_PM) and
//! the FEC_DECODE_DIS sequence, and keeps the AUX-level state the FEC rules need (FEC_READY, training state, FEC_STATUS, FEC_CAPABILITY_0, FEC_ERROR_COUNT reads).

use crate::c8b10b::{self, Dec, Rd};
use crate::fec::{self, K23_7, K28_1, K30_7};
use crate::mutation::{lim, limu};
use crate::rules::Rule;

const MS: u64 = 1_000_000_000;

enum St {
    Off,
    /// A K28.1 was seen (in the Off state, or in the parity position of block `b` of the On state): the second symbol decides what it starts.
    Cand { from_on: bool, b: usize },
    /// Inside a FEC_DECODE_EN (`en`) / FEC_DECODE_DIS sequence: the next symbol index.
    Seq { en: bool, idx: usize },
    /// FEC enabled: block `b`, position `pos` of the block (LL codes, then parity, then CD_ADJ).
    On { b: usize, pos: usize },
    /// The FEC_PM position.
    Pm,
}

pub struct FecChk {
    pub viol: Vec<(Rule, String)>,
    pub t: u64,
    lanes: usize,
    rd: [Rd; 4],
    rd_ll: [Rd; 4],
    st: St,
    ll: [Vec<u16>; 4],
    par: [Vec<u16>; 4],
    /// Link layer symbols (cycles) since training completed / FEC_DECODE_DIS while FEC is off.
    ll_since: u64,
    ready: bool,
    ready_at_lt: bool,
    in_training: bool,
    pub en_t: Option<u64>,
    /// Blocks checked, enable / disable sequences seen (statistics for the E2E summary).
    pub blocks: u64,
    pub enables: u64,
    pub disables: u64,
    /// The link layer symbols (data byte, K flag) of every cycle that carried link layer codes, in order: the FEC control codes (sequences, parity, FEC_PM) are not in it. The
    /// receiver of the E2E feeds the symbol stream to the main-link checker from here (an invalid code group is K28.4: 6.3.1.4).
    pub ll_out: std::collections::VecDeque<Vec<(u8, bool)>>,
    /// Link Layer cycles passed on so far (collected or not).
    pub ll_n: u64,
    /// Fill `ll_out` (off by default: the unit tests push millions of cycles and never read it).
    pub collect_ll: bool,
    /// A cycle of K28.1 on every lane that may start an EN / DIS sequence, held back until the next cycle tells (K28.1 alone is the CP symbol of Table 3-9).
    pend: Option<Vec<(u8, bool)>>,
    /// The five error counters per lane of the decoders after every block (DP2 3.5.3.3, `fec::decode_block`).
    pub counters: [fec::Counters; 4],
}

impl FecChk {
    pub fn new(lanes: usize) -> FecChk {
        FecChk {
            viol: vec![],
            t: 0,
            lanes,
            rd: [Rd::Minus; 4],
            rd_ll: [Rd::Minus; 4],
            st: St::Off,
            ll: Default::default(),
            par: Default::default(),
            ll_since: u64::MAX / 2,
            ready: false,
            ready_at_lt: true,
            in_training: false,
            en_t: None,
            blocks: 0,
            enables: 0,
            disables: 0,
            ll_n: 0,
            ll_out: Default::default(),
            collect_ll: false,
            pend: None,
            counters: Default::default(),
        }
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        self.viol.push((r, m.into()));
    }

    fn emit(&mut self, c: Vec<(u8, bool)>) {
        self.ll_n += 1;
        if self.collect_ll {
            self.ll_out.push_back(c);
        }
    }

    /// FEC_READY (00120h bit 0) as last written.
    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn enabled(&self) -> bool {
        matches!(self.st, St::On { .. } | St::Pm)
    }

    /// Link training starts (a training pattern is selected): FEC_READY is sampled, FEC decoding is off until the next FEC_DECODE_EN.
    pub fn train_start(&mut self) {
        self.in_training = true;
        self.ready_at_lt = self.ready;
        self.st = St::Off;
        self.en_t = None;
    }

    /// Link training completed: the 1000 LL code guard before FEC_DECODE_EN starts.
    pub fn train_end(&mut self) {
        self.in_training = false;
        self.ll_since = 0;
    }

    /// An AUX write to the DPCD (a write that was acknowledged).
    pub fn aux_write(&mut self, addr: u32, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            if addr + i as u32 == 0x120 {
                self.ready = b & 1 != 0;
            }
        }
    }

    /// An AUX read that was acknowledged, request time `t_req` (ps).
    pub fn aux_read(&mut self, addr: u32, data: &[u8], t_req: u64) {
        for (i, &b) in data.iter().enumerate() {
            let a = addr + i as u32;
            if a == 0x90 && b & 1 != 0 && b & 0xbe != 0xbe {
                self.v(Rule::FecCapability, format!("FEC_CAPABILITY_0 = {b:02x}"));
            }
            if a == 0x280
                && let Some(t) = self.en_t
                && t_req > t + limu("F_run", 5 * MS)
                && b & 4 == 0
            {
                self.v(Rule::FecRunning, format!("FEC_STATUS = {b:02x} {} us after FEC_DECODE_EN", (t_req - t) / 1_000_000));
            }
        }
        if addr == 0x282 || addr == 0x281 && data.len() < 2 {
            self.v(Rule::FecCountRead, format!("FEC_ERROR_COUNT read of {} byte(s) at {addr:05x}", data.len()));
        }
    }

    fn sym(&mut self, l: usize, g: u16) -> Option<(u8, bool)> {
        let (d, nrd) = c8b10b::decode(g, self.rd[l]);
        self.rd[l] = nrd;
        match d {
            Dec::Ok { d, k } | Dec::Disp { d, k } => Some((d, k)),
            Dec::Invalid => None,
        }
    }

    /// One symbol clock cycle: the code group of every lane.
    pub fn push(&mut self, t: u64, c: &[u16]) {
        self.t = t;
        let n = self.lanes.min(c.len());
        if n != self.lanes {
            // fewer lane groups than lanes: nothing to judge
            return;
        }
        let syms: Vec<Option<(u8, bool)>> = (0..n).map(|l| self.sym(l, c[l])).collect();
        let cyc: Vec<(u8, bool)> = syms.iter().map(|x| x.unwrap_or((0x9c, true))).collect();
        let all_k = |s: u8| syms.iter().all(|x| *x == Some((s, true)));
        let any_k281 = syms.contains(&Some((K28_1, true)));
        let ll_n = lim("F_ll", fec::ll_per_block(n) as i64) as usize;
        let par_n = fec::par_per_block(n);
        let per = lim("F_blocks", fec::blocks_per_pm(n) as i64) as usize;
        match self.st {
            St::Off => {
                if all_k(K28_1) {
                    self.pend = Some(cyc);
                    self.st = St::Cand { from_on: false, b: 0 };
                    return;
                }
                self.emit(cyc);
                self.ll_since = self.ll_since.saturating_add(1);
            }
            St::Cand { from_on, b } => {
                if all_k(K23_7) {
                    self.pend = None;
                    if !from_on {
                        self.v(Rule::FecDisableSeq, "FEC_DECODE_DIS while FEC encoding is not enabled");
                    }
                    self.st = St::Seq { en: false, idx: 2 };
                } else if all_k(K30_7) && !from_on {
                    self.pend = None;
                    self.begin_en();
                    self.st = St::Seq { en: true, idx: 2 };
                } else if from_on {
                    self.v(Rule::FecDisableSeq, format!("K28.1 in the place of the parity codes of block {b} is not FEC_DECODE_DIS: {syms:?}"));
                    self.st = St::Off;
                    self.ll_since = 0;
                } else {
                    // K28.1 followed by anything else: the non-FEC control symbol CP (Table 3-9), not a sequence
                    if let Some(p) = self.pend.take() {
                        self.emit(p);
                    }
                    self.emit(cyc);
                    self.st = St::Off;
                    self.ll_since = self.ll_since.saturating_add(2);
                }
            }
            St::Seq { en, idx } => {
                let seq = fec::sequence(en, n);
                if !all_k(seq[idx]) {
                    // reported once; the checker goes on as if the sequence had been right (defined here), so the stream behind it is still read as the FEC blocks the
                    // transmitter meant and one defect is one report
                    let rule = if en { Rule::FecEnableSeq } else { Rule::FecDisableSeq };
                    self.v(rule, format!("symbol {idx} of the {} sequence is {:?}", if en { "FEC_DECODE_EN" } else { "FEC_DECODE_DIS" }, syms));
                }
                if idx + 1 == seq.len() {
                    if en {
                        self.enables += 1;
                        self.en_t = Some(t);
                        self.st = St::On { b: 0, pos: 0 };
                        self.ll = Default::default();
                    } else {
                        self.disables += 1;
                        self.en_t = None;
                        self.st = St::Off;
                        self.ll_since = 0;
                    }
                } else {
                    self.st = St::Seq { en, idx: idx + 1 };
                }
            }
            St::On { b, pos } => {
                if pos < ll_n {
                    if any_k281 {
                        self.v(Rule::FecPm, format!("K28.1 in an LL code position (block {b}, code {pos})"));
                    }
                    for (l, &g) in c.iter().enumerate().take(n) {
                        self.ll[l].push(g);
                    }
                    self.emit(cyc);
                    if pos + 1 == ll_n {
                        self.rd_ll[..n].copy_from_slice(&self.rd[..n]);
                    }
                    self.st = St::On { b, pos: pos + 1 };
                } else if pos == ll_n && all_k(K28_1) {
                    // FEC_DECODE_DIS in place of the parity and the FEC_PM: legal only after the last block of a PM interval
                    if b + 1 != per {
                        self.v(Rule::FecDisableSeq, format!("FEC_DECODE_DIS after block {b} of {per}"));
                    }
                    self.st = St::Cand { from_on: true, b };
                } else if pos < ll_n + par_n {
                    for (l, &g) in c.iter().enumerate().take(n) {
                        self.par[l].push(g);
                    }
                    if pos + 1 == ll_n + par_n {
                        self.check_block();
                        let nb = b + 1;
                        self.st = if nb == per { St::Pm } else { St::On { b: nb, pos: 0 } };
                        for l in 0..n {
                            self.ll[l].clear();
                            self.par[l].clear();
                        }
                    } else {
                        self.st = St::On { b, pos: pos + 1 };
                    }
                }
            }
            St::Pm => {
                if !all_k(K28_1) {
                    self.v(Rule::FecPm, format!("no FEC_PM after {per} interleaved FEC blocks: {syms:?}"));
                }
                self.st = St::On { b: 0, pos: 0 };
            }
        }
    }

    fn begin_en(&mut self) {
        if self.in_training {
            self.v(Rule::FecDuringTraining, "FEC_DECODE_EN while a training pattern is selected");
        }
        if !self.ready_at_lt {
            self.v(Rule::FecReady, "FEC_DECODE_EN but FEC_READY was 0 when link training started");
        }
        if self.ll_since < limu("F_guard", 1000) {
            self.v(Rule::FecEnableGuard, format!("FEC_DECODE_EN {} LL codes after training completion / FEC_DECODE_DIS", self.ll_since));
        }
    }

    /// The block is complete: compare the parity codes and the CD_ADJ with the RS parity of the LL codes.
    fn check_block(&mut self) {
        let n = self.lanes;
        self.blocks += 1;
        let groups: Vec<(usize, usize)> = if n == 1 { vec![(0, 1)] } else if n == 2 { vec![(0, 2)] } else { vec![(0, 2), (2, 4)] };
        for (a, z) in groups {
            let refs: Vec<&[u16]> = (a..z).map(|l| &self.ll[l][..]).collect();
            let rds: Vec<Rd> = (a..z).map(|l| self.rd_ll[l]).collect();
            let exp = fec::encode_block_ex(&refs, &rds);
            let prefs: Vec<&[u16]> = (a..z).map(|l| &self.par[l][..]).collect();
            let dec = fec::decode_block(&refs, &prefs, &rds);
            for (i, cn) in dec.counters.iter().enumerate() {
                let t = &mut self.counters[a + i];
                fec::sat15(&mut t.uncorrected_block, u32::from(cn.uncorrected_block));
                fec::sat15(&mut t.corrected_block, u32::from(cn.corrected_block));
                fec::sat15(&mut t.corrected_bit, u32::from(cn.corrected_bit));
                fec::sat15(&mut t.parity_block, u32::from(cn.parity_block));
                fec::sat15(&mut t.parity_bit, u32::from(cn.parity_bit));
            }
            for (i, l) in (a..z).enumerate() {
                let (ref pc, extra, _) = exp[i];
                let got = &self.par[l];
                let np = pc.len();
                // parity codes: data codes with the expected value
                let mut r = rds[i];
                let mut bad_par = false;
                for (j, &g) in got[..np].iter().enumerate() {
                    let (d, nr) = c8b10b::decode(g, r);
                    if !matches!(d, Dec::Ok { k: false, .. } | Dec::Disp { k: false, .. }) || g != pc[j] {
                        bad_par = true;
                    }
                    r = nr;
                }
                // CD_ADJ: a Table 3-16 code of the observed case that restores the disparity
                let cd = got[np];
                let rd_after_par = r;
                match fec::cd_adj_extra(cd, rds[i], rd_after_par) {
                    None => self.v(Rule::FecCdAdj, format!("lane {l}: CD_ADJ code {cd:03x} is not a Table 3-16 code for RD {:?} -> {:?}", rds[i], rd_after_par)),
                    Some(x) => {
                        if x != extra {
                            bad_par = true;
                        }
                        if c8b10b::decode(cd, rd_after_par).1 != rds[i] {
                            self.v(Rule::FecCdAdj, format!("lane {l}: CD_ADJ does not restore the running disparity"));
                        }
                    }
                }
                if bad_par {
                    self.v(Rule::FecParity, format!("lane {l}: parity codes of block {} differ from RS(254,250) parity", self.blocks - 1));
                }
            }
        }
    }
}
