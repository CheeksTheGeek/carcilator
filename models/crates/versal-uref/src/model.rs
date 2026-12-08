// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDRMC side of the user refresh port, one `mc_clk` cycle per [`Model::step`].
//!
//! Per (channel, rank): `ref_rank_en` goes through a two-flop synchroniser ("It is up to the receiving clock domain to synchronize the signals"), a request seen
//! while the port is available starts a handshake: after `ack_cycles` the pending refresh counter is incremented and `ref_ack` rises; when `ref_rank_en` has
//! fallen (synchronised) `ref_ack` falls after `rel_cycles`. A counted request is serviced by one REF `ref_gap` cycles later, one REF per channel per
//! `trfc_cycles`, only while the port is available and the channel's `ref_en` is 1. Everything about the scheduling is "defined here" (the guide only says "as soon
//! as the controller can halt system traffic and DRAM timing is safe"). `ref_req_*` is obsolete and unused (Table 14): it is accepted and ignored.

use crate::Fault;

pub const MAXCH: usize = 2;
pub const RANKS: usize = 4;

/// `DDRMC_MAIN.reg_config1` fields named by the guide (the register's address is not in PG313). Reset: internal refresh mode, refresh enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reg1 {
    pub ref_en: [bool; MAXCH],
    pub ref_mode: bool,
}

impl Default for Reg1 {
    fn default() -> Reg1 {
        Reg1 { ref_en: [true; MAXCH], ref_mode: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub channels: usize,
    /// The `mc_clk` period.
    pub mc_clk_ps: u64,
    /// The refresh interval in force (tREFI / refresh rate).
    pub trefi_ps: u64,
    pub ack_cycles: u32,
    pub rel_cycles: u32,
    /// `ref_usr_port_cal_done` rises at this cycle.
    pub cal_cycles: u64,
    pub ref_gap: u32,
    pub trfc_cycles: u64,
    pub fault: Fault,
}

impl Cfg {
    pub fn new(fault: Fault) -> Cfg {
        Cfg { channels: 2, mc_clk_ps: 2000, trefi_ps: 7_800_000, ack_cycles: 4, rel_cycles: 4, cal_cycles: 200, ref_gap: 30, trfc_cycles: 100, fault }
    }
    pub fn trefi_cycles(&self) -> u64 {
        self.trefi_ps / self.mc_clk_ps
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct In {
    pub rank_en: [u8; MAXCH],
    pub ref_req: [bool; MAXCH],
    pub reg: Reg1,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Out {
    pub ack: [u8; MAXCH],
    pub available: bool,
    pub cal_done: bool,
    /// REF commands issued this cycle, one bit per rank.
    pub refs: [u8; MAXCH],
}

#[derive(Clone, Copy, Debug)]
enum Ph {
    Idle,
    AckDly(u32),
    Acked,
    RelDly(u32),
}

#[derive(Clone, Copy, Debug)]
struct Rk {
    ph: Ph,
    cnt: u32,
    ready_at: u64,
}

pub struct Model {
    pub cfg: Cfg,
    cycle: u64,
    sync: [[u8; 2]; MAXCH],
    rk: [[Rk; RANKS]; MAXCH],
    ch_free: [u64; MAXCH],
    ack: [u8; MAXCH],
    spur: u32,
    lost_done: bool,
    avail: bool,
    cal_done: bool,
}

impl Model {
    pub fn new(cfg: Cfg) -> Model {
        let r = Rk { ph: Ph::Idle, cnt: 0, ready_at: 0 };
        Model { cfg, cycle: 0, sync: [[0; 2]; MAXCH], rk: [[r; RANKS]; MAXCH], ch_free: [0; MAXCH], ack: [0; MAXCH], spur: 0, lost_done: false, avail: false, cal_done: false }
    }

    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    /// The pending refresh counter of a rank.
    pub fn pending(&self, ch: usize, r: usize) -> u32 {
        self.rk[ch][r].cnt
    }

    #[allow(clippy::needless_range_loop)]
    pub fn step(&mut self, i: &In) -> Out {
        let f = self.cfg.fault;
        self.cycle += 1;
        let c = self.cycle;
        let cal_at = self.cfg.cal_cycles + if f == Fault::AvailEarly { 200 } else { 0 };
        self.cal_done = c >= cal_at;
        self.avail = i.reg.ref_mode && (self.cal_done || f == Fault::AvailEarly);
        let ack_cycles = if f == Fault::AckLate { 17 } else { self.cfg.ack_cycles };
        let rel_cycles = if f == Fault::AckHeld { 17 } else { self.cfg.rel_cycles };
        let mut refs = [0u8; MAXCH];
        for ch in 0..self.cfg.channels {
            let en_s = self.sync[ch][1];
            self.sync[ch][1] = self.sync[ch][0];
            self.sync[ch][0] = i.rank_en[ch];
            for r in 0..RANKS {
                let bit = 1u8 << r;
                let en = en_s & bit != 0;
                let k = &mut self.rk[ch][r];
                k.ph = match k.ph {
                    Ph::Idle if en && self.avail => Ph::AckDly(ack_cycles),
                    Ph::AckDly(_) if !en => Ph::Idle,
                    Ph::AckDly(n) if n <= 1 => {
                        k.cnt += if f == Fault::DoubleCount { 2 } else { 1 };
                        k.ready_at = c + self.cfg.ref_gap as u64;
                        self.ack[ch] |= bit;
                        Ph::Acked
                    }
                    Ph::AckDly(n) => Ph::AckDly(n - 1),
                    Ph::Acked if !en => Ph::RelDly(rel_cycles),
                    Ph::RelDly(n) if n <= 1 => {
                        self.ack[ch] &= !bit;
                        Ph::Idle
                    }
                    Ph::RelDly(n) => Ph::RelDly(n - 1),
                    p => p,
                };
            }
            // one REF per channel per tRFC, only while the port is available and ref_en of the channel is 1
            let ok = (i.reg.ref_en[ch] && self.avail) || f == Fault::RefDisabled;
            if ok
                && c >= self.ch_free[ch]
                && let Some(r) = (0..RANKS).find(|&r| self.rk[ch][r].cnt > 0 && c >= self.rk[ch][r].ready_at)
            {
                self.rk[ch][r].cnt -= 1;
                self.ch_free[ch] = c + self.cfg.trfc_cycles;
                if f == Fault::RefLost && !self.lost_done {
                    self.lost_done = true;
                } else {
                    refs[ch] |= 1 << r;
                }
            }
        }
        // AckSpurious: rank 3 of channel 0 (no master uses it) acks for three cycles without a request
        if f == Fault::AckSpurious {
            let at = self.cfg.cal_cycles + 400;
            if c == at {
                self.ack[0] |= 8;
                self.spur = 3;
            } else if self.spur > 0 {
                self.spur -= 1;
                if self.spur == 0 {
                    self.ack[0] &= !8;
                }
            }
        }
        Out { ack: self.ack, available: self.avail, cal_done: self.cal_done, refs }
    }
}
