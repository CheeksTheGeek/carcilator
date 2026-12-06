// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level ACE: caching managers, ACE-Lite I/O manager, a snoop-filter interconnect with memory, and the pin-to-event monitor
//! adapter, all on the cycle contract of `types.rs` (a model's registered drive for the coming cycle is `sig`; `clock(reset_n, &other.sig)`
//! consumes the other side's values of the cycle that ends at the edge).
//!
//! Unlike [`crate::ace_sys`] (a transaction-level model that reports events), every handshake here happens on the real channels
//! (AR / R / RACK, AW / W / B / WACK, AC / CR / CD, data on 128-bit beats), so RTL can sit on any port. Four things are *not* on pins and live
//! in a shared [`World`] (a process-level side channel, never a protocol signal):
//!
//! * the golden data of every line and the cache state / data of the caching managers (the independent scoreboard: a load hit, a line
//!   delivered to a cache or a ReadOnce is compared with the golden value; after every cycle single-writer / multiple-reader and
//!   "every valid copy equals golden" are verified on the managers' real states, never on the snoop filter);
//! * the cache-state report queue (`Ev::Trans`): each report carries the manager's cycle number, the monitor processes the reports
//!   of cycle `c - 1` before the bus events of cycle `c`, so the result does not depend on the order in which the models are evaluated
//!   within an edge, and a report always follows the bus event that caused it.
//!
//! Unknown (X) data bits: `AceM::wxd` / `cdxd` and `AceS::rxd` carry a per-bit mask of the unknown bits of a data beat (the value bits there are 0).
//! The interconnect keeps the mask with its memory, merges it with WriteUnique, hands it on through snoop data, and the caching managers keep it
//! with their lines; the golden line has a mask too (`World::golden_x`), so a line is only correct when value and mask both match.
//!
//! Faults (one-shot, armed at a cycle): `StaleData` / `MissingSnoop` in the interconnect, `IllegalState` / `MissingRack` in a manager.

use crate::ace::*;
use crate::ace_sys::{BASE, LINE_BYTES, WORDS};
use crate::types::{INCR, Rng};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

pub const DB: usize = 16;
pub const BEATS: usize = LINE_BYTES / DB;
pub type Line = [u64; WORDS];

pub fn line_to_bytes(l: &Line) -> [u8; LINE_BYTES] {
    let mut b = [0u8; LINE_BYTES];
    for (w, x) in l.iter().enumerate() {
        b[8 * w..8 * w + 8].copy_from_slice(&x.to_le_bytes());
    }
    b
}

pub fn bytes_to_line(b: &[u8; LINE_BYTES]) -> Line {
    let mut l = [0u64; WORDS];
    for (w, x) in l.iter_mut().enumerate() {
        *x = u64::from_le_bytes(b[8 * w..8 * w + 8].try_into().unwrap());
    }
    l
}

/// The initial value of a memory line.
pub fn init_line(l: usize) -> Line {
    let mut v = [0u64; WORDS];
    for (w, x) in v.iter_mut().enumerate() {
        *x = 0x1000_0000 + (l * WORDS + w) as u64;
    }
    v
}

/// Prefix of a scoreboard message whose value planes agree and only the unknown-bit masks differ (unknown bits lost or invented).
fn xonly(a: &Line, b: &Line) -> &'static str {
    if a == b { "X-MASK MISMATCH: " } else { "" }
}

pub fn line_addr(line: usize) -> u64 {
    BASE + (line * LINE_BYTES) as u64
}

fn addr_line(a: u64) -> usize {
    ((a - BASE) as usize) / LINE_BYTES
}

/// Signals driven by a manager (and the acknowledges / snoop responses it gives).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AceM {
    pub awvalid: bool,
    pub awid: u32,
    pub awaddr: u64,
    pub awlen: u8,
    pub awsize: u8,
    pub awburst: u8,
    pub awcache: u8,
    pub awdomain: u8,
    pub awsnoop: u8,
    pub awbar: u8,
    pub awunique: bool,
    pub awlock: bool,
    pub wvalid: bool,
    pub wdata: [u8; DB],
    /// Per-bit unknown mask of `wdata` (and `cddata` below).
    pub wxd: [u8; DB],
    pub wstrb: u16,
    pub wlast: bool,
    pub bready: bool,
    pub arvalid: bool,
    pub arid: u32,
    pub araddr: u64,
    pub arlen: u8,
    pub arsize: u8,
    pub arburst: u8,
    pub arcache: u8,
    pub ardomain: u8,
    pub arsnoop: u8,
    pub arbar: u8,
    pub arlock: bool,
    pub rready: bool,
    pub rack: bool,
    pub wack: bool,
    pub acready: bool,
    pub crvalid: bool,
    pub crresp: u8,
    pub cdvalid: bool,
    pub cddata: [u8; DB],
    pub cdxd: [u8; DB],
    pub cdlast: bool,
}

/// Signals driven by the interconnect towards a manager.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AceS {
    pub awready: bool,
    pub wready: bool,
    pub bvalid: bool,
    pub bid: u32,
    pub bresp: u8,
    pub arready: bool,
    pub rvalid: bool,
    pub rid: u32,
    pub rdata: [u8; DB],
    pub rxd: [u8; DB],
    pub rresp: u8,
    pub rlast: bool,
    pub acvalid: bool,
    pub acaddr: u64,
    pub acsnoop: u8,
    pub acprot: u8,
    pub crready: bool,
    pub cdready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinFault {
    /// The interconnect answers a ReadUnique / ReadShared from memory although a snooped cache passed dirty data.
    StaleData,
    /// A manager installs UniqueClean after a ReadShared that returned IsShared.
    IllegalState,
    /// The interconnect skips one holder when it snoops for a ReadUnique.
    MissingSnoop,
    /// A manager never sends `RACK` for one read.
    MissingRack,
    /// The interconnect never registers an Exclusive Load at its PoS exclusive monitor (and so fails the Exclusive Store that follows).
    ExclNoSet,
    /// The interconnect answers a ReadShared without `ARLOCK` with EXOKAY.
    ExclOkayNoLock,
    /// A manager issues a DVM message with a cacheable `ARCACHE` (DVM-1).
    DvmBadCache,
    /// A manager's second DVM message part has another ID than the first (DVM-2).
    DvmSplitId,
    /// The interconnect distributes a DVM message with a flipped payload bit (DVM-3).
    DvmBadPayload,
    /// The interconnect answers a DVM message after the first recipient only (DVM-4).
    DvmShortRound,
    /// The interconnect sends the DVM Complete of a Sync to a Manager that initiated no Sync (DVM-5); with a lone ACE Manager a second Complete follows the
    /// genuine one (the interconnect's answer to a Sync with no recipient, H D13.2.2 step 7, is legal and must not be reported).
    DvmEarlyComplete,
    /// The interconnect attributes a recipient's DVM Complete to the first Sync it answered that lists the recipient, not to the oldest Sync that reached the recipient
    /// (the pre-fix behaviour): with Syncs of two initiators in flight it completes one of them before a recipient did (DVM-5).
    DvmSyncAttribution,
    /// The interconnect returns a line with unknown bits as known (the unknown mask is dropped once).
    XLost,
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the shared world (scoreboard side channel)

pub struct World {
    pub n_ports: usize,
    pub n_lines: usize,
    pub golden: Vec<Line>,
    /// Unknown-bit mask of the golden line (bitwise per word; the value bits there are 0).
    pub golden_x: Vec<Line>,
    pub st: Vec<Vec<St>>,
    pub data: Vec<Vec<Line>>,
    /// Unknown-bit masks of the managers' cached lines.
    pub xd: Vec<Vec<Line>>,
    /// Cache-state reports (manager cycle, event) waiting for the monitor.
    pub reports: VecDeque<(u64, Ev)>,
    pub errors: Vec<String>,
    pub done: Vec<bool>,
    pub ops: Vec<u64>,
    /// Exclusive Stores that passed / failed; barrier pairs completed.
    pub excl: [u64; 2],
    pub bars: u64,
    /// DVM message transactions answered, DVM Syncs completed.
    pub dvm: [u64; 2],
    touched: Vec<usize>,
}

pub type Shared = Arc<Mutex<World>>;

impl World {
    pub fn new(n_ports: usize, n_lines: usize) -> Shared {
        Arc::new(Mutex::new(World {
            n_ports,
            n_lines,
            golden: (0..n_lines).map(init_line).collect(),
            golden_x: vec![[0; WORDS]; n_lines],
            st: vec![vec![St::I; n_lines]; n_ports],
            data: vec![vec![[0; WORDS]; n_lines]; n_ports],
            xd: vec![vec![[0; WORDS]; n_lines]; n_ports],
            reports: VecDeque::new(),
            errors: Vec::new(),
            done: vec![false; n_ports],
            ops: vec![0; n_ports],
            excl: [0; 2],
            bars: 0,
            dvm: [0; 2],
            touched: Vec::new(),
        }))
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn error(&mut self, cyc: u64, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &format_args!("error"), std::panic::Location::caller()) {
            return;
        }
        if self.errors.len() < 50 {
            self.errors.push(format!("cycle {cyc}: {msg}"));
        }
    }

    fn touch(&mut self, line: usize) {
        self.touched.push(line);
    }

    /// Single-writer / multiple-reader and "every valid copy equals the golden line" on the managers' real states.
    pub fn check_touched(&mut self, cyc: u64) {
        let mut lines = std::mem::take(&mut self.touched);
        lines.sort_unstable();
        lines.dedup();
        for line in lines {
            let (mut uniq, mut valid, mut dirty) = (0, 0, 0);
            for m in 0..self.n_ports {
                let s = self.st[m][line];
                if s.valid() {
                    valid += 1;
                    if self.data[m][line] != self.golden[line] || self.xd[m][line] != self.golden_x[line] {
                        let (g, d, gx, dx) = (self.golden[line], self.data[m][line], self.golden_x[line], self.xd[m][line]);
                        self.error(cyc, format!("{}mgr {m} holds stale copy of line {line} in {s:?}: {d:x?} (unknown bits {dx:x?}) vs golden {g:x?} (unknown bits {gx:x?})", xonly(&d, &g)));
                    }
                }
                uniq += usize::from(s.unique());
                dirty += usize::from(s.dirty());
            }
            if uniq > 1 || (uniq == 1 && valid > 1) {
                let v: Vec<St> = (0..self.n_ports).map(|m| self.st[m][line]).collect();
                self.error(cyc, format!("single-writer violation on line {line}: {v:?}"));
            }
            if dirty > 1 {
                let v: Vec<St> = (0..self.n_ports).map(|m| self.st[m][line]).collect();
                self.error(cyc, format!("two dirty owners of line {line}: {v:?}"));
            }
        }
    }

    pub fn all_done(&self) -> bool {
        self.done.iter().all(|d| *d)
    }
}

fn lock(w: &Shared) -> std::sync::MutexGuard<'_, World> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------------------------------------------
// caching manager

#[derive(Clone, Debug)]
pub struct PinMgrCfg {
    pub idx: usize,
    pub n_lines: usize,
    /// Lines `0..store_lines` may be stored to (and so written back); the others are loaded and cleaned only.
    pub store_lines: usize,
    pub seed: u64,
    pub issue_pct: u32,
    pub n_ops: u64,
    pub fault: Option<PinFault>,
    pub fault_at: u64,
    /// Percent of the operations that are steps of an exclusive sequence (H D9.2).
    pub excl_pct: u32,
    /// Percent of the operations that are DVM messages (one or two parts, Syncs).
    pub dvm_pct: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Addr,
    WData,
    Resp,
    Ack,
}

#[derive(Clone, Debug)]
struct Op {
    kind: Kind,
    line: usize,
    id: u32,
    store: Option<(u8, Line)>,
    ph: Ph,
    beat: usize,
    buf: [u8; LINE_BYTES],
    buf_x: [u8; LINE_BYTES],
    is: bool,
    pd: bool,
    wb_data: Line,
    wb_x: Line,
    start: St,
    unique: bool,
    acked: bool,
    /// ARLOCK of an Exclusive Load / Store, and whether the response was EXOKAY.
    lock: bool,
    exok: bool,
    /// DVM: ARADDR of the message (None for other operations).
    dvm: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnpPh {
    Hold,
    Cr,
    Cd,
}

#[derive(Clone, Debug)]
struct Snp {
    line: usize,
    kind: Kind,
    ph: SnpPh,
    to: St,
    resp: u8,
    data: Option<Line>,
    xdata: Line,
    beat: usize,
    /// A DVM message / Complete on AC: answered without data; a Sync owes a DVM Complete afterwards.
    dvm: bool,
}

/// A request to send again after the previous attempt could not be completed: (kind, line, store intent).
type Retry = (Kind, usize, Option<(u8, Line)>);

pub struct AceMgr {
    cfg: PinMgrCfg,
    w: Shared,
    rng: Rng,
    pub cyc: u64,
    pub sig: AceM,
    op: Option<Op>,
    snp: Option<Snp>,
    retry: Option<Retry>,
    next_id: u32,
    armed: bool,
    pub ops_done: u64,
    token: u64,
    pub stats: [u64; 4],
    /// The Manager exclusive monitor: the line of the Exclusive sequence in progress; the next request is an Exclusive one.
    lmon: Option<usize>,
    pending_lock: bool,
    /// DVM: the payload of the next DVM request (and its ID, second part pending), a DVM Complete owed after a Sync arrived on AC.
    pending_dvm: Option<u64>,
    dvm_part2: Option<(u32, u64)>,
    complete_due: u32,
    /// The next DVM message on AC is the second part of a two-part message.
    dvm_ac_second: bool,
}

impl AceMgr {
    pub fn new(cfg: PinMgrCfg, w: Shared) -> Self {
        let rng = Rng::new(cfg.seed);
        let token = 0x2000_0000 + ((cfg.idx as u64) << 40);
        AceMgr { cfg, w, rng, cyc: 0, sig: AceM::default(), op: None, snp: None, retry: None, next_id: 0, armed: false, ops_done: 0, token, stats: [0; 4], lmon: None, pending_lock: false, pending_dvm: None, dvm_part2: None, complete_due: 0, dvm_ac_second: false }
    }

    pub fn done(&self) -> bool {
        self.ops_done >= self.cfg.n_ops && self.op.is_none() && self.snp.is_none() && self.retry.is_none() && self.dvm_part2.is_none() && self.complete_due == 0
    }

    /// A DVM message (one part, two parts, or a Sync) or a DVM Complete on AR (H D13.2): the payload in `ARADDR[31:0]` (type [14:12], completion [15], two-part [0]).
    fn start_dvm(&mut self, kind: Kind, addr: u64, id: Option<u32>) {
        self.pending_dvm = Some(addr);
        self.start(kind, 0, None);
        if let (Some(i), Some(op)) = (id, self.op.as_mut()) {
            op.id = i;
        }
    }

    fn issue_dvm(&mut self) {
        let r = self.rng.next_u64();
        let ty = self.rng.below(5);
        let (ty, two) = if ty == 4 { (4, false) } else { (ty, self.rng.pct(50)) };
        let sync = ty == 4;
        let addr = (r & 0x7FFF_0000) | (ty << 12) | (u64::from(sync) << 15) | ((r >> 40) & 0xF0) | u64::from(two);
        self.start_dvm(Kind::DvmMessage, addr, None);
    }

    fn fresh(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    fn fault(&mut self, f: PinFault) -> bool {
        if self.cfg.fault == Some(f) && self.armed {
            self.armed = false;
            true
        } else {
            false
        }
    }

    pub fn clock(&mut self, reset_n: bool, s: &AceS) {
        if !reset_n {
            let (cfg, w) = (self.cfg.clone(), self.w.clone());
            *self = AceMgr::new(cfg, w);
            return;
        }
        self.cyc += 1;
        if self.cfg.fault.is_some() && self.cyc == self.cfg.fault_at {
            self.armed = true;
        }
        let prev = self.sig.clone();
        // a snoop that ends at this edge keeps local stores off until the next one: the interconnect samples the golden line at the
        // CR handshake, and the order in which the models are evaluated within an edge must not matter
        let snooping = self.snp.is_some();
        self.snoop_clock(&prev, s);
        self.op_clock(&prev, s);
        if self.op.is_none() && self.snp.is_none() && !snooping {
            if let Some((id, a)) = self.dvm_part2.take() {
                self.start_dvm(Kind::DvmMessage, a, Some(id));
            } else if self.complete_due > 0 {
                self.complete_due -= 1;
                self.start_dvm(Kind::DvmComplete, 0, None);
            } else if let Some((k, l, st)) = self.retry.take() {
                self.start(k, l, st);
            } else if self.ops_done < self.cfg.n_ops && self.rng.pct(self.cfg.issue_pct) {
                self.issue();
            }
        }
        lock(&self.w).done[self.cfg.idx] = self.done();
        self.drive(&prev);
    }

    // ----- driving the pins from the state -----

    fn drive(&mut self, _prev: &AceM) {
        let mut m = AceM { acready: self.snp.is_none(), ..AceM::default() };
        if let Some(op) = &self.op {
            let write = op.kind.is_write();
            let (bar0, sn) = if write { encode_write(op.kind) } else { encode_read(op.kind) };
            match (op.ph, write) {
                (Ph::Addr, false) => {
                    m.arvalid = true;
                    m.arid = op.id;
                    m.araddr = line_addr(op.line);
                    m.arlen = (BEATS - 1) as u8;
                    m.arsize = DB.trailing_zeros() as u8;
                    m.arburst = INCR;
                    m.arcache = 0b1111;
                    m.ardomain = 2;
                    m.arsnoop = sn;
                    m.arbar = u8::from(bar0);
                    m.arlock = op.lock;
                    if let Some(a) = op.dvm {
                        // a DVM message / Complete: address payload, Modifiable Non-cacheable, one beat (H D13.2.3)
                        m.araddr = a;
                        m.arlen = 0;
                        m.arcache = if self.cfg.fault == Some(PinFault::DvmBadCache) && self.armed { 0b1111 } else { 0b0010 };
                        m.arid = op.id;
                    }
                }
                (Ph::Addr, true) => {
                    m.awvalid = true;
                    m.awid = op.id;
                    m.awaddr = line_addr(op.line);
                    m.awlen = (BEATS - 1) as u8;
                    m.awsize = DB.trailing_zeros() as u8;
                    m.awburst = INCR;
                    m.awcache = 0b1111;
                    m.awdomain = 2;
                    m.awsnoop = sn;
                    m.awbar = u8::from(bar0);
                    m.awunique = op.unique;
                }
                (Ph::WData, _) => {
                    let b = line_to_bytes(&op.wb_data);
                    m.wvalid = true;
                    m.wdata.copy_from_slice(&b[op.beat * DB..(op.beat + 1) * DB]);
                    m.wxd.copy_from_slice(&line_to_bytes(&op.wb_x)[op.beat * DB..(op.beat + 1) * DB]);
                    m.wstrb = 0xFFFF;
                    m.wlast = op.beat + 1 == BEATS;
                }
                (Ph::Resp, false) => m.rready = self.rng.pct(80),
                (Ph::Resp, true) => m.bready = true,
                (Ph::Ack, false) => m.rack = !op.acked,
                (Ph::Ack, true) => m.wack = true,
            }
        }
        if let Some(sp) = &self.snp {
            match sp.ph {
                SnpPh::Hold => {}
                SnpPh::Cr => {
                    m.crvalid = true;
                    m.crresp = sp.resp;
                }
                SnpPh::Cd => {
                    let b = line_to_bytes(&sp.data.unwrap());
                    m.cdvalid = true;
                    m.cddata.copy_from_slice(&b[sp.beat * DB..(sp.beat + 1) * DB]);
                    m.cdxd.copy_from_slice(&line_to_bytes(&sp.xdata)[sp.beat * DB..(sp.beat + 1) * DB]);
                    m.cdlast = sp.beat + 1 == BEATS;
                }
            }
        }
        self.sig = m;
    }

    // ----- own transactions -----

    fn op_clock(&mut self, prev: &AceM, s: &AceS) {
        let Some(mut op) = self.op.take() else { return };
        let write = op.kind.is_write();
        match op.ph {
            Ph::Addr => {
                if (!write && prev.arvalid && s.arready) || (write && prev.awvalid && s.awready) {
                    op.ph = if write && op.kind != Kind::Evict { Ph::WData } else { Ph::Resp };
                    op.beat = 0;
                }
            }
            Ph::WData => {
                if prev.wvalid && s.wready {
                    op.beat += 1;
                    if op.beat == BEATS {
                        op.ph = Ph::Resp;
                    }
                }
            }
            Ph::Resp if !write => {
                if s.rvalid && prev.rready {
                    let n = if op.kind.single_beat() { 1 } else { BEATS };
                    if op.beat < BEATS {
                        op.buf[op.beat * DB..(op.beat + 1) * DB].copy_from_slice(&s.rdata);
                        op.buf_x[op.beat * DB..(op.beat + 1) * DB].copy_from_slice(&s.rxd);
                    }
                    op.beat += 1;
                    if s.rlast || op.beat >= n {
                        op.exok = s.rresp & 3 == 1;
                        op.is = s.rresp & 8 != 0;
                        op.pd = s.rresp & 4 != 0;
                        self.install(&mut op);
                        if self.fault(PinFault::MissingRack) {
                            op.acked = true;
                        }
                        op.ph = Ph::Ack;
                        if op.acked {
                            // the acknowledge is never sent: the manager moves on (the interconnect keeps its lock)
                            self.finish_op();
                            return;
                        }
                    }
                }
            }
            Ph::Resp => {
                if s.bvalid && prev.bready {
                    self.write_done(&mut op);
                    op.ph = Ph::Ack;
                }
            }
            Ph::Ack => {
                if (!write && prev.rack) || (write && prev.wack) {
                    self.finish_op();
                    return;
                }
            }
        }
        self.op = Some(op);
    }

    fn finish_op(&mut self) {
        self.op = None;
        self.ops_done += 1;
        lock(&self.w).ops[self.cfg.idx] = self.ops_done;
    }

    fn report(&self, w: &mut World, ev: Ev) {
        w.reports.push_back((self.cyc, ev));
    }

    fn apply_store(&mut self, w: &mut World, line: usize, mask: u8, vals: Line) {
        let m = self.cfg.idx;
        let from = w.st[m][line];
        for i in 0..WORDS {
            if mask >> i & 1 != 0 {
                w.data[m][line][i] = vals[i];
                w.golden[line][i] = vals[i];
                w.xd[m][line][i] = 0;
                w.golden_x[line][i] = 0;
            }
        }
        w.st[m][line] = St::UD;
        if from != St::UD {
            self.report(w, Ev::Trans { mgr: m, addr: line_addr(line), from, to: St::UD, why: Why::Store });
        }
        w.touch(line);
        self.stats[1] += 1;
    }

    fn tokens(&mut self, mask: u8) -> Line {
        let mut v = [0u64; WORDS];
        for (i, x) in v.iter_mut().enumerate() {
            if mask >> i & 1 != 0 {
                *x = self.fresh();
            }
        }
        v
    }

    pub fn rand_mask(&mut self) -> u8 {
        loop {
            let m = self.rng.below(256) as u8 & self.rng.below(256) as u8;
            if m != 0 && m != 0xFF {
                return m;
            }
        }
    }

    fn start(&mut self, kind: Kind, line: usize, store: Option<(u8, Line)>) {
        let id = self.next_id;
        self.next_id = (id + 1) & 0xFF;
        let w = self.w.clone();
        let g = lock(&w);
        let start = g.st[self.cfg.idx][line];
        let wb_data = g.data[self.cfg.idx][line];
        let wb_x = g.xd[self.cfg.idx][line];
        drop(g);
        let unique = match kind {
            Kind::WriteEvict => true,
            Kind::WriteBack => start == St::UD && self.rng.pct(70),
            _ => false,
        };
        if self.lmon == Some(line) && (kind.is_write() || kind == Kind::Evict) {
            self.lmon = None;
        }
        let lock = std::mem::take(&mut self.pending_lock);
        let dvm = self.pending_dvm.take();
        self.op = Some(Op { kind, line, id, store, ph: Ph::Addr, beat: 0, buf: [0; LINE_BYTES], buf_x: [0; LINE_BYTES], is: false, pd: false, wb_data, wb_x, start, unique, acked: false, lock, exok: false, dvm });
    }

    /// One step of an Exclusive sequence (H D9.2): an Exclusive Load (ReadClean / ReadShared with ARLOCK) of a line this manager does not hold, then the Exclusive Store:
    /// locally when the line is Unique and the Manager exclusive monitor is set, with a CleanUnique with ARLOCK when it is Shared.
    fn excl_step(&mut self) -> bool {
        let m = self.cfg.idx;
        let w = self.w.clone();
        if let Some(line) = self.lmon {
            let st = lock(&w).st[m][line];
            let mask = if self.rng.pct(30) { 0xFF } else { self.rand_mask() };
            let vals = self.tokens(mask);
            match st {
                St::UC | St::UD => {
                    self.lmon = None;
                    let mut g = lock(&w);
                    self.apply_store(&mut g, line, mask, vals);
                    g.excl[0] += 1;
                    drop(g);
                    self.ops_done += 1;
                    lock(&self.w).ops[m] = self.ops_done;
                    return true;
                }
                St::SC | St::SD => {
                    self.pending_lock = true;
                    self.start(Kind::CleanUnique, line, Some((mask, vals)));
                    return true;
                }
                _ => {
                    self.lmon = None;
                    lock(&w).excl[1] += 1;
                    return false;
                }
            }
        }
        let lines: Vec<usize> = {
            let g = lock(&w);
            (0..self.cfg.store_lines.min(self.cfg.n_lines)).filter(|&l| g.st[m][l] == St::I).collect()
        };
        if lines.is_empty() {
            return false;
        }
        let line = lines[self.rng.below(lines.len() as u64) as usize];
        self.pending_lock = true;
        let kind = if self.rng.pct(50) { Kind::ReadClean } else { Kind::ReadShared };
        self.start(kind, line, None);
        true
    }

    fn issue(&mut self) {
        if self.cfg.dvm_pct > 0 && self.rng.pct(self.cfg.dvm_pct) {
            return self.issue_dvm();
        }
        if self.cfg.excl_pct > 0 && self.rng.pct(self.cfg.excl_pct) && self.excl_step() {
            return;
        }
        let n = self.cfg.n_lines;
        let line = self.rng.below(n as u64) as usize;
        let w = self.w.clone();
        let mut g = lock(&w);
        let m = self.cfg.idx;
        let st = g.st[m][line];
        let can_store = line < self.cfg.store_lines;
        let r = self.rng.below(100);
        if r < 38 || (!can_store && r < 74) {
            drop(g);
            return self.load(line);
        }
        if r < 74 {
            let full = r >= 62;
            let mask = if full { 0xFF } else { self.rand_mask() };
            let vals = self.tokens(mask);
            if st.unique() {
                self.apply_store(&mut g, line, mask, vals);
                drop(g);
                self.ops_done += 1;
                lock(&self.w).ops[m] = self.ops_done;
                return;
            }
            drop(g);
            let kind = match (st, full) {
                (St::SD, _) => Kind::CleanUnique,
                (St::SC, _) if self.rng.pct(40) => Kind::CleanUnique,
                (_, true) => Kind::MakeUnique,
                _ => Kind::ReadUnique,
            };
            return self.start(kind, line, Some((mask, vals)));
        }
        drop(g);
        if r < 92 {
            if st == St::I {
                return self.load(line);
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
            return self.start(kind, line, None);
        }
        match (r, st) {
            (92..=96, St::I | St::UC | St::SC) => self.start(Kind::CleanShared, line, None),
            (_, St::I) => self.start(Kind::CleanInvalid, line, None),
            _ => self.load(line),
        }
    }

    fn load(&mut self, line: usize) {
        let m = self.cfg.idx;
        let w = self.w.clone();
        let mut g = lock(&w);
        if g.st[m][line].valid() {
            let (d, gold, dx, gx) = (g.data[m][line], g.golden[line], g.xd[m][line], g.golden_x[line]);
            if d != gold || dx != gx {
                let c = self.cyc;
                g.error(c, format!("{}mgr {m} load hit on line {line} returned {d:x?} (unknown bits {dx:x?}), golden {gold:x?} (unknown bits {gx:x?})", xonly(&d, &gold)));
            }
            drop(g);
            self.stats[0] += 1;
            self.ops_done += 1;
            lock(&self.w).ops[m] = self.ops_done;
            return;
        }
        drop(g);
        let kind = [Kind::ReadShared, Kind::ReadClean, Kind::ReadNotSharedDirty][self.rng.below(3) as usize];
        self.start(kind, line, None);
    }

    /// The initiating manager installs the response (the expected end state of H D4.5 .. D4.8; written separately from the checker's table).
    fn install(&mut self, op: &mut Op) {
        use Kind::*;
        if op.dvm.is_some() {
            // a DVM message / Complete changes no cache state; the second part of a two-part message follows at once
            if let Some(a) = op.dvm
                && op.kind == DvmMessage
                && a & 1 != 0
            {
                let mut id = op.id;
                if self.cfg.fault == Some(PinFault::DvmSplitId) && self.armed {
                    self.armed = false;
                    id = (id + 77) & 0xFF;
                }
                self.dvm_part2 = Some((id, self.rng.next_u64() & 0x7FFF_FFF8));
            }
            lock(&self.w).dvm[0] += u64::from(op.kind == DvmMessage);
            return;
        }
        let (m, line, kind, is, pd) = (self.cfg.idx, op.line, op.kind, op.is, op.pd);
        let out = bytes_to_line(&op.buf);
        let out_x = bytes_to_line(&op.buf_x);
        let w = self.w.clone();
        let mut g = lock(&w);
        let cur = g.st[m][line];
        let a = line_addr(line);
        match kind {
            ReadClean | ReadNotSharedDirty | ReadShared | ReadUnique => {
                if out != g.golden[line] || out_x != g.golden_x[line] {
                    let c = self.cyc;
                    let (gold, gx) = (g.golden[line], g.golden_x[line]);
                    g.error(c, format!("{}mgr {m} {kind:?} line {line} received stale data {out:x?} (unknown bits {out_x:x?}), golden {gold:x?} (unknown bits {gx:x?})", xonly(&out, &gold)));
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
                if kind == ReadShared && is && self.fault(PinFault::IllegalState) {
                    e = St::UC;
                }
                g.data[m][line] = out;
                g.xd[m][line] = out_x;
                if op.lock {
                    // an Exclusive Load: EXOKAY sets the Manager exclusive monitor
                    self.lmon = op.exok.then_some(line);
                }
                g.st[m][line] = e;
                self.report(&mut g, Ev::Trans { mgr: m, addr: a, from: cur, to: e, why: Why::Read { kind, is_shared: is, pass_dirty: pd } });
                if let Some((mask, vals)) = op.store {
                    if e.unique() {
                        self.apply_store(&mut g, line, mask, vals);
                    } else {
                        let c = self.cyc;
                        g.error(c, format!("mgr {m} {kind:?} granted a non-unique state {e:?} for a store"));
                    }
                }
            }
            MakeUnique => {
                let (_, vals) = op.store.unwrap();
                g.data[m][line] = vals;
                g.xd[m][line] = [0; WORDS];
                g.st[m][line] = St::UD;
                g.golden[line] = vals;
                g.golden_x[line] = [0; WORDS];
                self.report(&mut g, Ev::Trans { mgr: m, addr: a, from: cur, to: St::UD, why: Why::Read { kind, is_shared: false, pass_dirty: false } });
                self.stats[1] += 1;
            }
            CleanUnique if op.lock && !op.exok => {
                // OKAY: the Exclusive Store transaction failed and was not propagated; the sequence restarts (H D9.2.3)
                self.lmon = None;
                g.excl[1] += 1;
            }
            CleanUnique => {
                let (mask, vals) = op.store.unwrap();
                if cur.valid() {
                    let e = if cur.dirty() { St::UD } else { St::UC };
                    g.st[m][line] = e;
                    self.report(&mut g, Ev::Trans { mgr: m, addr: a, from: cur, to: e, why: Why::Read { kind, is_shared: false, pass_dirty: false } });
                    if op.lock && self.lmon != Some(line) {
                        // the monitor was reset while the transaction was in progress: the line is Unique but the Exclusive Store fails
                        g.excl[1] += 1;
                    } else {
                        if op.lock {
                            self.lmon = None;
                            g.excl[0] += 1;
                        }
                        self.apply_store(&mut g, line, mask, vals);
                    }
                } else {
                    // the copy was invalidated while the request waited: stay Invalid and obtain it again (H Table D4-14)
                    let again = if mask == 0xFF { MakeUnique } else { ReadUnique };
                    self.retry = Some((again, line, op.store));
                    self.stats[2] += 1;
                    // the retry follows once this operation (acknowledge included) is over
                    drop(g);
                    return;
                }
            }
            CleanShared => {
                let e = match (cur, is) {
                    (St::SC, false) => St::UC,
                    (s, _) => s,
                };
                if e != cur {
                    g.st[m][line] = e;
                    self.report(&mut g, Ev::Trans { mgr: m, addr: a, from: cur, to: e, why: Why::Read { kind, is_shared: is, pass_dirty: false } });
                }
            }
            _ => {}
        }
        g.touch(line);
    }

    fn write_done(&mut self, op: &mut Op) {
        let (m, line, kind, from) = (self.cfg.idx, op.line, op.kind, op.start);
        let to = match (kind, from) {
            (Kind::WriteClean, St::UD) => {
                if self.rng.pct(70) {
                    St::UC
                } else {
                    St::SC
                }
            }
            (Kind::WriteClean, _) => St::SC,
            _ => St::I,
        };
        let w = self.w.clone();
        let mut g = lock(&w);
        g.st[m][line] = to;
        self.report(&mut g, Ev::Trans { mgr: m, addr: line_addr(line), from, to, why: Why::Write { kind, shareable: true } });
        g.touch(line);
        self.stats[3] += 1;
    }

    // ----- snoops -----

    fn snoop_clock(&mut self, prev: &AceM, s: &AceS) {
        let m = self.cfg.idx;
        if self.snp.is_none() {
            if prev.acready && s.acvalid {
                let kind = decode_snoop(s.acsnoop).expect("snoop encoding");
                let dvm = matches!(kind, Kind::DvmMessage | Kind::DvmComplete);
                if kind == Kind::DvmMessage {
                    let second = std::mem::replace(&mut self.dvm_ac_second, false);
                    if !second && s.acaddr & 1 != 0 {
                        self.dvm_ac_second = true;
                    }
                    if !second && (s.acaddr >> 12) & 7 == 4 {
                        self.complete_due += 1;
                    }
                }
                let line = if dvm { 0 } else { addr_line(s.acaddr) };
                self.snp = Some(Snp { line, kind, ph: SnpPh::Hold, to: St::I, resp: 0, data: None, xdata: [0; WORDS], beat: 0, dvm });
            }
            return;
        }
        let sp = self.snp.as_mut().unwrap();
        match sp.ph {
            SnpPh::Hold if sp.dvm => {
                sp.ph = SnpPh::Cr;
            }
            SnpPh::Hold => {
                // a WriteBack / Evict of this line in progress is answered first (H D5.2.3)
                if self.op.as_ref().is_some_and(|o| o.kind.is_write() && o.line == sp.line) {
                    return;
                }
                let (line, kind) = (sp.line, sp.kind);
                let w = self.w.clone();
                let g = lock(&w);
                let st = g.st[m][line];
                let data = g.data[m][line];
                let xdata = g.xd[m][line];
                drop(g);
                let (to, resp, dt) = self.snoop_answer(kind, st);
                let sp = self.snp.as_mut().unwrap();
                sp.to = to;
                sp.resp = resp;
                sp.data = dt.then_some(data);
                sp.xdata = xdata;
                sp.ph = SnpPh::Cr;
                self.stats[2] += 0;
            }
            SnpPh::Cr => {
                if prev.crvalid && s.crready && sp.dvm {
                    self.snp = None;
                } else if prev.crvalid && s.crready {
                    let (line, kind, to, resp) = (sp.line, sp.kind, sp.to, sp.resp);
                    let has_data = sp.data.is_some();
                    let w = self.w.clone();
                    let mut g = lock(&w);
                    let from = g.st[m][line];
                    g.st[m][line] = to;
                    if to == St::I && self.lmon == Some(line) {
                        self.lmon = None;
                    }
                    if from != to {
                        self.report(&mut g, Ev::Trans { mgr: m, addr: line_addr(line), from, to, why: Why::Snoop { kind, resp } });
                    }
                    g.touch(line);
                    drop(g);
                    if has_data {
                        let sp = self.snp.as_mut().unwrap();
                        sp.ph = SnpPh::Cd;
                        sp.beat = 0;
                    } else {
                        self.snp = None;
                    }
                }
            }
            SnpPh::Cd => {
                if prev.cdvalid && s.cdready {
                    sp.beat += 1;
                    if sp.beat == BEATS {
                        self.snp = None;
                    }
                }
            }
        }
    }

    /// The answer to snoop `kind` on a line in state `st` (a transcription of H D5.2 / D5.3): (new state, CRRESP, data transfer).
    fn snoop_answer(&mut self, kind: Kind, st: St) -> (St, u8, bool) {
        use Kind::*;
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
            dt = r.pct(40);
            pd = dt && r.pct(50);
        }
        if !dt {
            pd = false;
        }
        if st == St::I {
            // an Invalid line has nothing to give
            dt = false;
            pd = false;
        }
        let is = to.valid();
        let wu = st.unique() && r.pct(60);
        (to, u8::from(dt) | u8::from(pd) << 2 | u8::from(is) << 3 | u8::from(wu) << 4, dt)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// ACE-Lite I/O manager (Rust twin of rtl/amba_ref/ace_lite_dma.sv)

#[derive(Clone, Debug)]
pub struct LiteCfg {
    pub idx: usize,
    pub n_lines: usize,
    /// Lines `own_lo + k * own_stride + own_off` (below `n_lines`) are written by this manager only (and read back and compared); every
    /// other line is only read (ReadOnce, not compared).
    pub own_lo: usize,
    pub own_stride: usize,
    pub own_off: usize,
    pub seed: u64,
    pub issue_pct: u32,
    pub n_ops: u64,
    /// Every write carries unknown bits (the low nibble of byte 16 of the line): they must read back unchanged.
    pub xdata: bool,
    /// Percent of the cycles in which a barrier pair (read + write barrier, H D8) is issued when none is in flight; `bar_fault` 1: the write barrier uses another
    /// domain (BAR-2), 2: the pair takes the ID of the transaction in flight (BAR-3).
    pub barrier_pct: u32,
    pub bar_fault: u8,
}

pub struct AceLiteMgr {
    cfg: LiteCfg,
    w: Shared,
    rng: Rng,
    pub sig: AceM,
    op: Option<LOp>,
    pub ops_done: u64,
    pub checked: u64,
    exp: Vec<Line>,
    exp_x: Vec<Line>,
    next_id: u32,
    bar: Option<LBar>,
    bar_ctr: u32,
    bar_fault_done: bool,
    pub errors: Vec<String>,
}

/// A barrier pair in flight: its ID and which halves were issued / answered.
struct LBar {
    id: u32,
    ar_sent: bool,
    aw_sent: bool,
    r_done: bool,
    b_done: bool,
    dom_aw: u8,
}

struct LOp {
    write: bool,
    kind: Kind,
    line: usize,
    id: u32,
    ph: Ph,
    beat: usize,
    data: [u8; LINE_BYTES],
    xd: [u8; LINE_BYTES],
    strb: [u16; BEATS],
    buf: [u8; LINE_BYTES],
    buf_x: [u8; LINE_BYTES],
}

impl AceLiteMgr {
    pub fn new(cfg: LiteCfg, w: Shared) -> Self {
        let exp = (0..cfg.n_lines).map(init_line).collect();
        let rng = Rng::new(cfg.seed);
        let exp_x = vec![[0; WORDS]; cfg.n_lines];
        AceLiteMgr { cfg, w, rng, sig: AceM::default(), op: None, ops_done: 0, checked: 0, exp, exp_x, next_id: 0, bar: None, bar_ctr: 0, bar_fault_done: false, errors: Vec::new() }
    }

    pub fn done(&self) -> bool {
        self.ops_done >= self.cfg.n_ops && self.op.is_none()
    }

    fn owns(&self, line: usize) -> bool {
        line >= self.cfg.own_lo && (line - self.cfg.own_lo) % self.cfg.own_stride.max(1) == self.cfg.own_off
    }

    pub fn clock(&mut self, reset_n: bool, s: &AceS) {
        if !reset_n {
            let (cfg, w) = (self.cfg.clone(), self.w.clone());
            *self = AceLiteMgr::new(cfg, w);
            return;
        }
        let prev = self.sig.clone();
        if let Some(b) = self.bar.as_mut() {
            // the halves of the barrier pair (barrier requests are the ones with AxBAR[0] set) and their responses
            if prev.arvalid && prev.arbar & 1 == 1 && s.arready {
                b.ar_sent = true;
            }
            if prev.awvalid && prev.awbar & 1 == 1 && s.awready {
                b.aw_sent = true;
            }
            if s.rvalid && prev.rready && s.rid == b.id && b.ar_sent && self.op.as_ref().is_none_or(|o| o.write || o.id != b.id) {
                b.r_done = true;
            }
            if s.bvalid && prev.bready && s.bid == b.id && b.aw_sent && self.op.as_ref().is_none_or(|o| !o.write || o.id != b.id) {
                b.b_done = true;
            }
            if b.r_done && b.b_done {
                self.bar = None;
                lock(&self.w).bars += 1;
            }
        }
        if let Some(mut op) = self.op.take() {
            match op.ph {
                Ph::Addr => {
                    if (!op.write && prev.arvalid && prev.arbar & 1 == 0 && s.arready) || (op.write && prev.awvalid && prev.awbar & 1 == 0 && s.awready) {
                        op.ph = if op.write { Ph::WData } else { Ph::Resp };
                        op.beat = 0;
                    }
                }
                Ph::WData => {
                    if prev.wvalid && s.wready {
                        op.beat += 1;
                        if op.beat == BEATS {
                            op.ph = Ph::Resp;
                        }
                    }
                }
                Ph::Resp if !op.write => {
                    if s.rvalid && prev.rready && s.rid == op.id {
                        op.buf[op.beat * DB..(op.beat + 1) * DB].copy_from_slice(&s.rdata);
                        op.buf_x[op.beat * DB..(op.beat + 1) * DB].copy_from_slice(&s.rxd);
                        op.beat += 1;
                        if s.rlast || op.beat == BEATS {
                            self.read_done(&op);
                            self.op = None;
                            self.ops_done += 1;
                            return self.fin(&prev);
                        }
                    }
                }
                Ph::Resp => {
                    if s.bvalid && prev.bready && s.bid == op.id {
                        self.op = None;
                        self.ops_done += 1;
                        return self.fin(&prev);
                    }
                }
                Ph::Ack => {}
            }
            self.op = Some(op);
        }
        if self.op.is_none() && self.ops_done < self.cfg.n_ops && self.rng.pct(self.cfg.issue_pct) {
            self.issue();
        }
        if self.bar.is_none() && self.cfg.barrier_pct > 0 && self.ops_done < self.cfg.n_ops && self.rng.pct(self.cfg.barrier_pct) {
            self.start_barrier();
        }
        self.fin(&prev);
    }

    /// A barrier pair: a read barrier on AR and a write barrier on AW with the same ID, domain and protection (H D8.4.1), IDs from 0x80 up (normal IDs are below).
    fn start_barrier(&mut self) {
        let mut id = 0x80 + (self.bar_ctr & 0x3F);
        self.bar_ctr += 1;
        let mut dom_aw = 2;
        if self.cfg.bar_fault == 2 && !self.bar_fault_done && self.ops_done > 20 && self.op.as_ref().is_some_and(|o| o.write) {
            // the pair takes the ID of the write in flight (BAR-3); the read barrier is accepted while the write is outstanding
            self.bar_fault_done = true;
            id = self.op.as_ref().unwrap().id;
        }
        if self.cfg.bar_fault == 1 && !self.bar_fault_done && self.ops_done > 20 {
            self.bar_fault_done = true;
            dom_aw = 1;
        }
        self.bar = Some(LBar { id, ar_sent: false, aw_sent: false, r_done: false, b_done: false, dom_aw });
    }

    fn fin(&mut self, _prev: &AceM) {
        lock(&self.w).done[self.cfg.idx] = self.done();
        let mut m = AceM::default();
        if let Some(op) = &self.op {
            let (_, sn) = if op.write { encode_write(op.kind) } else { encode_read(op.kind) };
            match (op.ph, op.write) {
                (Ph::Addr, false) => {
                    m.arvalid = true;
                    m.arid = op.id;
                    m.araddr = line_addr(op.line);
                    m.arlen = (BEATS - 1) as u8;
                    m.arsize = DB.trailing_zeros() as u8;
                    m.arburst = INCR;
                    m.arcache = 0b1111;
                    m.ardomain = 2;
                    m.arsnoop = sn;
                }
                (Ph::Addr, true) => {
                    m.awvalid = true;
                    m.awid = op.id;
                    m.awaddr = line_addr(op.line);
                    m.awlen = (BEATS - 1) as u8;
                    m.awsize = DB.trailing_zeros() as u8;
                    m.awburst = INCR;
                    m.awcache = 0b1111;
                    m.awdomain = 2;
                    m.awsnoop = sn;
                }
                (Ph::WData, _) => {
                    m.wvalid = true;
                    m.wdata.copy_from_slice(&op.data[op.beat * DB..(op.beat + 1) * DB]);
                    m.wxd.copy_from_slice(&op.xd[op.beat * DB..(op.beat + 1) * DB]);
                    m.wstrb = op.strb[op.beat];
                    m.wlast = op.beat + 1 == BEATS;
                }
                (Ph::Resp, false) => m.rready = self.rng.pct(80),
                (Ph::Resp, true) => m.bready = true,
                _ => {}
            }
        }
        if let Some(b) = &self.bar {
            if !b.ar_sent && !m.arvalid {
                m.arvalid = true;
                m.arid = b.id;
                m.araddr = 0;
                m.arlen = 0;
                m.arsize = DB.trailing_zeros() as u8;
                m.arburst = INCR;
                m.arcache = 0b0010;
                m.ardomain = 2;
                m.arsnoop = 0;
                m.arbar = 1;
            }
            if !b.aw_sent && !m.awvalid {
                m.awvalid = true;
                m.awid = b.id;
                m.awaddr = 0;
                m.awlen = 0;
                m.awsize = DB.trailing_zeros() as u8;
                m.awburst = INCR;
                m.awcache = 0b0010;
                m.awdomain = b.dom_aw;
                m.awsnoop = 0;
                m.awbar = 1;
            }
            m.rready |= b.ar_sent && !b.r_done;
            m.bready |= b.aw_sent && !b.b_done;
        }
        self.sig = m;
    }

    fn issue(&mut self) {
        let id = self.next_id;
        self.next_id = (id + 1) & if self.cfg.barrier_pct > 0 { 0x7F } else { 0xFF };
        let mine: Vec<usize> = (0..self.cfg.n_lines).filter(|&l| self.owns(l)).collect();
        let r = self.rng.below(100);
        let any = self.rng.below(self.cfg.n_lines as u64) as usize;
        let own = mine[self.rng.below(mine.len() as u64) as usize];
        let (write, kind, line) = if r < 30 {
            (false, Kind::ReadOnce, any)
        } else if r < 55 {
            (false, Kind::ReadOnce, own)
        } else if r < 80 {
            (true, Kind::WriteUnique, own)
        } else {
            (true, Kind::WriteLineUnique, own)
        };
        let mut op = LOp { write, kind, line, id, ph: Ph::Addr, beat: 0, data: [0; LINE_BYTES], xd: [0; LINE_BYTES], strb: [0; BEATS], buf: [0; LINE_BYTES], buf_x: [0; LINE_BYTES] };
        if write {
            let mut e = line_to_bytes(&self.exp[line]);
            let mut ex = line_to_bytes(&self.exp_x[line]);
            for i in 0..LINE_BYTES {
                let on = kind == Kind::WriteLineUnique || self.rng.pct(40);
                if on {
                    let v = self.rng.next_u64() as u8;
                    op.data[i] = v;
                    op.strb[i / DB] |= 1 << (i % DB);
                    e[i] = v;
                    ex[i] = 0;
                }
            }
            if op.strb.iter().all(|s| *s == 0) {
                op.strb[0] = 1;
                op.data[0] = 0x5a;
                e[0] = 0x5a;
                ex[0] = 0;
            }
            if self.cfg.xdata {
                // byte 16 (word 2, beat 1) is always written and its low nibble is unknown
                op.strb[1] |= 1;
                op.data[16] &= 0xF0;
                op.xd[16] = 0x0F;
                e[16] = op.data[16];
                ex[16] = 0x0F;
            }
            self.exp[line] = bytes_to_line(&e);
            self.exp_x[line] = bytes_to_line(&ex);
        }
        self.op = Some(op);
    }

    fn read_done(&mut self, op: &LOp) {
        if self.owns(op.line) {
            self.checked += 1;
            let (got, got_x) = (bytes_to_line(&op.buf), bytes_to_line(&op.buf_x));
            if got != self.exp[op.line] || got_x != self.exp_x[op.line] {
                let c = self.ops_done;
                let msg = format!("{}lite mgr {} ReadOnce of own line {} returned {got:x?} (unknown bits {got_x:x?}), expected {:x?} (unknown bits {:x?}) (op {c})", xonly(&got, &self.exp[op.line]), self.cfg.idx, op.line, self.exp[op.line], self.exp_x[op.line]);
                self.errors.push(msg.clone());
                lock(&self.w).error(0, msg);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the interconnect: snoop filter, per-line ordering, memory

#[derive(Clone, Debug)]
pub struct IcCfg {
    /// Class of every port (`Ace` or `Lite`).
    pub classes: Vec<Class>,
    pub n_lines: usize,
    pub seed: u64,
    pub fault: Option<PinFault>,
    pub fault_at: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Queued,
    SnAc,
    SnCr,
    SnCd { beat: usize },
    Respond,
    RBeat { beat: usize },
    WaitRack,
    WbData,
    BDrive,
    WaitWack,
    /// A barrier: answered once its turn comes (no data, no snoops).
    Barrier,
}

#[derive(Clone, Debug)]
struct Job {
    port: usize,
    kind: Kind,
    line: usize,
    id: u32,
    stage: Stage,
    wake: u64,
    targets: Vec<usize>,
    ti: usize,
    stop_early: bool,
    snoop_kind: Kind,
    pd_data: Option<Line>,
    pd_xd: Line,
    any_data: Option<Line>,
    any_xd: Line,
    retained: bool,
    wu: bool,
    out: Line,
    out_x: Line,
    is: bool,
    pd: bool,
    n_beats: usize,
    wbuf: [u8; LINE_BYTES],
    wxbuf: [u8; LINE_BYTES],
    wmask: [bool; LINE_BYTES],
    wgot: usize,
    cd_buf: [u8; LINE_BYTES],
    cd_xbuf: [u8; LINE_BYTES],
    /// A DVM message / Complete job: its ARADDR payload (also what is distributed on AC), and whether it is the interconnect's own DVM Complete to a Sync's initiator.
    dvm: bool,
    dvm_addr: u64,
    dvm_second: bool,
    dvm_first: bool,
    synthetic: bool,
    /// ARLOCK of the request; an Exclusive CleanUnique the PoS exclusive monitor fails; the response carries EXOKAY.
    lock: bool,
    xfail: bool,
    exok: bool,
    cr_dt: bool,
    cr_pd: bool,
    locked: bool,
    /// The golden line when the last snoop answered: what the data the interconnect returns must equal.
    snap: Line,
    snap_x: Line,
}

pub struct AceIc {
    cfg: IcCfg,
    w: Shared,
    rng: Rng,
    pub cyc: u64,
    pub sig: Vec<AceS>,
    mem: Vec<Line>,
    mem_x: Vec<Line>,
    sf: Vec<u32>,
    /// The minimum PoS exclusive monitor (H D9.3.1): per port, a registered Exclusive sequence.
    pos_reg: Vec<bool>,
    /// DVM Syncs answered: (initiating port, recipients, Completes received, a copy of the Sync job to build the DVM Complete from, the id of the Sync job).
    syncs: Vec<(usize, u32, u32, Box<Job>, usize)>,
    /// Per port: the Syncs (job ids) that reached it on AC and that it has not completed yet, in the order of their AC handshakes at it. A DVM Complete names no Sync
    /// (E C12.2: a component only counts the Completes it owes), so the Completes of a port are the Completes of its Syncs in that order, whichever Syncs of other
    /// initiators overlap.
    sync_fifo: Vec<VecDeque<usize>>,
    /// The Completes already received for a Sync that has not been answered yet (its job id -> ports): a recipient may complete before the initiator got its R.
    sync_done: BTreeMap<usize, u32>,
    /// Per port: the next DVM message is the second part of a two-part message.
    dvm_second: Vec<bool>,
    /// The port in the middle of a two-part DVM message: no other DVM message goes out on AC until its second part was answered.
    dvm_owner: Option<usize>,
    lock: Vec<Option<usize>>,
    queue: Vec<VecDeque<usize>>,
    jobs: BTreeMap<usize, Job>,
    next_job: usize,
    rd_job: Vec<Option<usize>>,
    wr_job: Vec<Option<usize>>,
    snoop_port: Vec<Option<usize>>,
    armed: bool,
    pub snoops: u64,
}

fn bit(m: usize) -> u32 {
    1 << m
}

impl AceIc {
    pub fn new(cfg: IcCfg, w: Shared) -> Self {
        let n = cfg.classes.len();
        AceIc {
            rng: Rng::new(cfg.seed),
            cyc: 0,
            sig: vec![AceS::default(); n],
            mem: (0..cfg.n_lines).map(init_line).collect(),
            mem_x: vec![[0; WORDS]; cfg.n_lines],
            sf: vec![0; cfg.n_lines],
            pos_reg: vec![false; n],
            syncs: Vec::new(),
            sync_fifo: vec![VecDeque::new(); n],
            sync_done: BTreeMap::new(),
            dvm_second: vec![false; n],
            dvm_owner: None,
            lock: vec![None; cfg.n_lines],
            queue: vec![VecDeque::new(); cfg.n_lines],
            jobs: BTreeMap::new(),
            next_job: 0,
            rd_job: vec![None; n],
            wr_job: vec![None; n],
            snoop_port: vec![None; n],
            armed: false,
            snoops: 0,
            cfg,
            w,
        }
    }

    fn fault(&mut self, f: PinFault) -> bool {
        if self.cfg.fault == Some(f) && self.armed {
            self.armed = false;
            true
        } else {
            false
        }
    }

    /// Jobs still in flight (for drain / deadlock reporting).
    pub fn busy(&self) -> usize {
        self.jobs.len()
    }

    pub fn clock(&mut self, reset_n: bool, m: &[AceM]) {
        if !reset_n {
            let (cfg, w) = (self.cfg.clone(), self.w.clone());
            *self = AceIc::new(cfg, w);
            return;
        }
        self.cyc += 1;
        if self.cfg.fault.is_some() && self.cyc == self.cfg.fault_at {
            self.armed = true;
        }
        let prev = self.sig.clone();
        // front ends: handshakes of the cycle that ended
        for p in 0..self.sig.len() {
            if prev[p].arready && m[p].arvalid && self.rd_job[p].is_none() {
                self.new_job(p, false, &m[p]);
            }
            if prev[p].awready && m[p].awvalid && self.wr_job[p].is_none() {
                self.new_job(p, true, &m[p]);
            }
            if prev[p].wready && m[p].wvalid
                && let Some(j) = self.wr_job[p].and_then(|id| self.jobs.get_mut(&id))
            {
                let b = j.wgot;
                if b < BEATS {
                    j.wbuf[b * DB..(b + 1) * DB].copy_from_slice(&m[p].wdata);
                    j.wxbuf[b * DB..(b + 1) * DB].copy_from_slice(&m[p].wxd);
                    for i in 0..DB {
                        j.wmask[b * DB + i] = m[p].wstrb >> i & 1 != 0;
                    }
                }
                j.wgot += 1;
            }
        }
        let ids: Vec<usize> = self.jobs.keys().copied().collect();
        for id in ids {
            self.advance(id, &prev, m);
        }
        // the DVM Complete to the initiator of a Sync once every recipient's Complete is in (H D13.2.2 step 7)
        let (ready, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.syncs).into_iter().partition(|s| s.1 == s.2);
        self.syncs = rest;
        for (origin, _, _, tmpl, _) in ready {
            let jid = self.next_job;
            self.next_job += 1;
            let mut j = *tmpl;
            j.synthetic = true;
            j.kind = Kind::DvmComplete;
            j.snoop_kind = Kind::DvmComplete;
            j.dvm_addr = 0;
            j.port = origin;
            let mut origin = origin;
            let mut spurious = false;
            if self.cfg.fault == Some(PinFault::DvmEarlyComplete) && self.armed {
                // the fault: the DVM Complete goes to a Manager that has no Sync in progress (the checker can tell then)
                let busy = |t: usize, me: &Self| me.syncs.iter().any(|s| s.0 == t) || me.jobs.values().any(|x| x.port == t && matches!(x.kind, Kind::DvmMessage | Kind::DvmComplete));
                let n = self.cfg.classes.len();
                if let Some(w) = (0..n).find(|&t| t != origin && self.cfg.classes[t] == Class::Ace && !busy(t, self)) {
                    self.armed = false;
                    origin = w;
                    j.port = w;
                } else if (0..n).filter(|&t| self.cfg.classes[t] == Class::Ace).count() == 1 {
                    // a lone ACE Manager has nobody else to be completed wrongly: a second DVM Complete follows the genuine one, when no Sync is left to complete
                    self.armed = false;
                    spurious = true;
                }
            }
            j.targets = vec![origin];
            j.ti = 0;
            j.stage = Stage::SnAc;
            j.wake = self.cyc + 1;
            j.locked = false;
            if spurious {
                let again = self.next_job;
                self.next_job += 1;
                self.jobs.insert(again, j.clone());
            }
            self.jobs.insert(jid, j);
        }
        self.drive();
    }

    fn new_job(&mut self, p: usize, write: bool, m: &AceM) {
        let (id, addr, domain, snoop, bar) = if write { (m.awid, m.awaddr, m.awdomain, m.awsnoop, m.awbar) } else { (m.arid, m.araddr, m.ardomain, m.arsnoop, m.arbar) };
        let kind = if write { decode_write(self.cfg.classes[p], bar & 1 != 0, domain, snoop) } else { decode_read(bar & 1 != 0, domain, snoop) };
        let Some(kind) = kind else {
            let c = self.cyc;
            lock(&self.w).error(c, format!("interconnect: undecodable request from port {p}: snoop {snoop:#x} domain {domain}"));
            return;
        };
        let barrier = kind.is_barrier() || kind == Kind::DvmComplete;
        let line = if barrier || kind == Kind::DvmMessage { 0 } else { addr_line(addr) };
        let jid = self.next_job;
        self.next_job += 1;
        let direct = matches!(kind, Kind::WriteClean | Kind::WriteBack | Kind::WriteEvict | Kind::Evict);
        let mut job = Job {
            port: p,
            kind,
            line,
            id,
            stage: if direct { Stage::WbData } else if barrier { Stage::Barrier } else if kind == Kind::DvmMessage { Stage::SnAc } else { Stage::Queued },
            wake: self.cyc + self.rng.range(1, 3),
            targets: Vec::new(),
            ti: 0,
            stop_early: false,
            snoop_kind: Kind::ReadUnique,
            pd_data: None,
            pd_xd: [0; WORDS],
            any_data: None,
            any_xd: [0; WORDS],
            retained: false,
            wu: false,
            out: [0; WORDS],
            out_x: [0; WORDS],
            is: false,
            pd: false,
            n_beats: 0,
            wbuf: [0; LINE_BYTES],
            wxbuf: [0; LINE_BYTES],
            wmask: [false; LINE_BYTES],
            wgot: 0,
            cd_buf: [0; LINE_BYTES],
            cd_xbuf: [0; LINE_BYTES],
            dvm: matches!(kind, Kind::DvmMessage | Kind::DvmComplete),
            dvm_addr: if write { 0 } else { m.araddr },
            dvm_second: false,
            dvm_first: false,
            synthetic: false,
            lock: !write && m.arlock,
            xfail: false,
            exok: false,
            cr_dt: false,
            cr_pd: false,
            locked: false,
            snap: [0; WORDS],
            snap_x: [0; WORDS],
        };
        if write {
            self.wr_job[p] = Some(jid);
        } else {
            self.rd_job[p] = Some(jid);
        }
        // the PoS exclusive monitor sees the transaction when it is received
        if !write && m.arlock && self.cfg.classes[p] == Class::Ace {
            match kind {
                Kind::ReadClean | Kind::ReadShared => self.pos_reg[p] = self.cfg.fault != Some(PinFault::ExclNoSet),
                Kind::CleanUnique => {
                    let pass = self.pos_reg[p];
                    if pass {
                        for (o, reg) in self.pos_reg.iter_mut().enumerate() {
                            *reg = o == p;
                        }
                    } else {
                        self.pos_reg[p] = self.cfg.fault != Some(PinFault::ExclNoSet);
                    }
                    job.xfail = !pass;
                }
                _ => {}
            }
        }
        if kind == Kind::DvmMessage {
            job.dvm_second = std::mem::replace(&mut self.dvm_second[p], false);
            if !job.dvm_second && m.araddr & 1 != 0 {
                self.dvm_second[p] = true;
                job.dvm_first = true;
            }
            // distributed to every other ACE manager (H D13.2.1); a fault flips a payload bit once
            job.targets = (0..self.cfg.classes.len()).filter(|&t| t != p && self.cfg.classes[t] == Class::Ace).collect();
            job.snoop_kind = Kind::DvmMessage;
            if self.cfg.fault == Some(PinFault::DvmBadPayload) && self.armed {
                self.armed = false;
                job.dvm_addr ^= 0x20;
            }
            if job.targets.is_empty() {
                job.stage = Stage::Respond;
            }
        }
        if !direct && !barrier && kind != Kind::DvmMessage {
            self.queue[line].push_back(jid);
        }
        self.jobs.insert(jid, job);
    }

    fn finish(&mut self, id: usize) {
        let j = self.jobs.remove(&id).unwrap();
        if self.lock[j.line] == Some(id) {
            self.lock[j.line] = None;
        }
        if j.synthetic {
            return;
        }
        if kind_is_write(j.kind) {
            self.wr_job[j.port] = None;
        } else {
            self.rd_job[j.port] = None;
        }
    }

    fn advance(&mut self, id: usize, prev: &[AceS], m: &[AceM]) {
        let Some(j) = self.jobs.get(&id) else { return };
        let (stage, port, wake) = (j.stage.clone(), j.port, j.wake);
        if self.cyc < wake {
            return;
        }
        match stage {
            Stage::Queued => self.try_begin(id),
            Stage::SnAc => {
                let t = self.jobs[&id].targets[self.jobs[&id].ti];
                if self.snoop_port[t] != Some(id) {
                    if self.jobs[&id].kind == Kind::DvmMessage && self.dvm_owner.is_some_and(|o| o != self.jobs[&id].port) {
                        return;
                    }
                    if self.jobs[&id].dvm_first {
                        self.dvm_owner = Some(self.jobs[&id].port);
                    }
                    if self.snoop_port[t].is_some() {
                        return;
                    }
                    self.snoop_port[t] = Some(id);
                    return;
                }
                if prev[t].acvalid && m[t].acready {
                    let j = &self.jobs[&id];
                    if j.kind == Kind::DvmMessage && !j.dvm_second && (j.dvm_addr >> 12) & 7 == 4 {
                        self.sync_fifo[t].push_back(id);
                    }
                    self.jobs.get_mut(&id).unwrap().stage = Stage::SnCr;
                }
            }
            Stage::SnCr => {
                let (t, line, kind) = {
                    let j = &self.jobs[&id];
                    (j.targets[j.ti], j.line, j.snoop_kind)
                };
                let _ = kind;
                if prev[t].crready && m[t].crvalid {
                    let resp = m[t].crresp;
                    let (dt, pd, is, wu) = (resp & 1 != 0, resp & 4 != 0, resp & 8 != 0, resp & 16 != 0);
                    if !is && !self.jobs[&id].dvm {
                        self.sf[line] &= !bit(t);
                    }
                    if self.jobs[&id].dvm && !self.jobs[&id].synthetic && self.jobs[&id].targets.len() > 1 && self.fault(PinFault::DvmShortRound) {
                        // the round ends after the first recipient (DVM-4)
                        let j = self.jobs.get_mut(&id).unwrap();
                        j.ti = j.targets.len().saturating_sub(1);
                    }
                    self.snoops += 1;
                    let (gold, gold_x) = {
                        let g = lock(&self.w);
                        (g.golden[line], g.golden_x[line])
                    };
                    let j = self.jobs.get_mut(&id).unwrap();
                    j.snap = gold;
                    j.snap_x = gold_x;
                    j.retained |= is;
                    j.wu |= wu;
                    j.cr_dt = dt;
                    j.cr_pd = pd;
                    if dt {
                        j.stage = Stage::SnCd { beat: 0 };
                    } else {
                        j.ti += 1;
                        j.stage = Stage::SnAc;
                        self.snoop_port[t] = None;
                        self.next_snoop(id);
                    }
                }
            }
            Stage::SnCd { beat } => {
                let t = {
                    let j = &self.jobs[&id];
                    j.targets[j.ti]
                };
                if prev[t].cdready && m[t].cdvalid {
                    let j = self.jobs.get_mut(&id).unwrap();
                    j.cd_buf[beat * DB..(beat + 1) * DB].copy_from_slice(&m[t].cddata);
                    j.cd_xbuf[beat * DB..(beat + 1) * DB].copy_from_slice(&m[t].cdxd);
                    if beat + 1 == BEATS {
                        let (d, dx) = (bytes_to_line(&j.cd_buf), bytes_to_line(&j.cd_xbuf));
                        j.any_data = Some(d);
                        j.any_xd = dx;
                        if j.cr_pd {
                            j.pd_data = Some(d);
                            j.pd_xd = dx;
                        }
                        j.ti += 1;
                        j.stage = Stage::SnAc;
                        self.snoop_port[t] = None;
                        self.next_snoop(id);
                    } else {
                        j.stage = Stage::SnCd { beat: beat + 1 };
                    }
                }
            }
            Stage::Barrier => {
                // the barrier of a port is answered in the order the port's other jobs finished: after the jobs that arrived before it (H D8.4.3)
                let older = self.jobs.iter().any(|(jid, j)| j.port == port && *jid < id && !j.kind.is_barrier() && j.kind.is_write() == self.jobs[&id].kind.is_write());
                if !older {
                    let j = self.jobs.get_mut(&id).unwrap();
                    j.wake = self.cyc + 1;
                    if j.kind.is_write() {
                        j.stage = Stage::BDrive;
                    } else {
                        j.n_beats = 1;
                        j.stage = Stage::RBeat { beat: 0 };
                    }
                }
            }
            Stage::Respond => self.respond(id),
            Stage::RBeat { beat } => {
                if prev[port].rvalid && m[port].rready {
                    let (n, kind) = {
                        let j = &self.jobs[&id];
                        (j.n_beats, j.kind)
                    };
                    if beat + 1 == n {
                        self.on_read_done(id, kind);
                        let lite = self.cfg.classes[port] != Class::Ace;
                        if lite {
                            self.finish(id);
                        } else {
                            self.jobs.get_mut(&id).unwrap().stage = Stage::WaitRack;
                        }
                    } else {
                        self.jobs.get_mut(&id).unwrap().stage = Stage::RBeat { beat: beat + 1 };
                    }
                }
            }
            Stage::WaitRack => {
                if m[port].rack {
                    self.finish(id);
                }
            }
            Stage::WbData => {
                let (kind, got) = {
                    let j = &self.jobs[&id];
                    (j.kind, j.wgot)
                };
                if kind == Kind::Evict || got >= BEATS {
                    let (line, d) = {
                        let j = &self.jobs[&id];
                        (j.line, bytes_to_line(&j.wbuf))
                    };
                    if matches!(kind, Kind::WriteBack | Kind::WriteClean) {
                        self.mem[line] = d;
                        self.mem_x[line] = bytes_to_line(&self.jobs[&id].wxbuf);
                    }
                    self.jobs.get_mut(&id).unwrap().stage = Stage::BDrive;
                }
            }
            Stage::BDrive => {
                if prev[port].bvalid && m[port].bready {
                    let (kind, line) = {
                        let j = &self.jobs[&id];
                        (j.kind, j.line)
                    };
                    let ace = self.cfg.classes[port] == Class::Ace;
                    if matches!(kind, Kind::WriteBack | Kind::WriteEvict | Kind::Evict) {
                        self.sf[line] &= !bit(port);
                    }
                    if ace && matches!(kind, Kind::WriteBack | Kind::WriteClean | Kind::WriteEvict | Kind::Evict | Kind::WriteBarrier) {
                        self.jobs.get_mut(&id).unwrap().stage = Stage::WaitWack;
                    } else {
                        self.finish(id);
                    }
                }
            }
            Stage::WaitWack => {
                if m[port].wack {
                    self.finish(id);
                }
            }
        }
    }

    fn next_snoop(&mut self, id: usize) {
        let j = self.jobs.get_mut(&id).unwrap();
        let done = j.ti >= j.targets.len() || j.wu || (j.stop_early && j.any_data.is_some());
        if done {
            j.stage = Stage::Respond;
            j.wake = self.cyc + 1;
        }
    }

    fn try_begin(&mut self, id: usize) {
        let (line, port, kind) = {
            let j = &self.jobs[&id];
            (j.line, j.port, j.kind)
        };
        if self.lock[line].is_some() || self.queue[line].front() != Some(&id) {
            return;
        }
        self.lock[line] = Some(id);
        self.queue[line].pop_front();
        let n = self.cfg.classes.len();
        let xfail = self.jobs[&id].xfail;
        let mut targets: Vec<usize> = (0..n).filter(|&t| t != port && !xfail && self.sf[line] & bit(t) != 0).collect();
        for i in (1..targets.len()).rev() {
            let k = self.rng.below(i as u64 + 1) as usize;
            targets.swap(i, k);
        }
        if kind == Kind::ReadUnique && !targets.is_empty() && self.fault(PinFault::MissingSnoop) {
            targets.remove(0);
        }
        let reads = matches!(kind, Kind::ReadOnce | Kind::ReadClean | Kind::ReadNotSharedDirty | Kind::ReadShared);
        let stop_early = reads && self.rng.pct(50);
        let sk = self.pick_snoop_kind(kind);
        let (gold, gold_x) = {
            let g = lock(&self.w);
            (g.golden[line], g.golden_x[line])
        };
        let j = self.jobs.get_mut(&id).unwrap();
        j.snap = gold;
        j.snap_x = gold_x;
        j.locked = true;
        j.targets = targets;
        j.stop_early = stop_early;
        j.snoop_kind = sk;
        j.stage = Stage::SnAc;
        j.wake = self.cyc + 1;
        if j.targets.is_empty() {
            j.stage = Stage::Respond;
        }
    }

    /// The snoop the interconnect sends for a request (H Table D5-1 recommended map or one of the Table D5-2 alternatives).
    fn pick_snoop_kind(&mut self, req: Kind) -> Kind {
        use Kind::*;
        let alt = self.rng.pct(30);
        match req {
            ReadOnce | ReadClean | ReadNotSharedDirty | ReadShared => {
                if alt {
                    [ReadClean, ReadNotSharedDirty, ReadShared, ReadUnique, CleanInvalid][self.rng.below(5) as usize]
                } else if req == ReadOnce {
                    ReadOnce
                } else {
                    req
                }
            }
            ReadUnique | CleanInvalid | WriteUnique => {
                if (req == ReadUnique) != alt {
                    ReadUnique
                } else {
                    CleanInvalid
                }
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

    /// All snoops done: decide data, memory update and the response bits (H D6.3, D6.4).
    fn respond(&mut self, id: usize) {
        use Kind::*;
        if self.jobs[&id].synthetic {
            // the interconnect's own DVM Complete to the initiator of a Sync: nothing to answer
            return self.finish(id);
        }
        if self.jobs[&id].dvm {
            let d = self.rng.range(1, 3);
            let j = self.jobs.get_mut(&id).unwrap();
            j.n_beats = 1;
            j.wake = self.cyc + d;
            j.stage = Stage::RBeat { beat: 0 };
            return;
        }
        let (line, req, kind, retained, pd_data, any_data, wgot) = {
            let j = &self.jobs[&id];
            (j.line, j.port, j.kind, j.retained, j.pd_data, j.any_data, j.wgot)
        };
        if kind.is_write() && wgot < BEATS {
            return;
        }
        let (mem, mem_x) = (self.mem[line], self.mem_x[line]);
        let others = self.sf[line] & !bit(req) != 0;
        let stale = matches!(kind, ReadUnique | ReadShared) && pd_data.is_some() && self.fault(PinFault::StaleData);
        let (src, src_x) = if stale {
            (mem, mem_x)
        } else if let Some(d) = pd_data {
            (d, self.jobs[&id].pd_xd)
        } else if let Some(d) = any_data {
            (d, self.jobs[&id].any_xd)
        } else {
            (mem, mem_x)
        };
        let takes_pd = match kind {
            ReadShared | ReadUnique => true,
            ReadNotSharedDirty => !others && !retained,
            _ => false,
        };
        let discards = matches!(kind, MakeUnique | MakeInvalid | WriteLineUnique);
        if let Some(d) = pd_data
            && !takes_pd
            && !discards
            && !stale
        {
            self.mem[line] = d;
            self.mem_x[line] = self.jobs[&id].pd_xd;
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
        let (mut out, mut out_x) = (src, src_x);
        if matches!(kind, ReadOnce | ReadShared | ReadClean | ReadNotSharedDirty) && out_x != [0; WORDS] && self.fault(PinFault::XLost) {
            out_x = [0; WORDS];
        }
        let cyc = self.cyc;
        if matches!(kind, WriteUnique | WriteLineUnique) {
            // merge the written bytes: memory and the golden value change at this ordering point
            let (mut base, mut base_x) = match pd_data {
                Some(d) if kind == WriteUnique => (line_to_bytes(&d), line_to_bytes(&self.jobs[&id].pd_xd)),
                _ => (line_to_bytes(&self.mem[line]), line_to_bytes(&self.mem_x[line])),
            };
            let (mut gold, mut gold_x) = {
                let g = lock(&self.w);
                (line_to_bytes(&g.golden[line]), line_to_bytes(&g.golden_x[line]))
            };
            let j = &self.jobs[&id];
            for i in 0..LINE_BYTES {
                if j.wmask[i] {
                    base[i] = j.wbuf[i];
                    base_x[i] = j.wxbuf[i];
                    gold[i] = j.wbuf[i];
                    gold_x[i] = j.wxbuf[i];
                }
            }
            {
                let mut g = lock(&self.w);
                g.golden[line] = bytes_to_line(&gold);
                g.golden_x[line] = bytes_to_line(&gold_x);
            }
            self.mem[line] = bytes_to_line(&base);
            self.mem_x[line] = bytes_to_line(&base_x);
            out = self.mem[line];
            out_x = self.mem_x[line];
        } else if kind == ReadOnce {
            let (gold, gold_x) = (self.jobs[&id].snap, self.jobs[&id].snap_x);
            if out != gold || out_x != gold_x {
                let j = &self.jobs[&id];
                let (tg, pd, an, sfv, stv) = (j.targets.clone(), j.pd_data.is_some(), j.any_data.is_some(), self.sf[line], (0..self.cfg.classes.len()).map(|m| lock(&self.w).st[m][line]).collect::<Vec<_>>());
                lock(&self.w).error(cyc, format!("{}interconnect: ReadOnce of line {line} for port {req} returns {out:x?} (unknown bits {out_x:x?}), golden {gold:x?} (unknown bits {gold_x:x?}) (stale) targets {tg:?} pd {pd} any {an} sf {sfv:b} states {stv:?}", xonly(&out, &gold)));
            }
        }
        let n = if kind.single_beat() { 1 } else if kind.is_write() { 0 } else { BEATS };
        let d = self.rng.range(1, 3);
        let j = self.jobs.get_mut(&id).unwrap();
        // EXOKAY: an Exclusive Load (the Manager's sequence is registered), a passing Exclusive Store; a ReadShared without ARLOCK with the fault
        j.exok = (j.lock && matches!(kind, ReadClean | ReadShared | CleanUnique) && !j.xfail) || (!j.lock && kind == ReadShared && self.cfg.fault == Some(PinFault::ExclOkayNoLock) && self.armed && {
            self.armed = false;
            true
        });
        j.out = out;
        j.out_x = out_x;
        j.is = is;
        j.pd = pd;
        j.n_beats = n;
        j.wake = self.cyc + d;
        if kind.is_write() {
            j.stage = Stage::BDrive;
        } else {
            j.stage = Stage::RBeat { beat: 0 };
        }
    }

    fn on_read_done(&mut self, id: usize, kind: Kind) {
        let (line, port) = {
            let j = &self.jobs[&id];
            (j.line, j.port)
        };
        if kind == Kind::DvmMessage && self.jobs[&id].dvm_second {
            self.dvm_owner = None;
        }
        if kind == Kind::DvmMessage && !self.jobs[&id].dvm_second && (self.jobs[&id].dvm_addr >> 12) & 7 == 4 {
            // a Sync was answered: its recipients owe a DVM Complete each; the initiator gets one when all arrived
            let j = self.jobs[&id].clone();
            let recips = j.targets.iter().fold(0u32, |m, t| m | 1 << t);
            let early = self.sync_done.remove(&id).unwrap_or(0);
            self.syncs.push((port, recips, early, Box::new(j), id));
            lock(&self.w).dvm[1] += 1;
        }
        if kind == Kind::DvmComplete {
            let sid = self.sync_fifo[port].pop_front();
            if self.cfg.fault == Some(PinFault::DvmSyncAttribution) {
                if let Some(s) = self.syncs.iter_mut().find(|s| s.1 >> port & 1 != 0 && s.2 >> port & 1 == 0) {
                    s.2 |= 1 << port;
                }
            } else if let Some(sid) = sid {
                match self.syncs.iter_mut().find(|s| s.4 == sid) {
                    Some(s) => s.2 |= 1 << port,
                    None => *self.sync_done.entry(sid).or_insert(0) |= 1 << port,
                }
            }
        }
        if self.cfg.classes[port] == Class::Ace && !self.jobs[&id].xfail && matches!(kind, Kind::ReadClean | Kind::ReadNotSharedDirty | Kind::ReadShared | Kind::ReadUnique | Kind::CleanUnique | Kind::MakeUnique) {
            self.sf[line] |= bit(port);
        }
    }

    fn drive(&mut self) {
        let n = self.sig.len();
        let mut s = vec![AceS::default(); n];
        for p in 0..n {
            s[p].arready = self.rd_job[p].is_none();
            s[p].awready = self.wr_job[p].is_none();
            if let Some(j) = self.wr_job[p].and_then(|id| self.jobs.get(&id)) {
                s[p].wready = j.kind != Kind::Evict && !j.kind.is_barrier() && j.wgot < BEATS;
            }
        }
        for (jid, j) in self.jobs.iter() {
            let p = j.port;
            match j.stage {
                Stage::SnAc => {
                    let t = j.targets[j.ti];
                    if self.snoop_port[t] == Some(*jid) {
                        s[t].acvalid = true;
                        s[t].acaddr = if j.dvm { j.dvm_addr } else { line_addr(j.line) };
                        s[t].acsnoop = encode_snoop(j.snoop_kind);
                    }
                }
                Stage::SnCr => s[j.targets[j.ti]].crready = true,
                Stage::SnCd { .. } => s[j.targets[j.ti]].cdready = true,
                Stage::RBeat { beat } if self.cyc >= j.wake => {
                    let lite = self.cfg.classes[p] != Class::Ace;
                    s[p].rvalid = true;
                    s[p].rid = j.id;
                    s[p].rlast = beat + 1 == j.n_beats;
                    s[p].rresp = if lite { 0 } else { u8::from(j.is) << 3 | u8::from(j.pd) << 2 | u8::from(j.exok) };
                    if !j.kind.single_beat() {
                        let b = line_to_bytes(&j.out);
                        s[p].rdata.copy_from_slice(&b[beat * DB..(beat + 1) * DB]);
                        s[p].rxd.copy_from_slice(&line_to_bytes(&j.out_x)[beat * DB..(beat + 1) * DB]);
                    }
                }
                Stage::BDrive if self.cyc >= j.wake => {
                    s[p].bvalid = true;
                    s[p].bid = j.id;
                }
                _ => {}
            }
        }
        self.sig = s;
    }
}

fn kind_is_write(k: Kind) -> bool {
    k.is_write()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the monitor adapter: pins -> checker events

pub struct AceMon {
    pub ck: Checker,
    w: Shared,
    pub cyc: u64,
    classes: Vec<Class>,
    pub rtl_ops: Vec<u64>,
    pub n_events: u64,
    /// Unknown values reported so far.
    pub n_unknown: u64,
    /// Data beats that crossed the pins with at least one unknown bit: write data, read data, snoop data.
    pub x_beats: [u64; 3],
}

impl AceMon {
    pub fn new(classes: Vec<Class>, w: Shared) -> Self {
        let mut c = AceCfg::new(classes.clone(), DB, LINE_BYTES);
        c.snoop_filter = true;
        let n = classes.len();
        AceMon { ck: Checker::new(c), w, cyc: 0, classes, rtl_ops: vec![0; n], n_events: 0, n_unknown: 0, x_beats: [0; 3] }
    }

    pub fn clock(&mut self, reset_n: bool, m: &[AceM], s: &[AceS]) {
        if !reset_n {
            return;
        }
        self.cyc += 1;
        let c = self.cyc;
        // the cache-state reports of the cycles before this one, then this cycle's bus events (a report follows its cause)
        let mut reps = Vec::new();
        {
            let mut g = lock(&self.w);
            while g.reports.front().is_some_and(|(rc, _)| *rc < c) {
                reps.push(g.reports.pop_front().unwrap());
            }
        }
        for (rc, ev) in reps {
            self.ck.event(rc, ev);
        }
        for p in 0..self.classes.len() {
            let (m, s) = (&m[p], &s[p]);
            let ace = self.classes[p] == Class::Ace;
            let mut ev = Vec::new();
            if ace && m.rack {
                ev.push(Ev::Rack { mgr: p });
            }
            if ace && m.wack {
                ev.push(Ev::Wack { mgr: p });
            }
            if s.acvalid && m.acready {
                ev.push(Ev::Ac { mgr: p, addr: s.acaddr, snoop: s.acsnoop });
            }
            if s.rvalid && m.rready && s.rxd != [0; DB] {
                self.x_beats[1] += 1;
            }
            if m.wvalid && s.wready && m.wxd != [0; DB] {
                self.x_beats[0] += 1;
            }
            if m.cdvalid && s.cdready && m.cdxd != [0; DB] {
                self.x_beats[2] += 1;
            }
            if m.crvalid && s.crready {
                ev.push(Ev::Cr { mgr: p, resp: m.crresp });
            }
            if m.cdvalid && s.cdready {
                ev.push(Ev::Cd { mgr: p, last: m.cdlast });
            }
            if s.rvalid && m.rready {
                ev.push(Ev::R { mgr: p, id: s.rid, last: s.rlast, resp: s.rresp });
                if s.rlast {
                    self.rtl_ops[p] += 1;
                }
            }
            if s.bvalid && m.bready {
                ev.push(Ev::B { mgr: p, id: s.bid, resp: s.bresp });
                self.rtl_ops[p] += 1;
            }
            if m.awvalid && s.awready {
                ev.push(Ev::Req(AReq { mgr: p, write: true, id: m.awid, addr: m.awaddr, len: m.awlen, size: m.awsize, burst: m.awburst, lock: m.awlock, cache: m.awcache, prot: 0, domain: m.awdomain, bar: m.awbar, snoop: m.awsnoop, unique: m.awunique }));
            }
            if m.arvalid && s.arready {
                ev.push(Ev::Req(AReq { mgr: p, write: false, id: m.arid, addr: m.araddr, len: m.arlen, size: m.arsize, burst: m.arburst, lock: m.arlock, cache: m.arcache, prot: 0, domain: m.ardomain, bar: m.arbar, snoop: m.arsnoop, unique: false }));
            }
            for e in ev {
                self.n_events += 1;
                self.ck.event(c, e);
            }
        }
        lock(&self.w).check_touched(c);
    }

    /// An unknown (X / Z) value on `what` of port `port` in the current cycle (found by the pin adapter; rule X-1).
    pub fn unknown(&mut self, port: usize, what: String) {
        self.ck.event(self.cyc, Ev::Unknown { mgr: port, what });
        self.n_unknown += 1;
    }

    pub fn finish(&mut self) {
        self.ck.finish();
    }

    /// Scoreboard errors plus checker violations.
    pub fn violations(&self) -> usize {
        self.ck.violations.len() + lock(&self.w).errors.len()
    }
}

/// A complete back-to-back system for tests and the model-only topologies: caching managers, Lite managers, interconnect and monitor.
pub struct AceBench {
    pub w: Shared,
    pub mgrs: Vec<AceMgr>,
    pub lites: Vec<AceLiteMgr>,
    pub ic: AceIc,
    pub mon: AceMon,
    pub cycle: u64,
    /// Evaluate the models of one edge in the opposite order (the result must not change: the side channel is order independent).
    pub reverse: bool,
}

impl AceBench {
    #[allow(clippy::too_many_arguments)]
    pub fn new(n_cached: usize, n_lite: usize, n_lines: usize, store_lines: usize, seed: u64, n_ops: u64, issue_pct: u32, fault: Option<PinFault>) -> Self {
        let n = n_cached + n_lite;
        let w = World::new(n, n_lines);
        let mut classes = vec![Class::Ace; n_cached];
        classes.extend(vec![Class::Lite; n_lite]);
        let mgr_fault = matches!(fault, Some(PinFault::IllegalState | PinFault::MissingRack | PinFault::DvmBadCache | PinFault::DvmSplitId));
        let mgrs = (0..n_cached)
            .map(|i| AceMgr::new(PinMgrCfg { idx: i, n_lines, store_lines, seed: seed * 31 + i as u64, issue_pct, n_ops, fault: if mgr_fault && i == 0 { fault } else { None }, fault_at: 2000, excl_pct: 0, dvm_pct: 0 }, w.clone()))
            .collect();
        let lites = (0..n_lite)
            .map(|i| AceLiteMgr::new(LiteCfg { idx: n_cached + i, n_lines, own_lo: store_lines, own_stride: n_lite, own_off: i, seed: seed * 77 + i as u64, issue_pct, n_ops, xdata: false, barrier_pct: 0, bar_fault: 0 }, w.clone()))
            .collect();
        let ic = AceIc::new(IcCfg { classes: classes.clone(), n_lines, seed: seed * 13 + 5, fault: if mgr_fault { None } else { fault }, fault_at: 2000 }, w.clone());
        let mon = AceMon::new(classes, w.clone());
        AceBench { w, mgrs, lites, ic, mon, cycle: 0, reverse: false }
    }

    pub fn step(&mut self) {
        self.cycle += 1;
        let n = self.ic.sig.len();
        let mut m: Vec<AceM> = self.mgrs.iter().map(|x| x.sig.clone()).collect();
        m.extend(self.lites.iter().map(|x| x.sig.clone()));
        let s = self.ic.sig.clone();
        let nc = self.mgrs.len();
        if self.reverse {
            self.ic.clock(true, &m);
            for (i, l) in self.lites.iter_mut().enumerate().rev() {
                l.clock(true, &s[nc + i]);
            }
            for (i, g) in self.mgrs.iter_mut().enumerate().rev() {
                g.clock(true, &s[i]);
            }
            self.mon.clock(true, &m, &s);
        } else {
            self.mon.clock(true, &m, &s);
            for (i, g) in self.mgrs.iter_mut().enumerate() {
                g.clock(true, &s[i]);
            }
            for (i, l) in self.lites.iter_mut().enumerate() {
                l.clock(true, &s[nc + i]);
            }
            self.ic.clock(true, &m);
        }
        debug_assert_eq!(n, m.len());
    }

    /// Every ACE-Lite manager writes data with unknown bits (they must travel through the interconnect and the caches unchanged).
    pub fn with_xdata(mut self) -> Self {
        for l in &mut self.lites {
            l.cfg.xdata = true;
        }
        self
    }

    /// Every ACE-Lite manager issues barrier pairs (`pct` percent of the cycles in which none is in flight); `fault` as in [`LiteCfg::bar_fault`].
    pub fn with_barriers(mut self, pct: u32, fault: u8) -> Self {
        for l in &mut self.lites {
            l.cfg.barrier_pct = pct;
            l.cfg.bar_fault = fault;
        }
        self
    }

    /// Every caching manager issues DVM messages / Syncs on `pct` percent of its operations (H D13).
    pub fn with_dvm(mut self, pct: u32) -> Self {
        for m in &mut self.mgrs {
            m.cfg.dvm_pct = pct;
        }
        self
    }

    /// Every caching manager runs Exclusive sequences (H D9) on `pct` percent of its operations.
    pub fn with_excl(mut self, pct: u32) -> Self {
        for m in &mut self.mgrs {
            m.cfg.excl_pct = pct;
        }
        self
    }

    pub fn all_done(&self) -> bool {
        self.mgrs.iter().all(AceMgr::done) && self.lites.iter().all(AceLiteMgr::done)
    }

    /// Run until every manager finished (then drain) or `max` cycles; finish the checker.
    pub fn run(&mut self, max: u64) {
        while self.cycle < max && !self.all_done() {
            self.step();
        }
        for _ in 0..200 {
            self.step();
        }
        self.mon.finish();
    }
}
