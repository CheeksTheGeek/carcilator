// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules of the pin-level ACE system (`amba::ace_pin`): [`AceManager`] (caching manager with a cache and snoop channels),
//! [`AceLiteManager`] (the Rust twin of `rtl/amba_ref/ace_lite_dma.sv`), [`AceInterconnect`] (N ports, snoop filter, memory) and
//! [`AceMonitor`] (the pin-to-event adapter + `amba::ace` checker + coherence scoreboard + end-of-run verdict).
//!
//! Ports: the manager's are unprefixed (`arvalid`, `ac_valid`...), the interconnect's and the monitor's are `p<i>_<name>` for port `i`;
//! `tools/amba/gen_shell.py` generates the SV declarations from the same table ([`SIGS`]). The coherence scoreboard and the cache-state
//! reports travel in the `World` of `amba::ace_pin`, shared by every instance with the same `SYS` parameter.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use amba::ace::Class;
use amba::ace_pin::{AceIc, AceLiteMgr, AceM, AceMgr, AceMon, AceS, IcCfg, LiteCfg, PinFault, PinMgrCfg, Shared, World};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{param, rd, rd_bytes_x, wr, wr_bytes_x};

/// The ACE signals: (name, driver 'm' manager / 's' interconnect, width in bits).
pub const SIGS: &[(&str, char, u32)] = &[
    ("awvalid", 'm', 1), ("awready", 's', 1), ("awid", 'm', 8), ("awaddr", 'm', 32), ("awlen", 'm', 8), ("awsize", 'm', 3), ("awburst", 'm', 2),
    ("awcache", 'm', 4), ("awdomain", 'm', 2), ("awsnoop", 'm', 3), ("awbar", 'm', 2), ("awunique", 'm', 1), ("awlock", 'm', 1), ("arlock", 'm', 1),
    ("wvalid", 'm', 1), ("wready", 's', 1), ("wdata", 'm', 128), ("wstrb", 'm', 16), ("wlast", 'm', 1),
    ("bvalid", 's', 1), ("bready", 'm', 1), ("bid", 's', 8), ("bresp", 's', 2),
    ("arvalid", 'm', 1), ("arready", 's', 1), ("arid", 'm', 8), ("araddr", 'm', 32), ("arlen", 'm', 8), ("arsize", 'm', 3), ("arburst", 'm', 2),
    ("arcache", 'm', 4), ("ardomain", 'm', 2), ("arsnoop", 'm', 4), ("arbar", 'm', 2),
    ("rvalid", 's', 1), ("rready", 'm', 1), ("rid", 's', 8), ("rdata", 's', 128), ("rresp", 's', 4), ("rlast", 's', 1), ("rack", 'm', 1), ("wack", 'm', 1),
    ("acvalid", 's', 1), ("acready", 'm', 1), ("acaddr", 's', 32), ("acsnoop", 's', 4), ("acprot", 's', 3),
    ("crvalid", 'm', 1), ("crready", 's', 1), ("crresp", 'm', 5),
    ("cdvalid", 'm', 1), ("cdready", 's', 1), ("cddata", 'm', 128), ("cdlast", 'm', 1),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The module drives the manager signals and reads the interconnect's.
    Mgr,
    /// The module drives the interconnect's signals and reads the manager's.
    Ic,
    /// Reads both.
    Mon,
}

/// Port indices of one ACE port (`None` = the shell does not have the signal, e.g. the snoop channels of an ACE-Lite port).
#[derive(Default)]
struct Ports {
    v: HashMap<&'static str, usize>,
}

impl Ports {
    fn resolve(init: &Init<'_>, prefix: &str, side: Side) -> Ports {
        let mut v = HashMap::new();
        for &(name, drv, _) in SIGS {
            let full = format!("{prefix}{name}");
            let own = matches!((side, drv), (Side::Mgr, 'm') | (Side::Ic, 's'));
            let idx = if own { init.output_index(&full) } else { init.input_index(&full) };
            if let Some(i) = idx {
                v.insert(name, i);
            }
        }
        Ports { v }
    }

    fn g(&self, n: &str) -> Option<usize> {
        self.v.get(n).copied()
    }

    fn bit(&self, io: &Io<'_>, n: &str) -> bool {
        rd(io, self.g(n)) & 1 != 0
    }

    /// The 16 data bytes of a data signal and the per-bit mask of its unknown bits (carried, not an error).
    fn bytes16(&self, io: &Io<'_>, n: &str) -> ([u8; 16], [u8; 16]) {
        let (v, x) = rd_bytes_x(io, self.g(n), 16);
        (v.try_into().unwrap(), x.try_into().unwrap())
    }

    fn read_m(&self, io: &Io<'_>) -> AceM {
        let b = |n| self.bit(io, n);
        let u = |n| rd(io, self.g(n));
        let ((wdata, wxd), (cddata, cdxd)) = (self.bytes16(io, "wdata"), self.bytes16(io, "cddata"));
        AceM {
            awvalid: b("awvalid"), awid: u("awid") as u32, awaddr: u("awaddr"), awlen: u("awlen") as u8, awsize: u("awsize") as u8, awburst: u("awburst") as u8,
            awcache: u("awcache") as u8, awdomain: u("awdomain") as u8, awsnoop: u("awsnoop") as u8, awbar: u("awbar") as u8, awunique: b("awunique"), awlock: b("awlock"), arlock: b("arlock"),
            wvalid: b("wvalid"), wdata, wxd, wstrb: u("wstrb") as u16, wlast: b("wlast"), bready: b("bready"),
            arvalid: b("arvalid"), arid: u("arid") as u32, araddr: u("araddr"), arlen: u("arlen") as u8, arsize: u("arsize") as u8, arburst: u("arburst") as u8,
            arcache: u("arcache") as u8, ardomain: u("ardomain") as u8, arsnoop: u("arsnoop") as u8, arbar: u("arbar") as u8, rready: b("rready"), rack: b("rack"), wack: b("wack"),
            acready: b("acready"), crvalid: b("crvalid"), crresp: u("crresp") as u8, cdvalid: b("cdvalid"), cddata, cdxd, cdlast: b("cdlast"),
        }
    }

    fn read_s(&self, io: &Io<'_>) -> AceS {
        let b = |n| self.bit(io, n);
        let u = |n| rd(io, self.g(n));
        let (rdata, rxd) = self.bytes16(io, "rdata");
        AceS {
            awready: b("awready"), wready: b("wready"), bvalid: b("bvalid"), bid: u("bid") as u32, bresp: u("bresp") as u8, arready: b("arready"),
            rvalid: b("rvalid"), rid: u("rid") as u32, rdata, rxd, rresp: u("rresp") as u8, rlast: b("rlast"),
            acvalid: b("acvalid"), acaddr: u("acaddr"), acsnoop: u("acsnoop") as u8, acprot: u("acprot") as u8, crready: b("crready"), cdready: b("cdready"),
        }
    }

    /// Unknown (X / Z) values on the control signals of this port, as (names, valid signals to read as idle for the cycle): a `*valid` or ready /
    /// acknowledge bit, or a control field of a channel whose valid is set (data fields are carried, not an error).
    fn xscan(&self, io: &Io<'_>) -> (Vec<String>, Vec<&'static str>) {
        const READY: &[&str] = &["awready", "wready", "bready", "arready", "rready", "acready", "crready", "cdready", "rack", "wack"];
        const CH: &[(&str, &[&str])] = &[
            ("awvalid", &["awid", "awaddr", "awlen", "awsize", "awburst", "awcache", "awdomain", "awsnoop", "awbar", "awunique", "awlock"]),
            ("wvalid", &["wstrb", "wlast"]),
            ("arvalid", &["arid", "araddr", "arlen", "arsize", "arburst", "arcache", "ardomain", "arsnoop", "arbar", "arlock"]),
            ("bvalid", &["bid", "bresp"]),
            ("rvalid", &["rid", "rresp", "rlast"]),
            ("acvalid", &["acaddr", "acsnoop", "acprot"]),
            ("crvalid", &["crresp"]),
            ("cdvalid", &["cdlast"]),
        ];
        let x = |n: &str| self.g(n).is_some_and(|i| io.input_has_x(i));
        let (mut what, mut idle) = (Vec::new(), Vec::new());
        for r in READY {
            if x(r) {
                what.push((*r).to_string());
            }
        }
        for (v, fields) in CH {
            if x(v) {
                what.push((*v).to_string());
                idle.push(*v);
            } else if self.bit(io, v) {
                for f in *fields {
                    if x(f) {
                        what.push(format!("{f} (field of a channel with {v} set)"));
                        idle.push(*v);
                    }
                }
            }
        }
        (what, idle)
    }

    fn drive_m(&self, io: &mut Io<'_>, m: &AceM) {
        let mut w = |n: &str, v: u64| wr(io, self.g(n), v);
        w("awvalid", m.awvalid.into());
        w("awid", m.awid.into());
        w("awaddr", m.awaddr);
        w("awlen", m.awlen.into());
        w("awsize", m.awsize.into());
        w("awburst", m.awburst.into());
        w("awcache", m.awcache.into());
        w("awdomain", m.awdomain.into());
        w("awsnoop", m.awsnoop.into());
        w("awbar", m.awbar.into());
        w("awunique", m.awunique.into());
        w("awlock", m.awlock.into());
        w("arlock", m.arlock.into());
        w("wvalid", m.wvalid.into());
        w("wstrb", m.wstrb.into());
        w("wlast", m.wlast.into());
        w("bready", m.bready.into());
        w("arvalid", m.arvalid.into());
        w("arid", m.arid.into());
        w("araddr", m.araddr);
        w("arlen", m.arlen.into());
        w("arsize", m.arsize.into());
        w("arburst", m.arburst.into());
        w("arcache", m.arcache.into());
        w("ardomain", m.ardomain.into());
        w("arsnoop", m.arsnoop.into());
        w("arbar", m.arbar.into());
        w("rready", m.rready.into());
        w("rack", m.rack.into());
        w("wack", m.wack.into());
        w("acready", m.acready.into());
        w("crvalid", m.crvalid.into());
        w("crresp", m.crresp.into());
        w("cdvalid", m.cdvalid.into());
        w("cdlast", m.cdlast.into());
        wr_bytes_x(io, self.g("wdata"), &m.wdata, &m.wxd);
        wr_bytes_x(io, self.g("cddata"), &m.cddata, &m.cdxd);
    }

    fn drive_s(&self, io: &mut Io<'_>, s: &AceS) {
        let mut w = |n: &str, v: u64| wr(io, self.g(n), v);
        w("awready", s.awready.into());
        w("wready", s.wready.into());
        w("bvalid", s.bvalid.into());
        w("bid", s.bid.into());
        w("bresp", s.bresp.into());
        w("arready", s.arready.into());
        w("rvalid", s.rvalid.into());
        w("rid", s.rid.into());
        w("rresp", s.rresp.into());
        w("rlast", s.rlast.into());
        w("acvalid", s.acvalid.into());
        w("acaddr", s.acaddr);
        w("acsnoop", s.acsnoop.into());
        w("acprot", s.acprot.into());
        w("crready", s.crready.into());
        w("cdready", s.cdready.into());
        wr_bytes_x(io, self.g("rdata"), &s.rdata, &s.rxd);
    }
}

/// One `World` per `SYS` parameter value in the process.
fn world(init: &Init<'_>) -> Shared {
    static W: OnceLock<Mutex<HashMap<i64, Shared>>> = OnceLock::new();
    let map = W.get_or_init(|| Mutex::new(HashMap::new()));
    let (sys, n_ports, n_lines) = (param(init, "SYS", 0), param(init, "N_PORTS", 1) as usize, param(init, "N_LINES", 8) as usize);
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.entry(sys).or_insert_with(|| World::new(n_ports, n_lines)).clone()
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

fn fault_of(code: i64) -> Option<PinFault> {
    match code {
        1 => Some(PinFault::StaleData),
        2 => Some(PinFault::IllegalState),
        3 => Some(PinFault::MissingSnoop),
        4 => Some(PinFault::MissingRack),
        5 => Some(PinFault::XLost),
        6 => Some(PinFault::ExclNoSet),
        7 => Some(PinFault::ExclOkayNoLock),
        8 => Some(PinFault::DvmBadCache),
        9 => Some(PinFault::DvmSplitId),
        10 => Some(PinFault::DvmBadPayload),
        11 => Some(PinFault::DvmShortRound),
        12 => Some(PinFault::DvmEarlyComplete),
        13 => Some(PinFault::DvmSyncAttribution),
        _ => None,
    }
}

/// `+AMBA_FAULT=n` (or the `FAULT` parameter): 1 stale data, 3 missing snoop (interconnect); 2 illegal state, 4 missing RACK (manager 0).
fn fault_code(init: &Init<'_>) -> i64 {
    init.plusarg("AMBA_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0))
}

fn seed_of(init: &Init<'_>) -> u64 {
    // `+AMBA_SEED=n` moves the seed of every instance by 977 * n and keeps the instances apart: each has its own `SEED` parameter (the generator gives the managers
    // 11 + 7 i), and one seed for all of them would make the managers issue the same operations at the same time
    let base = param(init, "SEED", 1) as u64;
    init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).map_or(base, |n| base + 977 * n)
}

// ---- caching manager

pub struct AceManager {
    p: Ports,
    m: AceMgr,
    aresetn: usize,
    done: Option<usize>,
}

impl Foreign for AceManager {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = PinMgrCfg {
            idx: param(init, "IDX", 0) as usize,
            n_lines: param(init, "N_LINES", 8) as usize,
            store_lines: param(init, "STORE_LINES", 4) as usize,
            seed: seed_of(init),
            issue_pct: param(init, "ISSUE_PCT", 30) as u32,
            n_ops: init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "N_OPS", 2000) as u64),
            fault: fault_of(fault_code(init)).filter(|f| matches!(f, PinFault::IllegalState | PinFault::MissingRack | PinFault::DvmBadCache | PinFault::DvmSplitId) && param(init, "IDX", 0) == 0),
            fault_at: param(init, "FAULT_AT", 2000) as u64,
            excl_pct: init.plusarg("ACE_EXCL=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "EXCL_PCT", 0) as u32).min(100),
            dvm_pct: init.plusarg("ACE_DVM=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).min(100),
        };
        AceManager { p: Ports::resolve(init, "", Side::Mgr), m: AceMgr::new(cfg, world(init)), aresetn: port_in(init, "aresetn"), done: init.output_index("done") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.p.drive_m(io, &AceM::default());
        wr(io, self.done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let s = self.p.read_s(io);
        self.m.clock(rn, &s);
        self.p.drive_m(io, &self.m.sig);
        wr(io, self.done, u64::from(rn && self.m.done()));
    }
}

// ---- ACE-Lite manager model

pub struct AceLiteManager {
    p: Ports,
    m: AceLiteMgr,
    aresetn: usize,
    done: Option<usize>,
}

impl Foreign for AceLiteManager {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = LiteCfg {
            idx: param(init, "IDX", 0) as usize,
            n_lines: param(init, "N_LINES", 8) as usize,
            own_lo: param(init, "OWN_LO", 4) as usize,
            own_stride: param(init, "OWN_STRIDE", 1) as usize,
            own_off: param(init, "OWN_OFF", 0) as usize,
            seed: seed_of(init),
            issue_pct: param(init, "ISSUE_PCT", 30) as u32,
            n_ops: init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "N_OPS", 2000) as u64),
            xdata: param(init, "XDATA", 0) != 0,
            barrier_pct: init.plusarg("ACE_BAR=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).min(100),
            bar_fault: init.plusarg("ACE_BARFAULT=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0),
        };
        AceLiteManager { p: Ports::resolve(init, "", Side::Mgr), m: AceLiteMgr::new(cfg, world(init)), aresetn: port_in(init, "aresetn"), done: init.output_index("done") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.p.drive_m(io, &AceM::default());
        wr(io, self.done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let s = self.p.read_s(io);
        self.m.clock(rn, &s);
        self.p.drive_m(io, &self.m.sig);
        wr(io, self.done, u64::from(rn && self.m.done()));
    }
}

// ---- interconnect

fn classes(init: &Init<'_>) -> Vec<Class> {
    let (nc, nl) = (param(init, "N_CACHED", 2) as usize, param(init, "N_LITE", 1) as usize);
    let mut c = vec![Class::Ace; nc];
    c.extend(vec![Class::Lite; nl]);
    c
}

pub struct AceInterconnect {
    ports: Vec<Ports>,
    ic: AceIc,
    aresetn: usize,
}

impl Foreign for AceInterconnect {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cl = classes(init);
        let ports = (0..cl.len()).map(|i| Ports::resolve(init, &format!("p{i}_"), Side::Ic)).collect();
        let cfg = IcCfg { classes: cl, n_lines: param(init, "N_LINES", 8) as usize, seed: seed_of(init), fault: fault_of(fault_code(init)).filter(|f| matches!(f, PinFault::StaleData | PinFault::MissingSnoop | PinFault::XLost | PinFault::ExclNoSet | PinFault::ExclOkayNoLock | PinFault::DvmBadPayload | PinFault::DvmShortRound | PinFault::DvmEarlyComplete | PinFault::DvmSyncAttribution)), fault_at: param(init, "FAULT_AT", 2000) as u64 };
        AceInterconnect { ports, ic: AceIc::new(cfg, world(init)), aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for p in &self.ports {
            p.drive_s(io, &AceS::default());
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m: Vec<AceM> = self.ports.iter().map(|p| p.read_m(io)).collect();
        self.ic.clock(rn, &m);
        for (p, s) in self.ports.iter().zip(&self.ic.sig) {
            p.drive_s(io, s);
        }
    }
}

// ---- monitor

pub struct AceMonitor {
    ports: Vec<Ports>,
    mon: AceMon,
    w: Shared,
    aresetn: usize,
    flush: Option<usize>,
    rtl_done: Option<usize>,
    rtl_err: Option<usize>,
    rtl_checked: Option<usize>,
    rtl_ports: Vec<usize>,
    out_viol: Option<usize>,
    out_done: Option<usize>,
    out_fail: Option<usize>,
    name: String,
    printed_v: usize,
    printed_e: usize,
    max_cycles: u64,
    stall: u64,
    cyc: u64,
    idle: u64,
    last_events: u64,
    drain: u64,
    x_wait: u64,
    stuck: Option<&'static str>,
    flushed: bool,
}

impl Foreign for AceMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cl = classes(init);
        let ports = (0..cl.len()).map(|i| Ports::resolve(init, &format!("p{i}_"), Side::Mon)).collect();
        let mask = param(init, "RTL_MASK", 0) as u64;
        let w = world(init);
        AceMonitor {
            ports,
            mon: AceMon::new(cl.clone(), w.clone()),
            w,
            aresetn: port_in(init, "aresetn"),
            flush: init.input_index("flush"),
            rtl_done: init.input_index("rtl_done"),
            rtl_err: init.input_index("rtl_err"),
            rtl_checked: init.input_index("rtl_checked"),
            rtl_ports: (0..cl.len()).filter(|i| mask >> i & 1 != 0).collect(),
            out_viol: init.output_index("violations"),
            out_done: init.output_index("done"),
            out_fail: init.output_index("fail"),
            name: init.instance.to_string(),
            printed_v: 0,
            printed_e: 0,
            max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64,
            stall: param(init, "STALL", 6000) as u64,
            cyc: 0,
            idle: 0,
            last_events: 0,
            drain: 0,
            x_wait: 0,
            stuck: None,
            flushed: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.out_viol, 0);
        wr(io, self.out_done, 0);
        wr(io, self.out_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        if !rn {
            self.mon.clock(false, &[], &[]);
            return;
        }
        self.cyc += 1;
        let mut m: Vec<AceM> = self.ports.iter().map(|p| p.read_m(io)).collect();
        let mut s: Vec<AceS> = self.ports.iter().map(|p| p.read_s(io)).collect();
        // D4: an unknown bit on a valid / ready / acknowledge (or on a control field of a channel whose valid is set) is reported as X-1 and the
        // channel is idle for the cycle; it is never read as 0 data. Unknown data bits are not an error.
        let mut xs = Vec::new();
        for (p, port) in self.ports.iter().enumerate() {
            let (what, idle) = port.xscan(io);
            for v in idle {
                match v {
                    "awvalid" => m[p].awvalid = false,
                    "wvalid" => m[p].wvalid = false,
                    "arvalid" => m[p].arvalid = false,
                    "bvalid" => s[p].bvalid = false,
                    "rvalid" => s[p].rvalid = false,
                    "acvalid" => s[p].acvalid = false,
                    "crvalid" => m[p].crvalid = false,
                    _ => m[p].cdvalid = false,
                }
            }
            xs.extend(what.into_iter().map(|w| (p, format!("p{p} {w}"))));
        }
        self.mon.clock(true, &m, &s);
        for (p, w) in xs {
            self.mon.unknown(p, w);
        }
        // the RTL managers' own completion / error flags (bit k = k-th RTL port)
        let (rdone, rerr) = (rd(io, self.rtl_done), rd(io, self.rtl_err));
        let mut rtl_err = false;
        {
            let mut g = self.w.lock().unwrap_or_else(|e| e.into_inner());
            for (k, &p) in self.rtl_ports.iter().enumerate() {
                g.done[p] = rdone >> k & 1 != 0;
                rtl_err |= rerr >> k & 1 != 0;
            }
        }
        for v in &self.mon.ck.violations[self.printed_v..] {
            io.print(&format!("AMBA-ACE {}: VIOLATION {v}\n", self.name));
        }
        self.printed_v = self.mon.ck.violations.len();
        {
            let g = self.w.lock().unwrap_or_else(|e| e.into_inner());
            for e in &g.errors[self.printed_e.min(g.errors.len())..] {
                io.print(&format!("AMBA-ACE {}: SCOREBOARD {e}\n", self.name));
            }
            self.printed_e = g.errors.len();
        }
        if self.mon.n_events == self.last_events {
            self.idle += 1;
        } else {
            self.idle = 0;
            self.last_events = self.mon.n_events;
        }
        let all_done = self.w.lock().unwrap_or_else(|e| e.into_inner()).all_done();
        if all_done {
            self.drain += 1;
        }
        if self.stuck.is_none() && !all_done {
            if self.idle > self.stall {
                self.stuck = Some("no bus activity while managers are not done (deadlock)");
            } else if self.cyc > self.max_cycles {
                self.stuck = Some("cycle limit reached with managers not done");
            }
        }
        // an unknown control value wedges the handshake (the receiver saw an idle channel): the run ends a few cycles after the report
        if self.mon.n_unknown > 0 {
            self.x_wait += 1;
        }
        let fin = self.drain > 30 || self.stuck.is_some() || self.x_wait > 20;
        // read-backs each RTL DMA compared (`checked`, 32 bits per RTL port): a DMA that compared none proved nothing about the lines it owns
        let rtl_checked: Vec<u64> = (0..self.rtl_ports.len())
            .map(|k| {
                let v = self.rtl_checked.map(|i| io.input(i).val_plane().to_vec()).unwrap_or_default();
                v.get(k / 2).copied().unwrap_or(0) >> (32 * (k % 2)) & 0xFFFF_FFFF
            })
            .collect();
        let unchecked = fin && self.stuck.is_none() && rtl_checked.contains(&0);
        let fail = self.stuck.is_some() || self.mon.violations() > 0 || rtl_err || unchecked;
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !io.input_has_x(f)
            && !self.flushed
        {
            self.flushed = true;
            self.mon.finish();
            for v in &self.mon.ck.violations[self.printed_v..] {
                io.print(&format!("AMBA-ACE {}: VIOLATION {v}\n", self.name));
            }
            self.printed_v = self.mon.ck.violations.len();
            let rtl_ops: u64 = self.rtl_ports.iter().map(|&p| self.mon.rtl_ops[p]).sum();
            let g = self.w.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(why) = self.stuck {
                io.print(&format!("AMBA-ACE {}: STALLED {why} at cycle {} (ops per port {:?})\n", self.name, self.cyc, g.ops));
            }
            if unchecked {
                io.print(&format!("AMBA-ACE {}: UNCHECKED an RTL DMA compared no read-back line (rtl_checked per DMA {rtl_checked:?})\n", self.name));
            }
            if self.mon.ck.violations.is_empty() && g.errors.is_empty() && self.stuck.is_none() && !rtl_err && !unchecked {
                io.print(&format!("AMBA-ACE {}: CLEAN cycles={} events={} ops_per_port={:?} rtl_ops={} rtl_checked={:?} x_beats(w,r,cd)={:?} excl={}/{} bar={} dvm={}/{} coverage={:?}\n", self.name, self.cyc, self.mon.n_events, g.ops, rtl_ops, rtl_checked, self.mon.x_beats, g.excl[0], g.excl[1], g.bars, g.dvm[0], g.dvm[1], {
                    let mut c: Vec<_> = self.mon.ck.counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    c.sort();
                    c.join(",")
                }));
            }
        }
        wr(io, self.out_viol, self.mon.violations() as u64);
        wr(io, self.out_done, u64::from(fin));
        wr(io, self.out_fail, u64::from(fail));
    }
}
