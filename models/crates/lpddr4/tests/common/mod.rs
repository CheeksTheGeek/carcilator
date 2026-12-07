// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal LPDDR4 controller at the pins, in Rust: drives `PinsIn` waveforms (CK at tCK, CS/CA centred on CK rising edges, write DQS/DQ
//! at WL with a 2 tCK preamble) and records the beats the device drives. Used by every test of this crate.

// Shared by four separate test binaries (`mod common;`), each of which uses a subset of it.
#![allow(dead_code)]

use lpddr4::{Bits, ChanOut, Config, Device, Options, PinsIn, Rule, Violation};
use std::collections::BTreeMap;

pub type Seq = Vec<(bool, u8)>;

// ---- picosecond-exact mode (tests/exact.rs). The rule cases of tests/chk run unchanged, but on a clock period `tck` and with the limit under
// test, L(tck), supplied: `g(n, bad)` (n = ceil(L / tck) clocks) then places the second event exactly L ps (legal) or L - 1 ps (bad) after the first
// one by shortening the first n - 1 clock periods that follow by a few picoseconds in total (`PEND`, one entry per period; the last period is never
// shortened, so the clock the device measures at the second event is `tck`). Without a usable L (a limit that is a whole number of clocks) the bad
// variant shortens the first period by 1 ps.
type LimFn = std::rc::Rc<dyn Fn(i64) -> i64>;
thread_local! {
    static EXACT: std::cell::RefCell<Option<(i64, LimFn)>> = const { std::cell::RefCell::new(None) };
    static PEND: std::cell::RefCell<std::collections::VecDeque<i64>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// A pending skew (ps, the CKE edge comes this much earlier than its nominal quarter period before the clock edge) and the CKE level whose
    /// change it applies to.
    static SKEW: std::cell::Cell<Option<(i64, bool)>> = const { std::cell::Cell::new(None) };
}

/// The clock period the exact mode runs at, if it is on.
pub fn exact_tck() -> Option<i64> {
    EXACT.with(|e| e.borrow().as_ref().map(|x| x.0))
}

/// Run `f` with the exact mode on at clock period `tck` (ps); `lim(tck)` is the limit (ps) the scenario places the events at (a whole number of
/// clocks for a limit given in clocks).
pub fn with_exact<R>(tck: i64, lim: impl Fn(i64) -> i64 + 'static, f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            EXACT.with(|e| *e.borrow_mut() = None);
            PEND.with(|e| e.borrow_mut().clear());
            SKEW.with(|e| e.set(None));
        }
    }
    let _r = Reset;
    EXACT.with(|e| *e.borrow_mut() = Some((tck, std::rc::Rc::new(lim))));
    PEND.with(|e| e.borrow_mut().clear());
    f()
}

/// `n` clocks, or one clock fewer for the bad variant; in the exact mode always `n` clocks with the squeeze described above (the limit is the
/// one `with_exact` was given). The reference event is a command stamp (a clock edge already sent): the first period after it is squeezed first.
pub fn g(n: u64, bad: bool) -> u64 {
    gx(n, n, 0, bad)
}

/// As `g` when the reference event is a pin change at the start of the next cycle to be sent (a CKE or CS edge a quarter period before its clock
/// edge): the period that ends at that cycle's own edge is not between the two events and stays unsqueezed.
pub fn g0(n: u64, bad: bool) -> u64 {
    gx(n, n, 1, bad)
}

/// General form: returns `n` (`n - 1` for the bad variant outside the exact mode). In the exact mode the two events are `intervals` clock periods
/// apart (their distance is `lim(tck)` ps, offsets of pins from the clock edges included in `lim`); `skip` periods that do not lie between them
/// are left alone first.
pub fn gx(n: u64, intervals: u64, skip: usize, bad: bool) -> u64 {
    let Some((tck, lim)) = EXACT.with(|e| e.borrow().clone()) else { return n - bad as u64 };
    let l = lim(tck);
    let mut v = std::collections::VecDeque::new();
    v.extend(std::iter::repeat_n(0, skip));
    if intervals >= 2 && l > 0 && intervals as i64 == (l + tck - 1) / tck {
        let s = intervals as i64 * tck - l + bad as i64;
        let m = intervals as i64 - 1;
        for i in 0..m {
            v.push_back(s / m + (i < s % m) as i64);
        }
    } else if bad {
        v.push_back(1);
    }
    PEND.with(|e| *e.borrow_mut() = v);
    n
}

/// As `g` when the second event is a CKE edge to level `to`: it is the CKE edge that moves (earlier than its nominal place a quarter period before
/// the clock edge) instead of the clock periods being squeezed, so that a short limit (a few clocks) can be hit to the picosecond without a
/// clock period below its minimum. The limit given to `with_exact` is the distance to the nominal clock edge.
pub fn gk(n: u64, to: bool, bad: bool) -> u64 {
    let Some((tck, lim)) = EXACT.with(|e| e.borrow().clone()) else { return n - bad as u64 };
    let l = lim(tck);
    let s = if l > 0 && n as i64 == (l + tck - 1) / tck { n as i64 * tck - l + bad as i64 } else { bad as i64 };
    SKEW.with(|e| e.set(Some((s, to))));
    n
}

/// As `g` for an explicit limit `l` ps (exact mode only; `n` = ceil(l / tck) clocks).
pub fn gl(n: u64, l: i64, bad: bool) -> u64 {
    let Some(tck) = exact_tck() else { return n - bad as u64 };
    let mut v = std::collections::VecDeque::new();
    if n >= 2 && l > 0 && n as i64 == (l + tck - 1) / tck {
        let s = n as i64 * tck - l + bad as i64;
        let m = n as i64 - 1;
        for i in 0..m {
            v.push_back(s / m + (i < s % m) as i64);
        }
    } else if bad {
        v.push_back(1);
    }
    PEND.with(|e| *e.borrow_mut() = v);
    n
}

/// `total` ps split over `m` clock periods (the first `total % m` get one more).
pub fn spread(total: i64, m: u64) -> Vec<i64> {
    let m = m as i64;
    (0..m).map(|i| total / m + (i < total % m) as i64).collect()
}

/// Move the next CKE edge to level `to` earlier by `ps` than its nominal place a quarter period before the clock edge.
pub fn skew_next(ps: i64, to: bool) {
    SKEW.with(|e| e.set(Some((ps, to))));
}

/// Shorten the next clock periods by the given picoseconds (negative = lengthen) (exact mode helper for cases that place the offset themselves).
pub fn squeeze_next(ps: &[i64]) {
    PEND.with(|e| *e.borrow_mut() = ps.iter().copied().collect());
}

fn ca(b: [u32; 6]) -> u8 {
    (0..6).map(|i| (b[i] as u8 & 1) << i).sum()
}

fn bit(v: u32, i: u32) -> u32 {
    (v >> i) & 1
}

// ---- command encoders (Table 175, written from docs/ref/lpddr4/commands.toml)
pub fn act(bank: u32, row: u32) -> Seq {
    let b = |i| bit(bank, i);
    let r = |i| bit(row, i);
    vec![
        (true, ca([1, 0, r(12), r(13), r(14), r(15)])),
        (false, ca([b(0), b(1), b(2), r(16), r(10), r(11)])),
        (true, ca([1, 1, r(6), r(7), r(8), r(9)])),
        (false, ca([r(0), r(1), r(2), r(3), r(4), r(5)])),
    ]
}
pub fn pre(bank: u32) -> Seq {
    vec![(true, ca([0, 0, 0, 0, 1, 0])), (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 0, 0, 0]))]
}
pub fn prea() -> Seq {
    vec![(true, ca([0, 0, 0, 0, 1, 1])), (false, 0)]
}
pub fn refpb(bank: u32) -> Seq {
    vec![(true, ca([0, 0, 0, 1, 0, 0])), (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 0, 0, 0]))]
}
/// REFab / REFpb with the RFM bit (CA3 of the second cycle, Table 175): an RFMab / RFMpb on a device that requires RFM.
pub fn refab_rfm() -> Seq {
    vec![(true, ca([0, 0, 0, 1, 0, 1])), (false, 1 << 3)]
}
pub fn refpb_rfm(bank: u32) -> Seq {
    vec![(true, ca([0, 0, 0, 1, 0, 0])), (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 1, 0, 0]))]
}
pub fn refab() -> Seq {
    vec![(true, ca([0, 0, 0, 1, 0, 1])), (false, 0)]
}
pub fn sre() -> Seq {
    vec![(true, ca([0, 0, 0, 1, 1, 0])), (false, 0)]
}
pub fn srx() -> Seq {
    vec![(true, ca([0, 0, 1, 0, 1, 0])), (false, 0)]
}
fn cas2(col: u32) -> Seq {
    vec![(true, ca([0, 1, 0, 0, 1, bit(col, 8)])), (false, ((col >> 2) & 0x3F) as u8)]
}
fn col1(c1: [u32; 6], bank: u32, col: u32, ap: bool) -> Seq {
    let mut s = vec![
        (true, ca(c1)),
        (false, ca([bit(bank, 0), bit(bank, 1), bit(bank, 2), 0, bit(col, 9), ap as u32])),
    ];
    s.extend(cas2(col));
    s
}
pub fn wr(bank: u32, col: u32, bl32: bool, ap: bool) -> Seq {
    col1([0, 0, 1, 0, 0, bl32 as u32], bank, col, ap)
}
pub fn mwr(bank: u32, col: u32, ap: bool) -> Seq {
    col1([0, 0, 1, 1, 0, 0], bank, col, ap)
}
pub fn rd(bank: u32, col: u32, bl32: bool, ap: bool) -> Seq {
    col1([0, 1, 0, 0, 0, bl32 as u32], bank, col, ap)
}
pub fn mrw(ma: u32, op: u32) -> Seq {
    vec![
        (true, ca([0, 1, 1, 0, 0, bit(op, 7)])),
        (false, ma as u8 & 0x3F),
        (true, ca([0, 1, 1, 0, 1, bit(op, 6)])),
        (false, (op & 0x3F) as u8),
    ]
}
pub fn mrr(ma: u32) -> Seq {
    let mut s = vec![(true, ca([0, 1, 1, 1, 0, 0])), (false, ma as u8 & 0x3F)];
    s.extend(cas2(0));
    s
}
/// MPC with operand OP[6:0]; the read/write training commands carry a CAS-2.
pub fn mpc(op: u32) -> Seq {
    let mut s = vec![(true, ca([0, 0, 0, 0, 0, bit(op, 6)])), (false, (op & 0x3F) as u8)];
    if matches!(op, 0b1000001 | 0b1000011 | 0b1000111) {
        s.extend(cas2(0));
    }
    s
}
pub const MPC_NOP: u32 = 0;
pub const MPC_RD_FIFO: u32 = 0b1000001;
pub const MPC_RD_CAL: u32 = 0b1000011;
pub const MPC_WR_FIFO: u32 = 0b1000111;
pub const MPC_DQS_START: u32 = 0b1001011;
pub const MPC_DQS_STOP: u32 = 0b1001101;
pub const MPC_ZQ_START: u32 = 0b1001111;
pub const MPC_ZQ_LATCH: u32 = 0b1010001;

#[derive(Clone, Copy, Debug)]
pub enum Pin {
    Reset,
    Ck,
    Cke,
    Cs,
    Ca,
    OdtCa,
    Dq,
    DqsT,
    DqsC,
    Dmi,
}

#[derive(Clone, Copy, Debug)]
struct Ev {
    ch: usize,
    pin: Pin,
    v: Bits,
    /// drive enable mask for the bidirectional pins (controller drives these bits)
    en: u32,
}

/// What the controller drives on the shared pins.
#[derive(Clone, Copy, Default)]
struct Ctl {
    dq: Bits,
    dq_en: u32,
    dqs_t: Bits,
    dqs_c: Bits,
    dqs_en: u32,
    dmi: Bits,
    dmi_en: u32,
}

/// Knobs of the initialization sequence (defaults = a legal §3.3.1 sequence).
#[derive(Clone, Debug)]
pub struct InitKnobs {
    /// Time RESET_n rises (default tINIT1 + 20 ns).
    pub reset_hi_ps: Option<u64>,
    /// CKE high during reset between these times.
    pub cke_high_pulse: Option<(u64, u64)>,
    /// First CKE high edge this long after RESET_n rises (default tINIT3 + 10 tCK).
    pub cke_after_reset_ps: Option<u64>,
    /// Clock cycles before CKE goes high.
    pub clk_cycles: u64,
    /// DES cycles after CKE high.
    pub t5_cycles: Option<u64>,
}

impl Default for InitKnobs {
    fn default() -> Self {
        InitKnobs { reset_hi_ps: None, cke_high_pulse: None, cke_after_reset_ps: None, clk_cycles: 8, t5_cycles: None }
    }
}

/// Knobs of the write waveform (all times in ps).
#[derive(Clone, Debug)]
pub struct WOpts {
    /// Preamble length (DQS driven low this long before the first edge); default 2 tCK.
    pub pre: Option<i64>,
    pub xbeat: Option<usize>,
    /// Every edge from beat `i` on moves by `d`.
    pub shift_from: Option<(usize, i64)>,
    pub shift_one: Option<(usize, i64)>,
    /// The DQ change of beat `i` moves by `d`.
    pub dq_delay: Option<(usize, i64)>,
    /// Release DQ/DMI/DQS after the burst (false when another burst follows directly).
    pub release: bool,
    pub n_beats: Option<usize>,
    /// DQS_c does not follow the DQS_t edge of beat `i` (it keeps its level).
    pub dqsc_skip: Option<usize>,
}

impl Default for WOpts {
    fn default() -> Self {
        WOpts { pre: None, xbeat: None, shift_from: None, shift_one: None, dq_delay: None, release: true, n_beats: None, dqsc_skip: None }
    }
}

pub struct Bench {
    pub dev: Device,
    pub tck: u64,
    /// Time of the next rising edge.
    pub t: u64,
    /// Index of the next cycle to send.
    pub cyc: u64,
    /// Time of cycle 0's rising edge, set by `power_up`.
    pub t0: u64,
    ev: BTreeMap<u64, Vec<Ev>>,
    pins: PinsIn,
    ctl: [Ctl; 2],
    out: [ChanOut; 2],
    pub cke_next: [bool; 2],
    cke_put: [bool; 2],
    /// Beats the device drove: (edge time, channel, DQ, DMI).
    pub beats: Vec<(u64, usize, Bits, Bits)>,
    /// Per channel (strobe oe, DQS_t) at every edge.
    pub clk_run: bool,
    pub rate: u32,
    pub log_cmds: Vec<(u64, usize, &'static str)>,
    edge_now: bool,
    cke_hi_t: Option<u64>,
    /// CK_t high time of the next cycles (default half the period).
    pub hi_ps: Option<u64>,
    /// Rising edge time of every cycle sent since `power_up` (index = cycle).
    edge_log: Vec<u64>,
    /// Times at which the outputs of both channels are recorded (`probe`) and the recording (time, outputs).
    probe_times: std::collections::BTreeSet<u64>,
    pub probe_log: Vec<(u64, [ChanOut; 2])>,
}

pub fn opts() -> Options {
    Options { t_init1_ps: 50_000, t_init3_ps: 100_000, ..Options::default() }
}

impl Bench {
    pub fn new(rate: u32, density: u32, channels: usize) -> Bench {
        let tck = exact_tck().unwrap_or(lpddr4::spec::tck_min_ps(rate));
        let mut cfg = Config::new(rate, density, channels, tck).unwrap();
        cfg.opts = opts();
        Bench::from_cfg(cfg)
    }

    pub fn from_cfg(mut cfg: Config) -> Bench {
        if let Some(t) = exact_tck() {
            cfg.tck_ps = t;
        }
        let tck = cfg.tck_ps as u64;
        let mut b = Bench {
            dev: Device::new(cfg.clone()),
            tck,
            t: 0,
            cyc: 0,
            t0: 0,
            ev: BTreeMap::new(),
            pins: PinsIn::default(),
            ctl: [Ctl::default(); 2],
            out: [ChanOut::default(); 2],
            cke_next: [false; 2],
            cke_put: [false; 2],
            beats: Vec::new(),
            clk_run: true,
            rate: cfg.rate,
            log_cmds: Vec::new(),
            edge_now: false,
            cke_hi_t: None,
            hi_ps: None,
            edge_log: Vec::new(),
            probe_times: std::collections::BTreeSet::new(),
            probe_log: Vec::new(),
        };
        b.pins.reset_n = Bits::known(0);
        for c in 0..2 {
            b.pins.ch[c].ck_t = Bits::known(0);
            b.pins.ch[c].ck_c = Bits::known(1);
            b.pins.ch[c].cke = Bits::known(0);
            b.pins.ch[c].cs = Bits::known(0);
            b.pins.ch[c].ca = Bits::known(0);
        }
        b.step_to(0);
        b
    }

    pub fn nck(&self, ps: i64) -> u64 {
        (ps.max(0) as u64).div_ceil(self.tck)
    }

    /// The limit `name` (min) in ps at this clock.
    pub fn lim(&self, name: &str) -> i64 {
        self.dev.timings().min_ps(name, self.tck as i64)
    }
    pub fn lim_max(&self, name: &str) -> i64 {
        self.dev.timings().max_ps(name, self.tck as i64)
    }
    /// The limit in clocks (rounded up).
    pub fn lim_ck(&self, name: &str) -> u64 {
        self.nck(self.lim(name))
    }

    pub fn put(&mut self, t: u64, ch: usize, pin: Pin, v: Bits, en: u32) {
        self.ev.entry(t).or_default().push(Ev { ch, pin, v, en });
    }

    /// Apply the events up to and including `t`, evaluating the device at each distinct time.
    pub fn step_to(&mut self, t: u64) {
        loop {
            let next = self.ev.keys().next().copied();
            match next {
                Some(x) if x <= t => {
                    let evs = self.ev.remove(&x).unwrap();
                    for e in evs {
                        self.apply(e);
                    }
                    self.eval_at(x);
                }
                _ => break,
            }
        }
        if self.ev.is_empty() || self.ev.keys().next().copied().unwrap() > t {
            // nothing to apply: evaluate once at t so samples and outputs advance
            self.eval_at(t);
        }
    }

    fn apply(&mut self, e: Ev) {
        if matches!(e.pin, Pin::Ck) {
            self.edge_now = true;
        }
        let c = &mut self.pins.ch[e.ch];
        match e.pin {
            Pin::Reset => self.pins.reset_n = e.v,
            Pin::Ck => {
                c.ck_t = e.v;
                c.ck_c = Bits::new(!e.v.val & 1, e.v.unk);
            }
            Pin::Cke => c.cke = e.v,
            Pin::Cs => c.cs = e.v,
            Pin::Ca => c.ca = e.v,
            Pin::OdtCa => c.odt_ca = e.v,
            Pin::Dq => {
                let k = &mut self.ctl[e.ch];
                k.dq = e.v;
                k.dq_en = e.en;
            }
            Pin::DqsT => {
                let k = &mut self.ctl[e.ch];
                k.dqs_t = e.v;
                k.dqs_en = e.en;
            }
            Pin::DqsC => {
                let k = &mut self.ctl[e.ch];
                k.dqs_c = e.v;
            }
            Pin::Dmi => {
                let k = &mut self.ctl[e.ch];
                k.dmi = e.v;
                k.dmi_en = e.en;
            }
        }
    }

    fn merge(&mut self) {
        for c in 0..2 {
            let (k, o) = (self.ctl[c], self.out[c]);
            let dq = |ctl: Bits, en: u32, dev: Bits, oe: u32, width: u32| -> Bits {
                let mut v = 0;
                let mut u = 0;
                for i in 0..width {
                    let m = 1 << i;
                    if oe & m != 0 {
                        v |= dev.val & m;
                        u |= dev.unk & m;
                    } else if en & m != 0 {
                        v |= ctl.val & m;
                        u |= ctl.unk & m;
                    } else {
                        u |= m;
                    }
                }
                Bits::new(v, u)
            };
            let p = &mut self.pins.ch[c];
            p.dq = dq(k.dq, k.dq_en, o.dq, o.dq_oe, 16);
            p.dqs_t = dq(k.dqs_t, k.dqs_en, o.dqs_t, o.dqs_oe, 2);
            p.dqs_c = dq(k.dqs_c, k.dqs_en, o.dqs_c, o.dqs_oe, 2);
            p.dmi = dq(k.dmi, k.dmi_en, o.dmi, o.dmi_oe, 2);
        }
    }

    fn eval_at(&mut self, t: u64) {
        for _ in 0..4 {
            self.merge();
            let before = self.pins;
            let out = self.dev.eval(t, &before);
            for c in 0..2 {
                self.out[c] = out.ch[c];
            }
            self.merge();
            if self.pins == before {
                break;
            }
        }
        if self.probe_times.contains(&t) {
            self.probe_log.push((t, self.out));
        }
        // record the beats at clock edges
        let edge = std::mem::take(&mut self.edge_now);
        for c in 0..self.dev.config().channels {
            let o = self.out[c];
            if edge && o.dq_oe != 0 && o.dqs_oe != 0 && self.beats.last().map(|b| (b.0, b.1)) != Some((t, c)) {
                self.beats.push((t, c, o.dq, o.dmi));
            }
        }
    }

    /// Evaluate the device at exactly `t` (ps, after the last cycle sent) and record its outputs (`probe_log`) there. The evaluation happens when the
    /// next cycle is sent; `t` must lie within the cycles that are sent after this call.
    pub fn probe(&mut self, t: u64) {
        self.probe_times.insert(t);
        self.put(t, 0, Pin::OdtCa, Bits::known(0), 0);
    }

    /// The outputs of channel `ch` recorded at probe time `t`.
    pub fn probed(&self, t: u64, ch: usize) -> ChanOut {
        self.probe_log.iter().find(|p| p.0 == t).unwrap_or_else(|| panic!("no probe at {t}")).1[ch]
    }

    pub fn out(&self, c: usize) -> ChanOut {
        self.out[c]
    }

    /// Send one clock cycle: CS/CA of both channels (None = DES), centred on the rising edge.
    pub fn cycle(&mut self, s: [Option<(bool, u8)>; 2]) {
        self.begin_cycle();
        let (t, tck) = (self.t, self.tck);
        let setup = t - tck / 4;
        for (c, sc) in s.iter().enumerate() {
            let (cs, ca) = sc.unwrap_or((false, 0));
            self.put(setup, c, Pin::Cs, Bits::known(cs as u32), 0);
            self.put(setup, c, Pin::Ca, Bits::known(ca as u32), 0);
            let ck = self.cke_next[c];
            if c == 0 && ck && self.cke_hi_t.is_none() {
                self.cke_hi_t = Some(setup);
            }
            let mut at = setup;
            if ck != self.cke_put[c] {
                if let Some((sk, to)) = SKEW.with(|e| e.get())
                    && to == ck {
                        at = (setup as i64 - sk) as u64;
                        SKEW.with(|e| e.set(None));
                    }
                self.cke_put[c] = ck;
            }
            self.put(at, c, Pin::Cke, Bits::known(ck as u32), 0);
            if self.clk_run {
                self.put(t, c, Pin::Ck, Bits::known(1), 0);
                self.put(t + self.hi_ps.unwrap_or(tck / 2), c, Pin::Ck, Bits::known(0), 0);
            }
        }
        // a pending skew moves a later CKE edge before this cycle's own setup point: do not evaluate past it
        let hold = SKEW.with(|e| e.get()).map_or(0, |x| x.0.max(0) as u64);
        self.step_to(t + tck - 1 - tck / 4 - hold);
        self.t += tck;
        self.cyc += 1;
    }

    /// Apply a pending shave and log the edge of the cycle about to be sent.
    fn begin_cycle(&mut self) {
        let sh = PEND.with(|e| e.borrow_mut().pop_front()).unwrap_or(0);
        self.t = (self.t as i64 - sh) as u64;
        let i = self.cyc as usize;
        self.edge_log.truncate(i);
        self.edge_log.push(self.t);
    }

    /// Cycle index of the next cycle to send.
    pub fn now(&self) -> u64 {
        self.cyc
    }

    /// `n` DES cycles.
    pub fn idle(&mut self, n: u64) {
        for _ in 0..n {
            self.cycle([None, None]);
        }
    }

    /// DES until the next cycle sent has index `cyc`.
    pub fn idle_to(&mut self, cyc: u64) {
        assert!(cyc >= self.cyc, "idle_to {cyc} but already at {}", self.cyc);
        let n = cyc - self.cyc;
        self.idle(n);
    }

    /// Send a command on channel `ch`; returns the cycle index of its LAST cycle (the command's stamp).
    pub fn cmd(&mut self, ch: usize, s: &[(bool, u8)]) -> u64 {
        let mut stamp = 0;
        for &x in s {
            let mut sl = [None, None];
            sl[ch] = Some(x);
            stamp = self.cyc;
            self.cycle(sl);
        }
        stamp
    }

    /// Send the command so that its last cycle is cycle `stamp` (DES before it).
    pub fn cmd_at(&mut self, ch: usize, s: &[(bool, u8)], stamp: u64) -> u64 {
        let start = stamp + 1 - s.len() as u64;
        assert!(start >= self.cyc, "cmd_at: stamp {stamp} needs start {start} but at {}", self.cyc);
        self.idle_to(start);
        self.cmd(ch, s)
    }

    /// Send commands on both channels simultaneously (same length).
    pub fn cmd2(&mut self, a: &[(bool, u8)], b: &[(bool, u8)]) -> u64 {
        let n = a.len().max(b.len());
        let mut stamp = 0;
        for i in 0..n {
            stamp = self.cyc;
            self.cycle([a.get(i).copied(), b.get(i).copied()]);
        }
        stamp
    }

    /// Time (ps) of the rising edge of cycle `cyc`.
    pub fn edge(&self, cyc: u64) -> u64 {
        match self.edge_log.get(cyc as usize) {
            Some(&e) if cyc < self.cyc => e,
            _ => self.t - (self.cyc - cyc) * self.tck,
        }
    }

    /// Time (ps) at which CKE first went high (end of power-up).
    pub fn cke_high_ps(&self) -> u64 {
        self.cke_hi_t.expect("power_up first")
    }

    /// Self refresh entry, CKE low for tSR, CKE high, exit and wait for tXSR.
    pub fn sr_cycle(&mut self, ch: usize) {
        self.cmd(ch, &sre());
        let e = self.lim_ck("tESCKE");
        self.idle(e);
        self.set_cke(ch, false);
        let n = self.lim_ck("tSR") + 4;
        self.idle(n);
        self.set_cke(ch, true);
        let h = self.lim_ck("tCKEHCS");
        self.idle(h);
        self.cmd(ch, &srx());
        let x = self.lim_ck("tXSR_base") + self.lim_ck("tRFCab") + 2;
        self.idle(x);
    }

    /// Change the clock period from the next cycle on.
    pub fn set_tck(&mut self, tck: u64) {
        self.tck = tck;
    }

    /// One cycle with explicit (possibly unknown) CS and CA of channel `ch`.
    pub fn cycle_pins(&mut self, ch: usize, cs: Bits, ca: Bits) {
        self.begin_cycle();
        let setup = self.t - self.tck / 4;
        self.put(setup, ch, Pin::Cs, cs, 0);
        self.put(setup, ch, Pin::Ca, ca, 0);
        self.cycle_inner_skip(ch);
    }

    fn cycle_inner_skip(&mut self, ch: usize) {
        let (t, tck) = (self.t, self.tck);
        for c in 0..2 {
            let setup = t - tck / 4;
            if c != ch {
                self.put(setup, c, Pin::Cs, Bits::known(0), 0);
                self.put(setup, c, Pin::Ca, Bits::known(0), 0);
            }
            let ck = self.cke_next[c];
            self.put(setup, c, Pin::Cke, Bits::known(ck as u32), 0);
            if self.clk_run {
                self.put(t, c, Pin::Ck, Bits::known(1), 0);
                self.put(t + self.hi_ps.unwrap_or(tck / 2), c, Pin::Ck, Bits::known(0), 0);
            }
        }
        self.step_to(t + tck - 1 - tck / 4);
        self.t += tck;
        self.cyc += 1;
    }

    /// Power-down: CKE low for `low` cycles (the clock stops after `stop_after` cycles when given, and runs again for the last
    /// `restart_lead` cycles), then CKE high on the next cycle.
    pub fn pd(&mut self, ch: usize, low: u64, stop_after: Option<u64>, restart_lead: u64) {
        self.set_cke(ch, false);
        for i in 0..low {
            self.clk_run = match stop_after {
                None => true,
                Some(n) => i < n || i + restart_lead >= low,
            };
            self.idle(1);
        }
        self.clk_run = true;
        self.set_cke(ch, true);
    }

    pub fn set_cke(&mut self, ch: usize, v: bool) {
        self.cke_next[ch] = v;
    }

    pub fn violations(&mut self) -> Vec<Violation> {
        self.dev.take_violations()
    }
    pub fn rules(&mut self) -> Vec<Rule> {
        let vs = self.dev.take_violations();
        if std::env::var("LP4_DEBUG").is_ok() {
            for v in &vs {
                eprintln!("  {v}");
            }
        }
        let mut r: Vec<Rule> = vs.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }
    pub fn assert_clean(&mut self) {
        let v = self.dev.take_violations();
        assert!(v.is_empty(), "unexpected violations: {}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"));
    }

    // ---- sequences
    /// Power-up (§3.3.1): RESET_n low, CKE low, RESET_n high, CKE low for tINIT3, clock, CKE high, tINIT5. The model's `Options` shorten
    /// tINIT1/tINIT3 (the spec values are 200 us and 2 ms).
    pub fn power_up(&mut self) {
        self.power_up_with(&InitKnobs::default());
        self.assert_clean();
    }

    /// The same with the timing knobs of the initialization rules.
    pub fn power_up_with(&mut self, k: &InitKnobs) {
        let o = self.dev.config().opts.clone();
        let reset_hi = k.reset_hi_ps.unwrap_or(o.t_init1_ps + 20_000);
        if let Some((a, z)) = k.cke_high_pulse {
            self.put(a, 0, Pin::Cke, Bits::known(1), 0);
            self.put(z, 0, Pin::Cke, Bits::known(0), 0);
        }
        self.put(reset_hi, 0, Pin::Reset, Bits::known(1), 0);
        self.step_to(reset_hi);
        let gap = k.cke_after_reset_ps.unwrap_or(o.t_init3_ps + 10 * self.tck);
        let first_cke = reset_hi + gap;
        let start = first_cke + self.tck / 4 - k.clk_cycles * self.tck;
        self.t = start;
        self.cyc = 0;
        self.edge_log.clear();
        self.t0 = start;
        self.idle(k.clk_cycles);
        self.cke_next = [true, true];
        self.idle(1);
        let n = k.t5_cycles.unwrap_or_else(|| self.nck(self.dev.timings().min_ps("tINIT5", self.tck as i64)) + 2);
        self.idle(n);
    }

    fn cycles_with_cke_low(&mut self, n: u64) {
        self.idle(n);
    }

    /// MRW on `ch` followed by tMRW of DES.
    pub fn mrw_wait(&mut self, ch: usize, ma: u32, op: u32) -> u64 {
        let s = self.cmd(ch, &mrw(ma, op));
        let n = self.lim_ck("tMRD").max(self.lim_ck("tMRW"));
        self.idle(n);
        s
    }

    /// Program MR1/MR2 for the latency band of the running clock (WL set A, BL16, nWR of the band).
    pub fn set_latency(&mut self, ch: usize) {
        let band = lpddr4::spec::band_of_tck(self.tck as i64).expect("clock band");
        let b = band as u32;
        self.mrw_wait(ch, 1, b << 4);
        self.mrw_wait(ch, 2, (b << 3) | b);
    }

    pub fn latencies(&self, ch: usize) -> lpddr4::mr::Latencies {
        lpddr4::mr::latencies(self.dev.mode_registers(ch), self.dev.config().byte_mode, lpddr4::spec::band_of_tck(self.tck as i64))
    }

    /// Controller write data: the first DQS_t rising edge is `skew` ps after the nominal (WL + 1) edge; beat `i` is centred on edge `i`.
    /// `cmd_stamp` is the cycle of the write command's last cycle.
    pub fn drive_write(&mut self, ch: usize, cmd_stamp: u64, beats: &[(u16, u8)], skew: i64) {
        let lat = self.latencies(ch);
        let first = (self.edge(cmd_stamp) + (lat.wl as u64 + 1) * self.tck) as i64 + skew;
        self.drive_write_at(ch, first, beats);
    }

    pub fn drive_write_at(&mut self, ch: usize, first: i64, beats: &[(u16, u8)]) {
        self.drive_write_o(ch, first, beats, &WOpts::default());
    }

    /// As `drive_write_at`; beat `xbeat` is driven unknown.
    pub fn drive_write_x(&mut self, ch: usize, first: i64, beats: &[(u16, u8)], xbeat: Option<usize>) {
        self.drive_write_o(ch, first, beats, &WOpts { xbeat, ..WOpts::default() });
    }

    /// Write waveform with the knobs of `WOpts`.
    pub fn drive_write_o(&mut self, ch: usize, first: i64, beats: &[(u16, u8)], o: &WOpts) {
        let tck = self.tck as i64;
        let half = tck / 2;
        let pre = first - o.pre.unwrap_or(2 * tck);
        self.put(pre as u64, ch, Pin::DqsT, Bits::known(0), 3);
        self.put(pre as u64, ch, Pin::DqsC, Bits::known(3), 3);
        let te = |i: usize| -> i64 {
            let mut t = first + (i as i64 * tck) / 2;
            if let Some((f, d)) = o.shift_from
                && i >= f {
                    t += d;
                }
            if let Some((f, d)) = o.shift_one
                && i == f {
                    t += d;
                }
            t
        };
        let n = o.n_beats.unwrap_or(beats.len());
        for i in 0..n {
            let (d, m) = beats[i.min(beats.len() - 1)];
            let lvl = if i % 2 == 0 { 3 } else { 0 };
            self.put(te(i) as u64, ch, Pin::DqsT, Bits::known(lvl), 3);
            if o.dqsc_skip != Some(i) {
                self.put(te(i) as u64, ch, Pin::DqsC, Bits::known(3 - lvl), 3);
            }
            let mut tq = te(i) - tck / 4;
            if let Some((f, dd)) = o.dq_delay
                && f == i {
                    tq += dd;
                }
            let v = if o.xbeat == Some(i) { Bits::x(16) } else { Bits::known(d as u32) };
            self.put(tq as u64, ch, Pin::Dq, v, 0xFFFF);
            self.put(tq as u64, ch, Pin::Dmi, Bits::known((m & 3) as u32), 3);
        }
        let last = te(n - 1);
        if o.release {
            self.put((last + tck / 4 + 1) as u64, ch, Pin::Dq, Bits::x(16), 0);
            self.put((last + tck / 4 + 1) as u64, ch, Pin::Dmi, Bits::x(2), 0);
            self.put((last + half + half) as u64, ch, Pin::DqsT, Bits::x(2), 0);
            self.put((last + half + half) as u64, ch, Pin::DqsC, Bits::x(2), 0);
        }
    }

    /// Run on (DES) until the next rising edge is at or after `ps`.
    pub fn idle_until_ps(&mut self, ps: u64) {
        while self.t < ps {
            self.idle(1);
        }
    }

    /// Index of the first cycle whose rising edge is at or after `ps` (cycles are already scheduled up to `self.cyc`).
    pub fn cycle_at_or_after(&self, ps: u64) -> u64 {
        if ps <= self.t { self.cyc } else { self.cyc + (ps - self.t).div_ceil(self.tck) }
    }

    /// The read beats of channel `ch` since `from_t`.
    pub fn read_beats(&self, ch: usize, from_t: u64) -> Vec<(u16, u16, u8)> {
        self.beats.iter().filter(|b| b.1 == ch && b.0 >= from_t).map(|b| (b.2.val as u16, b.2.unk as u16, b.3.val as u8)).collect()
    }
}

/// A rule test: `f(false)` is the at-limit (legal) variant and must report nothing; `f(true)` is one clock (or one step) inside the limit
/// and must report exactly the rules in `exp` (the rule itself plus rules that necessarily fire with it, documented per case).
#[derive(Clone)]
pub struct Case {
    pub rule: Rule,
    pub name: &'static str,
    /// The timing.toml rows this case exercises.
    pub params: &'static [&'static str],
    pub exp: &'static [Rule],
    /// Rules that fire in the at-limit variant too (a rule that cannot be violated alone, see the case name).
    pub base: &'static [Rule],
    pub f: fn(bool) -> Vec<Rule>,
}

pub fn case(rule: Rule, name: &'static str, params: &'static [&'static str], exp: &'static [Rule], f: fn(bool) -> Vec<Rule>) -> Case {
    Case { rule, name, params, exp, base: &[], f }
}

pub fn case_b(rule: Rule, name: &'static str, params: &'static [&'static str], base: &'static [Rule], exp: &'static [Rule], f: fn(bool) -> Vec<Rule>) -> Case {
    Case { rule, name, params, exp, base, f }
}

/// A device after power-up with MR1/MR2 for the clock band, LPDDR4-3200, 8 Gb per channel, two channels.
pub fn ready() -> Bench {
    ready_rate(3200)
}

pub fn ready_rate(rate: u32) -> Bench {
    let mut b = Bench::new(rate, 8, 1);
    b.power_up();
    b.set_latency(0);
    b.assert_clean();
    b
}

/// A byte mode (x8) die, one channel, LPDDR4-3200 8 Gb per channel, after power-up with MR1/MR2 for the clock band.
pub fn ready_byte() -> Bench {
    let tck = exact_tck().unwrap_or(lpddr4::spec::tck_min_ps(3200));
    let mut cfg = Config::new(3200, 8, 1, tck).unwrap();
    cfg.byte_mode = true;
    cfg.opts = opts();
    let mut b = Bench::from_cfg(cfg);
    b.power_up();
    b.set_latency(0);
    b.assert_clean();
    b
}

/// The same with both channels of the die.
pub fn ready2() -> Bench {
    let mut b = Bench::new(3200, 8, 2);
    b.power_up();
    b.set_latency(0);
    b.set_latency(1);
    b.assert_clean();
    b
}

impl Bench {
    /// Activate `bank` (row `row`) and return the stamp of the ACT.
    pub fn open(&mut self, bank: u32, row: u32) -> u64 {
        self.cmd(0, &act(bank, row))
    }

    /// Write one BL16 burst of `v` words to the open row at column `col` at stamp `at`, driving the data.
    pub fn write_at(&mut self, bank: u32, col: u32, at: u64, v: u16) -> u64 {
        let w = self.cmd_at(0, &wr(bank, col, false, false), at);
        let data: Vec<(u16, u8)> = (0..16).map(|i| (v.wrapping_add(i), 0)).collect();
        self.drive_write(0, w, &data, 0);
        w
    }

    /// Run on for `extra` DES cycles and return the rules reported so far.
    pub fn finish(&mut self, extra: u64) -> Vec<Rule> {
        self.idle(extra);
        self.rules()
    }
}
