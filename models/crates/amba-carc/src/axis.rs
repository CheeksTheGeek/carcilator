// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules for AXI4-Stream: [`AxisSource`], [`AxisSink`], [`AxisMonitor`] (`amba::stream`).
//!
//! The sink regenerates the source's packets from the shared parameters (`SEED`, `N_PKTS`, `SPARSE`, widths), so source and sink
//! need no channel between them and the sink's scoreboard works through any RTL in the middle.

use amba::stream::{Beat, StreamChecker, StreamCfg, StreamSink, StreamSource, StreamTx, XStream, random_packets};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{param, rd, rd_bytes, rd_u128, rd_x, wr, wr_bytes, wr_u128};

fn cfg_of(init: &Init<'_>) -> StreamCfg {
    let mut c = StreamCfg::new(param(init, "DATA_BYTES", 4) as usize);
    c.has_strb = init.input_index("tstrb").or_else(|| init.output_index("tstrb")).is_some();
    c.has_keep = init.input_index("tkeep").or_else(|| init.output_index("tkeep")).is_some();
    c.id_bits = param(init, "ID_BITS", 4) as u32;
    c.dest_bits = param(init, "DEST_BITS", 4) as u32;
    c.user_per_byte = param(init, "USER_PER_BYTE", 1) as u32;
    c.continuous = param(init, "CONTINUOUS", 0) != 0;
    c.wakeup = init.input_index("twakeup").or_else(|| init.output_index("twakeup")).is_some();
    c.validate().unwrap_or_else(|e| panic!("amba: {}: {e}", init.instance));
    c
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

struct StreamPins {
    tvalid: Option<usize>,
    tready: Option<usize>,
    tdata: Option<usize>,
    tstrb: Option<usize>,
    tkeep: Option<usize>,
    tlast: Option<usize>,
    tid: Option<usize>,
    tdest: Option<usize>,
    tuser: Option<usize>,
    twakeup: Option<usize>,
}

impl StreamPins {
    /// `tx_out`: the Transmitter's signals are outputs of this module (a source), else inputs (sink, monitor).
    fn resolve(init: &Init<'_>, tx_out: bool, tready_out: bool) -> Self {
        let t = |n: &str| if tx_out { init.output_index(n) } else { init.input_index(n) };
        StreamPins {
            tvalid: t("tvalid"),
            tready: if tready_out { init.output_index("tready") } else { init.input_index("tready") },
            tdata: t("tdata"),
            tstrb: t("tstrb"),
            tkeep: t("tkeep"),
            tlast: t("tlast"),
            tid: t("tid"),
            tdest: t("tdest"),
            tuser: t("tuser"),
            twakeup: t("twakeup"),
        }
    }

    fn read_tx(&self, io: &Io<'_>, cfg: &StreamCfg) -> (StreamTx, XStream) {
        let (data, dx) = rd_bytes(io, self.tdata, cfg.data_bytes);
        let keep = if self.tkeep.is_some() { rd_u128(io, self.tkeep) } else { cfg.keep_mask() };
        let strb = if self.tstrb.is_some() { rd_u128(io, self.tstrb) } else { keep };
        let tx = StreamTx { tvalid: rd(io, self.tvalid) & 1 != 0, beat: Beat { data, strb, keep, last: if self.tlast.is_some() { rd(io, self.tlast) & 1 != 0 } else { true }, id: rd(io, self.tid) as u32, dest: rd(io, self.tdest) as u32, user: rd_u128(io, self.tuser) }, twakeup: rd(io, self.twakeup) & 1 != 0 };
        let x = XStream { tvalid: rd_x(io, self.tvalid), tready: rd_x(io, self.tready), ctl: [self.tstrb, self.tkeep, self.tlast, self.tid, self.tdest, self.tuser].iter().any(|&p| rd_x(io, p)), data: dx };
        (tx, x)
    }

    fn drive_tx(&self, io: &mut Io<'_>, tx: &StreamTx) {
        wr(io, self.tvalid, u64::from(tx.tvalid));
        wr_bytes(io, self.tdata, &tx.beat.data);
        wr_u128(io, self.tstrb, tx.beat.strb);
        wr_u128(io, self.tkeep, tx.beat.keep);
        wr(io, self.tlast, u64::from(tx.beat.last));
        wr(io, self.tid, u64::from(tx.beat.id));
        wr(io, self.tdest, u64::from(tx.beat.dest));
        wr_u128(io, self.tuser, tx.beat.user);
        wr(io, self.twakeup, u64::from(tx.twakeup));
    }
}

fn seed_of(init: &Init<'_>) -> u64 {
    init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64)
}

pub struct AxisSource {
    pins: StreamPins,
    src: StreamSource,
    aresetn: usize,
    done: Option<usize>,
}

impl Foreign for AxisSource {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = cfg_of(init);
        let seed = seed_of(init);
        let mut src = StreamSource::new(cfg.clone(), seed ^ 0x51, param(init, "VALID_PCT", 100) as u32);
        for p in random_packets(&cfg, seed, param(init, "N_PKTS", 50) as usize, param(init, "SPARSE", 0) != 0) {
            src.push(&p);
        }
        AxisSource { pins: StreamPins::resolve(init, true, false), src, aresetn: port_in(init, "aresetn"), done: init.output_index("done") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.drive_tx(io, &StreamTx::default());
        wr(io, self.done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let rdy = rd(io, self.pins.tready) & 1 != 0;
        self.src.clock(rn, rdy);
        self.pins.drive_tx(io, &self.src.sig);
        wr(io, self.done, u64::from(rn && self.src.idle()));
    }
}

pub struct AxisSink {
    pins: StreamPins,
    cfg: StreamCfg,
    sink: StreamSink,
    aresetn: usize,
    done: Option<usize>,
    fail: Option<usize>,
    expected: u64,
    name: String,
    reported: bool,
}

impl Foreign for AxisSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = cfg_of(init);
        let seed = seed_of(init);
        let mut sink = StreamSink::new(cfg.clone(), seed ^ 0xA7, param(init, "READY_PCT", 100) as u32);
        let n = param(init, "N_PKTS", 50) as usize;
        for p in random_packets(&cfg, seed, n, param(init, "SPARSE", 0) != 0) {
            sink.sb.expect(&p);
        }
        AxisSink { pins: StreamPins::resolve(init, false, true), cfg, sink, aresetn: port_in(init, "aresetn"), done: init.output_index("done"), fail: init.output_index("fail"), expected: n as u64, name: init.instance.to_string(), reported: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.pins.tready, 0);
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let (tx, _) = self.pins.read_tx(io, &self.cfg);
        self.sink.clock(rn, &tx);
        wr(io, self.pins.tready, u64::from(self.sink.tready));
        if !rn {
            return;
        }
        let done = self.sink.sb.packets >= self.expected;
        let failed = !self.sink.sb.errors.is_empty();
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.sink.sb.errors.iter().take(10) {
                    io.print(&format!("AMBA-AXIS {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AMBA-AXIS {}: FAIL\n", self.name));
            } else {
                io.print(&format!("AMBA-AXIS {}: PASS packets={} bytes={}\n", self.name, self.sink.sb.packets, self.sink.sb.bytes));
            }
        }
    }
}

pub struct AxisMonitor {
    pins: StreamPins,
    cfg: StreamCfg,
    ck: StreamChecker,
    aresetn: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for AxisMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = cfg_of(init);
        AxisMonitor { pins: StreamPins::resolve(init, false, false), ck: StreamChecker::new(cfg.clone()), cfg, aresetn: port_in(init, "aresetn"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let (tx, x) = self.pins.read_tx(io, &self.cfg);
        let rdy = rd(io, self.pins.tready) & 1 != 0;
        self.ck.sample(rn, &tx, rdy, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !self.flushed
        {
            self.flushed = true;
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!("AMBA-AXISMON {}: CLEAN transfers={} packets={} stalls={}\n", self.name, st.transfers, st.packets, st.stalls));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AMBA-AXISMON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}
