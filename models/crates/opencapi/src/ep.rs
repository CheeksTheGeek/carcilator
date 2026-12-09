// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One end of a link: the host DL or the device DLX (the two behave alike at this level; `Cfg::host` selects the side of the version interoperability table and the
//! deskew defaults). The endpoint trains (DL 2.0 2.1 .. 2.4), sends and receives TL frames with sequence numbers, ACK counts and a replay buffer (3 .. 6, 9),
//! answers CRC errors with NACK replay sequences, replays on a NACK and retrains when forward progress stops.
//!
//! Interface: `tx(t)` returns the beat the transmitter sends at time `t` and how long it lasts; `rx(t, beat)` takes the beat the remote transmitter sent at the same
//! instant (it is acted on at the next `tx`). TL frames go in with `submit` and come out of `poll`.
//!
//! Fault knobs (`Fault`) each break exactly one `OC-DL-*` rule once, after time `after` (a few are continuous); `tests/faults.rs` shows the checker catches each with
//! exactly its own rule.

use crate::flit::*;
use crate::pm::{Pm, PmCfg};
use crate::train::*;
use periph::{Ps, US};
use std::collections::VecDeque;

/// One TL frame: a control flit (56 bytes of TL command / response content, the TL template and the bad data flit bits for the data flits that PRECEDE it) and the
/// 0 .. 8 data flits that follow it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TlFrame {
    pub tmpl: u8,
    pub ctl: Vec<u8>,
    pub bad: u8,
    pub data: Vec<[u8; 64]>,
}

impl TlFrame {
    pub fn nop() -> TlFrame {
        TlFrame { tmpl: 0, ctl: vec![0; 56], bad: 0, data: vec![] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    Crc,
    RunLen,
    Frame,
    Stall,
    ShortFlit,
    ShortPrefix,
    ReplayMin,
    ReplayLast,
    ReplayStartSeq,
    PrevRunLen,
    AckOver,
    AckLate,
    AckSeq,
    ReplayData,
    NackStart,
    NackSpurious,
    ReplayAnswer,
    FwdProgress,
    BufFull,
    TrOrder,
    PatB,
    PatTime,
    Sync,
    TsFormat,
    Deskew,
    DeskewFields,
    Ts1Exit,
    Ts2Exit,
    Ts3Exit,
    GoodLane,
    Version,
    PmCode,
    PmSeq,
    Recal,
    /// the dead cycles after a switch message are skipped (OC-DL-41)
    PmDead,
    /// the device starts a width change by itself (OC-DL-42)
    PmInit,
    /// the device does not answer the host's width change message (OC-DL-43)
    PmEcho,
    /// the host starts two recalibrations in a row with the same Recal Info (OC-DL-44)
    RecalSeq,
    /// the host sends the wrong idle Recal Info for the lane (OC-DL-45)
    RecalLane,
    /// the host starts a recalibration while a wake procedure runs (OC-DL-46)
    PmRecalExcl,
}

#[derive(Clone, Debug)]
pub struct Cfg {
    pub cat: Cat,
    pub version: u8,
    pub host: bool,
    pub short_idle: bool,
    /// replay buffer depth in flits (Table 9-1: 128 flits minimum for the sizing example)
    pub buf_depth: usize,
    pub t_a: Ps,
    pub t_b: Ps,
    /// forward progress time (programmable, defined here)
    pub fp_timeout: Ps,
    /// flits of a NACK replay sequence and of the initial replay sequence (at least 9)
    pub nack_flits: u8,
    pub init_flits: u8,
    pub b_repeat: u8,
    pub x4ol: bool,
    /// extra delay of the NackStart knob, ACK hold of the AckLate knob
    pub knob_delay: Ps,
    /// power management (DL 3.1): lane power-up time, lane recalibration time, recalibration period of the host (`None`: no recalibration)
    pub pm_enabled: bool,
    pub pm_wake: Ps,
    pub recal_cal: Ps,
    pub recal_period: Option<Ps>,
}

impl Cfg {
    pub fn new(cat: Cat, host: bool) -> Cfg {
        Cfg {
            cat,
            version: match cat {
                Cat::Dl30 => 0,
                Cat::Dl31 => 9,
                Cat::Dl40 => 4,
            },
            host,
            short_idle: false,
            buf_depth: 128,
            t_a: US,
            t_b: US,
            fp_timeout: 50 * US,
            nack_flits: 9,
            init_flits: 9,
            b_repeat: 32,
            x4ol: false,
            knob_delay: 40 * SLOT_PS,
            pm_enabled: false,
            pm_wake: 400 * SLOT_PS,
            recal_cal: 100 * SLOT_PS,
            recal_period: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Off,
    A,
    B,
    Sync,
    T1,
    T2,
    T3,
    Run,
}

struct Rs {
    nack: bool,
    left: u8,
    lead: bool,
    pre: u8,
    init: bool,
    total: u8,
}

#[derive(Clone, Copy)]
struct Ent {
    f: Flit,
    /// run length when the entry is a control flit
    rl: Option<u8>,
}

struct Cur {
    fr: TlFrame,
    sent: usize,
}

pub struct Ep {
    pub cfg: Cfg,
    pub knob: Fault,
    pub after: Ps,
    fired: bool,
    st: St,
    // training receive state
    rx_a_since: Option<Ps>,
    rx_b_since: Option<Ps>,
    rx_sync: bool,
    rx_blocks: bool,
    rx_desk_run: u32,
    rx_desk_last: Option<[u8; 3]>,
    rx_ts2: u32,
    rx_ts3: u32,
    rx_data: bool,
    peer: Option<Desk>,
    blk: u32,
    ph_blocks: u32,
    /// flits that arrived while this end was still in TS3 (the remote left training first): processed on entering the run state
    early_rx: VecDeque<(Ps, Flit)>,
    // transmit
    queue: VecDeque<TlFrame>,
    cur: Option<Cur>,
    buf: VecDeque<Ent>,
    tx_count: u64,
    ack_ptr: u64,
    ack_rl: u8,
    ack_defer: u64,
    replay_from: u64,
    replay_rl: u8,
    replay_ptr: Option<usize>,
    rs: Option<Rs>,
    tx_acc: Vec<Flit>,
    tx_rem: u8,
    stall_next: bool,
    next_short: bool,
    last_progress: Ps,
    // receive
    rx_pending: bool,
    rx_run: u8,
    rx_prev_nack: bool,
    rx_rem: u8,
    rx_acc: Vec<Flit>,
    rx_cur: u64,
    rx_count: u64,
    owed: VecDeque<u64>,
    need_nack: Option<Ps>,
    replay_req: bool,
    pend: Option<TlFrame>,
    pend_t: Ps,
    out: VecDeque<TlFrame>,
    /// every TL frame delivered by `poll`, with the start time of its control flit (the first reception; replays are not listed)
    pub got: Vec<(Ps, TlFrame)>,
    pending_since: Ps,
    // power management / recalibration messages carried in idle and replay flits
    pub pm: u8,
    pub recal: u8,
    /// the power management / recalibration procedures (DL 3.1, `pm.rs`); they drive `pm` and `recal` when enabled
    pub pmf: Pm,
    /// every TL frame at its first transmission: start time of its control flit (replays are not listed)
    pub sent: Vec<(Ps, TlFrame)>,
    /// statistics
    pub n_replays: u32,
    pub n_nacks: u32,
    pub n_retrains: u32,
    ack_hold_until: Ps,
    nack_delay_until: Option<Ps>,
}

impl Ep {
    pub fn new(cfg: Cfg) -> Ep {
        let pmf = Pm::new(PmCfg { host: cfg.host, enabled: cfg.pm_enabled && cfg.cat == Cat::Dl31, wake: cfg.pm_wake, cal: cfg.recal_cal, period: cfg.recal_period, x4ol: cfg.x4ol });
        Ep {
            pmf,
            cfg,
            knob: Fault::None,
            after: 0,
            fired: false,
            st: St::Off,
            rx_a_since: None,
            rx_b_since: None,
            rx_sync: false,
            rx_blocks: false,
            rx_desk_run: 0,
            rx_desk_last: None,
            rx_ts2: 0,
            rx_ts3: 0,
            rx_data: false,
            peer: None,
            blk: 0,
            ph_blocks: 0,
            early_rx: VecDeque::new(),
            queue: VecDeque::new(),
            cur: None,
            buf: VecDeque::new(),
            tx_count: 0,
            ack_ptr: 0,
            ack_rl: 0,
            ack_defer: 0,
            replay_from: 0,
            replay_rl: 0,
            replay_ptr: None,
            rs: None,
            tx_acc: vec![],
            tx_rem: 0,
            stall_next: false,
            next_short: false,
            last_progress: 0,
            rx_pending: false,
            rx_run: 0,
            rx_prev_nack: false,
            rx_rem: 0,
            rx_acc: vec![],
            rx_cur: 0,
            rx_count: 0,
            owed: VecDeque::new(),
            need_nack: None,
            replay_req: false,
            pend: None,
            pend_t: 0,
            out: VecDeque::new(),
            got: vec![],
            pending_since: 0,
            pm: 0,
            recal: 0,
            sent: vec![],
            n_replays: 0,
            n_nacks: 0,
            n_retrains: 0,
            ack_hold_until: 0,
            nack_delay_until: None,
        }
    }

    pub fn with_knob(mut self, f: Fault, after: Ps) -> Ep {
        self.knob = f;
        self.after = after;
        self
    }

    /// Release the transmitter from reset (the OCDE signal): it starts sending pattern A.
    pub fn enable(&mut self) {
        if self.st == St::Off {
            self.st = St::A;
        }
    }

    pub fn is_run(&self) -> bool {
        self.st == St::Run
    }

    pub fn submit(&mut self, f: TlFrame) {
        assert!(f.data.len() <= 8 && f.ctl.len() == 56);
        self.queue.push_back(f);
    }

    pub fn poll(&mut self) -> Option<TlFrame> {
        self.out.pop_front()
    }

    /// A one-line dump of the transmit / receive state (for debugging).
    pub fn state(&self) -> String {
        format!(
            "st {:?} rx[pending {} run {} rem {} acc {} cur {} count {} owed {:?} nack {:?} req {}] tx[rem {} acc {} ptr {:?} rs {} ack_ptr {} count {} defer {} buf {} stall {}]",
            self.st,
            self.rx_pending,
            self.rx_run,
            self.rx_rem,
            self.rx_acc.len(),
            self.rx_cur,
            self.rx_count,
            self.owed,
            self.need_nack,
            self.replay_req,
            self.tx_rem,
            self.tx_acc.len(),
            self.replay_ptr,
            self.rs.is_some(),
            self.ack_ptr,
            self.tx_count,
            self.ack_defer,
            self.buf.len(),
            self.stall_next
        )
    }

    pub fn acked(&self) -> u64 {
        self.ack_ptr + self.ack_defer
    }

    pub fn queued(&self) -> usize {
        self.queue.len() + self.cur.as_ref().map_or(0, |_| 1)
    }

    /// TL flits sent and not yet acknowledged
    pub fn unacked(&self) -> usize {
        self.buf.len()
    }

    /// Force a retrain (a TL or software request, or an unexpected event).
    pub fn force_retrain(&mut self, t: Ps) {
        self.retrain(t);
    }

    fn knob_now(&mut self, f: Fault, t: Ps) -> bool {
        // one-shot knobs
        if self.knob == f && t >= self.after && !self.fired {
            self.fired = true;
            return true;
        }
        false
    }

    fn knob_on(&self, f: Fault, t: Ps) -> bool {
        self.knob == f && t >= self.after
    }

    // ---------------------------------------------------------------- receive

    pub fn rx(&mut self, t: Ps, beat: &Beat) {
        match beat {
            Beat::Zeros => {}
            Beat::A => {
                self.rx_a_since.get_or_insert(t);
            }
            Beat::B(_) => {
                self.rx_b_since.get_or_insert(t);
            }
            Beat::Sync => self.rx_sync = true,
            Beat::Block(w) => {
                self.rx_blocks = true;
                // control blocks while running mean the remote retrains (7.1 step 11); the model reacts to TS1, so the last TS2 / TS3 / deskew blocks still in flight
                // when this end left training do not count
                if matches!(self.st, St::Run) && classify(*w) == Blk::Ts1 {
                    self.retrain(t);
                }
                match classify(*w) {
                    Blk::Deskew(b) => {
                        if self.rx_desk_last == Some(b) {
                            self.rx_desk_run += 1;
                        } else {
                            self.rx_desk_run = 1;
                            self.rx_desk_last = Some(b);
                        }
                        self.peer = Some(Desk::from_bytes(self.cfg.cat, b));
                    }
                    Blk::Ts1 => {
                        self.rx_ts2 = 0;
                        self.rx_ts3 = 0;
                    }
                    Blk::Ts2(_) => self.rx_ts2 += 1,
                    Blk::Ts3(_) => self.rx_ts3 += 1,
                    Blk::Bad => {}
                }
            }
            Beat::Flit(f) => {
                if self.st == St::Run {
                    // dead cycles of the remote (DL 2.0 7.2): the receiver ignores them
                    if self.pmf.cfg.enabled && t >= self.pmf.rx_dead_from && t < self.pmf.rx_dead_until && f.len as usize == FLIT {
                        return;
                    }
                    self.rx_flit(t, f);
                } else {
                    self.rx_data = true;
                    if self.st == St::T3 && self.early_rx.len() < 32 {
                        self.early_rx.push_back((t, *f));
                    }
                }
            }
        }
    }

    /// Replay in progress (the sequence or the resent flits): the acknowledge pointer the sequence announced stays put, acknowledgements wait.
    fn replaying(&self) -> bool {
        self.replay_ptr.is_some() || self.rs.as_ref().is_some_and(|r| !r.nack)
    }

    fn apply_ack_count(&mut self, t: Ps, k: u64) {
        let k = k.min(self.buf.len() as u64 - self.ack_defer);
        if k == 0 {
            return;
        }
        self.last_progress = t;
        self.ack_defer += k;
        if !self.replaying() {
            self.flush_acks();
        }
    }

    fn flush_acks(&mut self) {
        for _ in 0..self.ack_defer {
            let e = self.buf.pop_front().unwrap();
            if let Some(rl) = e.rl {
                self.ack_rl = rl;
            }
            self.ack_ptr += 1;
        }
        self.ack_defer = 0;
    }

    fn apply_ack_seq(&mut self, t: Ps, ack_seq: u64) {
        let m = self.cfg.cat.seq_mask();
        let target = if self.cfg.cat == Cat::Dl31 { ack_seq } else { (ack_seq + 1) & m };
        let delta = target.wrapping_sub(self.ack_ptr + self.ack_defer) & m;
        if delta as usize <= self.buf.len() - self.ack_defer as usize {
            self.apply_ack_count(t, delta);
        }
    }

    fn rx_flit(&mut self, t: Ps, f: &Flit) {
        let cat = self.cfg.cat;
        let kind = f.kind();
        if self.pmf.cfg.enabled && matches!(kind, Kind::Idle | Kind::Replay) && f.crc_ok(&[]) {
            let m = if kind == Kind::Replay { f.replay_pm() } else { f.fields(cat).pm };
            self.pmf.on_rx(t, m, f.fields(cat).recal);
        }
        // replay flit with good CRC (Figure 6-1, first decision)
        if kind == Kind::Replay && f.crc_ok(&[]) {
            let d = f.fields(cat);
            self.apply_ack_seq(t, f.replay_ack(cat));
            if d.nack {
                self.n_nacks += 1;
                // one request per NACK sequence: only its first flit asks for the replay
                if self.knob != Fault::ReplayAnswer && !self.rx_prev_nack {
                    self.replay_req = true;
                }
            }
            self.rx_prev_nack = d.nack;
            let mut update = !self.rx_pending;
            if self.rx_pending {
                if d.nack {
                    self.rx_run = 0;
                } else {
                    self.rx_run += 1;
                    if self.rx_run as u32 >= N_REPLAY {
                        self.rx_pending = false;
                        self.need_nack = None;
                        update = true;
                    }
                }
            }
            if update {
                let m = cat.seq_mask();
                let start = f.replay_start(cat);
                let d16 = start.wrapping_sub(self.rx_count) & m;
                self.rx_cur = if d16 > m / 2 { self.rx_count.wrapping_sub(m + 1 - d16) } else { self.rx_count + d16 };
                self.rx_rem = d.srl.min(8);
                self.rx_acc.clear();
            }
            return;
        }
        self.rx_prev_nack = false;
        if self.rx_pending {
            self.rx_run = 0;
            return;
        }
        if self.rx_rem > 0 {
            self.rx_acc.push(*f);
            self.rx_rem -= 1;
            return;
        }
        let prior: &[Flit] = if matches!(kind, Kind::Ctl(_)) { &self.rx_acc } else { &[] };
        if !f.crc_ok(prior) {
            self.rx_pending = true;
            self.rx_run = 0;
            self.pending_since = t;
            self.need_nack = Some(t);
            self.rx_acc.clear();
            self.rx_rem = 0;
            self.pend_drop_unvalidated();
            return;
        }
        let d = f.fields(cat);
        match kind {
            Kind::Idle => {
                self.apply_ack_count(t, d.ack as u64);
                if !d.stalled && d.srl > 0 && d.srl <= 8 {
                    self.rx_rem = d.srl;
                }
            }
            Kind::Ctl(rl) => {
                self.apply_ack_count(t, d.ack as u64);
                let n = self.rx_acc.len() as u64;
                let ctl_seq = self.rx_cur + n;
                if ctl_seq + 1 > self.rx_count {
                    let gained = ctl_seq + 1 - self.rx_count;
                    self.rx_count = ctl_seq + 1;
                    self.owed.push_back(gained);
                    // deliver the previous frame (its data flits are validated by this control flit), then this one
                    if let Some(mut p) = self.pend.take() {
                        p.data = self.rx_acc.iter().map(|x| x.b).collect();
                        p.bad = d.bad;
                        self.got.push((self.pend_t, p.clone()));
                        self.out.push_back(p);
                    }
                    let fr = TlFrame { tmpl: d.tmpl, ctl: f.b[..56].to_vec(), bad: 0, data: vec![] };
                    if rl == 0 {
                        self.got.push((t, fr.clone()));
                        self.out.push_back(fr);
                    } else {
                        self.pend_t = t;
                        self.pend = Some(fr);
                    }
                }
                self.rx_cur = ctl_seq + 1;
                self.rx_acc.clear();
                self.rx_rem = rl;
            }
            _ => {}
        }
    }

    /// Data flits received since the last control flit were bad: nothing to deliver for them, the replay resends them.
    fn pend_drop_unvalidated(&mut self) {}

    // ---------------------------------------------------------------- transmit

    fn retrain(&mut self, t: Ps) {
        self.pmf.on_retrain();
        self.n_retrains += 1;
        self.st = St::T1;
        self.blk = 0;
        self.rx_desk_run = 0;
        self.rx_desk_last = None;
        self.rx_ts2 = 0;
        self.rx_ts3 = 0;
        self.rx_data = false;
        self.rx_pending = false;
        self.rx_run = 0;
        self.rx_prev_nack = false;
        self.rx_rem = 0;
        self.rx_acc.clear();
        self.need_nack = None;
        self.replay_req = false;
        self.rs = None;
        self.replay_ptr = None;
        self.flush_acks();
        self.tx_acc.clear();
        self.tx_rem = 0;
        self.stall_next = false;
        self.next_short = false;
        self.nack_delay_until = None;
        self.last_progress = t;
        self.ph_blocks = 0;
    }

    pub fn tx(&mut self, t: Ps) -> (Beat, Ps) {
        match self.st {
            St::Off => (Beat::Zeros, SLOT_PS),
            St::Run => self.run_tick(t),
            _ => self.train_tick(t),
        }
    }

    fn ver_ok(&self) -> bool {
        match &self.peer {
            None => false,
            Some(p) => {
                let (h, e) = if self.cfg.host { (self.cfg.version, p.version) } else { (p.version, self.cfg.version) };
                interop(h, e) != Interop::No
            }
        }
    }

    fn deskew(&self) -> Desk {
        let mut d = Desk { lane: 0, version: self.cfg.version, x8: true, x4ol: self.cfg.cat == Cat::Dl31 && self.cfg.x4ol, half: true, pm_cap: self.cfg.cat == Cat::Dl31, ..Default::default() };
        if self.cfg.cat != Cat::Dl31 {
            d.fpga_order = !self.cfg.host;
        }
        d
    }

    fn train_tick(&mut self, t: Ps) -> (Beat, Ps) {
        let seen_next = self.rx_b_since.is_some() || self.rx_sync || self.rx_blocks;
        if self.st == St::A {
            let early = self.knob_on(Fault::PatTime, t) && self.rx_a_since.is_some_and(|s| t >= s + SLOT_PS);
            let ok = seen_next || self.rx_a_since.is_some_and(|s| t >= s + self.cfg.t_a);
            if ok || early {
                if early && !ok {
                    self.fired = true;
                }
                self.st = St::B;
            } else {
                return (Beat::A, SLOT_PS);
            }
        }
        if self.st == St::B {
            let ok = self.rx_sync || self.rx_blocks || self.rx_b_since.is_some_and(|s| t >= s + self.cfg.t_b);
            if ok {
                self.st = St::Sync;
            } else {
                let mut n = self.cfg.b_repeat;
                if self.knob_now(Fault::PatB, t) {
                    n = B_REPEAT_MAX + 1;
                }
                return (Beat::B(n), SLOT_PS);
            }
        }
        if self.st == St::Sync {
            self.st = St::T1;
            self.blk = 0;
            self.ph_blocks = 0;
            if self.knob_on(Fault::Sync, t) && !self.fired {
                // sync twice: stay in Sync for one more slot
                self.fired = true;
                self.st = St::Sync;
            }
            return (Beat::Sync, SLOT_PS);
        }
        // training sets
        if self.st == St::T1 {
            let need = self.pmf.desk_need(N_BLOCKS);
            let bypass = self.knob_on(Fault::Version, t) && self.rx_desk_run >= need;
            let early = self.knob_on(Fault::Ts1Exit, t) && self.rx_desk_run >= need - 1 && self.rx_desk_run < need;
            if ((self.rx_desk_run >= need && self.ver_ok()) || bypass || early) && self.ph_blocks >= 1 {
                if bypass || early {
                    self.fired = true;
                }
                self.st = St::T2;
                self.ph_blocks = 0;
            }
        }
        if self.st == St::T2 {
            let early = self.knob_on(Fault::Ts2Exit, t) && self.ph_blocks >= 1 && self.rx_ts2 < N_BLOCKS && self.rx_ts3 < N_BLOCKS;
            if (self.rx_ts2 >= N_BLOCKS || self.rx_ts3 >= N_BLOCKS || early) && self.ph_blocks >= 1 {
                if early {
                    self.fired = true;
                }
                self.st = St::T3;
                self.ph_blocks = 0;
            }
        }
        if self.st == St::T3 {
            let early = self.knob_on(Fault::Ts3Exit, t) && self.rx_ts3 >= 1 && self.rx_ts3 < N_BLOCKS && !self.rx_data;
            let hold = self.knob == Fault::TrOrder && t >= self.after && !self.fired;
            if (self.rx_ts3 >= N_BLOCKS || self.rx_data || early) && self.ph_blocks >= 1 && !hold {
                if early {
                    self.fired = true;
                }
                self.st = St::Run;
                self.pmf.trained();
                self.last_progress = t;
                while let Some((t0, f)) = self.early_rx.pop_front() {
                    self.rx_flit(t0, &f);
                }
                self.start_stream(t, false, true);
                return self.run_tick(t);
            }
        }
        (Beat::Block(self.block(t)), SLOT_PS)
    }

    fn block(&mut self, t: Ps) -> u64 {
        let idx = self.blk;
        self.blk += 1;
        let mut desk = self.deskew();
        if self.knob_on(Fault::DeskewFields, t) {
            desk.version = 7;
        }
        let mut good = good_x8(self.cfg.cat);
        if self.knob_on(Fault::GoodLane, t) {
            good |= 0x1000 | 0x2000;
        }
        let is_desk = idx % DESKEW_PERIOD == 0;
        if is_desk && !(self.knob_on(Fault::Deskew, t) && idx >= DESKEW_PERIOD && !self.fired) {
            return desk.block(self.cfg.cat);
        }
        if is_desk {
            self.fired = true;
        }
        // a phase is only left after at least one of its own training set blocks was sent
        self.ph_blocks += 1;
        match self.st {
            St::T1 => {
                if self.knob_now(Fault::TsFormat, t) {
                    return TS1 ^ 0x0F00;
                }
                TS1
            }
            St::T2 => ts2(good),
            _ => {
                if self.ph_blocks >= 2 && self.knob_now(Fault::TrOrder, t) {
                    return ts2(good);
                }
                ts3(good)
            }
        }
    }

    // ---- run state ----

    fn fp_expired(&self, t: Ps) -> bool {
        (!self.buf.is_empty() && t > self.last_progress + self.cfg.fp_timeout) || (self.rx_pending && t > self.pending_since + self.cfg.fp_timeout)
    }

    fn idle_continues(&self) -> bool {
        self.queue.is_empty() && !self.need_val_ctl() && !self.replay_req && self.need_nack.is_none() && self.replay_ptr.is_none() && self.rs.is_none()
    }

    fn need_val_ctl(&self) -> bool {
        self.tx_rem == 0 && !self.tx_acc.is_empty()
    }

    fn take_ack(&mut self, t: Ps) -> u8 {
        if self.rx_pending {
            return 0;
        }
        if self.knob == Fault::AckLate && t >= self.after {
            if self.ack_hold_until == 0 {
                self.ack_hold_until = t + 3 * self.cfg.knob_delay;
            }
            if t < self.ack_hold_until {
                return 0;
            }
        }
        // whole frames only: an ACK count never ends inside a frame (4.2)
        let mut k = 0u64;
        while let Some(&u) = self.owed.front() {
            if k + u > 31 {
                break;
            }
            k += u;
            self.owed.pop_front();
        }
        if self.knob_now(Fault::AckOver, t) && k < 31 {
            k += 1;
        }
        k as u8
    }

    fn next_seq(&self) -> u64 {
        match self.replay_ptr {
            Some(i) => self.ack_ptr + i as u64,
            None => self.tx_count,
        }
    }

    fn ack_seq_field(&self) -> u64 {
        let m = self.cfg.cat.seq_mask();
        if self.cfg.cat == Cat::Dl31 { self.rx_count & m } else { self.rx_count.wrapping_sub(1) & m }
    }

    fn start_stream(&mut self, t: Ps, nack: bool, init: bool) {
        let _ = t;
        let mut total = if nack { self.cfg.nack_flits } else if init { self.cfg.init_flits } else { N_REPLAY as u8 };
        if nack && self.knob_now(Fault::ReplayMin, t) {
            total = 8;
        }
        let prefix = self.cfg.short_idle && !init && self.knob != Fault::ShortPrefix;
        self.rs = Some(Rs { nack, left: total, lead: prefix && !self.next_short, pre: if prefix { 4 } else { 0 }, init, total });
        self.stall_next = false;
        if nack {
            self.need_nack = None;
            self.nack_delay_until = None;
        } else {
            self.replay_req = false;
            self.replay_ptr = None;
            self.flush_acks();
            self.replay_from = self.ack_ptr;
            self.replay_rl = self.ack_rl;
            self.n_replays += 1;
        }
    }

    fn flit_beat(&mut self, f: Flit) -> (Beat, Ps) {
        self.next_short = self.cfg.short_idle && f.fields(self.cfg.cat).sfn && !matches!(f.kind(), Kind::Replay);
        let d = if f.len == 16 { SHORT_PS } else { SLOT_PS };
        (Beat::Flit(f), d)
    }

    fn dlc_base(&mut self, t: Ps, with_ack: bool) -> Dlc {
        let mut d = Dlc { recal: self.recal, pm: self.pm, ..Default::default() };
        if with_ack {
            d.ack = self.take_ack(t);
        }
        d
    }

    fn pm_msg(&mut self, t: Ps) -> u8 {
        let mut pm = if self.pmf.cfg.enabled { self.pmf.idle_msg() } else { self.pm };
        if self.knob_on(Fault::PmCode, t) {
            pm = 0xA;
        }
        if self.knob_on(Fault::PmSeq, t) {
            // full width straight to quarter width (and any other message to full width): not a legal step
            pm = if self.pm == 1 { 3 } else { 1 };
        }
        pm
    }

    fn run_tick(&mut self, t: Ps) -> (Beat, Ps) {
        if self.knob != Fault::FwdProgress && self.fp_expired(t) {
            self.retrain(t);
            return self.train_tick(t);
        }
        let cat = self.cfg.cat;
        if self.pmf.cfg.enabled {
            self.pmf.bug = match self.knob {
                Fault::RecalSeq if t >= self.after => 1,
                Fault::RecalLane if t >= self.after => 2,
                Fault::PmRecalExcl if t >= self.after => 3,
                Fault::PmInit if t >= self.after => 5,
                Fault::PmEcho if t >= self.after => 6,
                _ => 0,
            };
            if self.pmf.tick(t) {
                self.retrain(t);
                return self.train_tick(t);
            }
            if self.knob == Fault::PmDead && t >= self.after && !self.fired && self.pmf.in_dead() {
                // the dead cycles are skipped: the running width message follows the switch message at once
                while self.pmf.take_dead() {}
                self.fired = true;
            }
            if self.pmf.take_dead() {
                // dead cycles: a slot of arbitrary content
                let mut f = Flit::zero(FLIT);
                let mut x = t.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                for b in f.b.iter_mut() {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    *b = (x >> 24) as u8;
                }
                return (Beat::Flit(f), SLOT_PS);
            }
            self.pm = self.pmf.msg();
            self.recal = self.pmf.recal_msg();
        }
        // stray flits of the RunLen and Frame knobs
        if self.tx_rem == 0 && self.rs.is_none() && self.knob_now(Fault::RunLen, t) {
            let mut f = Flit::zero(FLIT);
            f.set_dlc(0xB);
            f.seal(&[]);
            return self.flit_beat(f);
        }
        if self.tx_rem > 0 && self.rs.is_none() && self.replay_ptr.is_none() && !self.stall_next && self.knob_now(Fault::Frame, t) {
            let f = Flit::idle(cat, &Dlc::default(), false);
            return (Beat::Flit(f), SLOT_PS);
        }
        let boundary = (self.tx_rem == 0 && self.tx_acc.is_empty()) || self.stall_next;
        if self.rs.is_none() && boundary {
            if self.nack_ready(t) {
                self.start_stream(t, true, false);
            } else if self.replay_req {
                self.start_stream(t, false, false);
            } else if self.knob_now(Fault::NackSpurious, t) {
                self.start_stream(t, true, false);
            }
        }
        if let Some(rs) = self.rs.as_mut() {
            if rs.lead {
                rs.lead = false;
                let d = Dlc { sfn: true, pm: self.pm, recal: self.recal, ..Default::default() };
                let f = Flit::idle(cat, &d, false);
                return self.flit_beat(f);
            }
            if rs.pre > 0 {
                rs.pre -= 1;
                let sfn = rs.pre > 0;
                let d = Dlc { sfn, pm: self.pm, recal: self.recal, ..Default::default() };
                let f = Flit::idle(cat, &d, true);
                return self.flit_beat(f);
            }
            let (nack, init, idx, total) = (rs.nack, rs.init, rs.total - rs.left, rs.total);
            rs.left -= 1;
            if rs.left == 0 {
                self.rs = None;
                if !nack {
                    // the resent flits follow: the data flits of the control flit at the acknowledge pointer, then the buffer
                    self.tx_acc.clear();
                    self.tx_rem = self.replay_rl;
                    self.replay_ptr = if self.buf.is_empty() { None } else { Some(0) };
                    if self.replay_ptr.is_none() {
                        self.flush_acks();
                    }
                }
            }
            let mut d = self.dlc_base(t, false);
            d.pm = self.pm_msg(t);
            d.nack = nack;
            let mut start = if nack { self.next_seq() } else { self.replay_from };
            d.srl = if nack { self.tx_rem } else { self.replay_rl };
            if (self.knob == Fault::PrevRunLen) && t >= self.after && !self.fired && !init {
                d.srl = (d.srl + 1).min(8);
                if idx + 1 == total {
                    self.fired = true;
                }
            }
            let mut ack = self.ack_seq_field();
            // the acknowledge sequence number covers everything received so far: nothing is left for ACK counts
            self.owed.clear();
            if self.knob_now(Fault::AckSeq, t) {
                ack = (ack + 1) & cat.seq_mask();
            }
            if self.knob == Fault::ReplayLast && t >= self.after && !self.fired && !init && idx + 2 == total {
                start = (start + 1) & cat.seq_mask();
                self.fired = true;
            }
            if self.knob == Fault::ReplayStartSeq && t >= self.after && !init && !self.fired {
                start = (start + 1) & cat.seq_mask();
                if idx + 1 == total {
                    self.fired = true;
                }
            }
            let f = Flit::replay(cat, &d, start, ack, 0);
            self.next_short = false;
            return (Beat::Flit(f), SLOT_PS);
        }
        // short idle chain (previous flit announced a short idle)
        if self.next_short {
            let d = Dlc { sfn: self.idle_continues() && self.tx_rem == 0, ack: self.take_ack(t), pm: self.pm_msg(t), recal: self.recal_msg(t), ..Default::default() };
            let f = Flit::idle(cat, &d, true);
            return self.flit_beat(f);
        }
        if let Some(r) = self.next_tl(t) {
            return r;
        }
        // idle flit
        let short_idle = self.cfg.short_idle;
        let sfn = short_idle && self.idle_continues();
        let d = Dlc { sfn, ack: self.take_ack(t), pm: self.pm_msg(t), recal: self.recal_msg(t), ..Default::default() };
        let f = Flit::idle(cat, &d, false);
        self.flit_beat(f)
    }

    /// A CRC error is pending and the NACK sequence may start (the NackStart knob postpones it).
    fn nack_ready(&mut self, t: Ps) -> bool {
        match self.need_nack {
            None => false,
            Some(since) => {
                if self.knob == Fault::NackStart && t >= self.after {
                    t >= *self.nack_delay_until.get_or_insert(since + self.cfg.knob_delay)
                } else {
                    true
                }
            }
        }
    }

    fn recal_msg(&mut self, t: Ps) -> u8 {
        if self.knob_on(Fault::Recal, t) { 2 } else { self.recal }
    }

    fn room(&self, rl: usize) -> bool {
        self.knob == Fault::BufFull || self.buf.len() + rl + 2 <= self.cfg.buf_depth
    }

    /// The next TL flit (new or replayed), if there is one to send.
    fn next_tl(&mut self, t: Ps) -> Option<(Beat, Ps)> {
        let cat = self.cfg.cat;
        // replay of the buffer
        if let Some(i) = self.replay_ptr {
            let ent = self.buf[i];
            self.replay_ptr = if i + 1 < self.buf.len() { Some(i + 1) } else { None };
            if self.replay_ptr.is_none() {
                self.flush_acks();
            }
            let first = i == 0;
            let mut e = ent.f;
            if first && self.knob_now(Fault::ReplayData, t) {
                e.b[0] ^= 0x5A;
            }
            return Some(match ent.rl {
                Some(rl) => {
                    let od = e.fields(cat);
                    let tl: [u8; 56] = e.b[..56].try_into().unwrap();
                    let d = self.ctl_dlc(t, od.tmpl, od.bad, rl);
                    let mut f = Flit::ctl(cat, &tl, &d, &self.tx_acc);
                    self.after_ctl(t, &mut f);
                    self.tx_rem = rl;
                    self.tx_acc.clear();
                    self.flit_beat(f)
                }
                None => {
                    self.tx_rem = self.tx_rem.saturating_sub(1);
                    self.tx_acc.push(e);
                    self.next_short = false;
                    (Beat::Flit(e), SLOT_PS)
                }
            });
        }
        if self.tx_rem > 0 {
            // data flit of the current frame
            let c = self.cur.as_mut()?;
            let mut f = Flit::zero(FLIT);
            f.b = c.fr.data[c.sent];
            c.sent += 1;
            self.push_new(t, f, None);
            self.tx_rem -= 1;
            self.tx_acc.push(f);
            self.next_short = false;
            return Some((Beat::Flit(f), SLOT_PS));
        }
        let need_val = self.need_val_ctl();
        let next_rl = self.queue.front().map_or(0, |f| f.data.len());
        let fits = !self.queue.is_empty() && self.room(next_rl);
        if !(need_val || fits) {
            return None;
        }
        // a frame that does not fit the replay buffer waits; a null control flit validates the data flits meanwhile
        let fr = if fits { self.queue.pop_front().unwrap() } else { TlFrame::nop() };
        let rl = fr.data.len() as u8;
        self.sent.push((t, fr.clone()));
        let tl: [u8; 56] = fr.ctl[..56].try_into().unwrap();
        let d = self.ctl_dlc(t, fr.tmpl, fr.bad, rl);
        let mut f = Flit::ctl(cat, &tl, &d, &self.tx_acc);
        self.after_ctl(t, &mut f);
        self.push_new(t, f, Some(rl));
        self.tx_acc.clear();
        self.tx_rem = rl;
        self.cur = Some(Cur { fr, sent: 0 });
        Some(self.flit_beat(f))
    }

    fn push_new(&mut self, t: Ps, f: Flit, rl: Option<u8>) {
        if self.buf.is_empty() {
            self.last_progress = t;
        }
        self.buf.push_back(Ent { f, rl });
        self.tx_count += 1;
    }

    fn ctl_dlc(&mut self, t: Ps, tmpl: u8, bad: u8, rl: u8) -> Dlc {
        let mut d = self.dlc_base(t, true);
        d.recal = self.recal_msg(t);
        d.tmpl = tmpl;
        d.bad = bad;
        d.rl = rl;
        let want_stream = self.nack_ready(t) || self.replay_req;
        d.stalled = want_stream && rl > 0;
        self.stall_next = d.stalled;
        if self.cfg.short_idle && want_stream && self.knob != Fault::ShortPrefix {
            d.sfn = true;
        }
        if self.knob == Fault::ShortFlit && t >= self.after && !self.fired && !self.cfg.short_idle {
            d.sfn = true;
            self.fired = true;
        }
        if self.knob == Fault::Stall && t >= self.after && !self.fired && rl > 0 && !d.stalled {
            d.stalled = true;
            self.fired = true;
        }
        d
    }

    /// Knobs that spoil a finished control flit.
    fn after_ctl(&mut self, t: Ps, f: &mut Flit) {
        if self.knob_now(Fault::Crc, t) {
            f.b[63] ^= 0x10;
        }
    }
}
