// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! D2 for the fast path of TL2: every host program (`pio_smoke`, `dma_e2e`, `rq_echo`, `enum_only`) runs on the composed path
//! (two engines, DL/PL simulated) and on the fast path against the same RTL-side behaviour (a Rust model of
//! `rtl/pcie4_ref_ep` driving the four AXI interfaces), and the transaction-level results must be identical: the TLP sequence
//! per direction (headers and payloads, timing ignored) -- what the host sent, what reached CQ/RC, what the endpoint sent, what
//! the host received -- the host-program output lines (verdict, check counts, scoreboard lines) and the host memory at the end.
//! The checker CHK-TL is on in every run. A negative control shows the comparison can fail.

use pcie4_axis::{
    rq_descriptor_from_tlp, Beat, CcDesc, CcItem, CcPacker, CqItem, CqUnpacker, Interface, RcDesc, RcUnpacker, RqItem, RqPacker,
    Width,
};
use pcie4_carc::cfg::{BarCfg, CoreCfg};
use pcie4_carc::core::{Core, Inputs, Outputs, Path, StreamIn, Trace};
use pcie4_carc::fast::FastCfg;
use std::collections::{HashMap, VecDeque};

const REG: u64 = 0xf000;

/// Allowed fast/composed ratio of total `user_clk` cycles with the default fast-path timing.
const BAND: std::ops::RangeInclusive<f64> = 0.9..=1.1;

struct Dma {
    chunks: VecDeque<(u64, usize)>,
    /// Next tag (round robin over the 32-entry pool: the RTL model's request tags do not depend on completion timing, so the
    /// TLP sequences of two paths are comparable).
    next_tag: u8,
    /// tag -> (RAM pointer, bytes still expected)
    tags: HashMap<u8, (usize, usize)>,
    wb: VecDeque<(u64, Vec<u8>)>,
    wb_built: bool,
    wb_seq: u8,
    error: bool,
    msi: u8,
    tries: u32,
}

/// The RTL side: BAR0 = 64 KB RAM with the reference endpoint's register window and DMA engine.
struct RefEp {
    ram: Vec<u8>,
    cq: CqUnpacker,
    rc: RcUnpacker,
    cc: CcPacker,
    rq: RqPacker,
    cc_q: VecDeque<Beat>,
    rq_q: VecDeque<Beat>,
    src: u64,
    len: u32,
    dst: u32,
    done: bool,
    err: bool,
    msi_fail: bool,
    ec: u32,
    busy: bool,
    dma: Option<Dma>,
    /// `rq_echo`: DMA by itself once bus master and MSI are enabled (read 256 B at 0x1000_0000, write them to 0x1000_2000).
    echo: bool,
    echo_started: bool,
    wb_addr: Option<u64>,
    rng: u64,
    jitter: bool,
    mgmt: u8,
    mps: usize,
    mrrs: usize,
    corrupt: bool,
    reads: u32,
    did_vid: u32,
    words: usize,
}

fn le_words(b: &[u8]) -> Vec<u32> {
    b.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

impl RefEp {
    fn new(cfg: &CoreCfg, echo: bool, jitter: bool) -> RefEp {
        RefEp {
            ram: vec![0; 1 << 16],
            cq: CqUnpacker::new(cfg.axi(Interface::Cq)).unwrap(),
            rc: RcUnpacker::new(cfg.axi(Interface::Rc)).unwrap(),
            cc: CcPacker::new(cfg.axi(Interface::Cc)).unwrap(),
            rq: RqPacker::new(cfg.axi(Interface::Rq)).unwrap(),
            cc_q: VecDeque::new(),
            rq_q: VecDeque::new(),
            src: 0,
            len: 0,
            dst: 0,
            done: false,
            err: false,
            msi_fail: false,
            ec: 0,
            busy: false,
            dma: None,
            echo,
            echo_started: false,
            wb_addr: None,
            rng: 0x2545_f491_4f6c_dd1d,
            jitter,
            mgmt: 0,
            mps: 128,
            mrrs: 128,
            corrupt: false,
            reads: 0,
            did_vid: u32::from(cfg.device_id) << 16 | u32::from(cfg.vendor_id),
            words: cfg.width.bits() / 64,
        }
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn reg(&self, a: u64) -> u32 {
        match (a - REG) / 4 {
            0 => self.src as u32,
            1 => (self.src >> 32) as u32,
            2 => self.len,
            3 => self.dst,
            5 => u32::from(self.done) | u32::from(self.err) << 1 | u32::from(self.busy) << 2 | u32::from(self.msi_fail) << 3 | self.ec << 4,
            _ => 0,
        }
    }

    fn byte(&self, a: u64) -> u8 {
        if (REG..REG + 0x40).contains(&a) { self.reg(a & !3).to_le_bytes()[(a & 3) as usize] } else { self.ram[(a & 0xffff) as usize] }
    }

    fn go(&mut self) {
        if self.busy {
            return;
        }
        self.done = false;
        self.err = false;
        self.msi_fail = false;
        self.ec = 0;
        self.busy = true;
        let ok = self.len != 0 && self.len.is_multiple_of(4) && self.src.is_multiple_of(4) && u64::from(self.dst) + u64::from(self.len) <= 0x10000;
        let mut d = Dma { chunks: VecDeque::new(), next_tag: 0, tags: HashMap::new(), wb: VecDeque::new(), wb_built: false, wb_seq: 0, error: !ok, msi: 0, tries: 0 };
        if !ok {
            self.err = true;
            self.ec = 0xd;
        } else {
            let (mut a, end) = (self.src, self.src + u64::from(self.len));
            while a < end {
                let lim = ((a / self.mrrs as u64) + 1) * self.mrrs as u64;
                let lim = lim.min(((a >> 12) + 1) << 12).min(end);
                d.chunks.push_back((a, (lim - a) as usize));
                a = lim;
            }
        }
        self.dma = Some(d);
    }

    fn cq_item(&mut self, it: CqItem) {
        let d = it.desc;
        let addr = (u64::from(d[1]) << 32 | u64::from(d[0] & !3)) & 0xffff;
        let dc = (d[2] & 0x7ff) as usize;
        match (d[2] >> 11) & 0xf {
            1 => {
                if (REG..REG + 0x40).contains(&addr) && dc == 1 && it.first_be == 0xf {
                    let w = it.payload[0];
                    match (addr - REG) / 4 {
                        0 if !self.busy => self.src = self.src & !0xffff_ffff | u64::from(w),
                        1 if !self.busy => self.src = self.src & 0xffff_ffff | u64::from(w) << 32,
                        2 if !self.busy => self.len = w,
                        3 if !self.busy => self.dst = w,
                        4 if w & 1 != 0 => self.go(),
                        5 => {
                            self.done &= w & 1 == 0;
                            if w & 2 != 0 {
                                self.err = false;
                                self.ec = 0;
                            }
                            self.msi_fail &= w & 8 == 0;
                        }
                        _ => {}
                    }
                    return;
                }
                for k in 0..dc {
                    let be = if k == 0 { it.first_be } else if k + 1 == dc { it.last_be } else { 0xf };
                    for b in 0..4 {
                        if be >> b & 1 != 0 {
                            self.ram[(addr as usize + 4 * k + b) & 0xffff] = (it.payload[k] >> (8 * b)) as u8;
                        }
                    }
                }
            }
            0 => {
                let (fbe, lbe) = (it.first_be, it.last_be);
                let total = if dc == 1 {
                    if fbe == 0 { 1 } else { 8 - fbe.leading_zeros() - fbe.trailing_zeros() }
                } else {
                    4 * dc as u32 - if fbe == 0 { 0 } else { fbe.trailing_zeros() } - if lbe == 0 { 0 } else { lbe.leading_zeros() - 4 }
                } as u64;
                let start = addr + if fbe == 0 { 0 } else { u64::from(fbe.trailing_zeros()) };
                let end = start + total;
                let mut a = start;
                while a < end {
                    let b = end.min((a + self.mps as u64) / 64 * 64);
                    let first = a & !3;
                    let ndw = (b.div_ceil(4) * 4 - first) / 4;
                    let mut payload: Vec<u32> = (0..ndw)
                        .map(|k| {
                            let mut w = [0u8; 4];
                            for (j, x) in w.iter_mut().enumerate() {
                                let p = first + 4 * k + j as u64;
                                if p >= a && p < b {
                                    *x = self.byte(p);
                                }
                            }
                            u32::from_le_bytes(w)
                        })
                        .collect();
                    self.reads += 1;
                    if self.corrupt && self.reads == 8 {
                        payload[0] ^= 1 << 9;
                    }
                    let desc = CcDesc {
                        lower_addr: (a & 0x7f) as u8,
                        byte_count: (end - a) as u16,
                        dword_count: ndw as u16,
                        requester_id: (d[2] >> 16) as u16,
                        tag: d[3] as u8,
                        tc: ((d[3] >> 25) & 7) as u8,
                        attr: ((d[3] >> 28) & 7) as u8,
                        ..Default::default()
                    };
                    let beats = self.cc.pack(&CcItem { desc: desc.pack(), payload, discontinue: false }).unwrap();
                    self.cc_q.extend(beats);
                    a = b;
                }
            }
            rt => panic!("ref EP: unexpected request type {rt}"),
        }
    }

    fn rc_item(&mut self, it: pcie4_axis::RcItem) {
        let d = RcDesc::unpack(&it.desc);
        let Some(dma) = self.dma.as_mut() else { return };
        let Some(&(ptr, remaining)) = dma.tags.get(&d.tag) else {
            dma.error = true;
            self.err = true;
            self.ec = 6;
            return;
        };
        if d.error_code != 0 || d.status != 0 || d.poisoned {
            dma.error = true;
            self.err = true;
            self.ec = u32::from(d.error_code).max(0xf);
        }
        let bytes: Vec<u8> = it.payload.iter().flat_map(|w| w.to_le_bytes()).collect();
        let off = usize::from(d.lower_addr & 3);
        let n = (usize::from(d.dword_count) * 4 - off).min(remaining);
        self.ram[ptr..ptr + n].copy_from_slice(&bytes[off..off + n]);
        let rem = remaining - n;
        dma.tags.insert(d.tag, (ptr + n, rem));
        if d.request_completed {
            if rem != 0 {
                dma.error = true;
                self.err = true;
                self.ec = 0xe;
            }
            dma.tags.remove(&d.tag);
        }
    }

    fn rq_req(&mut self, write: bool, addr: u64, payload: Vec<u32>, ndw: usize, tag: u8, seq: u8) {
        let lbe = if ndw == 1 { 0 } else { 0xf };
        let dw1 = lbe << 4 | 0xf | u32::from(tag) << 8;
        let big = addr >= 1 << 32;
        let dw0 = (if write { 2 } else { 0 } + u32::from(big)) << 29 | ndw as u32;
        let h = if big { vec![dw0, dw1, (addr >> 32) as u32, addr as u32] } else { vec![dw0, dw1, addr as u32] };
        let desc = rq_descriptor_from_tlp(&h, false, false).unwrap();
        let item = RqItem { desc, payload, first_be: 0xf, last_be: lbe as u8, seq_num: seq, ..Default::default() };
        self.rq_q.extend(self.rq.pack(&item).unwrap());
    }

    /// One cycle of the DMA engine (called while the RQ queue is empty).
    fn dma_step(&mut self, out: &Outputs, msi_int: &mut u32) {
        let Some(mut dma) = self.dma.take() else { return };
        if self.rq_q.is_empty() {
            if !dma.error && !dma.chunks.is_empty() && !dma.tags.contains_key(&dma.next_tag) {
                let (a, n) = dma.chunks.pop_front().unwrap();
                let tag = dma.next_tag;
                dma.next_tag = (dma.next_tag + 1) % 32;
                let ptr = self.dst as usize + (a - self.src) as usize;
                dma.tags.insert(tag, (ptr, n));
                self.rq_req(false, a, vec![], n.div_ceil(4), tag, 0);
            } else if (dma.error || dma.chunks.is_empty()) && dma.tags.is_empty() && !dma.wb_built {
                dma.wb_built = true;
                if !dma.error {
                    let (mut a, end) = (self.wb_addr.unwrap_or(self.src + u64::from(self.len)), self.wb_addr.unwrap_or(self.src + u64::from(self.len)) + u64::from(self.len));
                    let mut off = self.dst as usize;
                    while a < end {
                        let lim = ((a / self.mps as u64) + 1) * self.mps as u64;
                        let lim = lim.min(((a >> 12) + 1) << 12).min(end);
                        let n = (lim - a) as usize;
                        dma.wb.push_back((a, self.ram[off..off + n].to_vec()));
                        off += n;
                        a = lim;
                    }
                }
            } else if dma.wb_built && !dma.wb.is_empty() {
                let (a, data) = dma.wb.pop_front().unwrap();
                let seq = dma.wb_seq;
                dma.wb_seq = (dma.wb_seq + 1) % 64;
                self.rq_req(true, a, le_words(&data), data.len() / 4, 0, seq);
            } else if dma.wb_built && dma.wb.is_empty() && dma.msi == 0 {
                self.done = !dma.error;
                *msi_int = 1; // one-cycle pulse on vector 0
                dma.msi = 1;
            }
        }
        if dma.msi == 1 {
            dma.msi = 2;
        } else if dma.msi == 2 {
            if out.msi_sent {
                self.busy = false;
                self.dma = None;
                return;
            }
            if out.msi_fail {
                dma.tries += 1;
                if dma.tries >= 16 {
                    self.msi_fail = true;
                    self.busy = false;
                    self.dma = None;
                    return;
                }
                dma.msi = 0;
            }
        }
        self.dma = Some(dma);
    }

    fn inputs(&mut self, out: &Outputs) -> Inputs {
        self.mps = 128 << out.max_payload;
        self.mrrs = 128 << out.max_read_req;
        if self.echo && !self.echo_started && out.function_status & 4 != 0 && out.msi_enable {
            self.echo_started = true;
            (self.src, self.len, self.dst, self.wb_addr) = (0x1000_0000, 256, 0, Some(0x1000_2000));
            self.go();
        }
        let mut msi_int = 0u32;
        self.dma_step(out, &mut msi_int);
        let cq_tready = self.cc_q.is_empty() && (!self.jitter || !self.rand().is_multiple_of(3));
        let rc_tready = !self.jitter || !self.rand().is_multiple_of(4);
        let words = self.words;
        let s = |b: Option<&Beat>, nu: usize| match b {
            Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
            None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; nu] },
        };
        let mgmt_read = out.lnk_up && self.mgmt == 0;
        if self.mgmt == 0 && out.mgmt_done.is_some() {
            assert_eq!(out.mgmt_done, Some(self.did_vid), "cfg_mgmt read of DW 0");
            self.mgmt = 1;
        }
        Inputs {
            cq_tready,
            rc_tready,
            cc: s(self.cc_q.front(), 1),
            rq: s(self.rq_q.front(), 3),
            cq_np_req: 3,
            msi_int,
            mgmt_read: mgmt_read && out.mgmt_done.is_none(),
            ..Default::default()
        }
    }

    fn edge(&mut self, inp: &Inputs, out: &Outputs) {
        if inp.cc.tvalid && out.cc_tready {
            self.cc_q.pop_front();
        }
        if inp.rq.tvalid && out.rq_tready {
            self.rq_q.pop_front();
        }
        if let Some(b) = out.cq.as_ref().filter(|_| inp.cq_tready) {
            for it in self.cq.push_all(b).unwrap() {
                self.cq_item(it);
            }
        }
        if let Some(b) = out.rc.as_ref().filter(|_| inp.rc_tready) {
            for it in self.rc.push_all(b).unwrap() {
                self.rc_item(it);
            }
        }
    }
}

struct RunResult {
    lines: Vec<String>,
    trace: Trace,
    cycles: u64,
    pass: bool,
    violations: usize,
    fast_sent: Option<[(u64, u64); 2]>,
    /// First cycle with `lnk_up` high.
    up_cycle: u64,
    /// Every change of `(cfg_ltssm_state, cfg_negotiated_width, cfg_current_speed)` with its `user_clk` cycle and engine
    /// symbol clock count: `(cycle, symbols, ltssm, width, speed)`.
    status: Vec<(u64, u64, u8, u8, u8)>,
    /// The endpoint engine's `(128b/130b, flit mode)` when the program ended.
    coding: (bool, bool),
}

fn cfg_for(width: Width, link_width: u32) -> CoreCfg {
    let mut cfg = CoreCfg { width, link_width, client_tag: true, ..Default::default() };
    cfg.bars[0] = BarCfg { size: 1 << 16, ..Default::default() };
    cfg
}

fn run_prog(path: Path, prog: &str, width: Width, link_width: u32, jitter: bool, corrupt: bool) -> RunResult {
    run_prog_cfg(path, prog, cfg_for(width, link_width), jitter, corrupt)
}

fn run_prog_cfg(path: Path, prog: &str, cfg: CoreCfg, jitter: bool, corrupt: bool) -> RunResult {
    run_prog_hook(path, prog, cfg, jitter, corrupt, &mut |_, _| {})
}

/// [`run_prog_cfg`] with `hook(core, outputs)` called after every `user_clk` tick (a harness acting on the core, e.g. the
/// endpoint application asking for an autonomous change when the program says the link is quiet).
fn run_prog_hook(path: Path, prog: &str, cfg: CoreCfg, jitter: bool, corrupt: bool, hook: &mut dyn FnMut(&mut Core, &Outputs)) -> RunResult {
    let mut ep = RefEp::new(&cfg, prog == "rq_echo", jitter);
    ep.corrupt = corrupt;
    let mut core = Core::new_path(cfg, prog, path).unwrap();
    core.enable_check().unwrap();
    core.enable_trace();
    let mut out = core.tick(&Inputs::default());
    let mut lines = Vec::new();
    let mut up_cycle = 0;
    let mut status: Vec<(u64, u64, u8, u8, u8)> = Vec::new();
    for cyc in 0..30_000_000u64 {
        let mut inp = ep.inputs(&out);
        inp.sys_reset_n = cyc > 2;
        ep.edge(&inp, &out);
        out = core.tick(&inp);
        hook(&mut core, &out);
        assert!(out.fatal.is_none(), "{prog}: fatal: {:?}", out.fatal);
        lines.extend(out.log.iter().cloned());
        let st = (out.ltssm, out.neg_width, out.speed);
        if status.last().is_none_or(|l| (l.2, l.3, l.4) != st) {
            status.push((core.cycle(), core.symbol_clocks(), st.0, st.1, st.2));
        }
        if out.lnk_up && up_cycle == 0 {
            up_cycle = core.cycle();
        }
        if let Some(pass) = out.done {
            return RunResult {
                lines,
                trace: core.trace(),
                cycles: core.cycle(),
                pass,
                violations: core.violations(),
                fast_sent: core.fast_link().map(|f| f.sent),
                up_cycle,
                status,
                coding: core.ep_coding(),
            };
        }
    }
    panic!("{prog}: no result");
}

fn verdict_lines(r: &RunResult) -> Vec<String> {
    r.lines.iter().filter(|l| l.starts_with("PCIE4:") || l.starts_with("CHK-TL: PASS") || l.starts_with("CHK-TL: FAIL")).map(|l| l.split(" in ").next().unwrap_or(l).to_string()).collect()
}

fn first_diff(a: &[(Vec<u32>, Vec<u32>)], b: &[(Vec<u32>, Vec<u32>)]) -> String {
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            return format!("TLP {i}: {x:08x?} vs {y:08x?}");
        }
    }
    let tail = |v: &[(Vec<u32>, Vec<u32>)]| v.get(a.len().min(b.len())).map(|t| format!("{:08x?} +{} payload DWs", t.0, t.1.len()));
    format!("lengths {} vs {}; first extra: {:?} / {:?}", a.len(), b.len(), tail(a), tail(b))
}

/// The comparison: `Ok(summary)` or the first difference.
fn compare(c: &RunResult, f: &RunResult) -> Result<String, String> {
    // (the host's configuration requests and its other TLPs interleave in a timing-dependent order when the application starts
    // right after enumeration: compared as two sequences)
    let split = |t: &Trace| {
        let (cfg, rest): (Vec<_>, Vec<_>) =
            t.host_tx.iter().cloned().partition(|(h, _)| pcievhost::tl::tlp_fields(h).type_ == 0b00100);
        (cfg, rest)
    };
    let ((cc_, cr), (fc_, fr)) = (split(&c.trace), split(&f.trace));
    for (name, a, b) in [
        ("host -> endpoint (configuration requests sent by the host)", &cc_, &fc_),
        ("host -> endpoint (memory requests and completions sent by the host)", &cr, &fr),
        ("endpoint -> host (completions of the configuration requests)", &c.trace.host_rx_cfg, &f.trace.host_rx_cfg),
        ("host -> AXI (CQ/RC TLPs)", &c.trace.ep_rx, &f.trace.ep_rx),
        ("endpoint -> host (sent by the endpoint)", &c.trace.ep_tx, &f.trace.ep_tx),
        ("endpoint -> host (received by the host)", &c.trace.host_rx, &f.trace.host_rx),
    ] {
        if a != b {
            return Err(format!("{name}: composed and fast differ: {}", first_diff(a, b)));
        }
    }
    if c.trace.mem_digest != f.trace.mem_digest {
        return Err(format!("host memory digest {:?} vs {:?}", c.trace.mem_digest, f.trace.mem_digest));
    }
    if verdict_lines(c) != verdict_lines(f) {
        return Err(format!("host-program output differs:\n{:#?}\nvs\n{:#?}", verdict_lines(c), verdict_lines(f)));
    }
    if c.pass != f.pass {
        return Err("verdicts differ".into());
    }
    Ok(format!(
        "{} TLPs to AXI, {} from the endpoint, {} host TLPs; composed {} cycles, fast {} cycles",
        f.trace.ep_rx.len(),
        f.trace.ep_tx.len(),
        f.trace.host_tx.len(),
        c.cycles,
        f.cycles
    ))
}

fn diff(prog: &str, width: Width, link_width: u32, jitter: bool, fast: FastCfg) {
    let fast_is_default = fast == FastCfg::default();
    let c = run_prog(Path::Composed, prog, width, link_width, jitter, false);
    let f = run_prog(Path::Fast(fast), prog, width, link_width, jitter, false);
    assert!(c.pass && f.pass, "{prog}: composed pass {} fast pass {}\n{:#?}\n{:#?}", c.pass, f.pass, verdict_lines(&c), verdict_lines(&f));
    assert_eq!((c.violations, f.violations), (0, 0), "{prog}: CHK-TL");
    assert!(!f.trace.host_tx.is_empty() && (prog == "enum_only" || !f.trace.ep_rx.is_empty()), "{prog}: empty trace");
    match compare(&c, &f) {
        Ok(s) => println!("{prog} {width:?} x{link_width}: identical; {s}; fast link sent {:?}", f.fast_sent),
        Err(e) => panic!("{prog} {width:?} x{link_width}: {e}"),
    }
    // the cycle ratio is reported for every run; it is a gate with the default timing (non-default latency, throughput,
    // credits or link-up change the timing on purpose)
    let ratio = f.cycles as f64 / c.cycles as f64;
    println!("CYCLES {prog} {width:?} x{link_width}: composed {} fast {} fast/composed {ratio:.3}", c.cycles, f.cycles);
    if fast_is_default {
        assert!(BAND.contains(&ratio), "{prog} {width:?} x{link_width}: fast/composed cycles {ratio:.3} outside {BAND:?}");
    }
}

#[test]
fn enum_only_64() {
    diff("enum_only", Width::W64, 1, false, FastCfg::default());
}

#[test]
fn pio_smoke_64() {
    diff("pio_smoke", Width::W64, 1, true, FastCfg::default());
}

#[test]
fn pio_smoke_512() {
    diff("pio_smoke", Width::W512, 16, true, FastCfg::default());
}

#[test]
fn dma_e2e_64() {
    diff("dma_e2e", Width::W64, 1, true, FastCfg::default());
}

#[test]
fn dma_e2e_512() {
    diff("dma_e2e", Width::W512, 16, false, FastCfg::default());
}

#[test]
fn rq_echo_64() {
    diff("rq_echo", Width::W64, 4, true, FastCfg::default());
}

#[test]
fn rq_echo_512() {
    diff("rq_echo", Width::W512, 16, false, FastCfg::default());
}

/// Tight credits both ways, a slow link and a long latency change timing only: the TLP sequences stay the same.
#[test]
fn dma_e2e_tight_credits_and_slow_link() {
    let fc = FastCfg {
        latency: Some(200.0),
        bytes_per_cycle: Some(2.0),
        // P 4 headers / 32 data credits, NP 2 / 4, Cpl 4 / 32 (a 256-byte MWr is 16 data credits)
        ep_credits: FastCfg::parse_credits("4,32,2,4,4,32").unwrap(),
        host_credits: FastCfg::parse_credits("3,32,2,4,3,32").unwrap(),
        link_up_cycles: Some(300),
    };
    diff("dma_e2e", Width::W64, 1, true, fc.clone());
    diff("pio_smoke", Width::W64, 1, true, fc);
}

/// The comparison can fail: one corrupted completion byte on the fast path (and nothing else) is caught as a verdict and a
/// payload difference.
#[test]
fn the_differential_catches_a_corrupted_byte() {
    let c = run_prog(Path::Composed, "pio_smoke", Width::W64, 1, false, false);
    let f = run_prog(Path::Fast(FastCfg::default()), "pio_smoke", Width::W64, 1, false, true);
    assert!(c.pass && !f.pass, "the corrupted run must fail its scoreboard");
    let e = compare(&c, &f).expect_err("the traces must differ");
    assert!(e.contains("differ"), "{e}");
    println!("negative control: {e}");
}

/// Wire bytes of a TLP (header, payload, framing), as the fast path counts them.
fn wire(t: &(Vec<u32>, Vec<u32>)) -> u64 {
    4 * (t.0.len() + t.1.len()) as u64 + 8
}

/// Per-direction timing of one run, from the trace stamps: the latency of the TLPs that found an idle link, and the sustained
/// bytes per cycle over back-to-back TLPs (and the largest TLP seen back to back). `tx` are the TLPs, `ts` the cycles they
/// were queued, `tr` the cycles the same TLPs were received.
fn dir_timing(tx: &[(Vec<u32>, Vec<u32>)], ts: &[u64], tr: &[u64]) -> (Vec<u64>, f64, u64) {
    let n = tx.len().min(tr.len());
    let mut idle = Vec::new();
    let (mut bytes, mut span) = (0u64, 0u64);
    let mut maxb = 0;
    for i in 0..n {
        let prev_arr = if i == 0 { 0 } else { tr[i - 1] };
        if ts[i] > prev_arr {
            idle.push(tr[i] - ts[i]);
        } else {
            // queued while the previous was still in flight: the gap between arrivals is this TLP's serialization
            bytes += wire(&tx[i]);
            span += tr[i] - prev_arr;
            maxb = maxb.max(wire(&tx[i]));
        }
    }
    (idle, if span == 0 { 0.0 } else { bytes as f64 / span as f64 }, maxb)
}

/// The fast path's default timing tracks the composed path's across link generations, widths and `user_clk` frequencies: the
/// run's total `user_clk` cycle count is within [`BAND`] of the composed path's (README "Fast path timing").
#[test]
fn fast_default_timing_across_links() {
    // every generation the block has (Gen1-4) at every width (x1-x16), the engines really training at each (Gen1, then
    // Recovery to the target rate with equalization at Gen3+), and a spread of `user_clk` frequencies
    let mut combos: Vec<(u32, u64, Width, u32)> = Vec::new();
    for gn in 1..=4u32 {
        for (lw, w) in [(1u32, Width::W64), (2, Width::W128), (4, Width::W128), (8, Width::W256), (16, Width::W512)] {
            combos.push((gn, 250_000, w, lw));
        }
    }
    combos.extend([
        (1, 62_500, Width::W64, 1),
        (2, 125_000, Width::W64, 2),
        (3, 62_500, Width::W128, 4),
        (3, 500_000, Width::W512, 16),
        (4, 500_000, Width::W512, 8),
        (4, 125_000, Width::W256, 4),
        // the rates beyond the block, for forward use
        (5, 250_000, Width::W64, 1),
        (5, 250_000, Width::W512, 16),
        (6, 250_000, Width::W64, 1),
        (6, 250_000, Width::W512, 16),
        (7, 250_000, Width::W64, 1),
        (7, 250_000, Width::W512, 16),
        // Gen8 (256 GT/s, the model's own definition: docs/design/pcie-gen8.md)
        (8, 250_000, Width::W64, 1),
        (8, 250_000, Width::W512, 16),
    ]);
    for (gn, khz, w, lw) in combos {
        for prog in ["enum_only", "pio_smoke", "dma_e2e"] {
            let mk = || CoreCfg { link_gen: gn, user_clk_khz: khz, ..cfg_for(w, lw) };
            let c = run_prog_cfg(Path::Composed, prog, mk(), false, false);
            let f = run_prog_cfg(Path::Fast(FastCfg::default()), prog, mk(), false, false);
            assert!(c.pass && f.pass, "{prog} gen{gn} {khz} kHz {w:?} x{lw}: verdict");
            let ratio = f.cycles as f64 / c.cycles as f64;
            println!("CYCLES {prog} gen{gn} {khz}kHz {w:?} x{lw}: composed {} fast {} fast/composed {ratio:.3}", c.cycles, f.cycles);
            assert!(BAND.contains(&ratio), "{prog} gen{gn} {khz} kHz {w:?} x{lw}: fast/composed cycles {ratio:.3} outside {BAND:?}");
        }
    }
}

fn med(v: &mut [u64]) -> u64 {
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

/// Measurement (not a gate): a path's TLP latency and sustained throughput per direction per configuration
/// (`MEASURE_FAST=1`: the fast path).
#[test]
fn measure_timing() {
    let fast = std::env::var("MEASURE_FAST").is_ok();
    for (prog, w, lw) in [
        ("pio_smoke", Width::W64, 1),
        ("pio_smoke", Width::W128, 4),
        ("pio_smoke", Width::W256, 8),
        ("pio_smoke", Width::W512, 16),
        ("dma_e2e", Width::W64, 1),
        ("dma_e2e", Width::W128, 4),
        ("dma_e2e", Width::W256, 8),
        ("dma_e2e", Width::W512, 16),
    ] {
        let p = if fast { Path::Fast(FastCfg::default()) } else { Path::Composed };
        let r = run_prog(p, prog, w, lw, false, false);
        let t = &r.trace;
        // the host's non-configuration TLPs, in order, against what reached CQ/RC (ep_rx excludes Type-0 configuration)
        let (hs, hx): (Vec<usize>, Vec<_>) = t
            .host_tx
            .iter()
            .enumerate()
            .filter(|(_, (h, _))| pcievhost::tl::tlp_fields(h).type_ != 0b00100)
            .map(|(i, x)| (i, x.clone()))
            .unzip();
        let hts: Vec<u64> = hs.iter().map(|&i| t.stamps[0][i]).collect();
        let (mut l1, b1, m1) = dir_timing(&hx, &hts, &t.stamps[1]);
        let (mut l2, b2, m2) = dir_timing(&t.ep_tx, &t.stamps[2], &t.stamps[3]);
        println!(
            "MEASURE {prog} {w:?} x{lw}: cycles {}; to-ep: {} TLPs idle-latency min {} med {} max {}, back-to-back {b1:.2} B/cyc (max TLP {m1} B); to-host: {} TLPs idle-latency min {} med {} max {}, back-to-back {b2:.2} B/cyc (max TLP {m2} B)",
            r.cycles,
            hx.len(),
            l1.iter().min().copied().unwrap_or(0),
            med(&mut l1),
            l1.iter().max().copied().unwrap_or(0),
            t.ep_tx.len(),
            l2.iter().min().copied().unwrap_or(0),
            med(&mut l2),
            l2.iter().max().copied().unwrap_or(0),
        );
    }
}

/// What one engine clock carries, measured: a TLP the host queues on an idle link reaches the endpoint's transaction layer
/// `ceil(wire bytes / lanes) + 1` engine symbol clocks later at every rate with 8b/10b or 128b/130b (Gen1-5), at x1, x4 and x16:
/// one data byte per lane per clock, the 130-bit block's sync header costing no clock of its own (the engine clocks the 128
/// data bits; the encoding overhead is in the symbol clock's period, `cfg::symbol_ratio_at`). In flit mode (Gen6, Gen7) a clock
/// carries one byte of the 256-byte flit, 236 of which are TL bytes, so a TLP takes its bytes x 256/236 plus a fixed part.
#[test]
fn engine_clock_carries_one_byte_per_lane() {
    for g in 1..=7u32 {
        for lw in [1u32, 4, 16] {
            let cfg = CoreCfg { link_gen: g, ..cfg_for(Width::W512, lw) };
            let r = run_prog_cfg(Path::Composed, "pio_smoke", cfg, false, false);
            let t = &r.trace;
            let hx: Vec<usize> =
                t.host_tx.iter().enumerate().filter(|(_, (h, _))| pcievhost::tl::tlp_fields(h).type_ != 0b00100).map(|(i, _)| i).collect();
            // (clocks, wire bytes) of every TLP queued on an idle link
            let mut idle: Vec<(i64, u64)> = Vec::new();
            for (k, &i) in hx.iter().enumerate().take(t.ep_rx_clk.len()) {
                let prev = if k == 0 { 0 } else { t.ep_rx_clk[k - 1] };
                if t.host_tx_clk[i] > prev {
                    idle.push(((t.ep_rx_clk[k] - t.host_tx_clk[i]) as i64, wire(&t.host_tx[i])));
                }
            }
            assert!(idle.len() > 100, "gen{g} x{lw}: {} samples", idle.len());
            let mut over: Vec<i64> = idle.iter().map(|&(c, w)| c - w.div_ceil(u64::from(lw)) as i64).collect();
            over.sort_unstable();
            let med = over[over.len() / 2];
            println!("CLOCKS gen{g} x{lw}: {} idle-link TLPs, engine clocks - ceil(wire/lanes): min {} med {med} max {}", over.len(), over[0], over[over.len() - 1]);
            if g <= 5 {
                assert_eq!(med, 1, "gen{g} x{lw}: one byte per lane per engine clock (+1 clock of pipeline)");
                assert!(over[over.len() - 1] <= 12, "gen{g} x{lw}: worst case adds a skip ordered set at most");
            } else {
                // flit: the TL bytes ride in 236 of every 256 flit bytes, so the larger TLPs cost more than their column count
                let (small, big): (Vec<_>, Vec<_>) = idle.iter().partition(|&&(_, w)| w < 64);
                let mean = |v: &[&(i64, u64)]| v.iter().map(|&&(c, w)| (c - w.div_ceil(u64::from(lw)) as i64) as f64).sum::<f64>() / v.len().max(1) as f64;
                let big: Vec<_> = big.into_iter().filter(|&&(_, w)| w >= 200).collect();
                println!("CLOCKS gen{g} x{lw}: flit mode, extra clocks per TLP: {:.1} (< 64 wire bytes, {}), {:.1} (>= 200 wire bytes, {})", mean(&small), small.len(), mean(&big), big.len());
                assert!((0..=40).contains(&med), "gen{g} x{lw}: flit-mode serialization within the flit overhead, got {med}");
            }
        }
    }
}

/// The `cfg_ltssm_state` codes of a status log, in order of appearance, without repeats.
fn ltssm_seq(r: &RunResult) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    for s in &r.status {
        if v.last() != Some(&s.2) {
            v.push(s.2);
        }
    }
    v
}

/// `cfg_ltssm_state`, `cfg_negotiated_width` and `cfg_current_speed` are the model's LTSSM state, live: through Detect, Polling,
/// Configuration, Recovery (with the equalization phases at Gen3+) to L0, with the speed code rising at Recovery.Speed and the
/// width code as configured once the link is up; at every width and generation.
#[test]
fn cfg_status_follows_training() {
    for (g, lw, want_speed) in [(1u32, 1u32, 0u8), (2, 4, 1), (3, 4, 2), (4, 16, 3), (3, 1, 2), (8, 4, 3)] {
        let r = run_prog_cfg(Path::Composed, "enum_only", CoreCfg { link_gen: g, ..cfg_for(Width::W512, lw) }, false, false);
        assert!(r.pass, "gen{g} x{lw}");
        let seq = ltssm_seq(&r);
        // the states appear in LTSSM order (Lanenum.Wait 08 comes before Lanenum.Accept 07 in this engine)
        let mut want: Vec<u8> = vec![0x00, 0x02, 0x04, 0x05, 0x08, 0x07, 0x09, 0x0a];
        if g >= 2 {
            // (Recovery.Speed, 0x0c, is entered and left within one engine clock when no equalization follows, and the status
            // is sampled once per `user_clk`: it is not required to be seen)
            want.extend([0x0b, 0x0d]);
        }
        if g >= 3 {
            want.extend([0x28, 0x29, 0x2a, 0x2b]);
        }
        if (2..8).contains(&g) {
            // (at Gen8, 128 symbol clocks per `user_clk`, Recovery.Idle is shorter than one status sample)
            want.push(0x0e);
        }
        want.push(0x10);
        let mut it = seq.iter();
        for w in &want {
            assert!(it.any(|s| s == w), "gen{g} x{lw}: state {w:#04x} missing or out of order in {seq:02x?}");
        }
        assert_eq!(seq.last(), Some(&0x10), "gen{g} x{lw}: ends in L0");
        let last = r.status.last().unwrap();
        assert_eq!((last.3, last.4), (lw.trailing_zeros() as u8, want_speed), "gen{g} x{lw}: width and speed code at L0");
        // the speed code is 0 (2.5 GT/s) while the link trains and only rises at Recovery.Speed (0x0c) or, at Gen2, in Recovery
        assert!(r.status.iter().take_while(|s| s.2 < 0x0b).all(|s| s.4 == 0), "gen{g} x{lw}: speed before Recovery");
        // the rates change when the LTSSM says so: every status entry in L0 has the final speed
        assert!(r.status.iter().filter(|s| s.2 == 0x10).all(|s| s.4 == want_speed), "gen{g} x{lw}: speed in L0");
        println!("STATUS gen{g} x{lw}: {seq:02x?}, up at cycle {}, speed code {want_speed}, width code {}", r.up_cycle, lw.trailing_zeros());
    }
}

/// A retrain: the link runs at 2.5 GT/s (the root complex is capped at Gen1), then the `retrain` host program changes it to
/// Gen3 while the core is running. The status ports leave L0 for Recovery and the equalization phases, `cfg_current_speed` goes
/// 00 -> 10, the symbol clocks per `user_clk` follow, and traffic is checked on both sides of it.
#[test]
fn cfg_status_follows_a_retrain() {
    pcie4_carc::host::set_retrain_to(3);
    let cfg = CoreCfg { link_gen: 3, rc_link_gen: 1, ..cfg_for(Width::W512, 4) };
    let r = run_prog_cfg(Path::Composed, "retrain", cfg, false, false);
    assert!(r.pass, "{:#?}", verdict_lines(&r));
    let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
    assert!(l0.len() >= 2, "L0 is left and re-entered: {:x?}", r.status);
    assert_eq!((l0[0].4, l0.last().unwrap().4), (0, 2), "speed code in L0 before and after");
    let first_l0 = r.status.iter().position(|s| s.2 == 0x10).unwrap();
    let after: Vec<u8> = r.status[first_l0..].iter().map(|s| s.2).collect();
    for w in [0x0bu8, 0x0d, 0x28, 0x29, 0x2a, 0x2b, 0x0e, 0x10] {
        assert!(after.contains(&w), "retrain state {w:#04x} missing from {after:02x?}");
    }
    assert!(r.status[first_l0..].iter().any(|s| s.2 == 0x28 && s.4 == 2), "the equalization runs at the new rate");
    println!("RETRAIN status: {:02x?}", r.status);
    // the same retrain on the fast path is refused (no LTSSM): the program reports it
    let f = run_prog_cfg(Path::Fast(FastCfg::default()), "retrain", CoreCfg { link_gen: 3, rc_link_gen: 1, ..cfg_for(Width::W512, 4) }, false, false);
    assert!(!f.pass && f.lines.iter().any(|l| l.contains("needs the composed path")), "{:#?}", f.lines);
}

/// A root complex capped below the endpoint: the link settles at the lower rate and `cfg_current_speed` shows it, on both
/// paths (and the other way round: an endpoint capped below the root complex).
#[test]
fn gen_mismatch_settles_at_the_lower_rate() {
    for (ep, rc, want) in [(4u32, 3u32, 2u8), (3, 1, 0), (4, 2, 1), (2, 4, 1), (1, 3, 0), (3, 3, 2), (4, 4, 3)] {
        for path in [Path::Composed, Path::Fast(FastCfg::default())] {
            let fast = matches!(path, Path::Fast(_));
            let cfg = CoreCfg { link_gen: ep, rc_link_gen: rc, ..cfg_for(Width::W128, 4) };
            let r = run_prog_cfg(path, "pio_smoke", cfg, false, false);
            assert!(r.pass, "ep gen{ep} rc gen{rc}: {:#?}", verdict_lines(&r));
            let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
            assert!(!l0.is_empty() && l0.iter().all(|s| s.4 == want), "ep gen{ep} rc gen{rc} fast={fast}: speed in L0 is {want}: {:x?}", r.status);
            assert!(r.status.iter().all(|s| s.4 <= want), "ep gen{ep} rc gen{rc} fast={fast}: never above the lower rate: {:x?}", r.status);
            println!("MISMATCH ep gen{ep} rc gen{rc} fast={fast}: cfg_current_speed {want}, link up at cycle {}, {} cycles", r.up_cycle, r.cycles);
        }
    }
}

/// The speeds (`cfg_current_speed`) the status ports show in L0, in order, without repeats.
fn l0_speeds(r: &RunResult) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    for s in r.status.iter().filter(|s| s.2 == 0x10) {
        if v.last() != Some(&s.4) {
            v.push(s.4);
        }
    }
    v
}

/// Downward speed changes (`CoreCfg::allow_downshift`, docs/design/pcie-downshift.md): the link is trained to `ep` (the root
/// complex capped at `rc`), changed through `seq`, and BAR0 traffic is written and read back, every byte checked, before the
/// first change and after each one. `cfg_current_speed` goes through `speeds` (in L0) and the engine runs the change through
/// Recovery (the equalization phases only at a Gen3+ target).
fn downshift_chain(ep: u32, rc: u32, seq: &[u32], speeds: &[u8]) {
    pcie4_carc::host::set_retrain_seq(seq.to_vec());
    let cfg = CoreCfg { link_gen: ep, rc_link_gen: rc, allow_downshift: true, ..cfg_for(Width::W512, 4) };
    let r = run_prog_cfg(Path::Composed, "retrain_seq", cfg, false, false);
    assert!(r.pass, "gen{ep} (rc {rc}) -> {seq:?}: {:#?}", verdict_lines(&r));
    assert_eq!(r.violations, 0, "gen{ep} -> {seq:?}: checker violations");
    assert_eq!(l0_speeds(&r), speeds, "gen{ep} -> {seq:?}: cfg_current_speed in L0: {:x?}", r.status);
    let l0_entries = r.status.iter().filter(|s| s.2 == 0x10).count();
    assert!(l0_entries > seq.len(), "gen{ep} -> {seq:?}: L0 is left and re-entered per change");
    assert!(r.lines.iter().any(|l| l.contains("traffic checked at every stage")), "gen{ep} -> {seq:?}: {:#?}", r.lines);
    // the coding the engine runs is the final rate's: 128b/130b from Gen3, flit mode from Gen6
    let fin = *seq.last().unwrap();
    assert_eq!(r.coding, (fin >= 3, fin >= 6), "gen{ep} -> {seq:?}: (128b/130b, flit mode) at the end");
    println!("DOWNSHIFT gen{ep} (rc {rc}) -> {seq:?}: speeds in L0 {speeds:?}, {} cycles", r.cycles);
}

/// More chains: every kind of change (8b/10b <-> 128b/130b <-> flit, down and up) at the end of a run, and a chain that goes
/// from Gen8 to Gen1 one generation at a time.
#[test]
fn downshift_chains() {
    downshift_chain(7, 0, &[5], &[3]);
    downshift_chain(8, 0, &[2], &[3, 1]);
    downshift_chain(5, 0, &[4], &[3]);
    downshift_chain(4, 0, &[3], &[3, 2]);
    downshift_chain(6, 1, &[6, 2], &[0, 3, 1]);
    downshift_chain(6, 3, &[6, 3, 6], &[2, 3, 2, 3]);
    downshift_chain(8, 0, &[7, 6, 5, 4, 3, 2, 1], &[3, 2, 1, 0]);
}

#[test]
fn downshift_gen4_to_gen1() {
    downshift_chain(4, 0, &[1], &[3, 0]);
}

#[test]
fn downshift_gen6_to_gen3_leaves_flit_mode() {
    downshift_chain(6, 0, &[3], &[3, 2]);
}

#[test]
fn downshift_gen3_to_gen2_then_up_to_gen4() {
    downshift_chain(4, 3, &[2, 4], &[2, 1, 3]);
}

/// Without the option a downward change is refused (the retrain program reports it), as the engine only supported upward ones.
#[test]
fn a_downward_change_needs_the_option() {
    pcie4_carc::host::set_retrain_seq(vec![1]);
    let cfg = CoreCfg { link_gen: 4, ..cfg_for(Width::W512, 4) };
    let r = run_prog_cfg(Path::Composed, "retrain_seq", cfg, false, false);
    assert!(!r.pass && r.lines.iter().any(|l| l.contains("needs +PCIE4_ALLOW_DOWNSHIFT")), "{:#?}", r.lines);
}

/// Median of (engine clocks a TLP queued on an idle link takes to reach the other end) - ceil(wire bytes / `lanes`).
fn idle_overhead_med(r: &RunResult, lanes: u32) -> i64 {
    let t = &r.trace;
    let hx: Vec<usize> = t.host_tx.iter().enumerate().filter(|(_, (h, _))| pcievhost::tl::tlp_fields(h).type_ != 0b00100).map(|(i, _)| i).collect();
    let mut over: Vec<i64> = Vec::new();
    for (k, &i) in hx.iter().enumerate().take(t.ep_rx_clk.len()) {
        let prev = if k == 0 { 0 } else { t.ep_rx_clk[k - 1] };
        if t.host_tx_clk[i] > prev {
            over.push((t.ep_rx_clk[k] - t.host_tx_clk[i]) as i64 - wire(&t.host_tx[i]).div_ceil(u64::from(lanes)) as i64);
        }
    }
    assert!(over.len() > 100, "{} samples", over.len());
    over.sort_unstable();
    over[over.len() / 2]
}

/// Width negotiation (`CoreCfg::negotiate_width`, docs/design/pcie-downshift.md): the endpoint is configured `ep` lanes wide, the
/// root complex `rc` lanes (0: the same), lanes in `fail` have failed. `cfg_negotiated_width` reports the real result in L0, the
/// traffic of `pio_smoke` passes, and (composed path) the data path really runs on those lanes: a TLP queued on an idle link
/// takes ceil(wire bytes / negotiated lanes) + 1 engine clocks, as on a link configured that wide. The fast path agrees on the
/// reported width and runs the same program.
#[test]
fn width_is_negotiated_from_the_lanes_both_ends_can_run() {
    for (ep, rc, fail, want) in [
        (16u32, 4u32, 0u32, 4u32),
        (4, 16, 0, 4),
        (16, 16, 0, 16),
        (16, 1, 0, 1),
        (8, 2, 0, 2),
        (8, 0, 0xf0, 4),
        (16, 0, 0xff00, 8),
        (16, 0, 0x0002, 1),
        (16, 8, 0x0040, 4),
        (16, 8, 0x0400, 8),
    ] {
        let mk = || CoreCfg { negotiate_width: true, rc_link_width: rc, lane_fail: fail, link_gen: 3, ..cfg_for(Width::W512, ep) };
        assert_eq!(mk().negotiated_width(), want, "ep x{ep} rc x{rc} fail {fail:#x}: CoreCfg::negotiated_width");
        let c = run_prog_cfg(Path::Composed, "pio_smoke", mk(), false, false);
        assert!(c.pass, "ep x{ep} rc x{rc} fail {fail:#x}: {:#?}", verdict_lines(&c));
        assert_eq!(c.violations, 0);
        let l0: Vec<_> = c.status.iter().filter(|s| s.2 == 0x10).collect();
        assert!(!l0.is_empty() && l0.iter().all(|s| s.3 == want.trailing_zeros() as u8), "ep x{ep} rc x{rc} fail {fail:#x}: width code in L0 is {}: {:x?}", want.trailing_zeros(), c.status);
        let over = idle_overhead_med(&c, want);
        assert_eq!(over, 1, "ep x{ep} rc x{rc} fail {fail:#x}: the data path runs on {want} lanes (engine clocks - ceil(wire/{want}))");
        let f = run_prog_cfg(Path::Fast(FastCfg::default()), "pio_smoke", mk(), false, false);
        assert!(f.pass, "fast: ep x{ep} rc x{rc} fail {fail:#x}");
        let fl0: Vec<_> = f.status.iter().filter(|s| s.2 == 0x10).collect();
        assert!(fl0.iter().all(|s| s.3 == want.trailing_zeros() as u8), "fast ep x{ep} rc x{rc} fail {fail:#x}: width code");
        println!("NEGOTIATE ep x{ep} rc x{rc} fail {fail:#x}: x{want}, composed {} cycles (up at {}), fast {} cycles (up at {})", c.cycles, c.up_cycle, f.cycles, f.up_cycle);
    }
}

/// Without the option nothing changes: a root complex narrower than the endpoint is refused by validation (it would
/// have no effect), and the width reported is the configured one.
#[test]
fn width_options_need_negotiate_width() {
    assert!(CoreCfg { rc_link_width: 4, ..cfg_for(Width::W512, 16) }.validate().is_err());
    assert!(CoreCfg { lane_fail: 0x10, ..cfg_for(Width::W512, 16) }.validate().is_err());
    assert!(CoreCfg { negotiate_width: true, lane_fail: 1, ..cfg_for(Width::W512, 16) }.validate().is_err(), "lane 0 cannot fail");
    assert!(CoreCfg { negotiate_width: true, rc_link_width: 3, ..cfg_for(Width::W512, 16) }.validate().is_err());
    assert_eq!(cfg_for(Width::W512, 16).negotiated_width(), 16);
}

/// The Gen6 degrade policy (the lane-fail mask at flit-mode rates, `usercodeGen6Degrade`), now visible in the status ports: an
/// x16 link at Gen6 with lanes 8..15 failed trains at x8, `cfg_negotiated_width` says so, and the flit-mode traffic runs.
/// Also the same at Gen8 and with the root complex at x4.
#[test]
fn gen6_degrade_shows_in_cfg_negotiated_width() {
    for (g, rc, fail, want) in [(6u32, 0u32, 0xff00u32, 8u32), (8, 0, 0xff00, 8), (6, 4, 0, 4), (7, 0, 0xfff0, 4)] {
        let cfg = CoreCfg { negotiate_width: true, rc_link_width: rc, lane_fail: fail, link_gen: g, ..cfg_for(Width::W512, 16) };
        let r = run_prog_cfg(Path::Composed, "dma_e2e", cfg, false, false);
        assert!(r.pass, "gen{g} rc x{rc} fail {fail:#x}: {:#?}", verdict_lines(&r));
        let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
        assert!(!l0.is_empty() && l0.iter().all(|s| s.3 == want.trailing_zeros() as u8), "gen{g}: width in L0: {:x?}", r.status);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// Link Status, speed changes through the PCI Express capability, autonomous changes, lane reversal, x12
// (docs/design/pcie-downshift.md, section 4 on)
// ---------------------------------------------------------------------------------------------------------------------------

/// A Link Status line of a host program: `(speed, width, LBMS, LABS, Link Status 2)`.
fn status_line(r: &RunResult, prog: &str, what: &str) -> (u32, u32, bool, bool, u32) {
    let key = format!("PCIE4: {prog}: {what} link status ");
    let l = r.lines.iter().find(|l| l.starts_with(&key)).unwrap_or_else(|| panic!("no '{key}' line in {:#?}", verdict_lines(r)));
    let f = |name: &str| -> &str {
        let at = l.find(name).unwrap_or_else(|| panic!("{name} missing in {l}")) + name.len();
        l[at..].split_whitespace().next().unwrap()
    };
    (f("gen=").parse().unwrap(), f("width=").parse().unwrap(), f("lbms=") == "1", f("labs=") == "1", u32::from_str_radix(f("ls2="), 16).unwrap())
}

/// The harness hook of the autonomous tests: act on the core once, when the program says the link is quiet.
fn when_quiet(asked: &mut Option<Result<(), String>>, core: &mut Core, out: &Outputs, ask: impl FnOnce(&mut Core) -> Result<(), String>) {
    if asked.is_none() && out.log.iter().any(|l| l.starts_with("PCIE4: quiet") && !l.contains("quiet_status")) {
        *asked = Some(ask(core));
    }
}

/// Link Status and the status ports on a link that was only trained: speed and width are what the link negotiated, on both paths,
/// and no bandwidth event is set.
#[test]
fn link_status_registers_report_the_trained_link() {
    for (ep, rc, lw, rcw, neg, x12) in [(3u32, 0u32, 4u32, 0u32, false, false), (4, 2, 8, 0, false, false), (1, 0, 1, 0, false, false), (3, 0, 16, 4, true, false), (2, 0, 16, 12, true, true), (3, 0, 12, 0, true, true)] {
        let mk = || CoreCfg { link_gen: ep, rc_link_gen: rc, negotiate_width: neg, rc_link_width: rcw, x12, ..cfg_for(Width::W512, lw) };
        for path in [Path::Composed, Path::Fast(FastCfg::default())] {
            let fast = matches!(path, Path::Fast(_));
            let r = run_prog_cfg(path, "quiet_status", mk(), false, false);
            assert!(r.pass, "gen{ep}/{rc} x{lw}/{rcw} fast={fast}: {:#?}", verdict_lines(&r));
            for what in ["before", "after"] {
                let (speed, width, lbms, labs, _) = status_line(&r, "quiet_status", what);
                assert_eq!((speed, width), (mk().negotiated_gen(), mk().negotiated_width()), "gen{ep}/{rc} x{lw}/{rcw} fast={fast} {what}");
                assert!(!lbms && !labs, "no bandwidth event on a link that only trained");
            }
            let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
            assert!(l0.iter().all(|s| u64::from(s.3) == mk().width_code()), "gen{ep} x{lw}: cfg_negotiated_width code {}", mk().width_code());
        }
    }
    assert_eq!(pcie4_carc::cfg::width_code_of(12), 5);
    assert_eq!([1u32, 2, 4, 8, 16].map(pcie4_carc::cfg::width_code_of), [0, 1, 2, 3, 4]);
}

/// Link Status 2 after training is the same on both paths: the equalization bits (0x1e) when the link settles at Gen3 or higher,
/// 0 below (the fast path has no LTSSM; it writes the value the composed path's Recovery.Equalization sets).
#[test]
fn link_status2_matches_across_paths() {
    for (speed, lw) in [(1u32, 1u32), (3, 4)] {
        let mk = || CoreCfg { link_gen: speed, ..cfg_for(Width::W512, lw) };
        let want = if speed >= 3 { 0x1e } else { 0 };
        let mut seen = Vec::new();
        for path in [Path::Composed, Path::Fast(FastCfg::default())] {
            let fast = matches!(path, Path::Fast(_));
            let r = run_prog_cfg(path, "quiet_status", mk(), false, false);
            assert!(r.pass, "gen{speed} x{lw} fast={fast}: {:#?}", verdict_lines(&r));
            for what in ["before", "after"] {
                let (_, _, _, _, ls2) = status_line(&r, "quiet_status", what);
                assert_eq!(ls2, want, "gen{speed} x{lw} fast={fast} {what}: Link Status 2");
                seen.push((fast, what, ls2));
            }
        }
        // (composed and fast, before and after: all four values equal)
        assert!(seen.iter().all(|s| s.2 == seen[0].2), "gen{speed} x{lw}: Link Status 2 differs across paths: {seen:x?}");
    }
}

/// A speed change started the way software does it: Target Link Speed in Link Control 2, then 1 in Link Control's Retrain Link bit
/// (`Host::retrain_via_config`, two configuration writes). Both engines retrain; Link Status then shows the new current speed, the
/// Link Bandwidth Management Status bit (write 1 to clear), Link Status 2 the equalization bits once a Gen3+ rate was equalized;
/// a target above the capability is capped, one below the current speed retrains at the current speed unless the downshift option
/// is on. Traffic is checked at every stage.
#[test]
fn a_retrain_started_through_link_control_updates_link_status() {
    pcie4_carc::host::set_retrain_seq(vec![3, 2, 3, 8, 1]);
    let cfg = CoreCfg { link_gen: 3, rc_link_gen: 1, allow_downshift: true, ..cfg_for(Width::W512, 4) };
    let r = run_prog_cfg(Path::Composed, "retrain_cfg", cfg, false, false);
    assert!(r.pass, "{:#?}", verdict_lines(&r));
    // (speed, LBMS) after stages 0.. : trained at Gen1 (the root complex is capped), then 3, 2, 3, 8 capped to 3, 1
    for (stage, (speed, lbms)) in [(1u32, false), (3, true), (2, true), (3, true), (3, true), (1, true)].into_iter().enumerate() {
        let (s, w, b, a, ls2) = status_line(&r, "retrain_cfg", &format!("stage {stage}"));
        assert_eq!((s, w, b, a), (speed, 4, lbms, false), "stage {stage}");
        // Equalization runs on the first change to a Gen3+ rate and is reported from then on (until the link goes down)
        assert_eq!(ls2 & 0x1e, if stage >= 1 { 0x1e } else { 0 }, "stage {stage}: Link Status 2 {ls2:#x}");
    }
    assert_eq!(l0_speeds(&r), [0, 2, 1, 2, 0], "cfg_current_speed codes in L0 (the same-rate retrain shows no change)");
    // without the option a downward target retrains at the current speed
    pcie4_carc::host::set_retrain_seq(vec![3, 1]);
    let cfg = CoreCfg { link_gen: 3, rc_link_gen: 1, ..cfg_for(Width::W512, 4) };
    let r = run_prog_cfg(Path::Composed, "retrain_cfg", cfg, false, false);
    assert!(r.pass, "{:#?}", verdict_lines(&r));
    assert_eq!(status_line(&r, "retrain_cfg", "stage 2").0, 3, "a target below the current speed without allow_downshift keeps the speed");
    // the fast path has no LTSSM
    let cfg = CoreCfg { link_gen: 3, rc_link_gen: 1, ..cfg_for(Width::W512, 4) };
    let f = run_prog_cfg(Path::Fast(FastCfg::default()), "retrain_cfg", cfg, false, false);
    assert!(!f.pass && f.lines.iter().any(|l| l.contains("needs the composed path")), "{:#?}", f.lines);
}

/// Recovery.Speed with its electrical idle on the whole shell, and its fallback: the endpoint fails RcvrLock at Gen3, so a retrain
/// to Gen3 through Link Control ends at the previous speed (Link Status shows Gen1, Link Bandwidth Management Status set, the
/// traffic passes); with the failure on another generation, or none, the same retrain reaches Gen3.
#[test]
fn a_failed_lock_after_a_retrain_through_link_control_falls_back() {
    pcie4_carc::host::set_retrain_seq(vec![3]);
    for (fail, want) in [(3u32, 1u32), (4, 3), (0, 3)] {
        let cfg = CoreCfg { link_gen: 3, rc_link_gen: 1, speed_ei: true, speed_fail_rate: fail, ..cfg_for(Width::W512, 4) };
        let r = run_prog_cfg(Path::Composed, "retrain_cfg", cfg, false, false);
        assert!(r.pass, "fail at gen{fail}: {:#?}", verdict_lines(&r));
        let (s, w, lbms, labs, _) = status_line(&r, "retrain_cfg", "stage 1");
        assert_eq!((s, w, lbms, labs), (want, 4, true, false), "fail at gen{fail}");
    }
    assert!(CoreCfg { speed_fail_rate: 3, ..cfg_for(Width::W512, 4) }.validate().is_err(), "the failure injection needs speed_ei");
}

/// The endpoint asks for a speed change on its own: Link Status afterwards shows the new speed and Link Autonomous Bandwidth Status
/// (and not Link Bandwidth Management Status); Hardware Autonomous Speed Disable (Link Control 2 bit 5, set by the host) makes
/// the request fail and leaves the link where it was; without the option the request fails too.
#[test]
fn an_autonomous_speed_change_shows_in_link_status() {
    for (from, to) in [(4u32, 2u32), (2, 3), (3, 4)] {
        pcie4_carc::host::set_quiet_disable(false, false);
        let cfg = CoreCfg { link_gen: from, allow_downshift: true, autonomous: true, speed_ei: true, ..cfg_for(Width::W512, 4) };
        let mut asked = None;
        let r = run_prog_hook(Path::Composed, "quiet_status", cfg, false, false, &mut |core, out| when_quiet(&mut asked, core, out, |c| c.request_autonomous_change(to)));
        assert_eq!(asked, Some(Ok(())), "gen{from} -> gen{to}");
        assert!(r.pass, "gen{from} -> gen{to}: {:#?}", verdict_lines(&r));
        let b = status_line(&r, "quiet_status", "before");
        let a = status_line(&r, "quiet_status", "after");
        assert_eq!((b.0, b.2, b.3), (from, false, false));
        assert_eq!((a.0, a.1, a.2, a.3), (to, 4, false, true), "gen{from} -> gen{to}: speed, width, LBMS, LABS");
        assert_eq!(l0_speeds(&r).last(), Some(&((to.min(4) - 1) as u8)));
    }
    // Hardware Autonomous Speed Disable
    pcie4_carc::host::set_quiet_disable(true, false);
    let cfg = CoreCfg { link_gen: 3, autonomous: true, ..cfg_for(Width::W512, 4) };
    let mut asked = None;
    let r = run_prog_hook(Path::Composed, "quiet_status", cfg, false, false, &mut |core, out| when_quiet(&mut asked, core, out, |c| c.request_autonomous_change(2)));
    assert!(matches!(&asked, Some(Err(e)) if e.contains("Hardware Autonomous Speed Disable")), "{asked:?}");
    assert!(r.pass);
    let a = status_line(&r, "quiet_status", "after");
    assert_eq!((a.0, a.2, a.3), (3, false, false), "the link stayed where it was");
    // option off
    pcie4_carc::host::set_quiet_disable(false, false);
    let mut asked = None;
    let _ = run_prog_hook(Path::Composed, "quiet_status", CoreCfg { link_gen: 3, ..cfg_for(Width::W512, 4) }, false, false, &mut |core, out| {
        when_quiet(&mut asked, core, out, |c| c.request_autonomous_change(2))
    });
    assert!(matches!(&asked, Some(Err(e)) if e.contains("CoreCfg::autonomous")), "{asked:?}");
}

/// The same for width: the endpoint narrows the link on its own (x8 -> x4, `cfg_negotiated_width` and Link Status follow, Link
/// Autonomous Bandwidth Status set, traffic passes), and Hardware Autonomous Width Disable (Link Control bit 9) refuses it.
#[test]
fn an_autonomous_width_change_shows_in_link_status_and_the_status_ports() {
    pcie4_carc::host::set_quiet_disable(false, false);
    let cfg = CoreCfg { link_gen: 3, negotiate_width: true, autonomous: true, ..cfg_for(Width::W512, 8) };
    let mut asked = None;
    let r = run_prog_hook(Path::Composed, "quiet_status", cfg, false, false, &mut |core, out| when_quiet(&mut asked, core, out, |c| c.request_autonomous_width(4)));
    assert_eq!(asked, Some(Ok(())));
    assert!(r.pass, "{:#?}", verdict_lines(&r));
    let a = status_line(&r, "quiet_status", "after");
    assert_eq!((a.0, a.1, a.2, a.3), (3, 4, false, true), "speed, width, LBMS, LABS");
    assert_eq!(status_line(&r, "quiet_status", "before").1, 8);
    let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
    assert_eq!((l0[0].3, l0.last().unwrap().3), (3, 2), "cfg_negotiated_width x8 then x4");
    // Hardware Autonomous Width Disable
    pcie4_carc::host::set_quiet_disable(false, true);
    let cfg = CoreCfg { link_gen: 3, negotiate_width: true, autonomous: true, ..cfg_for(Width::W512, 8) };
    let mut asked = None;
    let r = run_prog_hook(Path::Composed, "quiet_status", cfg, false, false, &mut |core, out| when_quiet(&mut asked, core, out, |c| c.request_autonomous_width(4)));
    assert!(matches!(&asked, Some(Err(e)) if e.contains("Hardware Autonomous Width Disable")), "{asked:?}");
    assert_eq!(status_line(&r, "quiet_status", "after").1, 8);
    pcie4_carc::host::set_quiet_disable(false, false);
}

/// Lane reversal on the whole shell: the board crosses the lanes over the negotiated width, the endpoint finds the reversal in
/// Configuration, and the program's traffic passes at x4, x8 and x16 (and with a x16 root complex over a x4 endpoint).
#[test]
fn reversed_lanes_carry_the_program_traffic() {
    for (g, lw, rcw) in [(1u32, 4u32, 0u32), (3, 8, 0), (3, 16, 0), (1, 4, 16), (3, 16, 4)] {
        let cfg = CoreCfg { link_gen: g, negotiate_width: true, lane_reversal: true, rc_link_width: rcw, ..cfg_for(Width::W512, lw) };
        let want = cfg.negotiated_width();
        let r = run_prog_cfg(Path::Composed, "pio_smoke", cfg.clone(), false, false);
        assert!(r.pass && r.violations == 0, "gen{g} x{lw}/{rcw}: {:#?}", verdict_lines(&r));
        let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
        assert!(!l0.is_empty() && l0.iter().all(|s| u64::from(s.3) == cfg.width_code()), "gen{g} x{lw}/{rcw}: x{want}: {:x?}", r.status);
        // the traffic the host sees is the same as on the same link with straight lanes
        let straight = run_prog_cfg(Path::Composed, "pio_smoke", CoreCfg { lane_reversal: false, ..cfg }, false, false);
        assert_eq!(verdict_lines(&r), verdict_lines(&straight), "gen{g} x{lw}/{rcw}: reversed and straight lanes give the same program result");
        // Configuration converges on its own: the link is up about as soon as the straight one (a state that gave up on an
        // expired 20000-iteration watchdog would take over 300000 symbol clocks)
        assert!(r.up_cycle <= straight.up_cycle + straight.up_cycle / 4 + 100, "gen{g} x{lw}/{rcw}: reversed link up at cycle {}, straight at {}", r.up_cycle, straight.up_cycle);
    }
    assert!(CoreCfg { lane_reversal: true, ..cfg_for(Width::W512, 4) }.validate().is_err(), "lane reversal needs negotiate_width");
}

/// x12: ports of 12 lanes (and x16 against x12) settle at x12, the program's traffic passes on both paths, `cfg_negotiated_width`
/// has code 5 and Link Status says 12; without the option 12 is not a width, and x12 is refused at flit rates.
#[test]
fn x12_links() {
    for (lw, rcw) in [(12u32, 0u32), (16, 12), (12, 16)] {
        let cfg = CoreCfg { link_gen: 3, negotiate_width: true, x12: true, rc_link_width: rcw, ..cfg_for(Width::W512, lw) };
        assert_eq!(cfg.negotiated_width(), 12);
        for path in [Path::Composed, Path::Fast(FastCfg::default())] {
            let fast = matches!(path, Path::Fast(_));
            let r = run_prog_cfg(path, "pio_smoke", cfg.clone(), false, false);
            assert!(r.pass && r.violations == 0, "x{lw}/{rcw} fast={fast}: {:#?}", verdict_lines(&r));
            let l0: Vec<_> = r.status.iter().filter(|s| s.2 == 0x10).collect();
            assert!(!l0.is_empty() && l0.iter().all(|s| s.3 == 5), "x{lw}/{rcw} fast={fast}: cfg_negotiated_width code 5: {:x?}", r.status);
            let path = if fast { Path::Fast(FastCfg::default()) } else { Path::Composed };
            let q = run_prog_cfg(path, "quiet_status", cfg.clone(), false, false);
            assert_eq!(status_line(&q, "quiet_status", "before").1, 12, "Link Status width, x{lw}/{rcw} fast={fast}");
        }
    }
    assert!(CoreCfg { negotiate_width: true, ..cfg_for(Width::W512, 12) }.validate().is_err(), "x12 ports need the X12 option");
    assert!(CoreCfg { x12: true, ..cfg_for(Width::W512, 12) }.validate().is_err(), "X12 needs NEGOTIATE_WIDTH");
    assert!(CoreCfg { negotiate_width: true, x12: true, link_gen: 6, ..cfg_for(Width::W512, 12) }.validate().is_err(), "no x12 at flit rates");
    assert_eq!(CoreCfg { negotiate_width: true, ..cfg_for(Width::W512, 16) }.negotiated_width(), 16);
}
