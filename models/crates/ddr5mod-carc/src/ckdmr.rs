// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `ckd_dev` / `ckd_mon` (DDR5CKD01, JESD82-531B) and `mr_chk` (the MRDIMM configuration limits of JESD82-542 / 543).
//!
//! `ckd_dev`: inputs `dck0a dck1a dck0b dck1b drst_n sb_seq sb_rw sb_op` (a change of `sb_seq` is one control-word write), outputs `q_val[3:0]`
//! `q_unk[3:0]` (the four QCK as value / unknown planes; the testbench turns unknown bits into `x`); plusarg `+CKD_FAULT=<name>`.
//! `ckd_mon`: the same inputs plus `qck[3:0]` (four-state) and `chk` (a toggle = judge now, with every input and output settled); output `viol`.
//! `mr_chk`: inputs `dck mode[1:0] hs spd[3:0] gen[1:0]`; it measures the DCK period at the rising edges and judges the configuration with
//! `ddr5mod::mrdimm::check_period` (each rule once per configuration); output `viol`.

use crate::{Report, idx_in, idx_out, param, plane, raw, time_ps};
use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5::Bits;
use ddr5mod::ckd::{Ckd, CkdFault, CkdIn, CkdMon};
use ddr5mod::mrdimm::{self, Mode, Mrcd};

struct CkdPorts {
    dck: [usize; 4],
    drst: usize,
    sb_seq: usize,
    sb_rw: usize,
    sb_op: usize,
}

fn ckd_ports(init: &Init<'_>) -> CkdPorts {
    CkdPorts {
        dck: [idx_in(init, "dck0a"), idx_in(init, "dck1a"), idx_in(init, "dck0b"), idx_in(init, "dck1b")],
        drst: idx_in(init, "drst_n"),
        sb_seq: idx_in(init, "sb_seq"),
        sb_rw: idx_in(init, "sb_rw"),
        sb_op: idx_in(init, "sb_op"),
    }
}

fn ckd_in(io: &Io<'_>, p: &CkdPorts) -> CkdIn {
    CkdIn { dck: [plane(io, p.dck[0]), plane(io, p.dck[1]), plane(io, p.dck[2]), plane(io, p.dck[3])], drst_n: plane(io, p.drst) }
}

pub struct CkdDev {
    c: Ckd,
    p: CkdPorts,
    o: [usize; 2],
    unit_fs: u64,
    rep: Report,
    last_seq: u64,
}

impl Foreign for CkdDev {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut c = Ckd::new(param(init, "TCK_PS", 416));
        if let Some(f) = init.plusarg("CKD_FAULT=") {
            c.fault = Some(CkdFault::ALL.iter().find(|x| x.1 == f).unwrap_or_else(|| panic!("ckd {}: +CKD_FAULT={f}: no such defect", init.instance)).0);
        }
        CkdDev { c, p: ckd_ports(init), o: [idx_out(init, "q_val"), idx_out(init, "q_unk")], unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64, rep: Report::new(init), last_seq: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o[0], 0);
        io.set_output(self.o[1], 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let seq = raw(io, self.p.sb_seq);
        if seq != self.last_seq {
            self.last_seq = seq;
            self.c.sb_write(t, raw(io, self.p.sb_rw) as u8, raw(io, self.p.sb_op) as u8);
        }
        let q = self.c.eval(t, &ckd_in(io, &self.p));
        for f in self.c.take_findings() {
            self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
        }
        let (mut v, mut u) = (0u64, 0u64);
        for (i, b) in q.iter().enumerate() {
            v |= u64::from(b.val & 1) << i;
            u |= u64::from(b.unk & 1) << i;
        }
        io.set_output(self.o[0], v);
        io.set_output(self.o[1], u);
    }
}

impl Drop for CkdDev {
    fn drop(&mut self) {
        println!("MOD SUMMARY [{}] violations={} checks=0", self.rep.name, self.rep.total);
    }
}

pub struct CkdMonitor {
    m: CkdMon,
    p: CkdPorts,
    qck: usize,
    chk: usize,
    o_viol: usize,
    unit_fs: u64,
    rep: Report,
    last_seq: u64,
    last_chk: Option<bool>,
}

impl Foreign for CkdMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        CkdMonitor {
            m: CkdMon::new(),
            p: ckd_ports(init),
            qck: idx_in(init, "qck"),
            chk: idx_in(init, "chk"),
            o_viol: idx_out(init, "viol"),
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            rep: Report::new(init),
            last_seq: 0,
            last_chk: None,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let seq = raw(io, self.p.sb_seq);
        if seq != self.last_seq {
            self.last_seq = seq;
            self.m.sb_write(t, raw(io, self.p.sb_rw) as u8, raw(io, self.p.sb_op) as u8);
        }
        let p = ckd_in(io, &self.p);
        self.m.input(t, &p);
        let chk = plane(io, self.chk).val & 1 != 0;
        if self.last_chk.is_some_and(|c| c != chk) {
            let q = plane(io, self.qck);
            let outs = [0, 1, 2, 3].map(|i| Bits::new((q.val >> i) & 1, (q.unk >> i) & 1));
            self.m.check(t, &p, &outs);
            for f in std::mem::take(&mut self.m.findings) {
                self.rep.found(io, f.rule.id(), f.t_ps, &f.msg);
            }
        }
        self.last_chk = Some(chk);
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for CkdMonitor {
    fn drop(&mut self) {
        println!("MOD SUMMARY [{}] violations={} checks={}", self.rep.name, self.rep.total, self.m.checks);
    }
}

pub struct MrCheck {
    p: [usize; 6],
    o_viol: usize,
    unit_fs: u64,
    rep: Report,
    prev: bool,
    last_rise: Option<i64>,
    reported: Vec<&'static str>,
    n: u64,
}

impl Foreign for MrCheck {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        MrCheck {
            p: [idx_in(init, "dck"), idx_in(init, "mode"), idx_in(init, "hs"), idx_in(init, "spd"), idx_in(init, "gen"), idx_in(init, "drst_n")],
            o_viol: idx_out(init, "viol"),
            unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64,
            rep: Report::new(init),
            prev: false,
            last_rise: None,
            reported: Vec::new(),
            n: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = time_ps(io, self.unit_fs);
        let dck = plane(io, self.p[0]).val & 1 != 0;
        if dck && !self.prev {
            if let Some(last) = self.last_rise {
                let per = t - last;
                let g = if raw(io, self.p[4]) == 3 { Mrcd::R03 } else { Mrcd::R02 };
                let m = match raw(io, self.p[1]) {
                    0 => Mode::Rank1N,
                    1 => Mode::Mux1N,
                    _ => Mode::Mux2N,
                };
                self.n += 1;
                for r in mrdimm::check_period(g, m, per, raw(io, self.p[2]) != 0, raw(io, self.p[3]) as u8) {
                    if !self.reported.contains(&r.id()) {
                        self.reported.push(r.id());
                        self.rep.found(io, r.id(), t, &format!("DCK period {per} ps, {g:?} {m:?} high-speed {} SPD byte 3 low nibble {}", raw(io, self.p[2]), raw(io, self.p[3])));
                    }
                }
            }
            self.last_rise = Some(t);
        }
        self.prev = dck;
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for MrCheck {
    fn drop(&mut self) {
        println!("MOD SUMMARY [{}] violations={} checks={}", self.rep.name, self.rep.total, self.n);
    }
}
