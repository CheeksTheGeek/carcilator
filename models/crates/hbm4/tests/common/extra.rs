// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Parametric power-up and hand-built data bursts for the pin / initialization / data rule tests.
#![allow(dead_code)]

use super::ctx::*;
use super::*;

/// Parameters of a power-up sequence (§4.1) for the initialization rule tests.
#[derive(Clone, Debug)]
pub struct InitP {
    /// RESET_n low time, fs.
    pub low_fs: u64,
    /// CK static for this long before RESET_n goes HIGH (a CK blip is generated just before when Some), fs.
    pub ck_quiet_fs: Option<u64>,
    /// R/C held at PDE/CNOP this long before the first CK edge, fs.
    pub rc_hold_fs: u64,
    /// PDX at this rising edge index (None: the first rising edge at or after RESET_n HIGH + tINIT3).
    pub pdx_edge: Option<u64>,
    /// Place the PDX edge at exactly this time (fs); the edges before it are stretched or squeezed by a few ps each.
    pub pdx_fs: Option<u64>,
}

impl H {
    pub fn default_init_p(&self) -> InitP {
        let (low, _) = self.dev.config().options.fast_init.unwrap();
        InitP { low_fs: low + 10_000_000, ck_quiet_fs: None, rc_hold_fs: 2 * self.tck, pdx_edge: None, pdx_fs: None }
    }

    /// Power-up with the given parameters; returns the half-cycle of the PDX edge.
    pub fn init_p(&mut self, p: &InitP) -> u64 {
        let (_, init3_fs) = self.dev.config().options.fast_init.unwrap();
        self.at(0, Chg::Reset(false));
        self.at(0, Chg::Ck(false));
        self.at(0, Chg::Row(R_RNOP));
        self.at(0, Chg::Col(C_CNOP));
        self.at(0, Chg::Apar(false));
        self.at(0, Chg::Arfu(false));
        self.advance_to(1000);
        let rel = p.low_fs;
        if let Some(q) = p.ck_quiet_fs {
            assert!(rel > q + 2000);
            self.at(rel - q - 1000, Chg::Ck(true));
            self.at(rel - q, Chg::Ck(false));
        }
        self.advance_to(rel - 1);
        self.at(rel, Chg::Reset(true));
        self.advance_to(rel);
        let t_chg = rel + 1000;
        self.at(t_chg, Chg::Row(R_PDE));
        self.advance_to(t_chg);
        let start = t_chg + p.rc_hold_fs;
        self.t0 = start;
        self.next_hc = 0;
        let pdx_hc = match p.pdx_edge {
            Some(k) => 2 * k,
            None => {
                let need = rel + init3_fs;
                let mut hc = 0;
                while self.edge(hc) < need {
                    hc += 2;
                }
                hc
            }
        };
        if let Some(t) = p.pdx_fs {
            self.place_edge(0, pdx_hc, t);
        }
        for hc in 0..pdx_hc {
            self.row.insert(hc, R_PDE);
            self.col.insert(hc, (C_CNOP, 0));
        }
        self.row.insert(pdx_hc, 0b1111);
        self.run_to_hc(pdx_hc + 1);
        pdx_hc
    }
}

/// Parameters of a hand-built write burst.
#[derive(Clone, Debug)]
pub struct WrP {
    /// WDQS edges before the first data UI / after the last.
    pub pre: i64,
    pub post: i64,
    /// An extra WDQS pulse long before the burst (keeps the odd/even rise parity of the tDQSS measure when `pre` is shortened).
    pub stray: bool,
    /// Whole burst (WDQS and DQ) shifted by this much, fs.
    pub skew: i64,
    /// DQ left undriven (X).
    pub dq_x: bool,
    /// Beat `k`'s data change time moved by this much relative to the eye center - 0.5 UI, fs.
    pub beat_off: Option<(usize, i64)>,
    /// A two-edge glitch on DQ[63] (PC1's pins): (first edge time offset from the burst start, width), fs.
    pub glitch: Option<(i64, u64)>,
    /// Pin values per beat instead of the default pattern (what is on DQ[31:0] of the pseudo channel).
    pub data: Option<[u32; 8]>,
    /// DBI nibble per beat.
    pub dbi: Option<[u8; 8]>,
    /// DPAR per beat (None: not driven).
    pub dpar: Option<[bool; 8]>,
    /// ECC pair per beat (metadata).
    pub ecc: Option<[u8; 8]>,
}

impl Default for WrP {
    fn default() -> Self {
        WrP { pre: 8, post: 4, stray: false, skew: 0, dq_x: false, beat_off: None, glitch: None, data: None, dbi: None, dpar: None, ecc: None }
    }
}

impl Ctx {
    /// A WRITE command at offset `o` with a hand-built burst.
    pub fn wr_p(&mut self, o: u64, pc: u64, bank: u64, p: &WrP) {
        let cyc = (self.b + o) / 2;
        self.h.wr(cyc, pc, bank, 1, false);
        let ui = self.h.ui as i64;
        let n0 = (self.h.edge(2 * cyc) + self.wl * self.h.tck) as i64 + p.skew;
        if p.stray {
            self.h.at((n0 - 24 * ui) as u64, Chg::Wdqs(pc as usize, true));
            self.h.at((n0 - 23 * ui) as u64, Chg::Wdqs(pc as usize, false));
        }
        for j in -p.pre..(8 + p.post) {
            self.h.at((n0 + j * ui) as u64, Chg::Wdqs(pc as usize, j % 2 == 0));
        }
        let x = self.h.x_fs as i64;
        if !p.dq_x {
            for k in 0..8i64 {
                let mut t = n0 + k * ui + x - ui / 2;
                if let Some((bk, off)) = p.beat_off
                    && bk as i64 == k {
                        t += off;
                    }
                let v = match p.data {
                    Some(d) => d[k as usize] as u64,
                    None => {
                        let v = [1u64, 2, 3, 4, 5, 6, 7, 8][k as usize];
                        // alternate patterns so that every beat toggles many pins
                        if k % 2 == 0 { v } else { !v & 0xffff_ffff }
                    }
                };
                self.h.at(t as u64, Chg::Dq(v << (32 * pc), 0xffff_ffffu64 << (32 * pc)));
                if let Some(d) = p.dbi {
                    self.h.at(t as u64, Chg::Dbi((d[k as usize] as u64) << (4 * pc), 0xfu64 << (4 * pc)));
                }
                if let Some(d) = p.dpar {
                    self.h.at(t as u64, Chg::Dpar((d[k as usize] as u64) << pc, 1u64 << pc));
                }
                if let Some(d) = p.ecc {
                    self.h.at(t as u64, Chg::Ecc((d[k as usize] as u64) << (2 * pc), 3u64 << (2 * pc)));
                }
            }
            self.h.at((n0 + 8 * ui + x - ui / 2) as u64, Chg::DqX(0xffff_ffffu64 << (32 * pc)));
        }
        if let Some((off, w)) = p.glitch {
            let m = 1u64 << 63;
            self.h.at((n0 + off) as u64, Chg::Dq(0, m));
            self.h.at((n0 + off) as u64 + w, Chg::Dq(m, m));
        }
    }

    /// A READ at offset `o` with the WDQS the controller supplies around it: `pre` / `post` edges (32 / 8 = tWPRE2 / tWPST2).
    pub fn rd_p(&mut self, o: u64, pc: u64, bank: u64, pre: i64, post: i64, stray: bool) {
        let cyc = (self.b + o) / 2;
        self.h.rd(cyc, pc, bank, 1, false);
        let ui = self.h.ui as i64;
        let t0 = (self.h.edge(2 * cyc) + self.rl * self.h.tck) as i64;
        if stray {
            self.h.at((t0 - 60 * ui) as u64, Chg::Wdqs(pc as usize, true));
            self.h.at((t0 - 59 * ui) as u64, Chg::Wdqs(pc as usize, false));
        }
        for j in -pre..(8 + post) {
            self.h.at((t0 + j * ui) as u64, Chg::Wdqs(pc as usize, j % 2 == 0));
        }
    }

    /// A context around an already powered-up (but not yet programmed) harness.
    pub fn raw(h: H, base: u64) -> Ctx {
        let t = h.dev.timings().clone();
        Ctx { h, t, b: base, wl: WL, rl: RL, pl: 0 }
    }
}
