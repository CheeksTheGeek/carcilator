// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The multi-lane 64B/66B PCS of 40GBASE-R and 100GBASE-R (IEEE 802.3-2022 Clause 82): round-robin block distribution to 4 or 20 PCS lanes (82.2.6), alignment markers every
//! 16383 blocks per lane with their encodings (Figure 82-9, Tables 82-2 and 82-3), the BIP3 / BIP7 fields (82.2.8, Table 82-4), and the receive state diagrams: lane block
//! lock (Figure 82-12), alignment marker lock (Figure 82-13), PCS deskew (Figure 82-14). `MlChecker` judges what a transmitting PCS puts on its lanes (rules ETH-L1 .. L5, with the
//! reassembled stream handed to the 10GBASE-R block checker, which applies the Clause 49 block rules the Clause 82 PCS shares); `RxJudge` compares a receiver's reported lock
//! status with the diagrams (ETH-L6 .. L8).
//!
//! A lane carries `Block`s (hdr bit 0 = the first sync header bit on the wire). An alignment marker has the control header `10` on the wire (`HDR_CTRL`).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::mutation::lim;
use crate::pcs::{Block, HDR_CTRL, PcsChecker};
use crate::rules::{Log, MlRule};
use periph::Ps;
use std::collections::VecDeque;

/// Blocks between alignment markers on a lane (82.2.7: "after every 16383 66-bit blocks").
pub const AM_PERIOD: u64 = 16383;

/// Table 82-2: `M0, M1, M2` of the 100GBASE-R lane markers (M4..M6 are the bit-wise inversion).
pub const AM100: [[u8; 3]; 20] = [
    [0xC1, 0x68, 0x21],
    [0x9D, 0x71, 0x8E],
    [0x59, 0x4B, 0xE8],
    [0x4D, 0x95, 0x7B],
    [0xF5, 0x07, 0x09],
    [0xDD, 0x14, 0xC2],
    [0x9A, 0x4A, 0x26],
    [0x7B, 0x45, 0x66],
    [0xA0, 0x24, 0x76],
    [0x68, 0xC9, 0xFB],
    [0xFD, 0x6C, 0x99],
    [0xB9, 0x91, 0x55],
    [0x5C, 0xB9, 0xB2],
    [0x1A, 0xF8, 0xBD],
    [0x83, 0xC7, 0xCA],
    [0x35, 0x36, 0xCD],
    [0xC4, 0x31, 0x4C],
    [0xAD, 0xD6, 0xB7],
    [0x5F, 0x66, 0x2A],
    [0xC0, 0xF0, 0xE5],
];

/// Table 82-3: the 40GBASE-R lane markers.
pub const AM40: [[u8; 3]; 4] = [[0x90, 0x76, 0x47], [0xF0, 0xC4, 0xE6], [0xC5, 0x65, 0x9B], [0xA2, 0x79, 0x3D]];

/// Which PCS: 40GBASE-R (4 lanes) or 100GBASE-R (20 lanes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    G40,
    G100,
}

impl Kind {
    pub fn lanes(self) -> usize {
        match self {
            Kind::G40 => 4,
            Kind::G100 => 20,
        }
    }
    pub fn table(self) -> &'static [[u8; 3]] {
        match self {
            Kind::G40 => &AM40,
            Kind::G100 => &AM100,
        }
    }
    /// Maximum skew between PCS lanes at the PCS receive input, in bit times (Table 80-8: 1856 UI for 40GBASE-R, 928 UI for 100GBASE-R; 180 ns).
    pub fn max_skew_ui(self) -> u64 {
        match self {
            Kind::G40 => 1856,
            Kind::G100 => 928,
        }
    }
}

/// The alignment marker block of PCS lane `m` (`M0, M1, M2` from the table) with the given BIP3 (Figure 82-9): `10 M0 M1 M2 BIP3 ~M0 ~M1 ~M2 ~BIP3`, each octet LSB first.
pub fn am_block(m: [u8; 3], bip3: u8) -> Block {
    let b = [m[0], m[1], m[2], bip3, !m[0], !m[1], !m[2], !bip3];
    Block { hdr: HDR_CTRL, payload: u64::from_le_bytes(b) }
}

/// Is this block shaped like an alignment marker: control header, `M4..M6` the inversion of `M0..M2` and `BIP7` the inversion of `BIP3`? Returns `(M0..M2, BIP3)`.
pub fn am_shape(b: &Block) -> Option<([u8; 3], u8)> {
    if b.hdr != HDR_CTRL {
        return None;
    }
    let p = b.payload.to_le_bytes();
    (p[4] == !p[0] && p[5] == !p[1] && p[6] == !p[2] && p[7] == !p[3]).then_some(([p[0], p[1], p[2]], p[3]))
}

/// The running bit interleaved parity of a PCS lane (82.2.8, Table 82-4): bit `i` of BIP3 covers the 66-bit word bits listed in the table. Payload bit `p` is word bit `p + 2`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bip {
    acc: u8,
}

impl Bip {
    pub fn add(&mut self, b: &Block) {
        let p = b.payload;
        let mut v = 0u8;
        for i in 0..8 {
            // payload bit p is word bit p + 2, which Table 82-4 assigns to BIP bit p mod 8
            let mut par = 0u64;
            for k in 0..8 {
                par ^= p >> (i + 8 * k) & 1;
            }
            v |= (par as u8) << i;
        }
        // the two sync header bits: word bit 0 joins BIP 3, word bit 1 joins BIP 4
        v ^= (b.hdr & 1) << 3;
        v ^= (b.hdr >> 1 & 1) << 4;
        self.acc ^= v;
    }
    /// BIP3 for the marker about to be sent; the running parity restarts (the marker itself is the first block of the next interval: call `add` for it).
    pub fn take(&mut self) -> u8 {
        let v = self.acc;
        self.acc = 0;
        v
    }
}

/// Transmit model: distributes a block stream to the lanes, inserting the alignment markers (used as the golden model of the tests and by the Carcilator partner).
pub struct MlTx {
    pub kind: Kind,
    lane_blocks: u64,
    /// blocks per lane between markers (`AM_PERIOD`; a test may change it)
    pub period: u64,
    bip: Vec<Bip>,
}

impl MlTx {
    pub fn new(kind: Kind) -> MlTx {
        MlTx { kind, lane_blocks: 0, period: AM_PERIOD, bip: vec![Bip::default(); kind.lanes()] }
    }

    /// The next round: one block per lane. `next` yields the next aggregate (scrambled) block; it is not called on a round that carries the markers.
    pub fn round(&mut self, next: impl FnMut() -> Block) -> Vec<Block> {
        self.round_with(next, |_, _, _| {})
    }

    /// Does the next round carry the markers?
    pub fn round_would_insert(&self) -> bool {
        self.lane_blocks == self.period
    }

    /// As `round`; `hook(lane, M0..M2, BIP3)` may change a marker before it is formed (a fault injector: the running parity covers the marker as sent).
    pub fn round_with(&mut self, mut next: impl FnMut() -> Block, mut hook: impl FnMut(usize, &mut [u8; 3], &mut u8)) -> Vec<Block> {
        let lanes = self.kind.lanes();
        let mut out = Vec::with_capacity(lanes);
        if self.lane_blocks == self.period {
            for l in 0..lanes {
                let mut m = self.kind.table()[l];
                let mut bip3 = self.bip[l].take();
                hook(l, &mut m, &mut bip3);
                let b = am_block(m, bip3);
                self.bip[l].add(&b);
                out.push(b);
            }
            self.lane_blocks = 0;
        } else {
            for l in 0..lanes {
                let b = next();
                self.bip[l].add(&b);
                out.push(b);
            }
            self.lane_blocks += 1;
        }
        out
    }
}

/// Configuration of the transmit-side checker.
#[derive(Clone, Copy, Debug)]
pub struct MlCfg {
    pub kind: Kind,
    /// bit times per block time step of `step` (66 for a PMA service interface that moves one block per lane per step)
    pub ui_per_step: u64,
}

struct LaneState {
    /// data blocks (markers removed) not yet reassembled
    data: VecDeque<Block>,
    seen: u64,
    last_am: Option<u64>,
    bip: Bip,
    /// PCS lane number from the marker table (None: unknown)
    number: Option<usize>,
    /// index of the first marker
    first: Option<u64>,
}

/// Judges the PCS lanes of a transmitting 40GBASE-R / 100GBASE-R PCS, one block per lane per `step`. Every lane's markers are removed where they are found; the data blocks of the
/// lanes, taken in PCS lane order one block per lane per round, are the aggregate stream the 10GBASE-R block checker judges.
pub struct MlChecker {
    pub cfg: MlCfg,
    pub log: Log<MlRule>,
    lanes: Vec<LaneState>,
    pcs: PcsChecker,
    group_done: bool,
    pub markers: u64,
    pub rounds: u64,
}

impl MlChecker {
    pub fn new(cfg: MlCfg) -> MlChecker {
        let n = cfg.kind.lanes();
        MlChecker {
            cfg,
            log: Log::default(),
            lanes: (0..n).map(|_| LaneState { data: VecDeque::new(), seen: 0, last_am: None, bip: Bip::default(), number: None, first: None }).collect(),
            pcs: PcsChecker::new(),
            group_done: false,
            markers: 0,
            rounds: 0,
        }
    }

    /// The 10GBASE-R block checker of the reassembled aggregate stream (its violations are `PcsRule`s).
    pub fn pcs(&self) -> &PcsChecker {
        &self.pcs
    }
    pub fn pcs_mut(&mut self) -> &mut PcsChecker {
        &mut self.pcs
    }

    /// One block per physical lane at time `t`.
    pub fn step(&mut self, t: Ps, blocks: &[Block]) {
        assert_eq!(blocks.len(), self.lanes.len());
        let table = self.cfg.kind.table();
        for (l, b) in blocks.iter().enumerate() {
            let ln = &mut self.lanes[l];
            let idx = ln.seen;
            ln.seen += 1;
            if let Some((m, bip3)) = am_shape(b) {
                self.markers += 1;
                let known = table.iter().position(|e| *e == m);
                if known.is_none() {
                    self.log.report(MlRule::AmFixed, t, format!("lane {l}: marker M0..M2 = {:02X} {:02X} {:02X} is not in the lane marker table", m[0], m[1], m[2]));
                }
                if let Some(prev) = ln.last_am {
                    let gap = idx - prev - 1;
                    if gap != lim("L2.period", AM_PERIOD as i64) as u64 {
                        self.log.report(MlRule::AmPeriod, t, format!("lane {l}: {gap} blocks between alignment markers, 16383 required"));
                    }
                    // a monitor that joins the stream at a marker cannot judge the parity of the interval before it
                    if ln.bip.acc_for_check() != bip3 {
                        self.log.report(MlRule::Bip3, t, format!("lane {l}: BIP3 {bip3:02X} sent, {:02X} computed", ln.bip.acc_for_check()));
                    }
                }
                ln.bip = Bip::default();
                ln.bip.add(b);
                ln.last_am = Some(idx);
                if ln.first.is_none() {
                    ln.first = Some(idx);
                    ln.number = known;
                }
            } else {
                ln.bip.add(b);
                if ln.first.is_some() {
                    ln.data.push_back(*b);
                }
            }
        }
        if !self.group_done && self.lanes.iter().all(|l| l.first.is_some()) {
            self.group_done = true;
            self.first_group(t);
        }
        if self.group_done {
            self.assemble(t);
        }
    }

    fn first_group(&mut self, t: Ps) {
        let n = self.lanes.len();
        let firsts: Vec<u64> = self.lanes.iter().map(|l| l.first.unwrap()).collect();
        let (min, max) = (*firsts.iter().min().unwrap(), *firsts.iter().max().unwrap());
        // L3: every PCS lane number exactly once
        let mut seen = vec![0u32; n];
        for l in &self.lanes {
            if let Some(x) = l.number {
                seen[x] += 1;
            }
        }
        if self.lanes.iter().any(|l| l.number.is_none()) || seen.iter().any(|&c| c != 1) {
            self.log.report(MlRule::LaneUnique, t, format!("PCS lane numbers on the physical lanes: {:?}: every lane 0..{} must appear once", self.lanes.iter().map(|l| l.number).collect::<Vec<_>>(), n - 1));
            // the lanes cannot be put in order: judge the aggregate stream in physical lane order
            for l in &mut self.lanes {
                l.number = None;
            }
        }
        // L5: skew
        let skew_ui = (max - min) * self.cfg.ui_per_step;
        if skew_ui > lim("L5.skew", self.cfg.kind.max_skew_ui() as i64) as u64 {
            self.log.report(MlRule::Skew, t, format!("skew of {skew_ui} UI between PCS lanes exceeds {}", self.cfg.kind.max_skew_ui()));
        }
    }

    /// Reassemble: one data block from every lane, in PCS lane order, is one round of the aggregate stream.
    fn assemble(&mut self, t: Ps) {
        let n = self.lanes.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&l| self.lanes[l].number.unwrap_or(l));
        while self.lanes.iter().all(|l| !l.data.is_empty()) {
            for &l in &order {
                let b = self.lanes[l].data.pop_front().unwrap();
                self.pcs.block(t, &b);
            }
            self.rounds += 1;
        }
    }

    pub fn finish(&mut self) {
        self.pcs.finish();
    }
}

impl Bip {
    /// The parity accumulated so far, for comparing with the BIP3 of a marker (does not reset).
    pub fn acc_for_check(&self) -> u8 {
        self.acc
    }
}

// ---- receive state diagrams ----

/// Lane block lock, Figure 82-12: 64 valid sync headers in a row lock, 65 invalid within a window of 1024 lose the lock.
#[derive(Clone, Debug, Default)]
pub struct BlockLock82 {
    pub rx_block_lock: bool,
    sh_cnt: u32,
    sh_invld_cnt: u32,
}

impl BlockLock82 {
    /// One tested sync header; true when the diagram enters SLIP.
    pub fn header(&mut self, valid: bool) -> bool {
        self.sh_cnt += 1;
        if !valid {
            self.sh_invld_cnt += 1;
        }
        if !self.rx_block_lock {
            if !valid {
                self.reset();
                return true;
            }
            if self.sh_cnt >= lim("L8.good", 64) as u32 {
                self.rx_block_lock = true;
                self.reset();
            }
            false
        } else if self.sh_invld_cnt >= lim("L8.invalid", 65) as u32 {
            self.rx_block_lock = false;
            self.reset();
            true
        } else {
            if self.sh_cnt >= lim("L8.window", 1024) as u32 {
                self.reset();
            }
            false
        }
    }
    fn reset(&mut self) {
        self.sh_cnt = 0;
        self.sh_invld_cnt = 0;
    }
}

/// Alignment marker lock of one lane, Figure 82-13: two valid markers with equal content `AM_PERIOD + 1` blocks apart lock, four in a row that do not match the locked marker unlock.
#[derive(Clone, Debug, Default)]
pub struct AmLock {
    pub am_lock: bool,
    first_am: Option<[u8; 3]>,
    /// blocks since the marker that opened the current interval
    since: u64,
    invld: u32,
    pub lane_mapping: Option<[u8; 3]>,
}

impl AmLock {
    /// One block of the lane with the marker content it carries (`None`: not a marker). Returns true when the diagram enters AM_SLIP.
    pub fn block(&mut self, am: Option<[u8; 3]>) -> bool {
        self.since += 1;
        match (self.am_lock, self.first_am) {
            (false, None) => {
                if am.is_some() {
                    self.first_am = am;
                    self.since = 0;
                }
                false
            }
            (false, Some(f)) => {
                if self.since >= lim("L6.period", AM_PERIOD as i64 + 1) as u64 {
                    // the second marker position: COMP_2ND
                    if am == Some(f) {
                        self.am_lock = true;
                        self.lane_mapping = Some(f);
                        self.invld = 0;
                        self.since = 0;
                        false
                    } else {
                        // not the same marker: start over (slip)
                        self.first_am = None;
                        self.since = 0;
                        true
                    }
                } else {
                    false
                }
            }
            (true, Some(f)) => {
                if self.since >= lim("L6.period", AM_PERIOD as i64 + 1) as u64 {
                    self.since = 0;
                    if am == Some(f) {
                        self.invld = 0;
                        false
                    } else {
                        self.invld += 1;
                        if self.invld >= lim("L6.invalid", 4) as u32 {
                            self.am_lock = false;
                            self.first_am = None;
                            self.invld = 0;
                            true
                        } else {
                            false
                        }
                    }
                } else {
                    false
                }
            }
            (true, None) => unreachable!(),
        }
    }
}

/// The PCS deskew diagram, Figure 82-14: `align_status` after every lane has marker lock on a different marker and the skew is within the limit.
#[derive(Clone, Debug, Default)]
pub struct Deskew {
    pub rx_align_status: bool,
}

impl Deskew {
    pub fn update(&mut self, alignment_valid: bool) {
        self.rx_align_status = alignment_valid;
    }
    /// `alignment_valid`: all lanes have am_lock, carry different markers and the skew (UI) is within the limit.
    pub fn alignment_valid(kind: Kind, locks: &[bool], numbers: &[Option<usize>], skew_ui: u64) -> bool {
        let n = kind.lanes();
        if locks.len() != n || numbers.len() != n || !locks.iter().all(|&x| x) {
            return false;
        }
        let mut seen = vec![false; n];
        for x in numbers {
            match x {
                Some(i) if *i < n && !seen[*i] => seen[*i] = true,
                _ => return false,
            }
        }
        skew_ui <= lim("L7.skew", kind.max_skew_ui() as i64) as u64
    }
}

/// One status sample of a receiver under test for `RxJudge`.
#[derive(Clone, Debug)]
pub struct RxSample {
    pub lane: usize,
    /// the sync header of this block was valid
    pub sh_valid: bool,
    /// the marker content of this block on the lane (None: not a marker)
    pub am: Option<[u8; 3]>,
    /// what the receiver reports after this block
    pub block_lock: bool,
    pub am_lock: bool,
}

/// Compares the lock status a receiver reports with the diagrams (rules ETH-L6 AM lock, ETH-L8 lane block lock).
pub struct RxJudge {
    pub log: Log<MlRule>,
    bl: Vec<BlockLock82>,
    am: Vec<AmLock>,
}

impl RxJudge {
    pub fn new(kind: Kind) -> RxJudge {
        let n = kind.lanes();
        RxJudge { log: Log::default(), bl: vec![BlockLock82::default(); n], am: vec![AmLock::default(); n] }
    }
    /// The alignment marker lock of every lane as the diagrams have it.
    pub fn am_locks(&self) -> Vec<bool> {
        self.am.iter().map(|a| a.am_lock).collect()
    }

    /// The deskew status a receiver reports against `Deskew::alignment_valid` (rule ETH-L7).
    pub fn align(&mut self, t: Ps, kind: Kind, locks: &[bool], numbers: &[Option<usize>], skew_ui: u64, dut_align_status: bool) {
        let want = Deskew::alignment_valid(kind, locks, numbers, skew_ui);
        if want != dut_align_status {
            self.log.report(MlRule::Deskew, t, format!("align_status {dut_align_status} reported, the diagram says {want}"));
        }
    }

    pub fn sample(&mut self, t: Ps, s: &RxSample) {
        self.bl[s.lane].header(s.sh_valid);
        if self.bl[s.lane].rx_block_lock != s.block_lock {
            self.log.report(MlRule::LaneBlockLock, t, format!("lane {}: rx_block_lock {} reported, the diagram says {}", s.lane, s.block_lock, self.bl[s.lane].rx_block_lock));
        }
        // Figure 82-13 takes the lane's rx_block_lock as its input: judge the AM lock diagram on the
        // block lock the receiver reports, so a block lock defect is ETH-L8 alone and does not also
        // surface as an AM lock difference (ETH-L6) the receiver's AM lock machine never caused.
        if s.block_lock {
            self.am[s.lane].block(s.am);
        } else {
            self.am[s.lane] = AmLock::default();
        }
        if self.am[s.lane].am_lock != s.am_lock {
            self.log.report(MlRule::AmLockState, t, format!("lane {}: am_lock {} reported, the diagram says {}", s.lane, s.am_lock, self.am[s.lane].am_lock));
        }
    }
}
