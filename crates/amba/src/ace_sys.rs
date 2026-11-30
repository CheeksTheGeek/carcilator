// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A coherent ACE system model: an interconnect with a snoop filter, N fully coherent caching managers (ACE) and ACE-Lite I/O
//! managers, a memory, a random coherent-traffic generator and a golden coherence / data scoreboard. Every bus event is shown to
//! [`crate::ace::Checker`]; the model also reports every cache state change (`Ev::Trans`), so the exact state tables are checked.
//!
//! Scoreboard (independent of the checker): `golden` is the architecturally correct value of every word, updated at the instant a
//! store (or an uncached write) is ordered; every load, every line delivered to a cache and every ACE-Lite read is compared against it;
//! after every cycle the single-writer / multiple-reader invariant and "every valid copy equals the golden line" are verified on the
//! managers' real states (never on the directory).
//!
//! The model's snoop-response and state-update choices are a separate transcription of H D4 / D5 from the checker's tables on purpose.

use std::collections::{BTreeMap, VecDeque};

use crate::ace::*;
use crate::types::{INCR, Rng};

pub const LINE_BYTES: usize = 64;
pub const WORDS: usize = 8;
pub const BASE: u64 = 0x8000_0000;

type Line = [u64; WORDS];

/// A protocol bug to inject (once, after warm-up) so that the checks can be shown to catch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AceFault {
    /// A ReadUnique / ReadShared response ignores dirty snoop data and returns stale memory: caught by the data scoreboard.
    StaleData,
    /// A manager installs UniqueClean after a ReadShared that returned IsShared: rule ST-6 (and ST-10).
    IllegalState,
    /// The interconnect skips snooping one holder on a ReadUnique: single-writer scoreboard and rule ST-10.
    MissingSnoop,
    /// A manager never sends `RACK` for one read: rule ACK-4.
    MissingRack,
}

#[derive(Clone, Debug)]
pub struct AceSysCfg {
    pub n_cached: usize,
    pub n_lite: usize,
    pub n_lines: usize,
    pub seed: u64,
    pub fault: Option<AceFault>,
    /// Probability (percent) that an idle manager starts an operation in a cycle.
    pub issue_pct: u32,
}

impl AceSysCfg {
    pub fn new(n_cached: usize, n_lite: usize, n_lines: usize, seed: u64) -> Self {
        AceSysCfg { n_cached, n_lite, n_lines, seed, fault: None, issue_pct: 25 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AceStats {
    pub ops: u64,
    pub loads: u64,
    pub stores: u64,
    pub evicts: u64,
    pub snoops: u64,
    pub lost_cleanunique: u64,
    pub cycles: u64,
}

#[derive(Clone, Debug)]
struct Mgr {
    cached: bool,
    st: Vec<St>,
    data: Vec<Line>,
    /// (job id, line, write-type): the one outstanding transaction.
    busy: Option<(usize, usize, bool)>,
    next_id: u32,
    retry: Option<Retry>,
}

/// A request to send again after the previous attempt could not be completed: (kind, line, store intent).
type Retry = (Kind, usize, Option<(u8, Line)>);

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Queued,
    Snoop,
    Cd { beat: u32 },
    Respond,
    RBeats { beat: u32 },
    WaitAck,
    WbAccept,
    WbB,
    WbAck,
    Stuck,
}

#[derive(Clone, Debug)]
struct Job {
    mgr: usize,
    kind: Kind,
    line: usize,
    axi_id: u32,
    store: Option<(u8, Line)>,
    stage: Stage,
    wake: u64,
    targets: Vec<usize>,
    ti: usize,
    stop_early: bool,
    snoop_kind: Kind,
    pd_data: Option<Line>,
    any_data: Option<Line>,
    retained: bool,
    wu: bool,
    snap: Line,
    out_data: Line,
    is: bool,
    pd: bool,
    beats: u32,
    wb_data: Line,
    start: St,
    mem_snap: Line,
}

/// The ACE system.
pub struct AceSystem {
    cfg: AceSysCfg,
    pub now: u64,
    rng: Rng,
    pub ck: Checker,
    mem: Vec<Line>,
    golden: Vec<Line>,
    mgrs: Vec<Mgr>,
    sf: Vec<u32>,
    /// The snoop port of each manager carries one snoop at a time (responses and data follow the snoop order).
    port: Vec<Option<usize>>,
    lock: Vec<Option<usize>>,
    queue: Vec<VecDeque<usize>>,
    jobs: BTreeMap<usize, Job>,
    next_job: usize,
    token: u64,
    touched: Vec<usize>,
    fault_armed: bool,
    quiesce: bool,
    /// Data / coherence errors found by the scoreboard.
    pub errors: Vec<String>,
    pub stats: AceStats,
    /// Record every event as text in `log` (debugging aid).
    pub trace: bool,
    pub log: Vec<String>,
}

fn bit(m: usize) -> u32 {
    1 << m
}

impl AceSystem {
    pub fn new(cfg: AceSysCfg) -> Self {
        let n = cfg.n_cached + cfg.n_lite;
        let mut classes = vec![Class::Ace; cfg.n_cached];
        classes.extend(vec![Class::Lite; cfg.n_lite]);
        let mut ack = AceCfg::new(classes, 16, LINE_BYTES);
        ack.snoop_filter = true;
        let mut mem = vec![[0u64; WORDS]; cfg.n_lines];
        for (l, line) in mem.iter_mut().enumerate() {
            for (w, x) in line.iter_mut().enumerate() {
                *x = 0x1000_0000 + (l * WORDS + w) as u64;
            }
        }
        let mgrs = (0..n)
            .map(|m| Mgr { cached: m < cfg.n_cached, st: vec![St::I; cfg.n_lines], data: vec![[0; WORDS]; cfg.n_lines], busy: None, next_id: 0, retry: None })
            .collect();
        AceSystem {
            golden: mem.clone(),
            mem,
            mgrs,
            sf: vec![0; cfg.n_lines],
            port: vec![None; n],
            lock: vec![None; cfg.n_lines],
            queue: vec![VecDeque::new(); cfg.n_lines],
            jobs: BTreeMap::new(),
            next_job: 0,
            token: 0x2000_0000,
            touched: Vec::new(),
            fault_armed: false,
            quiesce: false,
            errors: Vec::new(),
            stats: AceStats::default(),
            trace: false,
            log: Vec::new(),
            rng: Rng::new(cfg.seed),
            ck: Checker::new(ack),
            now: 0,
            cfg,
        }
    }

    fn emit(&mut self, e: Ev) {
        if self.trace {
            self.log.push(format!("{} {e:?}", self.now));
        }
        self.ck.event(self.now, e);
    }
    fn addr(&self, line: usize) -> u64 {
        BASE + (line * LINE_BYTES) as u64
    }
    #[cfg_attr(feature = "mutation", track_caller)]
    fn error(&mut self, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &format_args!("error"), std::panic::Location::caller()) {
            return;
        }
        if self.errors.len() < 50 {
            self.errors.push(format!("cycle {}: {msg}", self.now));
        }
    }
    fn fault(&mut self, f: AceFault) -> bool {
        if self.cfg.fault == Some(f) && self.fault_armed {
            self.fault_armed = false;
            true
        } else {
            false
        }
    }
    fn fresh(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    fn areq(&self, mgr: usize, kind: Kind, line: usize, id: u32, unique: bool) -> AReq {
        let write = kind.is_write();
        let (bar0, snoop) = if write { encode_write(kind) } else { encode_read(kind) };
        AReq { mgr, write, id, addr: self.addr(line), len: 3, size: 4, burst: INCR, lock: false, cache: 0b1111, prot: 0, domain: 2, bar: u8::from(bar0), snoop, unique }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // the driver

    /// Run until `ops` operations completed (or `max_cycles`), then drain and finish the checker.
    pub fn run(&mut self, ops: u64, max_cycles: u64) {
        while self.stats.ops < ops && self.now < max_cycles {
            if self.cfg.fault.is_some() && self.now == 2000 {
                self.fault_armed = true;
            }
            self.step();
        }
        self.quiesce = true;
        let limit = self.now + 20_000;
        while self.now < limit && (!self.jobs.is_empty() || self.mgrs.iter().any(|m| m.busy.is_some() || m.retry.is_some())) {
            self.step();
        }
        self.stats.cycles = self.now;
        self.ck.finish();
    }

    /// True once the injected fault has been applied.
    pub fn fault_consumed(&self) -> bool {
        self.cfg.fault.is_some() && !self.fault_armed && self.now > 2000
    }

    /// Fault injection: arm a fault at once (for short runs).
    pub fn arm_fault(&mut self) {
        self.fault_armed = true;
    }

    pub fn step(&mut self) {
        self.now += 1;
        for m in 0..self.mgrs.len() {
            if self.mgrs[m].busy.is_some() {
                continue;
            }
            if let Some((k, l, st)) = self.mgrs[m].retry.take() {
                self.start_job(m, k, l, st);
            } else if !self.quiesce && self.rng.pct(self.cfg.issue_pct) {
                if self.mgrs[m].cached {
                    self.issue_cached(m);
                } else {
                    self.issue_lite(m);
                }
            }
        }
        let ids: Vec<usize> = self.jobs.keys().copied().collect();
        for id in ids {
            self.advance(id);
        }
        self.check_touched();
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // operations of the managers

    fn tokens(&mut self, mask: u8) -> Line {
        let mut v = [0u64; WORDS];
        for (w, x) in v.iter_mut().enumerate() {
            if mask >> w & 1 != 0 {
                *x = self.fresh();
            }
        }
        v
    }

    fn rand_mask(&mut self) -> u8 {
        loop {
            let m = self.rng.below(256) as u8 & self.rng.below(256) as u8;
            if m != 0 && m != 0xFF {
                return m;
            }
        }
    }

    fn apply_store(&mut self, m: usize, line: usize, mask: u8, vals: Line) {
        let from = self.mgrs[m].st[line];
        for w in 0..WORDS {
            if mask >> w & 1 != 0 {
                self.mgrs[m].data[line][w] = vals[w];
                self.golden[line][w] = vals[w];
            }
        }
        self.mgrs[m].st[line] = St::UD;
        if from != St::UD {
            let a = self.addr(line);
            self.emit(Ev::Trans { mgr: m, addr: a, from, to: St::UD, why: Why::Store });
        }
        self.touched.push(line);
        self.stats.stores += 1;
    }

    fn issue_cached(&mut self, m: usize) {
        let line = self.rng.below(self.cfg.n_lines as u64) as usize;
        let st = self.mgrs[m].st[line];
        let r = self.rng.below(100);
        if r < 38 {
            return self.load(m, line);
        }
        if r < 74 {
            let full = r >= 62;
            let mask = if full { 0xFF } else { self.rand_mask() };
            let vals = self.tokens(mask);
            if st.unique() {
                self.apply_store(m, line, mask, vals);
                self.stats.ops += 1;
                return;
            }
            let kind = match (st, full) {
                (St::SD, _) => Kind::CleanUnique,
                (St::SC, _) if self.rng.pct(40) => Kind::CleanUnique,
                (_, true) => Kind::MakeUnique,
                _ => Kind::ReadUnique,
            };
            return self.start_job(m, kind, line, Some((mask, vals)));
        }
        if r < 92 {
            if st == St::I {
                return self.load(m, line);
            }
            let kind = match st {
                St::UD | St::SD => {
                    if self.rng.pct(30) {
                        Kind::WriteClean
                    } else {
                        Kind::WriteBack
                    }
                }
                St::UC => {
                    if self.rng.pct(40) {
                        Kind::WriteEvict
                    } else {
                        Kind::Evict
                    }
                }
                _ => Kind::Evict,
            };
            return self.start_write_type(m, kind, line);
        }
        match (r, st) {
            (92..=96, St::I | St::UC | St::SC) => self.start_job(m, Kind::CleanShared, line, None),
            (_, St::I) => self.start_job(m, Kind::CleanInvalid, line, None),
            _ => self.load(m, line),
        }
    }

    fn load(&mut self, m: usize, line: usize) {
        if self.mgrs[m].st[line].valid() {
            let d = self.mgrs[m].data[line];
            if d != self.golden[line] {
                self.error(format!("mgr {m} load hit on line {line} returned {d:x?}, golden {:x?}", self.golden[line]));
            }
            self.stats.loads += 1;
            self.stats.ops += 1;
            return;
        }
        let kind = [Kind::ReadShared, Kind::ReadClean, Kind::ReadNotSharedDirty][self.rng.below(3) as usize];
        self.start_job(m, kind, line, None);
    }

    fn issue_lite(&mut self, m: usize) {
        let line = self.rng.below(self.cfg.n_lines as u64) as usize;
        let r = self.rng.below(100);
        if r < 40 {
            self.start_job(m, Kind::ReadOnce, line, None);
        } else if r < 68 {
            let mask = self.rand_mask();
            let vals = self.tokens(mask);
            self.start_job(m, Kind::WriteUnique, line, Some((mask, vals)));
        } else if r < 82 {
            let vals = self.tokens(0xFF);
            self.start_job(m, Kind::WriteLineUnique, line, Some((0xFF, vals)));
        } else if r < 92 {
            self.start_job(m, Kind::CleanShared, line, None);
        } else {
            self.start_job(m, Kind::CleanInvalid, line, None);
        }
    }

    fn blank_job(&self, m: usize, kind: Kind, line: usize, id: u32) -> Job {
        Job {
            mgr: m,
            kind,
            line,
            axi_id: id,
            store: None,
            stage: Stage::Queued,
            wake: 0,
            targets: Vec::new(),
            ti: 0,
            stop_early: false,
            snoop_kind: Kind::ReadUnique,
            pd_data: None,
            any_data: None,
            retained: false,
            wu: false,
            snap: [0; WORDS],
            out_data: [0; WORDS],
            is: false,
            pd: false,
            beats: 0,
            wb_data: [0; WORDS],
            start: St::I,
            mem_snap: [0; WORDS],
        }
    }

    fn start_job(&mut self, m: usize, kind: Kind, line: usize, store: Option<(u8, Line)>) {
        let id = self.mgrs[m].next_id;
        self.mgrs[m].next_id = (id + 1) & 0xFF;
        let jid = self.next_job;
        self.next_job += 1;
        let mut j = self.blank_job(m, kind, line, id);
        j.store = store;
        j.start = self.mgrs[m].st[line];
        self.mgrs[m].busy = Some((jid, line, false));
        let r = self.areq(m, kind, line, id, false);
        self.emit(Ev::Req(r));
        self.queue[line].push_back(jid);
        self.jobs.insert(jid, j);
    }

    fn start_write_type(&mut self, m: usize, kind: Kind, line: usize) {
        let id = self.mgrs[m].next_id;
        self.mgrs[m].next_id = (id + 1) & 0xFF;
        let jid = self.next_job;
        self.next_job += 1;
        let mut j = self.blank_job(m, kind, line, id);
        j.start = self.mgrs[m].st[line];
        j.wb_data = self.mgrs[m].data[line];
        j.stage = Stage::WbAccept;
        j.wake = self.now + self.rng.range(1, 3);
        let unique = match kind {
            Kind::WriteEvict => true,
            Kind::WriteBack => j.start == St::UD && self.rng.pct(70),
            _ => false,
        };
        self.mgrs[m].busy = Some((jid, line, true));
        let r = self.areq(m, kind, line, id, unique);
        self.emit(Ev::Req(r));
        self.jobs.insert(jid, j);
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // the interconnect

    fn advance(&mut self, id: usize) {
        let Some(job) = self.jobs.get(&id) else { return };
        if self.now < job.wake {
            return;
        }
        let stage = job.stage.clone();
        match stage {
            Stage::Queued => self.try_begin(id),
            Stage::Snoop => self.snoop_step(id),
            Stage::Cd { beat } => self.cd_beat(id, beat),
            Stage::Respond => self.respond(id),
            Stage::RBeats { beat } => self.r_beat(id, beat),
            Stage::WaitAck => self.ack(id),
            Stage::WbAccept => self.wb_accept(id),
            Stage::WbB => self.wb_b(id),
            Stage::WbAck => self.wb_ack(id),
            Stage::Stuck => {}
        }
    }

    fn try_begin(&mut self, id: usize) {
        let (line, mgr, kind) = {
            let j = &self.jobs[&id];
            (j.line, j.mgr, j.kind)
        };
        if self.lock[line].is_some() || self.queue[line].front() != Some(&id) {
            return;
        }
        self.lock[line] = Some(id);
        self.queue[line].pop_front();
        let mut targets: Vec<usize> = (0..self.mgrs.len()).filter(|&t| t != mgr && self.sf[line] & bit(t) != 0).collect();
        // random snoop order
        for i in (1..targets.len()).rev() {
            let k = self.rng.below(i as u64 + 1) as usize;
            targets.swap(i, k);
        }
        if kind == Kind::ReadUnique && !targets.is_empty() && self.fault(AceFault::MissingSnoop) {
            targets.remove(0);
        }
        let reads = matches!(kind, Kind::ReadOnce | Kind::ReadClean | Kind::ReadNotSharedDirty | Kind::ReadShared);
        let stop_early = reads && self.rng.pct(50);
        let sk = self.pick_snoop_kind(kind);
        let snap = self.golden[line];
        let mem_snap = self.mem[line];
        let j = self.jobs.get_mut(&id).unwrap();
        j.snap = snap;
        j.mem_snap = mem_snap;
        j.targets = targets;
        j.stop_early = stop_early;
        j.snoop_kind = sk;
        j.stage = Stage::Snoop;
        j.wake = self.now + 1;
    }

    /// The snoop the interconnect sends for a request (H Table D5-1 recommended map or one of the Table D5-2 alternatives).
    fn pick_snoop_kind(&mut self, req: Kind) -> Kind {
        use Kind::*;
        let alt = self.rng.pct(30);
        match req {
            ReadOnce => {
                if alt {
                    [ReadClean, ReadNotSharedDirty, ReadShared, ReadUnique, CleanInvalid][self.rng.below(5) as usize]
                } else {
                    ReadOnce
                }
            }
            ReadClean | ReadNotSharedDirty | ReadShared => {
                if alt {
                    [ReadClean, ReadNotSharedDirty, ReadShared, ReadUnique, CleanInvalid][self.rng.below(5) as usize]
                } else {
                    req
                }
            }
            ReadUnique | CleanInvalid | WriteUnique => {
                // the recommended snoop of ReadUnique is ReadUnique, of the others CleanInvalid; the other one is the alternative
                if (req == ReadUnique) != alt { ReadUnique } else { CleanInvalid }
            }
            CleanUnique => {
                if alt {
                    ReadUnique
                } else {
                    CleanInvalid
                }
            }
            MakeUnique | MakeInvalid | WriteLineUnique => {
                if alt {
                    [ReadUnique, CleanInvalid][self.rng.below(2) as usize]
                } else {
                    MakeInvalid
                }
            }
            CleanShared => {
                if alt {
                    [ReadUnique, CleanInvalid][self.rng.below(2) as usize]
                } else {
                    CleanShared
                }
            }
            _ => ReadUnique,
        }
    }

    fn snoop_step(&mut self, id: usize) {
        let (line, t, kind, done) = {
            let j = &self.jobs[&id];
            let done = j.ti >= j.targets.len() || j.wu || (j.stop_early && j.any_data.is_some());
            (j.line, j.targets.get(j.ti).copied(), j.snoop_kind, done)
        };
        if done {
            let j = self.jobs.get_mut(&id).unwrap();
            j.stage = Stage::Respond;
            j.wake = self.now + 1;
            return;
        }
        let t = t.unwrap();
        let ac_done = self.jobs[&id].beats & 0x8000_0000 != 0;
        if !ac_done {
            if self.port[t].is_some() {
                let j = self.jobs.get_mut(&id).unwrap();
                j.wake = self.now + 1;
                return;
            }
            self.port[t] = Some(id);
            let a = self.addr(line);
            self.emit(Ev::Ac { mgr: t, addr: a, snoop: encode_snoop(kind) });
            let d = self.rng.range(1, 4);
            let j = self.jobs.get_mut(&id).unwrap();
            j.beats |= 0x8000_0000;
            j.wake = self.now + d;
            return;
        }
        if let Some((_, l, true)) = self.mgrs[t].busy
            && l == line {
                // a WriteBack / Evict is in progress for this line: the manager answers after it completed (H D5.2.3)
                let j = self.jobs.get_mut(&id).unwrap();
                j.wake = self.now + 1;
                return;
            }
        self.snoop_answer(id, t, kind, line);
    }

    /// The manager `t` answers the snoop `kind` on `line` (a transcription of H D5.2 / D5.3).
    fn snoop_answer(&mut self, id: usize, t: usize, kind: Kind, line: usize) {
        use Kind::*;
        let st = self.mgrs[t].st[line];
        let data = self.mgrs[t].data[line];
        let r = &mut self.rng;
        let opts: &[St] = match (kind, st) {
            (_, St::I) => &[St::I],
            (ReadOnce, St::UC) => &[St::UC, St::SC, St::I],
            (ReadOnce, St::UD) => &[St::UD, St::SD, St::SC, St::I],
            (ReadOnce, St::SC) => &[St::SC, St::I],
            (ReadOnce, St::SD) => &[St::SD, St::SC, St::I],
            (ReadClean | ReadNotSharedDirty | ReadShared, St::UC) => &[St::SC, St::I],
            (ReadClean | ReadNotSharedDirty | ReadShared, St::UD) => &[St::SD, St::SC, St::I],
            (ReadClean | ReadNotSharedDirty | ReadShared, St::SC) => &[St::SC, St::I],
            (ReadClean | ReadNotSharedDirty | ReadShared, St::SD) => &[St::SD, St::SC, St::I],
            (CleanShared, St::UC) => &[St::UC, St::SC, St::I],
            (CleanShared, St::UD | St::SD) => &[St::SC, St::I],
            (CleanShared, St::SC) => &[St::SC, St::I],
            _ => &[St::I],
        };
        let to = opts[r.below(opts.len() as u64) as usize];
        let dirty = st == St::UD || st == St::SD;
        let to_dirty = to == St::UD || to == St::SD;
        let mut pd = dirty && !to_dirty;
        let mut dt = dirty || (!matches!(kind, MakeInvalid | CleanInvalid | CleanShared) && r.pct(70)) || r.pct(10);
        if kind == MakeInvalid && dirty {
            // data need not move and PassDirty is optional
            dt = r.pct(40);
            pd = dt && r.pct(50);
        }
        if !dt {
            pd = false;
        }
        let is = to.valid();
        let wu = st.unique() && r.pct(60);
        let resp = u8::from(dt) | u8::from(pd) << 2 | u8::from(is) << 3 | u8::from(wu) << 4;
        let a = self.addr(line);
        self.emit(Ev::Cr { mgr: t, resp });
        if st != to {
            self.emit(Ev::Trans { mgr: t, addr: a, from: st, to, why: Why::Snoop { kind, resp } });
        }
        self.mgrs[t].st[line] = to;
        if !is {
            self.sf[line] &= !bit(t);
        }
        self.touched.push(line);
        self.stats.snoops += 1;
        let snap = self.golden[line];
        let mem_snap = self.mem[line];
        let j = self.jobs.get_mut(&id).unwrap();
        j.snap = snap;
        j.mem_snap = mem_snap;
        j.ti += 1;
        j.beats &= !0x8000_0000;
        j.retained |= is;
        j.wu |= wu;
        if dt {
            j.any_data = Some(data);
            if pd {
                j.pd_data = Some(data);
            }
            j.stage = Stage::Cd { beat: 0 };
            j.wake = self.now + 1;
        } else {
            j.stage = Stage::Snoop;
            j.wake = self.now + 1;
            self.port[t] = None;
        }
    }

    fn cd_beat(&mut self, id: usize, beat: u32) {
        let t = {
            let j = &self.jobs[&id];
            j.targets[j.ti - 1]
        };
        self.emit(Ev::Cd { mgr: t, last: beat == 3 });
        let j = self.jobs.get_mut(&id).unwrap();
        if beat == 3 {
            j.stage = Stage::Snoop;
            self.port[t] = None;
        } else {
            j.stage = Stage::Cd { beat: beat + 1 };
        }
        j.wake = self.now + 1;
    }

    /// All snoops done: decide data, memory update and the response bits (H D6.3, D6.4).
    fn respond(&mut self, id: usize) {
        use Kind::*;
        let (line, req, kind, retained, pd_data, any_data, snap, mem) = {
            let j = &self.jobs[&id];
            (j.line, j.mgr, j.kind, j.retained, j.pd_data, j.any_data, j.snap, j.mem_snap)
        };
        let others = self.sf[line] & !bit(req) != 0;
        let stale = matches!(kind, ReadUnique | ReadShared) && pd_data.is_some() && self.fault(AceFault::StaleData);
        let src = if stale { mem } else { pd_data.or(any_data).unwrap_or(mem) };
        // does the requester take the dirty line?
        let takes_pd = match kind {
            ReadShared | ReadUnique => true,
            ReadNotSharedDirty => !others && !retained,
            _ => false,
        };
        let discards = matches!(kind, MakeUnique | MakeInvalid | WriteLineUnique);
        if let Some(d) = pd_data
            && !takes_pd && !discards && !stale {
                self.mem[line] = d;
            }
        let (is, pd) = match kind {
            ReadOnce | ReadClean | CleanShared => (others, false),
            ReadNotSharedDirty => {
                if pd_data.is_some() && takes_pd {
                    (false, true)
                } else {
                    (others, false)
                }
            }
            ReadShared => (others, pd_data.is_some() && !stale),
            ReadUnique => (false, pd_data.is_some() && !stale),
            _ => (false, false),
        };
        let mut out = src;
        // writes of the I/O manager: merge into memory, the golden value changes at this ordering point
        if let Some((mask, vals)) = self.jobs[&id].store
            && matches!(kind, WriteUnique | WriteLineUnique) {
                let mut base = if kind == WriteUnique { pd_data.unwrap_or(self.mem[line]) } else { [0; WORDS] };
                for w in 0..WORDS {
                    if mask >> w & 1 != 0 {
                        base[w] = vals[w];
                        self.golden[line][w] = vals[w];
                    }
                }
                self.mem[line] = base;
                out = base;
            }
        let n = if kind.single_beat() || kind.is_write() { 1 } else { 4 };
        let d = self.rng.range(1, 3);
        let j = self.jobs.get_mut(&id).unwrap();
        j.snap = snap;
        j.out_data = out;
        j.is = is;
        j.pd = pd;
        j.beats = n;
        j.stage = Stage::RBeats { beat: 0 };
        j.wake = self.now + d;
    }

    fn r_beat(&mut self, id: usize, beat: u32) {
        let (m, kind, axi_id, n, is, pd) = {
            let j = &self.jobs[&id];
            (j.mgr, j.kind, j.axi_id, j.beats, j.is, j.pd)
        };
        let lite = !self.mgrs[m].cached;
        let last = beat + 1 == n;
        if kind.is_write() {
            self.emit(Ev::B { mgr: m, id: axi_id, resp: 0 });
            self.install(id);
            self.finish_job(id);
            return;
        }
        let resp = if lite { 0 } else { u8::from(is) << 3 | u8::from(pd) << 2 };
        self.emit(Ev::R { mgr: m, id: axi_id, last, resp });
        if last {
            self.install(id);
            if lite {
                // ACE-Lite has no RACK: release immediately
                self.finish_job(id);
                return;
            }
            let d = self.rng.range(1, 3);
            let j = self.jobs.get_mut(&id).unwrap();
            j.stage = Stage::WaitAck;
            j.wake = self.now + d;
        } else {
            let j = self.jobs.get_mut(&id).unwrap();
            j.stage = Stage::RBeats { beat: beat + 1 };
            j.wake = self.now + 1;
        }
    }

    /// The initiating manager installs the response (the expected end state of H D4.5 .. D4.8, written separately from the checker's table).
    fn install(&mut self, id: usize) {
        use Kind::*;
        let (m, kind, line, is, pd, snap, out, store) = {
            let j = &self.jobs[&id];
            (j.mgr, j.kind, j.line, j.is, j.pd, j.snap, j.out_data, j.store)
        };
        let a = self.addr(line);
        let cur = self.mgrs[m].st[line];
        if !self.mgrs[m].cached {
            if kind == ReadOnce && out != snap {
                self.error(format!("lite mgr {m} ReadOnce line {line}: data {out:x?} != golden snapshot {snap:x?}"));
            }
            self.stats.ops += 1;
            return;
        }
        let end;
        match kind {
            ReadClean | ReadNotSharedDirty | ReadShared | ReadUnique => {
                if out != snap {
                    self.error(format!("mgr {m} {kind:?} line {line} received stale data {out:x?}, golden {snap:x?}"));
                }
                let mut e = if cur.dirty() {
                    if is { St::SD } else { St::UD }
                } else {
                    match (is, pd) {
                        (false, false) => St::UC,
                        (false, true) => St::UD,
                        (true, false) => St::SC,
                        (true, true) => St::SD,
                    }
                };
                if kind == ReadShared && is && self.fault(AceFault::IllegalState) {
                    e = St::UC;
                }
                self.mgrs[m].data[line] = out;
                self.mgrs[m].st[line] = e;
                self.emit(Ev::Trans { mgr: m, addr: a, from: cur, to: e, why: Why::Read { kind, is_shared: is, pass_dirty: pd } });
                end = e;
                if let Some((mask, vals)) = store {
                    if e.unique() {
                        self.apply_store(m, line, mask, vals);
                        self.stats.ops += 1;
                    } else {
                        self.error(format!("mgr {m} {kind:?} granted a non-unique state {e:?} for a store"));
                    }
                } else {
                    self.stats.ops += 1;
                }
            }
            MakeUnique => {
                let (mask, vals) = store.unwrap();
                debug_assert_eq!(mask, 0xFF);
                self.mgrs[m].data[line] = vals;
                self.mgrs[m].st[line] = St::UD;
                self.golden[line] = vals;
                self.emit(Ev::Trans { mgr: m, addr: a, from: cur, to: St::UD, why: Why::Read { kind, is_shared: false, pass_dirty: false } });
                end = St::UD;
                self.stats.stores += 1;
                self.stats.ops += 1;
            }
            CleanUnique => {
                let (mask, vals) = store.unwrap();
                if cur.valid() {
                    let e = if cur.dirty() { St::UD } else { St::UC };
                    self.mgrs[m].st[line] = e;
                    self.emit(Ev::Trans { mgr: m, addr: a, from: cur, to: e, why: Why::Read { kind, is_shared: false, pass_dirty: false } });
                    self.apply_store(m, line, mask, vals);
                    end = e;
                    self.stats.ops += 1;
                } else {
                    // the copy was invalidated while the request waited: stay Invalid and obtain it again (H Table D4-14)
                    let again = if mask == 0xFF { MakeUnique } else { ReadUnique };
                    self.mgrs[m].retry = Some((again, line, store));
                    self.stats.lost_cleanunique += 1;
                    end = St::I;
                }
            }
            CleanShared => {
                let e = match (cur, is) {
                    (St::SC, false) => St::UC,
                    (s, _) => s,
                };
                if e != cur {
                    self.mgrs[m].st[line] = e;
                    self.emit(Ev::Trans { mgr: m, addr: a, from: cur, to: e, why: Why::Read { kind, is_shared: is, pass_dirty: false } });
                }
                end = e;
                self.stats.ops += 1;
            }
            _ => {
                end = cur;
                self.stats.ops += 1;
            }
        }
        if end.valid() {
            self.sf[line] |= bit(m);
        } else {
            self.sf[line] &= !bit(m);
        }
        self.touched.push(line);
    }

    fn ack(&mut self, id: usize) {
        let (m, line) = {
            let j = &self.jobs[&id];
            (j.mgr, j.line)
        };
        if self.fault(AceFault::MissingRack) {
            let j = self.jobs.get_mut(&id).unwrap();
            j.stage = Stage::Stuck;
            return;
        }
        self.emit(Ev::Rack { mgr: m });
        let _ = line;
        self.finish_job(id);
    }

    fn finish_job(&mut self, id: usize) {
        let j = self.jobs.remove(&id).unwrap();
        if self.lock[j.line] == Some(id) {
            self.lock[j.line] = None;
        }
        self.mgrs[j.mgr].busy = None;
    }

    // ----- WriteBack / WriteClean / WriteEvict / Evict ---------------------------------------------------------------------------

    fn wb_accept(&mut self, id: usize) {
        let (m, line, kind, data) = {
            let j = &self.jobs[&id];
            (j.mgr, j.line, j.kind, j.wb_data)
        };
        if matches!(kind, Kind::WriteBack | Kind::WriteClean) {
            self.mem[line] = data;
        }
        let _ = m;
        let d = self.rng.range(1, 3);
        let j = self.jobs.get_mut(&id).unwrap();
        j.stage = Stage::WbB;
        j.wake = self.now + d;
    }

    fn wb_b(&mut self, id: usize) {
        let (m, line, kind, axi_id, from) = {
            let j = &self.jobs[&id];
            (j.mgr, j.line, j.kind, j.axi_id, j.start)
        };
        self.emit(Ev::B { mgr: m, id: axi_id, resp: 0 });
        let to = match (kind, from) {
            (Kind::WriteClean, St::UD) => {
                if self.rng.pct(70) { St::UC } else { St::SC }
            }
            (Kind::WriteClean, _) => St::SC,
            _ => St::I,
        };
        let a = self.addr(line);
        // the manager still holds the state it had when the request was sent unless a snoop answered in between (it did not: it waits)
        self.mgrs[m].st[line] = to;
        if to == St::I {
            self.sf[line] &= !bit(m);
        }
        self.emit(Ev::Trans { mgr: m, addr: a, from, to, why: Why::Write { kind, shareable: true } });
        self.touched.push(line);
        self.stats.evicts += 1;
        let j = self.jobs.get_mut(&id).unwrap();
        j.stage = Stage::WbAck;
        j.wake = self.now + 1;
    }

    fn wb_ack(&mut self, id: usize) {
        let m = self.jobs[&id].mgr;
        self.emit(Ev::Wack { mgr: m });
        self.stats.ops += 1;
        self.finish_job(id);
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // the scoreboard

    fn check_touched(&mut self) {
        if self.touched.is_empty() {
            return;
        }
        let mut lines = std::mem::take(&mut self.touched);
        lines.sort_unstable();
        lines.dedup();
        for line in lines {
            let mut uniq = 0;
            let mut valid = 0;
            let mut dirty = 0;
            for m in 0..self.mgrs.len() {
                let s = self.mgrs[m].st[line];
                if s.valid() {
                    valid += 1;
                    if self.mgrs[m].data[line] != self.golden[line] {
                        let g = self.golden[line];
                        let d = self.mgrs[m].data[line];
                        self.error(format!("mgr {m} holds stale copy of line {line} in {s:?}: {d:x?} vs golden {g:x?}"));
                    }
                }
                uniq += usize::from(s.unique());
                dirty += usize::from(s.dirty());
            }
            if uniq > 1 || (uniq == 1 && valid > 1) {
                self.error(format!("single-writer violation on line {line}: {:?}", self.mgrs.iter().map(|m| m.st[line]).collect::<Vec<_>>()));
            }
            if dirty > 1 {
                self.error(format!("two dirty owners of line {line}: {:?}", self.mgrs.iter().map(|m| m.st[line]).collect::<Vec<_>>()));
            }
        }
    }

    /// Number of managers currently holding each state, summed over lines (coverage reporting).
    pub fn state_histogram(&self) -> [u64; 5] {
        let mut h = [0u64; 5];
        for m in &self.mgrs {
            for s in &m.st {
                h[*s as usize] += 1;
            }
        }
        h
    }

    /// Read-only access to the memory (for tests).
    pub fn mem_line(&self, line: usize) -> Line {
        self.mem[line]
    }
    pub fn golden_line(&self, line: usize) -> Line {
        self.golden[line]
    }
}
