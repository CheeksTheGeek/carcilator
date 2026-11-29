// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The multi-master interconnect of `wishbone::intercon` and its monitor as Carcilator foreign modules.
//!
//! Both take the N master links and the M slave links as FLAT vectors: a signal of master `i` is the slice `[i * w +: w]` of `m_<name>`, a signal of
//! slave `j` the slice `[j * w +: w]` of `s_<name>` (`w` = the signal's width). Port names:
//! `m_cyc m_stb m_we m_adr m_sel m_dat_w m_cti m_bte m_lock` (driven by the masters), `m_ack m_err m_dat_r` (what the masters see),
//! `s_cyc s_stb s_we s_adr s_sel s_dat_w s_cti s_bte s_lock` (what the slaves see), `s_ack s_err s_dat_r` (driven by the slaves), `gnt` (`M * N` bits:
//! `gnt[j * N + i]` = master `i` is granted slave `j`).
//!
//! [`WbIcArb`] (clocked: the grant register, output `gnt`) and [`WbIcRoute`] (combinational: the multiplexers, input `gnt`) are the model, split like
//! the RTL it is compared with (parameters `MASTERS`, `SLAVES`, `DATA_BYTES`, `ADR_BITS`, `W<j>_LO` / `W<j>_HI` (word-address window of slave `j`),
//! `SHARED`, `RR`, `SLICE`; `+IC_FAULT=n` or `FAULT`: 1 steal the grant during a lock (ARB-1, arbiter), 2 termination also to a waiting master
//! (ARB-2, router), 3 address bit 0 flipped on writes (ARB-3, router), 4 a second master reported granted (ARB-4, arbiter)). [`WbIcMonitor`]: a link checker on every master and slave
//! link plus the interconnect checker (`Checker::sample_ic`); it reads `gnt` from the interconnect under test (RTL or model).

use carcilator_rt::foreign::{Foreign, Init, Io};
use wishbone::check::{Checker, IcSample};
use wishbone::intercon::{IcCfg, IcFault, Intercon};
use wishbone::{WbCfg, WbM, WbS, WbXf};

use crate::{param, port_in, reset, wb_cfg};

/// Bits `[lo, lo + w)` of input `p` as an integer (`w` <= 64; X bits read as 0).
fn get(io: &Io<'_>, p: Option<usize>, lo: usize, w: usize) -> u64 {
    let Some(i) = p else { return 0 };
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let bit = |k: usize| -> u64 { (v.get(k / 64).copied().unwrap_or(0) & !u.get(k / 64).copied().unwrap_or(0)) >> (k % 64) & 1 };
    (0..w).fold(0u64, |a, k| a | bit(lo + k) << k)
}

/// A vector output under construction.
struct Vecw {
    words: Vec<u64>,
}

impl Vecw {
    fn new(bits: usize) -> Self {
        Vecw { words: vec![0; bits.div_ceil(64).max(1)] }
    }
    fn put(&mut self, lo: usize, w: usize, val: u64) {
        for k in 0..w {
            if val >> k & 1 != 0 {
                self.words[(lo + k) / 64] |= 1 << ((lo + k) % 64);
            }
        }
    }
    fn drive(&self, io: &mut Io<'_>, p: Option<usize>) {
        if let Some(i) = p {
            io.set_output_planes(i, &self.words, &vec![0u64; self.words.len()]);
        }
    }
}

type Pin = (Option<usize>, Option<usize>);
/// (name, nominal width, ports): one flat signal.
type Sig = (&'static str, usize, Pin);

/// Port indices of the flat interface (input, output).
#[derive(Clone, Default)]
struct IcPins {
    m: Vec<Sig>,
    s: Vec<Sig>,
    gnt: Pin,
}

const MNAMES: [(&str, usize); 9] = [("cyc", 1), ("stb", 1), ("we", 1), ("adr", 0), ("sel", 0), ("dat_w", 0), ("cti", 3), ("bte", 2), ("lock", 1)];
const RNAMES: [(&str, usize); 3] = [("ack", 1), ("err", 1), ("dat_r", 0)];

struct Geom {
    n: usize,
    m: usize,
    db: usize,
    adr: usize,
}

impl Geom {
    fn of(init: &Init<'_>, cfg: &WbCfg) -> Self {
        Geom { n: param(init, "MASTERS", 3) as usize, m: param(init, "SLAVES", 2) as usize, db: cfg.data_bytes, adr: cfg.adr_bits as usize }
    }
    /// width of a master-driven signal
    fn mw(&self, name: &str, w: usize) -> usize {
        match name {
            "adr" => self.adr,
            "sel" => self.db,
            "dat_w" | "dat_r" => 8 * self.db,
            _ => w,
        }
    }
}

impl IcPins {
    fn resolve(init: &Init<'_>) -> Self {
        let find = |p: &str, n: &'static str, w: usize| (n, w, (init.input_index(&format!("{p}_{n}")), init.output_index(&format!("{p}_{n}"))));
        let mut pins = IcPins::default();
        for (n, w) in MNAMES {
            pins.m.push(find("m", n, w));
            pins.s.push(find("s", n, w));
        }
        for (n, w) in RNAMES {
            pins.m.push(find("m", n, w));
            pins.s.push(find("s", n, w));
        }
        pins.gnt = (init.input_index("gnt"), init.output_index("gnt"));
        pins
    }

    fn pin(list: &[Sig], name: &str) -> Pin {
        list.iter().find(|x| x.0 == name).map_or((None, None), |x| x.2)
    }

    /// The signals master `i` (or slave `j`) drives, read from the flat inputs: `side` is `m` (masters) or `s` (slaves).
    fn read_req(&self, io: &Io<'_>, g: &Geom, side: &[Sig], i: usize) -> WbM {
        let f = |name: &str, w: usize| get(io, Self::pin(side, name).0, i * g.mw(name, w), g.mw(name, w));
        WbM { cyc: f("cyc", 1) != 0, stb: f("stb", 1) != 0, we: f("we", 1) != 0, adr: f("adr", 0), sel: f("sel", 0) as u8, dat: f("dat_w", 0), cti: f("cti", 3) as u8, bte: f("bte", 2) as u8, lock: f("lock", 1) != 0, ..Default::default() }
    }

    fn read_resp(&self, io: &Io<'_>, g: &Geom, side: &[Sig], i: usize) -> WbS {
        let f = |name: &str, w: usize| get(io, Self::pin(side, name).0, i * g.mw(name, w), g.mw(name, w));
        WbS { ack: f("ack", 1) != 0, err: f("err", 1) != 0, dat: f("dat_r", 0), ..Default::default() }
    }

    fn drive_all(&self, io: &mut Io<'_>, g: &Geom, to_masters: &[WbS], to_slaves: &[WbM]) {
        for (n, w) in MNAMES {
            let (cnt, list) = (g.m, &to_slaves);
            let mut v = Vecw::new(cnt * g.mw(n, w));
            for (j, r) in list.iter().enumerate() {
                let x = match n {
                    "cyc" => u64::from(r.cyc),
                    "stb" => u64::from(r.stb),
                    "we" => u64::from(r.we),
                    "adr" => r.adr,
                    "sel" => u64::from(r.sel),
                    "dat_w" => r.dat,
                    "cti" => u64::from(r.cti),
                    "bte" => u64::from(r.bte),
                    _ => u64::from(r.lock),
                };
                v.put(j * g.mw(n, w), g.mw(n, w), x);
            }
            v.drive(io, Self::pin(&self.s, n).1);
        }
        for (n, w) in RNAMES {
            let mut v = Vecw::new(g.n * g.mw(n, w));
            for (i, r) in to_masters.iter().enumerate() {
                let x = match n {
                    "ack" => u64::from(r.ack),
                    "err" => u64::from(r.err),
                    _ => r.dat,
                };
                v.put(i * g.mw(n, w), g.mw(n, w), x);
            }
            v.drive(io, Self::pin(&self.m, n).1);
        }
    }
}

fn fault_of(init: &Init<'_>) -> IcFault {
    match init.plusarg("IC_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0)) {
        1 => IcFault::StealDuringLock,
        2 => IcFault::TermToWaiter,
        3 => IcFault::CorruptRoute,
        4 => IcFault::DoubleGrant,
        _ => IcFault::None,
    }
}

fn windows_of(init: &Init<'_>, m: usize) -> Vec<(u64, u64)> {
    (0..m).map(|j| (param(init, &format!("W{j}_LO"), 0) as u64, param(init, &format!("W{j}_HI"), 0) as u64)).collect()
}

/// The arbiter (clocked): the grant register of `wishbone::intercon`, output `gnt`.
pub struct WbIcArb {
    pins: IcPins,
    g: Geom,
    ic: Intercon,
    rst: usize,
}

impl Foreign for WbIcArb {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = wb_cfg(init);
        let g = Geom::of(init, &cfg);
        let windows = windows_of(init, g.m);
        let mut ic = Intercon::new(IcCfg { masters: g.n, windows, shared: param(init, "SHARED", 1) != 0, round_robin: param(init, "RR", 1) != 0, slice: param(init, "SLICE", 0) as u32 });
        ic.fault = fault_of(init);
        WbIcArb { pins: IcPins::resolve(init), g, ic, rst: port_in(init, "rst_i") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive_gnt(io, &vec![WbM::default(); self.g.n]);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let ms: Vec<WbM> = (0..self.g.n).map(|i| self.pins.read_req(io, &self.g, &self.pins.m, i)).collect();
        let ss: Vec<WbS> = (0..self.g.m).map(|j| self.pins.read_resp(io, &self.g, &self.pins.s, j)).collect();
        self.ic.clock(rst, &ms, &ss);
        self.drive_gnt(io, &ms);
    }
}

impl WbIcArb {
    fn drive_gnt(&self, io: &mut Io<'_>, ms: &[WbM]) {
        let g = self.ic.grants(ms);
        let mut v = Vecw::new(self.g.m * self.g.n);
        for (j, mask) in g.iter().enumerate() {
            v.put(j * self.g.n, self.g.n, u64::from(*mask));
        }
        v.drive(io, self.pins.gnt.1);
    }
}

/// The routing (combinational): multiplexes the granted master to its slave and the slave's answer back (input `gnt`: from [`WbIcArb`] or an RTL
/// arbiter). Evaluated whenever an input changes.
pub struct WbIcRoute {
    pins: IcPins,
    g: Geom,
    windows: Vec<(u64, u64)>,
    fault: IcFault,
}

impl Foreign for WbIcRoute {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let cfg = wb_cfg(init);
        let g = Geom::of(init, &cfg);
        let windows = windows_of(init, g.m);
        WbIcRoute { pins: IcPins::resolve(init), g, windows, fault: fault_of(init) }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let (n, m) = (self.g.n, self.g.m);
        let ms: Vec<WbM> = (0..n).map(|i| self.pins.read_req(io, &self.g, &self.pins.m, i)).collect();
        let ss: Vec<WbS> = (0..m).map(|j| self.pins.read_resp(io, &self.g, &self.pins.s, j)).collect();
        let owner: Vec<Option<usize>> = (0..m)
            .map(|j| {
                let g = get(io, self.pins.gnt.0, j * n, n);
                (0..n).find(|&i| g >> i & 1 != 0)
            })
            .collect();
        let (to_m, to_s) = Intercon::route_with(&self.windows, self.fault, &owner, &ms, &ss);
        self.pins.drive_all(io, &self.g, &to_m, &to_s);
    }
}

pub struct WbIcMonitor {
    pins: IcPins,
    g: Geom,
    links: Vec<Checker>,
    ic: Checker,
    shared: bool,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: Vec<usize>,
    ic_reported: usize,
    flushed: bool,
    handovers: u64,
    locked_cycles: u64,
    parallel_cycles: u64,
    prev_gnt: Vec<u32>,
}

impl Foreign for WbIcMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = wb_cfg(init);
        let g = Geom::of(init, &cfg);
        let mut c = cfg.clone();
        c.timeout = param(init, "TIMEOUT", 20000) as u32;
        let links = (0..g.n + g.m).map(|_| Checker::new(c.clone())).collect();
        let n = g.n + g.m;
        let m = g.m;
        WbIcMonitor { pins: IcPins::resolve(init), g, links, ic: Checker::new(c), shared: param(init, "SHARED", 1) != 0, rst: port_in(init, "rst_i"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: vec![0; n], ic_reported: 0, flushed: false, handovers: 0, locked_cycles: 0, parallel_cycles: 0, prev_gnt: vec![0; m] }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        if let Some(i) = self.violations_out {
            io.set_output(i, 0);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let (n, m) = (self.g.n, self.g.m);
        // the monitor reads the master side (`m_*` inputs: masters' drive and what they see) and the slave side (`s_*`: what the slaves see and answer)
        let ms: Vec<WbM> = (0..n).map(|i| self.pins.read_req(io, &self.g, &self.pins.m, i)).collect();
        let to_m: Vec<WbS> = (0..n).map(|i| self.pins.read_resp(io, &self.g, &self.pins.m, i)).collect();
        let to_s: Vec<WbM> = (0..m).map(|j| self.pins.read_req(io, &self.g, &self.pins.s, j)).collect();
        let ss: Vec<WbS> = (0..m).map(|j| self.pins.read_resp(io, &self.g, &self.pins.s, j)).collect();
        let gnt: Vec<u32> = (0..m).map(|j| get(io, self.pins.gnt.0, j * n, n) as u32).collect();
        let x = WbXf::default();
        if rst {
            for l in &mut self.links {
                l.sample(true, &WbM::default(), &WbS::default(), &x);
            }
            return;
        }
        for i in 0..n {
            self.links[i].sample(false, &ms[i], &to_m[i], &x);
        }
        for j in 0..m {
            self.links[n + j].sample(false, &to_s[j], &ss[j], &x);
        }
        self.ic.sample_ic(&IcSample { masters: &ms, to_masters: &to_m, slaves: &to_s, grant: &gnt, shared: self.shared });
        self.locked_cycles += ms.iter().filter(|q| q.cyc && q.lock).count() as u64;
        if to_s.iter().filter(|q| q.cyc && q.stb).count() > 1 {
            self.parallel_cycles += 1;
        }
        for (prev, &g) in self.prev_gnt.iter_mut().zip(&gnt) {
            if *prev != 0 && g != *prev && g != 0 {
                self.handovers += 1;
            }
            if g != 0 || *prev == 0 {
                *prev = g;
            }
        }
        if let Some(f) = self.flush
            && get(io, Some(f), 0, 1) != 0
            && !self.flushed
        {
            self.flushed = true;
            for l in &mut self.links {
                l.finish();
            }
            let total: usize = self.links.iter().map(|l| l.violations.len()).sum::<usize>() + self.ic.violations.len();
            if total == 0 {
                let st: Vec<_> = self.links.iter().map(|l| (l.stats.writes, l.stats.reads)).collect();
                io.print(&format!("WB-IC-MON {}: CLEAN masters={n} slaves={m} locked_cycles={} handovers={} parallel_cycles={} links(w,r)={:?}\n", self.name, self.locked_cycles, self.handovers, self.parallel_cycles, st));
            }
        }
        for (k, l) in self.links.iter().enumerate() {
            let who = if k < n { format!("master {k}") } else { format!("slave {}", k - n) };
            for v in &l.violations[self.reported[k]..] {
                io.print(&format!("WB-IC-MON {}: VIOLATION {v} ({who} link)\n", self.name));
            }
            self.reported[k] = l.violations.len();
        }
        for v in &self.ic.violations[self.ic_reported..] {
            io.print(&format!("WB-IC-MON {}: VIOLATION {v} (interconnect)\n", self.name));
        }
        self.ic_reported = self.ic.violations.len();
        let total: usize = self.links.iter().map(|l| l.violations.len()).sum::<usize>() + self.ic.violations.len();
        if let Some(i) = self.violations_out {
            io.set_output(i, total as u64);
        }
    }
}
