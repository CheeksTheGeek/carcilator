// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UHS-II link modules (`sdx::uhs2`): [`UhsHostM`], [`UhsDevM`], [`UhsMonM`] on the link symbol interface: `hk` / `hd[7:0]` is the symbol the host
//! drives on D0, `dk` / `dd[7:0]` the one the device drives on D1 (K flag and byte). Time driven; one symbol slot is `sdx::uhs2::SYM_PS` and the
//! testbench's `wake` runs every nanosecond. The host outputs `jump_ps` for the long EIDL times (the testbench advances time at once).

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use sdx::fault::UFault;
use sdx::uhs2::{SYM_PS, Sym, Uhs2Dev, Uhs2Host};
use sdx::uhs2_chk::UhsChecker;
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn fault(init: &Init<'_>) -> UFault {
    match init.plusarg("SDX_FAULT=") {
        Some(n) if n != "none" => UFault::parse(n).unwrap_or_else(|| panic!("sdx: unknown +SDX_FAULT={n} for the UHS-II link")),
        _ => UFault::None,
    }
}

fn sym_in(io: &Io<'_>, k: usize, d: usize) -> Sym {
    if io.input_has_x(k) || io.input_has_x(d) { Sym::EIDL } else { Sym { k: bit(io, k, true), d: val(io, d) as u8 } }
}

pub struct UhsHostM {
    h: Uhs2Host,
    tb: TimeBase,
    rep: Reporter,
    reported: bool,
    jump_out: Ps,
    jump_until: Ps,
    wake: usize,
    dk: usize,
    dd: usize,
    o: [usize; 5],
}

impl Foreign for UhsHostM {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let f = fault(init);
        UhsHostM {
            h: Uhs2Host::seeded(if f.side() == "host" { f } else { UFault::None }, crate::bus::seed(init)),
            tb: TimeBase::new(init),
            rep: Reporter::new("SDX", init),
            reported: false,
            jump_out: 0,
            jump_until: 0,
            wake: idx_in(init, "wake"),
            dk: idx_in(init, "dk"),
            dd: idx_in(init, "dd"),
            o: [idx_out(init, "hk"), idx_out(init, "hd"), idx_out(init, "jump_ps"), idx_out(init, "done"), idx_out(init, "fail")],
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o[0], 1);
        for &o in &self.o[1..] {
            io.set_output(o, 0);
        }
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "UHS-II host", w);
        let t: Ps = self.tb.ps(io);
        let s = self.h.eval(t, sym_in(io, self.dk, self.dd));
        if self.h.jump > 0 {
            // hold the jump request until the testbench has jumped (one evaluation could be repeated in the same time step)
            self.jump_out = std::mem::take(&mut self.h.jump);
            self.jump_until = t + self.jump_out;
        }
        if t >= self.jump_until {
            self.jump_out = 0;
        }
        let errs = self.h.check();
        if self.h.done && !self.reported {
            self.reported = true;
            if errs.is_empty() {
                io.print(&format!("SDX E2E PASS [{}] t={} ps\n", self.rep.name, t));
            } else {
                io.print(&format!("SDX E2E FAIL [{}]: {} problems, first: {}\n", self.rep.name, errs.len(), errs[0]));
            }
        }
        io.set_output(self.o[0], u64::from(s.k));
        io.set_output(self.o[1], u64::from(s.d));
        io.set_output(self.o[2], self.jump_out);
        io.set_output(self.o[3], u64::from(self.h.done));
        io.set_output(self.o[4], u64::from(self.h.done && !errs.is_empty()));
    }
}

pub struct UhsDevM {
    d: Uhs2Dev,
    tb: TimeBase,
    wake: usize,
    hk: usize,
    hd: usize,
    ok: usize,
    od: usize,
}

impl Foreign for UhsDevM {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        let f = fault(init);
        UhsDevM {
            d: Uhs2Dev::new(if f.side() == "card" { f } else { UFault::None }),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            hk: idx_in(init, "hk"),
            hd: idx_in(init, "hd"),
            ok: idx_out(init, "dk"),
            od: idx_out(init, "dd"),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.ok, 1);
        io.set_output(self.od, 0);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "UHS-II device", w);
        let t: Ps = self.tb.ps(io);
        let s = self.d.eval(t, sym_in(io, self.hk, self.hd));
        io.set_output(self.ok, u64::from(s.k));
        io.set_output(self.od, u64::from(s.d));
    }
}

pub struct UhsMonM {
    ck: UhsChecker,
    rep: Reporter,
    tb: TimeBase,
    done: bool,
    idx: Option<u64>,
    prev: (Sym, Sym),
    cur: (Sym, Sym),
    wake: usize,
    i: [usize; 4],
    o_viol: usize,
}

impl Foreign for UhsMonM {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        UhsMonM {
            ck: UhsChecker::new(),
            rep: Reporter::new("SDX", init),
            tb: TimeBase::new(init),
            done: false,
            idx: None,
            prev: (Sym::EIDL, Sym::EIDL),
            cur: (Sym::EIDL, Sym::EIDL),
            wake: idx_in(init, "wake"),
            i: [idx_in(init, "hk"), idx_in(init, "hd"), idx_in(init, "dk"), idx_in(init, "dd")],
            o_viol: idx_out(init, "viol"),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "UHS-II monitor", w);
        let t: Ps = self.tb.ps(io);
        let i = t / SYM_PS;
        if self.idx.is_some_and(|x| x != i) {
            // a slot boundary: the symbols the lanes carried at the last evaluation of the slot that ended
            let (h, d) = self.cur;
            self.ck.slot(self.idx.unwrap_or(0) * SYM_PS, h, d);
            for v in std::mem::take(&mut self.ck.v) {
                self.rep.violation(io, &v);
            }
        }
        if self.idx != Some(i) {
            self.prev = self.cur;
            self.idx = Some(i);
        }
        self.cur = (sym_in(io, self.i[0], self.i[1]), sym_in(io, self.i[2], self.i[3]));
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for UhsMonM {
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
