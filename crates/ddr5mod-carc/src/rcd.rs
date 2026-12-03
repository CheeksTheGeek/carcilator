// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `rcd_dev` and `rcd_mon`.
//!
//! `rcd_dev` ports: inputs `dck`, `drst_n`, per sub-channel `dcs_a` / `dcs_b` (2), `dca_a` / `dca_b` (7), `dpar_a` / `dpar_b`, `derr_n`, and
//! the sideband write `sb_seq` (a counter: every change is one control-word write of `sb_c`, `sb_rw`, `sb_op`); outputs `po0 po1 po2`
//! (`pack::pack_rcd`). Parameters `GEN` (0..5 = RCD01..06), `TCK_PS`, `TIME_UNIT_FS`; plusargs `+RCD_FAULT=<name>` (a device defect of
//! `RcdFault`), `+RCD_DLY=<ps>` (override of the propagation delay).
//! `rcd_mon` has the same inputs plus the delayed outputs `do0 do1 do2`; output `viol` (count so far).

use crate::pack::{pack_rcd, unpack_rcd};
use crate::{Report, idx_in, idx_out, param, plane, raw, time_ps};
use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5mod::rcd::mon::RcdMon;
use ddr5mod::rcd::{ChIn, Gen, Rcd, RcdCfg, RcdFault, RcdIn};

struct Ports {
    dck: usize,
    drst: usize,
    dcs: [usize; 2],
    dca: [usize; 2],
    dpar: [usize; 2],
    derr: usize,
    sb_seq: usize,
    sb_c: usize,
    sb_rw: usize,
    sb_op: usize,
}

fn ports(init: &Init<'_>) -> Ports {
    Ports {
        dck: idx_in(init, "dck"),
        drst: idx_in(init, "drst_n"),
        dcs: [idx_in(init, "dcs_a"), idx_in(init, "dcs_b")],
        dca: [idx_in(init, "dca_a"), idx_in(init, "dca_b")],
        dpar: [idx_in(init, "dpar_a"), idx_in(init, "dpar_b")],
        derr: idx_in(init, "derr_n"),
        sb_seq: idx_in(init, "sb_seq"),
        sb_c: idx_in(init, "sb_c"),
        sb_rw: idx_in(init, "sb_rw"),
        sb_op: idx_in(init, "sb_op"),
    }
}

fn read_pins(io: &Io<'_>, p: &Ports) -> RcdIn {
    let ch = |c: usize| ChIn { dcs_n: plane(io, p.dcs[c]), dca: plane(io, p.dca[c]), dpar: plane(io, p.dpar[c]) };
    RcdIn { dck: plane(io, p.dck), drst_n: plane(io, p.drst), ch: [ch(0), ch(1)], derror_in_n: plane(io, p.derr) }
}

fn config(init: &Init<'_>) -> RcdCfg {
    let gen_i = param(init, "GEN", 0);
    let mut cfg = RcdCfg::new(Gen::from_index(gen_i).unwrap_or_else(|| panic!("rcd: GEN {gen_i} (want 0..5)")), param(init, "TCK_PS", 416));
    if let Some(f) = init.plusarg("RCD_FAULT=") {
        cfg.fault = Some(RcdFault::by_name(f).unwrap_or_else(|| panic!("rcd {}: +RCD_FAULT={f}: no such defect", init.instance)));
    }
    cfg.dly_ps = init.plusarg("RCD_DLY=").and_then(|s| s.parse().ok());
    cfg
}

pub struct RcdDev {
    r: Rcd,
    p: Ports,
    o: [usize; 3],
    unit_fs: u64,
    rep: Report,
    last_seq: u64,
}

impl Foreign for RcdDev {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        RcdDev {
            r: Rcd::new(config(init)),
            p: ports(init),
            o: [idx_out(init, "po0"), idx_out(init, "po1"), idx_out(init, "po2")],
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            rep: Report::new(init),
            last_seq: 0,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let pins = read_pins(io, &self.p);
        let seq = raw(io, self.p.sb_seq);
        if seq != self.last_seq {
            self.last_seq = seq;
            let (c, rw, op) = (raw(io, self.p.sb_c) as usize & 1, raw(io, self.p.sb_rw) as u8, raw(io, self.p.sb_op) as u8);
            self.r.sb_write(t, c, rw, op);
        }
        let out = self.r.eval(t, &pins);
        for f in self.r.take_findings() {
            self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
        }
        let w = pack_rcd(&out);
        for (o, v) in self.o.iter().zip(w) {
            io.set_output(*o, v);
        }
    }
}

impl Drop for RcdDev {
    fn drop(&mut self) {
        println!("MOD SUMMARY [{}] violations={} checks=0", self.rep.name, self.rep.total);
    }
}

pub struct RcdMonitor {
    m: RcdMon,
    p: Ports,
    core: [usize; 3],
    del: [usize; 3],
    o_viol: usize,
    unit_fs: u64,
    rep: Report,
    last_seq: u64,
}

impl Foreign for RcdMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        RcdMonitor {
            m: RcdMon::new(config(init)),
            p: ports(init),
            core: [idx_in(init, "po0"), idx_in(init, "po1"), idx_in(init, "po2")],
            del: [idx_in(init, "do0"), idx_in(init, "do1"), idx_in(init, "do2")],
            o_viol: idx_out(init, "viol"),
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            rep: Report::new(init),
            last_seq: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let pins = read_pins(io, &self.p);
        let seq = raw(io, self.p.sb_seq);
        if seq != self.last_seq {
            self.last_seq = seq;
            let (c, rw, op) = (raw(io, self.p.sb_c) as usize & 1, raw(io, self.p.sb_rw) as u8, raw(io, self.p.sb_op) as u8);
            self.m.flush(t);
            self.m.sb_write(t, c, rw, op);
        }
        let rd = |ix: &[usize; 3]| [raw(io, ix[0]), raw(io, ix[1]), raw(io, ix[2])];
        let (core, del) = (unpack_rcd(&rd(&self.core)), unpack_rcd(&rd(&self.del)));
        self.m.observe(t, &pins, &core, &del);
        for f in self.m.take_findings() {
            self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for RcdMonitor {
    fn drop(&mut self) {
        self.m.finish(i64::MAX / 4 - 1);
        let late = self.m.take_findings();
        for f in &late {
            println!("MOD VIOLATION [{}] {} t={}ps: {}", self.rep.name, f.rule.id(), f.t_ps, f.msg);
        }
        println!("MOD SUMMARY [{}] violations={} checks={} commands={}", self.rep.name, self.rep.total + late.len() as u64, self.m.checks(), self.m.commands());
    }
}
