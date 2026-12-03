// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband bus at pin level (JESD403-1C, `ddr5mod::i3c`): `sb_dev` (a target engine around the SPD5118 hub, the PMIC or the TS5111),
//! `sb_host` (the controller engine playing one scenario of `ddr5mod::i3c::scen`) and `sb_mon` (the pin monitor).
//!
//! The bus is built in the testbench from the drives: SCL is the controller's; SDA is low when any agent pulls low (`oe` and not `o`),
//! contention is a push-pull high (`oe` and `o`) against a low. Every module is combinational and gets a `wake` clock; the testbench runs
//! it at 1 ns while the controller is busy (`sb_host.fast`) and at 1 us otherwise. Scenario: `+SB_SCEN=<key>:<neg|clean>`.
//!
//! `sb_dev` ports: `wake scl sda stim[15:0]` -> `sda_oe sda_o pins[7:0]`; parameters `KIND` (0 hub, 1 PMIC, 2 TS5111 with SA low, 3 TS5111 with SA
//! high), `HID`; `stim` / `pins` are the PMIC's VIN_Bulk / over-voltage / PWR_GOOD pins and outputs and the TS5111's sensed temperature.
//! `sb_host`: `wake scl sda ext[7:0]` -> `scl_o sda_oe sda_o stim[15:0] fast done viol` (`ext` is sampled by the scenario's probes). `sb_mon`: `wake scl sda h_oe h_o d_oe d_o` -> `viol`.

use crate::{Report, idx_in, idx_out, param, plane, time_ps};
use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5mod::i3c::ctl::Ctl;
use ddr5mod::i3c::mon::I3cMon;
use ddr5mod::i3c::scen::{self, Scen};
use ddr5mod::i3c::tgt::Tgt;
use ddr5mod::i3c::{Drv, Pins};
use ddr5mod::pmic::Pmic;
use ddr5mod::spd5118::Hub;
use ddr5mod::ts5111::Ts5111;

/// The wake grid of the testbench in its fine mode (ps).
const Q: i64 = 1000;

/// A line level; an unknown value reads as 1 (a released line is pulled up).
fn level(io: &Io<'_>, i: usize) -> bool {
    let b = plane(io, i);
    b.unk & 1 != 0 || b.val & 1 != 0
}

fn scenario(init: &Init<'_>) -> Scen {
    scenario_q(init, Q)
}

fn scenario_q(init: &Init<'_>, q: i64) -> Scen {
    // the module testbenches run the bring-up scenario unless told otherwise
    let v = init.plusarg("SB_SCEN=").unwrap_or("MOD:clean");
    let (key, kind) = v.split_once(':').unwrap_or((v, "clean"));
    scen::build(key, kind == "neg", q)
}

enum Dev {
    Hub(Box<Tgt<Hub>>),
    Pmic(Box<Tgt<Pmic>>),
    Ts(Box<Tgt<Ts5111>>),
}

impl Dev {
    fn eval(&mut self, t: i64, p: Pins) -> Drv {
        match self {
            Dev::Hub(x) => x.eval(t, p),
            Dev::Pmic(x) => x.eval(t, p),
            Dev::Ts(x) => x.eval(t, p),
        }
    }
    fn stim(&mut self, t: i64, v: u64) {
        match self {
            Dev::Hub(x) => x.stim(t, v),
            Dev::Pmic(x) => x.stim(t, v),
            Dev::Ts(x) => x.stim(t, v),
        }
    }
    fn pins(&self, t: i64) -> u64 {
        match self {
            Dev::Hub(x) => x.pins(t),
            Dev::Pmic(x) => x.pins(t),
            Dev::Ts(x) => x.pins(t),
        }
    }
    fn findings(&mut self) -> Vec<(&'static str, i64, String)> {
        match self {
            Dev::Hub(x) => x.take_findings(),
            Dev::Pmic(x) => x.take_findings(),
            Dev::Ts(x) => x.take_findings(),
        }
    }
}

pub struct SbTarget {
    dev: Dev,
    unit_fs: u64,
    rep: Report,
    ports: [usize; 7],
}

impl Foreign for SbTarget {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let s = scenario(init);
        let dev = match param(init, "KIND", 0) {
            0 => {
                let mut hub = Hub::new(param(init, "HID", 0) as u8);
                if let Some(mt) = s.spd {
                    let img = match init.plusarg("MOD_SPD_FAULT=") {
                        Some(id) => ddr5mod::spd5::negative(ddr5mod::spd5::SpdRule::from_id(id).unwrap_or_else(|| panic!("{}: +MOD_SPD_FAULT={id}: no such rule", init.instance)), mt)
                            .unwrap_or_else(|| panic!("{}: {id} has no negative image", init.instance)),
                        None => ddr5mod::spd5::Spd5::reference(mt).0,
                    };
                    hub = hub.with_nvm(&img);
                }
                hub.fault = s.hub_fault;
                if let Some(t) = s.hub_temp {
                    hub.set_temp_c(t);
                }
                let mut t = Tgt::new(hub);
                t.fault = s.fault;
                Dev::Hub(Box::new(t))
            }
            1 => {
                let mut p = Pmic::new(s.pmic_kind, 7);
                p.fault = s.pmic_fault;
                if !s.key.starts_with("PMIC") {
                    p.vin_stable(0);
                }
                Dev::Pmic(Box::new(Tgt::new(p)))
            }
            k => {
                let mut t = Ts5111::new(k == 3);
                t.powered_at = 0;
                if k == 2 {
                    t.fault = s.ts_fault;
                }
                Dev::Ts(Box::new(Tgt::new(t)))
            }
        };
        SbTarget {
            dev,
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            rep: Report::new(init),
            ports: [
                idx_in(init, "wake"),
                idx_in(init, "scl"),
                idx_in(init, "sda"),
                idx_out(init, "sda_oe"),
                idx_out(init, "sda_o"),
                idx_in(init, "stim"),
                idx_out(init, "pins"),
            ],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.ports[3], 0);
        io.set_output(self.ports[4], 1);
        io.set_output(self.ports[6], 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs) as i64;
        let b = plane(io, self.ports[5]);
        self.dev.stim(t, u64::from(b.val & !b.unk));
        let d = self.dev.eval(t, Pins { scl: level(io, self.ports[1]), sda: level(io, self.ports[2]) });
        for (id, tt, msg) in self.dev.findings() {
            self.rep.found(io, id, tt, &msg);
        }
        io.set_output(self.ports[3], u64::from(d.oe));
        io.set_output(self.ports[4], u64::from(d.v));
        io.set_output(self.ports[6], self.dev.pins(t));
    }
}

pub struct SbController {
    ctl: Ctl,
    scen: Scen,
    rep: Report,
    unit_fs: u64,
    started: bool,
    judged: bool,
    done_t: Option<i64>,
    ports: [usize; 11],
}

impl Foreign for SbController {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        // `Q_PS`: the wake grid of the testbench in its fine mode (1000 ps; the module testbenches run at 10000 ps)
        let q = param(init, "Q_PS", Q);
        let s = scenario_q(init, q);
        SbController {
            ctl: Ctl::new(s.timing, q),
            scen: s,
            rep: Report::new(init),
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            started: false,
            judged: false,
            done_t: None,
            ports: [
                idx_in(init, "wake"),
                idx_in(init, "scl"),
                idx_in(init, "sda"),
                idx_in(init, "ext"),
                idx_out(init, "stim"),
                idx_out(init, "scl_o"),
                idx_out(init, "sda_oe"),
                idx_out(init, "sda_o"),
                idx_out(init, "fast"),
                idx_out(init, "done"),
                idx_out(init, "viol"),
            ],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for (i, v) in [(4, 0), (5, 1), (6, 0), (7, 1), (8, 0), (9, 0), (10, 0)] {
            io.set_output(self.ports[i], v);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs) as i64;
        if !self.started {
            self.started = true;
            self.ctl.extend(self.scen.ops.clone());
            io.print(&format!("MOD DEVICE [{}] sideband scenario {}:{} ({} operations)\n", self.rep.name, self.scen.key, if self.scen.neg { "neg" } else { "clean" }, self.scen.ops.len()));
        }
        let b = plane(io, self.ports[3]);
        self.ctl.set_ext(u64::from(b.val & !b.unk));
        let (scl, d) = self.ctl.eval(t, Pins { scl: level(io, self.ports[1]), sda: level(io, self.ports[2]) });
        if self.ctl.done && self.ctl.pending() == 0 && !self.judged {
            self.judged = true;
            self.done_t = Some(t + 20_000_000);
            let res: Vec<_> = self.ctl.res.iter().map(|r| r.1.clone()).collect();
            for (id, msg) in scen::judge(&self.scen, &res) {
                self.rep.found(io, id, t, &msg);
            }
        }
        io.set_output(self.ports[4], self.ctl.stim);
        io.set_output(self.ports[5], u64::from(scl));
        io.set_output(self.ports[6], u64::from(d.oe));
        io.set_output(self.ports[7], u64::from(d.v));
        io.set_output(self.ports[8], u64::from(self.ctl.fast(t)));
        io.set_output(self.ports[9], u64::from(self.done_t.is_some_and(|x| t >= x)));
        io.set_output(self.ports[10], self.rep.total);
    }
}

pub struct SbMonitor {
    m: I3cMon,
    rep: Report,
    unit_fs: u64,
    injected: Option<&'static str>,
    ports: [usize; 8],
}

impl Foreign for SbMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let s = scenario(init);
        SbMonitor {
            m: I3cMon::new(),
            rep: Report::new(init),
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            injected: s.injected.map(|r| r.id()),
            ports: [
                idx_in(init, "wake"),
                idx_in(init, "scl"),
                idx_in(init, "sda"),
                idx_in(init, "h_oe"),
                idx_in(init, "h_o"),
                idx_in(init, "d_oe"),
                idx_in(init, "d_o"),
                idx_out(init, "viol"),
            ],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.ports[7], 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs) as i64;
        let (scl, sda) = (level(io, self.ports[1]), level(io, self.ports[2]));
        let drv = |oe: usize, o: usize| Drv { oe: plane(io, oe).val & 1 != 0 && plane(io, oe).unk & 1 == 0, v: level(io, o) };
        let (h, d) = (drv(self.ports[3], self.ports[4]), drv(self.ports[5], self.ports[6]));
        self.m.observe(t, scl, sda, h, d);
        for f in self.m.take_findings() {
            if Some(f.rule.id()) == self.injected {
                io.print(&format!("MOD NOTE [{}] {} t={}ps: injected by the scenario: {}\n", self.rep.name, f.rule.id(), f.t_ps, f.msg));
            } else {
                self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
            }
        }
        io.set_output(self.ports[7], self.rep.total);
    }
}

impl Drop for SbMonitor {
    fn drop(&mut self) {
        println!("MOD SUMMARY [{}] violations={} checks={}", self.rep.name, self.rep.total, self.m.checks());
    }
}
