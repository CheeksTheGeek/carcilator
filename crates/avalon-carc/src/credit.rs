// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Avalon-ST credit interface models of `avalon::credit` as Carcilator foreign modules: [`AvcrSource`], [`AvcrSink`], [`AvcrMonitor`].
//!
//! Ports (the shell, `tools/avalon/gen_shell.py` topologies `cr_*`): Source to Sink `valid`, `data`, `sop`, `eop`, `empty` (with packets),
//! `return_credit`; Sink to Source `update`, `credit` (ceil(log2(maxCredit + 1)) bits). Clock `clk`, active-LOW `reset_n`. Parameters: `SYMBOLS`,
//! `MAX_CREDIT`, `PACKETS`, `SEED`, `GEN_SEED`, `N_PACKETS`, `LEN_LO`, `LEN_HI`, and per module `VALID_PCT` / `RETURN_PCT` (Source), `POP_PCT` /
//! `UPDATE_PCT` (Sink), `TIMEOUT` (Monitor), `FAULT` or `+CR_FAULT=n`.
//!
//! Source faults: 1 `valid` asserted with a repeated beat while the Source holds no credit (CR-1), 2 `return_credit` while it holds none (CR-4).
//! Sink faults: 3 the first `update` carries `maxCredit + 1` (CR-5, and CR-2), 4 after the first `update` and until the first beat arrives the Sink
//! sends an empty `update` (credit 0) every cycle, so the first data cycle carries an `update` while maxCredit credits are outstanding (CR-3).

use avalon::credit::{self, CrCfg, CrSnk, CrSrc, CrXf, SinkCfg, SourceCfg};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::{P, gen_cfg, param, port_in, rd, rd_bytes, rd_x, reset_n, wr, wr_bytes};

fn cr_cfg(init: &Init<'_>) -> CrCfg {
    let mut c = CrCfg::new(param(init, "SYMBOLS", 4) as usize, param(init, "MAX_CREDIT", 8) as u32);
    c.st.packets = param(init, "PACKETS", 1) != 0;
    c.timeout = param(init, "TIMEOUT", 0) as u32;
    c
}

#[derive(Clone, Default)]
struct CrPins {
    valid: P,
    data: P,
    sop: P,
    eop: P,
    empty: P,
    ret: P,
    update: P,
    credit: P,
}

impl CrPins {
    fn resolve(init: &Init<'_>) -> Self {
        let p = |n: &str| (init.input_index(n), init.output_index(n));
        CrPins { valid: p("valid"), data: p("data"), sop: p("sop"), eop: p("eop"), empty: p("empty"), ret: p("return_credit"), update: p("update"), credit: p("credit") }
    }

    fn read_src(&self, io: &Io<'_>, nb: usize) -> CrSrc {
        let (data, _) = rd_bytes(io, self.data.0, nb);
        CrSrc { beat: avalon::st::StSrc { valid: rd(io, self.valid.0) & 1 != 0, data, sop: rd(io, self.sop.0) & 1 != 0, eop: rd(io, self.eop.0) & 1 != 0, empty: rd(io, self.empty.0) as u32, ..Default::default() }, return_credit: rd(io, self.ret.0) & 1 != 0 }
    }

    fn read_snk(&self, io: &Io<'_>) -> CrSnk {
        CrSnk { update: rd(io, self.update.0) & 1 != 0, credit: rd(io, self.credit.0) as u32 }
    }

    fn drive_src(&self, io: &mut Io<'_>, m: &CrSrc, nb: usize) {
        wr(io, self.valid.1, u64::from(m.beat.valid));
        let mut d = m.beat.data.clone();
        d.resize(nb, 0);
        wr_bytes(io, self.data.1, &d);
        wr(io, self.sop.1, u64::from(m.beat.sop));
        wr(io, self.eop.1, u64::from(m.beat.eop));
        wr(io, self.empty.1, u64::from(m.beat.empty));
        wr(io, self.ret.1, u64::from(m.return_credit));
    }

    fn drive_snk(&self, io: &mut Io<'_>, k: &CrSnk) {
        wr(io, self.update.1, u64::from(k.update));
        wr(io, self.credit.1, u64::from(k.credit));
    }

    fn xflags(&self, io: &Io<'_>, m: &CrSrc, nb: usize) -> CrXf {
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        CrXf {
            valid: rd_x(io, self.valid.0),
            update: rd_x(io, self.update.0),
            return_credit: rd_x(io, self.ret.0),
            credit: rd_x(io, self.credit.0),
            payload: m.beat.valid && (any(&[self.sop.0, self.eop.0, self.empty.0]) || rd_bytes(io, self.data.0, nb).1),
        }
    }
}

fn plus_fault(init: &Init<'_>) -> i64 {
    init.plusarg("CR_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0))
}

pub struct AvcrSource {
    pins: CrPins,
    s: credit::Source,
    rst: usize,
    done: Option<usize>,
    name: String,
    reported: bool,
    fault: i64,
    n: u32,
    last: CrSrc,
    faulted: u32,
}

impl Foreign for AvcrSource {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut c = SourceCfg::new(cr_cfg(init));
        c.gen_cfg = gen_cfg(init);
        c.seed = param(init, "SEED", 1) as u64;
        c.valid_pct = param(init, "VALID_PCT", 80) as u32;
        c.return_pct = param(init, "RETURN_PCT", 3) as u32;
        AvcrSource { pins: CrPins::resolve(init), s: credit::Source::new(c), rst: port_in(init, "reset_n"), done: init.output_index("done"), name: init.instance.to_string(), reported: false, fault: plus_fault(init), n: 0, last: CrSrc::default(), faulted: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let nb = self.s.cfg.cr.st.symbols;
        self.pins.drive_src(io, &CrSrc::default(), nb);
        wr(io, self.done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.s.cfg.cr.st.symbols;
        let rn = reset_n(io, self.rst);
        let k = self.pins.read_snk(io);
        self.s.clock(rn, &k);
        let mut o = self.s.sig.clone();
        if o.beat.valid {
            self.last = o.clone();
        }
        if self.fault != 0 && rn && self.s.credits == 0 && !o.beat.valid && !o.return_credit && !self.s.done() {
            self.n += 1;
            match self.fault {
                1 if self.n.is_multiple_of(5) => {
                    o = self.last.clone();
                    o.beat.valid = true;
                    self.faulted += 1;
                }
                2 if self.n.is_multiple_of(5) => {
                    o.return_credit = true;
                    self.faulted += 1;
                }
                _ => {}
            }
        }
        self.pins.drive_src(io, &o, nb);
        let done = self.s.done();
        wr(io, self.done, u64::from(done));
        if rn && done && !self.reported {
            self.reported = true;
            io.print(&format!("AVCR-SRC {}: PASS beats={} returned={} pin_faults={}\n", self.name, self.s.sent_beats, self.s.returned, self.faulted));
        }
    }
}

pub struct AvcrSink {
    pins: CrPins,
    k: credit::Sink,
    rst: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    cycle: u64,
    max_cycles: u64,
    fault: i64,
    updates: u32,
}

impl Foreign for AvcrSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut c = SinkCfg::new(cr_cfg(init));
        c.gen_cfg = gen_cfg(init);
        c.seed = param(init, "SEED", 2) as u64;
        c.pop_pct = param(init, "POP_PCT", 50) as u32;
        c.update_pct = param(init, "UPDATE_PCT", 70) as u32;
        AvcrSink { pins: CrPins::resolve(init), k: credit::Sink::new(c), rst: port_in(init, "reset_n"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, cycle: 0, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, fault: plus_fault(init), updates: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.drive_snk(io, &CrSnk::default());
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.k.cfg.cr.st.symbols;
        let rn = reset_n(io, self.rst);
        let m = self.pins.read_src(io, nb);
        self.k.clock(rn, &m);
        let mut o = self.k.sig.clone();
        if self.fault == 3 && rn && o.update {
            self.updates += 1;
            if self.updates == 1 {
                o.credit = self.k.cfg.cr.max_credit + 1;
            }
        }
        if self.fault == 4 && rn {
            if o.update {
                self.updates += 1;
            }
            if self.updates >= 1 && self.k.received == 0 && !o.update {
                o.update = true;
                o.credit = 0;
            }
        }
        self.pins.drive_snk(io, &o);
        if !rn {
            return;
        }
        self.cycle += 1;
        let done = self.k.done();
        let failed = !self.k.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.k.errors.iter().take(10) {
                    io.print(&format!("AVCR-SNK {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AVCR-SNK {}: FAIL ({} scoreboard errors, done={done}, cycle {})\n", self.name, self.k.errors.len(), self.cycle));
            } else {
                io.print(&format!("AVCR-SNK {}: PASS packets={} beats={} max_buffered={} cycles={}\n", self.name, self.k.packets(), self.k.received, self.k.max_buffered, self.cycle));
            }
        }
    }
}

pub struct AvcrMonitor {
    pins: CrPins,
    ck: credit::Checker,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for AvcrMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        AvcrMonitor { pins: CrPins::resolve(init), ck: credit::Checker::new(cr_cfg(init)), rst: port_in(init, "reset_n"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.ck.cfg().st.symbols;
        let rn = reset_n(io, self.rst);
        let m = self.pins.read_src(io, nb);
        let k = self.pins.read_snk(io);
        let x = self.pins.xflags(io, &m, nb);
        self.ck.sample(rn, &m, &k, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!("AVCR-MON {}: CLEAN beats={} updates={} credits_granted={} returned={} max_outstanding={} starved_cycles={} samples={}\n", self.name, st.beats, st.updates, st.credits_granted, st.returned, st.max_outstanding, st.starved_cycles, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AVCR-MON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}
