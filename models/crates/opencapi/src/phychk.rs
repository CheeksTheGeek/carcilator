// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The lane layer rule checker (`OC-DL-35` .. `OC-DL-40`). It watches the pins of one direction: `beat(d, t, beat, cycles)` gets what the DL meant to send (a beat) and
//! the cycles the lane layer put on the pins for it. Direction 0 is host to device, 1 device to host. The checker locks its own descrambler on the first TS1 of a lane
//! (known plaintext), keeps it running (the transmit scrambler is never reset), and compares the descrambled lane words with what the flit multiplexing tables say.
//! A word that is wrong but a permutation of the right bytes is a multiplexing error, any other wrong word a scrambling error. A parity header is judged only when the
//! lane's previous block was right (otherwise the parity of the garbage is not meaningful).

use crate::mutation::{lim, off};
use crate::phy::*;
use crate::phyrules::PhyRule;
use crate::train::Beat;
use periph::Ps;
use periph::rules::Violation;

#[derive(Clone, Debug)]
pub struct PhyChkCfg {
    pub mode: Mode,
    pub reverse: bool,
    /// error detection per lane enabled (10.2)
    pub parity: bool,
    /// transmit skew limit per direction in half unit intervals (host 10 UI = 20, endpoint 64 UI = 128; 32G host: 12.5 UI = 25)
    pub tx_skew_ui2: [i64; 2],
    /// receiver input skew limit in UI
    pub rx_skew_ui: i64,
}

impl Default for PhyChkCfg {
    fn default() -> Self {
        PhyChkCfg { mode: Mode::X8, reverse: false, parity: false, tx_skew_ui2: [20, 128], rx_skew_ui: 132 }
    }
}

#[derive(Clone, Default)]
struct Side {
    ks: [Option<Ks>; LANES],
    phase: usize,
    prev_odd: [bool; LANES],
    flip: [bool; LANES],
    cur_par: [u32; LANES],
    prev_ok: [bool; LANES],
    cur_ok: [bool; LANES],
    /// scrambled block payload gathered for the lock
    blk: [u64; LANES],
}

pub struct PhyChk {
    cfg: PhyChkCfg,
    s: [Side; 2],
    v: Vec<Violation<PhyRule>>,
}

impl PhyChk {
    pub fn new(cfg: PhyChkCfg) -> PhyChk {
        let mut s: [Side; 2] = Default::default();
        for x in s.iter_mut() {
            x.prev_ok = [true; LANES];
            x.cur_ok = [true; LANES];
        }
        PhyChk { cfg, s, v: vec![] }
    }

    pub fn violations(&self) -> &[Violation<PhyRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<PhyRule> {
        let mut r: Vec<PhyRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn rep(&mut self, rule: PhyRule, t: Ps, msg: String) {
        if off(rule.id()) {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    fn phys(&self, l: usize) -> usize {
        if self.cfg.reverse { reversed(l) } else { l }
    }

    /// The receiver input view (after the channel): the lane to lane skew of the block that starts in this cycle.
    pub fn rx_view(&mut self, d: usize, cy: &Cycle) {
        if cy.raw != 4 || !cy.first {
            return;
        }
        let sk = spread(cy);
        if sk * UI_DEN > lim("rx_skew_ui", self.cfg.rx_skew_ui) as u64 * UI_NUM {
            self.rep(PhyRule::RxSkew, cy.t, format!("direction {d}: lane skew {sk} ps at the receiver exceeds {} UI", self.cfg.rx_skew_ui));
        }
    }

    pub fn beat(&mut self, d: usize, t: Ps, b: &Beat, cycles: &[Cycle]) {
        if !matches!(b, Beat::Block(_) | Beat::Flit(_)) {
            // PHY patterns and zeros: the lanes are not scrambled, the descrambler has to lock again on the next TS1
            let s = &mut self.s[d];
            s.ks = [None; LANES];
            s.phase = 0;
            s.prev_odd = [false; LANES];
            s.flip = [false; LANES];
            s.cur_par = [0; LANES];
            return;
        }
        let control = matches!(b, Beat::Block(_));
        let mode = self.cfg.mode;
        let want = expected(mode, b);
        let mut hdr_done = [false; 3];
        let mut mux_t: Option<Ps> = None;
        let mut scr_t: Option<Ps> = None;
        for (j, cy) in cycles.iter().enumerate() {
            let ph = self.s[d].phase;
            if ph == 0 {
                self.s[d].cur_ok = [true; LANES];
                // skew
                let sk = spread(cy);
                let limit2 = if d == 0 { lim("skew_host_ui2", self.cfg.tx_skew_ui2[0]) } else { lim("skew_dev_ui2", self.cfg.tx_skew_ui2[1]) } as u64;
                if sk * UI_DEN * 2 > limit2 * UI_NUM && !hdr_done[2] {
                    hdr_done[2] = true;
                    self.rep(PhyRule::LaneSkew, cy.t, format!("direction {d}: lane skew {sk} ps exceeds {} UI", limit2 as f64 / 2.0));
                }
                // headers
                for &l in mode.lanes() {
                    let p = self.phys(l);
                    let h = cy.hdr[p];
                    let legal = if control { h == HDR_CTL } else if self.cfg.parity { h != HDR_CTL } else { h == HDR_DATA };
                    if !legal {
                        if !hdr_done[0] {
                            hdr_done[0] = true;
                            self.rep(PhyRule::SyncHdr, cy.t, format!("direction {d} lane {p}: sync header {h:02b} on a {} block", if control { "control" } else { "data" }));
                        }
                        continue;
                    }
                    if !control && self.cfg.parity && self.s[d].prev_ok[l] {
                        let s = &mut self.s[d];
                        let want_h = if s.prev_odd[l] {
                            let x = if s.flip[l] { 3 } else { 0 };
                            s.flip[l] = !s.flip[l];
                            x
                        } else {
                            HDR_DATA
                        };
                        if h != want_h && !hdr_done[1] {
                            hdr_done[1] = true;
                            self.rep(PhyRule::LaneParity, cy.t, format!("direction {d} lane {p}: sync header {h:02b}, previous block parity says {want_h:02b}"));
                        }
                    } else if !control && self.cfg.parity {
                        // the previous block is unreliable: follow the header the lane sent
                        self.s[d].flip[l] = h == 0;
                    }
                }
            }
            // payload words: descramble with the checker's own stream when locked
            let mut obs = [None; LANES];
            for &l in mode.lanes() {
                let p = self.phys(l);
                let s = &mut self.s[d];
                s.blk[l] &= !(0xFFFFu64 << (16 * ph));
                s.blk[l] |= (cy.w[p] as u64) << (16 * ph);
                if let Some(k) = s.ks[l].as_mut() {
                    obs[l] = Some(cy.w[p] ^ k.bits(16) as u16);
                }
            }
            if obs.iter().any(|o| o.is_some()) {
                let row = &want[j];
                let mut bad = false;
                for l in 0..LANES {
                    if let (Some(o), Some(w)) = (obs[l], row[l]) {
                        if o != w {
                            bad = true;
                            self.s[d].cur_ok[l] = false;
                        }
                    }
                }
                if bad {
                    let mut a: Vec<u8> = vec![];
                    let mut e: Vec<u8> = vec![];
                    for l in 0..LANES {
                        if let (Some(o), Some(w)) = (obs[l], row[l]) {
                            a.extend([o as u8, (o >> 8) as u8]);
                            e.extend([w as u8, (w >> 8) as u8]);
                        }
                    }
                    a.sort_unstable();
                    e.sort_unstable();
                    if a == e {
                        mux_t.get_or_insert(cy.t);
                    } else {
                        scr_t.get_or_insert(cy.t);
                    }
                }
                let s = &mut self.s[d];
                for l in 0..LANES {
                    if let Some(o) = obs[l] {
                        s.cur_par[l] ^= o.count_ones() & 1;
                    }
                }
            }
            let s = &mut self.s[d];
            s.phase = (ph + 1) % BLOCK_CYCLES;
            if s.phase == 0 {
                for l in 0..LANES {
                    s.prev_odd[l] = !control && s.cur_par[l] == 1;
                    s.prev_ok[l] = control || (s.cur_ok[l] && s.ks[l].is_some());
                    if control {
                        s.flip[l] = false;
                    }
                    s.cur_par[l] = 0;
                }
                if control && s.ks.iter().all(|k| k.is_none()) {
                    // lock on the first training block after the patterns (a TS1 or a deskew marker): its plaintext must be what the DL sent
                    if let Beat::Block(p) = b {
                        let mut bad = false;
                        for &l in mode.lanes() {
                            match Ks::lock_block(s.blk[l]) {
                                Some((k, plain)) if plain == *p => s.ks[l] = Some(k),
                                _ => bad = true,
                            }
                        }
                        if bad {
                            s.ks = [None; LANES];
                            scr_t.get_or_insert(cy.t);
                        }
                    }
                }
            }
        }
        if let Some(tt) = mux_t {
            self.rep(PhyRule::LaneMux, tt, format!("direction {d}: lane words of the beat at {t} ps are a permutation of the table's"));
        }
        if let Some(tt) = scr_t {
            self.rep(PhyRule::Scrambler, tt, format!("direction {d}: lane words of the beat at {t} ps do not descramble to what was sent"));
        }
    }
}

/// Lane to lane skew of the active lanes of a cycle.
pub fn spread(cy: &Cycle) -> Ps {
    let sk: Vec<Ps> = (0..LANES).filter(|&p| cy.act >> p & 1 == 1).map(|p| cy.skew[p]).collect();
    sk.iter().max().copied().unwrap_or(0) - sk.iter().min().copied().unwrap_or(0)
}
