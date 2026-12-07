// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A user-logic stand-in for the native interface (traffic generator + scoreboard), used by the Rust tests. It follows the
//! registered-interface convention of `Controller::cycle`: `step` sees the outputs visible before the clock edge.

use crate::app::{AddrMap, AppIn, AppOut, CMD_READ, CMD_WR_BYTES, CMD_WRITE, DramAddr, WORD};
use ddr4_dfi::traffic::Rng;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy)]
struct Cmd {
    write: bool,
    addr: u64,
    data: [u8; WORD],
    mask: u64,
}

pub struct AppBfm {
    map: AddrMap,
    rng: Rng,
    pub remaining: u64,
    pool: Vec<u64>,
    cmd_q: VecDeque<Cmd>,
    cur_cmd: Option<Cmd>,
    cur_wd: Option<([u8; WORD], u64)>,
    model: HashMap<u64, [u8; WORD]>,
    written: HashSet<u64>,
    expect: VecDeque<[u8; WORD]>,
    last: AppIn,
    /// Percent of cycles in which a new command is offered.
    pub cmd_rate: u64,
    /// Allow byte masks on writes to already written words (off for the ECC channel).
    pub allow_mask: bool,
    /// ECC channel: masked writes use `wr_bytes` (read-modify-write).
    pub ecc: bool,
    pub reads_checked: u64,
    pub writes_done: u64,
    pub errors: u64,
    pub first_error: Option<String>,
}

impl AppBfm {
    pub fn new(map: AddrMap, seed: u64, ntxn: u64, pool: usize) -> AppBfm {
        let mut rng = Rng(seed | 1);
        let n_bg = 1u64 << map.bg_bits;
        let pool_addrs = (0..pool)
            .map(|_| {
                map.encode(DramAddr {
                    rank: rng.below(1 << map.rank_bits) as u8,
                    bg: rng.below(n_bg) as u8,
                    ba: rng.below(4) as u8,
                    row: rng.below(4) as u32,
                    col: (rng.below(1 << (map.col_bits - 3)) as u32) << 3,
                })
            })
            .collect();
        AppBfm {
            map,
            rng,
            remaining: ntxn,
            pool: pool_addrs,
            cmd_q: VecDeque::new(),
            cur_cmd: None,
            cur_wd: None,
            model: HashMap::new(),
            written: HashSet::new(),
            expect: VecDeque::new(),
            last: AppIn::default(),
            cmd_rate: 70,
            allow_mask: true,
            ecc: false,
            reads_checked: 0,
            writes_done: 0,
            errors: 0,
            first_error: None,
        }
    }

    pub fn done(&self) -> bool {
        self.remaining == 0
            && self.cmd_q.is_empty()
            && self.cur_cmd.is_none()
            && self.cur_wd.is_none()
            && self.expect.is_empty()
    }

    fn fail(&mut self, m: String) {
        self.errors += 1;
        if self.first_error.is_none() {
            self.first_error = Some(m);
        }
    }

    fn next_txn(&mut self) {
        let addr = self.pool[self.rng.below(self.pool.len() as u64) as usize];
        let can_read = self.written.contains(&addr);
        let write = !can_read || self.rng.below(100) < 50;
        let mut data = [0u8; WORD];
        for b in data.iter_mut() {
            *b = self.rng.next() as u8;
        }
        let mut mask = 0u64;
        if self.allow_mask && write && can_read && self.rng.below(4) == 0 {
            mask = self.rng.next() & self.rng.next();
        }
        self.cmd_q.push_back(Cmd { write, addr, data, mask });
        if write {
            // the write data is presented with the command (never later: PG150 allows at most two clocks after it)
            self.cur_wd = Some((data, mask));
        }
        self.remaining -= 1;
    }

    /// One user-logic clock: `out` = the controller outputs visible before this edge.
    pub fn step(&mut self, out: &AppOut) -> AppIn {
        // acceptance of what was driven in the previous cycle (against the previous outputs)
        if self.last.en && out.rdy {
            let c = self.cur_cmd.take().expect("accepted command");
            if c.write {
                let m = self.model.entry(c.addr).or_insert([0; WORD]);
                for (i, byte) in m.iter_mut().enumerate() {
                    if (c.mask >> i) & 1 == 0 {
                        *byte = c.data[i];
                    }
                }
                self.written.insert(c.addr);
                self.writes_done += 1;
            } else {
                let w = *self.model.get(&c.addr).expect("read of written address");
                self.expect.push_back(w);
            }
        }
        if self.last.wdf_wren && out.wdf_rdy {
            self.cur_wd = None;
        }
        // read data returned
        if out.rd_valid {
            match self.expect.pop_front() {
                Some(w) => {
                    self.reads_checked += 1;
                    if out.rd_data != w || out.rd_x != [0; WORD] {
                        let bad = (0..WORD).find(|&i| out.rd_data[i] != w[i]).unwrap();
                        self.fail(format!("read data mismatch at byte {bad}: got {:#04x} want {:#04x}", out.rd_data[bad], w[bad]));
                    }
                }
                None => self.fail("read data without an outstanding read".into()),
            }
        }
        let mut app = AppIn::default();
        if out.calib_complete {
            if self.cmd_q.is_empty() && self.cur_cmd.is_none() && self.cur_wd.is_none() && self.remaining > 0 && self.rng.below(100) < self.cmd_rate {
                self.next_txn();
            }
            if self.cur_cmd.is_none()
                && let Some(c) = self.cmd_q.pop_front()
            {
                self.cur_cmd = Some(c);
            }
            if let Some(c) = self.cur_cmd {
                app.en = true;
                app.cmd = if !c.write {
                    CMD_READ
                } else if self.ecc && c.mask != 0 {
                    CMD_WR_BYTES
                } else {
                    CMD_WRITE
                };
                app.addr = c.addr;
            }
            if let Some((d, m)) = self.cur_wd {
                app.wdf_wren = true;
                app.wdf_end = true;
                app.wdf_data = d;
                app.wdf_mask = m;
            }
        }
        self.last = app;
        let _ = &self.map;
        app
    }
}
