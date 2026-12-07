// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The passive rule checker of the Serial ATA link: OOB bursts, transmitter state, encoded Dwords and the SATA-IO level conversation of FISes.
//!
//! One checker sits on the cable (both directions). Every violation is reported with the rule ID of [`Rule`] and the time in ps of the
//! offending event; each defect is meant to be caught by exactly its own rule (the families' fault isolation gate).

use crate::code::*;
use crate::device::op;
use crate::fis::*;
use crate::oob::*;
use crate::phy::Tx;
use crate::rules::Rule;
use crate::Ps;
use periph::Violation;

/// A numeric limit of a rule; `name` identifies it for the mutation run, which can shift it by +1 / -1.
pub fn lim(name: &'static str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("SATA_MUTATE") {
            if let Some((n, d)) = s.split_once(':') {
                if n == name {
                    if let Ok(d) = d.parse::<i64>() {
                        mark();
                        return v + d;
                    }
                }
            }
        }
    }
    let _ = name;
    v
}

#[cfg(feature = "mutation")]
fn mark() {
    if let Ok(p) = std::env::var("SATA_MUTATE_MARK") {
        let _ = std::fs::write(p, "1");
    }
}

/// Mutation hook of a whole rule: true when the rule is switched off (`off:<id>`).
fn rule_off(r: Rule) -> bool {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("SATA_MUTATE") {
            let off = s == format!("off:{}", r.id());
            if off {
                mark();
            }
            return off;
        }
    }
    let _ = r;
    false
}

/// What the checker knows about the setup.
#[derive(Clone, Copy, Debug)]
pub struct CheckCfg {
    /// Grace (Dwords) for the responses of 9.6 that the specification gives no time for (defined here).
    pub grace: u32,
    /// The device accepts power management requests (IDENTIFY word 76 bit 9, enabled by the host).
    pub pm_accept: bool,
    /// Reset speed negotiation (RSN) is in use: the host may restart early (HP6 f).
    pub rsn: bool,
    /// The host may reset at any time (software COMRESET, tests): O11 is not applied.
    pub explicit_resets: bool,
    /// A device is on the other end (O8 applies at the end of the run).
    pub device_present: bool,
    /// CRC errors are injected on purpose (the run exercises the receivers): E3 is not reported, the frames are counted in `bad_crc_frames`.
    pub inject_crc: bool,
}

impl Default for CheckCfg {
    fn default() -> Self {
        CheckCfg { grace: 8, pm_accept: true, rsn: false, explicit_resets: false, device_present: true, inject_crc: false }
    }
}

fn di(d: Dir) -> usize {
    match d {
        Dir::H2D => 0,
        Dir::D2H => 1,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    XRdy,
    Frame,
    AfterEof,
}

#[derive(Clone, Debug)]
struct Sig {
    kind: Oob,
    n: usize,
    first: Ps,
    last_end: Ps,
    gaps: usize,
}

struct D {
    // OOB
    sig: Option<Sig>,
    last_sig_kind: Option<Oob>,
    last_sig_end: Option<Ps>,
    // transmitter mode
    tx: Tx,
    tx_since: Ps,
    link_up: bool,
    speed: Speed,
    // decoding
    dec: Dec,
    dec_fresh: bool,
    idx: u64,
    t_last: Ps,
    // link-up counters
    nonalign_up: u32,
    align_run: u32,
    since_pair: u32,
    pairs_seen: bool,
    // primitives
    last_prim: Option<Prim>,
    prim_run: u32,
    cont: bool,
    // framing
    ph: Ph,
    frame: Vec<u32>,
    scr: Scrambler,
    crc_good: bool,
    t_sof: Ps,
    rrdy_seen: bool,
    status_seen_at: Option<u64>,
    l8_done: bool,
    ctx_open: bool,
    frames_started: u64,
    hold_open: Option<Ps>,
    escape_at: Option<u64>,
    frame_end_idx: u64,
    // power
    pmack_run: u32,
    pmack_run_open: bool,
    // device sleep
    last_align_start: Option<(Ps, Speed)>,
    align_seen_speed: Option<Speed>,
}

impl D {
    fn new() -> D {
        D {
            sig: None,
            last_sig_kind: None,
            last_sig_end: None,
            tx: Tx::Idle,
            tx_since: 0,
            link_up: false,
            speed: Speed::G1,
            dec: Dec::default(),
            dec_fresh: true,
            idx: 0,
            t_last: 0,
            nonalign_up: 0,
            align_run: 0,
            since_pair: 0,
            pairs_seen: false,
            last_prim: None,
            prim_run: 0,
            cont: false,
            ph: Ph::Idle,
            frame: vec![],
            scr: Scrambler::default(),
            crc_good: false,
            t_sof: 0,
            rrdy_seen: false,
            status_seen_at: None,
            l8_done: false,
            ctx_open: false,
            frames_started: 0,
            hold_open: None,
            escape_at: None,
            frame_end_idx: 0,
            pmack_run: 0,
            pmack_run_open: false,
            last_align_start: None,
            align_seen_speed: None,
        }
    }
}

/// The conversation state (what the host and device did at the command level).
#[derive(Default)]
struct Cx {
    shadow_busy: bool,
    cmd: Option<CmdCx>,
    ncq: u32,
    ncq_write: u32,
    ncq_ack_pending: bool,
    ncq_err: bool,
    fpdma_left: i64,
    fpdma_t: Ps,
    pio_final: bool,
    fpdma_dev_to_host: bool,
    h2d_ok: Vec<Option<u32>>,
    pio_in_expect: Option<u32>,
    srst: u8,
    sig_expected: bool,
    sig_seen: bool,
    feat_auto: bool,
    feat_nz: bool,
    depth: u32,
    crc_bad_h2d_data: bool,
    pm_kind: Option<bool>,
    pmreq_from: Option<usize>,
    wake_t0: Option<(usize, Ps)>,
    post_wake: bool,
    pm_state: Option<(bool, Ps)>,
    ident_pending: bool,
    neg_speed: Option<Speed>,
}

#[derive(Clone, Copy, Debug)]
struct CmdCx {
    command: u8,
    blocks_left: u32,
    first_block: bool,
    packet_setup: bool,
}

/// One DEVSLP episode (assertion to the end of the exit window).
#[derive(Clone, Copy, Default)]
struct Ds {
    /// The Partial (false) / Slumber (true) state the pair was in when DEVSLP was asserted.
    low: Option<bool>,
    /// The device went quiet while DEVSLP was asserted (it entered DevSleep from DR_Ready).
    entered: bool,
    /// The device was enabled at the assertion.
    enabled: bool,
    /// The host kept transmitting through the debounce time: reported once.
    host_reported: bool,
    /// Set at the negation: the time COMINIT is due by (P8) / the window in which a reduced-power return sends none (P10).
    due: Option<Ps>,
    expect_cominit: bool,
    reduced: bool,
}

/// The checker.
pub struct Checker {
    pub cfg: CheckCfg,
    pub violations: Vec<Violation<Rule>>,
    d: [D; 2],
    cx: Cx,
    devslp: Option<Ps>,
    /// Device Sleep bookkeeping (8.5.1, 13.3.10): the feature as enabled by SET FEATURES (power on: disabled), the IDENTIFY words 78 bit 8 / 77 bit 7,
    /// the SET FEATURES (09h) in flight, and the DEVSLP episode in progress.
    ds_enabled: bool,
    ds_pending: Option<bool>,
    ds_sup: Option<bool>,
    ds_red: Option<bool>,
    ds: Ds,
    host_reset_end: Option<Ps>,
    align_ended: Option<(Ps, Ps, Speed)>,
    d102_after: Option<Ps>,
    dev_wake_negate: Option<Ps>,
    cominit_deadline: Option<Ps>,
    enc: [Enc; 2],
    max_t: Ps,
    /// Number of frames and FIS of each kind seen (for the run summaries).
    pub frames: u64,
    pub bad_crc_frames: u64,
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        Checker {
            cfg,
            violations: vec![],
            d: [D::new(), D::new()],
            cx: Cx { depth: 32, h2d_ok: vec![], ..Default::default() },
            devslp: None,
            ds_enabled: false,
            ds_pending: None,
            ds_sup: None,
            ds_red: None,
            ds: Ds::default(),
            host_reset_end: None,
            align_ended: None,
            d102_after: None,
            dev_wake_negate: None,
            cominit_deadline: None,
            enc: [Enc::default(), Enc::default()],
            max_t: 0,
            frames: 0,
            bad_crc_frames: 0,
        }
    }

    fn report(&mut self, r: Rule, t: Ps, msg: String) {
        if rule_off(r) {
            return;
        }
        self.violations.push(Violation { rule: r, t, msg });
    }

    /// The rule IDs found, sorted and de-duplicated.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.violations.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    // ----------------------------------------------------------------------------------------------------------------------------
    // OOB
    // ----------------------------------------------------------------------------------------------------------------------------

    /// An OOB burst of `dir` from `t0` to `t1`.
    pub fn burst(&mut self, dir: Dir, t0: Ps, t1: Ps) {
        self.max_t = self.max_t.max(t1);
        let i = di(dir);
        self.close_signal(1 - i, t0);
        self.close_signal(i, t0);
        let len = t1 - t0;
        if len < lim("burst_min", BURST_MIN as i64) as Ps || len > lim("burst_max", BURST_MAX as i64) as Ps {
            self.report(Rule::BurstLength, t0, format!("{dir:?} burst of {len} ps"));
        }
        if let Some(s) = &mut self.d[i].sig {
            let gap = t0 - s.last_end;
            if s.gaps == 0 {
                s.kind = if gap < RESET_MAY.0 { Oob::ComWake } else { Oob::ResetInit };
            }
            s.gaps += 1;
            s.n += 1;
            s.last_end = t1;
            let kind = s.kind;
            self.check_gap(dir, kind, gap, t0);
            return;
        }
        // a new signal: the receiving end's view starts here
        self.d[i].sig = Some(Sig { kind: Oob::ResetInit, n: 1, first: t0, last_end: t1, gaps: 0 });
        self.on_signal_start(dir, t0);
    }

    fn check_gap(&mut self, dir: Dir, kind: Oob, gap: Ps, t: Ps) {
        match kind {
            Oob::ResetInit => {
                if gap < lim("reset_gap_min", RESET_GAP_MIN as i64) as Ps || gap > lim("reset_gap_max", RESET_GAP_MAX as i64) as Ps {
                    self.report(Rule::ResetGap, t, format!("{dir:?} COMRESET/COMINIT gap {gap} ps"));
                }
            }
            Oob::ComWake => {
                if gap < lim("wake_gap_min", WAKE_GAP_MIN as i64) as Ps || gap > lim("wake_gap_max", WAKE_GAP_MAX as i64) as Ps {
                    self.report(Rule::WakeGap, t, format!("{dir:?} COMWAKE gap {gap} ps"));
                }
            }
        }
    }

    /// A signal of `dir` ends when the line was quiet for 525 ns before `t`.
    fn close_signal(&mut self, i: usize, t: Ps) {
        self.close_signal_at(i, t, false);
    }

    fn close_signal_at(&mut self, i: usize, t: Ps, force: bool) {
        let Some(s) = self.d[i].sig.clone() else { return };
        // a COMWAKE detector negates after 175 ns, a COMRESET detector after 525 ns
        let off = if s.gaps > 0 && s.kind == Oob::ComWake { IDLE_AFTER_WAKE } else { IDLE_AFTER_RESET };
        if force || t.saturating_sub(s.last_end) >= off {
            self.d[i].sig = None;
            let dir = if i == 0 { Dir::H2D } else { Dir::D2H };
            let kind = if s.gaps == 0 { Oob::ResetInit } else { s.kind };
            if s.n < SIGNAL_BURSTS || (kind == Oob::ResetInit && i == 0 && s.n % SIGNAL_BURSTS != 0) {
                self.report(Rule::SignalBursts, s.first, format!("{dir:?} OOB signal of {} bursts", s.n));
            }
            self.d[i].last_sig_kind = Some(kind);
            self.d[i].last_sig_end = Some(s.last_end);
            self.on_signal_end(dir, kind, &s);
        }
    }

    fn on_signal_start(&mut self, dir: Dir, t0: Ps) {
        let i = di(dir);
        // Partial / Slumber wake: the answering end signals COMWAKE within the exit latency
        if let Some((slumber, _)) = self.cx.pm_state {
            match self.cx.wake_t0 {
                None => self.cx.wake_t0 = Some((i, t0)),
                Some((a, ta)) if a != i => {
                    let limit = if slumber { SLUMBER_EXIT_MAX } else { PARTIAL_EXIT_MAX };
                    let lim_v = lim(if slumber { "slumber_exit" } else { "partial_exit" }, limit as i64) as Ps;
                    if t0 - ta > lim_v {
                        self.report(if slumber { Rule::SlumberExit } else { Rule::PartialExit }, t0, format!("answer after {} ps", t0 - ta));
                    }
                    self.cx.pm_state = None;
                    self.cx.wake_t0 = None;
                    self.cx.post_wake = true;
                }
                _ => {}
            }
        }
        if self.devslp.is_some() && dir == Dir::H2D && t0 > self.devslp.unwrap() + lim("dmdt", DMDT as i64) as Ps {
            self.report(Rule::DevslpHostQuiet, t0, "OOB from the host while DEVSLP is asserted".to_string());
        }
    }

    fn on_signal_end(&mut self, dir: Dir, kind: Oob, s: &Sig) {
        let i = di(dir);
        match (dir, kind) {
            (Dir::H2D, Oob::ResetInit) => {
                // the host restarting the power-on sequence (HP6 2): not before 873.8 us after COMWAKE was negated
                if let (Some(w), false) = (self.dev_wake_negate, self.cfg.explicit_resets) {
                    if !self.cfg.rsn && s.first < w + lim("host_align_wait", HOST_ALIGN_WAIT as i64) as Ps && s.first > w {
                        self.report(Rule::HostAlignWait, s.first, format!("COMRESET {} ps after the device COMWAKE negated", s.first - w));
                    }
                }
                self.dev_wake_negate = None;
                self.host_reset_end = Some(s.last_end);
                self.cominit_deadline = Some(s.last_end + IDLE_AFTER_RESET + lim("cominit_wait", MS10 as i64) as Ps);
                self.cx.sig_seen = false;
                self.cx.sig_expected = true;
                self.reset_conversation();
                self.d[1].last_align_start = None;
                self.d[1].align_seen_speed = None;
            }
            (Dir::D2H, Oob::ResetInit) => {
                if let Some(due) = self.ds.due.take() {
                    if self.ds.reduced {
                        if s.first <= due {
                            self.report(Rule::DevslpReducedReturn, s.first, "COMINIT after DEVSLP was asserted in Partial / Slumber, DevSleep_to_ReducedPwrState is supported".to_string());
                        }
                    } else if s.first > due {
                        self.report(Rule::DevslpExit, s.first, format!("COMINIT {} ps after DEVSLP was negated", s.first - (due - lim("deto", DETO as i64) as Ps)));
                    }
                }
                if let Some(dl) = self.cominit_deadline.take() {
                    if s.first > dl {
                        self.report(Rule::ComInitResponse, s.first, format!("COMINIT {} ps after the COMRESET", s.first - dl));
                    }
                }
            }
            (_, Oob::ComWake) => {
                if dir == Dir::D2H {
                    self.dev_wake_negate = Some(s.last_end + IDLE_AFTER_WAKE);
                    self.d102_after = Some(s.last_end + IDLE_AFTER_WAKE);
                    // a new COMWAKE is a new negotiation of the speed
                    self.d[1].align_seen_speed = None;
                }
            }
        }
        let _ = i;
    }

    fn reset_conversation(&mut self) {
        let (auto, nz) = (false, false);
        let depth = self.cx.depth;
        self.ds_pending = None;
        self.cx = Cx { depth, feat_auto: auto, feat_nz: nz, sig_expected: true, h2d_ok: vec![], ..Default::default() };
        for d in &mut self.d {
            d.ph = Ph::Idle;
            d.frame.clear();
            d.hold_open = None;
            d.status_seen_at = None;
            d.escape_at = None;
        }
    }

    /// What the transmitter of `dir` drives from `t` on.
    pub fn tx(&mut self, dir: Dir, t: Ps, sig: Tx) {
        self.max_t = self.max_t.max(t);
        let i = di(dir);
        self.close_signal(1 - i, t);
        self.close_signal(i, t);
        let prev = self.d[i].tx;
        let since = self.d[i].tx_since;
        // activity other than a burst ends the signal before it (O5, O6, O7 look at the quiet time that was left)
        if matches!(sig, Tx::D102(_) | Tx::Align(_) | Tx::Link(_)) && prev != sig {
            self.close_signal_at(i, t, true);
        }
        // ALIGNP runs of the device (speed negotiation)
        if dir == Dir::D2H {
            if let Tx::Align(s) = prev {
                if sig != prev {
                    self.align_ended = Some((since, t, s));
                }
            }
            if let Tx::Align(n) = sig {
                if prev != sig {
                    // the run at the previous speed lasted 54.6 us before the device stepped down
                    if let Some((a, e, s)) = self.align_ended.take() {
                        let dwell = e - a;
                        if n < s && dwell < lim("align_dwell", ALIGN_DWELL as i64) as Ps {
                            self.report(Rule::AlignDwell, a, format!("ALIGNP at {s:?} for {dwell} ps"));
                        }
                    }
                    self.on_align_start(t, n, prev);
                }
            }
        }
        if matches!(prev, Tx::Link(_)) && prev != sig && self.d[i].pmack_run_open {
            self.end_pmack(dir, t);
        }
        if dir == Dir::H2D {
            if let (Tx::D102(_) | Tx::Align(_) | Tx::Link(_), true) = (sig, prev != sig) {
                if let Some(w) = self.d102_after.take() {
                    // HP6 b: the host starts D10.2 no later than 533 ns after COMWAKE is negated (the device COMWAKE ended + 175 ns)
                    if t >= w {
                        let lim_t = w + lim("host_d102", HOST_D102_START_MAX as i64) as Ps;
                        if t > lim_t {
                            self.report(Rule::HostD102Start, t, format!("D10.2 {} ps after COMWAKE negated", t - w));
                        }
                    }
                }
            }
        }
        // O5 / O6 / O7: activity after a signal
        if matches!(sig, Tx::D102(_) | Tx::Align(_) | Tx::Link(_)) && prev != sig {
            if let (Some(k), Some(e)) = (self.d[i].last_sig_kind, self.d[i].last_sig_end) {
                if matches!(prev, Tx::Idle | Tx::Burst) && t >= e {
                    match k {
                        Oob::ResetInit => {
                            if t - e < lim("idle_after_reset", IDLE_AFTER_RESET as i64) as Ps {
                                self.report(Rule::IdleAfterReset, t, format!("{dir:?} active {} ps after the last COMRESET burst", t - e));
                            }
                        }
                        Oob::ComWake => {
                            if t - e < lim("idle_after_wake", IDLE_AFTER_WAKE as i64) as Ps {
                                self.report(Rule::IdleAfterWake, t, format!("{dir:?} active {} ps after the last COMWAKE burst", t - e));
                            } else if dir == Dir::D2H && t - e > lim("wake_idle_max", WAKE_IDLE_DEVICE_MAX as i64) as Ps {
                                self.report(Rule::DeviceWakeIdle, t, format!("device idle {} ps after COMWAKE", t - e));
                            }
                        }
                    }
                    self.d[i].last_sig_end = None;
                }
            }
        }
        if let Tx::Link(s) = sig {
            if prev != sig {
                self.d[i].link_up = true;
                self.d[i].nonalign_up = 0;
                self.d[i].align_run = 0;
                self.d[i].since_pair = 0;
                self.d[i].pairs_seen = false;
                self.d[i].dec_fresh = true;
                self.d[i].speed = s;
                self.d[i].ph = Ph::Idle;
                self.d[i].last_prim = None;
                self.d[i].prim_run = 0;
                if dir == Dir::D2H {
                    self.cx.neg_speed = Some(s);
                }
            }
        } else if prev != sig && matches!(prev, Tx::Link(_)) {
            self.d[i].link_up = false;
            self.d[i].ph = Ph::Idle;
            self.d[i].frame.clear();
        }
        let prev_since = self.d[i].tx_since;
        if prev != sig {
            self.d[i].tx = sig;
            self.d[i].tx_since = t;
        }
        // host activity during DEVSLP
        if dir == Dir::H2D && !matches!(sig, Tx::Idle | Tx::Burst) && prev != sig {
            if let Some(a) = self.devslp {
                if t > a + lim("dmdt", DMDT as i64) as Ps {
                    self.ds.host_reported = true;
                    self.report(Rule::DevslpHostQuiet, t, "host transmits while DEVSLP is asserted".to_string());
                }
            }
        }
        // host that keeps its Link up through the debounce time (8.5.1.1 b): it stops (or changes) after the limit
        if dir == Dir::H2D && prev != sig {
            if let Some(a) = self.devslp {
                self.devslp_host_link(a, t, prev, prev_since);
            }
        }
        // the device goes quiet while DEVSLP is asserted: it entered DevSleep from DR_Ready (8.5.1.2)
        if dir == Dir::D2H && prev != sig && matches!(prev, Tx::Link(_)) && matches!(sig, Tx::Idle | Tx::Burst) && self.devslp.is_some() && self.ds.low.is_none() {
            self.ds.entered = true;
            if !self.ds_enabled {
                self.report(Rule::DevslpEnableGate, t, "the device entered DevSleep, the Device Sleep feature is not enabled".to_string());
            }
        }
        // the link is back: the wake from Partial / Slumber is over
        if matches!(sig, Tx::Link(_)) && prev != sig {
            self.cx.post_wake = false;
            if self.cx.wake_t0.is_some() {
                self.cx.pm_state = None;
                self.cx.wake_t0 = None;
            }
        }
    }

    fn on_align_start(&mut self, t: Ps, s: Speed, prev: Tx) {
        let last = self.d[1].align_seen_speed;
        if let Some(l) = last {
            // within one negotiation the device only steps down, one speed at a time
            if s >= l || l.lower() != Some(s) {
                self.report(Rule::SpeedOrder, t, format!("ALIGNP at {s:?} after {l:?}"));
            }
        }
        if let (Some(neg), true) = (self.cx.neg_speed, self.cx.post_wake) {
            if s != neg && matches!(prev, Tx::Idle | Tx::Burst) {
                self.report(Rule::WakeSpeed, t, format!("ALIGNP at {s:?} after wake, negotiated {neg:?}"));
            }
        }
        self.d[1].align_seen_speed = Some(s);
        self.d[1].last_align_start = Some((t, s));
    }

    /// The host's Link is still up after the debounce time of an assertion (P7); `prev` is what the host transmitted until `t`.
    fn devslp_host_link(&mut self, a: Ps, t: Ps, prev: Tx, since: Ps) {
        {
            let limit = a + lim("dmdt", DMDT as i64) as Ps;
            if !self.ds.host_reported && t > limit && !matches!(prev, Tx::Idle | Tx::Burst) && since <= limit {
                self.ds.host_reported = true;
                self.report(Rule::DevslpHostQuiet, limit + 1, "host keeps transmitting through DEVSLP".to_string());
            }
        }
    }

    /// DEVSLP changes level at `t`.
    pub fn devslp(&mut self, t: Ps, level: bool) {
        self.max_t = self.max_t.max(t);
        if level {
            self.devslp = Some(t);
            let low = self.cx.pm_state.map(|(sl, _)| sl);
            self.ds = Ds { low, enabled: self.ds_enabled, ..Ds::default() };
            if low.is_some() {
                // DevSleep takes the place of the Partial / Slumber wake bookkeeping
                self.cx.pm_state = None;
                self.cx.wake_t0 = None;
            }
        } else if let Some(a) = self.devslp.take() {
            if t - a < lim("mdat", MDAT as i64) as Ps {
                self.report(Rule::DevslpMinAssert, t, format!("DEVSLP asserted {} ps", t - a));
            }
            // a host Link that was up all through the assertion
            let prev = self.d[0].tx;
            let since = self.d[0].tx_since;
            self.devslp_host_link(a, t, prev, since);
            let dmdt = lim("dmdt", DMDT as i64) as Ps;
            // the device is idle: no command outstanding (8.5.1.2 d)
            let idle = self.cx.cmd.is_none() && self.cx.ncq == 0;
            let reduced = self.ds_red == Some(true);
            if self.ds.low.is_none() && self.ds.enabled && idle && !self.ds.entered && matches!(self.d[1].tx, Tx::Link(_)) && self.d[1].tx_since <= a + dmdt {
                self.report(Rule::DevslpEnableGate, t, "the device is enabled and idle, DEVSLP was asserted and it stayed up".to_string());
            }
            // the exit: COMINIT within DETO of the negation (P8), or none when the device returns to Partial / Slumber (P10)
            let from_low = self.ds.low;
            let expect = self.ds.entered || (from_low.is_some() && self.ds.enabled && idle);
            if expect {
                self.ds.reduced = reduced && from_low.is_some();
                self.ds.expect_cominit = !self.ds.reduced;
                self.ds.due = Some(t + lim("deto", DETO as i64) as Ps);
                if self.ds.reduced {
                    if let Some(sl) = from_low {
                        // back in Partial / Slumber: the wake bookkeeping resumes
                        self.cx.pm_state = Some((sl, t));
                    }
                }
            } else {
                self.ds.due = None;
            }
        }
    }

    // ----------------------------------------------------------------------------------------------------------------------------
    // Link layer
    // ----------------------------------------------------------------------------------------------------------------------------

    /// A Dword of `dir` at `t`, as characters. Needs the stream to be in the Link state (`tx(.., Tx::Link(..))`).
    pub fn sym(&mut self, dir: Dir, t: Ps, chars: [u16; 4]) {
        self.max_t = self.max_t.max(t);
        let i = di(dir);
        if !self.d[i].link_up {
            return;
        }
        // the running disparity of the first Dword is taken from the data (the encoder starts anywhere)
        let first = self.d[i].dec_fresh;
        let mut dec = self.d[i].dec;
        let (mut w, mut e) = dec.dword(chars);
        if first && e.is_some() {
            let mut d2 = Dec { rd: !self.d[i].dec.rd };
            let (w2, e2) = d2.dword(chars);
            if e2.is_none() {
                dec = d2;
                w = w2;
                e = e2;
            }
        }
        self.d[i].dec = dec;
        self.d[i].dec_fresh = false;
        if let Some(x) = e {
            self.report(Rule::CodeValid, t, format!("{dir:?} Dword {chars:03X?}: {x:?}"));
        }
        self.dword_decoded(dir, t, w, e.is_some());
    }

    /// A decoded Dword (the bench encodes with a per-direction encoder and calls [`Checker::sym`]).
    pub fn dword(&mut self, dir: Dir, t: Ps, w: Dword) {
        let i = di(dir);
        let c = self.enc[i].dword(w);
        self.sym(dir, t, c);
    }

    fn dword_decoded(&mut self, dir: Dir, t: Ps, w: Dword, had_err: bool) {
        let i = di(dir);
        let o = 1 - i;
        self.d[i].idx += 1;
        self.d[i].t_last = t;
        let rx = if had_err { Rx::Bad } else { classify(w) };
        match rx {
            Rx::Bad => {
                if !had_err {
                    self.report(Rule::ControlPlacement, t, format!("{dir:?} Dword {:08X} k={:X}", w.v, w.k));
                }
                self.d[i].align_run = 0;
            }
            Rx::Prim(Prim::Align) => {
                self.d[i].align_run += 1;
                self.d[i].since_pair = 0;
                return;
            }
            _ => {}
        }
        // an ALIGNP run ended: pairs
        if self.d[i].align_run > 0 {
            let r = self.d[i].align_run;
            self.d[i].align_run = 0;
            if r % 2 == 1 {
                self.report(Rule::AlignPair, t, format!("{dir:?} {r} consecutive ALIGNP"));
            }
            self.d[i].pairs_seen = true;
        }
        self.d[i].nonalign_up += 1;
        if self.d[i].pairs_seen || self.d[i].nonalign_up > 1 {
            self.d[i].since_pair += 1;
            if self.d[i].since_pair > lim("align_interval", 254) as u32 && self.d[i].tx_is_link() {
                self.report(Rule::AlignInterval, t, format!("{dir:?} {} Dwords without ALIGNP", self.d[i].since_pair));
                self.d[i].since_pair = 0;
            }
        }
        match rx {
            Rx::Data(v) => self.on_data(dir, t, v),
            Rx::Prim(p) => self.on_prim(dir, t, p),
            Rx::Bad => {
                self.d[i].prim_run = 0;
            }
        }
        let _ = o;
        self.deadlines(t);
    }

    fn dword_ps(&self, i: usize) -> Ps {
        self.d[i].speed.dword_ps()
    }

    fn deadlines(&mut self, t: Ps) {
        for i in 0..2 {
            let o = 1 - i;
            // HOLDAP latency of the end that has to answer the HOLDP of the other
            if let Some(t0) = self.d[o].hold_open {
                let limit = u64::from(self.d[i].speed.hold_latency()) * self.dword_ps(i);
                if t > t0 + lim("hold_latency", limit as i64) as Ps {
                    self.d[o].hold_open = None;
                    let dir = if o == 0 { Dir::H2D } else { Dir::D2H };
                    self.report(Rule::HoldaLatency, t0, format!("no HOLDAP for the HOLDP of {dir:?} within {limit} ps"));
                }
            }
        }
    }

    /// LT4:5 / LT5:7 / LT6:5: after a SYNCP of the receiver the sender ends the frame with SYNCP (within the grace).
    fn check_escape(&mut self, i: usize, t: Ps, what: &str) {
        let grace = u64::from(lim("grace", i64::from(self.cfg.grace)) as u32);
        if let Some(n) = self.d[i].escape_at {
            if self.d[i].idx > n + grace {
                let dir = if i == 0 { Dir::H2D } else { Dir::D2H };
                self.report(Rule::SyncEscape, t, format!("{dir:?} {what} after the SYNCP escape of the other end"));
                self.d[i].escape_at = None;
            }
        }
    }

    fn on_data(&mut self, dir: Dir, t: Ps, v: u32) {
        let i = di(dir);
        if self.d[i].cont {
            return;
        }
        self.check_escape(i, t, "data");
        self.d[i].prim_run = 0;
        self.d[i].last_prim = None;
        match self.d[i].ph {
            Ph::Frame => {
                let s = self.d[i].scr.next_dword();
                self.d[i].frame.push(v ^ s);
            }
            _ => {
                self.report(Rule::DataInFrame, t, format!("{dir:?} data Dword {v:08X} outside a frame"));
            }
        }
    }

    fn on_prim(&mut self, dir: Dir, t: Ps, p: Prim) {
        let i = di(dir);
        let o = 1 - i;
        let grace = u64::from(lim("grace", i64::from(self.cfg.grace)) as u32);
        // CONTP rules
        if p == Prim::Cont {
            let d = &self.d[i];
            if !d.last_prim.map(|x| x.contable()).unwrap_or(false) {
                self.report(Rule::ContPrimitive, t, format!("{dir:?} CONTP after {:?}", d.last_prim));
            } else if d.prim_run < lim("cont_repeat", 2) as u32 {
                self.report(Rule::ContRepeat, t, format!("{dir:?} CONTP after {} primitive(s)", d.prim_run));
            } else if d.nonalign_up <= lim("cont_startup", 10) as u32 {
                self.report(Rule::ContStartup, t, format!("{dir:?} CONTP after {} Dwords of link", d.nonalign_up));
            }
            self.d[i].cont = true;
            // CONTP continues the previous primitive: treat the repeats as that primitive for the handshakes below
            if let Some(lp) = self.d[i].last_prim {
                self.cont_effect(dir, t, lp);
            }
            return;
        }
        self.d[i].cont = false;
        if self.d[i].last_prim == Some(p) {
            self.d[i].prim_run += 1;
        } else {
            self.d[i].last_prim = Some(p);
            self.d[i].prim_run = 1;
        }
        if p != Prim::PmAck {
            if self.d[i].pmack_run_open {
                self.end_pmack(dir, t);
            }
        }
        // sender escape: after SYNCP of the other end, SYNCP must come back
        if p != Prim::Sync {
            self.check_escape(i, t, p.name());
        }
        if self.d[i].escape_at.is_some() {
            if p == Prim::Sync {
                self.d[i].escape_at = None;
                self.d[i].ph = Ph::Idle;
                self.d[i].frame.clear();
            }
        }
        // after status the sender returns to SYNCP
        if let Some(n) = self.d[o].status_seen_at {
            let _ = n;
        }
        if let Some(n) = self.d[i].status_seen_at {
            if p == Prim::Sync {
                self.d[i].status_seen_at = None;
            } else if self.d[i].idx > n + grace && matches!(p, Prim::Wtrm | Prim::Eof | Prim::Sof) && !self.d[i].l8_done {
                self.report(Rule::SyncAfterStatus, t, format!("{dir:?} {:?} after R_OKP / R_ERRP", p));
                self.d[i].l8_done = true;
            }
        }
        match p {
            Prim::XRdy => {
                if self.d[i].ph == Ph::Idle || self.d[i].ph == Ph::AfterEof {
                    self.d[i].ph = Ph::XRdy;
                    self.d[i].rrdy_seen = false;
                }
            }
            Prim::RRdy => {
                if self.d[o].ph == Ph::XRdy {
                    self.d[o].rrdy_seen = true;
                }
            }
            Prim::Sof => {
                match self.d[i].ph {
                    Ph::XRdy => {
                        if !self.d[i].rrdy_seen {
                            self.report(Rule::SofAfterRdy, t, format!("{dir:?} SOFP before R_RDYP"));
                        }
                    }
                    Ph::Idle => self.report(Rule::XrdyFirst, t, format!("{dir:?} SOFP without X_RDYP")),
                    _ => {}
                }
                self.d[i].ph = Ph::Frame;
                self.d[i].ctx_open = true;
                self.d[i].frames_started += 1;
                self.d[i].frame.clear();
                self.d[i].scr.reset();
                self.d[i].t_sof = t;
            }
            Prim::Eof => {
                if self.d[i].ph == Ph::Frame {
                    self.end_frame(dir, t);
                } else {
                    self.report(Rule::FrameShape, t, format!("{dir:?} EOFP outside a frame"));
                }
            }
            Prim::Wtrm => {
                if self.d[i].ph != Ph::AfterEof && self.d[i].status_seen_at.is_none() {
                    self.report(Rule::WtrmAfterEof, t, format!("{dir:?} WTRMP outside the status wait of a frame"));
                }
            }
            Prim::ROk | Prim::RErr => {
                if !self.d[o].ctx_open && self.d[o].frames_started == 0 && self.d[o].idx > grace {
                    self.report(Rule::IdleSync, t, format!("{dir:?} {:?} while the other end has no frame", p));
                }
                if self.d[o].ph == Ph::AfterEof {
                    if p == Prim::ROk && !self.d[o].crc_good {
                        self.report(Rule::StatusMatchesCrc, t, format!("{dir:?} R_OKP for a frame with a bad CRC"));
                    }
                    self.d[o].status_seen_at = Some(self.d[o].idx);
                    self.d[o].l8_done = false;
                    self.d[o].ph = Ph::Idle;
                }
            }
            Prim::RIp | Prim::HoldA => {
                if p == Prim::HoldA {
                    self.holda(dir, t);
                }
                // HOLDAP answers a HOLDP in either direction, so a frame of this end counts too
                let idle_peer = !self.d[o].ctx_open && !(p == Prim::HoldA && self.d[i].ctx_open);
                if idle_peer {
                    // the frame of the other end ended more than the grace ago
                    if self.d[o].idx > self.d[o].frame_end_idx + grace {
                        self.report(Rule::IdleSync, t, format!("{dir:?} {:?} while the other end has no frame", p));
                    }
                }
            }
            Prim::Hold => {
                // 9.4.9.1: only the HOLDP of the receiver of a frame is timed
                if self.d[o].ph == Ph::Frame && self.d[i].ph != Ph::Frame && self.d[i].hold_open.is_none() {
                    self.d[i].hold_open = Some(t);
                }
            }
            Prim::Sync => {
                // a SYNCP from the receiver in the middle of the other end's frame is an escape
                if matches!(self.d[o].ph, Ph::Frame) && self.d[o].escape_at.is_none() {
                    self.d[o].escape_at = Some(self.d[o].idx);
                }
                if self.d[i].ph == Ph::AfterEof && self.d[i].status_seen_at.is_none() && self.d[o].last_prim != Some(Prim::Sync) {
                    // LT8:1, LT9:4: the sender waits for the status with WTRMP
                    self.report(Rule::WtrmAfterEof, t, format!("{dir:?} SYNCP after EOFP before R_OKP / R_ERRP"));
                }
                if self.d[i].ph == Ph::XRdy || self.d[i].ph == Ph::AfterEof {
                    self.d[i].ph = Ph::Idle;
                }
                if self.d[i].ctx_open {
                    self.d[i].ctx_open = false;
                    self.d[i].frame_end_idx = self.d[i].idx;
                }
            }
            Prim::PmReqP | Prim::PmReqS => {
                self.cx.pmreq_from = Some(i);
                self.cx.pm_kind = Some(p == Prim::PmReqS);
                if dir == Dir::H2D && !self.cx.sig_seen && self.cx.sig_expected {
                    self.report(Rule::PmAfterReset, t, format!("{:?} before the device signature", p));
                }
            }
            Prim::PmAck => {
                if !self.d[i].pmack_run_open {
                    self.d[i].pmack_run_open = true;
                    self.d[i].pmack_run = 0;
                    if !self.cfg.pm_accept {
                        self.report(Rule::PmNakDeny, t, format!("{dir:?} PMACKP although power management requests are not accepted"));
                    }
                }
                self.d[i].pmack_run += 1;
            }
            _ => {}
        }
        if p == Prim::PmAck {
            self.d[i].pmack_run = self.d[i].pmack_run.max(1);
        }
    }

    /// CONTP: the previous primitive goes on (only the handshakes that count repeats need it).
    fn cont_effect(&mut self, dir: Dir, t: Ps, p: Prim) {
        let i = di(dir);
        if p == Prim::HoldA {
            self.holda(dir, t);
        }
        if p == Prim::PmAck {
            self.d[i].pmack_run += 1;
        }
    }

    fn holda(&mut self, dir: Dir, t: Ps) {
        let o = 1 - di(dir);
        if let Some(t0) = self.d[o].hold_open.take() {
            let limit = u64::from(self.d[di(dir)].speed.hold_latency()) * self.dword_ps(di(dir));
            if t > t0 + lim("hold_latency", limit as i64) as Ps {
                self.report(Rule::HoldaLatency, t0, format!("HOLDAP after {} ps", t - t0));
            }
        }
    }

    fn end_pmack(&mut self, dir: Dir, t: Ps) {
        let i = di(dir);
        let n = self.d[i].pmack_run;
        self.d[i].pmack_run_open = false;
        // the CONTP junk counts as the repeated primitive: a run is the PMACKP Dwords of the wire; count what the checker saw
        if n < lim("pmack_min", 4) as u32 || n > lim("pmack_max", 16) as u32 {
            self.report(Rule::PmAckCount, t, format!("{dir:?} {n} PMACKP primitives"));
        }
        // both ends go quiet: Partial / Slumber
        let slumber = self.cx.pm_kind.unwrap_or(false);
        self.cx.pm_state = Some((slumber, t));
    }

    fn end_frame(&mut self, dir: Dir, t: Ps) {
        let i = di(dir);
        let fr = std::mem::take(&mut self.d[i].frame);
        self.d[i].ph = Ph::AfterEof;
        self.frames += 1;
        // a HOLDP that the sender no longer answers because its frame is over (LT7, LT8 do not send HOLDAP)
        self.d[0].hold_open = None;
        self.d[1].hold_open = None;
        let n = fr.len();
        if n > lim("frame_len", 2064) as usize {
            self.report(Rule::FrameLength, t, format!("{dir:?} frame of {n} Dwords"));
        }
        if n < 2 {
            self.report(Rule::FrameShape, t, format!("{dir:?} frame of {n} Dword(s)"));
            self.d[i].crc_good = false;
            return;
        }
        let crc = crc_fis(&fr[..n - 1]);
        let ok = crc == fr[n - 1];
        self.d[i].crc_good = ok;
        if !ok {
            self.bad_crc_frames += 1;
            if !self.cfg.inject_crc {
                self.report(Rule::FrameCrc, t, format!("{dir:?} CRC {:08X}, expected {:08X}", fr[n - 1], crc));
            }
            // a Data FIS of the host with a CRC error is answered by an error status of the device (10.5.3)
            if dir == Dir::H2D && fr[0] as u8 == T_DATA {
                self.cx.crc_bad_h2d_data = true;
            }
            return;
        }
        self.on_fis(dir, t, &fr[..n - 1]);
    }

    /// End of a run (no more events): deadlines that never saw their answer.
    pub fn finish(&mut self, t: Ps) {
        self.max_t = self.max_t.max(t);
        for i in 0..2 {
            self.close_signal(i, t + IDLE_AFTER_RESET);
            if self.d[i].pmack_run_open {
                let dir = if i == 0 { Dir::H2D } else { Dir::D2H };
                self.end_pmack(dir, t);
            }
        }
        if let (Some(dl), true) = (self.cominit_deadline, self.cfg.device_present) {
            if t > dl {
                self.report(Rule::ComInitResponse, dl, "no COMINIT within 10 ms of the COMRESET".to_string());
            }
        }
        if let (Some(due), true, true) = (self.ds.due, self.ds.expect_cominit, self.cfg.device_present) {
            if t > due {
                self.report(Rule::DevslpExit, due, "no COMINIT within DETO of the DEVSLP negation".to_string());
            }
        }
        self.deadlines(t + 1_000_000_000);
    }
}

impl D {
    fn tx_is_link(&self) -> bool {
        matches!(self.tx, Tx::Link(_))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// FIS level
// ---------------------------------------------------------------------------------------------------------------------------------

fn pio_in_command(c: u8) -> bool {
    matches!(c, op::IDENTIFY | op::IDENTIFY_PACKET | op::READ_SECTORS_EXT | op::READ_LOG_EXT)
}

fn non_data_command(c: u8) -> bool {
    matches!(c, op::FLUSH_CACHE_EXT | op::SET_FEATURES | op::EXEC_DIAG | op::DEVICE_RESET | op::NOP)
}

impl Checker {
    fn on_fis(&mut self, dir: Dir, t: Ps, f: &[u32]) {
        for iss in check(f, dir) {
            let r = match iss {
                Issue::UnknownType(_) => Rule::FisTypeDefined,
                Issue::Length { .. } => Rule::FisLength,
                Issue::ReservedNonZero => Rule::ReservedZero,
                Issue::WrongDirection(_) => Rule::FisDirection,
                Issue::PmPort => Rule::PmPortZero,
                Issue::DmaSetupAlign => Rule::DmaSetupAlign,
                Issue::BistMode => Rule::BistModes,
                Issue::DataLength => Rule::DataFisSize,
            };
            self.report(r, t, format!("{dir:?} FIS {:02X}: {iss:?}", f[0] as u8));
        }
        let Some(fis) = Fis::parse(f) else { return };
        // the receiver ignores reserved fields (10.5.4) but rejects every other layout defect: no context follows from those
        if check(f, dir).iter().any(|x| *x != Issue::ReservedNonZero) {
            return;
        }
        // 10.5.9.5: nothing but data between a DMA Setup and the end of its transfer count
        // a frame the host had started before the DMA Setup ended is in flight and not held against it
        let sof = self.d[di(dir)].t_sof;
        if dir == Dir::H2D && self.cx.fpdma_left > 0 && !self.cx.ncq_err && !matches!(fis, Fis::Data { .. }) && sof > self.cx.fpdma_t {
            self.report(Rule::FpdmaAtomic, t, format!("host FIS {:02X} (SOFP at {sof} ps) during a first-party DMA data phase ({} bytes left of the setup at {} ps)", f[0] as u8, self.cx.fpdma_left, self.cx.fpdma_t));
        }
        match (dir, fis) {
            (Dir::H2D, Fis::RegH2D(r)) => self.on_reg_h2d(t, r),
            (Dir::H2D, Fis::Data { data, .. }) => self.on_data_h2d(t, &data),
            (Dir::D2H, Fis::RegD2H(r)) => self.on_reg_d2h(t, r),
            (Dir::D2H, Fis::PioSetup(p)) => self.on_pio_setup(t, p),
            (Dir::D2H, Fis::DmaActivate { .. }) => {
                if self.cx.ncq_ack_pending {
                    self.cx.ncq_ack_pending = false;
                }
                self.cx.h2d_ok.push(None);
            }
            (_, Fis::DmaSetup(d)) => self.on_dma_setup(t, d),
            (Dir::D2H, Fis::Sdb(s)) => self.on_sdb(t, s),
            (Dir::D2H, Fis::Data { data, .. }) => self.on_data_d2h(t, &data),
            _ => {}
        }
    }

    fn on_reg_h2d(&mut self, t: Ps, r: RegH2D) {
        if !r.c {
            // Device Control register write: SRST
            if r.control & 0x04 != 0 {
                self.cx.srst = 1;
                self.cx.shadow_busy = true;
                self.cx.sig_expected = false;
                self.cx.sig_seen = false;
                self.cx.cmd = None;
                self.cx.ncq = 0;
                self.cx.fpdma_left = 0;
                self.cx.ncq_err = false;
                self.cx.ncq_ack_pending = false;
                self.cx.h2d_ok.clear();
                self.cx.pio_in_expect = None;
                self.cx.crc_bad_h2d_data = false;
            } else if self.cx.srst == 1 {
                self.cx.srst = 2;
                self.cx.sig_expected = true;
            }
            return;
        }
        if self.cx.shadow_busy && r.command != op::DEVICE_RESET && !self.cx.sig_expected {
            self.report(Rule::CommandWhileBusy, t, format!("command {:02X} while BSY / DRQ is set", r.command));
        }
        if self.cx.ncq_err && !matches!(r.command, op::READ_LOG_EXT | op::READ_LOG_DMA_EXT) {
            self.report(Rule::NcqErrorFlow, t, format!("command {:02X} before the NCQ error log was read", r.command));
        }
        if matches!(r.command, op::READ_LOG_EXT | op::READ_LOG_DMA_EXT) {
            self.cx.ncq_err = false;
        }
        match r.command {
            op::READ_FPDMA | op::WRITE_FPDMA => {
                let tag = ((r.count & 0xFF) >> 3) as u32;
                if tag >= lim("ncq_depth", i64::from(self.cx.depth)) as u32 || self.cx.ncq >> tag & 1 == 1 {
                    self.report(Rule::NcqTag, t, format!("TAG {tag}, outstanding {:08X}", self.cx.ncq));
                }
                self.cx.ncq |= 1 << (tag & 31);
                if r.command == op::WRITE_FPDMA {
                    self.cx.ncq_write |= 1 << (tag & 31);
                } else {
                    self.cx.ncq_write &= !(1 << (tag & 31));
                }
                self.cx.ncq_ack_pending = true;
                self.cx.shadow_busy = true;
            }
            c => {
                if c == op::SET_FEATURES {
                    let f = r.features & 0xFF;
                    let code = r.count & 0xFF;
                    if (f == 0x10 || f == 0x90) && !(1..=0x0A).contains(&(code as i64 + lim("setfeat_zero", 0))) {
                        self.report(Rule::SetFeaturesCode, t, format!("SET FEATURES {f:02X} Count {code:02X}"));
                    }
                    if (f == 0x10 || f == 0x90) && code == 9 {
                        self.ds_pending = Some(f == 0x10);
                    }
                    if f == 0x10 || f == 0x90 {
                        match code {
                            2 => self.cx.feat_auto = f == 0x10,
                            1 => self.cx.feat_nz = f == 0x10,
                            _ => {}
                        }
                    }
                }
                let blocks = match c {
                    op::IDENTIFY | op::IDENTIFY_PACKET => 1,
                    op::READ_SECTORS_EXT | op::WRITE_SECTORS_EXT => {
                        if r.count == 0 {
                            65536
                        } else {
                            u32::from(r.count)
                        }
                    }
                    op::READ_LOG_EXT => u32::from(r.count.max(1)),
                    _ => 0,
                };
                self.cx.cmd = Some(CmdCx { command: c, blocks_left: blocks, first_block: true, packet_setup: c == op::PACKET });
                self.cx.shadow_busy = true;
                self.cx.ident_pending = matches!(c, op::IDENTIFY | op::IDENTIFY_PACKET);
            }
        }
    }

    fn on_reg_d2h(&mut self, t: Ps, r: RegD2H) {
        if self.cx.srst == 1 {
            self.report(Rule::SoftResetFlow, t, "Register FIS while SRST is asserted".to_string());
            return;
        }
        if self.cx.sig_expected {
            self.cx.sig_expected = false;
            self.cx.sig_seen = true;
            self.cx.shadow_busy = false;
            self.cx.srst = 0;
            self.check_signature(t, &r);
            return;
        }
        if self.cx.crc_bad_h2d_data {
            self.cx.crc_bad_h2d_data = false;
            if r.status & st::ERR == 0 || r.status & (st::BSY | st::DRQ) != 0 || r.error & 0x04 == 0 {
                self.report(Rule::CrcErrorStatus, t, format!("status {:02X} error {:02X} after a Data FIS CRC error", r.status, r.error));
            }
            self.cx.shadow_busy = false;
            self.cx.cmd = None;
            self.cx.h2d_ok.clear();
            return;
        }
        if self.cx.ncq_ack_pending {
            self.cx.ncq_ack_pending = false;
            if r.status & st::ERR != 0 {
                // DFPDMAQ12: the queue is dropped
                self.cx.ncq = 0;
                self.cx.ncq_err = true;
                self.cx.shadow_busy = false;
                return;
            }
            if r.status & (st::BSY | st::DRQ) != 0 || r.i {
                self.report(Rule::NcqIssueAck, t, format!("status {:02X} I {}", r.status, r.i));
            }
            self.cx.shadow_busy = r.status & (st::BSY | st::DRQ) != 0;
            return;
        }
        let Some(cmd) = self.cx.cmd else { return };
        let done = r.status & (st::BSY | st::DRQ) == 0;
        if !done {
            return;
        }
        let bad = !r.i;
        match cmd.command {
            c if non_data_command(c) => {
                if bad && r.status & st::ERR == 0 || (bad && c != op::EXEC_DIAG) {
                    self.report(Rule::NonDataStatus, t, format!("I {} status {:02X}", r.i, r.status));
                }
                if c == op::EXEC_DIAG {
                    self.check_signature(t, &r);
                }
                if c == op::SET_FEATURES {
                    if let Some(on) = self.ds_pending.take() {
                        if r.status & st::ERR == 0 {
                            if self.ds_sup == Some(false) {
                                self.report(Rule::DevsleepUnsupportedAbort, t, "SET FEATURES (Device Sleep) completed, word 78 bit 8 is clear".to_string());
                            }
                            self.ds_enabled = on;
                        }
                    }
                }
            }
            op::READ_DMA_EXT => {
                if bad {
                    self.report(Rule::DmaInStatus, t, format!("I {} status {:02X}", r.i, r.status));
                }
            }
            op::WRITE_DMA_EXT => {
                if bad {
                    self.report(Rule::DmaOutStatus, t, format!("I {} status {:02X}", r.i, r.status));
                }
            }
            op::WRITE_SECTORS_EXT => {
                if bad {
                    self.report(Rule::PioOutSequence, t, format!("final Register FIS with I {}", r.i));
                }
            }
            _ => {}
        }
        self.cx.cmd = None;
        self.cx.shadow_busy = false;
        self.cx.h2d_ok.clear();
        self.cx.pio_in_expect = None;
    }

    fn check_signature(&mut self, t: Ps, r: &RegD2H) {
        let lba = r.lba & 0xFF_FFFF;
        let good_lba = lba == 0x01 || lba == 0xEB_1401;
        if r.count != 1 || !good_lba || r.error != 1 || r.status & 0x8F != 0 {
            self.report(Rule::Signature, t, format!("count {:04X} lba {:06X} error {:02X} status {:02X}", r.count, lba, r.error, r.status));
        }
    }

    fn on_pio_setup(&mut self, t: Ps, p: PioSetup) {
        if p.d {
            // the PIO Setup itself is the context of the Data FIS that follows
            self.cx.pio_in_expect = Some(u32::from(p.transfer_count));
        }
        let Some(mut cmd) = self.cx.cmd else { return };
        if p.d {
            if cmd.command == op::PACKET && cmd.packet_setup {
                // the first PIO Setup of PACKET carries the command packet to the device (11.12)
                self.report(Rule::PacketSequence, t, "first PIO Setup of PACKET has D = 1".to_string());
                cmd.packet_setup = false;
                self.cx.cmd = Some(cmd);
            } else if pio_in_command(cmd.command) || cmd.command == op::PACKET {
                let last = cmd.blocks_left <= 1;
                let e_ok = if cmd.command == op::PACKET || last { p.e_status & (st::BSY | st::DRQ) == 0 } else { p.e_status & st::BSY != 0 && p.e_status & st::DRQ == 0 };
                if !p.i || p.status & st::DRQ == 0 || p.status & st::BSY != 0 || !e_ok {
                    self.report(Rule::PioInSequence, t, format!("status {:02X} e_status {:02X} I {}", p.status, p.e_status, p.i));
                }
                cmd.blocks_left = cmd.blocks_left.saturating_sub(1);
                self.cx.cmd = Some(cmd);
                // the command is over at the last block
                self.cx.pio_final = p.e_status & (st::BSY | st::DRQ) == 0 && cmd.blocks_left == 0;
            }
        } else {
            if cmd.command == op::PACKET && cmd.packet_setup {
                if p.transfer_count != 12 && p.transfer_count != 16 {
                    self.report(Rule::PacketSequence, t, format!("packet transfer count {}", p.transfer_count));
                }
                cmd.packet_setup = false;
                self.cx.cmd = Some(cmd);
            } else if cmd.command == op::WRITE_SECTORS_EXT {
                let bad = p.status & st::DRQ == 0 || p.status & st::BSY != 0 || p.e_status & st::BSY == 0 || p.e_status & st::DRQ != 0 || p.i == cmd.first_block;
                if bad {
                    self.report(Rule::PioOutSequence, t, format!("status {:02X} e_status {:02X} I {}", p.status, p.e_status, p.i));
                }
                cmd.first_block = false;
                self.cx.cmd = Some(cmd);
            }
            self.cx.h2d_ok.push(Some(u32::from(p.transfer_count)));
        }
    }

    fn on_dma_setup(&mut self, t: Ps, d: DmaSetup) {
        if self.cx.ncq_ack_pending {
            // the data phase started without the acknowledging Register FIS (DFPDMAQ2)
            self.cx.ncq_ack_pending = false;
            self.report(Rule::NcqIssueAck, t, "DMA Setup before the acknowledgement of the queued command".to_string());
            self.cx.shadow_busy = false;
        }
        let tag = (d.buf_id & 31) as u32;
        let write = self.cx.ncq_write >> tag & 1 == 1;
        if d.buf_id > 31 || self.cx.ncq >> tag & 1 == 0 || d.d == write || d.i {
            self.report(Rule::NcqSetup, t, format!("buffer {:X} D {} I {}", d.buf_id, d.d, d.i));
        }
        if d.d && d.a {
            self.report(Rule::NcqReadAutoActivate, t, format!("buffer {:X}: A set on a device to host transfer", d.buf_id));
        }
        if d.count == 0 {
            self.report(Rule::NcqSetupCount, t, format!("buffer {:X}: DMA Transfer Count 0", d.buf_id));
        }
        if d.a && !self.cx.feat_auto {
            self.report(Rule::AutoActivateEnabled, t, "A bit set without SET FEATURES 02h".to_string());
        }
        if d.offset != 0 && !self.cx.feat_nz {
            self.report(Rule::NonZeroOffset, t, format!("offset {:X} without SET FEATURES 01h", d.offset));
        }
        self.cx.fpdma_left = i64::from(d.count);
        self.cx.fpdma_t = t;
        self.cx.fpdma_dev_to_host = d.d;
        if !d.d && d.a {
            self.cx.h2d_ok.push(None);
        }
    }

    fn on_sdb(&mut self, t: Ps, s: Sdb) {
        if self.cx.ncq_ack_pending {
            self.cx.ncq_ack_pending = false;
            self.report(Rule::NcqIssueAck, t, "status before the acknowledgement of the queued command".to_string());
            self.cx.shadow_busy = false;
        }
        let err = s.status_lo & 1 != 0;
        if err {
            self.cx.ncq_err = true;
            self.cx.ncq = 0;
            self.cx.fpdma_left = 0;
            self.cx.shadow_busy = false;
            return;
        }
        if (s.act != 0 && !s.i) || s.act & !self.cx.ncq != 0 {
            self.report(Rule::NcqStatus, t, format!("I {} ACT {:08X} outstanding {:08X}", s.i, s.act, self.cx.ncq));
        }
        self.cx.ncq &= !s.act;
        self.cx.fpdma_left = 0;
    }

    fn on_data_h2d(&mut self, t: Ps, data: &[u32]) {
        let bytes = (data.len() * 4) as i64;
        if self.cx.fpdma_left > 0 {
            self.cx.fpdma_left -= bytes;
        }
        match self.cx.h2d_ok.first().copied() {
            None => self.report(Rule::DataContext, t, "host Data FIS without a PIO Setup / DMA Activate / DMA Setup".to_string()),
            Some(n) => {
                self.cx.h2d_ok.remove(0);
                if let Some(n) = n {
                    if n as i64 != bytes {
                        self.report(Rule::PioDataCount, t, format!("Data FIS of {bytes} bytes after a PIO Setup of {n}"));
                    }
                }
            }
        }
    }

    fn on_data_d2h(&mut self, t: Ps, data: &[u32]) {
        let bytes = (data.len() * 4) as i64;
        if let Some(n) = self.cx.pio_in_expect.take() {
            if n as i64 != bytes {
                self.report(Rule::PioDataCount, t, format!("Data FIS of {bytes} bytes after a PIO Setup of {n}"));
            }
            if self.cx.ident_pending {
                self.cx.ident_pending = false;
                self.check_identify(t, data);
            }
            if self.cx.pio_final {
                // the end status of the last PIO Setup ends the command (11.8 DPIOI2:1)
                self.cx.pio_final = false;
                self.cx.cmd = None;
                self.cx.shadow_busy = false;
            }
            return;
        }
        if self.cx.fpdma_left > 0 && self.cx.fpdma_dev_to_host {
            self.cx.fpdma_left -= bytes;
            return;
        }
        if matches!(self.cx.cmd, Some(CmdCx { command: op::READ_DMA_EXT, .. })) {
            return;
        }
        self.report(Rule::DataContext, t, "device Data FIS without a PIO Setup / DMA Setup / DMA command".to_string());
    }

    fn check_identify(&mut self, t: Ps, d: &[u32]) {
        if d.len() < 128 {
            return;
        }
        let w = |i: usize| -> u16 { (d[i / 2] >> (16 * (i % 2))) as u16 };
        let w76 = w(76);
        if w76 != 0 && w76 != 0xFFFF {
            if w76 & 1 != 0 || w76 & 0xE == 0 || w(77) & 1 != 0 || w(78) & 1 != 0 || w(79) & 1 != 0 {
                self.report(Rule::IdSataCaps, t, format!("words 76 {:04X} 77 {:04X} 78 {:04X} 79 {:04X}", w76, w(77), w(78), w(79)));
            }
            if w(75) > 31 {
                self.report(Rule::IdQueueDepth, t, format!("word 75 {}", w(75)));
            }
            self.cx.depth = u32::from(w(75).min(31)) + 1;
            if w(222) >> 12 != 1 {
                self.report(Rule::IdMajorRev, t, format!("word 222 {:04X}", w(222)));
            }
            if w(88) & 0x3F != 0x3F {
                self.report(Rule::IdUdma, t, format!("word 88 {:04X}", w(88)));
            }
            if w(93) != 0 {
                self.report(Rule::IdHwConfig, t, format!("word 93 {:04X}", w(93)));
            }
            if w(79) & 0x0FFE & !w(78) != 0 {
                self.report(Rule::IdEnabledSubset, t, format!("word 79 {:04X} word 78 {:04X}", w(79), w(78)));
            }
            self.ds_sup = Some(w(78) >> 8 & 1 != 0);
            self.ds_red = Some(w(77) >> 7 & 1 != 0);
            if w(79) >> 8 & 1 != u16::from(self.ds_enabled) {
                self.report(Rule::DevsleepEnabledWord, t, format!("word 79 {:04X}, Device Sleep enabled by SET FEATURES: {}", w(79), self.ds_enabled));
            }
            if w(77) >> 7 & 1 != 0 && w(78) >> 8 & 1 == 0 {
                self.report(Rule::DevsleepReducedNeedsSupport, t, format!("word 77 {:04X} word 78 {:04X}", w(77), w(78)));
            }
            if let Some(s) = self.cx.neg_speed {
                if (w(77) >> 1) & 7 != s as u16 {
                    self.report(Rule::IdSpeed, t, format!("word 77 {:04X}, negotiated {:?}", w(77), s));
                }
            }
        }
    }
}
