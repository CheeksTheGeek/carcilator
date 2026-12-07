// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules for the AHB models: [`AhbManager`], [`AhbSubordinate`], [`AhbMonitor`].
//!
//! Clocked by `aclk` (tied to `HCLK`), `aresetn` = `HRESETn`. A single-Subordinate testbench ties the bus `hready` to the Subordinate's
//! `hreadyout`; the Subordinate foreign module has inputs `hsel` (optional, default HIGH) and `hready` (bus) and drives `hreadyout`.

use amba::ahb::check::Checker;
use amba::ahb::mgr::{Manager, MgrCfg};
use amba::ahb::sub::{ErrRange, SubCfg, Subordinate};
use amba::ahb::{AhbCfg, AhbM, AhbS, AhbXf, Endian};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{param, rd, rd_bytes, rd_u128, rd_x, wr, wr_bytes, wr_u128};

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

type Pin = (Option<usize>, Option<usize>);

#[derive(Clone, Default)]
pub struct AhbPins {
    haddr: Pin,
    htrans: Pin,
    hwrite: Pin,
    hsize: Pin,
    hburst: Pin,
    hprot: Pin,
    hmastlock: Pin,
    hnonsec: Pin,
    hexcl: Pin,
    hmaster: Pin,
    hwdata: Pin,
    hwstrb: Pin,
    hauser: Pin,
    hwuser: Pin,
    hrdata: Pin,
    hready: Pin,
    hreadyout: Pin,
    hresp: Pin,
    hexokay: Pin,
    hruser: Pin,
    hbuser: Pin,
    hsel: Pin,
}

pub fn ahb_cfg(init: &Init<'_>) -> AhbCfg {
    let mut c = AhbCfg::lite(param(init, "DATA_BYTES", 4) as usize);
    c.addr_bits = param(init, "ADDR_BITS", 32) as u32;
    c.ext_mem = param(init, "EXT_MEM", 0) != 0;
    c.secure = param(init, "SECURE", 0) != 0;
    c.excl = param(init, "EXCL", 0) != 0;
    c.write_strobes = param(init, "WSTRB", 1) != 0;
    c.endian = match param(init, "ENDIAN", 0) {
        0 => Endian::Le,
        1 => Endian::Be8,
        _ => Endian::Be32,
    };
    c.hmaster_bits = param(init, "HMASTER_BITS", 0) as u32;
    c.user_req_bits = param(init, "USER_REQ", 0) as u32;
    c.user_data_bits = param(init, "USER_DATA", 0) as u32;
    c.user_resp_bits = param(init, "USER_RESP", 0) as u32;
    c
}

pub struct Ahb {
    p: AhbPins,
    pub cfg: AhbCfg,
}

impl Ahb {
    pub fn new(init: &Init<'_>, cfg: AhbCfg) -> Self {
        let q = |n: &str| (init.input_index(n), init.output_index(n));
        let p = AhbPins {
            haddr: q("haddr"),
            htrans: q("htrans"),
            hwrite: q("hwrite"),
            hsize: q("hsize"),
            hburst: q("hburst"),
            hprot: q("hprot"),
            hmastlock: q("hmastlock"),
            hnonsec: q("hnonsec"),
            hexcl: q("hexcl"),
            hmaster: q("hmaster"),
            hwdata: q("hwdata"),
            hwstrb: q("hwstrb"),
            hauser: q("hauser"),
            hwuser: q("hwuser"),
            hrdata: q("hrdata"),
            hready: q("hready"),
            hreadyout: q("hreadyout"),
            hresp: q("hresp"),
            hexokay: q("hexokay"),
            hruser: q("hruser"),
            hbuser: q("hbuser"),
            hsel: q("hsel"),
        };
        Ahb { p, cfg }
    }

    pub fn read_m(&self, io: &Io<'_>) -> AhbM {
        let p = &self.p;
        let n = self.cfg.data_bytes;
        AhbM {
            htrans: rd(io, p.htrans.0) as u8,
            haddr: rd(io, p.haddr.0),
            hwrite: rd(io, p.hwrite.0) & 1 != 0,
            hsize: rd(io, p.hsize.0) as u8,
            hburst: rd(io, p.hburst.0) as u8,
            hprot: rd(io, p.hprot.0) as u8,
            hmastlock: rd(io, p.hmastlock.0) & 1 != 0,
            hnonsec: rd(io, p.hnonsec.0) & 1 != 0,
            hexcl: rd(io, p.hexcl.0) & 1 != 0,
            hmaster: rd(io, p.hmaster.0) as u32,
            hwdata: rd_bytes(io, p.hwdata.0, n).0,
            hwstrb: if p.hwstrb.0.is_some() { rd_u128(io, p.hwstrb.0) } else { self.cfg.strb_mask() },
            hauser: rd(io, p.hauser.0),
            hwuser: rd(io, p.hwuser.0),
        }
    }

    /// The bus response as the Manager / monitor sees it (`hready` is the multiplexed HREADY).
    pub fn read_s(&self, io: &Io<'_>) -> AhbS {
        let p = &self.p;
        AhbS { hready: rd(io, p.hready.0) & 1 != 0, hresp: rd(io, p.hresp.0) & 1 != 0, hrdata: rd_bytes(io, p.hrdata.0, self.cfg.data_bytes).0, hexokay: rd(io, p.hexokay.0) & 1 != 0, hruser: rd(io, p.hruser.0), hbuser: rd(io, p.hbuser.0) }
    }

    pub fn drive_m(&self, io: &mut Io<'_>, m: &AhbM) {
        let p = &self.p;
        wr(io, p.htrans.1, u64::from(m.htrans));
        wr(io, p.haddr.1, m.haddr);
        wr(io, p.hwrite.1, u64::from(m.hwrite));
        wr(io, p.hsize.1, u64::from(m.hsize));
        wr(io, p.hburst.1, u64::from(m.hburst));
        wr(io, p.hprot.1, u64::from(m.hprot));
        wr(io, p.hmastlock.1, u64::from(m.hmastlock));
        wr(io, p.hnonsec.1, u64::from(m.hnonsec));
        wr(io, p.hexcl.1, u64::from(m.hexcl));
        wr(io, p.hmaster.1, u64::from(m.hmaster));
        wr_bytes(io, p.hwdata.1, &m.hwdata);
        wr_u128(io, p.hwstrb.1, m.hwstrb);
        wr(io, p.hauser.1, m.hauser);
        wr(io, p.hwuser.1, m.hwuser);
    }

    pub fn drive_s(&self, io: &mut Io<'_>, s: &AhbS) {
        let p = &self.p;
        wr(io, p.hreadyout.1, u64::from(s.hready));
        wr(io, p.hresp.1, u64::from(s.hresp));
        wr_bytes(io, p.hrdata.1, &s.hrdata);
        wr(io, p.hexokay.1, u64::from(s.hexokay));
        wr(io, p.hruser.1, s.hruser);
        wr(io, p.hbuser.1, s.hbuser);
    }

    fn xflags(&self, io: &Io<'_>, m: &AhbM, dp_write_lanes: Option<(usize, usize)>, rd_lanes: Option<(usize, usize)>) -> AhbXf {
        let p = &self.p;
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        let lane_x = |pin: Option<usize>, lanes: Option<(usize, usize)>| {
            let (Some(i), Some((lo, hi))) = (pin, lanes) else { return false };
            let b = io.input(i);
            let u = b.unk_plane();
            (lo..=hi).any(|l| u.get(l / 8).copied().unwrap_or(0) >> (8 * (l % 8)) & 0xff != 0)
        };
        let _ = m;
        AhbXf {
            trans: rd_x(io, p.htrans.0),
            addr: rd_x(io, p.haddr.0),
            ready: rd_x(io, p.hready.0),
            resp: rd_x(io, p.hresp.0),
            ctl: any(&[p.hburst.0, p.hsize.0, p.hwrite.0, p.hprot.0, p.hmastlock.0]),
            wdata: lane_x(p.hwdata.0, dp_write_lanes),
            rdata: lane_x(p.hrdata.0, rd_lanes),
        }
    }
}

fn err_ranges(init: &Init<'_>) -> Vec<ErrRange> {
    let (lo, hi) = (param(init, "ERR_LO", 0) as u64, param(init, "ERR_HI", 0) as u64);
    if hi <= lo {
        return Vec::new();
    }
    vec![ErrRange { lo, hi, read: param(init, "ERR_RD", 1) != 0, write: param(init, "ERR_WR", 1) != 0 }]
}

// ---- Manager

pub struct AhbManager {
    ahb: Ahb,
    mgr: Manager,
    aresetn: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    max_cycles: u64,
    cycle: u64,
}

impl Foreign for AhbManager {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = ahb_cfg(init);
        let seed = init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let mut m = if param(init, "STRESS", 0) != 0 { MgrCfg::stress(cfg.clone(), seed) } else { MgrCfg::new(cfg.clone()) };
        m.seed = seed;
        m.n_txns = init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N_TXNS", i64::from(m.n_txns)) as u32);
        m.addr_lo = param(init, "ADDR_LO", m.addr_lo as i64) as u64;
        m.addr_hi = param(init, "ADDR_HI", m.addr_hi as i64) as u64;
        m.write_pct = param(init, "WRITE_PCT", i64::from(m.write_pct)) as u32;
        m.busy_pct = param(init, "BUSY_PCT", i64::from(m.busy_pct)) as u32;
        m.early_pct = param(init, "EARLY_PCT", i64::from(m.early_pct)) as u32;
        m.cancel_pct = param(init, "CANCEL_PCT", i64::from(m.cancel_pct)) as u32;
        m.lock_pct = param(init, "LOCK_PCT", i64::from(m.lock_pct)) as u32;
        m.excl_pct = if cfg.excl { param(init, "EXCL_PCT", i64::from(m.excl_pct)) as u32 } else { 0 };
        m.expect_excl = param(init, "EXPECT_EXCL", i64::from(cfg.excl)) != 0;
        m.n_masters = param(init, "N_MASTERS", i64::from(m.n_masters)) as u32;
        m.gap_max = param(init, "GAP_MAX", i64::from(m.gap_max)) as u32;
        m.b2b_pct = param(init, "B2B_PCT", i64::from(m.b2b_pct)) as u32;
        m.max_size = param(init, "MAX_SIZE", i64::from(m.max_size)) as u8;
        m.narrow = param(init, "NARROW", i64::from(m.narrow)) != 0;
        m.junk = param(init, "JUNK", i64::from(m.junk)) != 0;
        m.mem_base = param(init, "MEM_BASE", 0) as u64;
        m.mem_size = param(init, "MEM_SIZE", 0) as u64;
        m.unmapped_pct = param(init, "UNMAPPED_PCT", 0) as u32;
        m.err = err_ranges(init);
        let (done, fail) = (init.output_index("done"), init.output_index("fail"));
        AhbManager { ahb: Ahb::new(init, cfg), mgr: Manager::new(m), aresetn: port_in(init, "aresetn"), done, fail, name: init.instance.to_string(), reported: false, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, cycle: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.ahb.drive_m(io, &AhbM { hwdata: vec![0; self.ahb.cfg.data_bytes], ..Default::default() });
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let s = self.ahb.read_s(io);
        self.mgr.clock(rn, &s);
        self.ahb.drive_m(io, &self.mgr.sig);
        if !rn {
            return;
        }
        self.cycle += 1;
        let done = self.mgr.done();
        let failed = !self.mgr.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.mgr.errors.iter().take(10) {
                    io.print(&format!("AMBA-AHB-MGR {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AMBA-AHB-MGR {}: FAIL ({} scoreboard errors, done={done}, cycle {})\n", self.name, self.mgr.errors.len(), self.cycle));
            } else {
                let st = &self.mgr.stats;
                io.print(&format!(
                    "AMBA-AHB-MGR {}: PASS writes={} reads={} bursts[S/I/W4/I4/W8/I8/W16/I16]={:?} busy={} narrow={} sparse={} errors={} cancelled={} early_changes={} locked_seqs={} excl_seqs={} (ok {}, failed {}) cycles={}\n",
                    self.name, st.writes, st.reads, st.bursts, st.busy, st.narrow, st.sparse, st.errors, st.cancelled, st.early_changes, st.locked_seqs, st.excl_seqs, st.excl_ok, st.excl_failed, self.cycle
                ));
            }
        }
    }
}

// ---- Subordinate

pub struct AhbSubordinate {
    ahb: Ahb,
    sub: Subordinate,
    aresetn: usize,
}

impl Foreign for AhbSubordinate {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = ahb_cfg(init);
        let seed = param(init, "SEED", 1) as u64;
        let mut s = if param(init, "STRESS", 0) != 0 { SubCfg::stress(cfg.clone(), seed) } else { SubCfg::new(cfg.clone()) };
        s.seed = seed;
        s.waits = (param(init, "WAITS_LO", i64::from(s.waits.0)) as u32, param(init, "WAITS_HI", i64::from(s.waits.1)) as u32);
        s.err_waits = (param(init, "ERR_WAITS_LO", i64::from(s.err_waits.0)) as u32, param(init, "ERR_WAITS_HI", i64::from(s.err_waits.1)) as u32);
        s.mem_base = param(init, "MEM_BASE", 0) as u64;
        s.mem_size = param(init, "MEM_SIZE", 0) as u64;
        s.exclusive = param(init, "EXCLUSIVE", 1) != 0;
        s.junk = param(init, "JUNK", i64::from(s.junk)) != 0;
        s.err = err_ranges(init);
        AhbSubordinate { ahb: Ahb::new(init, cfg), sub: Subordinate::new(s), aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.ahb.drive_s(io, &AhbS { hrdata: vec![0; self.ahb.cfg.data_bytes], ..Default::default() });
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m = self.ahb.read_m(io);
        let hsel = self.ahb.p.hsel.0.is_none_or(|i| io.input_u64(i) & 1 != 0);
        let hready = rd(io, self.ahb.p.hready.0) & 1 != 0;
        self.sub.clock(rn, &m, hsel, hready);
        self.ahb.drive_s(io, &self.sub.sig);
    }
}

// ---- Monitor

pub struct AhbMonitor {
    ahb: Ahb,
    ck: Checker,
    aresetn: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
    fatal: bool,
    /// the data phase in flight: (write, active lanes), for X checks of the active lanes
    dp: Option<(bool, (usize, usize))>,
}

impl Foreign for AhbMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = ahb_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        let (lo, hi) = (param(init, "REGION_LO", 0) as u64, param(init, "REGION_HI", 0) as u64);
        if hi > lo {
            cfg.regions = vec![(lo, hi)];
        }
        AhbMonitor { ahb: Ahb::new(init, cfg.clone()), ck: Checker::new(cfg), aresetn: port_in(init, "aresetn"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false, fatal: param(init, "FATAL", 0) != 0, dp: None }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        use amba::ahb::addr::lanes;
        let rn = reset_n(io, self.aresetn);
        let m = self.ahb.read_m(io);
        let s = self.ahb.read_s(io);
        let (wl, rl) = match self.dp {
            Some((true, l)) => (Some(l), None),
            Some((false, l)) => (None, Some(l)),
            None => (None, None),
        };
        let x = self.ahb.xflags(io, &m, wl, rl);
        self.ck.sample(rn, &m, &s, &x);
        // track the data phase for the next sample's X flags
        if !rn {
            self.dp = None;
        } else if s.hready {
            self.dp = if m.htrans >= amba::ahb::NONSEQ { Some((m.hwrite, lanes(m.haddr, m.hsize, self.ahb.cfg.data_bytes, self.ahb.cfg.endian))) } else { None };
        }
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!(
                    "AMBA-AHB-MON {}: CLEAN transfers={} writes={} reads={} bursts={:?} busy={} wait_cycles={} errors={} excl_ok={} excl_fail={} locked={} wait_type_changes={} error_cancels={} samples={}\n",
                    self.name, st.transfers, st.writes, st.reads, st.bursts, st.busy, st.wait_cycles, st.errors, st.excl_ok, st.excl_fail, st.locked, st.wait_type_changes, st.error_cancels, st.samples
                ));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AMBA-AHB-MON {}: VIOLATION {v}\n", self.name));
        }
        if self.ck.violations.len() > self.reported {
            self.reported = self.ck.violations.len();
            if self.fatal {
                io.fatal(&format!("AMBA-AHB-MON {}: protocol violation(s), see above", self.name));
            }
        }
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}
