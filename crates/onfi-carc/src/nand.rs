// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `OnfiNand` (the target) and `OnfiMon` (the checker) as foreign modules.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use onfi::cfg::{Cfg, DevFault};
use onfi::checker::{Checker, ChkCfg};
use onfi::device::Device;
use onfi::pins::{PinsIn, PinsOut};
use onfi::spec::Iface;
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn fault_of(name: &str) -> DevFault {
    match name {
        "twb" => DevFault::TwbLate,
        "trea" => DevFault::TreaLate,
        "trhz" => DevFault::TrhzLate,
        "tchz" => DevFault::TchzLate,
        "tfeat" => DevFault::TfeatLate,
        "trst" => DevFault::TrstLate,
        "tzq" => DevFault::TzqLate,
        "trloh" => DevFault::TrlohEarly,
        "rdy" => DevFault::RdyStuck,
        "tdqsd" => DevFault::TdqsdLate,
        "tdqsre" => DevFault::TdqsreLate,
        "tdqsck" => DevFault::TdqsckLate,
        "tdqsq" => DevFault::TdqsqLate,
        "tqh" => DevFault::TqhEarly,
        "tdqshz" => DevFault::TdqshzLate,
        _ => DevFault::None,
    }
}

struct BusIn {
    wake: usize,
    ce_n: usize,
    cle: usize,
    ale: usize,
    we_n: usize,
    re_n: usize,
    wp_n: usize,
    dq: usize,
    dqs: usize,
    h_dq_oe: usize,
    h_dqs_oe: usize,
}

impl BusIn {
    fn new(init: &Init<'_>) -> BusIn {
        BusIn {
            wake: idx_in(init, "wake"),
            ce_n: idx_in(init, "ce_n"),
            cle: idx_in(init, "cle"),
            ale: idx_in(init, "ale"),
            we_n: idx_in(init, "we_n"),
            re_n: idx_in(init, "re_n"),
            wp_n: idx_in(init, "wp_n"),
            dq: idx_in(init, "dq"),
            dqs: idx_in(init, "dqs"),
            h_dq_oe: idx_in(init, "h_dq_oe"),
            h_dqs_oe: idx_in(init, "h_dqs_oe"),
        }
    }

    /// Pins as the model sees them; an unknown control pin sets its `ctl_x` bit (reads as released: high), unknown DQ bits as 0 / X.
    fn read(&self, io: &Io<'_>) -> PinsIn {
        let mut p = PinsIn::default();
        let mut x = 0u8;
        let mut lv = |i: usize, bitn: u8, dflt: bool| -> bool {
            if io.input_has_x(i) {
                x |= 1 << bitn;
                dflt
            } else {
                io.input_u64(i) & 1 != 0
            }
        };
        p.ce_n = lv(self.ce_n, 0, true);
        p.cle = lv(self.cle, 1, false);
        p.ale = lv(self.ale, 2, false);
        p.we_n = lv(self.we_n, 3, true);
        p.re_n = lv(self.re_n, 4, true);
        p.wp_n = lv(self.wp_n, 5, true);
        p.ctl_x = x;
        p.dq = (io.input_u64(self.dq) & 0xFF) as u8;
        p.dq_x = if io.input_has_x(self.dq) { 0xFF } else { 0 };
        p.dqs = bit(io, self.dqs, true);
        p.dqs_x = io.input_has_x(self.dqs);
        p.host_dq_oe = bit(io, self.h_dq_oe, false);
        p.host_dqs_oe = bit(io, self.h_dqs_oe, false);
        p
    }
}

pub struct OnfiNand {
    dev: Device,
    tb: TimeBase,
    bus: BusIn,
    o_dq: usize,
    o_dq_oe: usize,
    o_dqs: usize,
    o_dqs_oe: usize,
    o_rb: usize,
    o_wake: usize,
}

impl Foreign for OnfiNand {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = Cfg::new();
        if let Some(f) = init.plusarg("ONFI_DEV_FAULT=") {
            cfg.fault = fault_of(f);
        }
        cfg.fault_ps = param(init, "FAULT_PS", 5000) as u64;
        if param(init, "VCCQ_1V2", 0) != 0 {
            cfg.power_up = Iface::NvDdr3;
        }
        let mut dev = Device::new(cfg);
        // the host clock period of the run (NV-DDR output windows are relative to it, like the checker's)
        let hp = param(init, "HOST_PERIOD_PS", 0);
        if hp > 0 {
            dev.host_period = Some(hp as u64);
        }
        OnfiNand {
            dev,
            tb: TimeBase::new(init),
            bus: BusIn::new(init),
            o_dq: idx_out(init, "dq_o"),
            o_dq_oe: idx_out(init, "dq_oe"),
            o_dqs: idx_out(init, "dqs_o"),
            o_dqs_oe: idx_out(init, "dqs_oe"),
            o_rb: idx_out(init, "rb_n"),
            o_wake: idx_out(init, "wake_at"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_dq, 0);
        io.set_output(self.o_dq_oe, 0);
        io.set_output(self.o_dqs, 1);
        io.set_output(self.o_dqs_oe, 0);
        io.set_output(self.o_rb, 1);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.bus.wake, false);
        self.tb.guard(io, "ONFI nand", w);
        let t = self.tb.ps(io);
        let pins = self.bus.read(io);
        let o: PinsOut = self.dev.eval(t, &pins);
        io.set_output_planes(self.o_dq, &[u64::from(o.dq)], &[u64::from(o.dq_x)]);
        io.set_output(self.o_dq_oe, u64::from(o.dq_oe));
        io.set_output(self.o_dqs, u64::from(o.dqs));
        io.set_output(self.o_dqs_oe, u64::from(o.dqs_oe));
        io.set_output(self.o_rb, u64::from(o.rb_n));
        // exact wake: the testbench changes `kick` at this time (the device's own next output event)
        io.set_output(self.o_wake, self.dev.wake(t).unwrap_or(0));
    }
}

pub struct OnfiMon {
    ck: Checker,
    rep: Reporter,
    tb: TimeBase,
    bus: BusIn,
    d_dq_oe: usize,
    d_dq_x: usize,
    d_dqs_oe: usize,
    d_rb: usize,
    o_viol: usize,
    o_wake: usize,
    done: bool,
}

impl Foreign for OnfiMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = ChkCfg::default();
        let hp = param(init, "HOST_PERIOD_PS", 0);
        if hp > 0 {
            cfg.host_period = Some(hp as u64);
        }
        cfg.tccs = param(init, "TCCS_PS", 500_000) as u64;
        if param(init, "VCCQ_1V2", 0) != 0 {
            cfg.iface = Iface::NvDdr3;
        }
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        OnfiMon {
            ck: Checker::new(cfg),
            rep: Reporter::new("ONFI", init),
            tb: TimeBase::new(init),
            bus: BusIn::new(init),
            d_dq_oe: idx_in(init, "d_dq_oe"),
            d_dq_x: idx_in(init, "d_dq_x"),
            d_dqs_oe: idx_in(init, "d_dqs_oe"),
            d_rb: idx_in(init, "d_rb_n"),
            o_viol: idx_out(init, "viol"),
            o_wake: idx_out(init, "wake_at"),
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_wake, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.bus.wake, false);
        self.tb.guard(io, "ONFI monitor", w);
        if io.input_has_x(self.bus.ce_n) || io.input_has_x(self.d_rb) {
            // before the drivers' time-0 outputs are applied the lines are unknown: not an observation
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let t = self.tb.ps(io);
        let p = self.bus.read(io);
        let o = PinsOut {
            dq: p.dq,
            dq_x: (io.input_u64(self.d_dq_x) & 0xFF) as u8,
            dq_oe: bit(io, self.d_dq_oe, false),
            dqs: p.dqs,
            dqs_x: p.dqs_x,
            dqs_oe: bit(io, self.d_dqs_oe, false),
            rb_n: bit(io, self.d_rb, true),
        };
        self.ck.eval(t, &p, &o);
        for v in self.ck.take_violations() {
            self.rep.violation(io, &v);
        }
        io.set_output(self.o_viol, self.rep.total);
        // a deadline is judged one ps after it: an output that arrives exactly at the deadline (the limit) is processed first, by the
        // input change it causes, so that the arrival check judges it and the deadline does not report a missing edge
        io.set_output(self.o_wake, self.ck.wake(t).map_or(0, |w| w + 1));
    }
}

impl Drop for OnfiMon {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("ONFI VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
