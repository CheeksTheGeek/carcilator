// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The environment and the rule checker of a Charge-Through VCONN-Powered USB Device as a Carcilator foreign module: `UsbpdCtvpd` plays the Charge-Through Source (it attaches
//! with Rp 3.0 A on one CC pin when that pin is terminated with Rd or passed through, applies VBUS after 20 ms, goes later) and the host (it supplies VCONN, and may lose it) around
//! the RTL CTVPD, and feeds `usbpd::ctvpd::CtChecker` with everything at the CTVPD's pins.
//!
//! Ports: inputs `clk`, `h_cc[1:0]`, `c1_cc[1:0]`, `c2_cc[1:0]` (0 open, 1 Rp 3.0 A, 2 Rd, 3 passed through), `vbus_pass`; outputs `c1_snk[1:0]`, `c2_snk[1:0]` (0 open, 3 Rp 3.0 A),
//! `ct_vbus[15:0]` (mV), `vconn`. Parameters: `RUN_MS`. Plusargs: `+ATT_MS` (the Source attaches, default 250), `+DET_MS` (it goes, 700), `+VC_MS` (VCONN is lost, 1000; 0 never),
//! `+PIN` (0: the Rp on CC1, 1: CC2), `+USBPD_SETTLE=ms`, `+USBPD_QUIET`. Output lines are those of `UsbpdLp`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use usbpd::cc::{MS, Ps, RpLevel, Snk};
use usbpd::ctvpd::{Cc, CtChecker, CtEv};

const PRINT_LIMIT: usize = 40;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usbpd-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usbpd-carc: instance {} has no output port `{n}`", init.instance))
}

fn cc_of(v: u64) -> Cc {
    match v & 3 {
        0 => Cc::Open,
        1 => Cc::Rp3A,
        2 => Cc::Rd,
        _ => Cc::Pass,
    }
}

pub struct UsbpdCtvpd {
    name: String,
    i_h: usize,
    i_c: [usize; 2],
    i_pass: usize,
    o_snk: [usize; 2],
    o_vbus: usize,
    o_vconn: usize,
    chk: CtChecker,
    att: Ps,
    det: Ps,
    vc: Ps,
    pin: usize,
    run_ps: Ps,
    settle_ps: Ps,
    quiet: bool,
    last: Option<([Snk; 2], u32, bool, Cc, [Cc; 2], bool)>,
    printed: usize,
    first_violation: Option<Ps>,
    reported: bool,
    saw_pass: bool,
    saw_detach: bool,
    saw_disable: bool,
}

impl Foreign for UsbpdCtvpd {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let p = |n: &str, d: u64| init.plusarg(n).and_then(|v| v.parse::<u64>().ok()).unwrap_or(d);
        UsbpdCtvpd {
            name: init.instance.to_string(),
            i_h: idx_in(init, "h_cc"),
            i_c: [idx_in(init, "c1_cc"), idx_in(init, "c2_cc")],
            i_pass: idx_in(init, "vbus_pass"),
            o_snk: [idx_out(init, "c1_snk"), idx_out(init, "c2_snk")],
            o_vbus: idx_out(init, "ct_vbus"),
            o_vconn: idx_out(init, "vconn"),
            chk: CtChecker::new(),
            att: p("ATT_MS=", 250) * MS,
            det: p("DET_MS=", 700) * MS,
            vc: p("VC_MS=", 1000) * MS,
            pin: p("PIN=", 0) as usize,
            run_ps: p("RUN_MS=", init.param_int("RUN_MS").unwrap_or(1200) as u64) * MS,
            settle_ps: p("USBPD_SETTLE=", 1500) * MS,
            quiet: init.test_plusarg("USBPD_QUIET"),
            last: None,
            printed: 0,
            first_violation: None,
            reported: false,
            saw_pass: false,
            saw_detach: false,
            saw_disable: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_snk[0], 0);
        io.set_output(self.o_snk[1], 0);
        io.set_output(self.o_vbus, 0);
        io.set_output(self.o_vconn, 1);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        let rd = |io: &Io<'_>, i: usize| if io.input_has_x(i) { 0 } else { io.input_u64(i) };
        let host = cc_of(rd(io, self.i_h));
        let ct = [cc_of(rd(io, self.i_c[0])), cc_of(rd(io, self.i_c[1]))];
        let pass = rd(io, self.i_pass) & 1 != 0;
        // the environment: the Source attaches while the pin it uses is terminated with Rd or passed through
        let src = t >= self.att && t < self.det;
        let mut snk = [Snk::Open; 2];
        if src && matches!(ct[self.pin], Cc::Rd | Cc::Pass) {
            snk[self.pin] = Snk::Rp(RpLevel::A30);
        }
        let vbus = if src && t >= self.att + 20 * MS { 5000 } else { 0 };
        let vconn = self.vc == 0 || t < self.vc;
        io.set_output(self.o_snk[0], if matches!(snk[0], Snk::Open) { 0 } else { 3 });
        io.set_output(self.o_snk[1], if matches!(snk[1], Snk::Open) { 0 } else { 3 });
        io.set_output(self.o_vbus, u64::from(vbus));
        io.set_output(self.o_vconn, u64::from(vconn));
        // the events for the checker: what changed
        let cur = (snk, vbus, vconn, host, ct, pass);
        match self.last {
            None => {
                for p in 0..2 {
                    self.chk.event(&CtEv::Snk { t, pin: p, snk: snk[p] });
                }
                self.chk.event(&CtEv::Vbus { t, mv: vbus });
                self.chk.event(&CtEv::Vconn { t, on: vconn });
                self.chk.event(&CtEv::Host { t, cc: host });
                for p in 0..2 {
                    self.chk.event(&CtEv::Ct { t, pin: p, cc: ct[p] });
                }
                self.chk.event(&CtEv::Pass { t, on: pass });
            }
            Some(l) => {
                for p in 0..2 {
                    if l.0[p] != snk[p] {
                        self.chk.event(&CtEv::Snk { t, pin: p, snk: snk[p] });
                    }
                }
                if l.1 != vbus {
                    self.chk.event(&CtEv::Vbus { t, mv: vbus });
                }
                if l.2 != vconn {
                    self.chk.event(&CtEv::Vconn { t, on: vconn });
                }
                if l.3 != host {
                    self.chk.event(&CtEv::Host { t, cc: host });
                }
                for p in 0..2 {
                    if l.4[p] != ct[p] {
                        self.chk.event(&CtEv::Ct { t, pin: p, cc: ct[p] });
                    }
                }
                if l.5 != pass {
                    self.chk.event(&CtEv::Pass { t, on: pass });
                }
            }
        }
        self.saw_pass |= host == Cc::Pass && pass;
        self.saw_detach |= self.saw_pass && host == Cc::Rp3A;
        self.saw_disable |= !vconn && host == Cc::Open && ct == [Cc::Open; 2];
        self.last = Some(cur);
        self.report(t, io);
    }
}

impl UsbpdCtvpd {
    fn report(&mut self, t: Ps, io: &mut Io<'_>) {
        if !self.chk.viol.is_empty() && self.first_violation.is_none() {
            self.first_violation = Some(t);
        }
        while self.printed < self.chk.viol.len() {
            if !self.quiet && self.printed < PRINT_LIMIT {
                io.print(&format!("USBPD VIOLATION [{}] {}\n", self.name, self.chk.viol[self.printed]));
            }
            self.printed += 1;
        }
        if self.reported {
            return;
        }
        let end = t >= self.run_ps;
        let settled = self.first_violation.is_some_and(|f| t > f + self.settle_ps);
        if !(end || settled) {
            return;
        }
        self.reported = true;
        self.chk.finish(t);
        let nl = self.chk.viol.len();
        for v in &self.chk.viol[self.printed.min(nl)..] {
            io.print(&format!("USBPD VIOLATION [{}] {v}\n", self.name));
        }
        let mut ids: Vec<&str> = self.chk.viol.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        if nl > 0 {
            io.print(&format!("USBPD E2E FAIL [{}]: rule violations {nl}\n", self.name));
        } else {
            io.print(&format!("USBPD E2E PASS [{}] attached={} detached={} disabled={}\n", self.name, u8::from(self.saw_pass), u8::from(self.saw_detach), u8::from(self.saw_disable)));
        }
        io.print(&format!("USBPD RULES [{}] {}\n", self.name, ids.join(" ")));
        io.finish();
    }
}
