// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Interconnect models (`docs/ref/ahb/arbitration.md`): [`Bus`] = address decoder + read-data / response multiplexor + default
//! Subordinate for N Subordinates behind one Manager (C 4.2, 4.3, 4.2.1); [`MultiBus`] = N Managers, an arbiter and a [`Bus`].

use super::mgr::Manager;
use super::sub::Subordinate;
use super::*;

/// Decoder, multiplexor and default Subordinate.
pub struct Bus {
    pub subs: Vec<Subordinate>,
    pub default: Subordinate,
    regions: Vec<(u64, u64)>,
    /// the Subordinate in its data phase: `Some(i)` (`i == subs.len()` is the default Subordinate), `None` for IDLE / BUSY / nothing
    dp_sel: Option<usize>,
    data_bytes: usize,
}

impl Bus {
    /// `regions[i]` is the address range of `subs[i]` (1KB aligned, C 4.2); anything else goes to the default Subordinate.
    pub fn new(cfg: &AhbCfg, subs: Vec<Subordinate>, regions: Vec<(u64, u64)>, seed: u64) -> Self {
        assert_eq!(subs.len(), regions.len());
        for &(lo, hi) in &regions {
            assert!(lo.is_multiple_of(1024) && hi.is_multiple_of(1024), "a Subordinate region is 1KB aligned (C 4.2)");
        }
        let mut dc = super::sub::SubCfg::new(cfg.clone());
        dc.default_sub = true;
        dc.seed = seed;
        Bus { subs, default: Subordinate::new(dc), regions, dp_sel: None, data_bytes: cfg.data_bytes }
    }

    pub fn decode(&self, a: u64) -> usize {
        self.regions.iter().position(|&(lo, hi)| a >= lo && a < hi).unwrap_or(self.subs.len())
    }

    /// The multiplexed view the Manager sees (and the checker is shown).
    pub fn view(&self) -> AhbS {
        match self.dp_sel {
            None => AhbS { hrdata: vec![0; self.data_bytes], ..Default::default() },
            Some(i) if i < self.subs.len() => self.subs[i].sig.clone(),
            Some(_) => self.default.sig.clone(),
        }
    }

    pub fn idle(&self) -> bool {
        self.dp_sel.is_none() && self.subs.iter().all(Subordinate::idle)
    }

    /// One clock edge with the Manager-side signals `m`.
    pub fn clock(&mut self, reset_n: bool, m: &AhbM) {
        let ready = self.view().hready;
        let sel = self.decode(m.haddr);
        for (i, s) in self.subs.iter_mut().enumerate() {
            s.clock(reset_n, m, sel == i, ready);
        }
        self.default.clock(reset_n, m, sel == self.subs.len(), ready);
        if !reset_n {
            self.dp_sel = None;
        } else if ready {
            self.dp_sel = if m.htrans >= NONSEQ { Some(sel) } else { None };
        }
    }
}

/// N Managers, an arbiter and a [`Bus`].
///
/// The address bus owner changes only at a burst boundary of the owner (its next address phase is IDLE or NONSEQ), only at an edge with
/// HREADY HIGH, never right after an accepted transfer with HMASTLOCK HIGH (the arbiter keeps the owner for one more transfer, A2
/// 3.11.5) nor while the owner presents a locked transfer. The Managers that do not own the bus see HREADY LOW (the interconnect
/// stalls them, C 4.4); a Manager whose data phase is in progress sees the real response. `HMASTER` of the muxed address phase is
/// `owner * n_masters + manager's own HMASTER`.
pub struct MultiBus {
    pub mgrs: Vec<Manager>,
    pub bus: Bus,
    /// the muxed Manager-side signals of the current cycle
    pub sig: AhbM,
    owner: usize,
    dp_owner: Option<usize>,
    last_lock_accepted: bool,
    n_masters: u32,
    pub handovers: u64,
    pub cycles: u64,
}

impl MultiBus {
    pub fn new(mgrs: Vec<Manager>, bus: Bus) -> Self {
        let n_masters = mgrs.iter().map(|m| m.cfg.n_masters).max().unwrap_or(1);
        let bytes = bus.data_bytes;
        MultiBus { mgrs, bus, sig: AhbM { hwdata: vec![0; bytes], ..Default::default() }, owner: 0, dp_owner: None, last_lock_accepted: false, n_masters, handovers: 0, cycles: 0 }
    }

    pub fn owner(&self) -> usize {
        self.owner
    }

    fn mux(&mut self) {
        let mut m = self.mgrs[self.owner].sig.clone();
        m.hmaster += (self.owner as u32) * self.n_masters;
        match self.dp_owner {
            Some(d) => {
                m.hwdata = self.mgrs[d].sig.hwdata.clone();
                m.hwstrb = self.mgrs[d].sig.hwstrb;
                m.hwuser = self.mgrs[d].sig.hwuser;
            }
            None => {
                m.hwdata = self.mgrs[self.owner].sig.hwdata.clone();
                m.hwstrb = self.mgrs[self.owner].sig.hwstrb;
            }
        }
        self.sig = m;
    }

    pub fn done(&self) -> bool {
        self.mgrs.iter().all(Manager::done) && self.bus.idle()
    }

    /// One clock edge: returns nothing; the caller shows the checker `(self.sig, self.bus.view())` *before* calling this.
    pub fn clock(&mut self, reset_n: bool) {
        let view = self.bus.view();
        let accepted = self.sig.clone();
        let owner = self.owner;
        let dp_owner = self.dp_owner;
        self.bus.clock(reset_n, &accepted);
        for (i, m) in self.mgrs.iter_mut().enumerate() {
            let real = i == owner || Some(i) == dp_owner;
            let s = if real { view.clone() } else { AhbS { hready: false, hrdata: vec![0; view.hrdata.len()], ..Default::default() } };
            m.clock_ex(reset_n, &s, i == owner);
        }
        self.cycles += 1;
        if !reset_n {
            self.owner = 0;
            self.dp_owner = None;
            self.last_lock_accepted = false;
            self.mux();
            return;
        }
        if view.hready {
            self.dp_owner = if accepted.htrans >= NONSEQ { Some(owner) } else { None };
            let boundary = matches!(self.mgrs[owner].sig.htrans, IDLE | NONSEQ) && !self.mgrs[owner].sig.hmastlock && !self.last_lock_accepted_now(&accepted);
            self.last_lock_accepted = accepted.hmastlock && accepted.htrans >= NONSEQ;
            if boundary {
                let n = self.mgrs.len();
                let next = (1..=n).map(|k| (owner + k) % n).find(|&j| self.mgrs[j].sig.htrans == NONSEQ);
                if let Some(j) = next
                    && j != owner
                {
                    self.owner = j;
                    self.handovers += 1;
                }
            }
        }
        self.mux();
    }

    fn last_lock_accepted_now(&self, accepted: &AhbM) -> bool {
        accepted.hmastlock && accepted.htrans >= NONSEQ
    }
}
