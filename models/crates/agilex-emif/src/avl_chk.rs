// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The port monitor of the Agilex 7 F-Series / I-Series EMIF user port (`ctrl_amm`, Avalon-MM): sampled every `emif_usr_clk` on the pins, with its OWN shadow memory (the
//! value of every byte, and the value a masked lane would have received) that never reads the shell. A violation names exactly one rule (`avl_rules.rs`).
//!
//! `step` takes the master's inputs and the shell's outputs of the same clock; a command is accepted in a clock where `amm_read | amm_write` and `amm_ready` are high.
//! Every read command snapshots the cells it will read when it is accepted (the shell runs commands in acceptance order), so a later write cannot disturb the comparison.
//! A data mismatch is attributed by the hypothesis it fits, as in `chk.rs`: a swap with a neighbouring read burst of equal length (`ORD-1`), or a masked write that the shell
//! executed whole (`BE-1`). A hypothesis is a statement about the WHOLE word, so it must fit every known lane; it is firm when it explains at least two differing lanes (a
//! single corrupted lane cannot be that) and ambiguous when one lane is all it explains: then the report is plain `DATA-1` until the rule is proven by a firm report elsewhere.

use crate::BEAT;
use crate::avl_front::{ADDR_MASK, ALL_LANES, AvlCfg, AvlIn, AvlOut, burst_of};
use crate::avl_rules::AvlRule;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug)]
pub struct Snap {
    pub t_ps: u64,
    pub i: AvlIn,
    pub o: AvlOut,
}

#[derive(Clone, Debug)]
pub struct Violation {
    pub rule: AvlRule,
    pub t_ps: u64,
    pub what: String,
}

#[derive(Clone)]
struct Cell {
    data: [u8; BEAT],
    known: u32,
    /// Per lane: the value the lane would hold had the last write that masked it been executed (BE-1). Cleared by the next executed write of the lane.
    alt: [Option<u8>; BEAT],
}

impl Cell {
    fn new() -> Cell {
        Cell { data: [0; BEAT], known: 0, alt: [None; BEAT] }
    }
}

struct RB {
    addr: u32,
    cells: Vec<Option<Cell>>,
    k: usize,
}

pub struct Monitor {
    pub cfg: AvlCfg,
    pub violations: Vec<Violation>,
    /// Rules whose violations are not recorded (a directed scenario that drives a master-rule violation on purpose).
    pub allow: Vec<AvlRule>,
    pub allowed: u64,
    pub beats_checked: u64,
    pub reads: u64,
    pub writes: u64,
    mem: HashMap<u32, Cell>,
    /// The write burst in progress: (next word, beats left).
    wcur: Option<(u32, u32)>,
    pend: VecDeque<RB>,
    /// The cells of the most recently completed read burst.
    last_done: Vec<Option<Cell>>,
    prev: Option<Snap>,
    /// The previous clock presented the first beat of a command that was not accepted.
    cmd_wait: bool,
    proven: Vec<AvlRule>,
    ambig: Vec<(usize, AvlRule)>,
}

impl Monitor {
    pub fn new(cfg: AvlCfg) -> Monitor {
        Monitor { cfg, violations: vec![], allow: vec![], allowed: 0, beats_checked: 0, reads: 0, writes: 0, mem: HashMap::new(), wcur: None, pend: VecDeque::new(), last_done: vec![], prev: None, cmd_wait: false, proven: vec![], ambig: vec![] }
    }

    fn v(&mut self, rule: AvlRule, t: u64, what: String) {
        if self.allow.contains(&rule) {
            self.allowed += 1;
            return;
        }
        if self.violations.len() < 2000 {
            self.violations.push(Violation { rule, t_ps: t, what });
        }
    }

    pub fn rules_hit(&self) -> Vec<AvlRule> {
        let mut r: Vec<AvlRule> = self.violations.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    pub fn ids_hit(&self) -> Vec<String> {
        self.rules_hit().iter().map(|r| r.id()).collect()
    }

    /// Read bursts still waiting for data.
    pub fn outstanding(&self) -> usize {
        self.pend.len()
    }

    /// End of run: every accepted read was answered (`RVAL-1`).
    pub fn finish(&mut self, t: u64) {
        if !self.pend.is_empty() {
            let n: usize = self.pend.iter().map(|b| b.cells.len() - b.k).sum();
            self.v(AvlRule::Rval, t, format!("{n} read beat(s) never returned"));
        }
    }

    /// The shadow's value of a byte (None = never written): for the benches' own expectations.
    pub fn shadow(&self, word: u32, lane: usize) -> Option<u8> {
        let c = self.mem.get(&word)?;
        (c.known >> lane & 1 == 1).then_some(c.data[lane])
    }

    #[allow(clippy::needless_range_loop)]
    pub fn step(&mut self, s: &Snap) {
        let (t, i, o) = (s.t_ps, &s.i, &s.o);
        // ---- the previous clock against this one
        if let Some(p) = self.prev {
            let (pi, po) = (&p.i, &p.o);
            if (pi.read || pi.write) && !po.ready {
                let same = i.read == pi.read && i.write == pi.write && i.address == pi.address && i.burstcount == pi.burstcount && i.byteenable == pi.byteenable && (!pi.write || i.writedata == pi.writedata);
                if !same {
                    self.v(AvlRule::Hold, t, "a request presented while amm_ready was low changed (or was withdrawn)".into());
                }
            }
            if po.early_ready != o.ready {
                self.v(AvlRule::Early, t, format!("amm_early_ready was {} in the previous clock but amm_ready is {}", po.early_ready as u8, o.ready as u8));
            }
        }
        // ---- calibration
        if !o.cal && o.ready {
            self.v(AvlRule::Cal, t, "amm_ready high while local_cal_success is low".into());
        }
        if o.cal && o.cal_fail {
            self.v(AvlRule::CalExcl, t, "local_cal_success and local_cal_fail both high".into());
        }
        // ---- beginbursttransfer: only in the first clock of a burst
        let presenting = i.read || i.write;
        let start_beat = presenting && self.wcur.is_none();
        if i.bbt && !(start_beat && !self.cmd_wait) {
            self.v(AvlRule::Bbt, t, "amm_beginbursttransfer high outside the first clock of a burst".into());
        }
        // ---- read data (before this clock's command is queued: the first readdatavalid is at least one clock after the acceptance)
        if o.readdatavalid {
            self.r_beat(t, o);
        }
        // ---- the command
        let was_burst = self.wcur.is_some();
        if presenting && o.ready {
            if i.write {
                self.w_beat(t, i);
            } else {
                self.r_cmd(t, i);
            }
        }
        self.cmd_wait = presenting && !o.ready && !was_burst;
        self.prev = Some(*s);
    }

    fn start_checks(&mut self, t: u64, i: &AvlIn) {
        if i.burstcount == 0 {
            self.v(AvlRule::Bcnt, t, "burstcount 0".into());
        }
        if !self.cfg.dm && i.address & 1 == 1 {
            self.v(AvlRule::Align, t, format!("odd word address {:#x} without data masking", i.address));
        }
    }

    #[allow(clippy::needless_range_loop)]
    fn w_beat(&mut self, t: u64, i: &AvlIn) {
        if i.read {
            self.v(AvlRule::Rw, t, "amm_read and amm_write both high".into());
        }
        let be = i.byteenable;
        if !self.cfg.dm && be != ALL_LANES {
            self.v(AvlRule::Dm, t, format!("byteenable {be:#010x} without data masking"));
        }
        if be != 0 && (be >> be.trailing_zeros()) & (be >> be.trailing_zeros()).wrapping_add(1) != 0 {
            self.v(AvlRule::BeAdj, t, format!("byteenable {be:#010x} is not contiguous"));
        }
        let (addr, left) = match self.wcur {
            Some(x) => x,
            None => {
                self.start_checks(t, i);
                self.writes += 1;
                (i.address & ADDR_MASK, burst_of(i.burstcount))
            }
        };
        let c = self.mem.entry(addr).or_insert_with(Cell::new);
        for l in 0..BEAT {
            if be >> l & 1 == 1 {
                c.data[l] = i.writedata[l];
                c.known |= 1 << l;
                c.alt[l] = None;
            } else if c.known >> l & 1 == 1 {
                c.alt[l] = Some(i.writedata[l]);
            }
        }
        self.wcur = if left <= 1 { None } else { Some(((addr + 1) & ADDR_MASK, left - 1)) };
    }

    fn r_cmd(&mut self, t: u64, i: &AvlIn) {
        if self.wcur.is_some() {
            self.v(AvlRule::Wrb, t, "amm_read inside a write burst".into());
        }
        self.start_checks(t, i);
        self.reads += 1;
        let (addr, n) = (i.address & ADDR_MASK, burst_of(i.burstcount));
        let cells = (0..n).map(|k| self.mem.get(&((addr + k) & ADDR_MASK)).cloned()).collect();
        self.pend.push_back(RB { addr, cells, k: 0 });
    }

    /// The lanes of `got` where a known byte of `c` differs.
    fn diff_lanes(c: &Option<Cell>, got: &[u8; BEAT]) -> Vec<usize> {
        match c {
            Some(c) => (0..BEAT).filter(|&l| c.known >> l & 1 == 1 && c.data[l] != got[l]).collect(),
            None => vec![],
        }
    }

    #[allow(clippy::needless_range_loop)]
    fn r_beat(&mut self, t: u64, o: &AvlOut) {
        let Some(rb) = self.pend.front() else {
            self.v(AvlRule::Rval, t, "amm_readdatavalid with no read pending".into());
            return;
        };
        self.beats_checked += 1;
        let (k, n, word) = (rb.k, rb.cells.len(), rb.addr.wrapping_add(rb.k as u32));
        let exp = rb.cells[k].clone();
        let bad = Self::diff_lanes(&exp, &o.readdata);
        if bad.is_empty() {
            // a clean read proves that no write corrupted these lanes: what they would have held no longer matters
            if let Some(e) = &exp
                && let Some(live) = self.mem.get_mut(&((word) & ADDR_MASK))
            {
                for l in 0..BEAT {
                    if e.known >> l & 1 == 1 && live.alt[l] == e.alt[l] {
                        live.alt[l] = None;
                    }
                }
            }
        } else {
            let e = exp.as_ref().unwrap();
            // hypotheses, each with the number of lanes in which what it predicts differs from the shadow
            let mut hyps: Vec<(AvlRule, usize)> = vec![];
            let whole = |x: &Cell| x.known == ALL_LANES && (0..BEAT).all(|l| x.data[l] == o.readdata[l]);
            let differ = |x: &Cell| (0..BEAT).filter(|&l| x.known >> l & 1 == 1 && e.known >> l & 1 == 1 && x.data[l] != e.data[l]).count();
            for b in self.pend.iter().skip(1).filter(|b| b.cells.len() == n) {
                if let Some(x) = &b.cells[k]
                    && whole(x)
                {
                    hyps.push((AvlRule::Ord, differ(x)));
                }
            }
            if self.last_done.len() == n
                && let Some(x) = &self.last_done[k]
                && whole(x)
            {
                hyps.push((AvlRule::Ord, differ(x)));
            }
            let (mut d, mut fits) = (0, true);
            for l in 0..BEAT {
                if e.known >> l & 1 == 1 {
                    let h = e.alt[l].unwrap_or(e.data[l]);
                    d += (h != e.data[l]) as usize;
                    fits &= h == o.readdata[l];
                }
            }
            if fits && d > 0 {
                hyps.push((AvlRule::Be, d));
            }
            let (mut rule, mut ambiguous) = (None, None);
            for &(r, d) in &hyps {
                if d >= 2 {
                    if !self.proven.contains(&r) {
                        self.proven.push(r);
                    }
                    rule = Some(r);
                    break;
                } else if self.proven.contains(&r) {
                    rule = Some(r);
                    break;
                } else if ambiguous.is_none() {
                    ambiguous = Some(r);
                }
            }
            let rule = rule.unwrap_or(AvlRule::Data);
            let lane = bad[0];
            let what = format!("readdata lane {lane} of beat {} is {:#04x}, the shadow has {:#04x}", k + 1, o.readdata[lane], e.data[lane]);
            let n0 = self.violations.len();
            self.v(rule, t, what);
            if let Some(r) = ambiguous
                && self.violations.len() > n0
            {
                self.ambig.push((n0, r));
            }
            // newly proven rules take over the ambiguous reports made before
            let proven = self.proven.clone();
            let mut keep = vec![];
            for (ix, r) in std::mem::take(&mut self.ambig) {
                if proven.contains(&r) {
                    self.violations[ix].rule = r;
                } else {
                    keep.push((ix, r));
                }
            }
            self.ambig = keep;
        }
        let rb = self.pend.front_mut().unwrap();
        rb.k += 1;
        if rb.k == n {
            let rb = self.pend.pop_front().unwrap();
            self.last_done = rb.cells;
        }
    }
}
