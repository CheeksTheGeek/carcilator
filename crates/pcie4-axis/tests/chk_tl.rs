// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-TL: the AXI4-Stream protocol checker (`pcie4_axis::check`). One positive test per interface and width (streams made
//! with the crate's packers: zero violations, every alignment, parity on and off, random `tready` stalls) and one negative
//! test per rule (a hand-broken stream triggers exactly that rule).

use std::collections::BTreeSet;
use std::sync::atomic::AtomicUsize;

use pcie_rev::SpecRev;

static SWEPT: AtomicUsize = AtomicUsize::new(0);

use pcie4_axis::bits::set_bits;
use pcie4_axis::check::{AxisSample, Checker, CheckerConfig, Cto, Rule, Sample, Sideband};
use pcie4_axis::tuser::field;
use pcie4_axis::{
    Alignment, AxiConfig, Beat, CcDesc, CcItem, CcPacker, CqItem, CqPacker, Error, Interface, RcDesc, RcItem, RcPacker,
    RequestType, RqItem, RqPacker, Width, rc_descriptor_completion_timeout,
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn cfg(w: Width, a: Alignment, parity: bool) -> AxiConfig {
    AxiConfig { width: w, align: a, straddle: false, straddle_tlps: 2, parity }
}

const BOTH: [Alignment; 2] = [Alignment::DwordAligned, Alignment::AddressAligned];
const LENS: [usize; 11] = [1, 2, 3, 4, 5, 8, 9, 16, 17, 33, 64];

// ------------------------------------------------------------------ bench

struct Tb {
    c: Checker,
    side: Sideband,
    rng: Rng,
    /// What was fed, to replay it at every Base revision (`only` is a sweep: the rule is flagged exactly where it exists).
    cfg: CheckerConfig,
    log: Vec<Ev>,
}

/// One thing done to the checker.
#[derive(Clone)]
enum Ev {
    Sample(Box<Sample>),
    Reset,
    Rcb(u32),
    Finish,
}

impl Tb {
    fn with(cfg: CheckerConfig) -> Tb {
        Tb::with_np(cfg, 3)
    }

    /// `np_req` is driven from the first cycle (3 builds credit; 0 leaves the counter at 0).
    fn with_np(cfg: CheckerConfig, np_req: u8) -> Tb {
        let side = Sideband { pcie_cq_np_req: np_req, cfg_max_payload: 3, cfg_max_read_req: 5, ..Sideband::default() };
        let mut tb = Tb { c: Checker::with_config(cfg).unwrap(), side, rng: Rng(0x1234_5678_9abc_def1), cfg, log: Vec::new() };
        tb.gap(3);
        tb
    }

    fn step(&mut self, f: impl FnOnce(&mut Sample)) {
        let mut s = self.c.idle_sample();
        s.side = self.side;
        f(&mut s);
        self.c.sample(&s);
        self.log.push(Ev::Sample(Box::new(s)));
    }

    fn finish(&mut self) {
        self.c.finish();
        self.log.push(Ev::Finish);
    }

    fn reset(&mut self) {
        self.c.reset();
        self.log.push(Ev::Reset);
    }

    fn set_rcb(&mut self, b: u32) {
        self.c.set_rcb(b);
        self.log.push(Ev::Rcb(b));
    }

    fn gap(&mut self, n: usize) {
        for _ in 0..n {
            self.step(|_| {});
        }
    }

    fn send(&mut self, i: Interface, beats: &[Beat]) {
        for b in beats {
            self.step(|s| *s.axis_mut(i) = AxisSample::with_beat(b, true));
        }
    }

    /// As `send` with random `tready` back-pressure: the beat is presented until accepted.
    fn send_stalled(&mut self, i: Interface, beats: &[Beat]) {
        for b in beats {
            loop {
                let ready = self.rng.next() & 3 != 0;
                self.step(|s| *s.axis_mut(i) = AxisSample::with_beat(b, ready));
                if ready {
                    break;
                }
            }
        }
    }

    fn rules(&self) -> BTreeSet<Rule> {
        self.c.violations().iter().map(|v| v.rule).collect()
    }

    fn only(&self, r: Rule) {
        assert_eq!(self.rules(), BTreeSet::from([r]), "{}\n{:#?}", self.c.summary(), self.c.violations());
        self.sweep(r);
    }

    /// The same stream at every Base revision: exactly `r` where the rule exists there, nothing where it does not (a rule that did
    /// not exist is off).
    fn sweep(&self, r: Rule) {
        let id = format!("CHK-TL:{r:?}");
        for rev in SpecRev::ALL {
            let mut c = Checker::with_config(self.cfg).unwrap();
            c.set_spec_rev(rev);
            for e in &self.log {
                match e {
                    Ev::Sample(s) => c.sample(s.as_ref()),
                    Ev::Reset => c.reset(),
                    Ev::Rcb(b) => c.set_rcb(*b),
                    Ev::Finish => c.finish(),
                }
            }
            let got: BTreeSet<Rule> = c.violations().iter().map(|v| v.rule).collect();
            let want = if pcie_rev::oracle::applies(&id, rev) { BTreeSet::from([r]) } else { BTreeSet::new() };
            assert_eq!(got, want, "{id} at spec_rev {rev}");
            SWEPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn clean(&self) {
        assert!(self.c.violations().is_empty(), "{}\n{:#?}", self.c.summary(), self.c.violations());
    }
}

// ------------------------------------------------------------------ packet builders

fn mod_dw(w: Width) -> usize {
    if w == Width::W512 { 4 } else { w.dws() }
}

/// CQ/RQ descriptor: DW0/1 address, DW2 count | type << 11 | requester, DW3 tag.
fn req_desc(rt: u8, addr: u64, count: usize, tag: u8) -> [u32; 4] {
    [addr as u32 & !3, (addr >> 32) as u32, count as u32 | u32::from(rt) << 11 | 0x0100 << 16, u32::from(tag)]
}

fn cq_pkt(c: AxiConfig, rt: RequestType, addr: u64, count: usize, payload: &[u32], first: u8, last: u8) -> Vec<Beat> {
    let it = CqItem {
        desc: req_desc(rt.bits(), addr, count, 0),
        payload: payload.to_vec(),
        first_be: first,
        last_be: last,
        ..CqItem::default()
    };
    CqPacker::new(c).unwrap().pack(&it).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn rq_pkt(
    c: AxiConfig,
    rt: RequestType,
    addr: u64,
    count: usize,
    payload: &[u32],
    first: u8,
    last: u8,
    tag: u8,
    seq: u8,
) -> Vec<Beat> {
    let off = if c.align == Alignment::AddressAligned { ((addr >> 2) as usize % mod_dw(c.width)) as u8 } else { 0 };
    let it = RqItem {
        desc: req_desc(rt.bits(), addr, count, tag),
        payload: payload.to_vec(),
        first_be: first,
        last_be: last,
        addr_offset: off,
        seq_num: seq,
        ..RqItem::default()
    };
    RqPacker::new(c).unwrap().pack(&it).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn cc_pkt(c: AxiConfig, lower: u32, bc: u32, dc: usize, tag: u8, status: u8, payload: &[u32]) -> Vec<Beat> {
    let d = CcDesc {
        lower_addr: lower as u8,
        byte_count: bc as u16,
        dword_count: dc as u16,
        status,
        requester_id: 0x0100,
        tag,
        ..CcDesc::default()
    };
    CcPacker::new(c).unwrap().pack(&CcItem { desc: d.pack(), payload: payload.to_vec(), discontinue: false }).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn rc_pkt(c: AxiConfig, lower: u32, bc: u32, dc: usize, tag: u8, done: bool, err: u8, payload: &[u32]) -> Vec<Beat> {
    let d = RcDesc {
        lower_addr: lower as u16,
        error_code: err,
        byte_count: bc as u16,
        dword_count: dc as u16,
        request_completed: done,
        requester_id: 0x0100,
        tag,
        ..RcDesc::default()
    };
    let off = if c.align == Alignment::AddressAligned { (lower as usize >> 2) % mod_dw(c.width) } else { 0 };
    RcPacker::new(c)
        .unwrap()
        .pack(&RcItem { desc: d.pack(), payload: payload.to_vec(), payload_dw_offset: off, discontinue: false })
        .unwrap()
}

/// Split completions of a read of `bytes` bytes at `addr`: (lower address, byte count, dword count), chunks stop at 64 B
/// boundaries and are at most `max` bytes.
fn splits(addr: u32, bytes: u32, max: u32) -> Vec<(u32, u32, usize)> {
    let (mut a, mut rem, mut out) = (addr, bytes, Vec::new());
    while rem > 0 {
        let n = rem.min(max).min(64 - a % 64);
        out.push((a & 0x7f, rem, ((a & 3) + n).div_ceil(4) as usize));
        a += n;
        rem -= n;
    }
    out
}

fn words(n: usize, seed: u32) -> Vec<u32> {
    (0..n as u32).map(|i| seed.wrapping_mul(0x9E37_79B1).wrapping_add(i * 0x0101_0101 + 1)).collect()
}

fn bes(count: usize) -> (u8, u8) {
    if count == 1 { (0xf, 0) } else { (0xf, 0xf) }
}

// ------------------------------------------------------------------ positive streams

fn positive(iface: Interface, w: Width) {
    for a in BOTH {
        for parity in [false, true] {
            let c = cfg(w, a, parity);
            let mut tb = Tb::with(CheckerConfig::uniform(c));
            let n_cycles = match iface {
                Interface::Cq => pos_cq(&mut tb, c),
                Interface::Cc => pos_cc(&mut tb, c),
                Interface::Rq => pos_rq(&mut tb, c),
                Interface::Rc => pos_rc(&mut tb, c),
            };
            assert!(n_cycles > 10, "stream too short");
            tb.gap(2);
            tb.finish();
            tb.clean();
            assert!(tb.c.summary().contains("PASS"));
        }
    }
    // client-managed tags with reuse after the final completion
    let mut cc = CheckerConfig::uniform(cfg(w, Alignment::DwordAligned, false));
    cc.client_tags = true;
    if iface == Interface::Rq {
        let c = cc.rq;
        let mut tb = Tb::with(cc);
        for round in 0..3u8 {
            for tag in 0..4u8 {
                tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemRead, 0x2000, 8, &[], 0xf, 0xf, tag, 0));
                tb.gap(1);
            }
            for tag in 0..4u8 {
                let p = words(8, u32::from(tag) + u32::from(round));
                tb.send(Interface::Rc, &rc_pkt(c, 0, 32, 8, tag, true, 0, &p));
            }
            tb.gap(1);
        }
        tb.finish();
        tb.clean();
    }
}

fn pos_cq(tb: &mut Tb, c: AxiConfig) -> u64 {
    for (k, &n) in LENS.iter().enumerate() {
        let addr = 0x1000 + 4 * (n as u64 % 7);
        let p = words(n, n as u32);
        let (f, l) = bes(n);
        let (f, l) = if n >= 3 && k % 2 == 1 { (0b1100, 0b0011) } else { (f, l) };
        tb.send_stalled(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, addr, n, &p, f, l));
        tb.gap(k % 3);
        tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, addr, n, &[], f, l));
    }
    // zero-length write (1-DW payload, byte enables 0) and a non-contiguous 2-DW request
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x40, 1, &[0x1234], 0, 0));
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x48, 2, &words(2, 9), 0b1010, 0b0101));
    // atomic (all-ones enables) and a discontinued write (flag on the last beat)
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::FetchAdd, 0x80, 1, &[5], 0xf, 0xf));
    let it = CqItem {
        desc: req_desc(0, 0x100, 4, 0),
        payload: vec![],
        first_be: 0xf,
        last_be: 0xf,
        ..CqItem::default()
    };
    tb.send(Interface::Cq, &CqPacker::new(c).unwrap().pack(&it).unwrap());
    let it = CqItem { desc: req_desc(1, 0x100, 4, 0), payload: words(4, 3), first_be: 0xf, last_be: 0xf, discontinue: true, ..CqItem::default() };
    tb.send(Interface::Cq, &CqPacker::new(c).unwrap().pack(&it).unwrap());
    tb.c.cycles()
}

fn pos_cc(tb: &mut Tb, c: AxiConfig) -> u64 {
    for (k, &n) in LENS.iter().enumerate() {
        // single completion
        let p = words(n, n as u32);
        tb.send_stalled(Interface::Cc, &cc_pkt(c, 0, n as u32 * 4, n, k as u8, 0, &p));
        tb.gap(k % 2);
    }
    // split completions: 256 B read at 0x10 in 64 B pieces, and a read at an unaligned byte address
    for (tag, (addr, bytes)) in [(0x10u32, 256u32), (0x22, 10), (0x7c, 200)].into_iter().enumerate() {
        for (lower, bc, dc) in splits(addr, bytes, 128) {
            let p = words(dc, lower);
            tb.send(Interface::Cc, &cc_pkt(c, lower, bc, dc, 100 + tag as u8, 0, &p));
        }
    }
    // no-data completion, UR and CA with the 5-DW header log
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 1, 0, &[]));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 2, 1, &words(5, 7)));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 3, 4, &words(5, 8)));
    tb.c.cycles()
}

fn pos_rq(tb: &mut Tb, c: AxiConfig) -> u64 {
    for (k, &n) in LENS.iter().enumerate() {
        let tag = k as u8;
        let addr = 0x2000 + 4 * (n as u64 % 5);
        let p = words(n, n as u32);
        let (f, l) = bes(n);
        tb.send_stalled(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, addr, n, &p, f, l, 0, k as u8 + 1));
        tb.step(|s| {
            s.side.pcie_rq_seq_num_vld0 = true;
            s.side.pcie_rq_seq_num0 = k as u8 + 1;
        });
        tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemRead, addr, n, &[], f, l, tag, 0));
        tb.step(|s| {
            s.side.pcie_rq_tag_vld0 = true;
            s.side.pcie_rq_tag0 = tag;
        });
    }
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0x40, 1, &[1], 0, 0, 0, 0));
    tb.c.cycles()
}

fn pos_rc(tb: &mut Tb, c: AxiConfig) -> u64 {
    for (k, &n) in LENS.iter().enumerate() {
        let addr = 0x100 + 4 * (n as u32 % 3);
        for (lower, bc, dc) in splits(addr, n as u32 * 4, 128) {
            let done = bc as usize <= dc * 4;
            let p = words(dc, lower);
            tb.send_stalled(Interface::Rc, &rc_pkt(c, lower, bc, dc, k as u8, done, 0, &p));
        }
        tb.gap(k % 2);
    }
    // unaligned small read, zero-length read completion (1-DW payload, 1 byte enabled), timeout, invalid-tag completion
    tb.send(Interface::Rc, &rc_pkt(c, 2, 10, 3, 50, true, 0, &words(3, 4)));
    tb.send(Interface::Rc, &rc_pkt(c, 0, 1, 1, 51, true, 0, &[0xab]));
    let d = rc_descriptor_completion_timeout(0, 52);
    tb.send(Interface::Rc, &RcPacker::new(c).unwrap().pack(&RcItem { desc: d, ..RcItem::default() }).unwrap());
    tb.send(Interface::Rc, &rc_pkt(c, 0, 4, 0, 53, true, 6, &[]));
    tb.c.cycles()
}

macro_rules! pos {
    ($name:ident, $i:expr, $w:expr) => {
        #[test]
        fn $name() {
            positive($i, $w);
        }
    };
}
pos!(positive_cq_w64, Interface::Cq, Width::W64);
pos!(positive_cq_w128, Interface::Cq, Width::W128);
pos!(positive_cq_w256, Interface::Cq, Width::W256);
pos!(positive_cq_w512, Interface::Cq, Width::W512);
pos!(positive_cc_w64, Interface::Cc, Width::W64);
pos!(positive_cc_w128, Interface::Cc, Width::W128);
pos!(positive_cc_w256, Interface::Cc, Width::W256);
pos!(positive_cc_w512, Interface::Cc, Width::W512);
pos!(positive_rq_w64, Interface::Rq, Width::W64);
pos!(positive_rq_w128, Interface::Rq, Width::W128);
pos!(positive_rq_w256, Interface::Rq, Width::W256);
pos!(positive_rq_w512, Interface::Rq, Width::W512);
pos!(positive_rc_w64, Interface::Rc, Width::W64);
pos!(positive_rc_w128, Interface::Rc, Width::W128);
pos!(positive_rc_w256, Interface::Rc, Width::W256);
pos!(positive_rc_w512, Interface::Rc, Width::W512);

// ------------------------------------------------------------------ negative tests

fn w128() -> (Tb, AxiConfig) {
    let c = cfg(Width::W128, Alignment::DwordAligned, false);
    (Tb::with(CheckerConfig::uniform(c)), c)
}

/// CQ memory write of 4 DWs at 128 bits: two beats (descriptor, payload).
fn cq_write4(c: AxiConfig) -> Vec<Beat> {
    cq_pkt(c, RequestType::MemWrite, 0x1000, 4, &words(4, 1), 0xf, 0xf)
}

fn cq_read4(c: AxiConfig) -> Vec<Beat> {
    cq_pkt(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf)
}

fn rq_read4(c: AxiConfig, tag: u8) -> Vec<Beat> {
    rq_pkt(c, RequestType::MemRead, 0x2000, 4, &[], 0xf, 0xf, tag, 0)
}

fn setf(b: &mut Beat, i: Interface, w: Width, name: &str, val: u64) {
    let f = field(i, w, name).unwrap();
    set_bits(&mut b.tuser, f.lo, f.width, val);
}

fn present(tb: &mut Tb, i: Interface, b: &Beat, ready: bool) {
    tb.step(|s| *s.axis_mut(i) = AxisSample::with_beat(b, ready));
}

#[test]
fn neg_tvalid_drop() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    present(&mut tb, Interface::Cq, &b[0], false);
    tb.gap(1);
    tb.only(Rule::TvalidDrop);
}

#[test]
fn neg_tvalid_mid_packet() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    tb.gap(1);
    tb.only(Rule::TvalidMidPacket);
}

#[test]
fn neg_stable_tdata() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    let mut bad = b[1].clone();
    bad.tdata[0] ^= 0xff;
    present(&mut tb, Interface::Cq, &bad, false);
    present(&mut tb, Interface::Cq, &b[1], true);
    tb.only(Rule::StableTdata);
}

#[test]
fn neg_stable_tkeep() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    let mut bad = b[1].clone();
    bad.tkeep = 0b0111;
    present(&mut tb, Interface::Cq, &bad, false);
    present(&mut tb, Interface::Cq, &b[1], true);
    tb.only(Rule::StableTkeep);
}

#[test]
fn neg_stable_tlast() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    let mut bad = b[1].clone();
    bad.tlast = false;
    present(&mut tb, Interface::Cq, &bad, false);
    present(&mut tb, Interface::Cq, &b[1], true);
    tb.only(Rule::StableTlast);
}

#[test]
fn neg_stable_tuser() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    let mut bad = b[1].clone();
    set_bits(&mut bad.tuser, 87, 1, 1); // undefined bit of the 88-bit port
    present(&mut tb, Interface::Cq, &bad, false);
    present(&mut tb, Interface::Cq, &b[1], true);
    tb.only(Rule::StableTuser);
}

#[test]
fn neg_x_tvalid() {
    let (mut tb, _) = w128();
    tb.step(|s| s.cq.has_x.tvalid = true);
    tb.only(Rule::XTvalid);
}

#[test]
fn neg_x_tready() {
    let (mut tb, _) = w128();
    tb.step(|s| s.rc.has_x.tready = true);
    tb.only(Rule::XTready);
}

#[test]
fn neg_x_payload_signals_only_while_tvalid() {
    // X on the data signals of an idle interface is fine; with tvalid it is one rule per signal.
    for rule in [Rule::XTdata, Rule::XTkeep, Rule::XTlast, Rule::XTuser] {
        let (mut tb, c) = w128();
        let b = cq_read4(c);
        tb.step(|s| {
            let mut a = AxisSample::idle(&c, Interface::Cq);
            a.has_x.tdata = true;
            a.has_x.tkeep = true;
            a.has_x.tlast = true;
            a.has_x.tuser = true;
            s.cq = a;
        });
        tb.clean();
        tb.step(|s| {
            let mut a = AxisSample::with_beat(&b[0], true);
            match rule {
                Rule::XTdata => a.has_x.tdata = true,
                Rule::XTkeep => a.has_x.tkeep = true,
                Rule::XTlast => a.has_x.tlast = true,
                _ => a.has_x.tuser = true,
            }
            s.cq = a;
        });
        tb.only(rule);
    }
}

#[test]
fn neg_x_sideband() {
    let (mut tb, _) = w128();
    tb.side.has_x.rq_tag_av = true;
    tb.gap(1);
    tb.only(Rule::XSideband);
}

#[test]
fn neg_bad_sample_shape() {
    let (mut tb, _) = w128();
    tb.step(|s| {
        s.cc.tdata.pop();
    });
    tb.only(Rule::BadSampleShape);
}

#[test]
fn neg_tkeep_not_contiguous() {
    let (mut tb, c) = w128();
    let mut b = cq_write4(c);
    b[1].tkeep = 0b1011;
    tb.send(Interface::Cq, &b);
    tb.only(Rule::TkeepNotContiguous);
}

#[test]
fn neg_tkeep_above_width() {
    let c = cfg(Width::W64, Alignment::DwordAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cq_pkt(c, RequestType::MemWrite, 0x1000, 1, &[1], 0xf, 0);
    b[1].tkeep |= 0b100; // [7:2] must be driven 0 at 64 bits
    tb.send(Interface::Cq, &b);
    tb.only(Rule::TkeepAboveWidth);
}

#[test]
fn neg_tkeep_partial_before_last() {
    let (mut tb, c) = w128();
    let mut b = cq_write4(c);
    b[0].tkeep = 0b0111;
    tb.send(Interface::Cq, &b);
    tb.only(Rule::TkeepPartialBeforeLast);
}

#[test]
fn neg_descriptor_truncated() {
    let c = cfg(Width::W64, Alignment::DwordAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cq_pkt(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf);
    b[0].tlast = true; // 2 of 4 descriptor DWs
    tb.send(Interface::Cq, &b[..1]);
    tb.only(Rule::DescriptorTruncated);
}

#[test]
fn neg_bad_request_type() {
    let (mut tb, c) = w128();
    let it = CqItem { desc: req_desc(15, 0x1000, 1, 0), ..CqItem::default() };
    tb.send(Interface::Cq, &CqPacker::new(c).unwrap().pack(&it).unwrap());
    tb.only(Rule::BadRequestType);
}

#[test]
fn neg_bad_dword_count() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x1000, 0, &[], 0xf, 0xf));
    tb.only(Rule::BadDwordCount);
}

#[test]
fn neg_length_mismatch() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 4, &words(3, 1), 0xf, 0xf));
    tb.only(Rule::LengthMismatch);
}

#[test]
fn neg_gap_not_null() {
    let c = cfg(Width::W128, Alignment::AddressAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    // address DW offset 1: descriptor beat, then [gap, payload DW0..2], payload DW3
    let mut b = cq_pkt(c, RequestType::MemWrite, 0x1004, 4, &words(4, 1), 0xf, 0xf);
    assert_eq!(b.len(), 3);
    b[1].tdata[0] |= 1;
    tb.send(Interface::Cq, &b);
    tb.only(Rule::GapNotNull);
}

#[test]
fn neg_addr_offset_range() {
    let (mut tb, c) = w128();
    let mut b = rq_read4(c, 1);
    setf(&mut b[0], Interface::Rq, Width::W128, "addr_offset", 1); // must be 0 in Dword-aligned mode
    tb.send(Interface::Rq, &b);
    tb.only(Rule::AddrOffsetRange);
    let c = cfg(Width::W128, Alignment::AddressAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = rq_read4(c, 1);
    setf(&mut b[0], Interface::Rq, Width::W128, "addr_offset", 5); // >= 4 DWs per beat
    tb.send(Interface::Rq, &b);
    tb.only(Rule::AddrOffsetRange);
}

#[test]
fn neg_sop_mismatch() {
    let (mut tb, c) = w128();
    let mut b = cq_write4(c);
    setf(&mut b[0], Interface::Cq, Width::W128, "sop", 0);
    tb.send(Interface::Cq, &b);
    tb.only(Rule::SopMismatch);
}

#[test]
fn neg_eop_mismatch() {
    let c = cfg(Width::W512, Alignment::DwordAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cq_read4(c);
    setf(&mut b[0], Interface::Cq, Width::W512, "is_eop0_ptr", 9);
    tb.send(Interface::Cq, &b);
    tb.only(Rule::EopMismatch);
}

#[test]
fn neg_straddle_field_non_zero() {
    let c = cfg(Width::W512, Alignment::DwordAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cq_read4(c);
    setf(&mut b[0], Interface::Cq, Width::W512, "is_sop1_ptr", 2);
    tb.send(Interface::Cq, &b);
    tb.only(Rule::StraddleFieldNonZero);
}

#[test]
fn neg_tuser_unused_non_zero() {
    let c = cfg(Width::W64, Alignment::DwordAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cq_pkt(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf);
    set_bits(&mut b[0].tuser, 8 + 20, 1, 1); // byte_en[20]: [31:8] fixed 0 at 64 bits
    tb.send(Interface::Cq, &b);
    tb.only(Rule::TuserUnusedNonZero);
}

#[test]
fn neg_parity_error() {
    let c = cfg(Width::W128, Alignment::DwordAligned, true);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cq_write4(c);
    let f = field(Interface::Cq, Width::W128, "parity").unwrap();
    b[0].tuser[f.lo / 64] ^= 1 << (f.lo % 64);
    tb.send(Interface::Cq, &b);
    tb.only(Rule::ParityError);
}

#[test]
fn neg_last_be_on_single_dw() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 1, &[7], 0xf, 0xf));
    tb.only(Rule::LastBeOnSingleDw);
}

#[test]
fn neg_be_zero_on_multi_dw() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 2, &words(2, 1), 0xf, 0));
    tb.only(Rule::BeZeroOnMultiDw);
}

#[test]
fn neg_be_not_contiguous() {
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0x2000, 3, &words(3, 1), 0b0101, 0xf, 0, 0));
    tb.only(Rule::BeNotContiguous);
}

#[test]
fn neg_atomic_msg_be_not_ones() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::FetchAdd, 0x1000, 1, &[1], 0xf, 0));
    tb.only(Rule::AtomicMsgBeNotOnes);
}

#[test]
fn neg_byte_en_on_non_payload() {
    let (mut tb, c) = w128();
    let mut b = cq_pkt(c, RequestType::MemWrite, 0x1000, 2, &words(2, 1), 0xf, 0xf);
    setf(&mut b[0], Interface::Cq, Width::W128, "byte_en", 1); // descriptor byte 0
    tb.send(Interface::Cq, &b);
    tb.only(Rule::ByteEnOnNonPayload);
    // byte_en beyond tkeep
    let (mut tb, c) = w128();
    let mut b = cq_pkt(c, RequestType::MemWrite, 0x1000, 2, &words(2, 1), 0xf, 0xf);
    setf(&mut b[1], Interface::Cq, Width::W128, "byte_en", 0x00ff | 0x0f00); // payload DW2 not kept
    tb.send(Interface::Cq, &b);
    tb.only(Rule::ByteEnOnNonPayload);
}

#[test]
fn neg_byte_en_not_contiguous() {
    let (mut tb, c) = w128();
    let mut b = cq_write4(c);
    let f = field(Interface::Cq, Width::W128, "byte_en").unwrap();
    b[1].tuser[0] &= !(1 << (f.lo + 5)); // hole in the payload byte enables
    tb.send(Interface::Cq, &b);
    tb.only(Rule::ByteEnNotContiguous);
}

#[test]
fn neg_rq_read_too_large() {
    let (mut tb, c) = w128();
    tb.side.cfg_max_read_req = 0; // 128 B
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemRead, 0x2000, 64, &[], 0xf, 0xf, 1, 0));
    tb.only(Rule::RqReadTooLarge);
}

#[test]
fn neg_rq_write_too_large() {
    let (mut tb, c) = w128();
    tb.side.cfg_max_payload = 0; // 128 B
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0x2000, 40, &words(40, 1), 0xf, 0xf, 0, 0));
    tb.only(Rule::RqWriteTooLarge);
}

#[test]
fn neg_rq_4k_crossing() {
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0xff8, 4, &words(4, 1), 0xf, 0xf, 0, 0));
    tb.only(Rule::Rq4kCrossing);
}

#[test]
fn neg_cfg_encoding() {
    let (mut tb, _) = w128();
    tb.side.cfg_max_payload = 5;
    tb.gap(1);
    tb.only(Rule::CfgEncoding);
    let (mut tb, _) = w128();
    tb.side.cfg_max_read_req = 6;
    tb.gap(1);
    tb.only(Rule::CfgEncoding);
}

#[test]
fn neg_cc_too_large() {
    let (mut tb, c) = w128();
    tb.side.cfg_max_payload = 0;
    tb.send(Interface::Cc, &cc_pkt(c, 0, 160, 40, 1, 0, &words(40, 1)));
    tb.only(Rule::CcTooLarge);
}

#[test]
fn neg_cpl_dword_count() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 4, 1, 0, &words(4, 1)));
    tb.only(Rule::CplDwordCount);
}

#[test]
fn neg_split_byte_count() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 128, 16, 9, 0, &words(16, 1)));
    tb.send(Interface::Cc, &cc_pkt(c, 0x40, 100, 16, 9, 0, &words(16, 2))); // 64 B remain, not 100
    tb.only(Rule::SplitByteCount);
}

#[test]
fn neg_split_lower_addr() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 128, 16, 9, 0, &words(16, 1)));
    tb.send(Interface::Cc, &cc_pkt(c, 0x20, 64, 16, 9, 0, &words(16, 2))); // next address is 0x40
    tb.only(Rule::SplitLowerAddr);
}

#[test]
fn neg_rc_request_completed() {
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 0, 16, 4, 1, false, 0, &words(4, 1)));
    tb.only(Rule::RcRequestCompleted);
}

#[test]
fn neg_discontinue_not_last() {
    let (mut tb, c) = w128();
    let mut b = cq_write4(c);
    setf(&mut b[0], Interface::Cq, Width::W128, "discontinue", 1);
    tb.send(Interface::Cq, &b);
    tb.only(Rule::DiscontinueNotLast);
    let (mut tb, c) = w128();
    let mut b = rc_pkt(c, 0, 16, 4, 1, true, 0, &words(4, 1));
    setf(&mut b[0], Interface::Rc, Width::W128, "discontinue", 1);
    tb.send(Interface::Rc, &b);
    tb.only(Rule::DiscontinueNotLast);
}

#[test]
fn neg_discontinue_no_payload() {
    let (mut tb, c) = w128();
    let mut b = cq_read4(c);
    setf(&mut b[0], Interface::Cq, Width::W128, "discontinue", 1);
    tb.send(Interface::Cq, &b);
    tb.only(Rule::DiscontinueNoPayload);
}

#[test]
fn neg_rq_discontinue_first_beat() {
    let (mut tb, c) = w128();
    let mut b = rq_pkt(c, RequestType::MemWrite, 0x2000, 4, &words(4, 1), 0xf, 0xf, 0, 0);
    setf(&mut b[0], Interface::Rq, Width::W128, "discontinue", 1);
    tb.send(Interface::Rq, &b);
    tb.only(Rule::RqDiscontinueFirstBeat);
}

#[test]
fn neg_rq_discontinue_non_posted() {
    let (mut tb, c) = w128();
    let mut b = rq_pkt(c, RequestType::IoWrite, 0x40, 1, &[1], 0xf, 0, 3, 0);
    assert_eq!(b.len(), 2);
    setf(&mut b[1], Interface::Rq, Width::W128, "discontinue", 1);
    tb.send(Interface::Rq, &b);
    tb.only(Rule::RqDiscontinueNonPosted);
}

#[test]
fn neg_np_without_credit() {
    let c = cfg(Width::W128, Alignment::DwordAligned, false);
    let mut tb = Tb::with_np(CheckerConfig::uniform(c), 0);
    tb.send(Interface::Cq, &cq_read4(c));
    tb.only(Rule::NpWithoutCredit);
}

#[test]
fn np_credit_counter_follows_the_pg213_text() {
    // np_req = 01 adds one credit per idle cycle; each delivery with np_req = 00 consumes one.
    let c = cfg(Width::W128, Alignment::DwordAligned, false);
    let mut tb = Tb::with_np(CheckerConfig::uniform(c), 0);
    tb.step(|s| s.side.pcie_cq_np_req = 1);
    tb.send(Interface::Cq, &cq_read4(c)); // credit 1 at this beat, then 0
    tb.clean();
    tb.send(Interface::Cq, &cq_read4(c)); // credit 0
    tb.only(Rule::NpWithoutCredit);
    // posted traffic needs no credit
    let mut tb = Tb::with_np(CheckerConfig::uniform(c), 0);
    tb.send(Interface::Cq, &cq_write4(c));
    tb.clean();
}

#[test]
fn neg_np_req_count_range() {
    let (mut tb, _) = w128();
    tb.side.pcie_cq_np_req_count = 33;
    tb.gap(1);
    tb.only(Rule::NpReqCountRange);
}

#[test]
fn neg_client_tag_reuse() {
    let mut cc = CheckerConfig::uniform(cfg(Width::W128, Alignment::DwordAligned, false));
    cc.client_tags = true;
    let mut tb = Tb::with(cc);
    tb.send(Interface::Rq, &rq_read4(cc.rq, 7));
    tb.send(Interface::Rq, &rq_read4(cc.rq, 8));
    tb.clean();
    tb.send(Interface::Rq, &rq_read4(cc.rq, 7)); // no RC with request_completed in between
    tb.only(Rule::ClientTagReuse);
}

/// CHK-TL:CplTimeout: a non-posted request nobody completes is reported once the upper bound of the Completion Timeout range ends, and the
/// bound follows the Base revision and the programmed Completion Timeout Value. The bounds below are written out by hand from the cited
/// texts: Base 1.0 2.12 "The Completion Timeout timer must expire if a Request is not completed in 50 ms" (no Device Control 2: every value
/// reads as that one range); Base 2.0 and later, Device Control 2 "Completion Timeout Value": 0000b default range 50 us to 50 ms, 0001b 50 us to
/// 100 us, 0010b 1 ms to 10 ms, 0101b 16 ms to 55 ms, 0110b 65 ms to 210 ms (ranges A and B).
#[test]
fn neg_cpl_timeout_follows_the_revision_and_the_programmed_range() {
    // (Completion Timeout Value, upper bound in us at 1.0, upper bound in us from 2.0)
    let table: [(u8, u64, u64); 5] = [(0b0000, 50_000, 50_000), (0b0001, 50_000, 100), (0b0010, 50_000, 10_000), (0b0101, 50_000, 55_000), (0b0110, 50_000, 210_000)];
    let mut runs = 0;
    for rev in SpecRev::ALL {
        for (value, hi10, hi20) in table {
            let hi = if rev == SpecRev::V1_0 { hi10 } else { hi20 };
            // the user clock is 100 kHz: one sample is 10 us
            for (samples, want) in [(hi / 10 - 3, false), (hi / 10 + 3, true)] {
                let mut cc = CheckerConfig::uniform(cfg(Width::W128, Alignment::DwordAligned, false));
                cc.client_tags = true;
                let mut tb = Tb::with(cc);
                tb.c.set_spec_rev(rev);
                tb.c.set_cto(Some(Cto { value, disable: false, clk_khz: 100 }));
                tb.send(Interface::Rq, &rq_read4(cc.rq, 9));
                tb.gap(samples as usize);
                let got = tb.rules();
                assert_eq!(got, if want { BTreeSet::from([Rule::CplTimeout]) } else { BTreeSet::new() }, "value {value:04b} at spec_rev {rev}, {samples} samples of 10 us (bound {hi} us)");
                runs += 1;
            }
        }
    }
    assert_eq!(runs, 60);
}

#[test]
fn cpl_timeout_is_not_reported_for_a_completed_request_a_disabled_timer_or_a_reserved_value() {
    for (value, disable, completed) in [(0b0010u8, false, true), (0b0010, true, false), (0b0011, false, false), (0b0100, false, false)] {
        let mut cc = CheckerConfig::uniform(cfg(Width::W128, Alignment::DwordAligned, false));
        cc.client_tags = true;
        let c = cc.rq;
        let mut tb = Tb::with(cc);
        tb.c.set_cto(Some(Cto { value, disable, clk_khz: 100 }));
        tb.send(Interface::Rq, &rq_read4(c, 9));
        tb.gap(200);
        if completed {
            tb.send(Interface::Rc, &rc_pkt(c, 0, 16, 4, 9, true, 0, &words(4, 1)));
        }
        tb.gap(3000); // 30 ms: beyond the 10 ms of range A, the request is done / the timer is disabled / the value is reserved
        tb.clean();
    }
    // without a configuration the observer is off
    let mut cc = CheckerConfig::uniform(cfg(Width::W128, Alignment::DwordAligned, false));
    cc.client_tags = true;
    let mut tb = Tb::with(cc);
    tb.send(Interface::Rq, &rq_read4(cc.rq, 9));
    tb.gap(50_000);
    tb.clean();
}

/// The Avalon-ST / AXI4-Stream request check (`tlprules::check_request_at`): the contiguous Byte Enables rule is Base 2.0 text, so a 3 DW Memory Read with
/// First DW BE 0101b is a byte enable finding from 2.0 on and none at 1.0 (the other byte enable rules are 1.0 text).
#[test]
fn the_request_check_judges_contiguous_byte_enables_from_2_0() {
    use pcie4_axis::tlprules::{Class, check_request_at};
    // Fmt 000 (3 DW header, no data), Type 00000 (MRd), Length 3; Requester ID 0, Tag 1, Last DW BE 1111b, First DW BE 0101b; address 0x1000
    let hdr = [3u32, 1 << 8 | 0xf << 4 | 0b0101, 0x1000];
    for rev in SpecRev::ALL {
        let found: Vec<Class> = check_request_at(&hdr, rev).iter().map(|f| f.class).collect();
        let want = if rev >= SpecRev::V2_0 { vec![Class::Be] } else { vec![] };
        assert_eq!(found, want, "at spec_rev {rev}");
    }
}

#[test]
fn neg_core_tag_reuse() {
    let (mut tb, _) = w128();
    tb.step(|s| {
        s.side.pcie_rq_tag_vld0 = true;
        s.side.pcie_rq_tag0 = 5;
    });
    tb.clean();
    tb.step(|s| {
        s.side.pcie_rq_tag_vld0 = true;
        s.side.pcie_rq_tag0 = 5;
    });
    tb.only(Rule::CoreTagReuse);
}

#[test]
fn neg_rq_np_while_tag_av_zero() {
    let (mut tb, c) = w128();
    tb.side.pcie_rq_tag_av = 0;
    tb.send(Interface::Rq, &rq_read4(c, 1));
    tb.only(Rule::RqNpWhileTagAvZero);
}

#[test]
fn neg_tag_vld1_without_vld0() {
    let (mut tb, _) = w128();
    tb.step(|s| {
        s.side.pcie_rq_tag_vld1 = true;
        s.side.pcie_rq_tag1 = 9;
    });
    tb.only(Rule::TagVld1WithoutVld0);
}

#[test]
fn neg_seq_num_unissued() {
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0x2000, 4, &words(4, 1), 0xf, 0xf, 0, 3));
    tb.step(|s| {
        s.side.pcie_rq_seq_num_vld0 = true;
        s.side.pcie_rq_seq_num0 = 3;
    });
    tb.clean();
    tb.step(|s| {
        s.side.pcie_rq_seq_num_vld0 = true;
        s.side.pcie_rq_seq_num0 = 3; // reported twice
    });
    tb.only(Rule::SeqNumUnissued);
}

#[test]
fn neg_unterminated_packet() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    tb.clean();
    tb.finish();
    tb.only(Rule::UnterminatedPacket);
}

// ------------------------------------------------------------------ PCIe Base Specification 6.0 rules (audit 2026-11)

/// CC completion with TC and Attr[1:0] (the `cc_pkt` builder leaves both 0).
#[allow(clippy::too_many_arguments)]
fn cc_pkt_x(c: AxiConfig, lower: u32, bc: u32, dc: usize, tag: u8, status: u8, payload: &[u32], tc: u8, attr: u8) -> Vec<Beat> {
    let d = CcDesc {
        lower_addr: lower as u8,
        byte_count: bc as u16,
        dword_count: dc as u16,
        status,
        requester_id: 0x0100,
        tag,
        tc,
        attr,
        ..CcDesc::default()
    };
    CcPacker::new(c).unwrap().pack(&CcItem { desc: d.pack(), payload: payload.to_vec(), discontinue: false }).unwrap()
}

/// CQ request with the descriptor DW3 or'ed with `d3` (TC bits 27:25, attr 30:28, message code 15:8, routing 18:16).
#[allow(clippy::too_many_arguments)]
fn cq_pkt_d3(c: AxiConfig, rt: RequestType, addr: u64, count: usize, payload: &[u32], first: u8, last: u8, d3: u32) -> Vec<Beat> {
    let mut desc = req_desc(rt.bits(), addr, count, 0);
    desc[3] |= d3;
    let it = CqItem { desc, payload: payload.to_vec(), first_be: first, last_be: last, ..CqItem::default() };
    CqPacker::new(c).unwrap().pack(&it).unwrap()
}

#[test]
fn neg_be_not_contiguous_2dw_not_qw_aligned() {
    // 2.2.5.1: non-contiguous byte enables are allowed on a 2-DW request only when it is QW aligned
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 2, &words(2, 9), 0b1010, 0b0101));
    tb.clean();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1004, 2, &words(2, 9), 0b1010, 0b0101));
    tb.only(Rule::BeNotContiguous);
    // a 1-DW request may have any first_be
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1004, 1, &[3], 0b1010, 0));
    tb.clean();
}

#[test]
fn neg_io_cfg_length_tc_attr_addr() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0x40, 1, &[], 0xf, 0));
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::Cfg0Read, 0x40, 1, &[], 0xf, 0));
    tb.clean();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0x40, 2, &[], 0xf, 0));
    tb.only(Rule::IoCfgLength);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::IoRead, 0x40, 1, &[], 0xf, 0, 1 << 25));
    tb.only(Rule::IoCfgTcAttr);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Cfg1Read, 0x40, 1, &[], 0xf, 0, 1 << 28));
    tb.only(Rule::IoCfgTcAttr);
    // IDO (Attr[2]) is not restricted by the I/O rules
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::IoRead, 0x40, 1, &[], 0xf, 0, 4 << 28));
    tb.clean();
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0x1_0000_0040, 1, &[], 0xf, 0));
    tb.only(Rule::IoAddr32);
}

#[test]
fn neg_atomic_length_and_alignment() {
    let (mut tb, c) = w128();
    for (rt, addr, n) in [
        (RequestType::FetchAdd, 0x1004u64, 1usize),
        (RequestType::Swap, 0x1008, 2),
        (RequestType::CompareSwap, 0x1008, 2),
        (RequestType::CompareSwap, 0x1010, 4),
        (RequestType::CompareSwap, 0x1020, 8),
    ] {
        tb.send(Interface::Cq, &cq_pkt(c, rt, addr, n, &words(n, 5), 0xf, 0xf));
    }
    tb.clean();
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::FetchAdd, 0x1000, 3, &words(3, 5), 0xf, 0xf));
    tb.only(Rule::AtomicLength);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::CompareSwap, 0x1000, 1, &words(1, 5), 0xf, 0xf));
    tb.only(Rule::AtomicLength);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::Swap, 0x1004, 2, &words(2, 5), 0xf, 0xf));
    tb.only(Rule::AtomicAlign);
    // CAS of two 8-byte operands (Length 4 DW) needs 8-byte alignment, not 16
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::CompareSwap, 0x1004, 4, &words(4, 5), 0xf, 0xf));
    tb.only(Rule::AtomicAlign);
}

#[test]
fn neg_message_rules() {
    let msg = |code: u32, route: u32, tc: u32| (code << 8) | (route << 16) | (tc << 25);
    let (mut tb, c) = w128();
    for d3 in [msg(0x20, 4, 0), msg(0x18, 0, 0), msg(0x19, 3, 0), msg(0x1b, 5, 0), msg(0x30, 0, 0), msg(0x00, 3, 0), msg(0x10, 4, 0), msg(0x7f, 4, 5)] {
        tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 0, &[], 0xf, 0xf, d3));
    }
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 1, &[0x28], 0xf, 0xf, msg(0x50, 4, 0)));
    tb.clean();
    for d3 in [msg(0x20, 4, 1), msg(0x24, 0, 0), msg(0x30, 4, 0)] {
        let (mut tb, c) = w128();
        tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 0, &[], 0xf, 0xf, d3));
        tb.only(Rule::MsgRule);
    }
    // Set_Slot_Power_Limit is exactly one DW; INTx has no payload
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 2, &words(2, 1), 0xf, 0xf, msg(0x50, 4, 0)));
    tb.only(Rule::MsgRule);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 1, &[1], 0xf, 0xf, msg(0x21, 4, 0)));
    tb.only(Rule::MsgRule);
}

#[test]
fn neg_completion_status_and_no_data_fields() {
    for st in [3u8, 5, 6, 7] {
        let (mut tb, c) = w128();
        tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 1, st, &words(5, 1)));
        tb.only(Rule::CplStatusReserved);
    }
    let (mut tb, c) = w128();
    for st in [1u8, 2, 4] {
        tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 1, st, &words(5, 1)));
    }
    tb.clean();
    // a write completion has Byte Count 4 and Lower Address 0
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 8, 0, 1, 0, &[]));
    tb.only(Rule::CplNoDataFields);
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0x10, 4, 0, 1, 0, &[]));
    tb.only(Rule::CplNoDataFields);
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 0, 8, 0, 1, true, 0, &[]));
    tb.only(Rule::CplNoDataFields);
}

#[test]
fn neg_split_rcb() {
    // 128 B read: 96 B then 32 B: the first completion does not end on a 64 B boundary
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 128, 24, 9, 0, &words(24, 1)));
    tb.send(Interface::Cc, &cc_pkt(c, 0x60, 32, 8, 9, 0, &words(8, 2)));
    tb.only(Rule::SplitRcb);
    // 64 B + 64 B is fine at RCB 64, a violation at RCB 128
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 128, 16, 9, 0, &words(16, 1)));
    tb.send(Interface::Cc, &cc_pkt(c, 0x40, 64, 16, 9, 0, &words(16, 2)));
    tb.clean();
    let (mut tb, c) = w128();
    tb.set_rcb(128);
    tb.send(Interface::Cc, &cc_pkt(c, 0, 128, 16, 9, 0, &words(16, 1)));
    tb.send(Interface::Cc, &cc_pkt(c, 0x40, 64, 16, 9, 0, &words(16, 2)));
    tb.only(Rule::SplitRcb);
    // the same on the RC interface (the core delivers what the link partner sent)
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 0, 128, 24, 9, false, 0, &words(24, 1)));
    tb.send(Interface::Rc, &rc_pkt(c, 0x60, 32, 8, 9, true, 0, &words(8, 2)));
    tb.only(Rule::SplitRcb);
}

#[test]
fn completion_is_checked_against_the_cq_request() {
    // read of 4 DW at 0x1004 with first_be 1100, last_be 0011: Table 2-40 gives 12 bytes, Table 2-41 lower address 0x04 | 2
    let rd = |c| cq_pkt(c, RequestType::MemRead, 0x1004, 4, &[], 0b1100, 0b0011);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &rd(c));
    tb.send(Interface::Cc, &cc_pkt(c, 0x06, 12, 4, 0, 0, &words(4, 1)));
    tb.clean();
    // lower address
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &rd(c));
    tb.send(Interface::Cc, &cc_pkt(c, 0x26, 12, 4, 0, 0, &words(4, 1)));
    tb.only(Rule::CplFirstLowerAddr);
    // zero-length read (1 DW, first_be 0): Byte Count 1, Lower Address 0
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x1000, 1, &[], 0, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 1, 1, 0, 0, &words(1, 1)));
    tb.clean();
    // byte count of a 128 B read answered by a first 64 B completion
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x1000, 32, &[], 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 192, 16, 0, 0, &words(16, 1)));
    tb.only(Rule::CplFirstByteCount);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x1000, 32, &[], 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 128, 16, 0, 0, &words(16, 1)));
    tb.send(Interface::Cc, &cc_pkt(c, 0x40, 64, 16, 0, 0, &words(16, 2)));
    tb.clean();
    // TC / Attr[1:0] must be copied
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf, 2 << 25 | 1 << 28));
    tb.send(Interface::Cc, &cc_pkt_x(c, 0, 16, 4, 0, 0, &words(4, 1), 2, 1));
    tb.clean();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf, 2 << 25 | 1 << 28));
    tb.send(Interface::Cc, &cc_pkt_x(c, 0, 16, 4, 0, 0, &words(4, 1), 0, 1));
    tb.only(Rule::CplTcAttr);
    // I/O and Configuration: Byte Count 4, Lower Address 0, one DW for a read and none for a write
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0x40, 1, &[], 0xf, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 1, 0, 0, &words(1, 1)));
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::Cfg0Write, 0x40, 1, &[3], 0xf, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 0, 0, &[]));
    tb.clean();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoWrite, 0x40, 1, &[3], 0xf, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 1, 0, 0, &words(1, 1)));
    tb.only(Rule::CplKind);
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0x40, 1, &[], 0xf, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 8, 1, 0, 0, &words(1, 1)));
    // (the wrong Byte Count also reads as a split chain that stops short of an RCB boundary)
    assert!(tb.rules().contains(&Rule::CplFirstByteCount), "{:?}", tb.rules());
    // AtomicOp completion: Byte Count = operand size; CAS of 2 x 8 B (Length 4 DW) -> 8
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::CompareSwap, 0x1008, 4, &words(4, 1), 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 8, 2, 0, 0, &words(2, 1)));
    tb.clean();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::CompareSwap, 0x1008, 4, &words(4, 1), 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 16, 4, 0, 0, &words(4, 1)));
    tb.only(Rule::CplFirstByteCount);
    // an error completion of a read carries the byte count the read implies
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 16, 0, 0, 1, &words(5, 1)));
    tb.clean();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x1000, 4, &[], 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 0, 1, &words(5, 1)));
    tb.only(Rule::CplFirstByteCount);
}

#[test]
fn rc_completion_is_checked_against_the_rq_request_with_client_tags() {
    let mut cc = CheckerConfig::uniform(cfg(Width::W128, Alignment::DwordAligned, false));
    cc.client_tags = true;
    let c = cc.rq;
    let mut tb = Tb::with(cc);
    tb.send(Interface::Rq, &rq_read4(c, 5));
    tb.send(Interface::Rc, &rc_pkt(c, 0, 16, 4, 5, true, 0, &words(4, 1)));
    tb.clean();
    tb.send(Interface::Rq, &rq_read4(c, 6));
    tb.send(Interface::Rc, &rc_pkt(c, 0x20, 16, 4, 6, true, 0, &words(4, 1)));
    tb.only(Rule::CplFirstLowerAddr);
}

#[test]
fn neg_rx_too_large() {
    let (mut tb, c) = w128();
    tb.side.cfg_max_payload = 0; // 128 B
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 40, &words(40, 1), 0xf, 0xf));
    tb.only(Rule::RxTooLarge);
    let (mut tb, c) = w128();
    tb.side.cfg_max_payload = 0;
    tb.send(Interface::Rc, &rc_pkt(c, 0, 160, 40, 1, true, 0, &words(40, 1)));
    tb.only(Rule::RxTooLarge);
}

// ------------------------------------------------------------------ API

#[test]
fn straddle_where_pg213_has_no_form_is_rejected() {
    let mut c = cfg(Width::W128, Alignment::DwordAligned, false);
    c.straddle = true;
    assert_eq!(Checker::new(c).err(), Some(Error::StraddleUnsupported(Interface::Cq)));
    let mut c = cfg(Width::W512, Alignment::AddressAligned, false);
    c.straddle = true;
    assert!(matches!(Checker::new(c).err(), Some(Error::BadField(_))));
}

#[test]
fn summary_and_violation_fields() {
    let (mut tb, c) = w128();
    assert!(tb.c.summary().starts_with("CHK-TL: PASS"));
    let b = cq_write4(c);
    present(&mut tb, Interface::Cq, &b[0], false);
    tb.gap(1);
    let v = &tb.c.violations()[0];
    assert_eq!((v.rule, v.interface, v.cycle, v.beat), (Rule::TvalidDrop, Interface::Cq, 4, 0));
    let s = tb.c.summary();
    assert!(s.contains("FAIL") && s.contains("TvalidDrop x1") && s.contains("cycle 4"), "{s}");
}

#[test]
fn x_on_data_abandons_the_packet_and_the_next_one_is_clean() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    tb.step(|s| {
        let mut a = AxisSample::with_beat(&b[1], true);
        a.has_x.tdata = true;
        s.cq = a;
    });
    tb.send(Interface::Cq, &cq_write4(c));
    tb.only(Rule::XTdata);
}

#[test]
fn reset_forgets_open_packets_and_credit() {
    let (mut tb, c) = w128();
    let b = cq_write4(c);
    tb.send(Interface::Cq, &b[..1]);
    tb.reset();
    tb.side.pcie_cq_np_req = 0;
    tb.gap(1);
    tb.finish();
    tb.clean();
    tb.send(Interface::Cq, &cq_read4(c));
    tb.only(Rule::NpWithoutCredit);
}

// ------------------------------------------------------------------ limit pairs (mutation report docs/ref/pcie-tl/mutation-report.md)

fn has(tb: &Tb, r: Rule) -> bool {
    tb.rules().contains(&r)
}

#[test]
fn lim_io_address_below_4gb_up_to_the_top_bit() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0x8000_0040, 1, &[], 0xf, 0));
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::IoRead, 0xffff_ffc0, 1, &[], 0xf, 0));
    tb.clean();
}

#[test]
fn lim_first_or_last_be_of_one_is_not_zero() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 2, &words(2, 1), 0x1, 0x1));
    tb.clean();
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemWrite, 0x1000, 2, &words(2, 1), 0x8, 0x8));
    tb.clean();
}

#[test]
fn lim_message_byte_enables_apply_to_data_messages_only() {
    // a message without payload: its byte enables are not judged
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 0, &[], 0, 0, 0x20 << 8));
    assert!(!has(&tb, Rule::AtomicMsgBeNotOnes), "{:?}", tb.rules());
    // one DWORD of message payload with the last BE clear is
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 1, &words(1, 3), 0xf, 0, (0x50 << 8) | (4 << 24)));
    assert!(has(&tb, Rule::AtomicMsgBeNotOnes), "{:?}", tb.rules());
}

#[test]
fn lim_completion_lower_address_bit_zero_is_compared() {
    // a 1-byte read of byte 1 (first_be 0010b): the first completion's Lower Address is 1, not 0
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x2000, 1, &[], 0x2, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 1, 1, 1, 0, 0, &words(1, 1)));
    assert!(!has(&tb, Rule::CplFirstLowerAddr), "{:?}", tb.rules());
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x2000, 1, &[], 0x2, 0));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 1, 1, 0, 0, &words(1, 1)));
    assert!(has(&tb, Rule::CplFirstLowerAddr), "{:?}", tb.rules());
}

#[test]
fn lim_completion_without_data_has_lower_address_zero_in_bit_zero_too() {
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 4, 0, 5, 0, &[]));
    tb.clean();
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 1, 4, 0, 5, 0, &[]));
    assert!(has(&tb, Rule::CplNoDataFields), "{:?}", tb.rules());
}

#[test]
fn lim_descriptor_of_cc_and_rc_is_three_dwords() {
    let c = cfg(Width::W64, Alignment::DwordAligned, false);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = cc_pkt(c, 0, 4, 1, 5, 0, &words(1, 1));
    b[0].tlast = true; // 2 of 3 descriptor DWs
    tb.send(Interface::Cc, &b[..1]);
    tb.only(Rule::DescriptorTruncated);
    let mut tb = Tb::with(CheckerConfig::uniform(c));
    let mut b = rc_pkt(c, 0, 4, 1, 5, true, 0, &words(1, 1));
    b[0].tlast = true;
    tb.send(Interface::Rc, &b[..1]);
    tb.only(Rule::DescriptorTruncated);
}

#[test]
fn lim_completion_dword_count_is_judged_from_the_byte_count_and_lower_address() {
    // lower address 1, 4 bytes: bytes 1..=4 are in two DWORDs, so a count of 2 is right
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 1, 4, 2, 5, 0, &words(2, 1)));
    assert!(!has(&tb, Rule::CplDwordCount), "{:?}", tb.rules());
    // 40 bytes need 10 DWORDs: 11 is too many although 11 * 3 DWORDs < 40 bytes
    let (mut tb, c) = w128();
    tb.send(Interface::Cc, &cc_pkt(c, 0, 40, 11, 5, 0, &words(11, 1)));
    assert!(has(&tb, Rule::CplDwordCount), "{:?}", tb.rules());
}

#[test]
fn lim_dword_count_field_is_eleven_bits_and_at_most_1024() {
    for (count, bad) in [(1024usize, false), (1025, true), (2047, true)] {
        let (mut tb, c) = w128();
        tb.side.cfg_max_read_req = 5;
        tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemRead, 0x1000_0000, count, &[], 0xf, 0xf, 1, 0));
        assert_eq!(has(&tb, Rule::BadDwordCount), bad, "count {count}: {:?}", tb.rules());
    }
}

#[test]
fn lim_rq_4k_crossing_is_judged_on_the_dword_address_of_memory_requests() {
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0xff8, 2, &words(2, 1), 0xf, 0xf, 0, 0));
    tb.clean();
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemWrite, 0xffc, 2, &words(2, 1), 0xf, 0xf, 0, 0));
    tb.only(Rule::Rq4kCrossing);
    // the address type bits of descriptor DW0 are not part of the address
    let (mut tb, c) = w128();
    let mut b = rq_pkt(c, RequestType::MemWrite, 0xff8, 2, &words(2, 1), 0xf, 0xf, 0, 0);
    b[0].tdata[0] |= 1;
    tb.send(Interface::Rq, &b);
    assert!(!has(&tb, Rule::Rq4kCrossing), "{:?}", tb.rules());
    // an I/O request or a zero-length one is not judged
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::IoRead, 0xffc, 2, &[], 0xf, 0, 1, 0));
    assert!(!has(&tb, Rule::Rq4kCrossing), "{:?}", tb.rules());
    let (mut tb, c) = w128();
    tb.send(Interface::Rq, &rq_pkt(c, RequestType::MemRead, 0x1000, 0, &[], 0xf, 0xf, 1, 0));
    assert!(!has(&tb, Rule::Rq4kCrossing), "{:?}", tb.rules());
}

#[test]
fn lim_request_completed_is_judged_from_one_dword_up() {
    // 4 bytes in one DWORD: the request is complete
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 0, 4, 1, 3, false, 0, &words(1, 1)));
    assert!(has(&tb, Rule::RcRequestCompleted), "{:?}", tb.rules());
    // lower address 1, 4 bytes in one DWORD: 3 bytes delivered, not complete
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 1, 4, 1, 3, false, 0, &words(1, 1)));
    assert!(!has(&tb, Rule::RcRequestCompleted), "{:?}", tb.rules());
    // 4096 bytes (Byte Count 0) in one completion of 1024 DWORDs: complete
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 0, 0, 1024, 3, true, 0, &words(1024, 1)));
    assert!(!has(&tb, Rule::RcRequestCompleted), "{:?}", tb.rules());
}

#[test]
fn lim_sideband_limits_are_inclusive() {
    let (mut tb, _) = w128();
    tb.side.pcie_cq_np_req_count = 32;
    tb.gap(1);
    tb.clean();
    let (mut tb, _) = w128();
    tb.side.cfg_max_payload = 3;
    tb.gap(1);
    tb.clean();
    let (mut tb, _) = w128();
    tb.side.cfg_max_payload = 4;
    tb.gap(1);
    tb.only(Rule::CfgEncoding);
}

#[test]
fn lim_byte_count_zero_means_4096() {
    // a 4096-byte read answered by completions that carry Byte Count 0 (= 4096) in the first one
    let (mut tb, c) = w128();
    tb.send(Interface::Cq, &cq_pkt(c, RequestType::MemRead, 0x0, 1024, &[], 0xf, 0xf));
    tb.send(Interface::Cc, &cc_pkt(c, 0, 0, 16, 0, 0, &words(16, 1)));
    tb.clean();
    // and the same read at the RC side: one completion of 1024 DWORDs with Byte Count 0 is the whole request
    let (mut tb, c) = w128();
    tb.send(Interface::Rc, &rc_pkt(c, 0, 0, 16, 4, false, 0, &words(16, 1)));
    assert!(!has(&tb, Rule::RcRequestCompleted) && !has(&tb, Rule::CplDwordCount), "{:?}", tb.rules());
}

/// LTR (10h) and OBFF (12h) are in the message code table of Base 3.0 and not in 1.0 or 2.0: a bad one (TC 1) is MsgRule from 3.0, and
/// nothing below it. (A code that exists in every revision, INTx, is flagged in all of them: `neg_message_rules`.)
#[test]
fn ltr_and_obff_messages_are_judged_from_3_0_only() {
    let msg = |code: u32, route: u32, tc: u32| (code << 8) | (route << 16) | (tc << 25);
    for code in [0x10u32, 0x12] {
        for rev in SpecRev::ALL {
            let (mut tb, c) = w128();
            tb.c.set_spec_rev(rev);
            tb.send(Interface::Cq, &cq_pkt_d3(c, RequestType::Message, 0, 0, &[], 0xf, 0xf, msg(code, 4, 1)));
            let got = tb.rules();
            let want = if rev >= SpecRev::V3_0 { BTreeSet::from([Rule::MsgRule]) } else { BTreeSet::new() };
            assert_eq!(got, want, "message {code:#x} with TC 1 at spec_rev {rev}");
        }
    }
    // the tlprules function the Avalon-ST checkers share
    for rev in SpecRev::ALL {
        assert_eq!(pcie4_axis::tlprules::msg_rule_at(0x10, rev).is_some(), rev >= SpecRev::V3_0, "LTR at {rev}");
        assert_eq!(pcie4_axis::tlprules::msg_rule_at(0x20, rev), Some((4, 0)), "INTx at {rev}");
    }
}

/// The default revision is 6.0 and changes nothing: every rule of the catalogue applies at 6.0.
#[test]
fn the_default_spec_rev_is_6_0_and_every_rule_applies() {
    let (tb, _) = w128();
    assert_eq!(tb.c.spec_rev(), SpecRev::V6_0);
    for r in Rule::ALL {
        assert!(pcie_rev::applies(&format!("CHK-TL:{r:?}"), SpecRev::V6_0), "{r:?}");
    }
}
