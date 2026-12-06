// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A coherent CHI system model: N fully coherent Request Nodes (RN-F with a cache), one I/O Request Node (RN-I), one Home Node (HN-F with
//! a directory / snoop filter, a tracker table with Request Retry and `PCrdGrant`) and one Subordinate Node (SN-F memory). Every flit
//! moves over a link channel under L-credits with a real `LCRDV` / `LINKACTIVE` handshake and is shown to [`crate::chi::Checker`], which
//! also receives every cache state change. A golden coherence / data scoreboard (independent of the checker and of the directory) checks
//! the data of every load and every line delivered, and the single-writer invariant on the RN-F real states after every cycle.
//!
//! Subset (README section 10): Home-mediated flow (no DCT / DMT / DWT), 64 B lines, 256-bit data channel (two beats), pre-E opcodes.
//! The model's snoop-response and state-update choices are a separate transcription of E.b 4.5 / 4.8 from the checker's tables.

use std::collections::{BTreeMap, VecDeque};

use crate::chi::op::*;
use crate::chi::*;
use crate::types::Rng;

pub const WORDS: usize = 8;
pub const BASE: u64 = 0x4000_0000;
pub const HN: u16 = 10;
pub const SN: u16 = 20;
const TRACKERS: usize = 8;
pub const CAP: u32 = 4;
const FULLBE: u64 = 0xFFFF_FFFF;
type Line = [u64; WORDS];

/// A protocol bug to inject (once, after warm-up).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChiFault {
    /// The Home ignores dirty snoop data for a ReadUnique / ReadShared and returns stale memory: data scoreboard.
    StaleData,
    /// An RN-F installs UniqueClean after a `CompData_SC`: rule ST-3 (and RSP-level state checks).
    IllegalState,
    /// The Home skips a holder on a ReadUnique: single-writer scoreboard and rule ST-1.
    MissingSnoop,
    /// A transmitter loses one L-credit: rule LNK-6 at link deactivation.
    CreditLeak,
    /// An RN-F never sends one `CompAck`: rule RSP-6.
    MissingCompAck,
    /// The Home merges a partial non-snooped write into a zero line instead of the line read before (the old `WriteNoSnpPtl` bug, E.b 2.10.3): data scoreboard.
    PtlZeroFill,
}

#[derive(Clone, Debug)]
pub struct ChiSysCfg {
    pub n_rnf: usize,
    pub rni: bool,
    pub n_lines: usize,
    pub seed: u64,
    pub fault: Option<ChiFault>,
    pub issue_pct: u32,
    /// Probability (percent) that the Home answers a request with `RetryAck` even though it has room.
    pub retry_pct: u32,
    /// The RN-I (needs `rni`) is not modelled: its link is brought out to pins (see the `ext_*` functions).
    pub ext_rni: bool,
    /// The RN-Fs store only to lines `0..rnf_store_lines` (the others are written by the RN-I only); `usize::MAX` = all.
    pub rnf_store_lines: usize,
}

impl ChiSysCfg {
    pub fn new(n_rnf: usize, rni: bool, n_lines: usize, seed: u64) -> Self {
        ChiSysCfg { n_rnf, rni, n_lines, seed, fault: None, issue_pct: 20, retry_pct: 4, ext_rni: false, rnf_store_lines: usize::MAX }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChiStats {
    pub ops: u64,
    pub loads: u64,
    pub stores: u64,
    pub evicts: u64,
    pub snoops: u64,
    pub retries: u64,
    /// Direct Memory Transfers (data sent by the Subordinate to the Requester), Direct Cache Transfers (data forwarded by a snooped RN-F),
    /// Direct Write-data Transfers (write data sent by the Requester to the Subordinate).
    pub dmt: u64,
    pub dct: u64,
    pub dwt: u64,
    /// Exclusive Stores that passed / failed, atomics executed (near, far), DVM operations completed.
    pub excl_pass: u64,
    pub excl_fail: u64,
    pub atomics: u64,
    pub dvm: u64,
    pub flits: u64,
    pub cycles: u64,
}

// ---------------------------------------------------------------------------------------------------------------------------------
// links

#[derive(Clone, Debug, Default)]
struct Chn {
    q: VecDeque<Flit>,
    credits: u32,
    newc: u32,
    flight: VecDeque<(u64, Flit)>,
    rx: VecDeque<Flit>,
    to_issue: u32,
}

#[derive(Clone, Debug, Default)]
struct Link {
    ch: [[Chn; 4]; 2],
    run: bool,
}

fn di(d: Dir) -> usize {
    d as usize
}
fn ci(c: Ch) -> usize {
    c as usize
}

// ---------------------------------------------------------------------------------------------------------------------------------
// nodes

#[derive(Clone, Debug, PartialEq)]
enum RS {
    /// Request sent, waiting for the completion / DBID.
    Wait,
    /// `RetryAck` received: waiting for a `PCrdGrant` of this type.
    Retry(u8),
    /// Everything done except being deleted next cycle.
    Done,
}

#[derive(Clone, Debug)]
struct RTx {
    op: u8,
    line: usize,
    txn: u16,
    flit: Flit,
    store: Option<(u8, Line)>,
    stage: RS,
    dbid: Option<u16>,
    comp: bool,
    beats: u8,
    data: Line,
    resp: u8,
    wdata_sent: bool,
}

#[derive(Clone, Debug)]
struct Rn {
    id: u16,
    fully: bool,
    st: Vec<St>,
    data: Vec<Line>,
    tx: Option<RTx>,
    txn_ctr: u16,
    grants: [u32; 16],
    snp_q: VecDeque<Flit>,
    /// Follow-up request after a CleanUnique that lost its copy: ReadUnique with this intent.
    follow: Option<(usize, Option<(u8, Line)>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ph {
    Queued,
    Snoop,
    WaitWb,
    SnRd,
    SnWr,
    WaitAck,
    WaitData,
    CbData,
}

#[derive(Clone, Debug)]
struct HTx {
    link: usize,
    txn: u16,
    op: u8,
    line: usize,
    exp_ack: bool,
    phase: Ph,
    targets: Vec<usize>,
    snp_out: u32,
    pd: Option<Line>,
    any: Option<Line>,
    retained: bool,
    snap: Line,
    mem: Option<Line>,
    mem_beats: u8,
    pending_pd_write: bool,
    wdata: Line,
    /// Byte enables of the write data received so far, one byte per 8-byte word of the line (E.b 2.10.3).
    wbe: [u8; WORDS],
    wbeats: u8,
    combined: bool,
    sent_dbid: bool,
    snp_partial: BTreeMap<(usize, u16), (u8, Line)>,
}

#[derive(Clone, Debug)]
struct SnTx {
    kind: u8,
    line: usize,
    src_txn: u16,
    beats: u8,
    data: Line,
    delay: u64,
}

/// The CHI system.
pub struct ChiSystem {
    cfg: ChiSysCfg,
    pub now: u64,
    rng: Rng,
    pub ck: Checker,
    links: Vec<Link>,
    n_rn: usize,
    rns: Vec<Rn>,
    // Home
    dir: Vec<u8>,
    lock: Vec<Option<usize>>,
    queue: Vec<VecDeque<usize>>,
    htx: Vec<Option<HTx>>,
    reserved: u32,
    waiters: VecDeque<(usize, u8)>,
    snp_map: BTreeMap<(usize, u16), usize>,
    snp_ctr: Vec<u16>,
    sn_map: BTreeMap<u16, usize>,
    sn_ctr: u16,
    wb_pending: Vec<u32>,
    snaps: BTreeMap<(usize, u16), Line>,
    snoop_snaps: BTreeMap<(usize, u16), Line>,
    bg: BTreeMap<u16, Line>,
    // Subordinate
    mem: Vec<Line>,
    sn_tx: Vec<Option<SnTx>>,
    sn_pending_w: Vec<u32>,
    // scoreboard
    golden: Vec<Line>,
    touched: Vec<usize>,
    token: u64,
    quiesce: bool,
    fault_armed: bool,
    leak_chan: Option<(usize, usize, usize)>,
    /// The link brought out to pins (RN-I), and the flits / credit pulses crossing it.
    ext: Option<usize>,
    ext_out: [VecDeque<Flit>; 4],
    ext_lcrd_out: [u32; 4],
    ext_lcrd_in: [u32; 4],
    /// Data / coherence errors found by the scoreboard.
    pub errors: Vec<String>,
    pub stats: ChiStats,
    pub trace: bool,
    pub log: Vec<String>,
}

fn bit(i: usize) -> u8 {
    1 << i
}

impl ChiSystem {
    pub fn new(cfg: ChiSysCfg) -> Self {
        let n_rn = cfg.n_rnf + usize::from(cfg.rni);
        let total_lines = cfg.n_lines + 2;
        let links: Vec<Link> = (0..=n_rn).map(|_| Link::default()).collect();
        let mut mem = vec![[0u64; WORDS]; total_lines];
        for (l, line) in mem.iter_mut().enumerate() {
            for (w, x) in line.iter_mut().enumerate() {
                *x = 0x1000_0000 + (l * WORDS + w) as u64;
            }
        }
        let rns = (0..n_rn)
            .map(|i| Rn {
                id: 1 + i as u16,
                fully: i < cfg.n_rnf,
                st: vec![St::I; total_lines],
                data: vec![[0; WORDS]; total_lines],
                tx: None,
                txn_ctr: 0,
                grants: [0; 16],
                snp_q: VecDeque::new(),
                follow: None,
            })
            .collect();
        let leak = (cfg.fault == Some(ChiFault::CreditLeak)).then_some((0usize, 0usize, ci(Ch::Rsp)));
        let mut cks: Vec<LinkCfg> = (0..=n_rn).map(|i| LinkCfg { req_dir: Dir::AtoB, sn_link: i == n_rn }).collect();
        cks.truncate(n_rn + 1);
        ChiSystem {
            golden: mem.clone(),
            mem,
            sn_tx: vec![None; 16],
            sn_pending_w: vec![0; total_lines],
            links,
            n_rn,
            rns,
            dir: vec![0; total_lines],
            lock: vec![None; total_lines],
            queue: vec![VecDeque::new(); total_lines],
            htx: vec![None; TRACKERS],
            reserved: 0,
            waiters: VecDeque::new(),
            snp_map: BTreeMap::new(),
            snp_ctr: vec![0; n_rn],
            sn_map: BTreeMap::new(),
            sn_ctr: 0,
            wb_pending: vec![0; total_lines],
            snaps: BTreeMap::new(),
            snoop_snaps: BTreeMap::new(),
            bg: BTreeMap::new(),
            touched: Vec::new(),
            token: 0x2000_0000,
            quiesce: false,
            fault_armed: false,
            leak_chan: leak,
            ext: (cfg.ext_rni && cfg.rni).then_some(n_rn - 1),
            ext_out: Default::default(),
            ext_lcrd_out: [0; 4],
            ext_lcrd_in: [0; 4],
            errors: Vec::new(),
            stats: ChiStats::default(),
            trace: false,
            log: Vec::new(),
            rng: Rng::new(cfg.seed),
            ck: Checker::new(ChiCfg::new(cks, 32)),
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
    fn fault(&mut self, f: ChiFault) -> bool {
        if self.cfg.fault == Some(f) && self.fault_armed {
            self.fault_armed = false;
            true
        } else {
            false
        }
    }
    /// True once the injected fault has been applied.
    pub fn fault_consumed(&self) -> bool {
        self.cfg.fault.is_some() && !self.fault_armed && self.now > 2000
    }
    fn fresh(&mut self) -> u64 {
        self.token += 1;
        self.token
    }
    fn addr(&self, line: usize) -> u64 {
        BASE + (line * 64) as u64
    }
    fn line_of(&self, addr: u64) -> usize {
        ((addr - BASE) / 64) as usize
    }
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

    // ----- link plumbing -----------------------------------------------------------------------------------------------------------
    fn put(&mut self, link: usize, dir: Dir, f: Flit) {
        let c = ci(f.ch);
        self.links[link].ch[di(dir)][c].q.push_back(f);
    }
    fn send_hn(&mut self, rn: usize, f: Flit) {
        self.put(rn, Dir::AtoB, f);
    }
    fn send_rn(&mut self, rn: usize, f: Flit) {
        self.put(rn, Dir::BtoA, f);
    }
    fn pop(&mut self, link: usize, dir: Dir, ch: Ch) -> Option<Flit> {
        let c = &mut self.links[link].ch[di(dir)][ci(ch)];
        let f = c.rx.pop_front()?;
        if f.opcode != 0 {
            c.to_issue += 1;
        }
        Some(f)
    }

    fn pump(&mut self) {
        let now = self.now;
        for l in 0..self.links.len() {
            if !self.links[l].run {
                continue;
            }
            if Some(l) == self.ext {
                self.pump_ext(l);
                continue;
            }
            for d in [Dir::AtoB, Dir::BtoA] {
                for c in Ch::ALL {
                    let (dd, cc) = (di(d), ci(c));
                    {
                        let ch = &mut self.links[l].ch[dd][cc];
                        ch.credits += ch.newc;
                        ch.newc = 0;
                        while ch.flight.front().is_some_and(|(t, _)| *t <= now) {
                            let (_, f) = ch.flight.pop_front().unwrap();
                            ch.rx.push_back(f);
                        }
                    }
                    if self.links[l].ch[dd][cc].to_issue > 0 {
                        let ch = &mut self.links[l].ch[dd][cc];
                        ch.to_issue -= 1;
                        ch.newc += 1;
                        self.emit(Ev::Lcrd { link: l, dir: d, ch: c });
                    }
                    if Some((l, dd, cc)) == self.leak_chan && self.fault_armed && self.links[l].ch[dd][cc].credits > 1 {
                        self.links[l].ch[dd][cc].credits -= 1;
                        self.fault_armed = false;
                    }
                    let ch = &mut self.links[l].ch[dd][cc];
                    if ch.credits > 0
                        && let Some(f) = ch.q.pop_front() {
                            ch.credits -= 1;
                            let lat = 1 + self.rng.below(3);
                            self.links[l].ch[dd][cc].flight.push_back((now + lat, f.clone()));
                            self.stats.flits += 1;
                            self.emit(Ev::Flit { link: l, dir: d, flit: f });
                        }
                }
            }
        }
    }

    /// The link to the pins: flits from the RN-I are queued as received by the Home, flits for the RN-I leave through `ext_out`, the
    /// Home's credits for the RN-I are pulses in `ext_lcrd_out`, the RN-I's credits come in through `ext_credit`. The checker events
    /// of this link are the pin monitor's, not the model's.
    fn pump_ext(&mut self, l: usize) {
        for c in Ch::ALL {
            let cc = ci(c);
            // RN-I -> Home: the Home returns credits
            let a = &mut self.links[l].ch[0][cc];
            if a.to_issue > 0 {
                a.to_issue -= 1;
                self.ext_lcrd_out[cc] += 1;
            }
            // Home -> RN-I
            let b = &mut self.links[l].ch[1][cc];
            b.credits += b.newc;
            b.newc = self.ext_lcrd_in[cc];
            self.ext_lcrd_in[cc] = 0;
            if b.credits > 0
                && let Some(f) = b.q.pop_front()
            {
                b.credits -= 1;
                self.stats.flits += 1;
                self.ext_out[cc].push_back(f);
            }
        }
    }

    /// A flit the RN-I drove (link flits with opcode 0 are not protocol content and are dropped here).
    pub fn ext_flit_in(&mut self, f: Flit) {
        if f.opcode != 0
            && let Some(l) = self.ext
        {
            self.links[l].ch[0][ci(f.ch)].rx.push_back(f);
        }
    }

    /// The next flit of each channel for the RN-I (one per channel per cycle).
    pub fn ext_flit_out(&mut self) -> [Option<Flit>; 4] {
        let mut o: [Option<Flit>; 4] = Default::default();
        for c in 0..4 {
            o[c] = self.ext_out[c].pop_front();
        }
        o
    }

    /// An `LCRDV` pulse of the RN-I on channel `ch` (a credit for the Home's transmitter).
    pub fn ext_credit(&mut self, ch: Ch) {
        self.ext_lcrd_in[ci(ch)] += 1;
    }

    /// The `LCRDV` pulses the Home gives the RN-I this cycle (one per channel).
    pub fn ext_lcrd(&mut self) -> [bool; 4] {
        let mut o = [false; 4];
        for c in 0..4 {
            if self.ext_lcrd_out[c] > 0 {
                self.ext_lcrd_out[c] -= 1;
                o[c] = true;
            }
        }
        o
    }

    /// Bring the pin link up (both directions in RUN): the Home issues its initial credits.
    pub fn ext_run(&mut self) {
        if let Some(l) = self.ext {
            for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
                self.links[l].ch[0][ci(c)].to_issue = CAP;
            }
            self.links[l].run = true;
        }
    }

    /// Check the data the Home sent the RN-I against the golden snapshot of its transaction.
    pub fn ext_check_read(&mut self, txn: u16, data: &Line) {
        let Some(l) = self.ext else { return };
        if let Some(snap) = self.snaps.remove(&(l, txn)) {
            if *data != snap {
                self.error(format!("rn-i (pins) read txn {txn} received stale data {data:x?}, golden {snap:x?}"));
            }
        } else {
            self.error(format!("rn-i (pins) data for txn {txn} without a Home snapshot"));
        }
    }

    /// True when nothing but link bookkeeping is in flight.
    pub fn quiet(&self) -> bool {
        self.idle() && self.ext_out.iter().all(VecDeque::is_empty)
    }

    /// Deactivation of the pin link, Home to RN-I direction: queue one link flit per credit still held (one per channel and cycle). True
    /// when nothing is left to return.
    pub fn ext_return_credits(&mut self) -> bool {
        let Some(l) = self.ext else { return true };
        let mut left = false;
        for c in [Ch::Rsp, Ch::Dat] {
            let cc = ci(c);
            let b = &mut self.links[l].ch[1][cc];
            if b.credits > 0 && b.q.is_empty() && self.ext_out[cc].is_empty() {
                b.q.push_back(Flit { ch: c, opcode: 0, ..Default::default() });
            }
            let b = &self.links[l].ch[1][cc];
            left |= b.credits > 0 || !b.q.is_empty() || b.newc > 0 || !self.ext_out[cc].is_empty() || self.ext_lcrd_in[cc] > 0;
        }
        !left
    }

    /// The pin link is down.
    pub fn ext_stop(&mut self) {
        if let Some(l) = self.ext {
            self.links[l].run = false;
        }
    }

    /// Stop issuing new operations.
    pub fn set_quiesce(&mut self, q: bool) {
        self.quiesce = q;
    }

    pub fn arm_faults(&mut self) {
        if self.cfg.fault.is_some() {
            self.fault_armed = true;
        }
    }

    /// Bring up the internal links.
    pub fn activate_internal(&mut self) {
        self.activate_links(false);
    }

    /// Link-return sequence and shut down of the internal links (the pin link is shut down at the pins first).
    pub fn deactivate_internal(&mut self) {
        self.deactivate();
    }

    fn activate(&mut self) {
        self.activate_links(true);
    }

    fn activate_links(&mut self, all: bool) {
        let ext = if all { None } else { self.ext };
        for l in 0..self.links.len() {
            if Some(l) == ext {
                continue;
            }
            for d in [Dir::AtoB, Dir::BtoA] {
                self.emit(Ev::Active { link: l, dir: d, req: true, ack: false });
            }
        }
        self.now += 1;
        for l in 0..self.links.len() {
            if Some(l) == ext {
                continue;
            }
            for d in [Dir::AtoB, Dir::BtoA] {
                self.emit(Ev::Active { link: l, dir: d, req: true, ack: true });
                for c in 0..4 {
                    self.links[l].ch[di(d)][c].to_issue = CAP;
                }
            }
            self.links[l].run = true;
        }
    }

    fn deactivate(&mut self) {
        // return every credit with link flits, then DEACTIVATE and STOP
        for _ in 0..200 {
            for l in 0..self.links.len() {
                if Some(l) == self.ext {
                    continue;
                }
                for d in [Dir::AtoB, Dir::BtoA] {
                    for c in Ch::ALL {
                        let ch = &self.links[l].ch[di(d)][ci(c)];
                        if ch.q.is_empty() && ch.credits > 0 && ch.flight.is_empty() {
                            let f = Flit { ch: c, opcode: 0, ..Default::default() };
                            self.put(l, d, f);
                        }
                    }
                }
            }
            self.now += 1;
            self.pump();
            for l in 0..self.links.len() {
                if Some(l) == self.ext {
                    continue;
                }
                for d in [Dir::AtoB, Dir::BtoA] {
                    for c in 0..4 {
                        let ch = &mut self.links[l].ch[di(d)][c];
                        while let Some(f) = ch.rx.pop_front() {
                            if f.opcode != 0 {
                                ch.to_issue += 1;
                            }
                        }
                    }
                }
            }
        }
        for l in 0..self.links.len() {
            if Some(l) == self.ext {
                continue;
            }
            for d in [Dir::AtoB, Dir::BtoA] {
                self.emit(Ev::Active { link: l, dir: d, req: false, ack: true });
            }
        }
        self.now += 1;
        for l in 0..self.links.len() {
            if Some(l) == self.ext {
                continue;
            }
            for d in [Dir::AtoB, Dir::BtoA] {
                self.emit(Ev::Active { link: l, dir: d, req: false, ack: false });
            }
            self.links[l].run = false;
        }
    }

    // ----- driver ------------------------------------------------------------------------------------------------------------------

    /// Run until `ops` operations completed (or `max_cycles`), drain, shut the links down and finish the checker.
    pub fn run(&mut self, ops: u64, max_cycles: u64) {
        self.activate();
        while self.stats.ops < ops && self.now < max_cycles {
            if self.cfg.fault.is_some() && self.now == 2000 {
                self.fault_armed = true;
            }
            self.step();
        }
        self.quiesce = true;
        let limit = self.now + 30_000;
        while self.now < limit && !self.idle() {
            self.step();
        }
        for _ in 0..50 {
            self.step();
        }
        self.stats.cycles = self.now;
        if self.idle() {
            self.deactivate();
        }
        self.ck.finish();
    }

    /// A text description of everything still in flight (debugging aid for hangs).
    pub fn dump(&self) -> String {
        let mut s = String::new();
        for (i, r) in self.rns.iter().enumerate() {
            if let Some(t) = &r.tx {
                s += &format!("rn{i}: {} line {} stage {:?} dbid {:?} comp {} snpq {}\n", req_name(t.op), t.line, t.stage, t.dbid, t.comp, r.snp_q.len());
            }
        }
        for (k, t) in self.htx.iter().enumerate() {
            if let Some(t) = t {
                s += &format!("hn{k}: {} line {} phase {:?} link {} snp_out {}\n", req_name(t.op), t.line, t.phase, t.link, t.snp_out);
            }
        }
        s += &format!("locks {:?} wb {:?} waiters {:?} reserved {} dir {:?}\n", self.lock, self.wb_pending, self.waiters, self.reserved, self.dir);
        for (l, lk) in self.links.iter().enumerate() {
            for (d, dir) in lk.ch.iter().enumerate() {
                for (c, ch) in dir.iter().enumerate() {
                    if !ch.q.is_empty() || !ch.rx.is_empty() || ch.credits == 0 || ch.to_issue > 0 {
                        s += &format!("link{l} dir{d} ch{c}: q {} rx {} credits {} new {} to_issue {}\n", ch.q.len(), ch.rx.len(), ch.credits, ch.newc, ch.to_issue);
                    }
                }
            }
        }
        s
    }

    fn idle(&self) -> bool {
        self.rns.iter().all(|r| r.tx.is_none() && r.follow.is_none() && r.snp_q.is_empty())
            && self.htx.iter().all(Option::is_none)
            && self.waiters.is_empty()
            && self.reserved == 0
            && self.links.iter().all(|l| l.ch.iter().flatten().all(|c| c.q.is_empty() && c.flight.is_empty() && c.rx.is_empty() && c.to_issue == 0 && c.newc == 0))
            && self.sn_tx.iter().all(Option::is_none)
    }

    pub fn step(&mut self) {
        self.now += 1;
        self.sn_step();
        self.hn_step();
        for i in 0..self.n_rn {
            if Some(i) != self.ext {
                self.rn_step(i);
            }
        }
        self.pump();
        self.check_touched();
    }

    // ================================================================================================================================
    // RN
    // ================================================================================================================================

    fn mkreq(&mut self, rn: usize, op: u8, line: usize, txn: u16) -> Flit {
        let nosnp = matches!(op, READ_NO_SNP | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL);
        let need_ack = matches!(op, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE);
        let ack = need_ack;
        Flit {
            ch: Ch::Req,
            src: self.rns[rn].id,
            tgt: HN,
            txn,
            opcode: op,
            addr: self.addr(line),
            size: if matches!(op, WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL) { 5 } else { 6 },
            allow_retry: true,
            mem_attr: 0b0101,
            snp_attr: !nosnp,
            exp_ack: ack,
            ..Default::default()
        }
    }

    fn rn_start(&mut self, i: usize, op: u8, line: usize, store: Option<(u8, Line)>) {
        let txn = self.rns[i].txn_ctr;
        self.rns[i].txn_ctr = (txn + 1) & 0x3FF;
        let mut flit = self.mkreq(i, op, line, txn);
        if let (WRITE_UNIQUE_PTL, Some((mask, _))) = (op, store) {
            // E.b 2.10.4: the packet's DataID is Addr[5:4] of its lowest byte, and byte enables outside the Size window must be 0: a 32-byte
            // write of the upper half of the line is addressed at +0x20
            flit.addr += if mask & 0xF0 != 0 { 0x20 } else { 0 };
        }
        self.rns[i].tx = Some(RTx {
            op,
            line,
            txn,
            flit: flit.clone(),
            store,
            stage: RS::Wait,
            dbid: None,
            comp: false,
            beats: 0,
            data: [0; WORDS],
            resp: 0,
            wdata_sent: false,
        });
        self.send_hn(i, flit);
    }

    fn rn_issue(&mut self, i: usize) {
        if self.rns[i].fully {
            self.rn_issue_f(i);
        } else {
            self.rn_issue_i(i);
        }
    }

    fn apply_store(&mut self, i: usize, line: usize, mask: u8, vals: Line) {
        let from = self.rns[i].st[line];
        for w in 0..WORDS {
            if mask >> w & 1 != 0 {
                self.rns[i].data[line][w] = vals[w];
                self.golden[line][w] = vals[w];
            }
        }
        self.rns[i].st[line] = St::UD;
        if from != St::UD {
            let (id, a) = (self.rns[i].id, self.addr(line));
            self.emit(Ev::State { node: id, addr: a, from, to: St::UD, why: Why::Store });
        }
        self.touched.push(line);
        self.stats.stores += 1;
    }

    fn rn_issue_f(&mut self, i: usize) {
        let line = self.rng.below(self.cfg.n_lines as u64) as usize;
        let st = self.rns[i].st[line];
        let r = self.rng.below(100);
        if r < 38 || (line >= self.cfg.rnf_store_lines && r < 74) {
            return self.rn_load(i, line);
        }
        if r < 74 {
            let full = r >= 62;
            let mask = if full { 0xFF } else { self.rand_mask() };
            let vals = self.tokens(mask);
            if st.unique() && st != St::UCE {
                self.apply_store(i, line, mask, vals);
                self.stats.ops += 1;
                return;
            }
            let op = match (st, full) {
                (St::SD, _) => CLEAN_UNIQUE,
                (St::SC, _) if self.rng.pct(40) => CLEAN_UNIQUE,
                (_, true) => MAKE_UNIQUE,
                _ => READ_UNIQUE,
            };
            return self.rn_start(i, op, line, Some((mask, vals)));
        }
        if r < 92 {
            if st == St::I {
                return self.rn_load(i, line);
            }
            let op = match st {
                St::UD | St::SD => {
                    if self.rng.pct(30) {
                        WRITE_CLEAN_FULL
                    } else {
                        WRITE_BACK_FULL
                    }
                }
                St::UC => {
                    if self.rng.pct(40) {
                        WRITE_EVICT_FULL
                    } else {
                        EVICT
                    }
                }
                _ => EVICT,
            };
            if op == EVICT {
                // Evict announces a line that is already gone (E.b Table 4-10: start state I)
                self.rn_state(i, line, St::I, Why::Req { opc: EVICT, resp: 0 });
            }
            return self.rn_start(i, op, line, None);
        }
        match (r, st) {
            (92..=96, St::I | St::UC | St::SC) => self.rn_start(i, CLEAN_SHARED, line, None),
            (_, St::I) => self.rn_start(i, CLEAN_INVALID, line, None),
            _ => self.rn_load(i, line),
        }
    }

    fn rn_load(&mut self, i: usize, line: usize) {
        if self.rns[i].st[line].valid() && self.rns[i].st[line] != St::UCE {
            let d = self.rns[i].data[line];
            if d != self.golden[line] {
                self.error(format!("rn {i} load hit on line {line} returned {d:x?}, golden {:x?}", self.golden[line]));
            }
            self.stats.loads += 1;
            self.stats.ops += 1;
            return;
        }
        let op = [READ_SHARED, READ_CLEAN, READ_NOT_SHARED_DIRTY][self.rng.below(3) as usize];
        self.rn_start(i, op, line, None);
    }

    fn rn_issue_i(&mut self, i: usize) {
        let n = self.cfg.n_lines;
        let r = self.rng.below(100);
        if r < 35 {
            let line = self.rng.below(n as u64) as usize;
            self.rn_start(i, READ_ONCE, line, None);
        } else if r < 55 {
            let line = self.rng.below(n as u64) as usize;
            let mask = self.rand_mask();
            let half = if self.rng.pct(50) { 0x0F } else { 0xF0 };
            let mask = mask & half;
            let mask = if mask == 0 { half & 0x11 } else { mask };
            let vals = self.tokens(mask);
            self.rn_start(i, WRITE_UNIQUE_PTL, line, Some((mask, vals)));
        } else if r < 75 {
            let line = self.rng.below(n as u64) as usize;
            let vals = self.tokens(0xFF);
            self.rn_start(i, WRITE_UNIQUE_FULL, line, Some((0xFF, vals)));
        } else if r < 88 {
            let line = n + self.rng.below(2) as usize;
            self.rn_start(i, READ_NO_SNP, line, None);
        } else {
            let line = n + self.rng.below(2) as usize;
            let vals = self.tokens(0xFF);
            self.rn_start(i, WRITE_NO_SNP_FULL, line, Some((0xFF, vals)));
        }
    }

    fn rn_step(&mut self, i: usize) {
        // follow-up request after a lost CleanUnique
        if self.rns[i].tx.is_none() {
            if let Some((line, st)) = self.rns[i].follow.take() {
                self.rn_start(i, READ_UNIQUE, line, st);
            } else if !self.quiesce && self.rng.pct(self.cfg.issue_pct) {
                self.rn_issue(i);
            }
        }
        // retry: resend when a credit is available
        let retry = match &self.rns[i].tx {
            Some(RTx { stage: RS::Retry(p), .. }) => Some(*p),
            _ => None,
        };
        if let Some(p) = retry
            && self.rns[i].grants[usize::from(p)] > 0 {
                self.rns[i].grants[usize::from(p)] -= 1;
                let txn = self.rns[i].txn_ctr;
                self.rns[i].txn_ctr = (txn + 1) & 0x3FF;
                let t = self.rns[i].tx.as_mut().unwrap();
                t.txn = txn;
                t.flit.txn = txn;
                t.flit.allow_retry = false;
                t.flit.pcrd = p;
                t.stage = RS::Wait;
                let f = t.flit.clone();
                self.send_hn(i, f);
            }
        // receive
        if let Some(f) = self.pop(i, Dir::BtoA, Ch::Rsp) {
            self.rn_rsp(i, f);
        }
        if let Some(f) = self.pop(i, Dir::BtoA, Ch::Dat) {
            self.rn_dat(i, f);
        }
        if let Some(f) = self.pop(i, Dir::BtoA, Ch::Snp) {
            self.rns[i].snp_q.push_back(f);
        }
        // a snoop is processed once the node's own request flit has left (the request start state is then the reported one)
        if !self.rns[i].snp_q.is_empty() && self.links[i].ch[0][ci(Ch::Req)].q.is_empty() {
            let f = self.rns[i].snp_q.pop_front().unwrap();
            self.rn_snoop(i, f);
        }
        if self.rns[i].tx.as_ref().is_some_and(|t| t.stage == RS::Done) {
            self.rns[i].tx = None;
        }
    }

    fn rn_rsp(&mut self, i: usize, f: Flit) {
        match f.opcode {
            PCRD_GRANT => self.rns[i].grants[usize::from(f.pcrd)] += 1,
            RETRY_ACK => {
                if let Some(t) = self.rns[i].tx.as_mut() {
                    t.stage = RS::Retry(f.pcrd);
                }
                self.stats.retries += 1;
            }
            COMP | COMP_DBID_RESP | DBID_RESP => {
                let Some(t) = self.rns[i].tx.as_ref() else { return };
                let op = t.op;
                if f.opcode != COMP {
                    self.rns[i].tx.as_mut().unwrap().dbid = Some(f.dbid);
                }
                if f.opcode != DBID_RESP {
                    self.rns[i].tx.as_mut().unwrap().comp = true;
                    self.rns[i].tx.as_mut().unwrap().resp = f.resp;
                }
                match op {
                    WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL => self.rn_copyback(i),
                    WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL => self.rn_write_data(i),
                    _ => self.rn_dataless_done(i, f),
                }
            }
            _ => {}
        }
    }

    fn rn_dat(&mut self, i: usize, f: Flit) {
        if f.opcode != COMP_DATA {
            return;
        }
        let Some(t) = self.rns[i].tx.as_mut() else { return };
        let half = usize::from(f.data_id >> 1) * 4;
        t.data[half..half + 4].copy_from_slice(&f.data);
        t.beats |= 1 << (f.data_id >> 1);
        t.resp = f.resp;
        t.dbid = Some(f.dbid);
        if t.beats == 0b11 {
            self.rn_read_done(i);
        }
    }

    fn rn_send_ack(&mut self, i: usize, dbid: u16) {
        if self.fault(ChiFault::MissingCompAck) {
            return;
        }
        let id = self.rns[i].id;
        self.send_hn(i, Flit { ch: Ch::Rsp, src: id, tgt: HN, txn: dbid, opcode: COMP_ACK, ..Default::default() });
    }

    fn rn_state(&mut self, i: usize, line: usize, to: St, why: Why) {
        let from = self.rns[i].st[line];
        self.rns[i].st[line] = to;
        if from != to {
            let (id, a) = (self.rns[i].id, self.addr(line));
            self.emit(Ev::State { node: id, addr: a, from, to, why });
        }
        self.touched.push(line);
    }

    fn rn_read_done(&mut self, i: usize) {
        let t = self.rns[i].tx.clone().unwrap();
        let (op, line, resp) = (t.op, t.line, t.resp & 7);
        let snap = self.snaps.remove(&(i, t.txn)).unwrap_or(self.golden[line]);
        if t.data != snap {
            self.error(format!("rn {i} {} line {line} received stale data {:x?}, golden {snap:x?}", req_name(op), t.data));
        }
        if matches!(op, READ_ONCE | READ_NO_SNP) {
            self.stats.ops += 1;
            if t.flit.exp_ack {
                self.rn_send_ack(i, t.dbid.unwrap_or(0));
            }
            self.rns[i].tx.as_mut().unwrap().stage = RS::Done;
            return;
        }
        let mut e = match resp {
            0b001 => St::SC,
            0b010 => St::UC,
            0b110 => St::UD,
            0b111 => St::SD,
            _ => St::I,
        };
        if op == READ_SHARED && resp == 0b001 && self.fault(ChiFault::IllegalState) {
            e = St::UC;
        }
        self.rns[i].data[line] = t.data;
        self.rn_state(i, line, e, Why::Req { opc: op, resp });
        if let Some((mask, vals)) = t.store {
            if e.unique() {
                self.apply_store(i, line, mask, vals);
                self.stats.ops += 1;
            } else {
                self.error(format!("rn {i} {} granted non-unique {e:?} for a store", req_name(op)));
            }
        } else {
            self.stats.ops += 1;
        }
        self.rn_send_ack(i, t.dbid.unwrap_or(0));
        self.rns[i].tx.as_mut().unwrap().stage = RS::Done;
    }

    fn rn_dataless_done(&mut self, i: usize, f: Flit) {
        let t = self.rns[i].tx.clone().unwrap();
        let (op, line) = (t.op, t.line);
        let cur = self.rns[i].st[line];
        let resp = f.resp & 7;
        match op {
            CLEAN_UNIQUE => {
                let e = if cur == St::I { St::UCE } else if cur.dirty() { St::UD } else { St::UC };
                if cur == St::I {
                    self.rns[i].data[line] = [0; WORDS];
                }
                self.rn_state(i, line, e, Why::Req { opc: op, resp });
                let (mask, vals) = t.store.unwrap();
                if e == St::UCE && mask != 0xFF {
                    // no valid data to merge with: obtain the line again
                    self.rns[i].follow = Some((line, t.store));
                    self.rn_send_ack(i, f.dbid);
                    self.rns[i].tx.as_mut().unwrap().stage = RS::Done;
                    return;
                }
                if e == St::UCE {
                    self.rns[i].data[line] = [0; WORDS];
                }
                self.apply_store(i, line, mask, vals);
                self.stats.ops += 1;
            }
            MAKE_UNIQUE => {
                let (_, vals) = t.store.unwrap();
                self.rns[i].data[line] = vals;
                self.golden[line] = vals;
                self.rn_state(i, line, St::UD, Why::Req { opc: op, resp });
                self.stats.stores += 1;
                self.stats.ops += 1;
            }
            EVICT => {
                self.rn_state(i, line, St::I, Why::Req { opc: op, resp });
                self.stats.evicts += 1;
                self.stats.ops += 1;
            }
            _ => {
                self.stats.ops += 1;
            }
        }
        if t.flit.exp_ack {
            self.rn_send_ack(i, f.dbid);
        }
        self.rns[i].tx.as_mut().unwrap().stage = RS::Done;
    }

    #[allow(clippy::too_many_arguments)]
    fn data_beats(&mut self, i: usize, dbid: u16, opcode: u8, resp: u8, line: &Line, ids: &[u8], be: u64) {
        let id = self.rns[i].id;
        for &d in ids {
            let h = usize::from(d >> 1) * 4;
            let mut data = [0u64; 4];
            data.copy_from_slice(&line[h..h + 4]);
            self.send_hn(i, Flit { ch: Ch::Dat, src: id, tgt: HN, txn: dbid, opcode, resp, data_id: d, be, data, ..Default::default() });
        }
    }

    fn rn_copyback(&mut self, i: usize) {
        let t = self.rns[i].tx.clone().unwrap();
        let (op, line) = (t.op, t.line);
        let cur = self.rns[i].st[line];
        let data = self.rns[i].data[line];
        let dbid = t.dbid.unwrap();
        let (resp, to) = match (op, cur) {
            (WRITE_BACK_FULL, St::UD) => (0b110, St::I),
            (WRITE_BACK_FULL, St::SD) => (0b111, St::I),
            (WRITE_CLEAN_FULL, St::UD) => (0b110, if self.rng.pct(70) { St::UC } else { St::SC }),
            (WRITE_CLEAN_FULL, St::SD) => (0b111, St::SC),
            (WRITE_EVICT_FULL, St::UC) => (0b010, St::I),
            // a snoop kept a clean copy: the data goes with the state it has now (Table 4-27 `_UC` / `_SC`)
            (WRITE_BACK_FULL | WRITE_EVICT_FULL, St::SC) => (0b001, St::I),
            (WRITE_BACK_FULL, St::UC) => (0b010, St::I),
            (WRITE_CLEAN_FULL, St::UC) => (0b010, St::UC),
            (WRITE_CLEAN_FULL, St::SC) => (0b001, St::SC),
            _ => (0b000, St::I),
        };
        let payload = if resp == 0 { [0; WORDS] } else { data };
        self.data_beats(i, dbid, COPY_BACK_WR_DATA, resp, &payload, &[0, 2], FULLBE);
        // CopyBackWrData_I: a snoop took the dirty data (or the line is clean now); the requester ends Invalid
        if cur != St::I {
            self.rn_state(i, line, to, Why::Req { opc: op, resp });
        }
        self.stats.evicts += 1;
        self.stats.ops += 1;
        self.rns[i].tx.as_mut().unwrap().stage = RS::Done;
    }

    fn rn_write_data(&mut self, i: usize) {
        let t = self.rns[i].tx.clone().unwrap();
        if t.wdata_sent || t.dbid.is_none() {
            // Comp after DBIDResp (separate responses): the transaction is complete
            if t.wdata_sent && t.comp {
                self.stats.ops += 1;
                self.rns[i].tx.as_mut().unwrap().stage = RS::Done;
            }
            return;
        }
        let (mask, vals) = t.store.unwrap();
        let dbid = t.dbid.unwrap();
        let line = t.line;
        let mut payload = [0u64; WORDS];
        for w in 0..WORDS {
            if mask >> w & 1 != 0 {
                payload[w] = vals[w];
            }
        }
        if t.op == WRITE_UNIQUE_PTL {
            let upper = mask & 0xF0 != 0;
            let id = if upper { 2 } else { 0 };
            let be_words = if upper { mask >> 4 } else { mask & 0xF };
            let mut be = 0u64;
            for w in 0..4 {
                if be_words >> w & 1 != 0 {
                    be |= 0xFFu64 << (w * 8);
                }
            }
            self.data_beats(i, dbid, NON_COPY_BACK_WR_DATA, 0, &payload, &[id], be);
        } else {
            self.data_beats(i, dbid, NON_COPY_BACK_WR_DATA, 0, &payload, &[0, 2], FULLBE);
        }
        let _ = line;
        let tm = self.rns[i].tx.as_mut().unwrap();
        tm.wdata_sent = true;
        if tm.comp {
            self.stats.ops += 1;
            tm.stage = RS::Done;
        }
    }

    // ----- snoops at the RN ----------------------------------------------------------------------------------------------------------

    fn rn_snoop(&mut self, i: usize, f: Flit) {
        let line = self.line_of(f.addr);
        let st = self.rns[i].st[line];
        let data = self.rns[i].data[line];
        let opc = f.opcode;
        let pick = |rng: &mut Rng, v: &[St]| v[rng.below(v.len() as u64) as usize];
        let to = match (opc, st) {
            (_, St::I) => St::I,
            (_, St::UCE | St::UDP) => St::I,
            (SNP_ONCE, St::UC) => pick(&mut self.rng, &[St::UC, St::SC, St::I]),
            (SNP_ONCE, St::UD) => pick(&mut self.rng, &[St::UD, St::SD, St::SC, St::I]),
            (SNP_ONCE, St::SC) => pick(&mut self.rng, &[St::SC, St::I]),
            (SNP_ONCE, St::SD) => pick(&mut self.rng, &[St::SD, St::SC, St::I]),
            (SNP_CLEAN | SNP_SHARED | SNP_NOT_SHARED_DIRTY, St::UC) => pick(&mut self.rng, &[St::SC, St::I]),
            (SNP_CLEAN | SNP_SHARED | SNP_NOT_SHARED_DIRTY, St::UD | St::SD) => {
                if f.dngsd {
                    pick(&mut self.rng, &[St::SC, St::I])
                } else {
                    pick(&mut self.rng, &[St::SD, St::SC, St::I])
                }
            }
            (SNP_CLEAN | SNP_SHARED | SNP_NOT_SHARED_DIRTY, St::SC) => pick(&mut self.rng, &[St::SC, St::I]),
            (SNP_CLEAN_SHARED, St::UC) => pick(&mut self.rng, &[St::UC, St::SC, St::I]),
            (SNP_CLEAN_SHARED, St::UD) => pick(&mut self.rng, &[St::UC, St::SC, St::I]),
            (SNP_CLEAN_SHARED, St::SC | St::SD) => pick(&mut self.rng, &[St::SC, St::I]),
            _ => St::I,
        };
        let dirty = st.dirty();
        let pd = dirty && !to.dirty() && opc != SNP_MAKE_INVALID;
        let need_data = dirty && opc != SNP_MAKE_INVALID;
        let optional = !dirty && matches!(st, St::UC | St::SC) && !matches!(opc, SNP_MAKE_INVALID | SNP_CLEAN_INVALID | SNP_CLEAN_SHARED) && (self.rng.pct(60) || (st == St::SC && f.ret_to_src));
        let with_data = need_data || optional;
        // Resp encoding: bit 2 PassDirty; low bits the final state (UC and UD share 0b010)
        let sbits = match to {
            St::I => 0b000,
            St::SC => 0b001,
            St::UC | St::UCE | St::UD | St::UDP => 0b010,
            St::SD => 0b011,
        };
        let resp = sbits | if pd { 0b100 } else { 0 };
        let id = self.rns[i].id;
        self.stats.snoops += 1;
        self.snoop_snaps.insert((i, f.txn), self.golden[line]);
        if with_data {
            let ids = [0u8, 2];
            for d in ids {
                let h = usize::from(d >> 1) * 4;
                let mut dd = [0u64; 4];
                dd.copy_from_slice(&data[h..h + 4]);
                self.send_hn(i, Flit { ch: Ch::Dat, src: id, tgt: HN, txn: f.txn, opcode: SNP_RESP_DATA, resp, data_id: d, be: FULLBE, data: dd, ..Default::default() });
            }
        } else {
            self.send_hn(i, Flit { ch: Ch::Rsp, src: id, tgt: HN, txn: f.txn, opcode: SNP_RESP, resp, ..Default::default() });
        }
        if st != to {
            let a = self.addr(line);
            self.rns[i].st[line] = to;
            self.emit(Ev::State { node: id, addr: a, from: st, to, why: Why::Snoop { opc, dat: with_data, resp, dngsd: f.dngsd } });
            self.touched.push(line);
        }
    }

    // ================================================================================================================================
    // HN
    // ================================================================================================================================

    fn hn_used(&self) -> usize {
        self.htx.iter().filter(|t| t.is_some()).count()
    }

    fn hn_step(&mut self) {
        // PCrdGrant for waiting requesters when a slot is free
        while !self.waiters.is_empty() && self.hn_used() + (self.reserved as usize) < TRACKERS {
            let (l, p) = self.waiters.pop_front().unwrap();
            self.reserved += 1;
            let id = self.rns[l].id;
            self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: id, opcode: PCRD_GRANT, pcrd: p, ..Default::default() });
        }
        // start queued jobs
        for line in 0..self.queue.len() {
            if self.lock[line].is_none()
                && let Some(&id) = self.queue[line].front() {
                    self.queue[line].pop_front();
                    self.lock[line] = Some(id);
                    self.hn_begin(id);
                }
        }
        // jobs waiting for pending copy-backs
        for id in 0..TRACKERS {
            if self.htx[id].as_ref().is_some_and(|t| t.phase == Ph::WaitWb) && self.wb_pending[self.htx[id].as_ref().unwrap().line] == 0 {
                self.hn_after_snoops(id);
            }
        }
        // receive: requests, responses, data from every RN, and from the SN
        for l in 0..self.n_rn {
            if let Some(f) = self.pop(l, Dir::AtoB, Ch::Req) {
                self.hn_req(l, f);
            }
            if let Some(f) = self.pop(l, Dir::AtoB, Ch::Rsp) {
                self.hn_rsp(l, f);
            }
            if let Some(f) = self.pop(l, Dir::AtoB, Ch::Dat) {
                self.hn_dat(l, f);
            }
        }
        let sl = self.n_rn;
        if let Some(f) = self.pop(sl, Dir::BtoA, Ch::Rsp) {
            self.hn_sn_rsp(f);
        }
        if let Some(f) = self.pop(sl, Dir::BtoA, Ch::Dat) {
            self.hn_sn_dat(f);
        }
    }

    fn alloc(&self) -> Option<usize> {
        self.htx.iter().position(Option::is_none)
    }

    fn hn_req(&mut self, l: usize, f: Flit) {
        if f.opcode == PCRD_RETURN {
            self.reserved = self.reserved.saturating_sub(1);
            return;
        }
        // PrefetchTgt goes to a Subordinate and has no response, no Retry and no tracker (E.b 2.3.6, 2.11); one that reaches the Home is discarded (E.b 9.4.5)
        if f.opcode == PREFETCH_TGT {
            return;
        }
        let rid = self.rns[l].id;
        let full = self.hn_used() + (self.reserved as usize) >= TRACKERS;
        if f.allow_retry {
            if full || self.rng.pct(self.cfg.retry_pct) {
                let p = self.rng.below(3) as u8;
                self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: f.txn, opcode: RETRY_ACK, pcrd: p, ..Default::default() });
                self.waiters.push_back((l, p));
                return;
            }
        } else {
            self.reserved = self.reserved.saturating_sub(1);
        }
        let Some(id) = self.alloc() else {
            // cannot happen: a granted credit has a reserved slot
            self.error("home tracker overflow".to_string());
            return;
        };
        let line = self.line_of(f.addr);
        let t = HTx {
            link: l,
            txn: f.txn,
            op: f.opcode,
            line,
            exp_ack: f.exp_ack,
            phase: Ph::Queued,
            targets: Vec::new(),
            snp_out: 0,
            pd: None,
            any: None,
            retained: false,
            snap: [0; WORDS],
            mem: None,
            mem_beats: 0,
            pending_pd_write: false,
            wdata: [0; WORDS],
            wbe: [0; WORDS],
            wbeats: 0,
            combined: false,
            sent_dbid: false,
            snp_partial: BTreeMap::new(),
        };
        self.htx[id] = Some(t);
        match f.opcode {
            WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL => {
                // copy-backs need no snoops and bypass the line lock
                self.wb_pending[line] += 1;
                let t = self.htx[id].as_mut().unwrap();
                t.phase = Ph::CbData;
                self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: f.txn, opcode: COMP_DBID_RESP, dbid: id as u16, ..Default::default() });
            }
            EVICT => {
                self.dir[line] &= !bit(l);
                self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: f.txn, opcode: COMP, dbid: id as u16, ..Default::default() });
                self.htx[id] = None;
            }
            _ => self.queue[line].push_back(id),
        }
    }

    fn snoop_for(&mut self, op: u8) -> Option<(u8, bool)> {
        let alt = self.rng.pct(30);
        let pick = |rng: &mut Rng, v: &[u8]| v[rng.below(v.len() as u64) as usize];
        Some(match op {
            READ_ONCE => (if alt { pick(&mut self.rng, &[SNP_CLEAN, SNP_NOT_SHARED_DIRTY, SNP_SHARED]) } else { SNP_ONCE }, false),
            READ_CLEAN => (if alt { pick(&mut self.rng, &[SNP_NOT_SHARED_DIRTY, SNP_SHARED]) } else { SNP_CLEAN }, true),
            READ_NOT_SHARED_DIRTY => (if alt { pick(&mut self.rng, &[SNP_CLEAN, SNP_SHARED]) } else { SNP_NOT_SHARED_DIRTY }, true),
            READ_SHARED => (if alt { pick(&mut self.rng, &[SNP_CLEAN, SNP_NOT_SHARED_DIRTY]) } else { SNP_SHARED }, false),
            READ_UNIQUE => (if alt { SNP_CLEAN_INVALID } else { SNP_UNIQUE }, false),
            CLEAN_UNIQUE => (if alt { SNP_UNIQUE } else { SNP_CLEAN_INVALID }, false),
            MAKE_UNIQUE | MAKE_INVALID => (if alt { pick(&mut self.rng, &[SNP_UNIQUE, SNP_CLEAN_INVALID]) } else { SNP_MAKE_INVALID }, false),
            // CleanSharedPersist is answered with Comp like CleanShared (E.b 2.3.5: the Home returns Comp), its snoop is the same
            CLEAN_SHARED | CLEAN_SHARED_PERSIST => (SNP_CLEAN_SHARED, false),
            CLEAN_INVALID => (if alt { SNP_UNIQUE } else { SNP_CLEAN_INVALID }, false),
            WRITE_UNIQUE_FULL => (if alt { pick(&mut self.rng, &[SNP_UNIQUE, SNP_CLEAN_INVALID]) } else { SNP_MAKE_INVALID }, false),
            WRITE_UNIQUE_PTL => (if alt { SNP_UNIQUE } else { SNP_CLEAN_INVALID }, false),
            _ => return None,
        })
    }

    fn hn_begin(&mut self, id: usize) {
        let (line, op, link) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.op, t.link)
        };
        let mut targets: Vec<usize> = Vec::new();
        let snoop = self.snoop_for(op);
        if snoop.is_some() {
            targets = (0..self.cfg.n_rnf).filter(|&r| r != link && self.dir[line] & bit(r) != 0).collect();
            for k in (1..targets.len()).rev() {
                let j = self.rng.below(k as u64 + 1) as usize;
                targets.swap(k, j);
            }
            if op == READ_UNIQUE && !targets.is_empty() && self.fault(ChiFault::MissingSnoop) {
                targets.remove(0);
            }
        }
        let (so, dngsd) = snoop.unwrap_or((0, false));
        let rts = self.rng.pct(20);
        let snap = self.golden[line];
        for &r in &targets {
            let txn = self.snp_ctr[r];
            self.snp_ctr[r] = (txn + 1) & 0xFFF;
            let rid = self.rns[r].id;
            let addr = self.addr(line);
            self.snp_map.insert((r, txn), id);
            self.send_rn(r, Flit { ch: Ch::Snp, src: HN, tgt: rid, txn, opcode: so, addr, ret_to_src: rts, dngsd, ..Default::default() });
        }
        let t = self.htx[id].as_mut().unwrap();
        t.snap = snap;
        t.snp_out = targets.len() as u32;
        t.targets = targets;
        t.phase = Ph::Snoop;
        if t.snp_out == 0 {
            self.hn_snoops_done(id);
        }
    }

    fn hn_snoop_resp(&mut self, l: usize, f: Flit) {
        // `f` is a complete snoop response (RSP) or the last data beat (DAT)
        let Some(id) = self.snp_map.remove(&(l, f.txn)) else {
            self.error("snoop response for an unknown snoop".to_string());
            return;
        };
        let state = f.resp & 3;
        let retained = state != 0;
        let snap = self.snoop_snaps.remove(&(l, f.txn));
        let t = self.htx[id].as_mut().unwrap();
        t.retained |= retained;
        if let Some(s) = snap {
            t.snap = s;
        }
        t.snp_out -= 1;
        if !retained {
            self.dir[t.line] &= !bit(l);
        }
        if t.snp_out == 0 {
            self.hn_snoops_done(id);
        }
    }

    fn hn_snoops_done(&mut self, id: usize) {
        let t = self.htx[id].as_mut().unwrap();
        t.phase = Ph::WaitWb;
        if self.wb_pending[t.line] == 0 {
            self.hn_after_snoops(id);
        }
    }

    /// Snoops done and no copy-back in flight: obtain the data, write back dirty data, answer.
    fn hn_after_snoops(&mut self, id: usize) {
        let (line, op) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.op)
        };
        // stale-data fault: the dirty snoop data is dropped
        if matches!(op, READ_UNIQUE | READ_SHARED) && self.htx[id].as_ref().unwrap().pd.is_some() && self.fault(ChiFault::StaleData) {
            let t = self.htx[id].as_mut().unwrap();
            t.pd = None;
            t.any = None;
        }
        let t = self.htx[id].as_mut().unwrap();
        let have = t.pd.or(t.any);
        let needs_sn_read = match op {
            READ_NO_SNP => true,
            READ_ONCE | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL => have.is_none(),
            _ => false,
        };
        if needs_sn_read {
            t.phase = Ph::SnRd;
            self.sn_read(id, line);
            return;
        }
        t.mem = have;
        self.hn_data_ready(id);
    }

    fn sn_txn(&mut self, id: usize) -> u16 {
        let txn = self.sn_ctr;
        self.sn_ctr = (txn + 1) & 0x3FF;
        self.sn_map.insert(txn, id);
        txn
    }

    fn sn_read(&mut self, id: usize, line: usize) {
        let txn = self.sn_txn(id);
        let addr = self.addr(line);
        self.put(self.n_rn, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn, opcode: READ_NO_SNP, addr, size: 6, allow_retry: true, mem_attr: 0b0101, ret_nid: HN, ret_txn: txn, ..Default::default() });
    }

    fn sn_write(&mut self, id: usize, line: usize, data: Line) {
        let txn = self.sn_txn(id);
        let addr = self.addr(line);
        self.put(self.n_rn, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn, opcode: WRITE_NO_SNP_FULL, addr, size: 6, allow_retry: true, mem_attr: 0b0101, ..Default::default() });
        // the data follows the SN's CompDBIDResp; remember it
        let t = self.htx[id].as_mut().unwrap();
        t.wdata = data;
    }

    /// Have the line data (from the snoops or the SN): finish the request.
    fn hn_data_ready(&mut self, id: usize) {
        let (op, line, link) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.line, t.link)
        };
        let t = self.htx[id].as_mut().unwrap();
        let retained = t.retained;
        let pd = t.pd;
        let others = self.dir[line] & !bit(link) != 0;
        match op {
            READ_ONCE | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | READ_NO_SNP => {
                // does the requester take the dirty line?
                let pass = pd.is_some() && self.rng.pct(60) && matches!(op, READ_SHARED | READ_UNIQUE | READ_NOT_SHARED_DIRTY) && !(op == READ_NOT_SHARED_DIRTY && (others || retained));
                if let (Some(d), false) = (pd, pass) {
                    let t = self.htx[id].as_mut().unwrap();
                    t.pending_pd_write = true;
                    t.phase = Ph::SnWr;
                    self.sn_write(id, line, d);
                    return;
                }
                self.hn_reply(id, pass);
            }
            CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_SHARED_PERSIST | CLEAN_INVALID => {
                if let Some(d) = pd {
                    let t = self.htx[id].as_mut().unwrap();
                    t.pending_pd_write = true;
                    t.phase = Ph::SnWr;
                    self.sn_write(id, line, d);
                    return;
                }
                self.hn_reply(id, false);
            }
            MAKE_UNIQUE | MAKE_INVALID => self.hn_reply(id, false),
            WRITE_UNIQUE_FULL | WRITE_UNIQUE_PTL | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL => {
                let t = self.htx[id].as_mut().unwrap();
                if !t.sent_dbid {
                    t.sent_dbid = true;
                    t.combined = self.rng.pct(50);
                    let (rid, txn, comb) = (self.rns[link].id, t.txn, t.combined);
                    let opc = if comb { COMP_DBID_RESP } else { DBID_RESP };
                    t.phase = Ph::WaitData;
                    self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: opc, dbid: id as u16, ..Default::default() });
                }
            }
            _ => {}
        }
    }

    /// Send the response of a read / dataless request. `pass` = the requester receives the dirty line.
    fn hn_reply(&mut self, id: usize, pass: bool) {
        let (op, line, link, txn, snap, exp_ack) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.line, t.link, t.txn, t.snap, t.exp_ack)
        };
        let rid = self.rns[link].id;
        let others = self.dir[line] & !bit(link) != 0;
        let data = {
            let t = self.htx[id].as_ref().unwrap();
            t.mem.unwrap_or(snap)
        };
        let resp: u8 = match op {
            READ_ONCE | READ_NO_SNP => 0b000,
            READ_CLEAN => {
                if others {
                    0b001
                } else {
                    0b010
                }
            }
            READ_NOT_SHARED_DIRTY => {
                if pass {
                    0b110
                } else if others {
                    0b001
                } else {
                    0b010
                }
            }
            READ_SHARED => match (pass, others) {
                (true, true) => 0b111,
                (true, false) => 0b110,
                (false, true) => 0b001,
                (false, false) => 0b010,
            },
            READ_UNIQUE => {
                if pass {
                    0b110
                } else {
                    0b010
                }
            }
            CLEAN_UNIQUE => 0b010,
            MAKE_UNIQUE => 0b110,
            _ => 0b000,
        };
        // the requester's copy is tracked from now on
        if matches!(op, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE) && link < self.cfg.n_rnf {
            self.dir[line] |= bit(link);
        }
        let dbid = id as u16;
        if matches!(op, READ_ONCE | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | READ_NO_SNP) {
            self.snaps.insert((link, txn), self.htx[id].as_ref().unwrap().snap);
            for d in [0u8, 2] {
                let h = usize::from(d >> 1) * 4;
                let mut dd = [0u64; 4];
                dd.copy_from_slice(&data[h..h + 4]);
                self.send_rn(link, Flit { ch: Ch::Dat, src: HN, tgt: rid, txn, opcode: COMP_DATA, resp, dbid, home_nid: HN, data_id: d, data: dd, ..Default::default() });
            }
        } else {
            self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: COMP, resp, dbid, ..Default::default() });
        }
        if exp_ack {
            self.htx[id].as_mut().unwrap().phase = Ph::WaitAck;
        } else {
            self.hn_done(id);
        }
    }

    fn hn_done(&mut self, id: usize) {
        let t = self.htx[id].take().unwrap();
        if self.lock[t.line] == Some(id) {
            self.lock[t.line] = None;
        }
    }

    fn hn_rsp(&mut self, l: usize, f: Flit) {
        match f.opcode {
            SNP_RESP => self.hn_snoop_resp(l, f),
            COMP_ACK => {
                let id = usize::from(f.txn);
                if id < TRACKERS && self.htx[id].as_ref().is_some_and(|t| t.phase == Ph::WaitAck && t.link == l) {
                    self.hn_done(id);
                }
            }
            _ => {}
        }
    }

    fn hn_dat(&mut self, l: usize, f: Flit) {
        match f.opcode {
            SNP_RESP_DATA => {
                let key = (l, f.txn);
                let Some(&id) = self.snp_map.get(&key) else { return };
                let t = self.htx[id].as_mut().unwrap();
                let e = t.snp_partial.entry(key).or_insert((0, [0; WORDS]));
                let h = usize::from(f.data_id >> 1) * 4;
                e.1[h..h + 4].copy_from_slice(&f.data);
                e.0 |= 1 << (f.data_id >> 1);
                if e.0 == 0b11 {
                    let (_, data) = t.snp_partial.remove(&key).unwrap();
                    // Dirty data of a request that never hands the line on goes to memory at once: the snoopee may keep a Unique copy and
                    // write newer data back before this request finishes, which must reach memory after this older data
                    let write_now = f.resp & 4 != 0 && matches!(t.op, READ_ONCE | READ_CLEAN | CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_SHARED_PERSIST | CLEAN_INVALID);
                    let line = t.line;
                    if f.resp & 4 != 0 && !write_now {
                        t.pd = Some(data);
                    } else {
                        t.any = Some(data);
                    }
                    if write_now {
                        self.hn_background_write(line, data);
                    }
                    self.hn_snoop_resp(l, f);
                }
            }
            COPY_BACK_WR_DATA | NON_COPY_BACK_WR_DATA => {
                let id = usize::from(f.txn);
                if id >= TRACKERS || self.htx[id].is_none() {
                    return;
                }
                let t = self.htx[id].as_mut().unwrap();
                let h = usize::from(f.data_id >> 1) * 4;
                t.wdata[h..h + 4].copy_from_slice(&f.data);
                t.wbeats |= 1 << (f.data_id >> 1);
                for w in 0..4 {
                    t.wbe[h + w] = (f.be >> (w * 8)) as u8;
                }
                let need = if t.op == WRITE_UNIQUE_PTL || t.op == WRITE_NO_SNP_PTL { 1 } else { 2 };
                if t.wbeats.count_ones() == need {
                    if f.opcode == COPY_BACK_WR_DATA {
                        self.hn_copyback_done(id, f.resp & 7);
                    } else {
                        self.hn_write_done(id);
                    }
                }
            }
            _ => {}
        }
    }

    fn hn_copyback_done(&mut self, id: usize, resp: u8) {
        let t = self.htx[id].take().unwrap();
        self.wb_pending[t.line] -= 1;
        let l = t.link;
        if resp == 0 || t.op != WRITE_CLEAN_FULL {
            self.dir[t.line] &= !bit(l);
        }
        if resp == 0 {
            return;
        }
        if resp & 4 != 0 {
            // PassDirty: the dirty data goes to memory
            self.hn_background_write(t.line, t.wdata);
        }
    }

    /// A write to the SN that no request is waiting for (copy-back data).
    fn hn_background_write(&mut self, line: usize, data: Line) {
        let txn = self.sn_ctr;
        self.sn_ctr = (txn + 1) & 0x3FF;
        self.sn_map.insert(txn, usize::MAX);
        let addr = self.addr(line);
        self.bg.insert(txn, data);
        self.put(self.n_rn, Dir::AtoB, Flit { ch: Ch::Req, src: HN, tgt: SN, txn, opcode: WRITE_NO_SNP_FULL, addr, size: 6, allow_retry: true, mem_attr: 0b0101, ..Default::default() });
    }

    fn hn_write_done(&mut self, id: usize) {
        // data of a WriteUnique / WriteNoSnp from the RN-I is complete: merge, order, write to the SN
        let (op, line, link, txn, base_snap) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.line, t.link, t.txn, t.mem.or(t.pd).or(t.any))
        };
        let _ = txn;
        let zero_fill = op == WRITE_NO_SNP_PTL && self.fault(ChiFault::PtlZeroFill);
        let t = self.htx[id].as_ref().unwrap();
        // E.b 2.10.3: a deasserted byte enable "must not be updated in memory", so a partial write merges into the line read before
        let mut merged = match op {
            WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL if !zero_fill => base_snap.unwrap_or(self.golden[line]),
            _ => [0; WORDS],
        };
        for w in 0..WORDS {
            // only the bytes whose enable is asserted are written (E.b 2.10.3); a Full write has them all
            let be = if matches!(op, WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL) { 0xFF } else { t.wbe[w] };
            let m = (0..8).fold(0u64, |m, b| if be >> b & 1 != 0 { m | 0xFF << (b * 8) } else { m });
            merged[w] = merged[w] & !m | t.wdata[w] & m;
            self.golden[line][w] = self.golden[line][w] & !m | t.wdata[w] & m;
        }
        let combined = t.combined;
        let (rid, ttxn) = (self.rns[link].id, t.txn);
        // the memory image the partial write leaves (the line read before with the enabled bytes replaced) is the golden line: nothing else wrote the line since the
        // read (the line is locked), so a merge that loses bytes is seen here, whatever the later reads show
        if matches!(op, WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL) && merged != self.golden[line] {
            let g = self.golden[line];
            self.error(format!("partial write {op:#x} of line {line} leaves {merged:x?} in memory, golden {g:x?}"));
        }
        if !combined {
            self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: ttxn, opcode: COMP, dbid: id as u16, ..Default::default() });
        }
        let tm = self.htx[id].as_mut().unwrap();
        tm.phase = Ph::SnWr;
        tm.pending_pd_write = false;
        self.sn_write(id, line, merged);
    }

    // ----- responses from the SN ---------------------------------------------------------------------------------------------------

    fn hn_sn_rsp(&mut self, f: Flit) {
        if f.opcode != COMP_DBID_RESP {
            return;
        }
        let Some(&id) = self.sn_map.get(&f.txn) else { return };
        if id == usize::MAX {
            let data = self.bg.remove(&f.txn).unwrap();
            self.sn_map.remove(&f.txn);
            self.sn_send_data(f.dbid, data);
            return;
        }
        self.sn_map.remove(&f.txn);
        let data = self.htx[id].as_ref().unwrap().wdata;
        self.sn_send_data(f.dbid, data);
        // the write is on its way: continue
        let (op, pending) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.pending_pd_write)
        };
        if pending {
            self.htx[id].as_mut().unwrap().pending_pd_write = false;
            self.htx[id].as_mut().unwrap().pd = None;
            self.hn_reply_after_write(id);
        } else if matches!(op, WRITE_UNIQUE_FULL | WRITE_UNIQUE_PTL | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL) {
            self.hn_done(id);
        }
    }

    fn hn_reply_after_write(&mut self, id: usize) {
        self.hn_reply(id, false);
    }

    fn sn_send_data(&mut self, dbid: u16, data: Line) {
        for d in [0u8, 2] {
            let h = usize::from(d >> 1) * 4;
            let mut dd = [0u64; 4];
            dd.copy_from_slice(&data[h..h + 4]);
            self.put(self.n_rn, Dir::AtoB, Flit { ch: Ch::Dat, src: HN, tgt: SN, txn: dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: d, be: FULLBE, data: dd, ..Default::default() });
        }
    }

    fn hn_sn_dat(&mut self, f: Flit) {
        if f.opcode != COMP_DATA {
            return;
        }
        let Some(&id) = self.sn_map.get(&f.txn) else { return };
        let t = self.htx[id].as_mut().unwrap();
        let mem = t.mem.get_or_insert([0; WORDS]);
        let h = usize::from(f.data_id >> 1) * 4;
        mem[h..h + 4].copy_from_slice(&f.data);
        t.mem_beats |= 1 << (f.data_id >> 1);
        if t.mem_beats == 0b11 {
            t.mem_beats = 0;
            self.sn_map.remove(&f.txn);
            self.hn_data_ready(id);
        }
    }

    // ================================================================================================================================
    // SN
    // ================================================================================================================================

    fn sn_step(&mut self) {
        let sl = self.n_rn;
        // requests
        if let Some(f) = self.pop(sl, Dir::AtoB, Ch::Req) {
            let line = self.line_of(f.addr);
            let slot = self.sn_tx.iter().position(Option::is_none).expect("SN tracker");
            let kind = f.opcode;
            if kind == WRITE_NO_SNP_FULL {
                self.sn_pending_w[line] += 1;
                self.put(sl, Dir::BtoA, Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: f.txn, opcode: COMP_DBID_RESP, dbid: slot as u16, ..Default::default() });
            }
            let delay = self.now + 1 + self.rng.below(4);
            self.sn_tx[slot] = Some(SnTx { kind, line, src_txn: f.txn, beats: 0, data: [0; WORDS], delay });
        }
        if let Some(f) = self.pop(sl, Dir::AtoB, Ch::Dat) {
            let slot = usize::from(f.txn);
            if let Some(t) = self.sn_tx.get_mut(slot).and_then(Option::as_mut) {
                let h = usize::from(f.data_id >> 1) * 4;
                t.data[h..h + 4].copy_from_slice(&f.data);
                t.beats |= 1 << (f.data_id >> 1);
                if t.beats == 0b11 {
                    let (line, data) = (t.line, t.data);
                    self.mem[line] = data;
                    self.sn_pending_w[line] -= 1;
                    self.sn_tx[slot] = None;
                }
            }
        }
        // reads (wait for older writes to the line)
        for slot in 0..self.sn_tx.len() {
            let Some(t) = self.sn_tx[slot].clone() else { continue };
            if t.kind == READ_NO_SNP && self.now >= t.delay && self.sn_pending_w[t.line] == 0 {
                let data = self.mem[t.line];
                for d in [0u8, 2] {
                    let h = usize::from(d >> 1) * 4;
                    let mut dd = [0u64; 4];
                    dd.copy_from_slice(&data[h..h + 4]);
                    self.put(sl, Dir::BtoA, Flit { ch: Ch::Dat, src: SN, tgt: HN, txn: t.src_txn, opcode: COMP_DATA, data_id: d, data: dd, ..Default::default() });
                }
                self.sn_tx[slot] = None;
            }
        }
    }

    // ================================================================================================================================
    // scoreboard
    // ================================================================================================================================

    fn check_touched(&mut self) {
        if self.touched.is_empty() {
            return;
        }
        let mut lines = std::mem::take(&mut self.touched);
        lines.sort_unstable();
        lines.dedup();
        for line in lines {
            let (mut uniq, mut valid, mut dirty) = (0, 0, 0);
            for i in 0..self.cfg.n_rnf {
                let s = self.rns[i].st[line];
                if s.valid() {
                    valid += 1;
                    if s != St::UCE && self.rns[i].data[line] != self.golden[line] {
                        let (g, d) = (self.golden[line], self.rns[i].data[line]);
                        self.error(format!("rn {i} holds stale copy of line {line} in {s:?}: {d:x?} vs golden {g:x?}"));
                    }
                }
                uniq += usize::from(s.unique());
                dirty += usize::from(s.dirty());
            }
            if uniq > 1 || (uniq == 1 && valid > 1) {
                let v: Vec<St> = (0..self.cfg.n_rnf).map(|i| self.rns[i].st[line]).collect();
                self.error(format!("single-writer violation on line {line}: {v:?}"));
            }
            if dirty > 1 {
                self.error(format!("two dirty owners of line {line}"));
            }
        }
    }
}
