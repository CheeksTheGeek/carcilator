// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Express sideband modules (`sdx::sx`): [`SxHostM`], [`SxCardM`], [`SxMonM`]. Time driven; the testbench's `wake` runs every microsecond.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use sdx::sx::{SxCard, SxFault, SxHost, SxMon, SxPins};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn fault(init: &Init<'_>) -> SxFault {
    match init.plusarg("SDX_FAULT=") {
        Some(n) if n != "none" => SxFault::parse(n).unwrap_or_else(|| panic!("sdx: unknown +SDX_FAULT={n} for the SD Express sideband")),
        _ => SxFault::None,
    }
}

pub struct SxHostM {
    h: SxHost,
    tb: TimeBase,
    rep: Reporter,
    reported: bool,
    wake: usize,
    clkreq_n: usize,
    o: [usize; 6],
}

impl Foreign for SxHostM {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let f = fault(init);
        SxHostM {
            h: SxHost::new(if f.side() == "host" { f } else { SxFault::None }),
            tb: TimeBase::new(init),
            rep: Reporter::new("SDX", init),
            reported: false,
            wake: idx_in(init, "wake"),
            clkreq_n: idx_in(init, "clkreq_n"),
            o: [
                idx_out(init, "vdd23"),
                idx_out(init, "perst_n"),
                idx_out(init, "refclk_ok"),
                idx_out(init, "sd_clk"),
                idx_out(init, "done"),
                idx_out(init, "fail"),
            ],
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        for &o in &self.o {
            io.set_output(o, 0);
        }
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX sideband host", w);
        let t: Ps = self.tb.ps(io);
        let (v, p, r, c) = self.h.eval(t, bit(io, self.clkreq_n, true));
        if self.h.done && !self.reported {
            self.reported = true;
            io.print(&format!("SDX E2E PASS [{}] t={} ps\n", self.rep.name, t));
        }
        for (i, x) in [v, p, r, c, self.h.done, false].into_iter().enumerate() {
            io.set_output(self.o[i], u64::from(x));
        }
    }
}

pub struct SxCardM {
    c: SxCard,
    tb: TimeBase,
    wake: usize,
    vdd23: usize,
    perst_n: usize,
    o_clkreq_n: usize,
    o_drive: usize,
}

impl Foreign for SxCardM {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let f = fault(init);
        SxCardM {
            c: SxCard::new(if f.side() == "card" { f } else { SxFault::None }),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            vdd23: idx_in(init, "vdd23"),
            perst_n: idx_in(init, "perst_n"),
            o_clkreq_n: idx_out(init, "clkreq_n"),
            o_drive: idx_out(init, "card_drive"),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_clkreq_n, 1);
        io.set_output(self.o_drive, 0);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX sideband card", w);
        let t: Ps = self.tb.ps(io);
        let (cr, d) = self.c.eval(t, bit(io, self.vdd23, false), bit(io, self.perst_n, false));
        io.set_output(self.o_clkreq_n, u64::from(cr));
        io.set_output(self.o_drive, u64::from(d));
    }
}

pub struct SxMonM {
    m: SxMon,
    rep: Reporter,
    tb: TimeBase,
    done: bool,
    wake: usize,
    i: [usize; 6],
    o_viol: usize,
}

impl Foreign for SxMonM {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        SxMonM {
            m: SxMon::new(),
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            done: false,
            wake: idx_in(init, "wake"),
            i: [
                idx_in(init, "vdd23"),
                idx_in(init, "perst_n"),
                idx_in(init, "clkreq_n"),
                idx_in(init, "refclk_ok"),
                idx_in(init, "sd_clk"),
                idx_in(init, "card_drive"),
            ],
            o_viol: idx_out(init, "viol"),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SDX sideband monitor", w);
        if self.i.iter().any(|&i| io.input_has_x(i)) {
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let t: Ps = self.tb.ps(io);
        let g = |io: &Io<'_>, k: usize| bit(io, self.i[k], false);
        let p = SxPins { vdd23: g(io, 0), perst_n: g(io, 1), clkreq_n: g(io, 2), refclk_ok: g(io, 3), sd_clk: g(io, 4), card_drive: g(io, 5) };
        self.m.eval(t, &p);
        for v in std::mem::take(&mut self.m.v) {
            self.rep.violation(io, &v);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for SxMonM {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("SDX VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
