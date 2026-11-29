// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `avalon` models as Carcilator foreign modules: [`AvmHost`], [`AvmAgent`], [`AvmMonitor`] (Avalon-MM) and [`AvstSource`],
//! [`AvstSink`], [`AvstMonitor`] (Avalon-ST).
//!
//! Each is clocked by `clk` and evaluated at its rising edge: it reads the pre-edge values of its inputs (what the other side drove
//! during the cycle that ends here, the contract of `avalon`), calls the model's `clock` and sets its outputs. `reset_n` LOW (or X) is
//! reset. The shell (`tools/avalon/gen_shell.py`) declares exactly the ports of the configured interface; a port the interface does not
//! have reads as its default. Port names are the Avalon signal roles (`address`, `readdatavalid`, `startofpacket` as `sop`, ...).

pub mod bridge;
pub mod credit;
pub use credit::{AvcrMonitor, AvcrSink, AvcrSource};
pub use bridge::{AvmToAxiF, AxiToAvmF};

use avalon::mm::{self, AgentCfg, AvM, AvS, AvXf, AvmCfg, ErrWin, Host, HostCfg};
use avalon::st::{self, GenCfg, Sink, SinkCfg, Source, SourceCfg, StCfg, StSrc, StXf};
use carcilator_rt::foreign::{Foreign, Init, Io};

pub fn param(init: &Init<'_>, name: &str, default: i64) -> i64 {
    init.param_int(name).unwrap_or(default)
}

fn rd(io: &Io<'_>, p: Option<usize>) -> u64 {
    p.map_or(0, |i| io.input_u64(i))
}

fn rd_x(io: &Io<'_>, p: Option<usize>) -> bool {
    p.is_some_and(|i| io.input_has_x(i))
}

fn wr(io: &mut Io<'_>, p: Option<usize>, v: u64) {
    if let Some(i) = p {
        io.set_output(i, v);
    }
}

/// An input as `n` little-endian bytes (X bits read as 0) and whether any bit is unknown.
fn rd_bytes(io: &Io<'_>, p: Option<usize>, n: usize) -> (Vec<u8>, bool) {
    let mut out = vec![0u8; n];
    let Some(i) = p else { return (out, false) };
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let mut x = false;
    for (k, o) in out.iter_mut().enumerate() {
        let (w, sh) = (k / 8, 8 * (k % 8));
        let val = v.get(w).copied().unwrap_or(0) >> sh;
        let unk = u.get(w).copied().unwrap_or(0) >> sh;
        *o = (val & !unk) as u8;
        x |= unk & 0xff != 0;
    }
    (out, x)
}

fn wr_bytes(io: &mut Io<'_>, p: Option<usize>, bytes: &[u8]) {
    if let Some(i) = p {
        let words = bytes.len().div_ceil(8).max(1);
        let mut v = vec![0u64; words];
        for (k, &b) in bytes.iter().enumerate() {
            v[k / 8] |= u64::from(b) << (8 * (k % 8));
        }
        io.set_output_planes(i, &v, &vec![0u64; words]);
    }
}

fn rd_u128(io: &Io<'_>, p: Option<usize>, nbytes: usize) -> u128 {
    let (b, _) = rd_bytes(io, p, nbytes.min(16));
    b.iter().enumerate().fold(0u128, |a, (k, &v)| a | u128::from(v) << (8 * k))
}

fn wr_u128(io: &mut Io<'_>, p: Option<usize>, v: u128, nbytes: usize) {
    let b: Vec<u8> = (0..nbytes.min(16)).map(|k| (v >> (8 * k)) as u8).collect();
    wr_bytes(io, p, &b);
}

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("avalon: {}: no input port `{name}`", init.instance))
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

type P = (Option<usize>, Option<usize>);

// ---------------------------------------------------------------------------------------------------------------------
// Avalon-MM

pub fn avm_cfg(init: &Init<'_>) -> AvmCfg {
    let mut c = AvmCfg::new(param(init, "DATA_BYTES", 4) as usize);
    c.addr_bits = param(init, "ADDR_BITS", 16) as u32;
    c.burst_bits = param(init, "BURST_BITS", 0) as u32;
    c.waitrequest = param(init, "WAITREQUEST", 1) != 0;
    c.allowance = param(init, "ALLOWANCE", 0) as u32;
    c.rdv = param(init, "RDV", 1) != 0;
    c.read_latency = param(init, "READ_LATENCY", 1) as u32;
    c.wrv = param(init, "WRV", 0) != 0;
    c.response = param(init, "RESPONSE", 0) != 0;
    c.byteenable = param(init, "BYTEENABLE", 1) != 0;
    c.lock = param(init, "LOCK", 0) != 0;
    c.beginburst = param(init, "BEGINBURST", 0) != 0;
    c.constant_burst = param(init, "CONSTANT_BURST", 0) != 0;
    c.burst_boundary = param(init, "BURST_BOUNDARY", 0) != 0;
    c.min_resp_latency = param(init, "MIN_RESP_LATENCY", 1) as u32;
    c.max_pending_reads = param(init, "MAX_PENDING_READS", 4) as u32;
    c.max_pending_writes = param(init, "MAX_PENDING_WRITES", 0) as u32;
    c.linewrap = param(init, "LINEWRAP", 0) != 0;
    c
}

fn err_win(init: &Init<'_>) -> Vec<ErrWin> {
    let (lo, hi) = (param(init, "ERR_LO", 0) as u64, param(init, "ERR_HI", 0) as u64);
    if hi <= lo { Vec::new() } else { vec![ErrWin { lo, hi, resp: param(init, "ERR_RESP", i64::from(mm::RESP_SLVERR)) as u8 }] }
}

#[derive(Clone, Default)]
pub struct MmPins {
    read: P,
    write: P,
    address: P,
    byteenable: P,
    writedata: P,
    burstcount: P,
    beginbursttransfer: P,
    lock: P,
    readdata: P,
    readdatavalid: P,
    writeresponsevalid: P,
    response: P,
    waitrequest: P,
}

impl MmPins {
    fn resolve(init: &Init<'_>) -> Self {
        let p = |n: &str| (init.input_index(n), init.output_index(n));
        MmPins { read: p("read"), write: p("write"), address: p("address"), byteenable: p("byteenable"), writedata: p("writedata"), burstcount: p("burstcount"), beginbursttransfer: p("beginbursttransfer"), lock: p("lock"), readdata: p("readdata"), readdatavalid: p("readdatavalid"), writeresponsevalid: p("writeresponsevalid"), response: p("response"), waitrequest: p("waitrequest") }
    }

    fn read_m(&self, io: &Io<'_>, nb: usize) -> AvM {
        let (writedata, _) = rd_bytes(io, self.writedata.0, nb);
        AvM {
            read: rd(io, self.read.0) & 1 != 0,
            write: rd(io, self.write.0) & 1 != 0,
            address: rd(io, self.address.0),
            byteenable: if self.byteenable.0.is_some() { rd_u128(io, self.byteenable.0, nb.div_ceil(8)) } else { u128::MAX },
            writedata,
            burstcount: if self.burstcount.0.is_some() { rd(io, self.burstcount.0) as u32 } else { 1 },
            beginbursttransfer: rd(io, self.beginbursttransfer.0) & 1 != 0,
            lock: rd(io, self.lock.0) & 1 != 0,
        }
    }

    fn read_s(&self, io: &Io<'_>, nb: usize) -> AvS {
        let (readdata, _) = rd_bytes(io, self.readdata.0, nb);
        AvS { waitrequest: rd(io, self.waitrequest.0) & 1 != 0, readdata, readdatavalid: rd(io, self.readdatavalid.0) & 1 != 0, writeresponsevalid: rd(io, self.writeresponsevalid.0) & 1 != 0, response: rd(io, self.response.0) as u8 }
    }

    fn drive_m(&self, io: &mut Io<'_>, m: &AvM, nb: usize) {
        wr(io, self.read.1, u64::from(m.read));
        wr(io, self.write.1, u64::from(m.write));
        wr(io, self.address.1, m.address);
        wr_u128(io, self.byteenable.1, m.byteenable, nb.div_ceil(8));
        let mut d = m.writedata.clone();
        d.resize(nb, 0);
        wr_bytes(io, self.writedata.1, &d);
        wr(io, self.burstcount.1, u64::from(m.burstcount));
        wr(io, self.beginbursttransfer.1, u64::from(m.beginbursttransfer));
        wr(io, self.lock.1, u64::from(m.lock));
    }

    fn drive_s(&self, io: &mut Io<'_>, s: &AvS, nb: usize) {
        wr(io, self.waitrequest.1, u64::from(s.waitrequest));
        let mut d = s.readdata.clone();
        d.resize(nb, 0);
        wr_bytes(io, self.readdata.1, &d);
        wr(io, self.readdatavalid.1, u64::from(s.readdatavalid));
        wr(io, self.writeresponsevalid.1, u64::from(s.writeresponsevalid));
        wr(io, self.response.1, u64::from(s.response));
    }

    fn xflags(&self, io: &Io<'_>, m: &AvM, nb: usize) -> AvXf {
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        AvXf {
            read: rd_x(io, self.read.0),
            write: rd_x(io, self.write.0),
            ctl: any(&[self.address.0, self.byteenable.0, self.burstcount.0, self.lock.0, self.beginbursttransfer.0]),
            writedata: m.write && rd_bytes(io, self.writedata.0, nb).1,
            waitrequest: rd_x(io, self.waitrequest.0),
            rdv: rd_x(io, self.readdatavalid.0),
            wrv: rd_x(io, self.writeresponsevalid.0),
            readdata: rd_bytes(io, self.readdata.0, nb).1,
            response: rd_x(io, self.response.0),
        }
    }
}

/// Host with optional fault injection (`FAULT` parameter or `+AV_FAULT=n`), applied to the pins only (the model's own state is untouched,
/// so the run still completes): 1 `address` changes while `waitrequest` holds a command (WR-1), 2 `read` / `write` dropped for a cycle
/// while held (WR-2), 3 `burstcount` 0 on every 3rd burst command (BC-1), 4 non-adjacent `byteenable` on every 4th write (BE-1),
/// 5 `beginbursttransfer` asserted in a held cycle (BB-1).
pub struct AvmHost {
    pins: MmPins,
    h: Host,
    rst: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    max_cycles: u64,
    cycle: u64,
    fault: i64,
    nbursts: u32,
    nwrites: u32,
    faulted: u32,
    /// the pins of the cycle that ends now had read / write dropped by fault 2
    dropped: bool,
}

impl Foreign for AvmHost {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = avm_cfg(init);
        let mut c = HostCfg::new(cfg.clone());
        c.seed = init.plusarg("AV_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        c.n_ops = init.plusarg("AV_OPS=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N_OPS", 200) as u32);
        c.addr_lo = param(init, "ADDR_LO", 0) as u64;
        c.addr_hi = param(init, "ADDR_HI", 0x400) as u64;
        c.write_pct = param(init, "WRITE_PCT", 50) as u32;
        c.rmw_pct = param(init, "RMW_PCT", 0) as u32;
        c.burst_pct = param(init, "BURST_PCT", if cfg.burst_bits > 0 { 40 } else { 0 }) as u32;
        c.valid_pct = param(init, "VALID_PCT", 80) as u32;
        c.pause_pct = param(init, "PAUSE_PCT", 20) as u32;
        c.err = err_win(init);
        let fault = init.plusarg("AV_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0));
        AvmHost { pins: MmPins::resolve(init), h: Host::new(c), rst: port_in(init, "reset_n"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, cycle: 0, fault, nbursts: 0, nwrites: 0, faulted: 0, dropped: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.drive_m(io, &AvM::default(), self.h.cfg.cfg.data_bytes);
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.h.cfg.cfg.data_bytes;
        let rn = reset_n(io, self.rst);
        let s = self.pins.read_s(io, nb);
        let held_now = (self.h.sig.read || self.h.sig.write) && s.waitrequest && self.h.cfg.cfg.allowance == 0 && self.h.cfg.cfg.waitrequest;
        let before = self.h.sig.clone();
        // a command the Agent never saw (dropped by fault 2) while `waitrequest` was LOW is presented again: the model must not count it accepted
        let redo = self.dropped && !s.waitrequest;
        self.dropped = false;
        self.h.ignore_accept = redo;
        self.h.clock(rn, &s);
        let mut o = self.h.sig.clone();
        if self.fault != 0 && rn {
            let new_cmd = (o.read || o.write) && !held_now && !(before.read && o.read && before == o);
            match self.fault {
                1 if held_now && (o.read || o.write) => {
                    o.address ^= 1;
                    self.faulted += 1;
                }
                2 if held_now && !redo => {
                    o.read = false;
                    o.write = false;
                    self.dropped = true;
                    self.faulted += 1;
                }
                3 if new_cmd && self.h.cfg.cfg.burst_bits > 0 && o.burstcount > 1 => {
                    self.nbursts += 1;
                    if self.nbursts.is_multiple_of(3) {
                        o.burstcount = 0;
                        self.faulted += 1;
                    }
                }
                4 if new_cmd && o.write && nb >= 4 => {
                    self.nwrites += 1;
                    if self.nwrites.is_multiple_of(4) {
                        o.byteenable = 0b101;
                        self.faulted += 1;
                    }
                }
                5 if held_now && (o.read || o.write) => {
                    o.beginbursttransfer = true;
                    self.faulted += 1;
                }
                _ => {}
            }
        }
        self.pins.drive_m(io, &o, nb);
        if !rn {
            return;
        }
        self.cycle += 1;
        let done = self.h.done();
        let failed = !self.h.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.h.errors.iter().take(10) {
                    io.print(&format!("AV-HOST {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AV-HOST {}: FAIL ({} scoreboard errors, done={done}, cycle {}, pin faults injected {})\n", self.name, self.h.errors.len(), self.cycle, self.faulted));
            } else {
                let st = &self.h.stats;
                io.print(&format!("AV-HOST {}: PASS reads={} writes={} read_bursts={} write_bursts={} rmw={} errors={} max_pending={} allowance_beats={} paused={} cycles={} pin_faults={}\n", self.name, st.reads, st.writes, st.read_bursts, st.write_bursts, st.rmw, st.errors, st.max_pending, st.allowance_beats, st.paused_beats, self.cycle, self.faulted));
            }
        }
    }
}

pub struct AvmAgent {
    pins: MmPins,
    a: mm::Agent,
    rst: usize,
}

impl Foreign for AvmAgent {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = avm_cfg(init);
        let mut c = AgentCfg::new(cfg);
        c.seed = param(init, "SEED", 1) as u64;
        c.wait_pct = param(init, "WAIT_PCT", 30) as u32;
        c.lat = (param(init, "LAT_LO", 0) as u32, param(init, "LAT_HI", 3) as u32);
        c.gap_pct = param(init, "GAP_PCT", 20) as u32;
        c.err = err_win(init);
        AvmAgent { pins: MmPins::resolve(init), a: mm::Agent::new(c), rst: port_in(init, "reset_n") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let nb = self.a.cfg.cfg.data_bytes;
        self.pins.drive_s(io, &AvS { waitrequest: true, readdata: vec![0; nb], ..Default::default() }, nb);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.a.cfg.cfg.data_bytes;
        let rn = reset_n(io, self.rst);
        let m = self.pins.read_m(io, nb);
        self.a.clock(rn, &m);
        self.pins.drive_s(io, &self.a.sig, nb);
    }
}

pub struct AvmMonitor {
    pins: MmPins,
    ck: mm::Checker,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for AvmMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = avm_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        AvmMonitor { pins: MmPins::resolve(init), ck: mm::Checker::new(cfg), rst: port_in(init, "reset_n"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.ck.cfg().data_bytes;
        let rn = reset_n(io, self.rst);
        let m = self.pins.read_m(io, nb);
        let s = self.pins.read_s(io, nb);
        let x = self.pins.xflags(io, &m, nb);
        self.ck.sample(rn, &m, &s, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!("AV-MON {}: CLEAN reads={} writes={} write_beats={} read_beats={} bursts={} wait_cycles={} allowance_transfers={} max_pending_reads={} write_responses={} errors={} samples={}\n", self.name, st.reads, st.writes, st.write_beats, st.read_beats, st.bursts, st.wait_cycles, st.allowance_transfers, st.max_pending_reads, st.write_responses, st.errors, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AV-MON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Avalon-ST

pub fn st_cfg(init: &Init<'_>) -> StCfg {
    let mut c = StCfg::new(param(init, "SYMBOLS", 4) as usize);
    c.ready = param(init, "READY", 1) != 0;
    c.ready_latency = param(init, "READY_LATENCY", 0) as u32;
    c.ready_allowance = param(init, "READY_ALLOWANCE", 0) as u32;
    c.packets = param(init, "PACKETS", 1) != 0;
    c.channel_bits = param(init, "CHANNEL_BITS", 0) as u32;
    c.max_channel = param(init, "MAX_CHANNEL", 0) as u32;
    c.error_bits = param(init, "ERROR_BITS", 0) as u32;
    c
}

fn gen_cfg(init: &Init<'_>) -> GenCfg {
    GenCfg {
        seed: param(init, "GEN_SEED", 1) as u64,
        n_packets: init.plusarg("AV_PACKETS=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N_PACKETS", 100) as u32),
        len: (param(init, "LEN_LO", 1) as usize, param(init, "LEN_HI", 40) as usize),
    }
}

#[derive(Clone, Default)]
pub struct StPins {
    valid: P,
    data: P,
    sop: P,
    eop: P,
    empty: P,
    channel: P,
    error: P,
    ready: P,
}

impl StPins {
    fn resolve(init: &Init<'_>) -> Self {
        let p = |n: &str| (init.input_index(n), init.output_index(n));
        StPins { valid: p("valid"), data: p("data"), sop: p("sop"), eop: p("eop"), empty: p("empty"), channel: p("channel"), error: p("error"), ready: p("ready") }
    }

    fn read_src(&self, io: &Io<'_>, nb: usize) -> StSrc {
        let (data, _) = rd_bytes(io, self.data.0, nb);
        StSrc { valid: rd(io, self.valid.0) & 1 != 0, data, sop: rd(io, self.sop.0) & 1 != 0, eop: rd(io, self.eop.0) & 1 != 0, empty: rd(io, self.empty.0) as u32, channel: rd(io, self.channel.0) as u32, error: rd(io, self.error.0) }
    }

    fn drive_src(&self, io: &mut Io<'_>, m: &StSrc, nb: usize) {
        wr(io, self.valid.1, u64::from(m.valid));
        let mut d = m.data.clone();
        d.resize(nb, 0);
        wr_bytes(io, self.data.1, &d);
        wr(io, self.sop.1, u64::from(m.sop));
        wr(io, self.eop.1, u64::from(m.eop));
        wr(io, self.empty.1, u64::from(m.empty));
        wr(io, self.channel.1, u64::from(m.channel));
        wr(io, self.error.1, m.error);
    }

    fn xflags(&self, io: &Io<'_>, nb: usize) -> StXf {
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        StXf { valid: rd_x(io, self.valid.0), ready: rd_x(io, self.ready.0), payload: any(&[self.sop.0, self.eop.0, self.empty.0, self.channel.0, self.error.0]) || rd_bytes(io, self.data.0, nb).1 }
    }
}

/// Source with optional fault injection (`FAULT` or `+AV_FAULT=n`): 1 `startofpacket` repeated on the 2nd beat of every 5th packet
/// (PK-1), 2 `empty` = symbols on the last beat of every 4th packet (PK-3, needs a non-power-of-two symbol count), 3 the Source
/// ignores the ready cycles (ST-1, needs `readyLatency` > 0), 4 `channel` above `maxChannel` on every 4th packet (CH-1).
pub struct AvstSource {
    pins: StPins,
    s: Source,
    rst: usize,
    done: Option<usize>,
    name: String,
    reported: bool,
    fault: i64,
    beat_in_packet: u32,
    npackets: u32,
    faulted: u32,
}

impl Foreign for AvstSource {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = st_cfg(init);
        let mut c = SourceCfg::new(cfg);
        c.gen_cfg = gen_cfg(init);
        c.valid_pct = param(init, "VALID_PCT", 70) as u32;
        c.seed = param(init, "SEED", 1) as u64;
        let fault = init.plusarg("AV_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0));
        c.ignore_ready = fault == 3;
        AvstSource { pins: StPins::resolve(init), s: Source::new(c), rst: port_in(init, "reset_n"), done: init.output_index("done"), name: init.instance.to_string(), reported: false, fault, beat_in_packet: 0, npackets: 0, faulted: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let nb = self.s.cfg.st.symbols;
        self.pins.drive_src(io, &StSrc { data: vec![0; nb], ..Default::default() }, nb);
        wr(io, self.done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let c = self.s.cfg.st.clone();
        let rn = reset_n(io, self.rst);
        let ready = rd(io, self.pins.ready.0) & 1 != 0;
        let was_valid = self.s.sig.valid;
        let was_eop = self.s.sig.eop;
        self.s.clock(rn, ready);
        let mut o = self.s.sig.clone();
        if self.fault != 0 && rn && o.valid && c.packets {
            let first_cycle_of_beat = !was_valid || was_eop || o != StSrc::default();
            if first_cycle_of_beat {
                // beat index inside the packet as it is presented now
                if o.sop {
                    self.beat_in_packet = 0;
                    self.npackets += 1;
                } else {
                    self.beat_in_packet += 1;
                }
            }
            match self.fault {
                1 if self.beat_in_packet == 1 && self.npackets.is_multiple_of(5) && !o.sop && !o.eop => {
                    o.sop = true;
                    self.faulted += 1;
                }
                2 if o.eop && self.npackets.is_multiple_of(4) && c.symbols > 1 => {
                    o.empty = c.symbols as u32;
                    self.faulted += 1;
                }
                4 if c.max_channel > 0 && self.npackets.is_multiple_of(4) => {
                    o.channel = c.max_channel + 1;
                    self.faulted += 1;
                }
                _ => {}
            }
        }
        self.pins.drive_src(io, &o, c.symbols);
        let done = self.s.done();
        wr(io, self.done, u64::from(done));
        if done && !self.reported && rn {
            self.reported = true;
            io.print(&format!("AVST-SRC {}: PASS beats={} packets={} pin_faults={}\n", self.name, self.s.sent_beats, self.s.sent_packets, self.faulted));
        }
    }
}

pub struct AvstSink {
    pins: StPins,
    k: Sink,
    rst: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    cycle: u64,
    max_cycles: u64,
}

impl Foreign for AvstSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = st_cfg(init);
        let mut c = SinkCfg::new(cfg);
        c.gen_cfg = gen_cfg(init);
        c.ready_pct = param(init, "READY_PCT", 60) as u32;
        c.seed = param(init, "SEED", 2) as u64;
        AvstSink { pins: StPins::resolve(init), k: Sink::new(c), rst: port_in(init, "reset_n"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, cycle: 0, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.pins.ready.1, 0);
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.k.cfg.st.symbols;
        let rn = reset_n(io, self.rst);
        let m = self.pins.read_src(io, nb);
        self.k.clock(rn, &m);
        wr(io, self.pins.ready.1, u64::from(self.k.ready));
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
                    io.print(&format!("AVST-SNK {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AVST-SNK {}: FAIL ({} scoreboard errors, done={done}, cycle {})\n", self.name, self.k.errors.len(), self.cycle));
            } else {
                io.print(&format!("AVST-SNK {}: PASS packets={} beats={} cycles={}\n", self.name, self.k.packets, self.k.beats, self.cycle));
            }
        }
    }
}

pub struct AvstMonitor {
    pins: StPins,
    ck: st::Checker,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for AvstMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = st_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        AvstMonitor { pins: StPins::resolve(init), ck: st::Checker::new(cfg), rst: port_in(init, "reset_n"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let nb = self.ck.cfg().symbols;
        let rn = reset_n(io, self.rst);
        let m = self.pins.read_src(io, nb);
        let ready = rd(io, self.pins.ready.0) & 1 != 0;
        let x = self.pins.xflags(io, nb);
        self.ck.sample(rn, ready, &m, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!("AVST-MON {}: CLEAN transfers={} packets={} allowance_transfers={} stalled={} single_beat_packets={} empty_beats={} samples={}\n", self.name, st.transfers, st.packets, st.allowance_transfers, st.stalled_cycles, st.single_beat_packets, st.empty_beats, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AVST-MON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}
