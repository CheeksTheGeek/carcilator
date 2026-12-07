// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SCE-MI 2.4 transaction pipe engine (sections 4.8, 5.8): one pipe, two endpoints, the visibility modes, the notification
//! threshold, flush and eom with data shaping, and the five-state machine of Figure 5.11.
//!
//! The engine is direction neutral: it speaks of a *producer* and a *consumer* (for an input pipe the producer is the C side and
//! the consumer the HDL side, for an output pipe the other way round; section 5.8.5.1.3). Every operation appends [`Step`] records
//! (state before and after, the Figure 5.11 action, the notify) that the checker in [`crate::check`] compares with its own
//! literal copy of the figure.
//!
//! Choices the standard leaves open ("defined here"):
//! * a `try_receive` delivers elements up to and including the first one that carries an eom, and reports that eom; a receive
//!   ended by an eom is *satisfied* (not a fail) even when it returned fewer elements than requested (4.8.8.1.2);
//! * the eom of a `try_send` is attached to the last element of the request and only when the whole request was accepted, so a
//!   caller that retries the remainder with an advanced `byte_offset` and the same eom flag marks only the final element;
//! * a partially accepted `try_send` keeps the accepted elements (the "fails" action of Figure 5.11 fills the pipe);
//! * `try_flush` on an empty pipe succeeds without any state change; on a non-empty one it enters the Flush state and returns 0;
//! * a one-time notify callback registered with `callback_threshold > 0` is evaluated after every operation of the other side.

use std::collections::VecDeque;

/// Default `BUFFER_MAX_ELEMENTS` (implementation specified, 5.8.2.2): the larger of 1024 and twice `PAYLOAD_MAX_ELEMENTS`.
pub const DEFAULT_BUFFER_MAX_ELEMENTS: usize = 1024;

/// Which end is the producer. `Input`: C side produces, HDL side consumes. `Output`: HDL side produces, C side consumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    Input,
    Output,
}

/// `VISIBILITY_MODE`: 1 immediate, 2 deferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vis {
    Immediate,
    Deferred,
}

/// The five states of Figure 5.11.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    EmptyBuffering,
    FullBuffering,
    EmptyPendingReceive,
    FullPendingSend,
    Flush,
}

impl State {
    pub const ALL: [State; 5] = [
        State::EmptyBuffering,
        State::FullBuffering,
        State::EmptyPendingReceive,
        State::FullPendingSend,
        State::Flush,
    ];
    /// The left bounded box of the figure: the producer side is serviceable (deferred mode).
    pub fn producer_side(self) -> bool {
        matches!(self, State::EmptyBuffering | State::EmptyPendingReceive)
    }
}

/// A pipe end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Producer,
    Consumer,
}

/// The input actions of Figure 5.11 (5.8.5.1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// `prod.try_send()[adds]` below the notification threshold.
    Adds,
    /// `prod.try_send()[adds>=]`: adds without filling, the pipe now holds at least the threshold.
    AddsGe,
    /// `prod.try_send()[fills]`.
    Fills,
    /// `prod.try_send()[fails]`.
    SendFails,
    /// `prod.try_flush()` on a non-empty pipe.
    Flush,
    /// `cons.try_receive()[removes]` (below the threshold of empty space).
    Removes,
    /// `cons.try_receive()[removes>=]`.
    RemovesGe,
    /// `cons.try_receive()[empties]`.
    Empties,
    /// `cons.try_receive()[fails]`.
    RecvFails,
}

/// The kind of operation a [`Step`] records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    TrySend,
    TryReceive,
    TryFlush,
    CanSend,
    CanReceive,
}

/// Faults the engine can be told to commit; for the negative tests of the checker (a fault run counts only when its own rule shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The second element of a send is accepted but silently dropped.
    DropElement,
    /// The first two elements of a multi-element receive come out swapped.
    SwapOrder,
    /// The eom flag is cleared when delivered.
    LoseEom,
    /// The eom flag is reported with the first element of a multi-element delivery.
    EomEarly,
    /// A deferred pipe shows its buffered elements to the consumer before the notification.
    LeakDeferred,
    /// The notify of every transition is suppressed.
    NoNotify,
    /// A notify (to the producer) is raised on a transition that has none.
    ExtraNotify,
    /// A flush goes to Full/Pending Send instead of Flush.
    WrongFlushState,
    /// `try_flush` reports success on a non-empty pipe.
    FlushEarly,
    /// Autoflush is ignored.
    NoAutoFlush,
    /// The pipe accepts more than BUFFER_MAX_ELEMENTS elements.
    OverCapacity,
    /// An immediate pipe hides the last element from the consumer.
    HideImmediate,
    /// A receive does not stop at an eom element.
    IgnoreEomStop,
}

/// One operation of the pipe as seen by the checker.
#[derive(Clone, Debug)]
pub struct Step {
    pub op: Op,
    /// The end that called.
    pub who: Side,
    pub from: State,
    pub to: State,
    /// Figure 5.11 action (`None` for queries and for operations without a transition).
    pub action: Option<Action>,
    pub notify: Option<Side>,
    /// Elements requested and elements transferred (for queries: the answer in `done`).
    pub req: usize,
    pub done: usize,
    /// Elements in the buffer before and after.
    pub count_before: usize,
    pub count_after: usize,
    /// Payload as the caller sent it (send) or as it was handed to the caller (receive): `done` elements, flat.
    pub payload: Vec<u8>,
    /// Per element eom tags of the payload as the caller expressed (send: the request eom on the last element) or received.
    pub eoms: Vec<bool>,
    /// The eom the caller passed (send) or the eom output (receive).
    pub eom: bool,
    /// The call was an automatic flush after an eom send.
    pub auto: bool,
    /// Autoflush was enabled when a send was made.
    pub autoflush: bool,
    /// `try_flush` return value.
    pub flushed: bool,
}

/// Static configuration of a pipe (the HDL interface parameters plus the C side `bytes per element` view).
#[derive(Clone, Debug)]
pub struct PipeCfg {
    pub dir: Dir,
    pub bytes_per_element: usize,
    pub payload_max_elements: usize,
    /// `None`: the implementation default.
    pub buffer_max_elements: Option<usize>,
    /// `VISIBILITY_MODE`: 1 immediate, 2 deferred, 0 (the default) illegal.
    pub visibility_mode: u32,
    /// `NOTIFICATION_THRESHOLD`: `None` means BUFFER_MAX_ELEMENTS.
    pub notification_threshold: Option<usize>,
    pub clocked: bool,
}

impl PipeCfg {
    pub fn new(dir: Dir) -> PipeCfg {
        PipeCfg {
            dir,
            bytes_per_element: 1,
            payload_max_elements: 1,
            buffer_max_elements: None,
            visibility_mode: 0,
            notification_threshold: None,
            clocked: false,
        }
    }
    /// BUFFER_MAX_ELEMENTS after defaulting.
    pub fn buffer_max(&self) -> usize {
        self.buffer_max_elements
            .unwrap_or_else(|| DEFAULT_BUFFER_MAX_ELEMENTS.max(2 * self.payload_max_elements))
    }
    /// The configuration errors (rule, message) of 5.8.5.1.1, 5.8.5.1.3 and 5.8.5.2.
    pub fn problems(&self) -> Vec<(crate::rules::PipeRule, String)> {
        use crate::rules::PipeRule as R;
        let mut v = Vec::new();
        if self.visibility_mode != 1 && self.visibility_mode != 2 {
            crate::rules::note(&mut v, R::CfgVis, format!("VISIBILITY_MODE = {}", self.visibility_mode));
        }
        if self.bytes_per_element == 0 || self.payload_max_elements == 0 {
            crate::rules::note(
                &mut v,
                R::CfgGeom,
                format!("BYTES_PER_ELEMENT = {}, PAYLOAD_MAX_ELEMENTS = {}", self.bytes_per_element, self.payload_max_elements),
            );
        }
        let cap = self.buffer_max();
        if crate::mutation::off("cfg_buf", cap as i64) <= self.payload_max_elements as i64 {
            crate::rules::note(&mut v, R::CfgBuf, format!("BUFFER_MAX_ELEMENTS = {cap} <= PAYLOAD_MAX_ELEMENTS = {}", self.payload_max_elements));
        }
        if let Some(t) = self.notification_threshold
            && crate::mutation::off("cfg_thr_one", t as i64) != 1
            && crate::mutation::off("cfg_thr_cap", t as i64) != cap as i64
        {
            crate::rules::note(&mut v, R::CfgThr, format!("NOTIFICATION_THRESHOLD = {t} (BUFFER_MAX_ELEMENTS = {cap})"));
        }
        v
    }
}

/// One pipe. Construct with [`Pipe::new`] (the configuration must be free of [`PipeCfg::problems`]; a bad one is coerced to the
/// nearest legal value so that a run can continue after the error has been reported).
#[derive(Debug)]
pub struct Pipe {
    dir: Dir,
    bpe: usize,
    payload_max: usize,
    cap: usize,
    vis: Vis,
    thr: usize,
    clocked: bool,
    st: State,
    data: VecDeque<u8>,
    eoms: VecDeque<bool>,
    autoflush: bool,
    fault: Option<Fault>,
    log: Vec<Step>,
}

impl Pipe {
    pub fn new(cfg: &PipeCfg) -> Pipe {
        let payload_max = cfg.payload_max_elements.max(1);
        let bpe = cfg.bytes_per_element.max(1);
        let mut cap = cfg.buffer_max();
        if cap <= payload_max {
            cap = payload_max + 1;
        }
        let vis = if cfg.visibility_mode == 2 { Vis::Deferred } else { Vis::Immediate };
        let mut thr = cfg.notification_threshold.unwrap_or(cap);
        if thr != 1 {
            thr = cap;
        }
        // 5.8.5.2.1: deferred visibility sets the threshold to BUFFER_MAX_ELEMENTS regardless of the parameter.
        if vis == Vis::Deferred {
            thr = cap;
        }
        Pipe {
            dir: cfg.dir,
            bpe,
            payload_max,
            cap,
            vis,
            thr,
            clocked: cfg.clocked,
            st: State::EmptyBuffering,
            data: VecDeque::new(),
            eoms: VecDeque::new(),
            autoflush: false,
            fault: None,
            log: Vec::new(),
        }
    }

    pub fn dir(&self) -> Dir {
        self.dir
    }
    pub fn vis(&self) -> Vis {
        self.vis
    }
    pub fn threshold(&self) -> usize {
        self.thr
    }
    pub fn capacity(&self) -> usize {
        self.cap
    }
    pub fn bytes_per_element(&self) -> usize {
        self.bpe
    }
    pub fn payload_max_elements(&self) -> usize {
        self.payload_max
    }
    pub fn clocked(&self) -> bool {
        self.clocked
    }
    pub fn state(&self) -> State {
        self.st
    }
    /// Elements in the buffer (producer's view of the content).
    pub fn count(&self) -> usize {
        self.eoms.len()
    }
    pub fn autoflush(&self) -> bool {
        self.autoflush
    }
    /// 5.8.4.3.3: returns the previous setting.
    pub fn set_autoflush(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.autoflush, on)
    }
    pub fn set_fault(&mut self, f: Option<Fault>) {
        self.fault = f;
    }
    /// Take the step records since the last call.
    pub fn drain_log(&mut self) -> Vec<Step> {
        std::mem::take(&mut self.log)
    }

    /// The initial notification of 5.8.5.2.4: an input pipe that is empty at simulation start notifies its producer (the C side).
    pub fn initial_notify(&self) -> Option<Side> {
        (self.dir == Dir::Input).then_some(Side::Producer)
    }

    /// Test hook: place the pipe in `st` holding `count` elements (no eom) without any step record.
    #[doc(hidden)]
    pub fn force(&mut self, st: State, count: usize) {
        self.st = st;
        self.data = std::iter::repeat_n(0u8, count * self.bpe).collect();
        self.eoms = std::iter::repeat_n(false, count).collect();
    }

    fn fault_is(&self, f: Fault) -> bool {
        self.fault == Some(f)
    }

    // ---- queries (5.8.5.3.2, 5.8.5.4)

    /// Elements the producer could add now (`can_send`).
    pub fn can_send(&mut self) -> usize {
        let n = self.can_send_quiet();
        self.record_query(Op::CanSend, Side::Producer, n);
        n
    }
    fn can_send_quiet(&self) -> usize {
        let space = self.cap.saturating_sub(self.count());
        let ok = match self.vis {
            Vis::Immediate => self.st != State::Flush,
            Vis::Deferred => self.st.producer_side(),
        };
        if ok { space } else { 0 }
    }
    /// Elements the consumer could take now (`can_receive`).
    pub fn can_receive(&mut self) -> usize {
        let n = self.visible();
        self.record_query(Op::CanReceive, Side::Consumer, n);
        n
    }
    fn visible(&self) -> usize {
        let c = self.count();
        match self.vis {
            Vis::Immediate => {
                if self.fault_is(Fault::HideImmediate) {
                    c.saturating_sub(1)
                } else {
                    c
                }
            }
            Vis::Deferred => {
                if self.st.producer_side() && !self.fault_is(Fault::LeakDeferred) {
                    0
                } else {
                    c
                }
            }
        }
    }
    /// `can_send` without a step record (for the dynamic callback conditions).
    pub fn peek_can_send(&self) -> usize {
        self.can_send_quiet()
    }
    /// `can_receive` without a step record.
    pub fn peek_can_receive(&self) -> usize {
        self.visible()
    }
    /// `scemi_pipe_c_in_flush_state` / `is_in_flush_state`.
    pub fn in_flush_state(&self) -> bool {
        self.st == State::Flush
    }

    fn record_query(&mut self, op: Op, who: Side, n: usize) {
        let c = self.count();
        self.log.push(Step {
            op,
            who,
            from: self.st,
            to: self.st,
            action: None,
            notify: None,
            req: 0,
            done: n,
            count_before: c,
            count_after: c,
            payload: Vec::new(),
            eoms: Vec::new(),
            eom: false,
            auto: false,
            autoflush: self.autoflush,
            flushed: false,
        });
    }

    // ---- producer operations

    /// `try_send`: the producer adds up to `n` elements taken from `data[byte_offset..]`. Returns the number accepted.
    /// The caller has checked `byte_offset + n * bytes_per_element <= data.len()` and `n >= 1`.
    pub fn try_send(&mut self, byte_offset: usize, n: usize, data: &[u8], eom: bool) -> usize {
        let from = self.st;
        let before = self.count();
        let mut space = self.can_send_quiet();
        if self.fault_is(Fault::OverCapacity) && space == 0 && self.st != State::Flush && self.vis == Vis::Immediate {
            space = 1;
        }
        let sent = n.min(space);
        let all = sent == n;
        let slice = &data[byte_offset..byte_offset + sent * self.bpe];
        for (i, el) in slice.chunks(self.bpe).enumerate() {
            if self.fault_is(Fault::DropElement) && i == 1 {
                continue;
            }
            self.data.extend(el.iter().copied());
            self.eoms.push_back(eom && all && i == sent - 1);
        }
        let after = self.count();
        let action = if !all {
            Action::SendFails
        } else if after >= self.cap {
            Action::Fills
        } else if after >= self.thr {
            Action::AddsGe
        } else {
            Action::Adds
        };
        let (to, notify) = self.apply_send(action);
        self.st = to;
        let eoms: Vec<bool> = (0..sent).map(|i| eom && all && i == sent - 1).collect();
        self.log.push(Step {
            op: Op::TrySend,
            who: Side::Producer,
            from,
            to,
            action: Some(action),
            notify: self.fault_notify(notify),
            req: n,
            done: sent,
            count_before: before,
            count_after: after,
            payload: slice.to_vec(),
            eoms,
            eom,
            auto: false,
            autoflush: self.autoflush,
            flushed: false,
        });
        if self.autoflush && eom && all && !self.fault_is(Fault::NoAutoFlush) {
            self.flush_step(true);
        }
        sent
    }

    fn apply_send(&self, a: Action) -> (State, Option<Side>) {
        use Action::{Adds, AddsGe, Fills, SendFails};
        use State::*;
        let imm = self.vis == Vis::Immediate;
        let cons = Some(Side::Consumer);
        match (self.st, a) {
            (EmptyBuffering, Adds | AddsGe | Fills) => (EmptyBuffering, None),
            (EmptyBuffering, SendFails) => (FullPendingSend, cons),
            (EmptyPendingReceive, Adds) => (EmptyPendingReceive, None),
            (EmptyPendingReceive, AddsGe | Fills) => (FullBuffering, cons),
            (EmptyPendingReceive, SendFails) => (FullPendingSend, cons),
            (FullBuffering, Adds | AddsGe | Fills) if imm => (FullBuffering, None),
            (FullBuffering, SendFails) => (FullPendingSend, if imm { cons } else { None }),
            (FullPendingSend, Adds | AddsGe | Fills) if imm => (FullBuffering, None),
            (FullPendingSend, SendFails) => (FullPendingSend, None),
            (Flush, SendFails) => (Flush, None),
            // the remaining combinations cannot be produced by a conforming engine (deferred right box and Flush always fail)
            (s, _) => (s, None),
        }
    }

    /// `try_flush`: 1 when the pipe is empty (nothing to flush or all consumed), otherwise the pipe enters the Flush state.
    pub fn try_flush(&mut self) -> bool {
        self.flush_step(false)
    }

    fn flush_step(&mut self, auto: bool) -> bool {
        let from = self.st;
        let c = self.count();
        let (to, notify, action, flushed) = if c == 0 {
            (from, None, None, true)
        } else {
            use State::*;
            let imm = self.vis == Vis::Immediate;
            let (to, n) = match self.st {
                EmptyBuffering | EmptyPendingReceive => (Flush, Some(Side::Consumer)),
                FullBuffering => (Flush, if imm { Some(Side::Consumer) } else { None }),
                FullPendingSend | Flush => (Flush, None),
            };
            let to = if self.fault_is(Fault::WrongFlushState) { FullPendingSend } else { to };
            (to, n, Some(Action::Flush), self.fault_is(Fault::FlushEarly))
        };
        self.st = to;
        self.log.push(Step {
            op: Op::TryFlush,
            who: Side::Producer,
            from,
            to,
            action,
            notify: self.fault_notify(notify),
            req: 0,
            done: 0,
            count_before: c,
            count_after: c,
            payload: Vec::new(),
            eoms: Vec::new(),
            eom: false,
            auto,
            autoflush: self.autoflush,
            flushed,
        });
        flushed
    }

    // ---- consumer operation

    /// `try_receive`: the consumer takes up to `n` elements into `out[byte_offset..]`. Returns `(elements, eom)`.
    /// The caller has checked that `out` holds `byte_offset + n * bytes_per_element` bytes and `n >= 1`.
    pub fn try_receive(&mut self, byte_offset: usize, n: usize, out: &mut [u8]) -> (usize, bool) {
        let from = self.st;
        let before = self.count();
        let avail = self.visible();
        let ignore_eom = self.fault_is(Fault::IgnoreEomStop);
        let mut k = 0;
        let mut ended_by_eom = false;
        while k < n.min(avail) {
            k += 1;
            if self.eoms[k - 1] && !ignore_eom {
                ended_by_eom = true;
                break;
            }
        }
        let mut eoms_out: Vec<bool> = (0..k).map(|i| self.eoms[i]).collect();
        let mut bytes: Vec<u8> = self.data.iter().take(k * self.bpe).copied().collect();
        if self.fault_is(Fault::SwapOrder) && k >= 2 {
            let b = self.bpe;
            for j in 0..b {
                bytes.swap(j, b + j);
            }
        }
        let mut eom_out = k > 0 && eoms_out[k - 1];
        if self.fault_is(Fault::LoseEom) {
            eom_out = false;
            eoms_out.iter_mut().for_each(|e| *e = false);
        }
        if self.fault_is(Fault::EomEarly) && k >= 2 {
            eom_out = true;
            eoms_out[0] = true;
        }
        out[byte_offset..byte_offset + bytes.len()].copy_from_slice(&bytes);
        self.data.drain(..k * self.bpe);
        self.eoms.drain(..k);
        let after = self.count();
        let satisfied = k == n || ended_by_eom;
        let action = if !satisfied {
            Action::RecvFails
        } else if after == 0 {
            Action::Empties
        } else if self.cap - after >= self.thr {
            Action::RemovesGe
        } else {
            Action::Removes
        };
        let (to, notify) = self.apply_receive(action);
        self.st = to;
        self.log.push(Step {
            op: Op::TryReceive,
            who: Side::Consumer,
            from,
            to,
            action: Some(action),
            notify: self.fault_notify(notify),
            req: n,
            done: k,
            count_before: before,
            count_after: after,
            payload: bytes,
            eoms: eoms_out,
            eom: eom_out,
            auto: false,
            autoflush: self.autoflush,
            flushed: false,
        });
        (k, eom_out)
    }

    fn apply_receive(&self, a: Action) -> (State, Option<Side>) {
        use Action::{Empties, RecvFails, Removes, RemovesGe};
        use State::*;
        let imm = self.vis == Vis::Immediate;
        let prod = Some(Side::Producer);
        match (self.st, a) {
            (EmptyBuffering, RecvFails) => (EmptyPendingReceive, if imm { prod } else { None }),
            (EmptyPendingReceive, RecvFails) => (EmptyPendingReceive, None),
            (EmptyBuffering | EmptyPendingReceive, Removes | RemovesGe | Empties) if imm => (EmptyBuffering, None),
            (FullBuffering, Removes | RemovesGe | Empties) => (FullBuffering, None),
            (FullBuffering, RecvFails) => (EmptyPendingReceive, prod),
            (FullPendingSend, Removes) => (FullPendingSend, None),
            (FullPendingSend, RemovesGe | Empties) => (EmptyBuffering, prod),
            (FullPendingSend, RecvFails) => (EmptyPendingReceive, prod),
            (Flush, Removes | RemovesGe) => (Flush, None),
            (Flush, Empties) => (EmptyBuffering, prod),
            (Flush, RecvFails) => (EmptyPendingReceive, prod),
            (s, _) => (s, None),
        }
    }

    fn fault_notify(&self, n: Option<Side>) -> Option<Side> {
        if self.fault_is(Fault::NoNotify) {
            None
        } else if self.fault_is(Fault::ExtraNotify) && n.is_none() {
            Some(Side::Producer)
        } else {
            n
        }
    }
}
