// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `db_dev` / `db_mon`: the data buffer and its monitor. Inputs `bck`, `bcs_n`, `bcom` (3), `brst_n`; outputs `po0 po1` (`pack::pack_db`);
//! the monitor also takes the delayed outputs `do0 do1`. Parameters `TCK_PS`, `TIME_UNIT_FS`; plusargs `+DB_FAULT=<name>`, `+DB_DLY=<ps>`.

use crate::pack::{pack_db, unpack_db};
use crate::{Report, idx_in, idx_out, param, plane, raw, time_ps};
use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5mod::db::{Db, DbCfg, DbFault, DbIn};
use ddr5mod::db_tb::DbMon;

struct Ports {
    bck: usize,
    bcs: usize,
    bcom: usize,
    brst: usize,
}

fn ports(init: &Init<'_>) -> Ports {
    Ports { bck: idx_in(init, "bck"), bcs: idx_in(init, "bcs_n"), bcom: idx_in(init, "bcom"), brst: idx_in(init, "brst_n") }
}

fn pins(io: &Io<'_>, p: &Ports) -> DbIn {
    DbIn { bck: plane(io, p.bck), bcs_n: plane(io, p.bcs), bcom: plane(io, p.bcom), brst_n: plane(io, p.brst) }
}

fn config(init: &Init<'_>) -> DbCfg {
    let mut c = DbCfg::new(param(init, "TCK_PS", 416));
    if let Some(f) = init.plusarg("DB_FAULT=") {
        c.fault = Some(DbFault::by_name(f).unwrap_or_else(|| panic!("db {}: +DB_FAULT={f}: no such defect", init.instance)));
    }
    c.dly_ps = init.plusarg("DB_DLY=").and_then(|s| s.parse().ok());
    c
}

pub struct DbDev {
    d: Db,
    p: Ports,
    o: [usize; 2],
    unit_fs: u64,
    rep: Report,
}

impl Foreign for DbDev {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        DbDev { d: Db::new(config(init)), p: ports(init), o: [idx_out(init, "po0"), idx_out(init, "po1")], unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64, rep: Report::new(init) }
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let out = self.d.eval(t, &pins(io, &self.p));
        for f in self.d.take_findings() {
            self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
        }
        let w = pack_db(&out);
        io.set_output(self.o[0], w[0]);
        io.set_output(self.o[1], w[1]);
    }
}

impl Drop for DbDev {
    fn drop(&mut self) {
        println!("MOD SUMMARY [{}] violations={} checks=0", self.rep.name, self.rep.total);
    }
}

pub struct DbMonitor {
    m: DbMon,
    p: Ports,
    core: [usize; 2],
    del: [usize; 2],
    o_viol: usize,
    unit_fs: u64,
    rep: Report,
}

impl Foreign for DbMonitor {
    const CLOCKED: bool = false;
    fn new(init: &Init<'_>) -> Self {
        DbMonitor {
            m: DbMon::new(config(init)),
            p: ports(init),
            core: [idx_in(init, "po0"), idx_in(init, "po1")],
            del: [idx_in(init, "do0"), idx_in(init, "do1")],
            o_viol: idx_out(init, "viol"),
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            rep: Report::new(init),
        }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let p = pins(io, &self.p);
        let core = unpack_db(&[raw(io, self.core[0]), raw(io, self.core[1])]);
        let del = unpack_db(&[raw(io, self.del[0]), raw(io, self.del[1])]);
        self.m.observe(t, &p, &core, &del);
        for f in self.m.take_findings() {
            self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for DbMonitor {
    fn drop(&mut self) {
        self.m.finish(i64::MAX / 4 - 1);
        let late = self.m.take_findings();
        for f in &late {
            println!("MOD VIOLATION [{}] {} t={}ps: {}", self.rep.name, f.rule.id(), f.t_ps, f.msg);
        }
        println!("MOD SUMMARY [{}] violations={} checks={}", self.rep.name, self.rep.total + late.len() as u64, self.m.checks());
    }
}
