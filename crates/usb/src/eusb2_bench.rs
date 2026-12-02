// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The eUSB2 tick benches: `EusbBench` (mode 4, the single-ended port: Port Reset, RAP, Configuration, control messages, L1 / L2,
//! Remote Wake, Resume; tick = a quarter of a FS UI) and `EusbHsBench` (mode 8, the HS side: repeater forwarding, HSx transmitter,
//! isochronous IN; tick = half an HS UI). The bench plays the host side (eDSPr / eDSPn) and the bus; the checker judges the resolved pin
//! levels (`crate::eusb2`). The times are exact rationals: tick n of the SE bench is `n * 62500 / 3` ps, of the HS bench `n * 3125 / 3`.

use crate::bench::{Args, Viol, viol};
use crate::eusb2::*;
use crate::eusb2_hs::{HsIn, HsOut};
use crate::eusb2_sim::*;
use crate::rev::Rev;
use crate::Ps;

pub const SE_TICK_PS: Ps = 20_833;
pub const HS_TICK_PS: Ps = 1_042;

fn tt(n: u64) -> Ps {
    n * 62_500 / 3
}

fn tth(n: u64) -> Ps {
    n * 3_125 / 3
}

#[derive(Clone, Copy, Debug, Default)]
struct Frame {
    /// `Some(None)` releases, `Some(Some(v))` drives
    dp: Option<Option<bool>>,
    dm: Option<Option<bool>>,
    wake: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    DutDmHigh,
    DutDmLow,
    State(u8),
}

enum Op {
    F(Frame, Vec<EuEv>),
    W(Wait, u64),
    /// emit the RemoteWake event (the host detected it) at the time of this op
    Mark(EuEv),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cyc {
    Tx(bool),
    Rel,
}

/// Parameters of one control message (ticks).
#[derive(Clone, Copy)]
struct Cp {
    scm: u64,
    gap: u64,
    per: u64,
    high: u64,
    td: u64,
}

const CP: Cp = Cp { scm: 20, gap: 20, per: 10, high: 5, td: 1 };

#[derive(Clone, Copy)]
enum Item {
    /// `Some(x)`: the drive of that line becomes `x` (None releases)
    Bench { dp: Option<Option<bool>>, dm: Option<Option<bool>> },
    Dut { dp: Option<bool>, dm: Option<bool> },
    Ev,
}

fn stamp(e: &EuEv, t: Ps) -> EuEv {
    match e {
        EuEv::XeSource { role, .. } => EuEv::XeSource { t, role: *role },
        EuEv::Intent { what, .. } => EuEv::Intent { t, what: *what },
        EuEv::RemoteWake { .. } => EuEv::RemoteWake { t },
        EuEv::ResumeStart { response, .. } => EuEv::ResumeStart { t, response: *response },
        EuEv::Se0Drive { on, hs, .. } => EuEv::Se0Drive { t, on: *on, hs: *hs },
        other => other.clone(),
    }
}

pub struct EusbBench {
    chk: EusbChecker,
    hf: u64,
    scen: u8,
    n: u64,
    ops: Vec<Op>,
    pc: usize,
    wait_n: u64,
    bdp: Option<bool>,
    bdm: Option<bool>,
    wake: bool,
    native: bool,
    dut: PortOut,
    ldut: (Option<bool>, Option<bool>),
    buf: Vec<(Ps, u32, Item, Option<EuEv>)>,
    seq: u32,
    bench_drv: (Option<bool>, Option<bool>),
    dut_drv: (Option<bool>, Option<bool>),
    pin: (bool, bool),
    done_at: Option<u64>,
    failed: Option<String>,
    cms: u32,
    raps: u32,
    wakes: u32,
    resumes: u32,
    states: Vec<u8>,
    rng: periph::Rng,
    resp: u64,
}

impl EusbBench {
    pub fn new(a: &dyn Args) -> EusbBench {
        let hf = a.num("HFAULT").unwrap_or(0);
        let seeded = a.num("SEED").is_some();
        let mut rng = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let scen = a.num("EU_SCEN").unwrap_or(if seeded { 1 + rng.next_u64() % 2 } else { 1 }) as u8;
        let native = scen == 2 || a.flag("EU_NATIVE");
        let cfg = if native { EuCfg::native(Rev::LATEST) } else { EuCfg::repeater(Rev::LATEST) };
        let mut b = EusbBench {
            chk: EusbChecker::new(cfg),
            hf,
            scen,
            n: 0,
            ops: Vec::new(),
            pc: 0,
            wait_n: 0,
            bdp: None,
            bdm: None,
            wake: false,
            native,
            dut: PortOut::default(),
            ldut: (None, None),
            buf: Vec::new(),
            seq: 0,
            bench_drv: (None, None),
            dut_drv: (None, None),
            pin: (false, false),
            done_at: None,
            failed: None,
            cms: 0,
            raps: 0,
            wakes: 0,
            resumes: 0,
            states: Vec::new(),
            rng,
            resp: 4_800,
        };
        if seeded {
            b.resp = 200 + b.rng.next_u64() % 40_000;
        }
        if hf == 11 {
            b.resp = 57_600;
        }
        b.build(a);
        b
    }

    // ---- script builders
    fn f(&mut self, fr: Frame) {
        self.ops.push(Op::F(fr, Vec::new()));
    }
    fn fe(&mut self, fr: Frame, ev: Vec<EuEv>) {
        self.ops.push(Op::F(fr, ev));
    }
    fn idle(&mut self, k: u64) {
        for _ in 0..k {
            self.f(Frame::default());
        }
    }
    fn rel_both() -> Frame {
        Frame { dp: Some(None), dm: Some(None), wake: None }
    }
    fn xese1(&mut self, ticks: u64, role: Role) {
        self.fe(Frame { dp: Some(Some(true)), dm: Some(Some(true)), wake: None }, vec![EuEv::XeSource { t: 0, role }]);
        self.idle(ticks - 1);
        self.f(Self::rel_both());
    }
    /// A control message with the cycle drives `cyc` (clock index = position).
    fn cycles(&mut self, cyc: &[Cyc], cp: Cp, line_error: bool, scm_ticks: Option<u64>) {
        let mut ev = Vec::new();
        if line_error {
            ev.push(EuEv::Intent { t: 0, what: Intent::LineError });
        }
        self.fe(Frame { dp: Some(Some(true)), dm: Some(Some(true)), wake: None }, ev);
        let scm = scm_ticks.unwrap_or(cp.scm);
        self.idle(scm - 1);
        self.f(Frame { dp: Some(Some(false)), dm: Some(Some(false)), wake: None });
        self.idle(cp.gap - 1);
        for c in cyc.iter() {
            // the rising edge, the data after td, the falling edge
            let mut r = Frame { dp: Some(Some(true)), ..Frame::default() };
            if cp.td == 0 {
                r.dm = Some(match c {
                    Cyc::Tx(v) => Some(*v),
                    Cyc::Rel => None,
                });
            }
            self.f(r);
            for t in 1..cp.per {
                let mut fr = Frame::default();
                if t == cp.td {
                    fr.dm = Some(match c {
                        Cyc::Tx(v) => Some(*v),
                        Cyc::Rel => None,
                    });
                }
                if t == cp.high {
                    fr.dp = Some(Some(false));
                }
                self.f(fr);
            }
        }
        // the host drives eSE0 for a while before it releases the bus to the pull-downs
        let w = if self.hf == 18 { 5 } else { 2 };
        self.fe(Frame { dp: Some(Some(false)), dm: Some(Some(false)), wake: None }, vec![EuEv::Se0Drive { t: 0, on: true, hs: false }]);
        self.idle(w - 1);
        self.fe(Self::rel_both(), vec![EuEv::Se0Drive { t: 0, on: false, hs: false }]);
        self.cms += 1;
    }
    /// The drives of the 10 cycles of a CM: the bits, released in the acknowledge cycles (7, 8).
    fn cm_cyc(bits: &[bool]) -> Vec<Cyc> {
        let mut v: Vec<Cyc> = bits.iter().take(10).map(|b| Cyc::Tx(*b)).collect();
        v[7] = Cyc::Rel;
        v[8] = Cyc::Rel;
        v
    }
    fn cm(&mut self, cm: u8, parity: Option<bool>, ack: bool, line_error: bool, cp: Cp, scm: Option<u64>) {
        let bits = cm_bits(cm, parity, ack);
        let cyc = Self::cm_cyc(&bits);
        self.cycles(&cyc, cp, line_error, scm);
    }
    fn rap(&mut self, op: u8, addr: u8, data: u8, cp: Cp, turn: usize) {
        let mut cyc = Self::cm_cyc(&cm_bits(15, None, true));
        let rb = rap_bits(op, addr, data, turn);
        if op == 1 {
            for (k, b) in rb.iter().enumerate() {
                if k < 8 {
                    cyc.push(Cyc::Tx(*b));
                } else if k == 8 {
                    cyc.push(Cyc::Tx(false));
                } else {
                    cyc.push(Cyc::Rel);
                }
            }
        } else {
            for b in &rb {
                cyc.push(Cyc::Tx(*b));
            }
        }
        self.cycles(&cyc, cp, false, None);
        self.raps += 1;
    }
    fn config(&mut self, cmpl_wait: u64) {
        self.fe(Frame { dp: Some(Some(true)), dm: Some(None), wake: None }, vec![EuEv::Intent { t: 0, what: Intent::Config }]);
        self.ops.push(Op::W(Wait::DutDmHigh, 4_000));
        self.idle(cmpl_wait);
        self.f(Frame { dp: Some(None), dm: Some(None), wake: None });
        self.ops.push(Op::W(Wait::DutDmLow, 4_000));
    }
    fn strobe(&mut self, w: u64) {
        self.fe(Frame { dp: Some(Some(true)), dm: Some(Some(false)), wake: None }, vec![EuEv::Intent { t: 0, what: Intent::Strobe }]);
        self.idle(w - 1);
        self.f(Self::rel_both());
    }
    /// Resume: SOResume of `so` ticks (0: none, native), K for `k` ticks, then the strobe; `response` marks it as the answer to a Remote Wake.
    fn resume(&mut self, so: u64, k: u64, strobe: u64, response: bool) {
        if so > 0 {
            self.fe(Frame { dp: Some(Some(true)), dm: Some(Some(true)), wake: None }, vec![]);
            self.idle(so - 1);
            self.fe(Frame { dp: Some(Some(false)), dm: Some(Some(true)), wake: None }, vec![EuEv::ResumeStart { t: 0, response }]);
        } else {
            self.fe(Frame { dp: Some(Some(false)), dm: Some(Some(true)), wake: None }, vec![EuEv::ResumeStart { t: 0, response }]);
        }
        self.idle(k);
        self.f(Self::rel_both());
        self.idle(4);
        self.strobe(strobe);
        self.idle(8);
        self.resumes += 1;
    }

    fn build(&mut self, _a: &dyn Args) {
        let hf = self.hf;
        let mut cp = CP;
        if hf == 3 {
            cp = Cp { per: 14, high: 7, ..CP };
        }
        let gap = 40;
        self.idle(100);
        if self.scen == 1 {
            // Port Reset, RAP in Default, a second Port Reset (the V2.0 registers survive), Configuration
            self.xese1(if hf == 5 { 72_000 } else { 144_000 }, if hf == 16 { Role::PeriphRepeater } else { Role::Host });
            self.idle(40);
            self.rap(0, 4, if hf == 17 { 0x11 } else { 0x31 }, cp, 0);
            self.idle(30);
            self.rap(0, 12, 0x5A, cp, 0);
            self.idle(30);
            self.rap(1, 12, 0x5A, cp, 4);
            self.idle(30);
            self.rap(3, 12, 0x0F, cp, 0);
            self.idle(30);
            self.rap(1, 12, 0x5F, cp, 4);
            self.idle(30);
            self.rap(2, 12, 0x03, cp, 0);
            self.idle(30);
            self.rap(1, 12, 0x5C, cp, 4);
            self.idle(30);
            self.rap(1, 0, 0, cp, 4);
            self.idle(30);
            self.rap(0, 0, 0x99, cp, 0);
            self.idle(30);
            self.rap(1, 0, 0, cp, 4);
            self.idle(30);
            self.xese1(144_000, Role::Host);
            if hf == 6 {
                self.idle(10);
            } else {
                self.idle(40);
                self.rap(1, 4, 0, cp, 4);
                self.idle(30);
                self.rap(1, 12, 0, cp, 4);
                self.idle(gap);
            }
            self.config(if hf == 4 { 60 } else { 2 });
            self.idle(40);
            if hf == 12 {
                self.rap(0, 12, 0x01, cp, 0);
                self.idle(30);
            }
            // CM.L1 (the first CM of the run has the host defects of the fault runs), Resume from L1
            let first = Cp { scm: 20, gap: 20, ..cp };
            let scm1 = if hf == 1 { Some(12) } else { None };
            let first = if hf == 2 { Cp { gap: 12, ..first } } else { first };
            self.cm(if hf == 13 { 5 } else { 0 }, if hf == 15 { Some(cm_parity_wrong(0)) } else { None }, hf != 15, false, first, scm1);
            self.idle(40);
            self.ops.push(Op::W(Wait::State(ST_L1), 400));
            self.idle(200);
            self.resume(20, 24_000, if hf == 10 { 96 } else { 48 }, false);
            self.ops.push(Op::W(Wait::State(ST_L0), 400));
            self.idle(100);
            // a corrupted CM.L2 (line error): NACK, retry after 10 us, then ACK
            self.cm(1, Some(true), false, true, cp, None);
            self.idle(if hf == 8 { 240 } else { 500 });
            self.cm(1, None, true, false, cp, None);
            self.idle(40);
            self.ops.push(Op::W(Wait::State(ST_L2), 400));
            self.idle(200);
            // Remote Wake from L2: SOWake of 8X, the host answers with SOResume of 8X (1X: defect)
            self.fe(Frame { wake: Some(true), ..Frame::default() }, vec![]);
            self.ops.push(Op::W(Wait::State(ST_WAKE), 400));
            self.fe(Frame { wake: Some(false), ..Frame::default() }, vec![]);
            self.ops.push(Op::Mark(EuEv::RemoteWake { t: 0 }));
            self.idle(self.resp);
            self.resume(if hf == 7 { 20 } else { 160 }, 24_000, 48, true);
            self.ops.push(Op::W(Wait::State(ST_L0), 400));
            self.idle(100);
            self.cm(7, None, true, false, cp, Some(160));
            self.idle(if hf == 9 { 8 } else { 40 });
            self.cm(2, None, true, false, cp, None);
            self.idle(300);
        } else {
            // native: Port Reset, RAP of the V2.0 registers, Configuration, Remote Wake with auto-resume
            self.xese1(144_000, Role::Host);
            self.idle(40);
            self.rap(1, 2, 0, cp, 4);
            self.idle(30);
            self.rap(0, 4, 0x42, cp, 0);
            self.idle(30);
            self.rap(1, 4, 0, cp, 4);
            self.idle(30);
            self.rap(0, 7, 0x0D, cp, 0);
            self.idle(30);
            self.rap(1, 7, 0, cp, 4);
            self.idle(30);
            self.rap(0, 10, 0x68, cp, 0);
            self.idle(gap);
            self.config(2);
            self.idle(40);
            if hf == 14 {
                self.cm(0, None, true, false, cp, None);
                self.idle(40);
            }
            // the remote wake of the device: K on eD-; the host answers with Resume K (auto-resume within TURSM), then the strobe
            self.fe(Frame { wake: Some(true), ..Frame::default() }, vec![]);
            self.ops.push(Op::W(Wait::State(ST_WAKE), 400));
            self.fe(Frame { wake: Some(false), ..Frame::default() }, vec![]);
            self.ops.push(Op::Mark(EuEv::RemoteWake { t: 0 }));
            self.idle(self.resp);
            self.resume(0, 24_000, 48, true);
            self.ops.push(Op::W(Wait::State(ST_L0), 400));
            self.idle(300);
        }
    }

    fn push(&mut self, t: Ps, item: Item, ev: Option<EuEv>) {
        self.seq += 1;
        self.buf.push((t, self.seq, item, ev));
    }

    fn flush(&mut self, horizon: Ps) {
        self.buf.sort_by_key(|e| (e.0, e.1));
        let items: Vec<_> = self.buf.drain(..).collect();
        let mut keep = Vec::new();
        for e in items {
            if e.0 > horizon {
                keep.push(e);
                continue;
            }
            match e.2 {
                Item::Bench { dp, dm } => {
                    if let Some(v) = dp {
                        self.bench_drv.0 = v;
                    }
                    if let Some(v) = dm {
                        self.bench_drv.1 = v;
                    }
                }
                Item::Dut { dp, dm } => self.dut_drv = (dp, dm),
                Item::Ev => {}
            }
            if let Some(ev) = &e.3 {
                self.chk.ev(&stamp(ev, e.0));
            }
            let dp = self.bench_drv.0.or(self.dut_drv.0).unwrap_or(false);
            let dm = self.bench_drv.1.or(self.dut_drv.1).unwrap_or(false);
            if (dp, dm) != self.pin {
                self.pin = (dp, dm);
                self.chk.ev(&EuEv::Pin { t: e.0, dp, dm });
            }
        }
        self.buf = keep;
    }

    fn word(&self) -> u32 {
        PortIn {
            dp: self.bdp.unwrap_or(false),
            dm: self.bdm.unwrap_or(false),
            native: self.native,
            wake: self.wake,
        }
        .to_word()
    }
}

/// The parity bit that makes CM `cm` wrong (the correct one flipped).
fn cm_parity_wrong(cm: u8) -> bool {
    !cm.count_ones().is_multiple_of(2)
}

impl crate::bench::TickBench for EusbBench {
    fn tick(&mut self, _now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        let t = tt(n);
        let out = PortOut::from_word(b);
        self.dut = out;
        if self.states.last() != Some(&out.state) {
            self.states.push(out.state);
        }
        // the DUT drives observed now were emitted one tick earlier
        let d = (if out.dp_oe { Some(out.dp_d) } else { None }, if out.dm_oe { Some(out.dm_d) } else { None });
        if d != self.ldut {
            self.ldut = d;
            let item = Item::Dut { dp: d.0, dm: d.1 };
            self.push(t.saturating_sub(tt(1)), item, None);
        }
        // run the script
        let mut fr: Option<Frame> = None;
        let mut evs: Vec<EuEv> = Vec::new();
        if self.pc < self.ops.len() {
            match &self.ops[self.pc] {
                Op::F(f, e) => {
                    fr = Some(*f);
                    evs = e.clone();
                    self.pc += 1;
                }
                Op::W(w, tmo) => {
                    let ok = match w {
                        Wait::DutDmHigh => out.dm_oe && out.dm_d,
                        Wait::DutDmLow => !out.dm_oe,
                        Wait::State(s) => out.state == *s,
                    };
                    if ok {
                        self.pc += 1;
                        self.wait_n = 0;
                    } else {
                        self.wait_n += 1;
                        if self.wait_n > *tmo {
                            self.failed = Some(format!("timeout waiting for {w:?} at tick {n}"));
                            self.pc = self.ops.len();
                            self.done_at = Some(n);
                        }
                    }
                }
                Op::Mark(e) => {
                    evs = vec![e.clone()];
                    self.pc += 1;
                    if matches!(e, EuEv::RemoteWake { .. }) {
                        self.wakes += 1;
                    }
                }
            }
        } else if self.done_at.is_none() {
            self.done_at = Some(n + 50);
        }
        let mut item = None;
        if let Some(f) = fr {
            if let Some(v) = f.wake {
                self.wake = v;
            }
            if let Some(v) = f.dp {
                self.bdp = v;
            }
            if let Some(v) = f.dm {
                self.bdm = v;
            }
            if f.dp.is_some() || f.dm.is_some() {
                item = Some((f.dp, f.dm));
            }
        }
        // the annotations of what a pin change starts (Intent, XeSource) precede it, those of what it is (ResumeStart) follow it
        let (after, before): (Vec<EuEv>, Vec<EuEv>) = evs.into_iter().partition(|e| matches!(e, EuEv::ResumeStart { .. } | EuEv::RemoteWake { .. }));
        for e in before {
            self.push(t, Item::Ev, Some(e));
        }
        if let Some((dp, dm)) = item {
            self.push(t, Item::Bench { dp, dm }, None);
        }
        for e in after {
            self.push(t, Item::Ev, Some(e));
        }
        // Se0Drive events: the host drives eSE0 at the end of a message
        self.flush(t.saturating_sub(tt(4)));
        self.word()
    }
    fn done(&self) -> bool {
        self.done_at.is_some_and(|d| self.n > d)
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.flush(Ps::MAX);
        self.chk.finish(tt(self.n));
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        if let Some(f) = &self.failed {
            return Err(f.clone());
        }
        let c = &self.chk;
        Ok(format!("mode=eusb2 scen={} cms={} raps={} xese1s={} configs={} wakes={} resumes={}", self.scen, c.cms, c.raps, c.xese1s, c.configs, self.wakes, c.resumes))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the HS bench
// ---------------------------------------------------------------------------------------------------------------------------------

pub struct EusbHsBench {
    chk: EusbChecker,
    scen: u8,
    hf: u64,
    n: u64,
    plan: Vec<(u8, u64)>,
    pc: usize,
    cnt: u64,
    cur: Vec<(u8, u64, bool)>,
    in_pkt: bool,
    hsx: Vec<u8>,
    last_valid_end: Option<u64>,
    iso_pids: Vec<u8>,
    iso_sizes: Vec<u16>,
    iso_bcd: u8,
    count: u8,
    count2: u8,
    len: u8,
    start_at: u64,
    done_at: Option<u64>,
    pkts: u32,
    txns: u32,
    pkt_t: Ps,
    ev_done: bool,
}

impl EusbHsBench {
    pub fn new(a: &dyn Args) -> EusbHsBench {
        let hf = a.num("HFAULT").unwrap_or(0);
        let mut rng = periph::Rng::new(a.num("SEED").unwrap_or(1));
        let seeded = a.num("SEED").is_some();
        let scen = a.num("EU_SCEN").unwrap_or(if seeded { 1 + rng.next_u64() % 4 } else { 1 }) as u8;
        let mut count = 3u8;
        let mut len = 20u8;
        if seeded {
            len = (8 + rng.next_u64() % 40) as u8;
            count = 1 + (rng.next_u64() % 3) as u8;
        }
        let mut plan: Vec<(u8, u64)> = Vec::new();
        if scen == 1 {
            // three packets: SYNC (KJ x 15, KK), 20 data bits, EOP of 8 UI, idle
            for p in 0..3 {
                let mut bits: Vec<u8> = Vec::new();
                for _ in 0..15 {
                    bits.push(2);
                    bits.push(1);
                }
                bits.push(2);
                bits.push(2);
                for q in 0..20 {
                    bits.push(if (q * 7 + p * 3 + 1) % 3 == 0 { 1 } else { 2 });
                }
                for s in bits {
                    plan.push((s, 2));
                }
                plan.push((3, 16));
                plan.push((0, 60));
            }
        }
        let cfg = EuCfg::repeater(Rev::LATEST);
        let mut b = EusbHsBench {
            chk: EusbChecker::new(cfg),
            scen,
            hf,
            n: 0,
            plan,
            pc: 0,
            cnt: 0,
            cur: Vec::new(),
            in_pkt: false,
            hsx: Vec::new(),
            last_valid_end: None,
            iso_pids: Vec::new(),
            iso_sizes: Vec::new(),
            iso_bcd: 0,
            count,
            count2: 4,
            len,
            start_at: 40,
            done_at: None,
            pkts: 0,
            txns: 0,
            pkt_t: 0,
            ev_done: false,
        };
        if scen == 3 {
            b.count = if seeded { 1 + (rng.next_u64() % 6) as u8 } else { 6 };
            if seeded {
                b.count2 = 1 + (rng.next_u64() % 6) as u8;
            }
        }
        b
    }

    fn runs_to_packet(&mut self) {
        // the forwarded packet: runs of (sym, ticks, dribble)
        let runs = std::mem::take(&mut self.cur);
        if runs.is_empty() {
            return;
        }
        self.pkts += 1;
        let first = runs[0];
        let sym = |s: u8| match s {
            1 => Sym::J,
            2 => Sym::K,
            3 => Sym::Se0,
            _ => Sym::Idle,
        };
        let mut sync_ui = 0u32;
        let mut k = 1;
        while k < runs.len() {
            let (s, t, _) = runs[k];
            if t == 2 {
                sync_ui += 1;
                k += 1;
            } else if t >= 4 && s == 2 {
                sync_ui += 2;
                break;
            } else {
                break;
            }
        }
        let dribble: Vec<(Sym, Ps)> = runs.iter().filter(|r| r.2).map(|r| (sym(r.0), tth(r.1))).collect();
        self.chk.ev(&EuEv::HsPacket { t: self.pkt_t, first: sym(first.0), first_dur: tth(first.1), sync_ui, dribble });
    }
}

impl crate::bench::TickBench for EusbHsBench {
    fn tick(&mut self, _now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        let out = HsOut::from_word(b);
        let mut inp = HsIn::default();
        match self.scen {
            1 => {
                inp.mode = 0;
                if n >= 20 && self.pc < self.plan.len() {
                    let (s, l) = self.plan[self.pc];
                    inp.sym = s;
                    self.cnt += 1;
                    if self.cnt >= l {
                        self.cnt = 0;
                        self.pc += 1;
                    }
                }
                // collect the forwarded packet
                if out.valid {
                    if !self.in_pkt {
                        self.in_pkt = true;
                        self.pkt_t = tth(n);
                    }
                    match self.cur.last_mut() {
                        Some(r) if r.0 == out.sym && r.2 == out.dribble => r.1 += 1,
                        _ => self.cur.push((out.sym, 1, out.dribble)),
                    }
                } else if self.in_pkt {
                    self.in_pkt = false;
                    // the trailing EOP SE0 run is not part of the dribble
                    self.runs_to_packet();
                }
                if self.pc >= self.plan.len() && self.done_at.is_none() {
                    self.done_at = Some(n + 40);
                }
            }
            2 => {
                inp.mode = 1;
                if n == self.start_at {
                    inp.start = true;
                }
                inp.count = self.count;
                inp.len = self.len;
                inp.pid = 0xE1;
                if out.valid {
                    if out.ui {
                        if self.hsx.is_empty() {
                            self.pkt_t = tth(n);
                            if let Some(e) = self.last_valid_end.take() {
                                // the gap in half-UI ticks / 2 = bit times
                                let bits = ((n - e) / 2) as u32;
                                self.chk.ev(&EuEv::Ipd { t: tth(n), same_dir: true, bits });
                            }
                        }
                        self.hsx.push(out.sym);
                    }
                } else if !self.hsx.is_empty() {
                    let syms: Vec<Sym> = self.hsx.drain(..).map(|s| if s == 1 { Sym::J } else { Sym::K }).collect();
                    let plain: Vec<u8> = (0..u32::from(self.len)).map(|i| ((i * 7 + 3) & 0xFF) as u8).collect();
                    self.pkts += 1;
                    self.chk.ev(&EuEv::HsxPacket { t: self.pkt_t, syms, plain });
                    self.last_valid_end = Some(n);
                }
                if self.pkts >= u32::from(self.count) && self.done_at.is_none() {
                    self.done_at = Some(n + 100);
                }
                if n > self.start_at + 40_000 && self.done_at.is_none() {
                    self.done_at = Some(n);
                }
            }
            3 => {
                inp.mode = 2;
                if n == self.start_at || n == self.start_at + 100 {
                    inp.start = true;
                }
                inp.count = if n < self.start_at + 100 { self.count } else { self.count2 };
                if out.txn {
                    self.iso_pids.push(out.pid);
                    self.iso_sizes.push(out.size);
                    self.iso_bcd = out.bcd;
                } else if !self.iso_pids.is_empty() {
                    let bcd = if self.iso_bcd == 2 { 0x0220 } else { 0x0200 };
                    self.chk.ev(&EuEv::IsoIn { t: tth(n), bcd, pids: std::mem::take(&mut self.iso_pids), sizes: std::mem::take(&mut self.iso_sizes) });
                    self.txns += 1;
                    if self.txns >= 2 {
                        self.done_at = Some(n + 20);
                    }
                }
                if n > self.start_at + 200 && self.done_at.is_none() {
                    self.done_at = Some(n);
                }
            }
            _ => {
                // HS disconnect, HS entry and the HSx response / delay events at the pin level of the digital model (bench-timed)
                if !self.ev_done {
                    self.ev_done = true;
                    let sof_end = 1_000_000;
                    let dly = if self.hf == 1 { hs_up(32) - 1 } else { hs_up(32) };
                    self.chk.ev(&EuEv::HsDisconnect { sof_end, start: sof_end + dly, end: sof_end + dly + hs_up(50) });
                    let strobe = if self.hf == 2 { T_HOST_DISC + 1 } else { 300 * US };
                    self.chk.ev(&EuEv::HsEntry { cm_fs_end: MS, strobe: Some(MS + strobe), cm_lx: Some(MS + strobe + 20 * US) });
                    let ex = if self.hf == 3 { T_PR_RESET_MAX + 1 } else { 80 * US };
                    self.chk.ev(&EuEv::PrTimer { cm_fs_end: 10 * MS, expire: 10 * MS + ex });
                    self.chk.ev(&EuEv::HsxResponse { t: 0, bits: if self.hf == 5 { 1921 } else { 1920 } });
                    self.done_at = Some(n + 20);
                }
            }
        }
        inp.to_word()
    }
    fn done(&self) -> bool {
        self.done_at.is_some_and(|d| self.n > d)
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.chk.finish(tth(self.n));
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        let c = &self.chk;
        Ok(format!("mode=eusb2hs scen={} packets={} txns={} hs_packets={}", self.scen, self.pkts, self.txns, c.hs_packets))
    }
}
