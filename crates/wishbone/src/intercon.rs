// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A multi-master Wishbone `INTERCON` (B4 8.2.3 shared bus, 8.2.4 crossbar switch) with an arbiter and `LOCK_O` handling.
//!
//! The specification leaves the arbiter to the system integrator ("priority or round robin", B4 8.2.3) and fixes one behaviour of `LOCK_O`
//! (B4 2.2): "once the transfer has started, the INTERCON does not grant the bus to any other MASTER until the current MASTER negates [LOCK_O] or
//! [CYC_O]". This model makes that observable: a master's grant lasts for its bus cycle, except that an UNLOCKED cycle of classic beats may be
//! interrupted between beats after `slice` beats when another master waits (a locked cycle never is, nor is a `CTI` burst or an RMW cycle: the
//! Master model asserts `LOCK_O` for those when `lock_pct` is non-zero). A handover costs one idle cycle (`CYC_I` of the slave is negated).
//!
//! Standard mode only. A master addresses one slave for its whole cycle (decode by the word-address windows). In a crossbar every slave has its own
//! grant (two masters on different slaves proceed in parallel); on a shared bus there is one grant for the whole bus.
//!
//! Cycle contract: [`Intercon::route`] is the combinational glue (what each master and each slave sees this cycle), [`Intercon::clock`] updates the
//! grants at the edge from the pre-edge values. [`Intercon::grants`] is the grant mask per slave that [`crate::check::Checker::sample_ic`] checks.

use crate::types::*;

/// Injectable interconnect defects (for the negative runs of `ARB-*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum IcFault {
    #[default]
    None,
    /// the grant moves to a waiting master while the owner holds `LOCK_O` (ARB-1)
    StealDuringLock,
    /// the termination of the granted master is also shown to a waiting master (ARB-2)
    TermToWaiter,
    /// the address that reaches the slave has bit 0 flipped on every write (ARB-3)
    CorruptRoute,
    /// the grant report names a second master (ARB-4)
    DoubleGrant,
}

#[derive(Clone, Debug)]
pub struct IcCfg {
    pub masters: usize,
    /// word-address window `[lo, hi)` of each slave
    pub windows: Vec<(u64, u64)>,
    pub shared: bool,
    pub round_robin: bool,
    /// beats after which an unlocked cycle of classic beats may be interrupted; 0 = never
    pub slice: u32,
}

#[derive(Clone, Debug, Default)]
pub struct IcStats {
    pub grants: u64,
    pub preemptions: u64,
    /// cycles in which two slaves were busy at the same time (crossbar parallelism)
    pub parallel_cycles: u64,
    /// beats completed inside a locked cycle while another master was waiting
    pub locked_while_waiting: u64,
}

pub struct Intercon {
    pub cfg: IcCfg,
    /// per grant slot (crossbar: slave, shared bus: slot 0): the owning master
    owner: Vec<Option<usize>>,
    beats: Vec<u32>,
    last: Vec<usize>,
    pub fault: IcFault,
    pub stats: IcStats,
}

impl Intercon {
    pub fn new(cfg: IcCfg) -> Self {
        let slots = if cfg.shared { 1 } else { cfg.windows.len() };
        Intercon { owner: vec![None; slots], beats: vec![0; slots], last: vec![cfg.masters - 1; slots], fault: IcFault::None, stats: IcStats::default(), cfg }
    }

    /// The slave a request addresses.
    pub fn target(&self, m: &WbM) -> Option<usize> {
        self.cfg.windows.iter().position(|&(lo, hi)| m.adr >= lo && m.adr < hi)
    }

    fn slot(&self, slave: usize) -> usize {
        if self.cfg.shared { 0 } else { slave }
    }

    /// The owner of the grant that covers `slave`.
    pub fn owner_of(&self, slave: usize) -> Option<usize> {
        self.owner[self.slot(slave)]
    }

    /// Grant mask per slave (bit `i` = master `i`).
    pub fn grants(&self, ms: &[WbM]) -> Vec<u32> {
        (0..self.cfg.windows.len())
            .map(|j| {
                let mut g = self.owner_of(j).map_or(0, |o| 1u32 << o);
                if self.fault == IcFault::DoubleGrant && g != 0 {
                    // report one more master: the next one that has a request
                    if let Some(w) = (0..ms.len()).find(|&i| g >> i & 1 == 0 && ms[i].cyc) {
                        g |= 1 << w;
                    }
                }
                g
            })
            .collect()
    }

    /// The combinational routing: `(what each master sees, what each slave sees)`.
    pub fn route(&self, ms: &[WbM], ss: &[WbS]) -> (Vec<WbS>, Vec<WbM>) {
        let owners: Vec<Option<usize>> = (0..self.cfg.windows.len()).map(|j| self.owner_of(j)).collect();
        Self::route_with(&self.cfg.windows, self.fault, &owners, ms, ss)
    }

    /// The routing for given per-slave owners (the grant outputs of an arbiter, model or RTL): a stateless multiplexer.
    pub fn route_with(windows: &[(u64, u64)], fault: IcFault, owner: &[Option<usize>], ms: &[WbM], ss: &[WbS]) -> (Vec<WbS>, Vec<WbM>) {
        let target = |m: &WbM| windows.iter().position(|&(lo, hi)| m.adr >= lo && m.adr < hi);
        let mut to_slaves = vec![WbM::default(); windows.len()];
        for (j, ts) in to_slaves.iter_mut().enumerate() {
            if let Some(o) = owner[j]
                && ms[o].cyc
                && target(&ms[o]) == Some(j)
            {
                *ts = ms[o].clone();
                if fault == IcFault::CorruptRoute && ts.we && ts.stb {
                    ts.adr ^= 1;
                }
            }
        }
        let to_masters = (0..ms.len())
            .map(|i| {
                let Some(j) = target(&ms[i]) else { return WbS::default() };
                if owner[j] == Some(i) || (fault == IcFault::TermToWaiter && ms[i].cyc && ms[i].stb && ss[j].term()) {
                    ss[j].clone()
                } else {
                    WbS::default()
                }
            })
            .collect();
        (to_masters, to_slaves)
    }

    pub fn clock(&mut self, rst: bool, ms: &[WbM], ss: &[WbS]) {
        if rst {
            self.owner.iter_mut().for_each(|o| *o = None);
            self.beats.iter_mut().for_each(|b| *b = 0);
            return;
        }
        let slots = self.owner.len();
        let parallel = (0..self.cfg.windows.len()).filter(|&j| self.owner_of(j).is_some_and(|o| ms[o].cyc && ms[o].stb && self.target(&ms[o]) == Some(j))).count();
        if parallel > 1 {
            self.stats.parallel_cycles += 1;
        }
        for k in 0..slots {
            // the masters asking for this slot
            let wants = |me: &Self, i: usize| ms[i].cyc && me.target(&ms[i]).is_some_and(|j| me.slot(j) == k);
            let waiting: Vec<usize> = (0..ms.len()).filter(|&i| wants(self, i) && self.owner[k] != Some(i)).collect();
            match self.owner[k] {
                Some(o) => {
                    let j = self.target(&ms[o]);
                    let beat_done = ms[o].cyc && ms[o].stb && j.is_some_and(|j| ss[j].term());
                    if beat_done {
                        self.beats[k] += 1;
                        if ms[o].lock && !waiting.is_empty() {
                            self.stats.locked_while_waiting += 1;
                        }
                    }
                    if !ms[o].cyc {
                        self.owner[k] = None;
                    } else if self.fault == IcFault::StealDuringLock && ms[o].lock && beat_done && !waiting.is_empty() {
                        self.owner[k] = Some(waiting[0]);
                        self.beats[k] = 0;
                    } else if beat_done && !ms[o].lock && self.cfg.slice > 0 && self.beats[k] >= self.cfg.slice && (ms[o].cti == CTI_CLASSIC || ms[o].cti == CTI_EOB) && !waiting.is_empty() {
                        self.owner[k] = None;
                        self.stats.preemptions += 1;
                    }
                }
                None => {
                    // arbitration: priority = lowest index, round robin = the first after the last owner
                    let pick = if self.cfg.round_robin {
                        (1..=ms.len()).map(|d| (self.last[k] + d) % ms.len()).find(|&i| wants(self, i))
                    } else {
                        (0..ms.len()).find(|&i| wants(self, i))
                    };
                    if let Some(w) = pick {
                        self.owner[k] = Some(w);
                        self.beats[k] = 0;
                        self.last[k] = w;
                        self.stats.grants += 1;
                    }
                }
            }
        }
    }
}
