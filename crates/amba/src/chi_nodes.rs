// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHI coherent system as separate nodes on real flit pins: [`RnF`] (fully coherent caching Request Node), [`HnF`] (Home with a directory /
//! snoop filter, a tracker table, Request Retry and `PCrdGrant`), [`SnF`] (memory) and the pin monitor / run controller [`ChiMon`].
//!
//! Every node owns one [`Ep`](crate::chi_link::Ep) per link end (the link layer of `chi_link`: `FLITPEND` / `FLITV` / `LCRDV` /
//! `LINKACTIVE`) and sees the rest of the system only through the pins of those ends; REQ, RSP, SNP and DAT flits (snoops included) are
//! packed to the bit layout of `chi_pin` when they cross a foreign-module boundary. The only off-pin channel is [`CWorld`]: the golden
//! data scoreboard (golden memory, the snapshot the Home took for every read and every snoop, the RN-F cache states and data for the
//! single-writer scoreboard) and the cycle-stamped cache-state reports that feed [`Checker`]'s state rules. Neither the Home nor any other
//! node *reads* the golden memory to compute a flit.
//!
//! Evaluation order within one clock edge never changes the result: a node reads only its pin inputs (the values of the cycle that ends at
//! the edge) and registers its outputs, and the monitor feeds the checker the reports of cycle `c - 1` before the pin events of cycle `c`
//! (a report is stamped with the edge that made it; the flit it answers crossed the pins at least one cycle earlier). The same
//! subset as `chi_sys`: Home-mediated flow, 64 B lines, 256-bit data (two beats), pre-E opcodes.
//!
//! Link layout: link `i < n_rn` joins RN `i` (end `A`: sends REQ) to the Home (end `B`); the last link joins the Home (end `A`, sends REQ)
//! to the SN-F (end `B`). RN-F `i` has id `1 + i`; the Home is [`HN`], the SN-F [`SN`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::chi::op::*;
use crate::chi::*;
use crate::ace_pin::{bytes_to_line, line_to_bytes};
use crate::chi_link::*;
use crate::chi_sys::{BASE, ChiStats, HN, SN, WORDS};
use crate::types::Rng;

pub type Line = [u64; WORDS];

use crate::chi::{atomic_geom, is_atomic, is_atomic_store};

fn beat_bytes(data: &[u64; 4]) -> [u8; 32] {
    let mut b = [0u8; 32];
    for (i, w) in data.iter().enumerate() {
        b[8 * i..8 * i + 8].copy_from_slice(&w.to_le_bytes());
    }
    b
}

fn beat_words(b: &[u8; 32]) -> [u64; 4] {
    let mut w = [0u64; 4];
    for (i, x) in w.iter_mut().enumerate() {
        *x = u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap());
    }
    w
}

/// The new value of an atomic: `old` is the value at the addressed location (`n` bytes); `operand` is the data of the request (AtomicCompare: compare value, then swap value).
fn atomic_exec(op: u8, old: &[u8], operand: &[u8]) -> Vec<u8> {
    use crate::addr::{AtomicOp, atomic_apply};
    let n = old.len();
    match op {
        0x38 => operand[..n].to_vec(),
        0x39 => {
            if old == &operand[..n] {
                operand[n..2 * n].to_vec()
            } else {
                old.to_vec()
            }
        }
        _ => {
            let aop = match op & 7 {
                0 => AtomicOp::Add,
                1 => AtomicOp::Clr,
                2 => AtomicOp::Eor,
                3 => AtomicOp::Set,
                4 => AtomicOp::Smax,
                5 => AtomicOp::Smin,
                6 => AtomicOp::Umax,
                _ => AtomicOp::Umin,
            };
            atomic_apply(aop, false, old, &operand[..n])
        }
    }
}
const TRACKERS: usize = 8;
const FULLBE: u64 = 0xFFFF_FFFF;

/// The bits of an 8-byte word that byte enables `be` select.
fn byte_mask(be: u8) -> u64 {
    (0..8).fold(0u64, |m, b| if be >> b & 1 != 0 { m | 0xFF << (b * 8) } else { m })
}
/// Cycle (after reset) at which an injected fault is armed.
pub const FAULT_AT: u64 = 2000;

/// The fault codes of `+AMBA_FAULT` (all injected once, after [`FAULT_AT`]).
pub mod fault {
    /// Home: ignores dirty snoop data for a ReadUnique / ReadShared and returns stale memory.
    pub const STALE_DATA: u32 = 1;
    /// RN-F 0: installs UniqueClean after a `CompData_SC`.
    pub const ILLEGAL_STATE: u32 = 2;
    /// Home: skips a holder on a ReadUnique (no SNP flit crosses the pins).
    pub const MISSING_SNOOP: u32 = 3;
    /// RN-F 0 transmitter: loses one L-credit of its RSP channel.
    pub const CREDIT_LEAK: u32 = 4;
    /// RN-F 0: after the run, reads one line and never sends its `CompAck`.
    pub const MISSING_COMPACK: u32 = 5;
    /// Home: drives one DAT flit to RN-F 0 without `FLITPEND` in the cycle before.
    pub const NO_FLITPEND: u32 = 6;
    /// RN-F 0: a request to the Home carries a `ReturnNID` (rule DMT-1).
    pub const RET_ON_REQ: u32 = 7;
    /// SN-F: a direct (DMT) data response carries a wrong `SrcID` (rule DMT-2).
    pub const DIRECT_SRC: u32 = 8;
    /// RN-F 0: the `CompAck` of a read whose data came directly is sent to the data's `SrcID`, not its `HomeNID` (rule DMT-3).
    pub const ACK_TO_SRC: u32 = 9;
    /// Home: a Forwarding snoop carries a `FwdTxnID` that is no request's TxnID (rule DCT-1).
    pub const DCT_FWD_IDS: u32 = 10;
    /// RN-F 0: the forwarded `CompData` and the `FwdState` of its snoop response disagree (rule DCT-3).
    pub const DCT_RESP_STATE: u32 = 11;
    /// RN-F 0: the forwarded `CompData` carries a wrong `HomeNID` (rule DCT-2).
    pub const DCT_DATA_IDS: u32 = 12;
    /// SN-F: a DoDWT write is answered with CompDBIDResp to the ReturnNID instead of DBIDResp (rule DWT-1).
    pub const DWT_COMP_DBID: u32 = 13;
    /// Home: a read without Excl is answered with Exclusive Okay (rule EXC-1).
    pub const EXCL_OKAY: u32 = 14;
    /// Home: the data of an Exclusive read comes straight from the Subordinate (rule EXC-2).
    pub const EXCL_DMT: u32 = 15;
    /// Home: an Exclusive Load is answered Exclusive Okay but sets no reservation (the exclusive scoreboard).
    pub const EXCL_NO_SET: u32 = 16;
    /// RN-F 0: an atomic request carries a misaligned address (rule ATM-1).
    pub const ATM_ALIGN: u32 = 17;
    /// Home: the CompData of an atomic carries a cached state (rule ATM-2).
    pub const ATM_RESP: u32 = 18;
    /// RN-F 0: the byte enables of an atomic's data cover a byte outside its window (rule ATM-3).
    pub const ATM_BE: u32 = 19;
    /// Home / SN-F: an atomic leaves the old value in memory (the golden line and later reads show it).
    pub const ATM_WRONG: u32 = 20;
    /// Home / SN-F: an atomic returns the original value with a bit flipped (the returned-value scoreboard).
    pub const ATM_BAD_RETURN: u32 = 21;
    /// RN-F 0: a DVMOp request has Addr[3] set (rule DVM-1).
    pub const DVM_REQ: u32 = 22;
    /// Home (MN): the second part of a SnpDVMOp carries another payload than the DVMOp's data (rule DVM-2).
    pub const DVM_PAYLOAD: u32 = 23;
    /// RN-F 0: answers a SnpDVMOp after its first part (rule DVM-3).
    pub const DVM_RESP_EARLY: u32 = 24;
    /// RN-F 0: sends a DVMOp(Sync) while an earlier DVMOp has no Comp (rule DVM-4).
    pub const DVM_SYNC_EARLY: u32 = 25;
    /// Home (MN): completes a DVMOp(Sync) before its snoop responses are in (rule DVM-5).
    pub const DVM_COMP_EARLY: u32 = 26;
    /// Home: a `WriteNoSnpPtl` is merged into a zero line instead of the line read before (the old bug, E.b 2.10.3): data scoreboard (a read-back).
    pub const PTL_ZERO_FILL: u32 = 27;
    /// Home (MN): the SnpDVMOp parts carry the pre-fix packing (the DVMOp's own bits, not E.b Table 8-8): rule DVM-2.
    pub const DVM_OLD_PACK: u32 = 28;
    /// Home: a PrefetchTgt that reaches it allocates a tracker that is never freed (the old bug, E.b 2.3.6 / 9.4.5): the tracker census.
    pub const PREFETCH_LEAK: u32 = 29;
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the off-pin channel

/// A cache-state report on its way to the checker: (producer cycle, node id, sequence, event).
type Report = (u64, u16, u64, Ev);

/// Golden data scoreboard and state reports shared by the nodes of one system (never a protocol signal).
pub struct CWorld {
    pub n_rnf: usize,
    pub n_lines: usize,
    pub golden: Vec<Line>,
    /// What the Home sent a requester, by (link, txn): the golden line at the time of the read (or the owner's line at its snoop).
    pub snaps: BTreeMap<(usize, u16), Line>,
    /// The golden line when RN-F `(link)` answered the snoop `(link, txn)`.
    pub snoop_snaps: BTreeMap<(usize, u16), Line>,
    /// Real cache state and data of every RN-F, per line (single-writer / stale-copy scoreboard).
    pub st: Vec<Vec<St>>,
    pub data: Vec<Vec<Line>>,
    /// Unknown planes of the RN-F cache data (data bits that arrived as X / Z travel on unchanged).
    pub xd: Vec<Vec<Line>>,
    pub touched: Vec<usize>,
    /// The value an atomic must return, by the Requester's (link, TxnID): set at the ordering point, compared with the CompData at the pins.
    pub atomic_exp: BTreeMap<(usize, u16), Vec<u8>>,
    /// The same for a far atomic, by the Home's request to the Subordinate (SrcID, TxnID), until the Home maps it to its Requester.
    pub atomic_sn: BTreeMap<(u16, u16), Vec<u8>>,
    reports: Vec<Report>,
    seq: u64,
    pub errors: Vec<String>,
    pub stats: ChiStats,
    /// Operations completed by the Rust RN-Fs (the controller waits for the target).
    ops_log: Vec<u64>,
    /// First edge at which the run controller's decision is visible to the nodes (`u64::MAX` = not taken): a node never sees a decision in
    /// the edge that made it, whichever node is evaluated first.
    pub quiesce_at: u64,
    pub epilogue_at: u64,
    pub deact_at: u64,
    /// Edge at which the fault run's epilogue read completed.
    pub epilogue_done_at: u64,
    /// Trackers the Home holds (set by the Home every clock): the run controller's census of a quiet system.
    pub hn_live: usize,
}

impl CWorld {
    pub fn new(n_rnf: usize, n_lines: usize) -> CWorld {
        let total = n_lines + 2;
        let golden: Vec<Line> = (0..total).map(init_line).collect();
        CWorld {
            n_rnf,
            n_lines,
            golden,
            snaps: BTreeMap::new(),
            snoop_snaps: BTreeMap::new(),
            st: vec![vec![St::I; total]; n_rnf],
            data: vec![vec![[0; WORDS]; total]; n_rnf],
            xd: vec![vec![[0; WORDS]; total]; n_rnf],
            touched: Vec::new(),
            atomic_exp: BTreeMap::new(),
            atomic_sn: BTreeMap::new(),
            reports: Vec::new(),
            seq: 0,
            errors: Vec::new(),
            stats: ChiStats::default(),
            ops_log: Vec::new(),
            quiesce_at: u64::MAX,
            epilogue_at: u64::MAX,
            deact_at: u64::MAX,
            epilogue_done_at: u64::MAX,
            hn_live: 0,
        }
    }

    /// The ordering point of an atomic (E.b 4.2.5): the golden line takes the new value and the original value is returned. Coded separately from the nodes'
    /// `atomic_exec` (128-bit arithmetic here, `addr::atomic_apply` there). `n` <= 8 bytes at `off` in the line; `operand` as for `atomic_exec`.
    pub fn atomic_order(&mut self, line: usize, opc: u8, off: usize, n: usize, operand: &[u8]) -> Vec<u8> {
        let mut bytes = [0u8; 64];
        for (i, x) in self.golden[line].iter().enumerate() {
            bytes[8 * i..8 * i + 8].copy_from_slice(&x.to_le_bytes());
        }
        let old = bytes[off..off + n].to_vec();
        let val = |b: &[u8]| b.iter().rev().fold(0u128, |a, x| (a << 8) | u128::from(*x));
        let (o, d) = (val(&old), val(&operand[..n]));
        let (bits, mask) = (8 * n as u32, (1u128 << (8 * n as u32)) - 1);
        let sx = |v: u128| -> i128 { ((v << (128 - bits)) as i128) >> (128 - bits) };
        let new = match opc {
            0x38 => d,
            0x39 => {
                if o == d {
                    val(&operand[n..2 * n])
                } else {
                    o
                }
            }
            _ => match opc & 7 {
                0 => (o + d) & mask,
                1 => o & !d & mask,
                2 => o ^ d,
                3 => o | d,
                4 => if sx(o) >= sx(d) { o } else { d },
                5 => if sx(o) <= sx(d) { o } else { d },
                6 => o.max(d),
                _ => o.min(d),
            },
        };
        for (k, b) in bytes[off..off + n].iter_mut().enumerate() {
            *b = (new >> (8 * k)) as u8;
        }
        for (i, x) in self.golden[line].iter_mut().enumerate() {
            *x = u64::from_le_bytes(bytes[8 * i..8 * i + 8].try_into().unwrap());
        }
        old
    }

    /// An RN-F operation completed at edge `cycle`.
    pub fn op(&mut self, cycle: u64) {
        self.stats.ops += 1;
        self.ops_log.push(cycle);
    }

    /// Number of RN-F operations completed at edges up to `upto`, removed from the log.
    pub fn take_ops(&mut self, upto: u64) -> u64 {
        let n = self.ops_log.iter().filter(|c| **c <= upto).count();
        self.ops_log.retain(|c| *c > upto);
        n as u64
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn error(&mut self, cycle: u64, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &format_args!("error"), std::panic::Location::caller()) {
            return;
        }
        if self.errors.len() < 50 {
            self.errors.push(format!("cycle {cycle}: {msg}"));
        }
    }

    /// A cache-state report of node `node`, produced at edge `cycle`.
    pub fn report(&mut self, cycle: u64, node: u16, ev: Ev) {
        self.seq += 1;
        self.reports.push((cycle, node, self.seq, ev));
    }

    /// The reports of edges up to `upto` in a fixed order (cycle, node, sequence), removed from the channel.
    pub fn take_reports(&mut self, upto: u64) -> Vec<Ev> {
        let mut out: Vec<Report> = Vec::new();
        self.reports.retain(|r| {
            if r.0 <= upto {
                out.push(r.clone());
                false
            } else {
                true
            }
        });
        out.sort_by_key(|r| (r.0, r.1, r.2));
        out.into_iter().map(|r| r.3).collect()
    }

    /// Check the lines touched since the last call: every valid copy is the golden line, at most one writer, at most one dirty owner.
    pub fn check_touched(&mut self, cycle: u64) {
        if self.touched.is_empty() {
            return;
        }
        let mut lines = std::mem::take(&mut self.touched);
        lines.sort_unstable();
        lines.dedup();
        for line in lines {
            let (mut uniq, mut valid, mut dirty) = (0, 0, 0);
            for i in 0..self.n_rnf {
                let s = self.st[i][line];
                if s.valid() {
                    valid += 1;
                    if s != St::UCE && self.data[i][line] != self.golden[line] {
                        let (g, d) = (self.golden[line], self.data[i][line]);
                        self.error(cycle, format!("rn {i} holds stale copy of line {line} in {s:?}: {d:x?} vs golden {g:x?}"));
                    }
                }
                uniq += usize::from(s.unique());
                dirty += usize::from(s.dirty());
            }
            if uniq > 1 || (uniq == 1 && valid > 1) {
                let v: Vec<St> = (0..self.n_rnf).map(|i| self.st[i][line]).collect();
                self.error(cycle, format!("single-writer violation on line {line}: {v:?}"));
            }
            if dirty > 1 {
                self.error(cycle, format!("two dirty owners of line {line}"));
            }
        }
    }
}

/// Memory content of line `l` at reset.
pub fn init_line(l: usize) -> Line {
    let mut v = [0u64; WORDS];
    for (w, x) in v.iter_mut().enumerate() {
        *x = 0x1000_0000 + (l * WORDS + w) as u64;
    }
    v
}

pub fn addr_of(line: usize) -> u64 {
    BASE + (line * 64) as u64
}

pub fn line_of(addr: u64) -> usize {
    ((addr - BASE) / 64) as usize
}

fn bit(i: usize) -> u8 {
    1 << i
}

#[allow(clippy::too_many_arguments)]
pub fn data_flits(src: u16, tgt: u16, txn: u16, opcode: u8, resp: u8, dbid: u16, line: &Line, x: &Line, ids: &[u8], be: u64) -> Vec<Flit> {
    ids.iter()
        .map(|&d| {
            let h = usize::from(d >> 1) * 4;
            let mut data = [0u64; 4];
            data.copy_from_slice(&line[h..h + 4]);
            let mut xd = [0u64; 4];
            xd.copy_from_slice(&x[h..h + 4]);
            Flit { ch: Ch::Dat, src, tgt, txn, opcode, resp, dbid, data_id: d, be, data, xd, ..Default::default() }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// RN-F

#[derive(Clone, Debug, PartialEq)]
enum RS {
    Wait,
    Retry(u8),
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
    xdat: Line,
    /// `HomeNID` and `SrcID` of the data received (the target of the `CompAck`).
    home: u16,
    dsrc: u16,
    /// `RespErr` of the data.
    resp_err: u8,
    /// An atomic: the outbound window (payload bytes in address order) and whether it was sent.
    atm: Option<Vec<u8>>,
    atm_sent: bool,
}

/// A DVMOp of an RN-F (E.b chapter 8): the request `addr`, the 8-byte payload sent with the data, the DBID the MN gave.
#[derive(Clone, Debug)]
struct DvmTx {
    txn: u16,
    payload: u64,
}

#[derive(Clone, Debug)]
pub struct RnFCfg {
    /// Link index (0-based); the node id is `1 + idx`.
    pub idx: usize,
    pub n_lines: usize,
    /// The RN-F stores only to lines `0..store_lines`; the other lines are written by the RN-I.
    pub store_lines: usize,
    pub issue_pct: u32,
    pub seed: u64,
    /// `+AMBA_FAULT` code (only the faults of RN-F 0 matter here).
    pub fault: u32,
    /// Percent of the operations that are steps of an exclusive sequence / atomics / DVM operations.
    pub excl_pct: u32,
    pub atomic_pct: u32,
    pub dvm_pct: u32,
}

pub struct RnF {
    cfg: RnFCfg,
    pub id: u16,
    ep: Ep,
    rng: Rng,
    tx: Option<RTx>,
    txn_ctr: u16,
    grants: [u32; 16],
    snp_q: VecDeque<Flit>,
    follow: Option<(usize, Option<(u8, Line)>)>,
    cyc: u64,
    token: u64,
    armed: bool,
    epi: bool,
    /// The local exclusive monitor: the line of the exclusive sequence in progress.
    lmon: Option<usize>,
    /// Address of the next atomic.
    atomic_addr: u64,
    /// DVM operations in flight (TxnIDs from 0x400) and the parts of the SnpDVMOps received per TxnID.
    dvm: Vec<DvmTx>,
    dvm_ctr: u16,
    dvm_parts: BTreeMap<u16, u8>,
    /// The next request carries `Excl`.
    pending_excl: bool,
    /// The next request is this atomic: (Size encoding, outbound window payload).
    pending_atomic: Option<(u8, Vec<u8>)>,
    pub out: LinkOut,
}

impl RnF {
    pub fn new(cfg: RnFCfg) -> RnF {
        let mut ep = Ep::new(&[Ch::Req, Ch::Rsp, Ch::Dat], &[Ch::Rsp, Ch::Dat, Ch::Snp], 2);
        if cfg.idx == 0 && cfg.fault == fault::CREDIT_LEAK {
            ep.fault = Some(EpFault::LoseCredit(Ch::Rsp));
        }
        RnF {
            id: 1 + cfg.idx as u16,
            ep,
            rng: Rng::new(cfg.seed),
            tx: None,
            txn_ctr: 0,
            grants: [0; 16],
            snp_q: VecDeque::new(),
            follow: None,
            cyc: 0,
            token: 0x2000_0000 + ((cfg.idx as u64 + 1) << 36),
            armed: false,
            epi: false,
            lmon: None,
            atomic_addr: 0,
            dvm: Vec::new(),
            dvm_ctr: 0,
            dvm_parts: BTreeMap::new(),
            pending_excl: false,
            pending_atomic: None,
            out: LinkOut::default(),
            cfg,
        }
    }

    fn fault(&mut self, code: u32) -> bool {
        if self.cfg.idx == 0 && self.cfg.fault == code && self.armed {
            self.armed = false;
            true
        } else {
            false
        }
    }

    /// Nothing in flight at this node.
    pub fn idle(&self) -> bool {
        self.dvm.is_empty() && self.tx.is_none() && self.follow.is_none() && self.snp_q.is_empty() && self.ep.quiet()
    }

    fn fresh(&mut self) -> u64 {
        self.token += 1;
        self.token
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

    /// One clock edge. `inp` = the pins of the cycle that ended.
    pub fn clock(&mut self, w: &mut CWorld, reset_n: bool, inp: &LinkIn) {
        if !reset_n {
            *self = RnF::new(self.cfg.clone());
            return;
        }
        self.cyc += 1;
        if self.cyc == FAULT_AT {
            self.armed = true;
            self.ep.armed = true;
        }
        self.ep.clock(inp, w.deact_at <= self.cyc);
        self.step(w);
        self.out = self.ep.out.clone();
    }

    fn mkreq(&self, op: u8, line: usize, txn: u16) -> Flit {
        let need_ack = matches!(op, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE);
        Flit { ch: Ch::Req, src: self.id, tgt: HN, txn, opcode: op, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, snp_attr: true, exp_ack: need_ack, ..Default::default() }
    }

    fn rn_start(&mut self, op: u8, line: usize, store: Option<(u8, Line)>) {
        let txn = self.txn_ctr;
        self.txn_ctr = (txn + 1) & 0x3FF;
        let mut flit = self.mkreq(op, line, txn);
        flit.excl = std::mem::take(&mut self.pending_excl);
        if let Some((size, _)) = &self.pending_atomic {
            // an atomic: the address is the byte the operation starts at (set by `rn_atomic`), Size is the outbound size, no CompAck
            flit.size = *size;
            flit.addr = self.atomic_addr;
            if (if op == 0x39 { flit.size > 1 } else { flit.size > 0 }) && self.fault(fault::ATM_ALIGN) {
                flit.addr += 1;
            }
        }
        if self.fault(fault::RET_ON_REQ) {
            flit.ret_nid = SN;
            flit.ret_txn = 0x2a5;
        }
        self.tx = Some(RTx { op, line, txn, flit: flit.clone(), store, stage: RS::Wait, dbid: None, comp: false, beats: 0, data: [0; WORDS], resp: 0, xdat: [0; WORDS], home: HN, dsrc: HN, resp_err: 0, atm: self.pending_atomic.take().map(|(_, p)| p), atm_sent: false });
        self.ep.send(flit);
    }

    fn apply_store(&mut self, w: &mut CWorld, line: usize, mask: u8, vals: Line) {
        let i = self.cfg.idx;
        let from = w.st[i][line];
        for k in 0..WORDS {
            if mask >> k & 1 != 0 {
                w.data[i][line][k] = vals[k];
                w.xd[i][line][k] = 0;
                w.golden[line][k] = vals[k];
            }
        }
        w.st[i][line] = St::UD;
        if from != St::UD {
            w.report(self.cyc, self.id, Ev::State { node: self.id, addr: addr_of(line), from, to: St::UD, why: Why::Store });
        }
        w.touched.push(line);
        w.stats.stores += 1;
    }

    fn rn_state(&mut self, w: &mut CWorld, line: usize, to: St, why: Why) {
        let i = self.cfg.idx;
        let from = w.st[i][line];
        w.st[i][line] = to;
        if from != to {
            w.report(self.cyc, self.id, Ev::State { node: self.id, addr: addr_of(line), from, to, why });
        }
        w.touched.push(line);
    }

    /// One step of an exclusive sequence (E.b 6.3.3): an Exclusive Load of a line this node does not hold, then the Exclusive Store: a local store when the line
    /// is Unique and the local monitor is set, a `CleanUnique` with `Excl` when it is Shared. Returns whether it issued something.
    fn rn_excl(&mut self, w: &mut CWorld) -> bool {
        let i = self.cfg.idx;
        if let Some(line) = self.lmon {
            let (full, st) = (self.rng.pct(30), w.st[i][line]);
            let mask = if full { 0xFF } else { self.rand_mask() };
            let vals = self.tokens(mask);
            match st {
                St::UC | St::UD => {
                    self.lmon = None;
                    self.apply_store(w, line, mask, vals);
                    w.stats.excl_pass += 1;
                    w.op(self.cyc);
                    return true;
                }
                St::SC | St::SD => {
                    self.pending_excl = true;
                    self.rn_start(CLEAN_UNIQUE, line, Some((mask, vals)));
                    return true;
                }
                _ => {
                    // the copy was lost: the monitor is reset, the Exclusive Store fails without a transaction
                    self.lmon = None;
                    w.stats.excl_fail += 1;
                    return false;
                }
            }
        }
        let lines: Vec<usize> = (0..self.cfg.store_lines.min(self.cfg.n_lines)).filter(|&l| w.st[i][l] == St::I).collect();
        if lines.is_empty() {
            return false;
        }
        let line = lines[self.rng.below(lines.len() as u64) as usize];
        let op = [READ_SHARED, READ_CLEAN, READ_NOT_SHARED_DIRTY][self.rng.below(3) as usize];
        self.pending_excl = true;
        self.rn_start(op, line, None);
        true
    }

    fn rand_bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.rng.next_u64() as u8).collect()
    }

    /// An atomic (E.b 4.2.5) on a line this node does not hold: AtomicStore / Load with a random operator, AtomicSwap, AtomicCompare (compare value equal to the
    /// current value half of the time), 1 .. 8 bytes (Compare: 2 .. 16 outbound) at a random aligned offset.
    fn rn_atomic(&mut self, w: &mut CWorld) -> bool {
        let i = self.cfg.idx;
        let lines: Vec<usize> = (0..self.cfg.store_lines.min(self.cfg.n_lines)).filter(|&l| w.st[i][l] == St::I).collect();
        if lines.is_empty() {
            return false;
        }
        let line = lines[self.rng.below(lines.len() as u64) as usize];
        let n_in = 1usize << self.rng.below(4);
        let (op, n_out) = match self.rng.below(4) {
            0 => (0x28 + self.rng.below(8) as u8, n_in),
            1 => (0x30 + self.rng.below(8) as u8, n_in),
            2 => (0x38, n_in),
            _ => (0x39, 2 * n_in),
        };
        let off = (self.rng.below(64) as usize) & !(n_in - 1);
        let payload: Vec<u8> = if op == 0x39 {
            // the compare value at the addressed byte, the swap value in the other half of the window (E.b 2.10.5)
            let mut g = [0u8; 64];
            for (k, x) in w.golden[line].iter().enumerate() {
                g[8 * k..8 * k + 8].copy_from_slice(&x.to_le_bytes());
            }
            let cmp = if self.rng.pct(50) { g[off..off + n_in].to_vec() } else { self.rand_bytes(n_in) };
            let swp = self.rand_bytes(n_in);
            let pc = off & (n_out - 1);
            let mut p = vec![0u8; n_out];
            p[pc..pc + n_in].copy_from_slice(&cmp);
            p[pc ^ n_in..(pc ^ n_in) + n_in].copy_from_slice(&swp);
            p
        } else {
            self.rand_bytes(n_in)
        };
        self.pending_atomic = Some((n_out.trailing_zeros() as u8, payload));
        self.atomic_addr = addr_of(line) + off as u64;
        self.rn_start(op, line, None);
        true
    }

    /// The operand of the atomic goes to the node that sent the DBIDResp (E.b Table 3-1, WriteData).
    fn rn_atomic_data(&mut self, f: &Flit) {
        let t = self.tx.as_mut().unwrap();
        let payload = t.atm.clone().unwrap();
        let (_, n_out, _, (beat, lane)) = atomic_geom(t.op, t.flit.addr, t.flit.size);
        let mut b = [0u8; 32];
        b[lane..lane + n_out].copy_from_slice(&payload);
        let mut be = ((1u64 << n_out) - 1) << lane;
        t.atm_sent = true;
        t.dbid = Some(f.dbid);
        let (src, txn) = (self.id, f.dbid);
        if lane + n_out < 32 && self.fault(fault::ATM_BE) {
            be |= 1 << (lane + n_out);
        }
        let fl = Flit { ch: Ch::Dat, src, tgt: f.src, txn, opcode: NON_COPY_BACK_WR_DATA, data_id: 2 * beat as u8, be, data: beat_words(&b), ..Default::default() };
        self.ep.send(fl);
    }

    /// A DVM operation (TLB / branch predictor / instruction cache invalidate, or a Synchronization when none is outstanding), E.b 8.1.
    fn rn_dvm(&mut self) -> bool {
        let sync = self.rng.pct(30);
        let early = sync && self.dvm.len() == 1 && self.fault(fault::DVM_SYNC_EARLY);
        if self.dvm.len() >= 2 || (sync && !self.dvm.is_empty() && !early) {
            return false;
        }
        let ty = if sync { 4 } else { self.rng.below(4) };
        // E.b Table 8-8: Req.Addr[42:4] and Data[50:0], Data[63:56] are used (Req.Addr[3] is zero, the rest unused and zero)
        let mut addr = (self.rng.next_u64() & 0x7FF_FFFF_C000) | (ty << 11) | (self.rng.below(0x80) << 4);
        let mut payload = self.rng.next_u64() & 0xFF07_FFFF_FFFF_FFFF;
        if ty != 0 {
            // E.b 8.2.2: Range and Num are inapplicable and zero in every DVM operation but a TLBI (Scale / TG / TTL share their bits with address bits)
            addr &= !(3 << 41);
            payload &= !0xF;
        }
        if self.fault(fault::DVM_REQ) {
            addr |= 8;
        }
        let txn = 0x400 + (self.dvm_ctr & 0xFF);
        self.dvm_ctr = self.dvm_ctr.wrapping_add(1);
        self.dvm.push(DvmTx { txn, payload });
        self.ep.send(Flit { ch: Ch::Req, src: self.id, tgt: HN, txn, opcode: DVM_OP, addr, size: 3, allow_retry: true, snp_attr: true, ..Default::default() });
        true
    }

    fn rn_dvm_rsp(&mut self, w: &mut CWorld, f: Flit) {
        let Some(k) = self.dvm.iter().position(|d| d.txn == f.txn) else { return };
        if f.opcode != COMP {
            let p = self.dvm[k].payload;
            self.ep.send(Flit { ch: Ch::Dat, src: self.id, tgt: f.src, txn: f.dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, data: [p, 0, 0, 0], ..Default::default() });
        }
        if f.opcode != DBID_RESP {
            self.dvm.remove(k);
            w.op(self.cyc);
        }
    }

    /// A SnpDVMOp part: the answer (SnpResp_I) goes out once both parts are in (E.b 8.1.3).
    fn rn_dvm_snoop(&mut self, f: &Flit) {
        let part = ((f.addr >> 3) & 1) as u8;
        let m = *self.dvm_parts.get(&f.txn).unwrap_or(&0);
        if m == 0xFF {
            // answered after the first part (fault): the second part is dropped
            self.dvm_parts.remove(&f.txn);
            return;
        }
        let m = m | (1 << part);
        let early = m != 3 && self.cfg.idx == 0 && self.cfg.fault == fault::DVM_RESP_EARLY && self.armed;
        if m == 3 || early {
            self.dvm_parts.insert(f.txn, if early { 0xFF } else { 3 });
            if !early {
                self.dvm_parts.remove(&f.txn);
            }
            self.ep.send(Flit { ch: Ch::Rsp, src: self.id, tgt: HN, txn: f.txn, opcode: SNP_RESP, ..Default::default() });
        } else {
            self.dvm_parts.insert(f.txn, m);
        }
    }

    fn rn_issue(&mut self, w: &mut CWorld) {
        if self.cfg.dvm_pct > 0 && self.rng.pct(self.cfg.dvm_pct) && self.rn_dvm() {
            return;
        }
        if self.cfg.atomic_pct > 0 && self.rng.pct(self.cfg.atomic_pct) && self.rn_atomic(w) {
            return;
        }
        if self.cfg.excl_pct > 0 && self.rng.pct(self.cfg.excl_pct) && self.rn_excl(w) {
            return;
        }
        let i = self.cfg.idx;
        let line = self.rng.below(self.cfg.n_lines as u64) as usize;
        let st = w.st[i][line];
        let r = self.rng.below(100);
        if r < 38 || (line >= self.cfg.store_lines && r < 74) {
            return self.rn_load(w, line);
        }
        if r < 74 {
            let full = r >= 62;
            let mask = if full { 0xFF } else { self.rand_mask() };
            let vals = self.tokens(mask);
            if st.unique() && st != St::UCE {
                self.apply_store(w, line, mask, vals);
                w.op(self.cyc);
                return;
            }
            let op = match (st, full) {
                (St::SD, _) => CLEAN_UNIQUE,
                (St::SC, _) if self.rng.pct(40) => CLEAN_UNIQUE,
                (_, true) => MAKE_UNIQUE,
                _ => READ_UNIQUE,
            };
            return self.rn_start(op, line, Some((mask, vals)));
        }
        if r < 92 {
            if st == St::I {
                return self.rn_load(w, line);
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
            if self.lmon == Some(line) {
                self.lmon = None;
            }
            if op == EVICT {
                // Evict announces a line that is already gone (E.b Table 4-10: start state I)
                self.rn_state(w, line, St::I, Why::Req { opc: EVICT, resp: 0 });
            }
            return self.rn_start(op, line, None);
        }
        match (r, st) {
            (92..=96, St::I | St::UC | St::SC) => self.rn_start(CLEAN_SHARED, line, None),
            (_, St::I) => self.rn_start(CLEAN_INVALID, line, None),
            _ => self.rn_load(w, line),
        }
    }

    fn rn_load(&mut self, w: &mut CWorld, line: usize) {
        let i = self.cfg.idx;
        if w.st[i][line].valid() && w.st[i][line] != St::UCE {
            let d = w.data[i][line];
            if d != w.golden[line] {
                let g = w.golden[line];
                w.error(self.cyc, format!("rn {i} load hit on line {line} returned {d:x?}, golden {g:x?}"));
            }
            w.stats.loads += 1;
            w.op(self.cyc);
            return;
        }
        let op = [READ_SHARED, READ_CLEAN, READ_NOT_SHARED_DIRTY][self.rng.below(3) as usize];
        self.rn_start(op, line, None);
    }

    fn step(&mut self, w: &mut CWorld) {
        // follow-up request after a lost CleanUnique, the fault run's epilogue read, new work
        if self.tx.is_none() && self.ep.up() {
            if let Some((line, st)) = self.follow.take() {
                self.rn_start(READ_UNIQUE, line, st);
            } else if w.epilogue_at <= self.cyc && self.cfg.idx == 0 && self.cfg.fault == fault::MISSING_COMPACK && !self.epi {
                // after the run: read one line the node does not hold and never acknowledge it
                if let Some(line) = (0..self.cfg.n_lines).find(|&l| w.st[0][l] == St::I) {
                    self.epi = true;
                    self.rn_start(READ_SHARED, line, None);
                }
            } else if w.quiesce_at > self.cyc && !self.epi && self.rng.pct(self.cfg.issue_pct) {
                self.rn_issue(w);
            }
        }
        // retry: resend when a credit is available
        let retry = match &self.tx {
            Some(RTx { stage: RS::Retry(p), .. }) => Some(*p),
            _ => None,
        };
        if let Some(p) = retry
            && self.grants[usize::from(p)] > 0
        {
            self.grants[usize::from(p)] -= 1;
            let txn = self.txn_ctr;
            self.txn_ctr = (txn + 1) & 0x3FF;
            let t = self.tx.as_mut().unwrap();
            t.txn = txn;
            t.flit.txn = txn;
            t.flit.allow_retry = false;
            t.flit.pcrd = p;
            t.stage = RS::Wait;
            let f = t.flit.clone();
            self.ep.send(f);
        }
        // receive
        if let Some(f) = self.ep.pop(Ch::Rsp) {
            self.rn_rsp(w, f);
        }
        if let Some(f) = self.ep.pop(Ch::Dat) {
            self.rn_dat(w, f);
        }
        if let Some(f) = self.ep.pop(Ch::Snp) {
            self.snp_q.push_back(f);
        }
        // a snoop is processed once the node's own request flit has crossed the pins (the request start state is then the reported one)
        if !self.snp_q.is_empty() && self.ep.drained(Ch::Req) {
            let f = self.snp_q.pop_front().unwrap();
            self.rn_snoop(w, f);
        }
        if self.tx.as_ref().is_some_and(|t| t.stage == RS::Done) {
            self.tx = None;
        }
    }

    fn rn_rsp(&mut self, w: &mut CWorld, f: Flit) {
        if f.txn >= 0x400 && matches!(f.opcode, DBID_RESP | COMP | COMP_DBID_RESP) {
            return self.rn_dvm_rsp(w, f);
        }
        match f.opcode {
            PCRD_GRANT => self.grants[usize::from(f.pcrd)] += 1,
            RETRY_ACK => {
                if let Some(t) = self.tx.as_mut() {
                    t.stage = RS::Retry(f.pcrd);
                }
                w.stats.retries += 1;
            }
            COMP | COMP_DBID_RESP | DBID_RESP => {
                let Some(t) = self.tx.as_mut() else { return };
                let op = t.op;
                if f.opcode != COMP {
                    t.dbid = Some(f.dbid);
                }
                if f.opcode != DBID_RESP {
                    t.comp = true;
                    t.resp = f.resp;
                }
                if is_atomic(op) {
                    if f.opcode != COMP {
                        self.rn_atomic_data(&f);
                    }
                    let t = self.tx.as_mut().unwrap();
                    if is_atomic_store(op) && t.comp && t.atm_sent {
                        t.stage = RS::Done;
                        w.stats.atomics += 1;
                        w.op(self.cyc);
                    }
                    return;
                }
                match op {
                    WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL => self.rn_copyback(w),
                    _ => self.rn_dataless_done(w, f),
                }
            }
            _ => {}
        }
    }

    fn rn_dat(&mut self, w: &mut CWorld, f: Flit) {
        if f.opcode != COMP_DATA {
            return;
        }
        let Some(t) = self.tx.as_mut() else { return };
        if is_atomic(t.op) {
            // the original value of an atomic: nothing is cached; the scoreboard compares it at the pins
            t.stage = RS::Done;
            w.stats.atomics += 1;
            w.op(self.cyc);
            return;
        }
        let half = usize::from(f.data_id >> 1) * 4;
        t.data[half..half + 4].copy_from_slice(&f.data);
        t.xdat[half..half + 4].copy_from_slice(&f.xd);
        t.beats |= 1 << (f.data_id >> 1);
        t.resp = f.resp;
        t.dbid = Some(f.dbid);
        t.home = f.home_nid;
        t.dsrc = f.src;
        t.resp_err = f.resp_err;
        if t.beats == 0b11 {
            self.rn_read_done(w);
        }
    }

    fn rn_send_ack(&mut self, dbid: u16, tgt: u16) {
        self.ep.send(Flit { ch: Ch::Rsp, src: self.id, tgt, txn: dbid, opcode: COMP_ACK, ..Default::default() });
    }

    fn rn_read_done(&mut self, w: &mut CWorld) {
        let t = self.tx.clone().unwrap();
        let (op, line, resp) = (t.op, t.line, t.resp & 7);
        let mut e = match resp {
            0b001 => St::SC,
            0b010 => St::UC,
            0b110 => St::UD,
            0b111 => St::SD,
            _ => St::I,
        };
        if op == READ_SHARED && resp == 0b001 && self.fault(fault::ILLEGAL_STATE) {
            e = St::UC;
        }
        w.data[self.cfg.idx][line] = t.data;
        w.xd[self.cfg.idx][line] = t.xdat;
        if t.flit.excl {
            // Exclusive Okay: the sequence goes on with the local monitor set; Normal Okay: it restarts
            self.lmon = (t.resp_err == 1).then_some(line);
        }
        self.rn_state(w, line, e, Why::Req { opc: op, resp });
        if let Some((mask, vals)) = t.store {
            if e.unique() {
                self.apply_store(w, line, mask, vals);
                w.op(self.cyc);
            } else {
                let i = self.cfg.idx;
                w.error(self.cyc, format!("rn {i} {} granted non-unique {e:?} for a store", req_name(op)));
            }
        } else if !self.epi {
            w.op(self.cyc);
        }
        if self.epi {
            // the fault run's epilogue read: the CompAck is never sent
            w.epilogue_done_at = self.cyc;
        } else {
            // the CompAck goes to the HomeNID of the data (E.b Table 3-1), also when the data came straight from a Subordinate or a snooped RN-F
            let tgt = if t.dsrc != t.home && self.fault(fault::ACK_TO_SRC) { t.dsrc } else { t.home };
            self.rn_send_ack(t.dbid.unwrap_or(0), tgt);
        }
        self.tx.as_mut().unwrap().stage = RS::Done;
    }

    fn rn_dataless_done(&mut self, w: &mut CWorld, f: Flit) {
        let t = self.tx.clone().unwrap();
        let (op, line) = (t.op, t.line);
        if matches!(op, WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL) {
            return;
        }
        let cur = w.st[self.cfg.idx][line];
        let resp = f.resp & 7;
        match op {
            CLEAN_UNIQUE if t.flit.excl && f.resp_err & 3 != 1 => {
                // Normal Okay: the Exclusive Store failed and has not propagated; the sequence restarts (E.b 6.3.3)
                self.lmon = None;
                w.stats.excl_fail += 1;
                w.op(self.cyc);
            }
            CLEAN_UNIQUE => {
                let e = if cur == St::I {
                    St::UCE
                } else if cur.dirty() {
                    St::UD
                } else {
                    St::UC
                };
                if cur == St::I {
                    w.data[self.cfg.idx][line] = [0; WORDS];
                    w.xd[self.cfg.idx][line] = [0; WORDS];
                }
                self.rn_state(w, line, e, Why::Req { opc: op, resp });
                let (mask, vals) = t.store.unwrap();
                if t.flit.excl && self.lmon != Some(line) {
                    // the monitor was reset while the transaction was in progress: the line is Unique now but the Exclusive Store fails (E.b 6.3.3)
                    w.stats.excl_fail += 1;
                    w.op(self.cyc);
                    if t.flit.exp_ack {
                        self.rn_send_ack(f.dbid, HN);
                    }
                    self.tx.as_mut().unwrap().stage = RS::Done;
                    return;
                }
                if t.flit.excl {
                    self.lmon = None;
                    w.stats.excl_pass += 1;
                }
                if e == St::UCE && mask != 0xFF {
                    // no valid data to merge with: obtain the line again
                    self.follow = Some((line, t.store));
                    self.rn_send_ack(f.dbid, HN);
                    self.tx.as_mut().unwrap().stage = RS::Done;
                    return;
                }
                if e == St::UCE {
                    w.data[self.cfg.idx][line] = [0; WORDS];
                }
                self.apply_store(w, line, mask, vals);
                w.op(self.cyc);
            }
            MAKE_UNIQUE => {
                let (_, vals) = t.store.unwrap();
                w.data[self.cfg.idx][line] = vals;
                w.xd[self.cfg.idx][line] = [0; WORDS];
                w.golden[line] = vals;
                self.rn_state(w, line, St::UD, Why::Req { opc: op, resp });
                w.stats.stores += 1;
                w.op(self.cyc);
            }
            EVICT => {
                self.rn_state(w, line, St::I, Why::Req { opc: op, resp });
                w.stats.evicts += 1;
                w.op(self.cyc);
            }
            _ => {
                w.op(self.cyc);
            }
        }
        if t.flit.exp_ack {
            self.rn_send_ack(f.dbid, HN);
        }
        self.tx.as_mut().unwrap().stage = RS::Done;
    }

    fn rn_copyback(&mut self, w: &mut CWorld) {
        let t = self.tx.clone().unwrap();
        let (op, line) = (t.op, t.line);
        let i = self.cfg.idx;
        let cur = w.st[i][line];
        let data = w.data[i][line];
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
        let xpay = if resp == 0 { [0; WORDS] } else { w.xd[i][line] };
        for f in data_flits(self.id, HN, dbid, COPY_BACK_WR_DATA, resp, 0, &payload, &xpay, &[0, 2], FULLBE) {
            self.ep.send(f);
        }
        // CopyBackWrData_I: a snoop took the dirty data (or the line is clean now); the requester ends Invalid
        if cur != St::I {
            self.rn_state(w, line, to, Why::Req { opc: op, resp });
        }
        w.stats.evicts += 1;
        w.op(self.cyc);
        self.tx.as_mut().unwrap().stage = RS::Done;
    }

    fn rn_snoop(&mut self, w: &mut CWorld, f: Flit) {
        if f.opcode == SNP_DVM_OP {
            return self.rn_dvm_snoop(&f);
        }
        let i = self.cfg.idx;
        let line = line_of(f.addr);
        let st = w.st[i][line];
        let data = w.data[i][line];
        let xdata = w.xd[i][line];
        let opc = f.opcode;
        // a Forwarding snoop changes the state like its non-forwarding twin (E.b 4.8.3)
        let base = match opc {
            SNP_SHARED_FWD => SNP_SHARED,
            SNP_CLEAN_FWD => SNP_CLEAN,
            SNP_NOT_SHARED_DIRTY_FWD => SNP_NOT_SHARED_DIRTY,
            SNP_ONCE_FWD => SNP_ONCE,
            SNP_UNIQUE_FWD => SNP_UNIQUE,
            o => o,
        };
        let pick = |rng: &mut Rng, v: &[St]| v[rng.below(v.len() as u64) as usize];
        let to = match (base, st) {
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
        if to == St::I && self.lmon == Some(line) {
            self.lmon = None;
        }
        // Resp encoding: bit 2 PassDirty; low bits the final state (UC and UD share 0b010)
        let sbits = match to {
            St::I => 0b000,
            St::SC => 0b001,
            St::UC | St::UCE | St::UD | St::UDP => 0b010,
            St::SD => 0b011,
        };
        let dirty = st.dirty();
        w.stats.snoops += 1;
        w.snoop_snaps.insert((i, f.txn), w.golden[line]);
        // Direct Cache Transfer (E.b 4.8.3, Tables 4-53, 4-54): the data goes to the Requester named by FwdNID / FwdTxnID
        let fwd = matches!(opc, SNP_SHARED_FWD | SNP_UNIQUE_FWD) && matches!(st, St::UC | St::SC | St::UD | St::SD) && self.rng.pct(85);
        if fwd {
            let req_link = usize::from(f.fwd_nid).wrapping_sub(1);
            // (state of the CompData at the Requester, Dirty passed to the Home, Dirty passed to the Requester, data also sent to the Home)
            let (fwd_state, pd_home, pd_req, with_data) = if opc == SNP_UNIQUE_FWD {
                (if dirty { 0b110 } else { 0b010 }, false, dirty, false)
            } else if !dirty || to == St::SD {
                (0b001, false, false, f.ret_to_src)
            } else if self.rng.pct(50) {
                (0b001, true, false, true)
            } else {
                (0b111, false, true, f.ret_to_src)
            };
            let resp = sbits | if pd_home { 0b100 } else { 0 };
            let mut fs = fwd_state;
            if self.fault(fault::DCT_RESP_STATE) {
                fs = 0b010;
            }
            let hn = if self.fault(fault::DCT_DATA_IDS) { HN + 1 } else { HN };
            for mut fl in data_flits(self.id, f.fwd_nid, f.fwd_txn, COMP_DATA, fwd_state, f.txn, &data, &xdata, &[0, 2], 0) {
                fl.home_nid = hn;
                self.ep.send(fl);
            }
            let g = w.golden[line];
            w.snaps.entry((req_link, f.fwd_txn)).or_insert(g);
            if with_data {
                for mut fl in data_flits(self.id, HN, f.txn, SNP_RESP_DATA_FWDED, resp, 0, &data, &xdata, &[0, 2], FULLBE) {
                    fl.fwd_state = fs;
                    self.ep.send(fl);
                }
            } else {
                self.ep.send(Flit { ch: Ch::Rsp, src: self.id, tgt: HN, txn: f.txn, opcode: SNP_RESP_FWDED, resp, fwd_state: fs, ..Default::default() });
            }
            if st != to {
                w.st[i][line] = to;
                // bit 3: data forwarded to the Requester, bit 4: and its Dirty ownership with it
                let rep = resp | 0x8 | if pd_req { 0x10 } else { 0 };
                w.report(self.cyc, self.id, Ev::State { node: self.id, addr: addr_of(line), from: st, to, why: Why::Snoop { opc, dat: with_data, resp: rep, dngsd: f.dngsd } });
                w.touched.push(line);
            }
            return;
        }
        let pd = dirty && !to.dirty() && opc != SNP_MAKE_INVALID;
        let need_data = dirty && opc != SNP_MAKE_INVALID;
        let optional = !dirty && matches!(st, St::UC | St::SC) && !matches!(opc, SNP_MAKE_INVALID | SNP_CLEAN_INVALID | SNP_CLEAN_SHARED) && (self.rng.pct(60) || (st == St::SC && f.ret_to_src));
        let with_data = need_data || optional;
        let resp = sbits | if pd { 0b100 } else { 0 };
        if with_data {
            for fl in data_flits(self.id, HN, f.txn, SNP_RESP_DATA, resp, 0, &data, &xdata, &[0, 2], FULLBE) {
                self.ep.send(fl);
            }
        } else {
            self.ep.send(Flit { ch: Ch::Rsp, src: self.id, tgt: HN, txn: f.txn, opcode: SNP_RESP, resp, ..Default::default() });
        }
        if st != to {
            w.st[i][line] = to;
            w.report(self.cyc, self.id, Ev::State { node: self.id, addr: addr_of(line), from: st, to, why: Why::Snoop { opc, dat: with_data, resp, dngsd: f.dngsd } });
            w.touched.push(line);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// HN-F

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
    wdata_x: Line,
    mem_x: Line,
    /// Byte enables of the write data received so far, one byte per 8-byte word of the line (E.b 2.10.3).
    wbe: [u8; WORDS],
    wbeats: u8,
    combined: bool,
    sent_dbid: bool,
    snp_partial: BTreeMap<(usize, u16), (u8, Line, Line)>,
    /// Unknown plane of the dirty / clean data a snoop returned.
    snp_x: Line,
    /// The `DBID` given to the Requester: the value its `CompAck` carries as `TxnID`.
    ack_id: Option<u16>,
    /// Excl attribute of the request; `RespErr` of its response (1 = Exclusive Okay); an Exclusive CleanUnique that failed.
    excl: bool,
    resp_err: u8,
    xfail: bool,
    /// An atomic: its address and Size, executed at the Subordinate (far) or at the Home (near), the DBID the Subordinate gave the Home.
    addr: u64,
    size: u8,
    far: bool,
    sn_slot: Option<u16>,
    /// The snooped RN-F forwarded the data (DCT): the `FwdState` of its response.
    fwded: Option<u8>,
    /// Direct Write-data Transfer: the `DBID` the Subordinate handed the Requester (its write data is routed by it).
    dwt: bool,
    dwt_dbid: Option<u16>,
    /// The `CompAck` came before the snoop response (they use different channels).
    acked: bool,
}

#[derive(Clone, Debug)]
struct DvmOp {
    link: usize,
    txn: u16,
    addr: u64,
    sync: bool,
    /// Links that still owe a SnpResp.
    pending: u32,
    comp_sent: bool,
    data: bool,
}

#[derive(Clone, Debug)]
pub struct HnFCfg {
    /// Links to Request Nodes: the first `n_rnf` are RN-Fs (snooped), the rest RN-Is.
    pub n_rn: usize,
    pub n_rnf: usize,
    pub n_lines: usize,
    pub retry_pct: u32,
    /// Percent of the eligible reads that use Direct Memory Transfer (the Subordinate sends the data to the Requester).
    pub dmt_pct: u32,
    /// Percent of the eligible reads that use Direct Cache Transfer (a forwarding snoop; the snooped RN-F sends the data).
    pub dct_pct: u32,
    /// Percent of the eligible writes that use Direct Write-data Transfer (the Requester sends the data to the Subordinate).
    pub dwt_pct: u32,
    /// Request Node links whose RN-F understands forwarding snoops (the Rust RN-F models).
    pub fwd_mask: u32,
    pub seed: u64,
    pub fault: u32,
}

pub struct HnF {
    cfg: HnFCfg,
    eps: Vec<Ep>,
    rng: Rng,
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
    /// The PoC exclusive monitor: per line, the Request Nodes (bit = link) whose Exclusive Load reservation is intact.
    xmon: Vec<u8>,
    /// The Miscellaneous Node: DVMOps in flight by DBID (from 0x800), the snoops of their rounds by (link, TxnID) -> DBID.
    dvm: BTreeMap<u16, DvmOp>,
    dvm_ctr: u16,
    dvm_snp: BTreeMap<(usize, u16), u16>,
    /// Second parts of SnpDVMOps waiting to be sent: (cycle, link, flit).
    dvm_late: Vec<(u64, usize, Flit)>,
    wb_pending: Vec<u32>,
    bg: BTreeMap<u16, (Line, Line)>,
    cyc: u64,
    armed: bool,
    /// What the Home drives on each link (RN links, then the SN link).
    pub out: Vec<LinkOut>,
}

impl HnF {
    pub fn new(cfg: HnFCfg) -> HnF {
        let total = cfg.n_lines + 2;
        let mut eps: Vec<Ep> = (0..cfg.n_rn).map(|_| Ep::new(&[Ch::Rsp, Ch::Dat, Ch::Snp], &[Ch::Req, Ch::Rsp, Ch::Dat], 4)).collect();
        eps.push(Ep::new(&[Ch::Req, Ch::Dat], &[Ch::Rsp, Ch::Dat], 4));
        if cfg.fault == fault::NO_FLITPEND && cfg.n_rn > 0 {
            eps[0].fault = Some(EpFault::NoPend(Ch::Dat));
        }
        let n = eps.len();
        HnF {
            eps,
            rng: Rng::new(cfg.seed),
            dir: vec![0; total],
            lock: vec![None; total],
            queue: vec![VecDeque::new(); total],
            htx: vec![None; TRACKERS],
            reserved: 0,
            waiters: VecDeque::new(),
            snp_map: BTreeMap::new(),
            snp_ctr: vec![0; cfg.n_rn],
            sn_map: BTreeMap::new(),
            // Home TxnIDs towards the Subordinate start above the tracker indexes, which are the DBIDs of the Home-mediated flows
            sn_ctr: TRACKERS as u16,
            xmon: vec![0; total],
            dvm: BTreeMap::new(),
            dvm_ctr: 0,
            dvm_snp: BTreeMap::new(),
            dvm_late: Vec::new(),
            wb_pending: vec![0; total],
            bg: BTreeMap::new(),
            cyc: 0,
            armed: false,
            out: vec![LinkOut::default(); n],
            cfg,
        }
    }

    fn fault(&mut self, code: u32) -> bool {
        if self.cfg.fault == code && self.armed {
            self.armed = false;
            true
        } else {
            false
        }
    }

    /// Nothing in flight at the Home (the trackers, the queues, the links).
    pub fn idle(&self) -> bool {
        self.dvm.is_empty() && self.dvm_late.is_empty() && self.htx.iter().all(Option::is_none) && self.waiters.is_empty() && self.reserved == 0 && self.eps.iter().all(Ep::quiet) && self.bg.is_empty()
    }

    fn rid(&self, l: usize) -> u16 {
        1 + l as u16
    }

    /// `ins[l]`: the pins of link `l` as the Home end sees them.
    pub fn clock(&mut self, w: &mut CWorld, reset_n: bool, ins: &[LinkIn]) {
        if !reset_n {
            *self = HnF::new(self.cfg.clone());
            return;
        }
        self.cyc += 1;
        w.hn_live = self.htx.iter().flatten().count();
        if self.cyc == FAULT_AT {
            self.armed = true;
            for e in &mut self.eps {
                e.armed = true;
            }
        }
        for (l, e) in self.eps.iter_mut().enumerate() {
            e.clock(&ins[l], w.deact_at <= self.cyc);
        }
        self.step(w);
        for (l, e) in self.eps.iter().enumerate() {
            self.out[l] = e.out.clone();
        }
    }

    fn send_rn(&mut self, l: usize, f: Flit) {
        self.eps[l].send(f);
    }

    fn send_sn(&mut self, f: Flit) {
        let n = self.cfg.n_rn;
        self.eps[n].send(f);
    }

    fn step(&mut self, w: &mut CWorld) {
        let now = self.cyc;
        let due: Vec<(u64, usize, Flit)> = self.dvm_late.iter().filter(|d| d.0 <= now).cloned().collect();
        self.dvm_late.retain(|d| d.0 > now);
        for (_, r, f) in due {
            self.send_rn(r, f);
        }
        // PCrdGrant for waiting requesters when a slot is free
        while !self.waiters.is_empty() && self.hn_used() + (self.reserved as usize) < TRACKERS {
            let (l, p) = self.waiters.pop_front().unwrap();
            self.reserved += 1;
            let id = self.rid(l);
            self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: id, opcode: PCRD_GRANT, pcrd: p, ..Default::default() });
        }
        // start queued jobs
        for line in 0..self.queue.len() {
            if self.lock[line].is_none()
                && let Some(&id) = self.queue[line].front()
            {
                self.queue[line].pop_front();
                self.lock[line] = Some(id);
                self.hn_begin(w, id);
            }
        }
        // jobs waiting for pending copy-backs
        for id in 0..TRACKERS {
            if self.htx[id].as_ref().is_some_and(|t| t.phase == Ph::WaitWb) && self.wb_pending[self.htx[id].as_ref().unwrap().line] == 0 {
                self.hn_after_snoops(w, id);
            }
        }
        // receive: requests, responses, data from every RN, and from the SN
        for l in 0..self.cfg.n_rn {
            if let Some(f) = self.eps[l].pop(Ch::Req) {
                self.hn_req(w, l, f);
            }
            if let Some(f) = self.eps[l].pop(Ch::Rsp) {
                self.hn_rsp(w, l, f);
            }
            if let Some(f) = self.eps[l].pop(Ch::Dat) {
                self.hn_dat(w, l, f);
            }
        }
        let sl = self.cfg.n_rn;
        if let Some(f) = self.eps[sl].pop(Ch::Rsp) {
            self.hn_sn_rsp(w, f);
        }
        if let Some(f) = self.eps[sl].pop(Ch::Dat) {
            self.hn_sn_dat(w, f);
        }
    }

    fn hn_used(&self) -> usize {
        self.htx.iter().filter(|t| t.is_some()).count()
    }

    fn alloc(&self) -> Option<usize> {
        self.htx.iter().position(Option::is_none)
    }

    fn hn_req(&mut self, w: &mut CWorld, l: usize, f: Flit) {
        if f.opcode == PCRD_RETURN {
            self.reserved = self.reserved.saturating_sub(1);
            return;
        }
        // PrefetchTgt goes to a Subordinate and has no response, no Retry and no tracker (E.b 2.3.6, 2.11); one that reaches the Home is discarded (E.b 9.4.5)
        if f.opcode == PREFETCH_TGT && !self.fault(fault::PREFETCH_LEAK) {
            return;
        }
        if f.opcode == DVM_OP {
            return self.hn_dvm_req(l, f);
        }
        let rid = self.rid(l);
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
            w.error(self.cyc, "home tracker overflow".to_string());
            return;
        };
        let line = line_of(f.addr);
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
            wdata_x: [0; WORDS],
            mem_x: [0; WORDS],
            wbe: [0; WORDS],
            wbeats: 0,
            combined: false,
            sent_dbid: false,
            snp_partial: BTreeMap::new(),
            snp_x: [0; WORDS],
            ack_id: None,
            excl: f.excl,
            resp_err: 0,
            xfail: false,
            addr: f.addr,
            size: f.size,
            far: false,
            sn_slot: None,
            fwded: None,
            dwt: false,
            dwt_dbid: None,
            acked: false,
        };
        self.htx[id] = Some(t);
        match f.opcode {
            WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL => {
                // copy-backs need no snoops and bypass the line lock
                self.xmon[line] &= !bit(l);
                self.wb_pending[line] += 1;
                let t = self.htx[id].as_mut().unwrap();
                t.phase = Ph::CbData;
                self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: f.txn, opcode: COMP_DBID_RESP, dbid: id as u16, ..Default::default() });
            }
            EVICT => {
                self.xmon[line] &= !bit(l);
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
            // E.b Table 4-24: an atomic snoops every copy with SnpUnique
            0x28..=0x39 => (SNP_UNIQUE, false),
            _ => return None,
        })
    }

    fn hn_begin(&mut self, w: &mut CWorld, id: usize) {
        let (line, op, link, rtxn, exp_ack) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.op, t.link, t.txn, t.exp_ack)
        };
        let mut targets: Vec<usize> = Vec::new();
        // the PoC exclusive monitor (E.b 6.2): an Exclusive Load sets the reservation of its Requester, an Exclusive CleanUnique passes while it is intact,
        // any other store or ownership request resets every reservation of the line
        let excl = self.htx[id].as_ref().unwrap().excl;
        match op {
            READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED if excl => {
                if self.cfg.fault != fault::EXCL_NO_SET {
                    self.xmon[line] |= bit(link);
                }
                self.htx[id].as_mut().unwrap().resp_err = 1;
            }
            CLEAN_UNIQUE if excl => {
                let pass = self.xmon[line] & bit(link) != 0;
                let t = self.htx[id].as_mut().unwrap();
                t.resp_err = u8::from(pass);
                t.xfail = !pass;
                if pass {
                    self.xmon[line] = 0;
                }
            }
            READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE | WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL | CLEAN_INVALID | MAKE_INVALID | 0x28..=0x39 => self.xmon[line] = 0,
            _ => {}
        }
        if is_atomic(op) {
            // executed at the Home (near) or forwarded to the Subordinate (far)
            let far = self.rng.pct(50);
            self.htx[id].as_mut().unwrap().far = far;
        }
        let snoop = if self.htx[id].as_ref().unwrap().xfail { None } else { self.snoop_for(op) };
        if snoop.is_some() {
            targets = (0..self.cfg.n_rnf).filter(|&r| r != link && self.dir[line] & bit(r) != 0).collect();
            for k in (1..targets.len()).rev() {
                let j = self.rng.below(k as u64 + 1) as usize;
                targets.swap(k, j);
            }
            if op == READ_UNIQUE && !targets.is_empty() && self.fault(fault::MISSING_SNOOP) {
                targets.remove(0);
            }
        }
        let (mut so, dngsd) = snoop.unwrap_or((0, false));
        let mut rts = self.rng.pct(20);
        // Direct Cache Transfer: one holder and a read that ends Shared or Unique at an RN-F; a Forwarding snoop goes to that RN-F only
        let dct = snoop.is_some()
            && targets.len() == 1
            && matches!(op, READ_SHARED | READ_UNIQUE)
            && exp_ack
            && !excl
            && link < self.cfg.n_rnf
            && self.cfg.fwd_mask >> targets[0] & 1 != 0
            && self.cfg.dct_pct > 0
            && self.rng.pct(self.cfg.dct_pct);
        if dct {
            so = if op == READ_SHARED { SNP_SHARED_FWD } else { SNP_UNIQUE_FWD };
            if op == READ_UNIQUE {
                rts = false;
            }
        }
        // scoreboard snapshot of the line as the request starts (replaced by the owner's line when a snoop answers)
        let snap = w.golden[line];
        for &r in &targets {
            let txn = self.snp_ctr[r];
            self.snp_ctr[r] = (txn + 1) & 0xFFF;
            let rid = self.rid(r);
            self.snp_map.insert((r, txn), id);
            let mut fwd_txn = rtxn;
            if dct && self.fault(fault::DCT_FWD_IDS) {
                fwd_txn ^= 0x155;
            }
            let (fwd_nid, fwd_txn) = if dct { (self.rid(link), fwd_txn) } else { (0, 0) };
            self.send_rn(r, Flit { ch: Ch::Snp, src: HN, tgt: rid, txn, opcode: so, addr: addr_of(line), ret_to_src: rts, dngsd, fwd_nid, fwd_txn, ..Default::default() });
            if dct {
                // the Requester's CompAck carries the snoop's TxnID as DBID (E.b 2.6.1)
                self.htx[id].as_mut().unwrap().ack_id = Some(txn);
            }
        }
        let t = self.htx[id].as_mut().unwrap();
        t.snap = snap;
        t.snp_out = targets.len() as u32;
        t.targets = targets;
        t.phase = Ph::Snoop;
        if t.snp_out == 0 {
            self.hn_snoops_done(w, id);
        }
    }

    fn hn_snoop_resp(&mut self, w: &mut CWorld, l: usize, f: Flit) {
        // `f` is a complete snoop response (RSP) or the last data beat (DAT)
        let Some(id) = self.snp_map.remove(&(l, f.txn)) else {
            w.error(self.cyc, "snoop response for an unknown snoop".to_string());
            return;
        };
        let state = f.resp & 3;
        let retained = state != 0;
        let snap = w.snoop_snaps.remove(&(l, f.txn));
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
            self.hn_snoops_done(w, id);
        }
    }

    fn hn_snoops_done(&mut self, w: &mut CWorld, id: usize) {
        let t = self.htx[id].as_mut().unwrap();
        t.phase = Ph::WaitWb;
        if self.wb_pending[t.line] == 0 {
            self.hn_after_snoops(w, id);
        }
    }

    /// Snoops done and no copy-back in flight: obtain the data, write back dirty data, answer.
    fn hn_after_snoops(&mut self, w: &mut CWorld, id: usize) {
        let (line, op) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.op)
        };
        if let Some(fs) = self.htx[id].as_ref().unwrap().fwded {
            return self.hn_dct_done(w, id, fs);
        }
        // stale-data fault: the dirty snoop data is dropped
        if matches!(op, READ_UNIQUE | READ_SHARED) && self.htx[id].as_ref().unwrap().pd.is_some() && self.fault(fault::STALE_DATA) {
            let t = self.htx[id].as_mut().unwrap();
            t.pd = None;
            t.any = None;
        }
        let t = self.htx[id].as_mut().unwrap();
        let have = t.pd.or(t.any);
        let needs_sn_read = match op {
            READ_NO_SNP => true,
            READ_ONCE | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL => have.is_none(),
            0x28..=0x39 => !t.far && have.is_none(),
            _ => false,
        };
        if needs_sn_read {
            t.phase = Ph::SnRd;
            // Direct Memory Transfer: the Subordinate answers a read that completes with a CompAck and ends Unique Clean at the Requester
            // (the data of a DMT is always UC, E.b 4.7.1), so no other copy may remain
            let (link, exp_ack) = (t.link, t.exp_ack);
            let others = self.dir[line] & !bit(link) != 0;
            let excl = self.htx[id].as_ref().unwrap().excl;
            let forced = excl && self.fault(fault::EXCL_DMT);
            let eligible = (exp_ack && (!excl || forced)) && match op {
                READ_UNIQUE => true,
                READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED => !others,
                _ => false,
            };
            if eligible && (forced || (self.cfg.dmt_pct > 0 && self.rng.pct(self.cfg.dmt_pct))) {
                self.hn_dmt_read(w, id);
            } else {
                self.sn_read(id, line);
            }
            return;
        }
        t.mem = have;
        t.mem_x = t.snp_x;
        self.hn_data_ready(w, id);
    }

    /// The next TxnID of a Home request to the Subordinate (above the tracker indexes, so a DBID names one thing).
    fn next_sn_txn(&mut self) -> u16 {
        let txn = self.sn_ctr;
        self.sn_ctr = if txn >= 0x3FF { TRACKERS as u16 } else { txn + 1 };
        txn
    }

    fn sn_txn(&mut self, id: usize) -> u16 {
        let txn = self.next_sn_txn();
        self.sn_map.insert(txn, id);
        txn
    }

    /// The snooped RN-F forwarded the data to the Requester (DCT): track the Requester's copy and wait for its `CompAck`.
    fn hn_dct_done(&mut self, w: &mut CWorld, id: usize, fs: u8) {
        let (line, link) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.link)
        };
        if fs & 3 != 0 && link < self.cfg.n_rnf {
            self.dir[line] |= bit(link);
        }
        w.stats.dct += 1;
        if self.htx[id].as_ref().unwrap().acked {
            self.hn_done(id);
        } else {
            self.htx[id].as_mut().unwrap().phase = Ph::WaitAck;
        }
    }

    fn sn_read(&mut self, id: usize, line: usize) {
        let txn = self.sn_txn(id);
        self.send_sn(Flit { ch: Ch::Req, src: HN, tgt: SN, txn, opcode: READ_NO_SNP, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, ret_nid: HN, ret_txn: txn, ..Default::default() });
    }

    /// Direct Memory Transfer: `ReadNoSnp` with the Requester's NodeID / TxnID as `ReturnNID` / `ReturnTxnID` (E.b 2.5.3, 2.5.4). The Subordinate
    /// answers the Requester; the Home waits for its `CompAck` (E.b Table 2-6, Figure 5-1).
    fn hn_dmt_read(&mut self, w: &mut CWorld, id: usize) {
        let (line, link, txn) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.link, t.txn)
        };
        let s = self.next_sn_txn();
        if link < self.cfg.n_rnf {
            self.dir[line] |= bit(link);
        }
        let rid = self.rid(link);
        let t = self.htx[id].as_mut().unwrap();
        t.phase = Ph::WaitAck;
        t.ack_id = Some(s);
        self.send_sn(Flit { ch: Ch::Req, src: HN, tgt: SN, txn: s, opcode: READ_NO_SNP, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, ret_nid: rid, ret_txn: txn, ..Default::default() });
        w.stats.dmt += 1;
    }

    /// Direct Write-data Transfer: `WriteNoSnpFull` with `DoDWT` = 1 and the Requester's NodeID / TxnID as `ReturnNID` / `ReturnTxnID`: the Subordinate hands
    /// the Requester a `DBIDResp`, the Requester sends the data to the Subordinate, which orders it and answers the Home with `Comp` (E.b 2.3.2).
    fn hn_dwt_write(&mut self, w: &mut CWorld, id: usize) {
        let (line, link, txn) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.line, t.link, t.txn)
        };
        let s = self.sn_txn(id);
        let rid = self.rid(link);
        let t = self.htx[id].as_mut().unwrap();
        t.sent_dbid = true;
        t.dwt = true;
        t.phase = Ph::SnWr;
        self.send_sn(Flit { ch: Ch::Req, src: HN, tgt: SN, txn: s, opcode: WRITE_NO_SNP_FULL, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ret_nid: rid, ret_txn: txn, ..Default::default() });
        w.stats.dwt += 1;
    }

    fn sn_write(&mut self, id: usize, line: usize, data: Line, x: Line) {
        let txn = self.sn_txn(id);
        self.send_sn(Flit { ch: Ch::Req, src: HN, tgt: SN, txn, opcode: WRITE_NO_SNP_FULL, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, ..Default::default() });
        // the data follows the SN's CompDBIDResp; remember it
        let t = self.htx[id].as_mut().unwrap();
        t.wdata = data;
        t.wdata_x = x;
    }

    /// Have the line data (from the snoops or the SN): finish the request.
    fn hn_data_ready(&mut self, w: &mut CWorld, id: usize) {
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
                    let x = self.htx[id].as_ref().unwrap().snp_x;
                    self.sn_write(id, line, d, x);
                    return;
                }
                self.hn_reply(w, id, pass);
            }
            CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_SHARED_PERSIST | CLEAN_INVALID => {
                if let Some(d) = pd {
                    let t = self.htx[id].as_mut().unwrap();
                    t.pending_pd_write = true;
                    t.phase = Ph::SnWr;
                    let x = self.htx[id].as_ref().unwrap().snp_x;
                    self.sn_write(id, line, d, x);
                    return;
                }
                self.hn_reply(w, id, false);
            }
            MAKE_UNIQUE | MAKE_INVALID => self.hn_reply(w, id, false),
            WRITE_UNIQUE_FULL | WRITE_UNIQUE_PTL | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL => {
                let t = self.htx[id].as_ref().unwrap();
                let dwt = matches!(op, WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL) && !t.exp_ack && !t.sent_dbid && self.cfg.dwt_pct > 0 && self.rng.pct(self.cfg.dwt_pct);
                if dwt {
                    return self.hn_dwt_write(w, id);
                }
                let comb = self.rng.pct(50);
                let t = self.htx[id].as_mut().unwrap();
                if !t.sent_dbid {
                    t.sent_dbid = true;
                    t.combined = comb;
                    let (txn, comb) = (t.txn, t.combined);
                    let opc = if comb { COMP_DBID_RESP } else { DBID_RESP };
                    t.phase = Ph::WaitData;
                    let rid = self.rid(link);
                    self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: opc, dbid: id as u16, ..Default::default() });
                }
            }
            0x28..=0x39 => {
                if self.htx[id].as_ref().unwrap().sent_dbid {
                    return;
                }
                if self.htx[id].as_ref().unwrap().far {
                    return self.hn_atomic_far(w, id);
                }
                // near: the Home executes it; the Requester gets a DBIDResp (AtomicStore: or CompDBIDResp) for its operand
                let comb = is_atomic_store(op) && self.rng.pct(50);
                let t = self.htx[id].as_mut().unwrap();
                t.sent_dbid = true;
                t.combined = comb;
                t.phase = Ph::WaitData;
                let (txn, opc) = (t.txn, if comb { COMP_DBID_RESP } else { DBID_RESP });
                let rid = self.rid(link);
                self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: opc, dbid: id as u16, ..Default::default() });
            }
            _ => {}
        }
    }

    /// A far atomic: the request goes on to the Subordinate (the Home is its Requester: `ReturnNID` / `ReturnTxnID` are the Home's, E.b 2.5.3, 2.5.4).
    fn hn_atomic_far(&mut self, _w: &mut CWorld, id: usize) {
        let (op, addr, size) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.addr, t.size)
        };
        let s = self.sn_txn(id);
        let t = self.htx[id].as_mut().unwrap();
        t.sent_dbid = true;
        t.phase = Ph::SnWr;
        self.send_sn(Flit { ch: Ch::Req, src: HN, tgt: SN, txn: s, opcode: op, addr, size, allow_retry: true, mem_attr: 0b0101, ret_nid: HN, ret_txn: s, ..Default::default() });
    }

    /// The operand of an atomic arrived at the Home: forward it (far) or execute the atomic on the Home's copy of the line (near), order it in the golden
    /// model, answer the Requester and write the line to the Subordinate.
    fn hn_atomic_data(&mut self, w: &mut CWorld, id: usize, f: Flit) {
        let (op, line, link, txn, far, addr, size, slot, combined) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.line, t.link, t.txn, t.far, t.addr, t.size, t.sn_slot, t.combined)
        };
        if far {
            if let Some(slot) = slot {
                let mut g = f;
                g.src = HN;
                g.tgt = SN;
                g.txn = slot;
                self.send_sn(g);
            }
            return;
        }
        let (n_in, n_out, (bi, li), (_, lo)) = atomic_geom(op, addr, size);
        let bytes = beat_bytes(&f.data);
        let payload = &bytes[lo..lo + n_out];
        let operand: Vec<u8> = if op == 0x39 {
            let pc = (addr as usize & (n_out - 1)) & !(n_in - 1);
            [&payload[pc..pc + n_in], &payload[pc ^ n_in..(pc ^ n_in) + n_in]].concat()
        } else {
            payload.to_vec()
        };
        let off = addr as usize & 63 & !(n_in - 1);
        let (base, mem_x) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.mem.unwrap_or([0; WORDS]), t.mem_x)
        };
        let mut lb = line_to_bytes(&base);
        let old = lb[off..off + n_in].to_vec();
        let expected = w.atomic_order(line, op, off, n_in, &operand);
        if old != expected {
            w.error(self.cyc, format!("atomic {} line {line}: the Home's copy {old:x?} differs from the golden value {expected:x?}", req_name(op)));
        }
        let new = if self.fault(fault::ATM_WRONG) { old.clone() } else { atomic_exec(op, &old, &operand) };
        lb[off..off + n_in].copy_from_slice(&new);
        let merged = bytes_to_line(&lb);
        let rid = self.rid(link);
        if is_atomic_store(op) {
            if !combined {
                self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: COMP, dbid: id as u16, ..Default::default() });
            }
        } else {
            let mut ret = expected.clone();
            if self.fault(fault::ATM_BAD_RETURN) {
                ret[0] ^= 1;
            }
            let mut b = [0u8; 32];
            b[li..li + n_in].copy_from_slice(&ret);
            let resp = if self.fault(fault::ATM_RESP) { 0b010 } else { 0 };
            self.send_rn(link, Flit { ch: Ch::Dat, src: HN, tgt: rid, txn, opcode: COMP_DATA, resp, dbid: id as u16, home_nid: HN, data_id: 2 * bi as u8, be: ((1u64 << n_in) - 1) << li, data: beat_words(&b), ..Default::default() });
            w.atomic_exp.insert((link, txn), expected);
        }
        let tm = self.htx[id].as_mut().unwrap();
        tm.phase = Ph::SnWr;
        tm.pending_pd_write = false;
        self.sn_write(id, line, merged, mem_x);
    }

    /// The Subordinate's answer to a far atomic: its original value goes to the Requester as a CompData of the Home's own.
    fn hn_atomic_return(&mut self, w: &mut CWorld, id: usize, f: Flit) {
        let (link, txn) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.link, t.txn)
        };
        let rid = self.rid(link);
        if let Some(exp) = w.atomic_sn.remove(&(HN, f.dbid)) {
            w.atomic_exp.insert((link, txn), exp);
        }
        let mut g = f.clone();
        g.src = HN;
        g.tgt = rid;
        g.txn = txn;
        g.dbid = id as u16;
        g.home_nid = HN;
        if self.fault(fault::ATM_RESP) {
            g.resp = 0b010;
        }
        self.send_rn(link, g);
        self.sn_map.remove(&f.txn);
        self.hn_done(id);
    }

    /// Send the response of a read / dataless request. `pass` = the requester receives the dirty line.
    fn hn_reply(&mut self, w: &mut CWorld, id: usize, pass: bool) {
        let (op, line, link, txn, snap, exp_ack) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.line, t.link, t.txn, t.snap, t.exp_ack)
        };
        let rid = self.rid(link);
        let others = self.dir[line] & !bit(link) != 0;
        let (data, xdata) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.mem.unwrap_or([0; WORDS]), t.mem_x)
        };
        let xfail = self.htx[id].as_ref().unwrap().xfail;
        let mut resp_err = self.htx[id].as_ref().unwrap().resp_err;
        if resp_err == 0 && !self.htx[id].as_ref().unwrap().excl && matches!(op, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED) && self.fault(fault::EXCL_OKAY) {
            resp_err = 1;
        }
        let resp: u8 = match op {
            CLEAN_UNIQUE if xfail => 0b000,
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
        if matches!(op, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE) && link < self.cfg.n_rnf && !xfail {
            self.dir[line] |= bit(link);
        }
        let dbid = id as u16;
        if matches!(op, READ_ONCE | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | READ_NO_SNP) {
            w.snaps.insert((link, txn), snap);
            for mut f in data_flits(HN, rid, txn, COMP_DATA, resp, dbid, &data, &xdata, &[0, 2], 0) {
                f.home_nid = HN;
                f.resp_err = resp_err;
                self.send_rn(link, f);
            }
        } else {
            self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: COMP, resp, dbid, resp_err, ..Default::default() });
        }
        if exp_ack {
            let t = self.htx[id].as_mut().unwrap();
            t.phase = Ph::WaitAck;
            t.ack_id = Some(dbid);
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

    fn hn_rsp(&mut self, w: &mut CWorld, l: usize, f: Flit) {
        match f.opcode {
            SNP_RESP if self.dvm_snp.contains_key(&(l, f.txn)) => self.hn_dvm_resp(w, l, f.txn),
            SNP_RESP => self.hn_snoop_resp(w, l, f),
            SNP_RESP_FWDED => {
                if let Some(&id) = self.snp_map.get(&(l, f.txn)) {
                    self.htx[id].as_mut().unwrap().fwded = Some(f.fwd_state & 7);
                }
                self.hn_snoop_resp(w, l, f);
            }
            COMP_ACK => {
                // the CompAck's TxnID is the DBID the Requester was given (a tracker index, or the TxnID of the Home's request to the Subordinate)
                let found = self.htx.iter().position(|t| t.as_ref().is_some_and(|t| t.link == l && t.ack_id == Some(f.txn)));
                if let Some(id) = found {
                    let t = self.htx[id].as_mut().unwrap();
                    if t.phase == Ph::WaitAck {
                        self.hn_done(id);
                    } else {
                        // a Direct Cache Transfer: the CompAck may overtake the snoop response
                        t.acked = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// A DVMOp reaches the Miscellaneous Node (the Home): written like a Non-copy-back write, it gets a DBIDResp of its own range, then its payload.
    fn hn_dvm_req(&mut self, l: usize, f: Flit) {
        self.dvm_ctr = (self.dvm_ctr + 1) & 0x7FF;
        let dbid = 0x800 + self.dvm_ctr;
        let sync = (f.addr >> 11) & 7 == 4;
        self.dvm.insert(dbid, DvmOp { link: l, txn: f.txn, addr: f.addr, sync, pending: 0, comp_sent: false, data: false });
        let rid = self.rid(l);
        self.send_rn(l, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: f.txn, opcode: DBID_RESP, dbid, ..Default::default() });
    }

    /// The payload of a DVMOp is in: broadcast it as two SnpDVMOp parts (same TxnID) to every other RN-F; the Comp follows the last SnpResp.
    fn hn_dvm_data(&mut self, w: &mut CWorld, f: Flit) {
        let dbid = f.txn;
        let Some(op) = self.dvm.get_mut(&dbid) else { return };
        op.data = true;
        let (link, addr, sync) = (op.link, op.addr, op.sync);
        let payload = f.data[0];
        let targets: Vec<usize> = (0..self.cfg.n_rnf).filter(|&r| r != link && self.cfg.fwd_mask >> r & 1 != 0).collect();
        for &r in &targets {
            let txn = self.snp_ctr[r];
            self.snp_ctr[r] = (txn + 1) & 0xFFF;
            let rid = self.rid(r);
            // E.b Table 8-8: the two parts carry the DVMOp's request address and data, the Range / Num in FwdNID (Table 8-9) and VMID[15:8] in VMIDExt
            let mut parts = snp_dvm_parts(addr, payload, crate::chi_pin::ADDR_BITS);
            if self.fault(fault::DVM_OLD_PACK) {
                // the pre-fix packing: part 1 = the request's address with the low four bits cleared, part 2 = the payload's bits 47:4 with Addr[0] set
                parts = [(addr & !0xF, 0, 0), ((payload & 0xFFFF_FFFF_FFF0) | 8, 0, 0)];
            }
            if self.fault(fault::DVM_PAYLOAD) {
                parts[1].0 ^= 1 << 20;
            }
            if self.rng.pct(50) {
                parts.swap(0, 1);
            }
            // the second part follows after a few cycles (the two parts of a SnpDVMOp are independent flits, E.b 8.1.3)
            let late = self.cyc + 1 + self.rng.below(10);
            let part = |(a, n, v): (u64, u16, u8)| Flit { ch: Ch::Snp, src: HN, tgt: rid, txn, opcode: SNP_DVM_OP, addr: a, fwd_nid: n, fwd_txn: v.into(), ..Default::default() };
            self.send_rn(r, part(parts[0]));
            self.dvm_late.push((late, r, part(parts[1])));
            self.dvm_snp.insert((r, txn), dbid);
            self.dvm.get_mut(&dbid).unwrap().pending |= 1 << r;
        }
        if sync && !targets.is_empty() && self.fault(fault::DVM_COMP_EARLY) {
            self.hn_dvm_comp(w, dbid, true);
        } else if targets.is_empty() {
            self.hn_dvm_comp(w, dbid, false);
        }
    }

    fn hn_dvm_resp(&mut self, w: &mut CWorld, l: usize, txn: u16) {
        let Some(dbid) = self.dvm_snp.remove(&(l, txn)) else { return };
        let Some(op) = self.dvm.get_mut(&dbid) else { return };
        op.pending &= !(1 << l);
        if op.pending == 0 {
            self.hn_dvm_comp(w, dbid, false);
        }
    }

    /// Comp to the Requester (`early`: before the snoop responses, the injected fault); the operation ends with its last SnpResp.
    fn hn_dvm_comp(&mut self, w: &mut CWorld, dbid: u16, early: bool) {
        let Some(op) = self.dvm.get_mut(&dbid) else { return };
        let (link, txn, sent) = (op.link, op.txn, op.comp_sent);
        if !sent {
            op.comp_sent = true;
            let rid = self.rid(link);
            self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: COMP, dbid, ..Default::default() });
            w.stats.dvm += 1;
        }
        if !early {
            self.dvm.remove(&dbid);
        }
    }

    fn hn_dat(&mut self, w: &mut CWorld, l: usize, f: Flit) {
        if f.opcode == NON_COPY_BACK_WR_DATA && f.txn >= 0x800 {
            return self.hn_dvm_data(w, f);
        }
        // Direct Write-data Transfer: the Requester's data for the Subordinate (TgtID = the DBIDResp's SrcID) is only routed by the Home
        if f.opcode == NON_COPY_BACK_WR_DATA && (f.tgt == SN || self.htx.iter().flatten().any(|t| t.dwt && t.link == l && t.dwt_dbid == Some(f.txn))) {
            self.send_sn(f);
            return;
        }
        // Direct Cache Transfer: the snooped RN-F's CompData for the Requester is routed to the Request Node it names (the scoreboard snapshot was taken by the snoopee)
        if f.opcode == COMP_DATA {
            let to = usize::from(f.tgt).wrapping_sub(1);
            if to < self.cfg.n_rn && to != l {
                self.send_rn(to, f);
            }
            return;
        }
        match f.opcode {
            NON_COPY_BACK_WR_DATA if usize::from(f.txn) < TRACKERS && self.htx[usize::from(f.txn)].as_ref().is_some_and(|t| is_atomic(t.op)) => self.hn_atomic_data(w, usize::from(f.txn), f),
            SNP_RESP_DATA | SNP_RESP_DATA_FWDED => {
                let key = (l, f.txn);
                let Some(&id) = self.snp_map.get(&key) else { return };
                let t = self.htx[id].as_mut().unwrap();
                let e = t.snp_partial.entry(key).or_insert((0, [0; WORDS], [0; WORDS]));
                let h = usize::from(f.data_id >> 1) * 4;
                e.1[h..h + 4].copy_from_slice(&f.data);
                e.2[h..h + 4].copy_from_slice(&f.xd);
                e.0 |= 1 << (f.data_id >> 1);
                if e.0 == 0b11 {
                    let (_, data, xdata) = t.snp_partial.remove(&key).unwrap();
                    t.snp_x = xdata;
                    if f.opcode == SNP_RESP_DATA_FWDED {
                        // the data went to the Requester as well: the Home only keeps Dirty data that was passed to it
                        t.fwded = Some(f.fwd_state & 7);
                        let line = t.line;
                        if f.resp & 4 != 0 {
                            self.hn_background_write(line, data, xdata);
                        }
                        self.hn_snoop_resp(w, l, f);
                        return;
                    }
                    // Dirty data of a request that never hands the line on goes to memory at once: the snoopee may keep a Unique copy and
                    // write newer data back before this request finishes, which must reach memory after this older data
                    let write_now = f.resp & 4 != 0 && matches!(t.op, READ_ONCE | READ_CLEAN | CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_SHARED_PERSIST | CLEAN_INVALID | 0x28..=0x39);
                    let line = t.line;
                    if f.resp & 4 != 0 && !write_now {
                        t.pd = Some(data);
                    } else {
                        t.any = Some(data);
                    }
                    if write_now {
                        self.hn_background_write(line, data, xdata);
                    }
                    self.hn_snoop_resp(w, l, f);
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
                t.wdata_x[h..h + 4].copy_from_slice(&f.xd);
                t.wbeats |= 1 << (f.data_id >> 1);
                for k in 0..4 {
                    t.wbe[h + k] = (f.be >> (k * 8)) as u8;
                }
                let need = if t.op == WRITE_UNIQUE_PTL || t.op == WRITE_NO_SNP_PTL { 1 } else { 2 };
                if t.wbeats.count_ones() == need {
                    if f.opcode == COPY_BACK_WR_DATA {
                        self.hn_copyback_done(id, f.resp & 7);
                    } else {
                        self.hn_write_done(w, id);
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
            self.hn_background_write(t.line, t.wdata, t.wdata_x);
        }
    }

    /// A write to the SN that no request is waiting for (copy-back data).
    fn hn_background_write(&mut self, line: usize, data: Line, x: Line) {
        let txn = self.next_sn_txn();
        self.sn_map.insert(txn, usize::MAX);
        self.bg.insert(txn, (data, x));
        self.send_sn(Flit { ch: Ch::Req, src: HN, tgt: SN, txn, opcode: WRITE_NO_SNP_FULL, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, ..Default::default() });
    }

    fn hn_write_done(&mut self, w: &mut CWorld, id: usize) {
        // data of a WriteUnique / WriteNoSnp from an RN-I is complete: merge with the line read before, order, write to the SN
        let (op, line, link, base) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.line, t.link, t.mem.or(t.pd).or(t.any))
        };
        let zero_fill = op == WRITE_NO_SNP_PTL && self.fault(fault::PTL_ZERO_FILL);
        let t = self.htx[id].as_ref().unwrap();
        // E.b 2.10.3: a deasserted byte enable "must not be updated in memory", so a partial write merges into the line read before
        let ptl = matches!(op, WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL) && !zero_fill;
        let mut merged = if ptl { base.unwrap_or([0; WORDS]) } else { [0; WORDS] };
        let mut merged_x = if ptl { t.mem_x } else { [0; WORDS] };
        for k in 0..WORDS {
            // only the bytes whose enable is asserted are written (E.b 2.10.3); a Full write has them all
            let be = if matches!(op, WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL) { 0xFF } else { t.wbe[k] };
            let m = byte_mask(be);
            merged[k] = merged[k] & !m | t.wdata[k] & m;
            merged_x[k] = merged_x[k] & !m | t.wdata_x[k] & m;
            // the scoreboard sees the write when the Home accepts its data
            w.golden[line][k] = w.golden[line][k] & !m | t.wdata[k] & m;
        }
        // the memory image the partial write leaves (the line read before with the enabled bytes replaced) is the golden line: nothing else wrote the line since
        // the read (the line is locked), so a merge that loses bytes is seen here, whatever the later reads show
        if matches!(op, WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL) && merged != w.golden[line] {
            w.error(self.cyc, format!("partial write {op:#x} of line {line} leaves {merged:x?} in memory, golden {:x?}", w.golden[line]));
        }
        let (combined, ttxn) = (t.combined, t.txn);
        let rid = self.rid(link);
        if !combined {
            self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn: ttxn, opcode: COMP, dbid: id as u16, ..Default::default() });
        }
        let tm = self.htx[id].as_mut().unwrap();
        tm.phase = Ph::SnWr;
        tm.pending_pd_write = false;
        self.sn_write(id, line, merged, merged_x);
    }

    // ----- responses from the SN ---------------------------------------------------------------------------------------------------

    fn hn_sn_rsp(&mut self, w: &mut CWorld, f: Flit) {
        // a far atomic: the Subordinate's DBIDResp to the Home; the Requester gets one of the Home's own for its operand
        if f.opcode == DBID_RESP && f.tgt == HN {
            if let Some(&id) = self.sn_map.get(&f.txn)
                && id != usize::MAX
            {
                let (link, txn) = {
                    let t = self.htx[id].as_mut().unwrap();
                    t.sn_slot = Some(f.dbid);
                    t.phase = Ph::WaitData;
                    (t.link, t.txn)
                };
                let rid = self.rid(link);
                self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: DBID_RESP, dbid: id as u16, ..Default::default() });
            }
            return;
        }
        // Direct Write-data Transfer: the Subordinate's DBIDResp for the Requester is routed (the Home notes the DBID its data will carry); its Comp ends the write
        if f.tgt != HN && matches!(f.opcode, DBID_RESP | COMP_DBID_RESP) {
            let l = usize::from(f.tgt).wrapping_sub(1);
            if l < self.cfg.n_rn {
                if let Some(t) = self.htx.iter_mut().flatten().find(|t| t.dwt && t.link == l && t.txn == f.txn) {
                    t.dwt_dbid = Some(f.dbid);
                }
                self.send_rn(l, f);
            }
            return;
        }
        if f.opcode == COMP {
            if let Some(id) = self.sn_map.remove(&f.txn).filter(|id| *id != usize::MAX) {
                let (link, txn, dbid) = {
                    let t = self.htx[id].as_ref().unwrap();
                    (t.link, t.txn, t.dwt_dbid.unwrap_or(id as u16))
                };
                let rid = self.rid(link);
                self.send_rn(link, Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode: COMP, dbid, ..Default::default() });
                self.hn_done(id);
            }
            return;
        }
        if f.opcode != COMP_DBID_RESP {
            return;
        }
        let Some(&id) = self.sn_map.get(&f.txn) else { return };
        if id == usize::MAX {
            let (data, x) = self.bg.remove(&f.txn).unwrap();
            self.sn_map.remove(&f.txn);
            self.sn_send_data(f.dbid, data, x);
            return;
        }
        self.sn_map.remove(&f.txn);
        let (data, x) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.wdata, t.wdata_x)
        };
        self.sn_send_data(f.dbid, data, x);
        // the write is on its way: continue
        let (op, pending) = {
            let t = self.htx[id].as_ref().unwrap();
            (t.op, t.pending_pd_write)
        };
        if pending {
            self.htx[id].as_mut().unwrap().pending_pd_write = false;
            self.htx[id].as_mut().unwrap().pd = None;
            // the write of the dirty data is on its way: the Home answers the requester
            self.hn_reply(w, id, false);
        } else if matches!(op, WRITE_UNIQUE_FULL | WRITE_UNIQUE_PTL | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL) || is_atomic(op) {
            self.hn_done(id);
        }
    }

    fn sn_send_data(&mut self, dbid: u16, data: Line, x: Line) {
        for f in data_flits(HN, SN, dbid, NON_COPY_BACK_WR_DATA, 0, 0, &data, &x, &[0, 2], FULLBE) {
            self.send_sn(f);
        }
    }

    fn hn_sn_dat(&mut self, w: &mut CWorld, f: Flit) {
        if f.opcode != COMP_DATA {
            return;
        }
        if f.tgt != HN {
            // Direct Memory Transfer: the Home only routes the Subordinate's data to the Request Node it names (the scoreboard keeps the Home's
            // snapshot of the line for the data the Requester receives)
            let l = usize::from(f.tgt).wrapping_sub(1);
            if l < self.cfg.n_rn {
                if let Some(snap) = self.htx.iter().flatten().find(|t| t.ack_id == Some(f.dbid) && t.link == l).map(|t| t.snap) {
                    w.snaps.entry((l, f.txn)).or_insert(snap);
                }
                self.send_rn(l, f);
            }
            return;
        }
        let Some(&id) = self.sn_map.get(&f.txn) else { return };
        if self.htx[id].as_ref().unwrap().far && is_atomic(self.htx[id].as_ref().unwrap().op) {
            return self.hn_atomic_return(w, id, f);
        }
        let t = self.htx[id].as_mut().unwrap();
        let mem = t.mem.get_or_insert([0; WORDS]);
        let h = usize::from(f.data_id >> 1) * 4;
        mem[h..h + 4].copy_from_slice(&f.data);
        t.mem_x[h..h + 4].copy_from_slice(&f.xd);
        t.mem_beats |= 1 << (f.data_id >> 1);
        if t.mem_beats == 0b11 {
            t.mem_beats = 0;
            self.sn_map.remove(&f.txn);
            self.hn_data_ready(w, id);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// SN-F

#[derive(Clone, Debug)]
struct SnTx {
    kind: u8,
    line: usize,
    src_txn: u16,
    beats: u8,
    data: Line,
    x: Line,
    delay: u64,
    /// `SrcID`, `ReturnNID`, `ReturnTxnID` of the request: where the data goes (E.b Table 3-1).
    from: u16,
    ret_nid: u16,
    ret_txn: u16,
    /// DoDWT: the write data comes straight from the Requester and the Subordinate orders it (golden line) and answers the Home with `Comp`.
    dwt: bool,
    /// An atomic: address, Size, the operand packet (data, byte enables, DataID) once it arrived.
    addr: u64,
    size: u8,
    operand: Option<([u64; 4], u64, u8)>,
}

#[derive(Clone, Debug)]
pub struct SnFCfg {
    pub n_lines: usize,
    pub seed: u64,
    pub fault: u32,
}

pub struct SnF {
    cfg: SnFCfg,
    ep: Ep,
    rng: Rng,
    mem: Vec<Line>,
    mem_x: Vec<Line>,
    tx: Vec<Option<SnTx>>,
    pending_w: Vec<u32>,
    cyc: u64,
    armed: bool,
    pub out: LinkOut,
}

impl SnF {
    fn sn_fault(&mut self, code: u32) -> bool {
        if self.cfg.fault == code && self.armed {
            self.armed = false;
            true
        } else {
            false
        }
    }

    /// Execute an atomic on the memory line (the Subordinate is its point of execution), order it in the golden model, answer the Home.
    fn sn_atomic(&mut self, w: &mut CWorld, slot: usize, t: &SnTx) {
        let (n_in, n_out, (bi, li), (_, lo)) = atomic_geom(t.kind, t.addr, t.size);
        let (data, _, _) = t.operand.unwrap();
        let bytes = beat_bytes(&data);
        let payload = &bytes[lo..lo + n_out];
        let operand: Vec<u8> = if t.kind == 0x39 {
            let pc = (t.addr as usize & (n_out - 1)) & !(n_in - 1);
            [&payload[pc..pc + n_in], &payload[pc ^ n_in..(pc ^ n_in) + n_in]].concat()
        } else {
            payload.to_vec()
        };
        let off = t.addr as usize & 63 & !(n_in - 1);
        let mut lb = line_to_bytes(&self.mem[t.line]);
        let old = lb[off..off + n_in].to_vec();
        let expected = w.atomic_order(t.line, t.kind, off, n_in, &operand);
        if old != expected {
            w.error(self.cyc, format!("atomic {} line {}: the Subordinate's memory {old:x?} differs from the golden value {expected:x?}", req_name(t.kind), t.line));
        }
        let new = if self.sn_fault(fault::ATM_WRONG) { old.clone() } else { atomic_exec(t.kind, &old, &operand) };
        lb[off..off + n_in].copy_from_slice(&new);
        self.mem[t.line] = bytes_to_line(&lb);
        if is_atomic_store(t.kind) {
            self.ep.send(Flit { ch: Ch::Rsp, src: SN, tgt: t.from, txn: t.src_txn, opcode: COMP, dbid: slot as u16, ..Flit::default() });
        } else {
            let mut ret = expected.clone();
            if self.sn_fault(fault::ATM_BAD_RETURN) {
                ret[0] ^= 1;
            }
            let mut b = [0u8; 32];
            b[li..li + n_in].copy_from_slice(&ret);
            w.atomic_sn.insert((t.from, t.src_txn), expected);
            let resp = if self.sn_fault(fault::ATM_RESP) { 0b010 } else { 0 };
            self.ep.send(Flit { ch: Ch::Dat, src: SN, tgt: t.ret_nid, txn: t.ret_txn, opcode: COMP_DATA, resp, dbid: t.src_txn, home_nid: t.from, data_id: 2 * bi as u8, be: ((1u64 << n_in) - 1) << li, data: beat_words(&b), ..Flit::default() });
        }
    }

    pub fn new(cfg: SnFCfg) -> SnF {
        let total = cfg.n_lines + 2;
        SnF {
            ep: Ep::new(&[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Dat], 4),
            rng: Rng::new(cfg.seed),
            mem: (0..total).map(init_line).collect(),
            mem_x: vec![[0; WORDS]; total],
            tx: vec![None; 16],
            pending_w: vec![0; total],
            cyc: 0,
            armed: false,
            out: LinkOut::default(),
            cfg,
        }
    }

    pub fn idle(&self) -> bool {
        self.tx.iter().all(Option::is_none) && self.ep.quiet()
    }

    pub fn clock(&mut self, w: &mut CWorld, reset_n: bool, inp: &LinkIn) {
        if !reset_n {
            *self = SnF::new(self.cfg.clone());
            return;
        }
        self.cyc += 1;
        if self.cyc == FAULT_AT {
            self.armed = true;
        }
        self.ep.clock(inp, w.deact_at <= self.cyc);
        // requests
        if let Some(f) = self.ep.pop(Ch::Req) {
            let line = line_of(f.addr);
            let slot = self.tx.iter().position(Option::is_none).expect("SN tracker");
            let kind = f.opcode;
            let dwt = kind == WRITE_NO_SNP_FULL && f.snp_attr;
            if kind == WRITE_NO_SNP_FULL {
                self.pending_w[line] += 1;
                if dwt {
                    // DoDWT = 1: the DBIDResp goes to the Requester (ReturnNID / ReturnTxnID); the Comp follows the data (E.b 13.10.24)
                    let opcode = if self.cfg.fault == fault::DWT_COMP_DBID && self.armed { COMP_DBID_RESP } else { DBID_RESP };
                    if opcode == COMP_DBID_RESP {
                        self.armed = false;
                    }
                    self.ep.send(Flit { ch: Ch::Rsp, src: SN, tgt: f.ret_nid, txn: f.ret_txn, opcode, dbid: slot as u16, ..Flit::default() });
                } else {
                    self.ep.send(Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: f.txn, opcode: COMP_DBID_RESP, dbid: slot as u16, ..Flit::default() });
                }
            }
            let delay = self.cyc + 1 + self.rng.below(4);
            self.tx[slot] = Some(SnTx { kind, line, src_txn: f.txn, beats: 0, data: [0; WORDS], x: [0; WORDS], delay, from: f.src, ret_nid: f.ret_nid, ret_txn: f.ret_txn, dwt, addr: f.addr, size: f.size, operand: None });
            if is_atomic(kind) {
                // the Subordinate takes the operand: DBIDResp to the request's SrcID (E.b Table 3-1)
                self.ep.send(Flit { ch: Ch::Rsp, src: SN, tgt: f.src, txn: f.txn, opcode: DBID_RESP, dbid: slot as u16, ..Flit::default() });
            }
        }
        if let Some(f) = self.ep.pop(Ch::Dat) {
            let slot = usize::from(f.txn);
            if let Some(t) = self.tx.get_mut(slot).and_then(Option::as_mut) {
                if is_atomic(t.kind) {
                    t.operand = Some((f.data, f.be, f.data_id));
                }
                let h = usize::from(f.data_id >> 1) * 4;
                t.data[h..h + 4].copy_from_slice(&f.data);
                t.x[h..h + 4].copy_from_slice(&f.xd);
                t.beats |= 1 << (f.data_id >> 1);
                if t.beats == 0b11 {
                    let (line, data, x, dwt, from, src_txn) = (t.line, t.data, t.x, t.dwt, t.from, t.src_txn);
                    self.mem[line] = data;
                    self.mem_x[line] = x;
                    self.pending_w[line] -= 1;
                    self.tx[slot] = None;
                    if dwt {
                        // the write is ordered here: the scoreboard sees it now, the Home is told with Comp
                        w.golden[line] = data;
                        self.ep.send(Flit { ch: Ch::Rsp, src: SN, tgt: from, txn: src_txn, opcode: COMP, dbid: slot as u16, ..Flit::default() });
                    }
                }
            }
        }
        // reads (wait for older writes to the line)
        for slot in 0..self.tx.len() {
            let Some(t) = self.tx[slot].clone() else { continue };
            if t.kind == READ_NO_SNP && self.cyc >= t.delay && self.pending_w[t.line] == 0 {
                // the data goes to the node ReturnNID names (the Requester in a DMT, the Home otherwise) with the Home's TxnID as DBID
                let direct = t.ret_nid != t.from;
                let (tgt, txn) = if direct { (t.ret_nid, t.ret_txn) } else { (t.from, t.src_txn) };
                let resp = if direct { 0b010 } else { 0 };
                let src = if direct && self.cfg.fault == fault::DIRECT_SRC && self.armed {
                    self.armed = false;
                    SN + 1
                } else {
                    SN
                };
                for mut f in data_flits(src, tgt, txn, COMP_DATA, resp, t.src_txn, &self.mem[t.line], &self.mem_x[t.line], &[0, 2], 0) {
                    f.home_nid = t.from;
                    self.ep.send(f);
                }
                self.tx[slot] = None;
            }
        }
        // atomics (wait for older writes to the line)
        for slot in 0..self.tx.len() {
            let Some(t) = self.tx[slot].clone() else { continue };
            if is_atomic(t.kind) && t.operand.is_some() && self.cyc >= t.delay && self.pending_w[t.line] == 0 {
                self.sn_atomic(w, slot, &t);
                self.tx[slot] = None;
            }
        }
        self.out = self.ep.out.clone();
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the monitor and run controller

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Traffic.
    Run,
    /// Quiesced: no new operations; waits for the pins to go quiet.
    Quiet,
    /// The fault run's extra read (see [`fault::MISSING_COMPACK`]).
    Epilogue,
    /// Link shutdown in progress.
    Deact,
    Done,
}

#[derive(Clone, Debug)]
pub struct MonCfg {
    /// Number of links (RN links and the SN link).
    pub n_links: usize,
    /// The Rust RN-Fs must complete this many operations (0 when every RN-F is RTL).
    pub ops_target: u64,
    /// Cycles without a protocol flit on any link that count as "the system is idle".
    pub quiet: u64,
    /// Safety net: the run is declared failed after this many cycles.
    pub max_cycles: u64,
    pub fault: u32,
    /// Request Node links that receive SnpDVMOp (bit per link).
    pub dvm_links: u32,
}

/// One monitor on every link's pins: the single [`Checker`], the data scoreboard on the CompData seen at the pins, the single-writer
/// scoreboard on the shared cache states and the run controller (traffic, quiesce, link shutdown, `finish`).
pub struct ChiMon {
    cfg: MonCfg,
    pub ck: Checker,
    pm: Vec<PinMon>,
    pub cyc: u64,
    pub phase: Phase,
    last_flit: u64,
    reads: BTreeMap<(usize, u16), (u8, Line)>,
    /// The exclusive-access scoreboard: requests by (link, TxnID) -> (opcode, line, Excl, answered), and the reservations an Exclusive Load took that nothing has
    /// reset yet (link, line). It is built from the pins alone and is independent of the Home's monitor.
    xreqs: BTreeMap<(usize, u16), (u8, usize, bool, bool)>,
    xres: BTreeSet<(usize, usize)>,
    done_at: u64,
    x_at: Option<u64>,
    ops: u64,
    pub stalled: Option<String>,
}

impl ChiMon {
    pub fn new(cfg: MonCfg) -> ChiMon {
        let links = (0..cfg.n_links).map(|l| LinkCfg { req_dir: Dir::AtoB, sn_link: l + 1 == cfg.n_links }).collect();
        let mut ck = Checker::new(ChiCfg::new(links, 32));
        ck.set_dvm_links(cfg.dvm_links);
        ChiMon {
            ck,
            pm: vec![PinMon::default(); cfg.n_links],
            cyc: 0,
            phase: Phase::Run,
            last_flit: 0,
            reads: BTreeMap::new(),
            xreqs: BTreeMap::new(),
            xres: BTreeSet::new(),
            done_at: 0,
            x_at: None,
            ops: 0,
            stalled: None,
            cfg,
        }
    }

    pub fn done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// A request crossing the pins: remember it; an eviction ends the reservation of its sender.
    fn xs_request(&mut self, l: usize, f: &Flit) {
        if f.opcode == DVM_OP || f.addr < BASE {
            return;
        }
        let line = line_of(f.addr);
        self.xreqs.insert((l, f.txn), (f.opcode, line, f.excl, false));
        if matches!(f.opcode, EVICT | WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL) {
            self.xres.remove(&(l, line));
        }
    }

    /// The first response to a request at the pins is its ordering point (the Home holds the line until the transaction is over, so the order of first responses
    /// is the order the Home processed them in): an Exclusive Load takes a reservation, a store or ownership request of anybody resets the reservations of its
    /// line, and an Exclusive CleanUnique passes exactly when its reservation is intact (E.b 6.2, 6.3).
    fn xs_response(&mut self, w: &mut CWorld, c: u64, l: usize, f: &Flit) {
        if f.ch == Ch::Rsp && matches!(f.opcode, RETRY_ACK | PCRD_GRANT) {
            return;
        }
        let Some(e) = self.xreqs.get_mut(&(l, f.txn)) else { return };
        if e.3 {
            return;
        }
        e.3 = true;
        let (opc, line, excl) = (e.0, e.1, e.2);
        match opc {
            READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED if excl => {
                if f.resp_err & 3 == 1 {
                    self.xres.insert((l, line));
                } else {
                    w.error(c, format!("exclusive monitor: link {l} Exclusive {} of line {line} answered with Normal Okay, the system supports exclusive access", req_name(opc)));
                }
            }
            CLEAN_UNIQUE if excl => {
                let (expect, got) = (self.xres.contains(&(l, line)), f.resp_err & 3 == 1);
                if expect != got {
                    w.error(c, format!("exclusive monitor: link {l} Exclusive CleanUnique of line {line}: the reservation is {} but the response is {}", if expect { "intact" } else { "gone" }, if got { "Exclusive Okay" } else { "Normal Okay" }));
                }
                if got {
                    self.xres.retain(|(_, ln)| *ln != line);
                }
            }
            READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE | WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL | CLEAN_INVALID | MAKE_INVALID | 0x28..=0x39 => {
                self.xres.retain(|(_, ln)| *ln != line);
            }
            _ => {}
        }
    }

    pub fn flits(&self) -> u64 {
        self.pm.iter().map(|p| p.flits).sum()
    }

    /// Scoreboard errors plus checker violations.
    pub fn violations(&self, w: &CWorld) -> usize {
        self.ck.violations.len() + w.errors.len()
    }

    /// A quiet system holds no Home tracker: one that is still held when the link went quiet is leaked (it is never freed, and its line stays locked). The
    /// fault `MISSING_COMPACK` leaves a tracker waiting for its CompAck on purpose (rule RSP-6 reports it).
    fn census(&self, w: &mut CWorld, c: u64) {
        if w.hn_live != 0 && self.cfg.fault != fault::MISSING_COMPACK {
            w.error(c, format!("tracker leak: {} Home tracker(s) still held when the link went quiet", w.hn_live));
        }
    }

    /// One clock edge. `ends[l]` = (end A, end B) pins of link `l`; `x`: unknown-value events found by the pin adapter; `rtl_done`: every RTL
    /// requester finished its operations.
    pub fn clock(&mut self, w: &mut CWorld, reset_n: bool, ends: &[(LinkOut, LinkOut)], x: Vec<Ev>, rtl_done: bool) {
        if !reset_n {
            let cfg = self.cfg.clone();
            *self = ChiMon::new(cfg);
            return;
        }
        self.cyc += 1;
        let c = self.cyc;
        // the reports of the edges before this one, then the pins of the cycle that ended
        for e in w.take_reports(c - 1) {
            self.ck.event(c, e);
        }
        if !x.is_empty() && self.x_at.is_none() {
            self.x_at = Some(c);
        }
        for e in x {
            self.ck.event(c, e);
        }
        let n_rn = self.cfg.n_links - 1;
        for (l, (a, b)) in ends.iter().enumerate() {
            for e in self.pm[l].events(l, a, b) {
                if let Ev::Flit { flit, .. } = &e
                    && flit.opcode != 0
                {
                    self.last_flit = c;
                }
                self.ck.event(c, e);
            }
            if l < n_rn {
                let rq = &a.tx[Ch::Req as usize];
                if rq.v && rq.flit.opcode != 0 {
                    self.xs_request(l, &rq.flit);
                }
                for ch in [Ch::Rsp, Ch::Dat] {
                    let d = &b.tx[ch as usize];
                    if d.v && d.flit.opcode != 0 {
                        self.xs_response(w, c, l, &d.flit);
                    }
                }
            }
            // the data scoreboard at the pins: what the Home sent a requester is the golden snapshot of its read
            let d = &b.tx[Ch::Dat as usize];
            if l < n_rn && d.v && d.flit.opcode == COMP_DATA && w.atomic_exp.contains_key(&(l, d.flit.txn)) {
                // the value an atomic returns is the golden value at its ordering point
                let exp = w.atomic_exp.remove(&(l, d.flit.txn)).unwrap();
                let bytes = beat_bytes(&d.flit.data);
                let got: Vec<u8> = (0..32).filter(|k| d.flit.be >> k & 1 != 0).map(|k| bytes[k]).collect();
                if got != exp {
                    w.error(c, format!("atomic returned value: link {l} txn {} got {got:x?}, golden {exp:x?}", d.flit.txn));
                }
            } else if l < n_rn && d.v && d.flit.opcode == COMP_DATA {
                let e = self.reads.entry((l, d.flit.txn)).or_insert((0, [0; WORDS]));
                let half = usize::from(d.flit.data_id >> 1) * 4;
                e.1[half..half + 4].copy_from_slice(&d.flit.data);
                e.0 |= 1 << (d.flit.data_id >> 1);
                if e.0 == 0b11 {
                    let (txn, data) = (d.flit.txn, e.1);
                    self.reads.remove(&(l, txn));
                    match w.snaps.remove(&(l, txn)) {
                        Some(snap) if snap != data => w.error(c, format!("link {l} read txn {txn} received stale data {data:x?}, golden {snap:x?}")),
                        None => w.error(c, format!("link {l} data for txn {txn} without a Home snapshot")),
                        _ => {}
                    }
                }
            }
        }
        w.check_touched(c);
        self.ops += w.take_ops(c - 1);
        // ----- the run
        let quiet_for = c - self.last_flit;
        match self.phase {
            Phase::Run => {
                if self.ops >= self.cfg.ops_target && rtl_done {
                    w.quiesce_at = c + 1;
                    self.phase = Phase::Quiet;
                }
            }
            Phase::Quiet => {
                if quiet_for >= self.cfg.quiet {
                    if self.cfg.fault == fault::MISSING_COMPACK && w.epilogue_at == u64::MAX {
                        w.epilogue_at = c + 1;
                        self.phase = Phase::Epilogue;
                        self.last_flit = c;
                    } else {
                        self.census(w, c);
                        w.deact_at = c + 1;
                        self.phase = Phase::Deact;
                    }
                }
            }
            Phase::Epilogue => {
                if (w.epilogue_done_at < c && quiet_for >= self.cfg.quiet) || quiet_for >= 4 * self.cfg.quiet {
                    self.census(w, c);
                    w.deact_at = c + 1;
                    self.phase = Phase::Deact;
                }
            }
            Phase::Deact => {
                if self.pm.iter().all(PinMon::stopped_after_run) {
                    self.done_at += 1;
                    if self.done_at > 8 {
                        self.ck.finish();
                        self.phase = Phase::Done;
                    }
                }
            }
            Phase::Done => {}
        }
        // an unknown value on a control signal wedges the link (the channel is idle for its receiver): the run ends shortly after the report
        if self.phase != Phase::Done && self.x_at.is_some_and(|t| c >= t + 20) {
            self.ck.finish();
            self.phase = Phase::Done;
        }
        if self.phase != Phase::Done && c > self.cfg.max_cycles {
            self.stalled = Some(format!("cycle limit reached in phase {:?} (RN-F ops {})", self.phase, self.ops));
            self.ck.finish();
            self.phase = Phase::Done;
        }
    }
}
