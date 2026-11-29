// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI-level memory (the fast path): the same DFI interface as [`crate::phy::DfiPhy`] but no pins. It decodes the DRAM
//! commands off the DFI control bus, keeps the open rows and a sparse data store, and answers reads with exactly the
//! latencies of the PHY (`dfi_rddata_valid` at `dfi_rddata_en + tphy_rdlat`), so a controller cannot tell the two apart.
//! No DRAM timing is checked here (that is the pin-level device's job in the composed path); the DFI protocol is checked by
//! [`crate::checker::DfiChecker`] on either path.

use crate::dfi::{CtlCycle, Data, DfiCfg, DramCmd, LANES, MAX_PH, PhaseRsp, PhyCycle};
use crate::status::Status;
use ddr4::Uninit;
use std::collections::{HashMap, VecDeque};

type Beat = ([u8; LANES], [u8; LANES]);

/// Column of beat `j` of a sequential BL8 burst that starts at column `c` (JESD79-4C 4.3 Table 7: the start column's A2 / A1:A0 give the order).
fn burst_col(c: u32, j: u32) -> u32 {
    (c & !7) | (((c & 4) ^ (j & 4)) | ((c + j) & 3))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    rk: u8,
    bg: u8,
    ba: u8,
    row: u32,
    col: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FastStats {
    pub activates: u64,
    pub reads: u64,
    pub writes: u64,
    pub refreshes: u64,
    /// A RD/WR to a closed bank (the device would flag STATE).
    pub state_errors: u64,
}

pub struct DfiMem {
    cfg: DfiCfg,
    status: Status,
    uninit: Uninit,
    store: HashMap<Key, Beat>,
    /// Open rows per rank.
    open: Vec<[[Option<u32>; 4]; 4]>,
    /// Writes waiting for their data enable: (rank, bg, ba, row, col).
    wr_q: VecDeque<(u8, u8, u8, u32, u32)>,
    wr_cur: Option<(u8, u8, u8, u32, u32, u32)>,
    /// Read bursts waiting for enables, each a list of clocks (2 beats).
    rd_q: VecDeque<Vec<Data>>,
    rd_cur: Option<(Vec<Data>, usize)>,
    /// Read data to return: absolute phase slot -> data.
    ret: HashMap<u64, Data>,
    /// Current DFI cycle number (cycles latched so far).
    n: u64,
    /// Test hook: at this DFI cycle XOR `mask` into byte lane `lane` of every stored beat (a data error everywhere).
    pub corrupt_at: Option<(u64, usize, u8)>,
    pub stats: FastStats,
}

impl DfiMem {
    pub fn new(cfg: DfiCfg, uninit: Uninit) -> DfiMem {
        DfiMem {
            cfg,
            status: Status::new(cfg.timing, cfg.lanes),
            uninit,
            store: HashMap::new(),
            open: vec![[[None; 4]; 4]; cfg.ranks],
            wr_q: VecDeque::new(),
            wr_cur: None,
            rd_q: VecDeque::new(),
            rd_cur: None,
            ret: HashMap::new(),
            n: 0,
            corrupt_at: None,
            stats: FastStats::default(),
        }
    }

    pub fn status_mut(&mut self) -> &mut Status {
        &mut self.status
    }

    fn fetch(&self, k: Key) -> Beat {
        match self.store.get(&k) {
            Some(b) => *b,
            None => match self.uninit {
                Uninit::X => ([0; LANES], [0xff; LANES]),
                Uninit::Zero => ([0; LANES], [0; LANES]),
                Uninit::Pattern(p) => ([(p & 0xff) as u8; LANES], [0; LANES]),
            },
        }
    }

    /// The PHY signals of the cycle that starts now (call once per DFI cycle before [`DfiMem::latch`]).
    pub fn cycle_begin(&mut self) -> PhyCycle {
        let r = self.cfg.nph as u64;
        if let Some((c, l, m)) = self.corrupt_at
            && c == self.n
        {
            self.corrupt_at = None;
            self.corrupt_all(l, m);
        }
        let mut out = PhyCycle::default();
        self.status.fill(&mut out);
        for p in 0..self.cfg.nph {
            let slot = self.n * r + p as u64;
            if let Some(d) = self.ret.remove(&slot) {
                out.ph[p] = PhaseRsp {
                    rddata: d,
                    rddata_valid: true,
                    alert_n: true,
                };
            }
        }
        out
    }

    /// The controller's signals of the current cycle.
    pub fn latch(&mut self, c: &CtlCycle) {
        let r = self.cfg.nph as u64;
        let t = self.cfg.timing;
        self.status.latch(c);
        for p in 0..self.cfg.nph.min(MAX_PH) {
            let g = self.n * r + p as u64;
            let ph = &c.ph[p];
            let cs = ph.cmd.cs;
            let rk = ph.cmd.rank().min(self.cfg.ranks - 1);
            match ph.cmd.decode() {
                DramCmd::Act { bg, ba, row } => {
                    for r in (0..self.cfg.ranks).filter(|r| (cs >> r) & 1 == 1) {
                        self.open[r][bg as usize & 3][ba as usize & 3] = Some(row);
                        self.stats.activates += 1;
                    }
                }
                DramCmd::Pre { bg, ba } => {
                    for r in (0..self.cfg.ranks).filter(|r| (cs >> r) & 1 == 1) {
                        self.open[r][bg as usize & 3][ba as usize & 3] = None;
                    }
                }
                DramCmd::Prea => {
                    for r in (0..self.cfg.ranks).filter(|r| (cs >> r) & 1 == 1) {
                        self.open[r] = [[None; 4]; 4];
                    }
                }
                DramCmd::Ref => self.stats.refreshes += 1,
                DramCmd::Wr { bg, ba, col, ap } => {
                    match self.open[rk][bg as usize & 3][ba as usize & 3] {
                        Some(row) => self.wr_q.push_back((rk as u8, bg, ba, row, col)),
                        None => self.stats.state_errors += 1,
                    }
                    self.stats.writes += 1;
                    if ap {
                        self.open[rk][bg as usize & 3][ba as usize & 3] = None;
                    }
                }
                DramCmd::Rd { bg, ba, col, ap } => {
                    let burst = match self.open[rk][bg as usize & 3][ba as usize & 3] {
                        Some(row) => (0..self.cfg.burst_clocks())
                            .map(|i| {
                                let mut d = Data::default();
                                for b in 0..2 {
                                    let k = Key { rk: rk as u8, bg, ba, row, col: burst_col(col, 2 * i + b) };
                                    let (v, x) = self.fetch(k);
                                    for l in 0..LANES {
                                        d.v[Data::idx(b as usize, l)] = v[l];
                                        d.x[Data::idx(b as usize, l)] = x[l];
                                    }
                                }
                                d
                            })
                            .collect(),
                        None => {
                            self.stats.state_errors += 1;
                            vec![Data::all_x(); self.cfg.burst_clocks() as usize]
                        }
                    };
                    self.rd_q.push_back(burst);
                    self.stats.reads += 1;
                    if ap {
                        self.open[rk][bg as usize & 3][ba as usize & 3] = None;
                    }
                }
                _ => {}
            }
            if ph.wrdata_en {
                if self.wr_cur.is_none() {
                    self.wr_cur = self.wr_q.pop_front().map(|(rk, bg, ba, row, col)| (rk, bg, ba, row, col, 0));
                }
                if let Some((rk, bg, ba, row, col, i)) = self.wr_cur {
                    for b in 0..2u32 {
                        let k = Key { rk, bg, ba, row, col: burst_col(col, 2 * i + b) };
                        let (mut v, mut x) = self.fetch(k);
                        for l in 0..self.cfg.lanes {
                            let ix = Data::idx(b as usize, l);
                            if (ph.wrdata_mask >> ix) & 1 == 0 {
                                v[l] = ph.wrdata.v[ix];
                                x[l] = ph.wrdata.x[ix];
                            }
                        }
                        self.store.insert(k, (v, x));
                    }
                    self.wr_cur = if i + 1 >= self.cfg.burst_clocks() { None } else { Some((rk, bg, ba, row, col, i + 1)) };
                }
            }
            if ph.rddata_en {
                if self.rd_cur.is_none() {
                    self.rd_cur = self.rd_q.pop_front().map(|b| (b, 0));
                }
                if let Some((burst, i)) = self.rd_cur.take() {
                    self.ret.insert(g + t.tphy_rdlat as u64, burst[i]);
                    if i + 1 < burst.len() {
                        self.rd_cur = Some((burst, i + 1));
                    }
                }
            }
        }
        self.n += 1;
    }

    /// Test hook: XOR `mask` into byte lane `lane` of every stored beat (inject a data error everywhere).
    fn corrupt_all(&mut self, lane: usize, mask: u8) {
        for (v, _) in self.store.values_mut() {
            v[lane] ^= mask;
        }
    }

    /// Backdoor: the stored beat (lane bytes, unknown mask) at a DRAM address.
    pub fn peek(&self, bg: u8, ba: u8, row: u32, col: u32) -> ([u8; LANES], [u8; LANES]) {
        self.peek_rank(0, bg, ba, row, col)
    }

    /// The same on rank `rk`.
    pub fn peek_rank(&self, rk: u8, bg: u8, ba: u8, row: u32, col: u32) -> ([u8; LANES], [u8; LANES]) {
        self.fetch(Key { rk, bg, ba, row, col })
    }
}
