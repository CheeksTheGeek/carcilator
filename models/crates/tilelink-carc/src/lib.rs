// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `tilelink` models as Carcilator foreign modules: [`TlMaster`], [`TlSlave`] (uncached TL-UL / TL-UH), [`TlCacheC`] (a TL-C caching client),
//! [`TlHubC`] (the coherent hub, N links) and [`TlMonitor`] (the link checker, one instance per link).
//!
//! Each is clocked by `clock` and evaluated at its rising edge: it reads the pre-edge values of its inputs (what the other side drove during
//! the cycle that ends here, the contract of `tilelink`), calls the model's `clock` and sets its outputs. `reset` HIGH (or X) is reset.
//! The shell (`tools/tilelink/gen_shell.py`) declares exactly the ports of the configured links; the channel signals are named
//! `<channel>_<signal>` (`a_opcode`, `d_sink`, ...), with a `_<link>` suffix on the hub's ports.

pub mod bridge;
pub use bridge::{AxiToTlF, TlToAxiF};

use std::sync::{Mutex, OnceLock};

use carcilator_rt::foreign::{Foreign, Init, Io};
use tilelink::cache::{Cache, CacheCfg, CacheFault, Golden, LINE_BYTES, WORDS, init_byte, line_from_bytes};
use tilelink::check::Checker;
use tilelink::hub::{Hub, HubCfg, HubFault};
use tilelink::master::{Master, MasterCfg, Win};
use tilelink::net::NetMon;
use tilelink::slave::{Slave, SlaveCfg};
use tilelink::xbar::{AddrRange, Xbar, XbarCfg, XbarFault};
use tilelink::{Beat, Chan, ChX, Level, Link, MOut, Out, Perm, SOut, TlCfg, TlXf};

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

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("tilelink: {}: no input port `{name}`", init.instance))
}

fn reset(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 || io.input_has_x(i)
}

pub fn tl_cfg(init: &Init<'_>) -> TlCfg {
    let level = match param(init, "LEVEL", 1) {
        0 => Level::Ul,
        1 => Level::Uh,
        _ => Level::C,
    };
    let mut c = TlCfg::new(level, param(init, "DATA_BYTES", 8) as usize);
    c.addr_bits = param(init, "ADDR_BITS", 32) as u32;
    c.source_bits = param(init, "SOURCE_BITS", 4) as u32;
    c.sink_bits = param(init, "SINK_BITS", 3) as u32;
    c.max_size = param(init, "MAX_SIZE", i64::from(c.max_size)) as u8;
    c.agent_shift = param(init, "AGENT_SHIFT", 32) as u32;
    c
}

type P = (Option<usize>, Option<usize>);

/// Port indices of one channel.
#[derive(Clone, Default)]
struct ChPins {
    valid: P,
    ready: P,
    opcode: P,
    param: P,
    size: P,
    source: P,
    sink: P,
    address: P,
    mask: P,
    data: P,
    corrupt: P,
    denied: P,
}

impl ChPins {
    fn resolve(init: &Init<'_>, ch: char, suffix: &str) -> Self {
        let p = |n: &str| {
            let name = format!("{ch}_{n}{suffix}");
            (init.input_index(&name), init.output_index(&name))
        };
        ChPins { valid: p("valid"), ready: p("ready"), opcode: p("opcode"), param: p("param"), size: p("size"), source: p("source"), sink: p("sink"), address: p("address"), mask: p("mask"), data: p("data"), corrupt: p("corrupt"), denied: p("denied") }
    }

    fn present(&self) -> bool {
        self.valid.0.is_some() || self.valid.1.is_some()
    }

    fn read(&self, io: &Io<'_>, w: usize) -> Out {
        let (data, _) = rd_bytes(io, self.data.0, w);
        let (mb, _) = rd_bytes(io, self.mask.0, w.div_ceil(8).min(16));
        let mask = mb.iter().enumerate().fold(0u128, |a, (k, &v)| a | u128::from(v) << (8 * k));
        Out {
            valid: rd(io, self.valid.0) & 1 != 0,
            beat: Beat { opcode: rd(io, self.opcode.0) as u8, param: rd(io, self.param.0) as u8, size: rd(io, self.size.0) as u8, source: rd(io, self.source.0) as u32, sink: rd(io, self.sink.0) as u32, address: rd(io, self.address.0), mask, data, corrupt: rd(io, self.corrupt.0) & 1 != 0, denied: rd(io, self.denied.0) & 1 != 0 },
        }
    }

    fn payload_x(&self, io: &Io<'_>, w: usize) -> bool {
        let any = [self.opcode.0, self.param.0, self.size.0, self.source.0, self.sink.0, self.address.0, self.mask.0, self.corrupt.0, self.denied.0].iter().any(|&q| rd_x(io, q));
        any || rd_bytes(io, self.data.0, w).1
    }

    fn drive(&self, io: &mut Io<'_>, o: &Out, w: usize) {
        wr(io, self.valid.1, u64::from(o.valid));
        wr(io, self.opcode.1, u64::from(o.beat.opcode));
        wr(io, self.param.1, u64::from(o.beat.param));
        wr(io, self.size.1, u64::from(o.beat.size));
        wr(io, self.source.1, u64::from(o.beat.source));
        wr(io, self.sink.1, u64::from(o.beat.sink));
        wr(io, self.address.1, o.beat.address);
        if let Some(i) = self.mask.1 {
            let nb = w.div_ceil(8).min(16);
            let b: Vec<u8> = (0..nb).map(|k| (o.beat.mask >> (8 * k)) as u8).collect();
            let mut v = vec![0u64; nb.div_ceil(8).max(1)];
            for (k, &x) in b.iter().enumerate() {
                v[k / 8] |= u64::from(x) << (8 * (k % 8));
            }
            io.set_output_planes(i, &v, &vec![0u64; v.len()]);
        }
        let mut d = o.beat.data.clone();
        d.resize(w, 0);
        wr_bytes(io, self.data.1, &d);
        wr(io, self.corrupt.1, u64::from(o.beat.corrupt));
        wr(io, self.denied.1, u64::from(o.beat.denied));
    }

    fn ready(&self, io: &Io<'_>) -> bool {
        rd(io, self.ready.0) & 1 != 0
    }
}

/// The channels of one link.
#[derive(Clone, Default)]
struct LinkPins {
    a: ChPins,
    b: ChPins,
    c: ChPins,
    d: ChPins,
    e: ChPins,
}

impl LinkPins {
    fn resolve(init: &Init<'_>, suffix: &str) -> Self {
        LinkPins { a: ChPins::resolve(init, 'a', suffix), b: ChPins::resolve(init, 'b', suffix), c: ChPins::resolve(init, 'c', suffix), d: ChPins::resolve(init, 'd', suffix), e: ChPins::resolve(init, 'e', suffix) }
    }

    /// What the slave interface drives (read by a master side): B, D, and the readies of A, C, E.
    fn read_s(&self, io: &Io<'_>, w: usize) -> SOut {
        SOut { b: self.b.read(io, w), d: self.d.read(io, w), a_ready: self.a.ready(io), c_ready: self.c.ready(io), e_ready: self.e.ready(io) }
    }

    /// What the master interface drives (read by a slave side): A, C, E, and the readies of B, D.
    fn read_m(&self, io: &Io<'_>, w: usize) -> MOut {
        MOut { a: self.a.read(io, w), c: self.c.read(io, w), e: self.e.read(io, w), b_ready: self.b.ready(io), d_ready: self.d.ready(io) }
    }

    fn drive_m(&self, io: &mut Io<'_>, m: &MOut, w: usize) {
        self.a.drive(io, &m.a, w);
        self.c.drive(io, &m.c, w);
        self.e.drive(io, &m.e, w);
        wr(io, self.b.ready.1, u64::from(m.b_ready));
        wr(io, self.d.ready.1, u64::from(m.d_ready));
    }

    fn drive_s(&self, io: &mut Io<'_>, s: &SOut, w: usize) {
        self.b.drive(io, &s.b, w);
        self.d.drive(io, &s.d, w);
        wr(io, self.a.ready.1, u64::from(s.a_ready));
        wr(io, self.c.ready.1, u64::from(s.c_ready));
        wr(io, self.e.ready.1, u64::from(s.e_ready));
    }

    fn xflags(&self, io: &Io<'_>, w: usize) -> TlXf {
        let mut x = TlXf::default();
        for (i, c) in [&self.a, &self.b, &self.c, &self.d, &self.e].into_iter().enumerate() {
            if c.present() {
                x.ch[i] = ChX { valid: rd_x(io, c.valid.0), ready: rd_x(io, c.ready.0), payload: rd(io, c.valid.0) & 1 != 0 && c.payload_x(io, w) };
            }
        }
        x
    }

    fn link(&self, io: &Io<'_>, w: usize) -> Link {
        Link::of(&self.read_m(io, w), &self.read_s(io, w))
    }
}

fn plus_i64(init: &Init<'_>, name: &str, default: i64) -> i64 {
    init.plusarg(name).and_then(|v| v.parse::<i64>().ok()).unwrap_or(default)
}

/// `n` windows named `<prefix><k>_LO` / `<prefix><k>_HI`.
fn window_list(init: &Init<'_>, prefix: &str, n: i64) -> Vec<Win> {
    (0..n).map(|k| Win { lo: param(init, &format!("{prefix}{k}_LO"), 0) as u64, hi: param(init, &format!("{prefix}{k}_HI"), 0) as u64 }).collect()
}

fn windows(init: &Init<'_>, lo: &str, hi: &str) -> Vec<Win> {
    let (l, h) = (param(init, lo, 0) as u64, param(init, hi, 0) as u64);
    if h > l { vec![Win { lo: l, hi: h }] } else { Vec::new() }
}

// ---------------------------------------------------------------------------------------------------------------------
// uncached master and slave

/// Uncached Master with optional pin fault injection (`FAULT` or `+TL_FAULT=n`): 1 `a_address` misaligned on every 7th operation larger than a
/// byte (A-3), 2 `a_mask` with an inactive lane HIGH on every 5th operation smaller than the bus (A-5), 3 `a_address` changed on the second beat of
/// every burst (H-3), 4 a reserved `a_param` on every 6th Get (A-2).
pub struct TlMaster {
    pins: LinkPins,
    m: Master,
    rst: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    max_cycles: u64,
    cycle: u64,
    fault: i64,
    nops: u32,
    beat_in_msg: u32,
    faulted: u32,
}

impl Foreign for TlMaster {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = tl_cfg(init);
        let mut c = MasterCfg::new(cfg);
        c.seed = plus_i64(init, "TL_SEED=", param(init, "SEED", 1)) as u64;
        c.n_ops = plus_i64(init, "TL_OPS=", param(init, "N_OPS", 300)) as u32;
        c.addr_lo = param(init, "ADDR_LO", 0) as u64;
        c.addr_hi = param(init, "ADDR_HI", 0x2000) as u64;
        c.max_out = param(init, "MAX_OUT", 6) as usize;
        c.valid_pct = param(init, "VALID_PCT", 80) as u32;
        c.d_ready_pct = param(init, "D_READY_PCT", 75) as u32;
        c.max_size = param(init, "OP_SIZE", i64::from(c.max_size)) as u8;
        c.denied = windows(init, "DENY_LO", "DENY_HI");
        c.corrupt = windows(init, "CORRUPT_LO", "CORRUPT_HI");
        if param(init, "ATOMICS", 1) == 0 {
            c.arith_pct = 0;
            c.logic_pct = 0;
        }
        // private read-write windows (`NR`, `R<k>_LO/HI`: the master owns those bytes) and read-only shared windows (`NRO`, `RO<k>_LO/HI`, `RO_PCT`)
        c.ranges = window_list(init, "R", param(init, "NR", 0));
        c.ro = window_list(init, "RO", param(init, "NRO", 0));
        c.ro_pct = param(init, "RO_PCT", 0) as u32;
        let fault = plus_i64(init, "TL_FAULT=", param(init, "FAULT", 0));
        let mut m = Master::new(c);
        if param(init, "PRELOAD", 0) != 0 {
            m.preload(&|a| init_byte(0x8000_0000, a));
        }
        TlMaster { pins: LinkPins::resolve(init, ""), m, rst: port_in(init, "reset"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, cycle: 0, fault, nops: 0, beat_in_msg: 0, faulted: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let w = self.m.cfg.cfg.data_bytes;
        self.pins.drive_m(io, &MOut::default(), w);
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let cfg = self.m.cfg.cfg.clone();
        let w = cfg.data_bytes;
        let rst = reset(io, self.rst);
        let s = self.pins.read_s(io, w);
        let prev = self.m.out.a.clone();
        let accepted = prev.valid && s.a_ready;
        if accepted {
            self.beat_in_msg += 1;
            if self.beat_in_msg >= cfg.beats(prev.beat.size, tilelink::has_data(Chan::A, prev.beat.opcode)) {
                self.beat_in_msg = 0;
            }
        }
        self.m.clock(rst, &s);
        let mut o = self.m.out.clone();
        if self.fault != 0 && !rst && o.a.valid {
            let repeat = prev.valid && !accepted;
            let first = self.beat_in_msg == 0 && !repeat;
            if first {
                self.nops += 1;
            }
            let beats = cfg.beats(o.a.beat.size, tilelink::has_data(Chan::A, o.a.beat.opcode));
            let b = &mut o.a.beat;
            match self.fault {
                1 if self.beat_in_msg == 0 && self.nops.is_multiple_of(7) && b.size > 0 => {
                    b.address |= 1;
                    self.faulted += 1;
                }
                2 if self.beat_in_msg == 0 && self.nops.is_multiple_of(5) && b.size < cfg.log2w() => {
                    b.mask |= !cfg.active(b.address, b.size) & cfg.mask_all();
                    self.faulted += 1;
                }
                3 if beats > 1 && self.beat_in_msg == 1 => {
                    b.address ^= 1 << b.size;
                    self.faulted += 1;
                }
                4 if self.beat_in_msg == 0 && b.opcode == tilelink::A_GET && self.nops.is_multiple_of(6) => {
                    b.param = 1;
                    self.faulted += 1;
                }
                _ => {}
            }
        }
        self.pins.drive_m(io, &o, w);
        if rst {
            return;
        }
        self.cycle += 1;
        let done = self.m.done();
        let failed = !self.m.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.m.errors.iter().take(10) {
                    io.print(&format!("TL-MST {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("TL-MST {}: FAIL ({} scoreboard errors, done={done}, cycle {}, pin faults injected {})\n", self.name, self.m.errors.len(), self.cycle, self.faulted));
            } else {
                let st = &self.m.stats;
                io.print(&format!("TL-MST {}: PASS gets={} put_full={} put_partial={} arith={} logic={} intents={} bursts={} denied={} corrupt={} max_inflight={} out_of_order={} ro_gets={} cycles={} pin_faults={}\n", self.name, st.gets, st.puts_full, st.puts_partial, st.arith, st.logic, st.intents, st.bursts, st.denied, st.corrupt, st.max_inflight, st.out_of_order, st.ro_gets, self.cycle, self.faulted));
            }
        }
    }
}

pub struct TlSlave {
    pins: LinkPins,
    s: Slave,
    rst: usize,
}

impl Foreign for TlSlave {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = tl_cfg(init);
        let mut c = SlaveCfg::new(cfg);
        c.seed = param(init, "SEED", 1) as u64;
        c.a_ready_pct = param(init, "A_READY_PCT", 75) as u32;
        c.lat = (param(init, "LAT_LO", 1) as u32, param(init, "LAT_HI", 6) as u32);
        c.reorder = param(init, "REORDER", 1) != 0;
        c.gap_pct = param(init, "GAP_PCT", 20) as u32;
        c.denied = windows(init, "DENY_LO", "DENY_HI");
        c.corrupt = windows(init, "CORRUPT_LO", "CORRUPT_HI");
        TlSlave { pins: LinkPins::resolve(init, ""), s: Slave::new(c), rst: port_in(init, "reset") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let w = self.s.cfg.cfg.data_bytes;
        self.pins.drive_s(io, &SOut::default(), w);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = self.s.cfg.cfg.data_bytes;
        let rst = reset(io, self.rst);
        let m = self.pins.read_m(io, w);
        self.s.clock(rst, &m);
        self.pins.drive_s(io, &self.s.out, w);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// monitor

/// The link checker. With `TAP_CLIENT` >= 0 it also taps the link of a caching agent that reports nothing itself (an RTL client): the golden learns
/// the words in `TAP_OWN_LO..TAP_OWN_HI` that agent writes back (ProbeAckData / ReleaseData), every other word it writes back and every word
/// of every GrantData it receives must equal the golden, and its permissions (as the checker tracks them from the Grant / ProbeAck / Release
/// messages) are reported to the golden's single-writer check. `N_LINES` blocks at `TAP_BASE`.
pub struct TlMonitor {
    pins: LinkPins,
    ck: Checker,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
    tap: Option<Tap>,
}

struct Tap {
    golden: Golden,
    client: usize,
    base: u64,
    n_lines: usize,
    own: std::ops::Range<usize>,
    c_rx: Vec<Beat>,
    d_rx: Vec<Beat>,
    /// address of the Acquire of each source in flight (a Grant carries no address)
    acquires: std::collections::HashMap<u32, u64>,
    /// the client reports its stores (`st_valid` / `st_line` / `st_val` pins): its words are compared everywhere, not learned
    st: Option<(usize, usize, usize)>,
    perms: Vec<Perm>,
    errors: Vec<String>,
    writebacks: u64,
    grants_checked: u64,
}

impl Tap {
    fn line_of(&self, addr: u64) -> Option<usize> {
        let l = addr.checked_sub(self.base)? as usize / LINE_BYTES;
        (l < self.n_lines).then_some(l)
    }

    /// Accumulate the beats of channel `chan` accepted at this edge; returns the complete message when its last beat arrives.
    fn collect(rx: &mut Vec<Beat>, cfg: &TlCfg, chan: Chan, ch: &tilelink::Ch) -> Option<Vec<Beat>> {
        if !ch.fire() {
            return None;
        }
        rx.push(ch.beat.clone());
        let need = cfg.beats(rx[0].size, tilelink::has_data(chan, rx[0].opcode)) as usize;
        (rx.len() == need).then(|| std::mem::take(rx))
    }

    /// A store the client reported (one pulse per store): the golden's value of its word.
    fn store(&mut self, line: usize, v: u64) {
        if line < self.n_lines {
            self.golden.store(line, self.own.start, v);
        }
    }

    fn sample(&mut self, ck: &Checker, link: &Link) {
        let cfg = ck.cfg().clone();
        if link.a.fire() && matches!(link.a.beat.opcode, tilelink::A_ACQUIRE_BLOCK | tilelink::A_ACQUIRE_PERM) {
            self.acquires.insert(link.a.beat.source, link.a.beat.address);
        }
        if let Some(m) = Self::collect(&mut self.c_rx, &cfg, Chan::C, &link.c)
            && matches!(m[0].opcode, tilelink::C_PROBE_ACK_DATA | tilelink::C_RELEASE_DATA)
            && let Some(line) = self.line_of(m[0].address)
        {
            let bytes: Vec<u8> = m.iter().flat_map(|b| b.data.clone()).collect();
            let data = line_from_bytes(&bytes);
            let bad = self.golden.observe_writeback(line, &data, self.own.clone(), self.st.is_none());
            self.writebacks += 1;
            for w in bad {
                self.errors.push(format!("client {} wrote back line {line} with word {w} = {:#x}, golden {:#x}", self.client, data[w], self.golden.word(line, w)));
            }
        }
        if let Some(m) = Self::collect(&mut self.d_rx, &cfg, Chan::D, &link.d)
            && matches!(m[0].opcode, tilelink::D_GRANT | tilelink::D_GRANT_DATA)
        {
            let addr = self.acquires.remove(&m[0].source);
            if m[0].opcode == tilelink::D_GRANT_DATA
                && let Some(line) = addr.and_then(|a| self.line_of(a))
            {
            let bytes: Vec<u8> = m.iter().flat_map(|b| b.data.clone()).collect();
            let l = line_from_bytes(&bytes);
            self.grants_checked += 1;
            if let Some(w) = (0..WORDS).find(|&w| l[w] != self.golden.word(line, w)) {
                self.errors.push(format!("GrantData into client {} for line {line} has word {w} = {:#x}, golden {:#x}", self.client, l[w], self.golden.word(line, w)));
            }
            }
        }
        for line in 0..self.n_lines {
            let p = ck.perm_of(self.base + (line * LINE_BYTES) as u64);
            if p != self.perms[line] {
                self.perms[line] = p;
                self.errors.extend(self.golden.report_perm(self.client, line, p));
            }
        }
    }
}

impl Foreign for TlMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = tl_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        let tap_client = param(init, "TAP_CLIENT", -1);
        let n_lines = param(init, "N_LINES", 4) as usize;
        let tap = (tap_client >= 0).then(|| Tap {
            golden: golden(init),
            client: tap_client as usize,
            base: param(init, "TAP_BASE", 0x8000_0000) as u64,
            n_lines,
            own: param(init, "TAP_OWN_LO", 4) as usize..param(init, "TAP_OWN_HI", 8) as usize,
            c_rx: Vec::new(),
            d_rx: Vec::new(),
            acquires: std::collections::HashMap::new(),
            st: init.input_index("st_valid").zip(init.input_index("st_line")).zip(init.input_index("st_val")).map(|((a, b), c)| (a, b, c)),
            perms: vec![Perm::N; n_lines],
            errors: Vec::new(),
            writebacks: 0,
            grants_checked: 0,
        });
        TlMonitor { pins: LinkPins::resolve(init, ""), ck: Checker::new(cfg), rst: port_in(init, "reset"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false, tap }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = self.ck.cfg().data_bytes;
        let rst = reset(io, self.rst);
        let link = self.pins.link(io, w);
        let x = self.pins.xflags(io, w);
        self.ck.sample(rst, &link, &x);
        let mut tap_errors = 0;
        if let Some(t) = &mut self.tap {
            if !rst {
                let before = t.errors.len();
                if let Some((v, l, d)) = t.st
                    && rd(io, Some(v)) & 1 != 0
                    && !rd_x(io, Some(v))
                {
                    let (line, val) = (rd(io, Some(l)) as usize, rd(io, Some(d)));
                    t.store(line, val);
                }
                t.sample(&self.ck, &link);
                for e in &t.errors[before..] {
                    io.print(&format!("TL-TAP {}: SCOREBOARD {e}\n", self.name));
                }
            }
            tap_errors = t.errors.len();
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
                let tap = self.tap.as_ref().map(|t| format!(" tap_writebacks={} tap_grants_checked={}", t.writebacks, t.grants_checked)).unwrap_or_default();
                io.print(&format!("TL-MON {}: CLEAN messages(A,B,C,D,E)={:?} bursts={:?} reordered={} denied={} corrupt_beats={} atomics={} hints={} grants={} probes={} releases={} max_inflight={} samples={}{tap}\n", self.name, st.messages, st.bursts, st.reordered, st.denied, st.corrupt_beats, st.atomics, st.hints, st.grants, st.probes, st.releases, st.max_inflight, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("TL-MON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, (self.ck.violations.len() + tap_errors) as u64);
    }
}

/// The same monitor under another class name: the generated model identifies a foreign class by its port signature, so a testbench that needs
/// monitors of links with different widths (the two sides of a crossbar) declares them with different classes.
macro_rules! alias_foreign {
    ($(#[$m:meta])* $name:ident => $t:ty) => {
        $(#[$m])*
        pub struct $name($t);
        impl Foreign for $name {
            const CLOCKED: bool = <$t as Foreign>::CLOCKED;
            fn new(init: &Init<'_>) -> Self {
                $name(<$t as Foreign>::new(init))
            }
            fn reset(&mut self, io: &mut Io<'_>) {
                self.0.reset(io)
            }
            fn eval(&mut self, io: &mut Io<'_>) {
                self.0.eval(io)
            }
        }
    };
}

alias_foreign!(/// [`TlMonitor`] for a second link signature.
    TlMonitorB => TlMonitor);
alias_foreign!(/// [`TlMonitor`] for a third link signature.
    TlMonitorC => TlMonitor);

// ---------------------------------------------------------------------------------------------------------------------
// crossbar and its monitor

fn xbar_cfg(init: &Init<'_>) -> XbarCfg {
    let inner = tl_cfg(init);
    let n_in = param(init, "N_IN", 2) as usize;
    let n_out = param(init, "N_OUT", 2) as usize;
    let map = (0..param(init, "NR", 0)).map(|k| AddrRange { lo: param(init, &format!("R{k}_LO"), 0) as u64, hi: param(init, &format!("R{k}_HI"), 0) as u64, out: param(init, &format!("R{k}_OUT"), 0) as usize }).collect();
    let mut c = XbarCfg::new(inner, n_in, n_out, map);
    c.seed = param(init, "SEED", 7) as u64;
    c.depth = param(init, "DEPTH", 10) as usize;
    c.valid_pct = param(init, "VALID_PCT", 85) as u32;
    c.ready_pct = param(init, "READY_PCT", 85) as u32;
    c
}

fn link_set(init: &Init<'_>, prefix: &str, n: usize) -> Vec<LinkPins> {
    (0..n).map(|i| LinkPins::resolve(init, &format!("_{prefix}{i}"))).collect()
}

/// The crossbar: inner links `_i<k>` (it is the slave there), outer links `_o<k>` (it is the master there). Fault (`FAULT` or `+TL_XFAULT=n`, armed
/// after `WARM` cycles): 1 requests to the next slave (N-1), 2 no master prefix in the outer source (N-2), 3 forwarded address altered (N-3), 4 responses to
/// the next master (N-4), 5 no slave prefix in the inner sink of a Grant (N-5), 6 probes to the next master (N-6), 7 a request to an unmapped address
/// forwarded to outer link 0 instead of answered denied (N-7), 8 the decode-error response is not denied (N-7).
pub struct TlXbar {
    ins: Vec<LinkPins>,
    outs: Vec<LinkPins>,
    x: Xbar,
    rst: usize,
    cycle: u64,
    warm: u64,
    fault: i64,
}

impl Foreign for TlXbar {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut c = xbar_cfg(init);
        let fault = plus_i64(init, "TL_XFAULT=", param(init, "FAULT", 0));
        c.fault = match fault {
            1 => Some(XbarFault::Misroute),
            2 => Some(XbarFault::SourceNoPrefix),
            3 => Some(XbarFault::AddrAltered),
            4 => Some(XbarFault::RespWrongMaster),
            5 => Some(XbarFault::SinkNoPrefix),
            6 => Some(XbarFault::ProbeWrongMaster),
            7 => Some(XbarFault::DecodeRouted),
            8 => Some(XbarFault::DecodeNotDenied),
            _ => None,
        };
        TlXbar { ins: link_set(init, "i", c.n_in), outs: link_set(init, "o", c.n_out), x: Xbar::new(c), rst: port_in(init, "reset"), cycle: 0, warm: param(init, "WARM", 600) as u64, fault }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let w = self.x.cfg.inner.data_bytes;
        for p in &self.ins {
            p.drive_s(io, &SOut::default(), w);
        }
        for p in &self.outs {
            p.drive_m(io, &MOut::default(), w);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = self.x.cfg.inner.data_bytes;
        let rst = reset(io, self.rst);
        let ms: Vec<MOut> = self.ins.iter().map(|p| p.read_m(io, w)).collect();
        let ss: Vec<SOut> = self.outs.iter().map(|p| p.read_s(io, w)).collect();
        self.x.clock(rst, &ms, &ss);
        for (p, o) in self.ins.iter().zip(&self.x.ins) {
            p.drive_s(io, o, w);
        }
        for (p, o) in self.outs.iter().zip(&self.x.outs) {
            p.drive_m(io, o, w);
        }
        if rst {
            return;
        }
        self.cycle += 1;
        if self.fault != 0 && self.cycle == self.warm {
            self.x.arm_fault();
        }
    }
}

/// The crossbar monitor (rules N-1 .. N-6): every port of the crossbar's links as an input.
pub struct TlXbarMon {
    ins: Vec<LinkPins>,
    outs: Vec<LinkPins>,
    mon: NetMon,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for TlXbarMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let c = xbar_cfg(init);
        TlXbarMon { ins: link_set(init, "i", c.n_in), outs: link_set(init, "o", c.n_out), mon: NetMon::new(c), rst: port_in(init, "reset"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = self.mon.cfg().inner.data_bytes;
        let rst = reset(io, self.rst);
        let ins: Vec<Link> = self.ins.iter().map(|p| p.link(io, w)).collect();
        let outs: Vec<Link> = self.outs.iter().map(|p| p.link(io, w)).collect();
        self.mon.sample(rst, &ins, &outs);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            if self.mon.violations.is_empty() {
                io.print(&format!("TL-NET {}: CLEAN matched(A,B,C,D,E)={:?} decode_errors={}\n", self.name, self.mon.stats.matched, self.mon.stats.decode));
            }
        }
        for v in &self.mon.violations[self.reported..] {
            io.print(&format!("TL-NET {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.mon.violations.len();
        wr(io, self.violations_out, self.mon.violations.len() as u64);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// TL-C: caching client and hub

static GOLDEN: OnceLock<Mutex<Option<Golden>>> = OnceLock::new();

/// The golden shared by the clients and the hub of the (one) system of this simulation.
fn golden(init: &Init<'_>) -> Golden {
    let cell = GOLDEN.get_or_init(|| Mutex::new(None));
    let mut g = cell.lock().expect("golden");
    g.get_or_insert_with(|| Golden::with_words(param(init, "G_LINES", param(init, "N_LINES", 4)) as usize, param(init, "G_CLIENTS", 2) as usize, param(init, "CMP_WORDS", WORDS as i64) as usize)).clone()
}

/// TL-C caching client. Fault (`FAULT` or `+TL_CFAULT=n`, armed after `WARM` cycles): 1 a ProbeAck with a wrong transition (C-5), 2 a GrantAck with
/// the wrong sink (E-1), 3 a forwarded Get answered with AccessAck (U-1), 4 a forwarded access answered with a smaller size (U-2).
pub struct TlCacheC {
    pins: LinkPins,
    c: Cache,
    rst: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    cycle: u64,
    warm: u64,
    max_cycles: u64,
    fault: i64,
}

impl Foreign for TlCacheC {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut tc = tl_cfg(init);
        tc.level = Level::C;
        let n_lines = param(init, "N_LINES", 4) as usize;
        let mut c = CacheCfg::new(tc, param(init, "ID", 0) as usize, n_lines);
        c.seed = plus_i64(init, "TL_SEED=", param(init, "SEED", 1) + c.id as i64) as u64;
        c.n_ops = plus_i64(init, "TL_OPS=", param(init, "N_OPS", 300)) as u32;
        c.issue_pct = param(init, "ISSUE_PCT", 30) as u32;
        c.store_pct = param(init, "STORE_PCT", 35) as u32;
        c.storeline_pct = param(init, "STORELINE_PCT", 5) as u32;
        c.evict_pct = param(init, "EVICT_PCT", 20) as u32;
        c.words = (param(init, "WORD_LO", 0) as usize, param(init, "WORD_HI", WORDS as i64) as usize);
        let fault = plus_i64(init, "TL_CFAULT=", param(init, "FAULT", 0));
        c.fault = match fault {
            1 => Some(CacheFault::BadProbeAckParam),
            2 => Some(CacheFault::BadGrantAckSink),
            3 => Some(CacheFault::BadUpdateOpcode),
            4 => Some(CacheFault::BadUpdateSize),
            _ => None,
        };
        let g = golden(init);
        TlCacheC { pins: LinkPins::resolve(init, ""), c: Cache::new(c, g), rst: port_in(init, "reset"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, cycle: 0, warm: param(init, "WARM", 400) as u64, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, fault }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let w = self.c.cfg.cfg.data_bytes;
        self.pins.drive_m(io, &MOut::default(), w);
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = self.c.cfg.cfg.data_bytes;
        let rst = reset(io, self.rst);
        let s = self.pins.read_s(io, w);
        self.c.clock(rst, &s);
        self.pins.drive_m(io, &self.c.out, w);
        if rst {
            return;
        }
        self.cycle += 1;
        if self.fault != 0 && self.cycle == self.warm {
            self.c.arm_fault();
        }
        let done = self.c.done();
        let failed = !self.c.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.c.errors.iter().take(10) {
                    io.print(&format!("TL-CACHE {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("TL-CACHE {}: FAIL ({} scoreboard errors, done={done}, cycle {})\n", self.name, self.c.errors.len(), self.cycle));
            } else {
                let st = &self.c.stats;
                io.print(&format!("TL-CACHE {}: PASS loads={} stores={} store_lines={} evicts={} acquire_block={} acquire_perm={} btot={} grants={} grant_data={} probes={} probe_ack_data={} releases={} release_data={} deferred_probes={} probes_while_acquiring={} updates={} updates_not_performed={} cycles={}\n", self.name, st.loads, st.stores, st.store_lines, st.evicts, st.acquire_block, st.acquire_perm, st.btot, st.grants, st.grant_data, st.probes, st.probe_ack_data, st.releases, st.release_data, st.deferred_probes, st.probes_while_acquiring, st.updates, st.updates_not_performed, self.cycle));
            }
        }
    }
}

/// The coherent hub on N links (ports suffixed `_<link>`). Fault (`FAULT` or `+TL_FAULT=n`, armed after `WARM` cycles): 1 dirty ProbeAckData
/// discarded (data scoreboard), 2 a holder not probed (single-writer scoreboard), 3 a Grant for NtoT with cap toB (D-8). At `flush` the hub checks
/// memory and directory against the golden. Faults 4 (uncached writes executed without probing the holders) and 5 (uncached Gets served without
/// probing a Trunk holder) are caught by the golden. `AGENTS` / `AGENT_SHIFT`: several agents behind each link (a crossbar in front).
pub struct TlHubC {
    pins: Vec<LinkPins>,
    h: Hub,
    golden: Golden,
    rst: usize,
    flush: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
    cycle: u64,
    warm: u64,
    fault: i64,
}

impl Foreign for TlHubC {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut tc = tl_cfg(init);
        tc.level = Level::C;
        let n = param(init, "N_CLIENTS", 2) as usize;
        let mut c = HubCfg::new(tc, n, param(init, "N_LINES", 4) as usize);
        c.seed = param(init, "SEED", 99) as u64;
        c.base = param(init, "BASE", 0x8000_0000) as u64;
        c.line_off = param(init, "LINE_OFF", 0) as usize;
        c.agents_per_link = param(init, "AGENTS", 1) as usize;
        c.agent_shift = param(init, "AGENT_SHIFT", 32) as u32;
        c.fwd_pct = param(init, "FWD_PCT", 0) as u32;
        c.fault_agent = usize::try_from(param(init, "FAULT_AGENT", -1)).ok();
        let fault = plus_i64(init, "TL_HFAULT=", param(init, "FAULT", 0));
        c.fault = match fault {
            1 => Some(HubFault::StaleData),
            2 => Some(HubFault::MissingProbe),
            3 => Some(HubFault::GrantTooWeak),
            4 => Some(HubFault::UncachedWriteNoProbe),
            5 => Some(HubFault::UncachedGetNoProbe),
            _ => None,
        };
        let g = golden(init);
        TlHubC { pins: (0..n).map(|i| LinkPins::resolve(init, &format!("_{i}"))).collect(), h: Hub::new(c).with_golden(g.clone()), golden: g, rst: port_in(init, "reset"), flush: init.input_index("flush"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: 0, flushed: false, cycle: 0, warm: param(init, "WARM", 400) as u64, fault }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let w = self.h.cfg.cfg.data_bytes;
        for p in &self.pins {
            p.drive_s(io, &SOut::default(), w);
        }
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = self.h.cfg.cfg.data_bytes;
        let rst = reset(io, self.rst);
        let ms: Vec<MOut> = self.pins.iter().map(|p| p.read_m(io, w)).collect();
        self.h.clock(rst, &ms);
        for (p, o) in self.pins.iter().zip(&self.h.outs) {
            p.drive_s(io, o, w);
        }
        if rst {
            return;
        }
        self.cycle += 1;
        if self.fault != 0 && self.cycle == self.warm {
            self.h.arm_fault();
        }
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            let hub = &self.h;
            let off = hub.cfg.line_off;
            let errs = self.golden.flush_check_lines(off..off + hub.cfg.n_lines, &|l| hub.mem_line(l - off), &|l, c| hub.dir_perm(l - off, c));
            for e in errs.iter().chain(self.h.errors.iter()) {
                io.print(&format!("TL-HUB {}: SCOREBOARD flush: {e}\n", self.name));
            }
            if errs.is_empty() && self.h.errors.is_empty() {
                let st = &self.h.stats;
                io.print(&format!("TL-HUB {}: CLEAN acquires={} probes={} probe_ack_data={} grants={} grant_data={} release_acks={} exclusive_grants={} max_active={} waits_on_line={} accesses={} probed_for_access={} forwards={} forward_fallbacks={} hints={} fwd_ops={:?} golden_stores={}\n", self.name, st.acquires, st.probes, st.probe_ack_data, st.grants, st.grant_data, st.release_acks, st.exclusive_grants, st.max_active, st.waits_on_line, st.accesses, st.probed_for_access, st.forwards, st.forward_fallbacks, st.hints, st.fwd_ops, self.golden.stores()));
            }
        }
        if self.h.errors.len() > self.reported {
            for e in &self.h.errors[self.reported..] {
                io.print(&format!("TL-HUB {}: SCOREBOARD {e}\n", self.name));
            }
            self.reported = self.h.errors.len();
        }
        wr(io, self.fail, u64::from(!self.h.errors.is_empty()));
    }
}
