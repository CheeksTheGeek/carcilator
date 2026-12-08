// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Shared by the Carcilator foreign module of the Agilex 7 F/I-Series EMIF shell (included with `include!` into ddr4-mig-carc, which provides `Init`, `Io`, `AtomicU64`,
// `Ordering`): the user-port pins <-> `AvlIn` / `AvlOut`, the port monitor with its report lines.
// Plusargs: +AGX_FAULT=<n> (shell fault, agilex_emif::avl_rules::AvlFault::ALL, 1-based), +AGX_ALLOW=<rule suffix,...> (directed scenarios that drive a master-rule violation
// on purpose), +AGX_DM=0|1 (data masking: overrides the DATA_MASK parameter), +AGX_QUIET.
// Output: `AGX: VIOLATION <id> [instance] t=<ps> ...` per violation, at the end `AGX: PASS|FAIL (n violations)`, `AGX RULES: <ids hit>`, `AGX STATS ...`: the lines of the
// Agilex 5 / 7 M-Series shells, so the same gates read them.

use agilex_emif::avl_chk::{Monitor, Snap};
use agilex_emif::avl_front::{AvlCfg, AvlIn, AvlOut};
use agilex_emif::avl_rules::{AvlFault, AvlRule};
use agilex_emif::BEAT;

static AGX_VIOL: AtomicU64 = AtomicU64::new(0);
static AGX_BEATS: AtomicU64 = AtomicU64::new(0);
static AGX_READS: AtomicU64 = AtomicU64::new(0);
static AGX_WRITES: AtomicU64 = AtomicU64::new(0);
static AGX_LIVE: AtomicU64 = AtomicU64::new(0);
static AGX_RULES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn rbits(io: &Io<'_>, i: usize, lo: usize, n: usize) -> u64 {
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let mut r = 0u64;
    for k in 0..n {
        let bit = lo + k;
        let (w, o) = (bit / 64, bit % 64);
        let val = v.get(w).copied().unwrap_or(0) >> o & 1;
        let unk = u.get(w).copied().unwrap_or(0) >> o & 1;
        r |= (val & !unk & 1) << k;
    }
    r
}

fn agx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("{}: no input `{n}`", init.instance))
}

fn agx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("{}: no output `{n}`", init.instance))
}

pub struct AvlPins {
    read: usize,
    write: usize,
    address: usize,
    writedata: usize,
    burstcount: usize,
    byteenable: usize,
    bbt: usize,
    o_cal: usize,
    o_cal_fail: usize,
    o_ready: usize,
    o_early: usize,
    o_valid: usize,
    o_data: usize,
}

impl AvlPins {
    pub fn new(init: &Init<'_>) -> AvlPins {
        AvlPins {
            read: agx_in(init, "amm_read"),
            write: agx_in(init, "amm_write"),
            address: agx_in(init, "amm_address"),
            writedata: agx_in(init, "amm_writedata"),
            burstcount: agx_in(init, "amm_burstcount"),
            byteenable: agx_in(init, "amm_byteenable"),
            bbt: agx_in(init, "amm_beginbursttransfer"),
            o_cal: agx_out(init, "cal"),
            o_cal_fail: agx_out(init, "cal_fail"),
            o_ready: agx_out(init, "amm_ready"),
            o_early: agx_out(init, "amm_early_ready"),
            o_valid: agx_out(init, "amm_readdatavalid"),
            o_data: agx_out(init, "amm_readdata"),
        }
    }

    pub fn read(&self, io: &Io<'_>) -> AvlIn {
        let mut writedata = [0u8; BEAT];
        for (k, x) in writedata.iter_mut().enumerate() {
            *x = rbits(io, self.writedata, 8 * k, 8) as u8;
        }
        AvlIn {
            read: rbits(io, self.read, 0, 1) == 1,
            write: rbits(io, self.write, 0, 1) == 1,
            address: rbits(io, self.address, 0, 27) as u32,
            writedata,
            burstcount: rbits(io, self.burstcount, 0, 7) as u8,
            byteenable: rbits(io, self.byteenable, 0, 32) as u32,
            bbt: rbits(io, self.bbt, 0, 1) == 1,
        }
    }

    pub fn write(&self, io: &mut Io<'_>, o: &AvlOut) {
        io.set_output(self.o_cal, o.cal as u64);
        io.set_output(self.o_cal_fail, o.cal_fail as u64);
        io.set_output(self.o_ready, o.ready as u64);
        io.set_output(self.o_early, o.early_ready as u64);
        io.set_output(self.o_valid, o.readdatavalid as u64);
        let mut w = [0u64; 4];
        for (k, x) in o.readdata.iter().enumerate() {
            w[k / 8] |= (*x as u64) << (8 * (k % 8));
        }
        io.set_output_planes(self.o_data, &w, &[]);
    }
}

/// The configuration of an instance from its parameters and plusargs.
pub fn avl_cfg(init: &Init<'_>) -> AvlCfg {
    let mut cfg = AvlCfg::new();
    cfg.dm = init.plusarg("AGX_DM=").map_or(init.param_int("DATA_MASK").unwrap_or(1) != 0, |s| s != "0");
    cfg.fault = init.plusarg("AGX_FAULT=").and_then(|s| s.parse::<usize>().ok()).map_or(AvlFault::None, AvlFault::from_index);
    cfg
}

pub struct AgxMon {
    pub mon: Monitor,
    n: u64,
    period: u64,
    reported: usize,
    printed: u64,
    quiet: bool,
    name: String,
}

impl AgxMon {
    pub fn new(init: &Init<'_>, cfg: AvlCfg, period_ps: u64) -> AgxMon {
        let mut mon = Monitor::new(cfg);
        if let Some(a) = init.plusarg("AGX_ALLOW=") {
            for s in a.split(',').filter(|s| !s.is_empty()) {
                let r = AvlRule::ALL.iter().copied().find(|r| r.id().ends_with(&format!("-{s}"))).unwrap_or_else(|| panic!("+AGX_ALLOW: no rule `{s}`"));
                mon.allow.push(r);
            }
        }
        AGX_LIVE.fetch_add(1, Ordering::SeqCst);
        AgxMon { mon, n: 0, period: period_ps, reported: 0, printed: 0, quiet: init.test_plusarg("AGX_QUIET"), name: init.instance.to_string() }
    }

    pub fn step(&mut self, io: &mut Io<'_>, i: &AvlIn, o: &AvlOut) {
        self.mon.step(&Snap { t_ps: self.n * self.period, i: *i, o: *o });
        self.n += 1;
        while self.reported < self.mon.violations.len() {
            let v = &self.mon.violations[self.reported];
            self.reported += 1;
            AGX_VIOL.fetch_add(1, Ordering::SeqCst);
            if !self.quiet && self.printed < 40 {
                self.printed += 1;
                io.print(&format!("AGX: VIOLATION {} [{}] t={} ps: {}\n", v.rule.id(), self.name, v.t_ps, v.what));
            }
        }
    }
}

impl Drop for AgxMon {
    fn drop(&mut self) {
        let t = self.n * self.period;
        self.mon.finish(t);
        while self.reported < self.mon.violations.len() {
            let v = &self.mon.violations[self.reported];
            self.reported += 1;
            AGX_VIOL.fetch_add(1, Ordering::SeqCst);
            if !self.quiet && self.printed < 40 {
                self.printed += 1;
                println!("AGX: VIOLATION {} [{}] t={} ps: {}", v.rule.id(), self.name, v.t_ps, v.what);
            }
        }
        AGX_BEATS.fetch_add(self.mon.beats_checked, Ordering::SeqCst);
        AGX_READS.fetch_add(self.mon.reads, Ordering::SeqCst);
        AGX_WRITES.fetch_add(self.mon.writes, Ordering::SeqCst);
        AGX_RULES.lock().unwrap().extend(self.mon.ids_hit());
        if AGX_LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            let n = AGX_VIOL.load(Ordering::SeqCst);
            let mut r = AGX_RULES.lock().unwrap().clone();
            r.sort();
            r.dedup();
            println!("AGX STATS: reads {} writes {} read beats checked {} allowed (directed) {} cycles {}", AGX_READS.load(Ordering::SeqCst), AGX_WRITES.load(Ordering::SeqCst), AGX_BEATS.load(Ordering::SeqCst), self.mon.allowed, self.n);
            println!("AGX RULES: {}", r.join(" "));
            println!("AGX: {} ({n} violations)", if n == 0 { "PASS" } else { "FAIL" });
        }
    }
}
