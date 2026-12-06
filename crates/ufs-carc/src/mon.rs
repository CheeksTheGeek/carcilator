// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`UfsMon`]: the link monitor (`ufs::chk::LinkChk`) on the word streams of both directions, RST_n and the supply ramps.

use crate::common::{Reporter, WordRx, bit, idx_in, idx_out};
use crate::devm::rev_of;
use carcilator_rt::foreign::{Foreign, Init, Io};
use std::sync::atomic::{AtomicU64, Ordering};
use ufs::chk::{ChkCfg, LinkChk, Rail};
use ufs::desc::LuCfg;

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL: AtomicU64 = AtomicU64::new(0);

pub struct UfsMon {
    chk: LinkChk,
    rep: Reporter,
    h: WordRx,
    d: WordRx,
    rst_prev: bool,
    rails_prev: [u64; 3],
    done: bool,
    i_h: [usize; 3],
    i_d: [usize; 3],
    i_rst: usize,
    i_neg: usize,
    i_rail: [usize; 3],
    o_viol: usize,
}

impl Foreign for UfsMon {
    const CLOCKED: bool = true;
    fn new(init: &Init<'_>) -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        let cfg = ChkCfg { rev: rev_of(init), lus: vec![LuCfg { enabled: true, blocks: 256 }, LuCfg { enabled: true, blocks: 64 }], rpmb_adv: init.test_plusarg("UFS_RPMB_ADV") };
        UfsMon {
            chk: LinkChk::new(cfg),
            rep: Reporter::new(init),
            h: WordRx::default(),
            d: WordRx::default(),
            rst_prev: true,
            rails_prev: [0; 3],
            done: false,
            i_h: [idx_in(init, "h_v"), idx_in(init, "h_d"), idx_in(init, "h_l")],
            i_d: [idx_in(init, "d_v"), idx_in(init, "d_d"), idx_in(init, "d_l")],
            i_rst: idx_in(init, "rst_n"),
            i_neg: idx_in(init, "neg"),
            i_rail: [idx_in(init, "vcc"), idx_in(init, "vccq"), idx_in(init, "vccq2")],
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.chk.negative(bit(io, self.i_neg, false));
        let rst = bit(io, self.i_rst, true);
        if rst != self.rst_prev {
            self.rst_prev = rst;
            self.chk.rst(t, rst);
        }
        for (i, r) in [Rail::Vcc, Rail::Vccq, Rail::Vccq2].into_iter().enumerate() {
            let v = if io.input_has_x(self.i_rail[i]) { 0 } else { io.input_u64(self.i_rail[i]) };
            if v != self.rails_prev[i] {
                match (self.rails_prev[i], v) {
                    (0, 1) => self.chk.rail(t, r, true),
                    (1, 2) => self.chk.rail(t, r, false),
                    _ => {}
                }
                self.rails_prev[i] = v;
            }
        }
        if let Some(b) = self.h.push(bit(io, self.i_h[0], false), io.input_u64(self.i_h[1]) as u32, bit(io, self.i_h[2], false)) {
            self.chk.upiu(t, true, &b);
        }
        if let Some(b) = self.d.push(bit(io, self.i_d[0], false), io.input_u64(self.i_d[1]) as u32, bit(io, self.i_d[2], false)) {
            self.chk.upiu(t, false, &b);
        }
        self.chk.tick(t);
        self.rep.flush(io, &self.chk.rep.viol);
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for UfsMon {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        let c = &self.chk.counts;
        println!(
            "UFS MON [{}] upius={} reads={} writes={} queries={} nops={} tms={} rtts={} rejects={} uas={} resets={} blocks_checked={} check_conditions={}",
            self.rep.name, c.upius, c.reads, c.writes, c.queries, c.nops, c.tms, c.rtts, c.rejects, c.uas, c.resets, c.blocks_checked, c.check_conditions
        );
        TOTAL.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("UFS VIOLATIONS: {}", TOTAL.load(Ordering::SeqCst));
        }
    }
}
