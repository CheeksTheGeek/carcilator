// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Shared by the Carcilator foreign modules of the Agilex EMIF shells (included with `include!` into ddr4-mig-carc and ddr5-mc-carc, which provide `Init`, `Io`,
// `AtomicU64`, `Ordering`): the user-port pins <-> `AxiIn` / `AxiOut`, the port monitor with its report lines.
// Plusargs: +AGX_FAULT=<n> (shell fault, agilex_emif::Fault::ALL, 1-based), +AGX_ALLOW=<rule suffix,...> (directed scenarios that drive a master-rule violation on
// purpose, e.g. BTYPE-1), +AGX_QUIET. Parameters: FAMILY (5 = Agilex 5, 7 = Agilex 7 M-Series), NARROW (Agilex 5 Table 12), TCK_PS, DFI_RATIO.
// Output: `AGX: VIOLATION <id> [instance] t=<ps> ...` per violation, at the end `AGX: PASS|FAIL (n violations)`, `AGX RULES: <ids hit>`, `AGX STATS ...`.

use agilex_emif::chk::{Monitor, Snap};
use agilex_emif::{AxiIn, AxiOut, BEAT, Cfg, Family, Fault, Rule};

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

pub struct AxiPins {
    awvalid: usize,
    awid: usize,
    awaddr: usize,
    awlen: usize,
    awsize: usize,
    awburst: usize,
    awlock: usize,
    awqos: usize,
    awuser: usize,
    wvalid: usize,
    wdata: usize,
    wstrb: usize,
    wlast: usize,
    bready: usize,
    arvalid: usize,
    arid: usize,
    araddr: usize,
    arlen: usize,
    arsize: usize,
    arburst: usize,
    arlock: usize,
    arqos: usize,
    aruser: usize,
    rready: usize,
    o_cal: usize,
    o_awready: usize,
    o_wready: usize,
    o_bvalid: usize,
    o_bid: usize,
    o_bresp: usize,
    o_arready: usize,
    o_rvalid: usize,
    o_rid: usize,
    o_rdata: usize,
    o_rresp: usize,
    o_rlast: usize,
}

impl AxiPins {
    pub fn new(init: &Init<'_>) -> AxiPins {
        let i = |n: &str| agx_in(init, &format!("s0_axi4_{n}"));
        let o = |n: &str| agx_out(init, &format!("s0_axi4_{n}"));
        AxiPins {
            awvalid: i("awvalid"),
            awid: i("awid"),
            awaddr: i("awaddr"),
            awlen: i("awlen"),
            awsize: i("awsize"),
            awburst: i("awburst"),
            awlock: i("awlock"),
            awqos: i("awqos"),
            awuser: i("awuser"),
            wvalid: i("wvalid"),
            wdata: i("wdata"),
            wstrb: i("wstrb"),
            wlast: i("wlast"),
            bready: i("bready"),
            arvalid: i("arvalid"),
            arid: i("arid"),
            araddr: i("araddr"),
            arlen: i("arlen"),
            arsize: i("arsize"),
            arburst: i("arburst"),
            arlock: i("arlock"),
            arqos: i("arqos"),
            aruser: i("aruser"),
            rready: i("rready"),
            o_cal: agx_out(init, "cal"),
            o_awready: o("awready"),
            o_wready: o("wready"),
            o_bvalid: o("bvalid"),
            o_bid: o("bid"),
            o_bresp: o("bresp"),
            o_arready: o("arready"),
            o_rvalid: o("rvalid"),
            o_rid: o("rid"),
            o_rdata: o("rdata"),
            o_rresp: o("rresp"),
            o_rlast: o("rlast"),
        }
    }

    pub fn read(&self, io: &Io<'_>) -> AxiIn {
        let b = |p: usize| rbits(io, p, 0, 1) == 1;
        let mut wdata = [0u8; BEAT];
        for (k, x) in wdata.iter_mut().enumerate() {
            *x = rbits(io, self.wdata, 8 * k, 8) as u8;
        }
        AxiIn {
            awvalid: b(self.awvalid),
            awid: rbits(io, self.awid, 0, 8) as u32,
            awaddr: rbits(io, self.awaddr, 0, 32),
            awlen: rbits(io, self.awlen, 0, 8) as u8,
            awsize: rbits(io, self.awsize, 0, 3) as u8,
            awburst: rbits(io, self.awburst, 0, 2) as u8,
            awlock: rbits(io, self.awlock, 0, 2) as u8,
            awqos: rbits(io, self.awqos, 0, 4) as u8,
            awuser: rbits(io, self.awuser, 0, 14) as u16,
            wvalid: b(self.wvalid),
            wdata,
            wstrb: rbits(io, self.wstrb, 0, 32) as u32,
            wlast: b(self.wlast),
            bready: b(self.bready),
            arvalid: b(self.arvalid),
            arid: rbits(io, self.arid, 0, 8) as u32,
            araddr: rbits(io, self.araddr, 0, 32),
            arlen: rbits(io, self.arlen, 0, 8) as u8,
            arsize: rbits(io, self.arsize, 0, 3) as u8,
            arburst: rbits(io, self.arburst, 0, 2) as u8,
            arlock: rbits(io, self.arlock, 0, 2) as u8,
            arqos: rbits(io, self.arqos, 0, 4) as u8,
            aruser: rbits(io, self.aruser, 0, 14) as u16,
            rready: b(self.rready),
        }
    }

    pub fn write(&self, io: &mut Io<'_>, o: &AxiOut) {
        io.set_output(self.o_cal, o.cal as u64);
        io.set_output(self.o_awready, o.awready as u64);
        io.set_output(self.o_wready, o.wready as u64);
        io.set_output(self.o_bvalid, o.bvalid as u64);
        io.set_output(self.o_bid, o.bid as u64);
        io.set_output(self.o_bresp, o.bresp as u64);
        io.set_output(self.o_arready, o.arready as u64);
        io.set_output(self.o_rvalid, o.rvalid as u64);
        io.set_output(self.o_rid, o.rid as u64);
        let mut w = [0u64; 4];
        for (k, x) in o.rdata.iter().enumerate() {
            w[k / 8] |= (*x as u64) << (8 * (k % 8));
        }
        io.set_output_planes(self.o_rdata, &w, &[]);
        io.set_output(self.o_rresp, o.rresp as u64);
        io.set_output(self.o_rlast, o.rlast as u64);
    }
}

/// The configuration of an instance from its parameters and plusargs.
pub fn agx_cfg(init: &Init<'_>) -> Cfg {
    let family = if init.param_int("FAMILY").unwrap_or(5) == 7 { Family::Agx7M } else { Family::Agx5 };
    let mut cfg = Cfg::new(family);
    cfg.narrow_read = init.plusarg("AGX_NARROW=").map_or(init.param_int("NARROW").unwrap_or(1) != 0, |s| s != "0");
    cfg.fault = init.plusarg("AGX_FAULT=").and_then(|s| s.parse::<usize>().ok()).map_or(Fault::None, Fault::from_index);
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
    family: Family,
}

impl AgxMon {
    pub fn new(init: &Init<'_>, cfg: Cfg, period_ps: u64) -> AgxMon {
        let mut mon = Monitor::new(cfg);
        if let Some(a) = init.plusarg("AGX_ALLOW=") {
            for s in a.split(',').filter(|s| !s.is_empty()) {
                let r = Rule::ALL.iter().copied().find(|r| r.applies(cfg.family) && r.id(cfg.family).ends_with(&format!("-{s}"))).unwrap_or_else(|| panic!("+AGX_ALLOW: no rule `{s}`"));
                mon.allow.push(r);
            }
        }
        AGX_LIVE.fetch_add(1, Ordering::SeqCst);
        AgxMon { mon, n: 0, period: period_ps, reported: 0, printed: 0, quiet: init.test_plusarg("AGX_QUIET"), name: init.instance.to_string(), family: cfg.family }
    }

    pub fn step(&mut self, io: &mut Io<'_>, i: &AxiIn, o: &AxiOut) {
        self.mon.step(&Snap { t_ps: self.n * self.period, i: *i, o: *o });
        self.n += 1;
        while self.reported < self.mon.violations.len() {
            let v = &self.mon.violations[self.reported];
            self.reported += 1;
            AGX_VIOL.fetch_add(1, Ordering::SeqCst);
            if !self.quiet && self.printed < 40 {
                self.printed += 1;
                io.print(&format!("AGX: VIOLATION {} [{}] t={} ps: {}\n", v.rule.id(self.family), self.name, v.t_ps, v.what));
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
                println!("AGX: VIOLATION {} [{}] t={} ps: {}", v.rule.id(self.family), self.name, v.t_ps, v.what);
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
