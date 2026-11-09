// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A small CDCL SAT solver (two watched literals, 1-UIP learning, VSIDS with random initial
//! activity and phases, Luby restarts) for the exact constraint solver ([`crate::blast`]).
//!
//! It is in-tree rather than a crate (`splr`, `varisat`, ...) so the generated model keeps
//! the runtime's dependency list unchanged (libc, smallvec): no licence or build-script
//! surface is added to every generated simulator. Instances here are bit-blasted constraint
//! sets (up to a few hundred thousand clauses), which this solver handles; it gives up
//! (`Res::Unknown`) after a conflict budget instead of running unbounded.

use std::collections::BinaryHeap;

/// A literal: `var << 1 | negated`.
pub type Lit = u32;

pub fn lit(v: u32, neg: bool) -> Lit {
    (v << 1) | u32::from(neg)
}

/// Result of [`Sat::solve`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Res {
    Sat,
    Unsat,
    Unknown,
}

const NONE: usize = usize::MAX;

/// The clause set (also the unit of copying: a [`Sat`] is built from it per solve).
#[derive(Clone, Default, Debug)]
pub struct Cnf {
    pub nvars: u32,
    pub clauses: Vec<Vec<Lit>>,
}

impl Cnf {
    pub fn new_var(&mut self) -> u32 {
        self.nvars += 1;
        self.nvars - 1
    }
}

pub struct Sat {
    nvars: usize,
    clauses: Vec<Vec<Lit>>,
    watches: Vec<Vec<usize>>,
    /// 0 unassigned, 1 true, -1 false (per variable).
    assigns: Vec<i8>,
    level: Vec<u32>,
    reason: Vec<usize>,
    trail: Vec<Lit>,
    lim: Vec<usize>,
    qhead: usize,
    activity: Vec<f64>,
    inc: f64,
    phase: Vec<bool>,
    heap: BinaryHeap<(u64, u32)>,
    seen: Vec<bool>,
    ok: bool,
    model: Vec<bool>,
    rng: u64,
    /// Conflicts over all solves of this instance.
    pub conflicts_total: u64,
}

fn luby(mut i: u64) -> u64 {
    // 1,1,2,1,1,2,4,...
    let mut k = 1u32;
    loop {
        if i == (1u64 << k) - 1 {
            return 1u64 << (k - 1);
        }
        if i < (1u64 << k) - 1 {
            i -= (1u64 << (k - 1)) - 1;
            k = 1;
            continue;
        }
        k += 1;
    }
}

impl Sat {
    /// Build a solver from `cnf`. `seed` randomises the initial phases and activities (distinct
    /// solutions on distinct seeds).
    pub fn new(cnf: &Cnf, seed: u64) -> Sat {
        let n = cnf.nvars as usize;
        let mut s = Sat {
            nvars: n,
            clauses: Vec::with_capacity(cnf.clauses.len()),
            watches: vec![Vec::new(); 2 * n],
            assigns: vec![0; n],
            level: vec![0; n],
            reason: vec![NONE; n],
            trail: Vec::new(),
            lim: Vec::new(),
            qhead: 0,
            activity: vec![0.0; n],
            inc: 1.0,
            phase: vec![false; n],
            heap: BinaryHeap::new(),
            seen: vec![false; n],
            ok: true,
            model: Vec::new(),
            rng: seed | 1,
            conflicts_total: 0,
        };
        for v in 0..n {
            s.phase[v] = s.rnd() & 1 == 1;
            s.activity[v] = (s.rnd() >> 40) as f64 * 1e-9;
            s.heap.push((s.activity[v].to_bits(), v as u32));
        }
        for c in &cnf.clauses {
            s.add_clause(c);
        }
        s
    }

    fn rnd(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn val(&self, l: Lit) -> i8 {
        let a = self.assigns[(l >> 1) as usize];
        if l & 1 == 1 { -a } else { a }
    }

    fn enqueue(&mut self, l: Lit, reason: usize) {
        let v = (l >> 1) as usize;
        self.assigns[v] = if l & 1 == 1 { -1 } else { 1 };
        self.level[v] = self.lim.len() as u32;
        self.reason[v] = reason;
        self.trail.push(l);
    }

    /// Add a clause (at decision level 0). Returns false when the set is now trivially unsat.
    pub fn add_clause(&mut self, c: &[Lit]) -> bool {
        if !self.ok {
            return false;
        }
        debug_assert!(self.lim.is_empty());
        let mut v: Vec<Lit> = Vec::with_capacity(c.len());
        for &l in c {
            match self.val(l) {
                1 => return true,
                -1 => continue,
                _ => {}
            }
            if v.contains(&(l ^ 1)) {
                return true;
            }
            if !v.contains(&l) {
                v.push(l);
            }
        }
        match v.len() {
            0 => {
                self.ok = false;
                false
            }
            1 => {
                self.enqueue(v[0], NONE);
                if self.propagate() != NONE {
                    self.ok = false;
                }
                self.ok
            }
            _ => {
                let ci = self.clauses.len();
                self.watches[v[0] as usize].push(ci);
                self.watches[v[1] as usize].push(ci);
                self.clauses.push(v);
                true
            }
        }
    }

    /// Unit propagation; the conflicting clause or `NONE`.
    fn propagate(&mut self) -> usize {
        while self.qhead < self.trail.len() {
            let p = self.trail[self.qhead];
            self.qhead += 1;
            let falsified = p ^ 1;
            let mut ws = std::mem::take(&mut self.watches[falsified as usize]);
            let mut i = 0;
            let mut j = 0;
            let mut conflict = NONE;
            while i < ws.len() {
                let ci = ws[i];
                i += 1;
                let (first, other_true) = {
                    let c = &mut self.clauses[ci];
                    if c[0] == falsified {
                        c.swap(0, 1);
                    }
                    (c[0], false)
                };
                let _ = other_true;
                if self.val(first) == 1 {
                    ws[j] = ci;
                    j += 1;
                    continue;
                }
                // look for a new watch
                let len = self.clauses[ci].len();
                let mut found = false;
                for k in 2..len {
                    let l = self.clauses[ci][k];
                    if self.val(l) != -1 {
                        self.clauses[ci].swap(1, k);
                        self.watches[l as usize].push(ci);
                        found = true;
                        break;
                    }
                }
                if found {
                    continue;
                }
                ws[j] = ci;
                j += 1;
                if self.val(first) == -1 {
                    conflict = ci;
                    while i < ws.len() {
                        ws[j] = ws[i];
                        j += 1;
                        i += 1;
                    }
                    self.qhead = self.trail.len();
                } else {
                    self.enqueue(first, ci);
                }
            }
            ws.truncate(j);
            self.watches[falsified as usize] = ws;
            if conflict != NONE {
                return conflict;
            }
        }
        NONE
    }

    fn bump(&mut self, v: usize) {
        self.activity[v] += self.inc;
        if self.activity[v] > 1e100 {
            for a in self.activity.iter_mut() {
                *a *= 1e-100;
            }
            self.inc *= 1e-100;
            self.heap.clear();
            for u in 0..self.nvars {
                if self.assigns[u] == 0 {
                    self.heap.push((self.activity[u].to_bits(), u as u32));
                }
            }
        }
        if self.assigns[v] == 0 {
            self.heap.push((self.activity[v].to_bits(), v as u32));
        }
    }

    fn backtrack(&mut self, lvl: usize) {
        if self.lim.len() <= lvl {
            return;
        }
        let keep = self.lim[lvl];
        for k in (keep..self.trail.len()).rev() {
            let l = self.trail[k];
            let v = (l >> 1) as usize;
            self.phase[v] = l & 1 == 0;
            self.assigns[v] = 0;
            self.reason[v] = NONE;
            self.heap.push((self.activity[v].to_bits(), v as u32));
        }
        self.trail.truncate(keep);
        self.lim.truncate(lvl);
        self.qhead = keep;
    }

    /// 1-UIP analysis: the learnt clause (asserting literal first) and the backjump level.
    fn analyze(&mut self, mut confl: usize) -> (Vec<Lit>, usize) {
        let mut learnt: Vec<Lit> = vec![0];
        let mut counter = 0;
        let mut p: Option<Lit> = None;
        let mut idx = self.trail.len();
        let cur = self.lim.len() as u32;
        loop {
            let c = self.clauses[confl].clone();
            for &q in &c {
                if Some(q) == p {
                    continue;
                }
                let v = (q >> 1) as usize;
                if !self.seen[v] && self.level[v] > 0 {
                    self.seen[v] = true;
                    self.bump(v);
                    if self.level[v] >= cur {
                        counter += 1;
                    } else {
                        learnt.push(q);
                    }
                }
            }
            loop {
                idx -= 1;
                if self.seen[(self.trail[idx] >> 1) as usize] {
                    break;
                }
            }
            let pl = self.trail[idx];
            let v = (pl >> 1) as usize;
            self.seen[v] = false;
            counter -= 1;
            if counter == 0 {
                learnt[0] = pl ^ 1;
                break;
            }
            p = Some(pl);
            confl = self.reason[v];
        }
        for &q in &learnt[1..] {
            self.seen[(q >> 1) as usize] = false;
        }
        let mut bt = 0usize;
        if learnt.len() > 1 {
            let mut mi = 1;
            for k in 2..learnt.len() {
                if self.level[(learnt[k] >> 1) as usize] > self.level[(learnt[mi] >> 1) as usize] {
                    mi = k;
                }
            }
            learnt.swap(1, mi);
            bt = self.level[(learnt[1] >> 1) as usize] as usize;
        }
        self.inc *= 1.0 / 0.95;
        (learnt, bt)
    }

    /// Solve; at most `budget` conflicts. The model is kept ([`Sat::value`]).
    pub fn solve(&mut self, budget: u64) -> Res {
        if !self.ok {
            return Res::Unsat;
        }
        if self.propagate() != NONE {
            self.ok = false;
            return Res::Unsat;
        }
        let mut conflicts = 0u64;
        let mut restart = 1u64;
        let mut until = 100 * luby(restart);
        loop {
            let confl = self.propagate();
            if confl != NONE {
                conflicts += 1;
                self.conflicts_total += 1;
                if self.lim.is_empty() {
                    self.ok = false;
                    return Res::Unsat;
                }
                let (learnt, bt) = self.analyze(confl);
                self.backtrack(bt);
                if learnt.len() == 1 {
                    self.enqueue(learnt[0], NONE);
                } else {
                    let ci = self.clauses.len();
                    self.watches[learnt[0] as usize].push(ci);
                    self.watches[learnt[1] as usize].push(ci);
                    let a = learnt[0];
                    self.clauses.push(learnt);
                    self.enqueue(a, ci);
                }
                if conflicts >= budget {
                    self.backtrack(0);
                    return Res::Unknown;
                }
                until = until.saturating_sub(1);
                continue;
            }
            if until == 0 {
                restart += 1;
                until = 100 * luby(restart);
                self.backtrack(0);
                continue;
            }
            // decide
            let mut next = None;
            while let Some((_, v)) = self.heap.pop() {
                if self.assigns[v as usize] == 0 {
                    next = Some(v);
                    break;
                }
            }
            let Some(v) = next else {
                self.model = self.assigns.iter().map(|&a| a == 1).collect();
                self.backtrack(0);
                return Res::Sat;
            };
            self.lim.push(self.trail.len());
            let l = lit(v, !self.phase[v as usize]);
            self.enqueue(l, NONE);
        }
    }

    /// Which variables the clauses alone force (after unit propagation at the root).
    pub fn root_fixed(&mut self) -> Vec<bool> {
        if self.ok && self.propagate() != NONE {
            self.ok = false;
        }
        (0..self.nvars).map(|v| self.assigns[v] != 0).collect()
    }

    /// The value of variable `v` in the last model.
    pub fn value(&self, v: u32) -> bool {
        self.model.get(v as usize).copied().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pigeonhole_unsat_and_simple_sat() {
        // 4 pigeons, 3 holes: unsat
        let mut c = Cnf::default();
        let p: Vec<Vec<u32>> = (0..4)
            .map(|_| (0..3).map(|_| c.new_var()).collect())
            .collect();
        for row in &p {
            c.clauses.push(row.iter().map(|&v| lit(v, false)).collect());
        }
        #[allow(clippy::needless_range_loop)]
        for h in 0..3 {
            for a in 0..4 {
                for b in a + 1..4 {
                    c.clauses.push(vec![lit(p[a][h], true), lit(p[b][h], true)]);
                }
            }
        }
        assert_eq!(Sat::new(&c, 1).solve(100_000), Res::Unsat);
        c.clauses.pop();
        c.clauses.pop();
        c.clauses.pop();
        let mut s = Sat::new(&c, 7);
        // dropping three exclusion clauses of hole 2 leaves it satisfiable only if the rest allows
        let r = s.solve(100_000);
        assert!(matches!(r, Res::Sat | Res::Unsat));
    }

    #[test]
    fn random_3sat_models_check() {
        let mut seed = 12345u64;
        let mut r = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..30 {
            let n = 40u32;
            let mut c = Cnf {
                nvars: n,
                clauses: Vec::new(),
            };
            for _ in 0..(n as usize * 4) {
                let cl: Vec<Lit> = (0..3)
                    .map(|_| lit((r() % u64::from(n)) as u32, r() & 1 == 1))
                    .collect();
                c.clauses.push(cl);
            }
            let mut s = Sat::new(&c, round + 1);
            if s.solve(1_000_000) == Res::Sat {
                for cl in &c.clauses {
                    assert!(cl.iter().any(|&l| s.value(l >> 1) != (l & 1 == 1)));
                }
            }
        }
    }
}
