// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The port monitor of the Agilex 5 / Agilex 7 M-Series EMIF user port: sampled every user clock on the AXI4 pins, with its OWN shadow (memory with the provenance of
//! every byte, outstanding bursts, exclusive monitors) that never reads the shell. A violation names exactly one rule (`rules.rs`); a data mismatch is attributed by the
//! hypothesis it fits (same-ID reorder, FIXED / WRAP executed as INCR) and otherwise by the provenance of the byte (masked lane of a strobed write, bytes of a burst that
//! was not to be executed, plain data).
//!
//! `step` takes the master's inputs and the shell's outputs of the same clock: a handshake happens when the valid and the ready of that clock are both high.

use crate::rules::Rule;
use crate::{AxiIn, AxiOut, BEAT, Cfg, EXOKAY, FIXED, Family, INCR, OKAY, SLVERR, WRAP, beat_addrs, lanes};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug)]
pub struct Snap {
    pub t_ps: u64,
    pub i: AxiIn,
    pub o: AxiOut,
}

#[derive(Clone, Debug)]
pub struct Violation {
    pub rule: Rule,
    pub t_ps: u64,
    pub what: String,
}

struct Cell {
    data: [u8; BEAT],
    known: u32,
    /// Per lane: the values the lane would hold had a write that left it masked (STRB-1) or was not to be executed (BURST-1, EXCL-2) been performed, with the rule that
    /// value is attributed to. Cleared by the next executed write of the lane.
    alts: [Vec<(u8, Rule)>; BEAT],
}

impl Cell {
    fn new() -> Cell {
        Cell { data: [0; BEAT], known: 0, alts: std::array::from_fn(|_| Vec::new()) }
    }
}

struct WB {
    id: u32,
    addrs: Vec<u64>,
    size: u8,
    k: usize,
    expect: u8,
    skip: Option<Rule>,
    /// The rule a wrong response code is attributed to.
    resp_rule: Rule,
}

struct RB {
    id: u32,
    burst: u8,
    addr: u64,
    len: u8,
    size: u8,
    addrs: Vec<u64>,
    k: usize,
    expect: u8,
    resp_rule: Rule,
    reserved: bool,
}

pub struct Monitor {
    pub cfg: Cfg,
    pub violations: Vec<Violation>,
    /// Rules whose violations are not recorded (a directed scenario that drives a master-rule violation on purpose).
    pub allow: Vec<Rule>,
    pub allowed: u64,
    pub beats_checked: u64,
    pub reads: u64,
    pub writes: u64,
    mem: HashMap<u64, Cell>,
    wbs: VecDeque<WB>,
    wbeats: VecDeque<([u8; BEAT], u32, bool)>,
    exp_b: Vec<(u32, u8, Rule)>,
    rbs: Vec<RB>,
    mon: Vec<(u32, u64, u64)>,
    /// The most recently completed read burst per ID: (beat addresses, size).
    done_ids: HashMap<u32, (Vec<u64>, u8)>,
    w_ids: std::collections::HashSet<u32>,
    prev: Option<Snap>,
    /// Rules whose alternative values explained a mismatch of at least two lanes at once (so the data cannot be a single-lane corruption).
    proven: Vec<Rule>,
    /// Mismatches reported as plain data that a single-lane alternative of the rule also explains: (index into `violations`, rule). Re-attributed once the rule is proven.
    ambig: Vec<(usize, Rule)>,
}

fn rng(addrs: &[u64], size: u8) -> (u64, u64) {
    let sz = 1u64 << size.min(6);
    let lo = addrs.iter().copied().min().unwrap_or(0);
    let hi = addrs.iter().copied().max().unwrap_or(0);
    (lo / sz * sz, hi / sz * sz + sz)
}

impl Monitor {
    pub fn new(cfg: Cfg) -> Monitor {
        Monitor { cfg, violations: vec![], allow: vec![], allowed: 0, beats_checked: 0, reads: 0, writes: 0, mem: HashMap::new(), wbs: VecDeque::new(), wbeats: VecDeque::new(), exp_b: vec![], rbs: vec![], mon: vec![], done_ids: HashMap::new(), w_ids: Default::default(), prev: None, proven: vec![], ambig: vec![] }
    }

    fn v(&mut self, rule: Rule, t: u64, what: String) {
        if !rule.applies(self.cfg.family) {
            panic!("monitor reported {rule:?} which does not exist for {:?}", self.cfg.family);
        }
        if self.allow.contains(&rule) {
            self.allowed += 1;
            return;
        }
        if self.violations.len() < 2000 {
            self.violations.push(Violation { rule, t_ps: t, what });
        }
    }

    pub fn rules_hit(&self) -> Vec<Rule> {
        let mut r: Vec<Rule> = self.violations.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    pub fn ids_hit(&self) -> Vec<String> {
        self.rules_hit().iter().map(|r| r.id(self.cfg.family)).collect()
    }

    /// Bursts still waiting for a response.
    pub fn outstanding(&self) -> usize {
        self.exp_b.len() + self.rbs.len() + self.wbs.len()
    }

    /// End of run: every write burst was answered exactly once (`WRESP-1`).
    pub fn finish(&mut self, t: u64) {
        if !self.exp_b.is_empty() {
            let n = self.exp_b.len();
            self.v(Rule::Wresp, t, format!("{n} write burst(s) never answered"));
        }
    }

    fn addr_rules(&mut self, t: u64, write: bool, i: &AxiIn) {
        let (id, addr, len, size, burst, qos, user) = if write { (i.awid, i.awaddr, i.awlen, i.awsize, i.awburst, i.awqos, i.awuser) } else { (i.arid, i.araddr, i.arlen, i.arsize, i.arburst, i.arqos, i.aruser) };
        let ch = if write { "aw" } else { "ar" };
        let fam = self.cfg.family;
        let sz = 1u64 << size.min(7);
        if fam == Family::Agx5 && addr % BEAT as u64 != 0 {
            self.v(Rule::Align, t, format!("{ch}addr {addr:#x} id {id} is not a multiple of 32"));
        }
        if fam == Family::Agx5 && !write && !self.cfg.narrow_read && size < 5 {
            self.v(Rule::Narrow, t, format!("narrow read arsize {size} id {id}"));
        }
        let reserved_bt = match fam {
            Family::Agx5 => burst == 3,
            Family::Agx7M => burst == 0 || burst == 3,
        };
        if reserved_bt {
            self.v(Rule::Btype, t, format!("{ch}burst {burst} id {id}"));
        }
        let bad_size = match fam {
            Family::Agx5 => size > 5,
            Family::Agx7M => size != 5,
        };
        if bad_size {
            self.v(Rule::Size, t, format!("{ch}size {size} id {id}"));
        }
        if burst == INCR {
            let end = addr / sz * sz + (len as u64 + 1) * sz - 1;
            if addr / 4096 != end / 4096 {
                self.v(Rule::Cross4k, t, format!("{ch} INCR {addr:#x} len {len} size {size} crosses 4 KB"));
            }
        }
        if burst == WRAP && (!matches!(len + 1, 2 | 4 | 8 | 16) || addr % sz != 0) {
            self.v(Rule::Wraplen, t, format!("{ch} WRAP {addr:#x} len {len} size {size}"));
        }
        if fam == Family::Agx7M {
            if qos > 3 {
                self.v(Rule::Qos, t, format!("{ch}qos {qos}"));
            }
            let bad = if write { user & 0x3ffc != 0 } else { user & 0x3ffe != 0 };
            if bad {
                self.v(Rule::User, t, format!("{ch}user {user:#x}"));
            }
        }
    }

    fn reserved(&self, burst: u8) -> bool {
        match self.cfg.family {
            Family::Agx5 => burst == 3,
            Family::Agx7M => burst == 0 || burst == 3,
        }
    }

    fn cell(&mut self, beat: u64) -> &mut Cell {
        self.mem.entry(beat).or_insert_with(Cell::new)
    }

    #[allow(clippy::needless_range_loop)]
    pub fn step(&mut self, s: &Snap) {
        let (t, i, o) = (s.t_ps, &s.i, &s.o);
        let fam = self.cfg.family;
        // ---- handshake stability (master) and held responses (shell)
        if let Some(p) = self.prev {
            let (pi, po) = (&p.i, &p.o);
            let aw = |x: &AxiIn| (x.awid, x.awaddr, x.awlen, x.awsize, x.awburst, x.awlock, x.awqos, x.awuser);
            let ar = |x: &AxiIn| (x.arid, x.araddr, x.arlen, x.arsize, x.arburst, x.arlock, x.arqos, x.aruser);
            let w = |x: &AxiIn| (x.wdata, x.wstrb, x.wlast);
            if (pi.awvalid && !po.awready && (!i.awvalid || aw(pi) != aw(i)))
                || (pi.wvalid && !po.wready && (!i.wvalid || w(pi) != w(i)))
                || (pi.arvalid && !po.arready && (!i.arvalid || ar(pi) != ar(i)))
            {
                self.v(Rule::Hsk, t, "valid withdrawn or payload changed before ready".into());
            }
            if po.bvalid && !pi.bready && (!o.bvalid || o.bid != po.bid || o.bresp != po.bresp) {
                self.v(Rule::Hold, t, "bvalid dropped or B payload changed before bready".into());
            }
            if po.rvalid && !pi.rready && (!o.rvalid || o.rid != po.rid || o.rdata != po.rdata || o.rresp != po.rresp || o.rlast != po.rlast) {
                self.v(Rule::Hold, t, "rvalid dropped or R payload changed before rready".into());
            }
        }
        // ---- calibration
        if !o.cal && (o.awready || o.wready || o.arready) {
            self.v(Rule::Cal, t, "ready asserted while reset_n says calibration is incomplete".into());
        }
        // ---- B
        if o.bvalid {
            if self.exp_b.iter().any(|e| e.0 == o.bid) {
                if i.bready {
                    let p = self.exp_b.iter().position(|e| e.0 == o.bid).unwrap();
                    let (_, expect, rule) = self.exp_b.remove(p);
                    if o.bresp != expect {
                        self.v(rule, t, format!("bresp {} want {expect}", o.bresp));
                    }
                }
            } else if self.wbs.iter().any(|b| b.id == o.bid) || (i.awvalid && o.awready && i.awid == o.bid) {
                self.v(Rule::Wresp, t, format!("bvalid (bid {}) before the burst's last W beat was accepted", o.bid));
            } else {
                if i.bready && !self.exp_b.is_empty() {
                    // taken for the oldest burst's response, so a wrong ID does not also count as a missing response
                    self.exp_b.remove(0);
                }
                if self.w_ids.contains(&o.bid) {
                    self.v(Rule::Wresp, t, format!("a second response for bid {}", o.bid));
                } else {
                    self.v(Rule::Id, t, format!("bid {} is no write ID ever used", o.bid));
                }
            }
        }
        // ---- R
        if o.rvalid && i.rready {
            self.r_beat(t, o);
        }
        // ---- AW
        if i.awvalid && o.awready {
            self.addr_rules(t, true, i);
            self.writes += 1;
            self.w_ids.insert(i.awid);
            let reserved = self.reserved(i.awburst);
            // (a reserved burst is not executed: the INCR walk is what a shell that executed it anyway would touch)
            let addrs = beat_addrs(i.awaddr, i.awlen, i.awsize, if reserved { INCR } else { i.awburst });
            let (mut expect, mut skip, mut resp_rule) = (OKAY, None, Rule::Resp);
            if reserved {
                expect = SLVERR;
                skip = Some(Rule::Burst);
                resp_rule = Rule::Burst;
            } else if fam == Family::Agx7M {
                let (lo, hi) = rng(&addrs, i.awsize);
                if i.awlock & 1 == 1 {
                    let hit = self.mon.iter().any(|&(id, l, h)| id == i.awid && l == lo && h == hi);
                    resp_rule = Rule::Excl1;
                    if hit {
                        expect = EXOKAY;
                        self.mon.retain(|&(_, l, h)| h <= lo || l >= hi);
                    } else {
                        skip = Some(Rule::Excl2);
                    }
                } else {
                    self.mon.retain(|&(_, l, h)| h <= lo || l >= hi);
                }
            }
            self.wbs.push_back(WB { id: i.awid, addrs, size: i.awsize, k: 0, expect, skip, resp_rule });
        }
        // ---- W
        if i.wvalid && o.wready {
            self.wbeats.push_back((i.wdata, i.wstrb, i.wlast));
        }
        while !self.wbs.is_empty() && !self.wbeats.is_empty() {
            let (data, strb, last) = self.wbeats.pop_front().unwrap();
            let (k, n, a, size, skip) = {
                let b = self.wbs.front().unwrap();
                (b.k, b.addrs.len(), b.addrs[b.k], b.size, b.skip)
            };
            if last != (k + 1 == n) {
                self.v(Rule::Wlast, t, format!("wlast {last} on beat {} of {n}", k + 1));
            }
            let (lo, hi) = lanes(a, size, k);
            let _ = (lo, hi);
            let beat = a / BEAT as u64;
            let c = self.cell(beat);
            for l in 0..BEAT {
                let on = strb >> l & 1 == 1;
                match (on, skip) {
                    (true, None) => {
                        c.data[l] = data[l];
                        c.known |= 1 << l;
                        c.alts[l].clear();
                    }
                    (true, Some(r)) => {
                        if c.known >> l & 1 == 1 {
                            c.alts[l].push((data[l], r));
                        }
                    }
                    (false, _) => {
                        if c.known >> l & 1 == 1 && skip.is_none() {
                            c.alts[l].push((data[l], Rule::Strb));
                        }
                    }
                }
            }
            let b = self.wbs.front_mut().unwrap();
            b.k += 1;
            if b.k == n {
                let b = self.wbs.pop_front().unwrap();
                self.exp_b.push((b.id, b.expect, b.resp_rule));
            }
        }
        // ---- AR
        if i.arvalid && o.arready {
            self.addr_rules(t, false, i);
            self.reads += 1;
            let reserved = self.reserved(i.arburst);
            let addrs = beat_addrs(i.araddr, i.arlen, i.arsize, i.arburst);
            let (mut expect, mut resp_rule) = (OKAY, Rule::Resp);
            if reserved {
                expect = SLVERR;
                resp_rule = Rule::Burst;
            } else if fam == Family::Agx7M && i.arlock & 1 == 1 {
                let (lo, hi) = rng(&addrs, i.arsize);
                self.mon.retain(|&(id, _, _)| id != i.arid);
                self.mon.push((i.arid, lo, hi));
                expect = EXOKAY;
                resp_rule = Rule::Excl1;
            }
            self.rbs.push(RB { id: i.arid, burst: i.arburst, addr: i.araddr, len: i.arlen, size: i.arsize, addrs, k: 0, expect, resp_rule, reserved });
        }
        self.prev = Some(*s);
    }

    /// The bytes of `beat` (a beat index) in lanes `lo..hi` against `got`: Some(first mismatching lane) when a known byte differs.
    fn cmp(&self, beat: u64, lo: usize, hi: usize, got: &[u8; BEAT]) -> Option<usize> {
        let c = self.mem.get(&beat)?;
        (lo..hi).find(|&l| c.known >> l & 1 == 1 && c.data[l] != got[l])
    }

    fn r_beat(&mut self, t: u64, o: &AxiOut) {
        let Some(p) = self.rbs.iter().position(|b| b.id == o.rid) else {
            self.v(Rule::Id, t, format!("rid {} is no outstanding read ID", o.rid));
            return;
        };
        let (k, n, a, size, burst, addr, len, reserved, expect, resp_rule) = {
            let b = &self.rbs[p];
            (b.k, b.addrs.len(), b.addrs[b.k], b.size, b.burst, b.addr, b.len, b.reserved, b.expect, b.resp_rule)
        };
        self.beats_checked += 1;
        if o.rlast != (k + 1 == n) {
            self.v(Rule::Last, t, format!("rlast {} on beat {} of {n}", o.rlast, k + 1));
        }
        if o.rresp != expect {
            self.v(resp_rule, t, format!("rresp {} want {expect} (beat {})", o.rresp, k + 1));
        } else if !reserved {
            let (lo, hi) = lanes(a, size, k);
            let mismatch = self.cmp(a / BEAT as u64, lo, hi, &o.rdata);
            if mismatch.is_none()
                && let Some(c) = self.mem.get_mut(&(a / BEAT as u64))
            {
                // a clean read proves that no write corrupted these lanes: what they would have held no longer matters
                for alt in &mut c.alts[lo..hi] {
                    alt.clear();
                }
            }
            if let Some(bad) = mismatch {
                let id = self.rbs[p].id;
                // Hypotheses that explain the beat, in priority order, each with the number of lanes of the transfer in which what it predicts differs from the shadow:
                // FIXED / WRAP executed as INCR, same-ID reorder, and (per rule) the value a masked / not-to-be-executed write would have left. A hypothesis is a statement
                // about the WHOLE beat, so it must fit every lane the transfer reads. It is firm when it explains at least two lanes (a single corrupted lane cannot be
                // that), and ambiguous when the one mismatching lane is all it explains: that is plain data until the rule is proven elsewhere in the run.
                let mut hyps: Vec<(Rule, usize)> = vec![];
                let other_beat = |s: &Monitor, a2: u64, l2: usize, h2: usize| -> Option<usize> {
                    let (x, c) = (s.mem.get(&(a2 / BEAT as u64))?, s.mem.get(&(a / BEAT as u64))?);
                    (s.known_all(a2 / BEAT as u64, l2, h2) && s.cmp(a2 / BEAT as u64, l2, h2, &o.rdata).is_none()).then(|| (lo..hi).filter(|&l| x.known >> l & 1 == 1 && c.known >> l & 1 == 1 && x.data[l] != c.data[l]).count())
                };
                if burst == FIXED || burst == WRAP {
                    let alt = beat_addrs(addr, len, size, INCR);
                    let a3 = alt[k];
                    let (l3, h3) = lanes(a3, size, k);
                    if let Some(d) = other_beat(self, a3, l3, h3) {
                        hyps.push((if burst == FIXED { Rule::Fixed } else { Rule::Wrap }, d));
                    }
                }
                if let Some(q) = self.rbs.iter().skip(p + 1).position(|b| b.id == id && b.addrs.len() == n && !b.reserved) {
                    let b2 = &self.rbs[p + 1 + q];
                    let a2 = b2.addrs[k];
                    let (l2, h2) = lanes(a2, b2.size, k);
                    if let Some(d) = other_beat(self, a2, l2, h2) {
                        hyps.push((Rule::Ord, d));
                    }
                }
                if let Some((pa, psz)) = self.done_ids.get(&id)
                    && pa.len() == n
                {
                    let a2 = pa[k];
                    let (l2, h2) = lanes(a2, *psz, k);
                    if let Some(d) = other_beat(self, a2, l2, h2) {
                        hyps.push((Rule::Ord, d));
                    }
                }
                let c = &self.mem[&(a / BEAT as u64)];
                let mut seen: Vec<Rule> = vec![];
                for x in c.alts[bad].iter().rev() {
                    if seen.contains(&x.1) {
                        continue;
                    }
                    seen.push(x.1);
                    let (mut differ, mut fits) = (0, true);
                    for l in lo..hi {
                        if c.known >> l & 1 == 0 {
                            continue;
                        }
                        let h = c.alts[l].iter().rev().find(|y| y.1 == x.1).map_or(c.data[l], |y| y.0);
                        differ += (h != c.data[l]) as usize;
                        fits &= h == o.rdata[l];
                    }
                    if fits && differ > 0 {
                        hyps.push((x.1, differ));
                    }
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
                let rule = rule.unwrap_or(Rule::Data);
                let what = format!("rdata lane {bad} at {a:#x} id {id} beat {} is {:#04x}, the shadow has {:#04x}", k + 1, o.rdata[bad], c.data[bad]);
                let n0 = self.violations.len();
                self.v(rule, t, what);
                if let Some(r) = ambiguous
                    && self.violations.len() > n0
                {
                    self.ambig.push((n0, r));
                }
                {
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
            }
        }
        let b = &mut self.rbs[p];
        b.k += 1;
        if b.k == n {
            let b = self.rbs.remove(p);
            self.done_ids.insert(b.id, (b.addrs, b.size));
        }
    }

    fn known_all(&self, beat: u64, lo: usize, hi: usize) -> bool {
        self.mem.get(&beat).is_some_and(|c| (lo..hi).all(|l| c.known >> l & 1 == 1))
    }

    /// The shadow's value of a byte (None = never written): for the benches' own expectations.
    pub fn shadow(&self, addr: u64) -> Option<u8> {
        let c = self.mem.get(&(addr / BEAT as u64))?;
        let l = (addr % BEAT as u64) as usize;
        (c.known >> l & 1 == 1).then_some(c.data[l])
    }
}
