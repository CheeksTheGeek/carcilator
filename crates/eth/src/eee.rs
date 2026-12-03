// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Energy-Efficient Ethernet at the 10GBASE-R PCS (IEEE 802.3-2022 Clause 78 with 49.2.13.3.1): the LPI transmit state diagram (Figure 49-12: TX_ACTIVE, TX_SLEEP, TX_QUIET,
//! TX_ALERT, TX_WAKE) with the timers of Table 49-2, the LPI receive state diagram (Figure 49-13) with Table 49-3, and checkers: `LpiTxChecker` judges a transmitting PCS from
//! the state it reports and the blocks it sends (rules ETH-E1 .. E6), `LpiRxJudge` compares a receiving PCS with the diagram (ETH-E7). The optional scrambler bypass states
//! (`scr_bypass_enable`, 10GBASE-KR with FEC) are not modelled: scr_bypass_enable = FALSE (defined here). The transmitter state is observed through a debug interface of the
//! PCS under test (defined here); the standard's own observable is tx_mode (DATA, QUIET, ALERT).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::mutation::lim;
use crate::pcs::{Block, HDR_CTRL, Scrambler};
use crate::rules::{EeeRule, Log};
use periph::{MS, Ps, US};

/// Table 49-2 (ps): TSL, TQL, TWL, T1U.
pub const TSL: (u64, u64) = (4_900_000, 5_100_000);
pub const TQL: (u64, u64) = (1_700 * US, 1_800 * US);
pub const TWL: (u64, u64) = (10_900_000, 11_100_000);
pub const T1U: (u64, u64) = (1_100_000, 1_300_000);
/// Table 49-3: TQR (2 .. 3 ms), TWR (11.5 us), TWTF (10 ms).
pub const TQR: (u64, u64) = (2 * MS, 3 * MS);
pub const TWR_MAX: u64 = 11_500_000;
pub const TWTF_MAX: u64 = 10 * MS;

/// tx_mode of 49.2.13.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Data,
    Quiet,
    Alert,
}

/// The LPI transmit states of Figure 49-12 (without the scrambler bypass state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxState {
    Active,
    Sleep,
    Quiet,
    Alert,
    Wake,
}

impl TxState {
    pub fn mode(self) -> Mode {
        match self {
            TxState::Quiet => Mode::Quiet,
            TxState::Alert => Mode::Alert,
            _ => Mode::Data,
        }
    }
}

/// The LPI block (block type 0x1E, eight control codes 0x06) in its unscrambled form.
pub fn lpi_block() -> Block {
    let mut p = 0x1Eu64;
    for k in 0..8 {
        p |= 0x06u64 << (8 + 7 * k);
    }
    Block { hdr: HDR_CTRL, payload: p }
}

/// One observation of a transmitting PCS: the state it is in after this block time, whether LPI is requested (T_TYPE(tx_raw) = LI), its tx_mode and the block it sends (None
/// while it sends nothing: TX_QUIET, TX_ALERT).
#[derive(Clone, Copy, Debug)]
pub struct TxSample {
    pub state: TxState,
    pub mode: Mode,
    pub lpi_req: bool,
    pub block: Option<Block>,
}

/// Judges the LPI behaviour of a transmitting PCS.
pub struct LpiTxChecker {
    pub log: Log<EeeRule>,
    prev: Option<TxState>,
    entered: Ps,
    /// the request when the current state was entered / the last sample
    prev_req: bool,
    rx: crate::pcs::PcsRx,
    resync: u32,
    pub sleeps: u64,
    pub quiets: u64,
    pub refreshes: u64,
    pub wakes: u64,
    pub lpi_blocks: u64,
}

impl Default for LpiTxChecker {
    fn default() -> Self {
        LpiTxChecker::new()
    }
}

impl LpiTxChecker {
    pub fn new() -> LpiTxChecker {
        LpiTxChecker { log: Log::default(), prev: None, entered: 0, prev_req: false, rx: crate::pcs::PcsRx::default(), resync: 2, sleeps: 0, quiets: 0, refreshes: 0, wakes: 0, lpi_blocks: 0 }
    }

    /// One sample at time `t` (one per block time).
    pub fn sample(&mut self, t: Ps, s: &TxSample) {
        // tx_mode is a function of the state (E5)
        if s.mode != s.state.mode() {
            self.log.report(EeeRule::TxSequence, t, format!("tx_mode {:?} in state {:?}", s.mode, s.state));
        }
        // blocks: LPI coding (E6)
        if let Some(b) = s.block {
            let d = Block { hdr: b.hdr, payload: self.rx.scr.descramble(b.payload) };
            if self.resync > 0 {
                self.resync -= 1;
            } else {
                let is_lpi = d == lpi_block();
                if is_lpi {
                    self.lpi_blocks += 1;
                }
                let expect_lpi = s.lpi_req && matches!(s.state, TxState::Sleep | TxState::Wake) || s.lpi_req && s.state == TxState::Active && self.prev != Some(TxState::Active);
                if is_lpi && !s.lpi_req {
                    self.log.report(EeeRule::LpiCoding, t, "an LPI block is sent while LPI is not requested".into());
                } else if !is_lpi && s.lpi_req && matches!(s.state, TxState::Sleep) && d.hdr == HDR_CTRL && (d.payload & 0xFF) == 0x1E {
                    // an idle block sent in TX_SLEEP while LPI is requested
                    self.log.report(EeeRule::LpiCoding, t, "an idle block is sent in TX_SLEEP while LPI is requested".into());
                }
                let _ = expect_lpi;
            }
        } else {
            self.resync = 2;
        }
        let prev = self.prev;
        if prev != Some(s.state) {
            if let Some(p) = prev {
                let d = t - self.entered;
                self.leave(t, p, s.state, d, self.prev_req, s.lpi_req);
            }
            self.entered = t;
            self.prev = Some(s.state);
        }
        self.prev_req = s.lpi_req;
    }

    fn leave(&mut self, t: Ps, from: TxState, to: TxState, d: Ps, req_before: bool, req_now: bool) {
        use TxState::*;
        let legal = matches!((from, to), (Active, Sleep) | (Sleep, Active) | (Sleep, Quiet) | (Quiet, Alert) | (Alert, Wake) | (Wake, Active) | (Wake, Sleep));
        if !legal {
            self.log.report(EeeRule::TxSequence, t, format!("{from:?} -> {to:?} is not a transition of Figure 49-12"));
            return;
        }
        match (from, to) {
            (Active, Sleep) => {
                self.sleeps += 1;
                if !req_now {
                    self.log.report(EeeRule::TxSequence, t, "TX_SLEEP entered without LPI requested".into());
                }
            }
            (Sleep, Quiet) => {
                self.quiets += 1;
                if !crate::within!(d, "E1", TSL) {
                    self.log.report(EeeRule::SleepTime, t, format!("TX_SLEEP lasted {d} ps before tx_mode QUIET, 4.9 .. 5.1 us required"));
                }
                if !req_before {
                    self.log.report(EeeRule::TxSequence, t, "TX_QUIET entered although LPI is no longer requested".into());
                }
            }
            (Sleep, Active) => {
                if d > lim("E1.max", TSL.1 as i64) as u64 {
                    self.log.report(EeeRule::SleepTime, t, format!("TX_SLEEP lasted {d} ps although LPI was no longer requested, at most 5.1 us"));
                }
            }
            (Quiet, Alert) => {
                if req_before && req_now {
                    // refresh: the timer ended it
                    self.refreshes += 1;
                    if !crate::within!(d, "E2", TQL) {
                        self.log.report(EeeRule::QuietTime, t, format!("TX_QUIET lasted {d} ps with LPI still requested, 1.7 .. 1.8 ms required"));
                    }
                } else if d > lim("E2.max", TQL.1 as i64) as u64 {
                    self.log.report(EeeRule::QuietTime, t, format!("TX_QUIET lasted {d} ps, at most 1.8 ms"));
                }
            }
            (Alert, Wake) => {
                if !crate::within!(d, "E3", T1U) {
                    self.log.report(EeeRule::AlertTime, t, format!("TX_ALERT lasted {d} ps, 1.1 .. 1.3 us required"));
                }
            }
            (Wake, Active) | (Wake, Sleep) => {
                self.wakes += 1;
                if !crate::within!(d, "E4", TWL) {
                    self.log.report(EeeRule::WakeTime, t, format!("TX_WAKE lasted {d} ps, 10.9 .. 11.1 us required"));
                }
            }
            _ => {}
        }
    }
}

/// States of the LPI receive diagram (Figure 49-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RxState {
    Active,
    Sleep,
    Quiet,
    Wake,
    Wtf,
    LinkFail,
}

/// What a receiving PCS sees at one block time: energy on the line, block lock and the type of the block (None: no block).
#[derive(Clone, Copy, Debug)]
pub struct RxInput {
    pub energy: bool,
    pub block_lock: bool,
    /// the received block is an LPI block (R_TYPE = LI)
    pub li: bool,
    /// the received block is a data / control block that is not LPI (R_TYPE = C)
    pub other: bool,
}

/// The LPI receive state diagram of Figure 49-13 (rx_mode, rx_lpi_active, block_lock as outputs).
#[derive(Clone, Debug)]
pub struct LpiRx {
    pub state: RxState,
    entered: Ps,
    pub wake_errors: u64,
    pub block_lock: bool,
}

impl Default for LpiRx {
    fn default() -> Self {
        LpiRx::new()
    }
}

impl LpiRx {
    pub fn new() -> LpiRx {
        LpiRx { state: RxState::Active, entered: 0, wake_errors: 0, block_lock: true }
    }
    pub fn rx_lpi_active(&self) -> bool {
        self.state != RxState::Active
    }

    /// Time spent in the current state at `t`.
    pub fn time_in_state(&self, t: Ps) -> Ps {
        t - self.entered
    }

    /// The device failed the link by itself (earlier than the maximum of TWR / TWTF, which have no minimum in Table 49-3).
    pub fn force_link_fail(&mut self, t: Ps) {
        self.go(t, RxState::LinkFail);
        self.block_lock = false;
    }
    pub fn rx_mode_quiet(&self) -> bool {
        self.state == RxState::Quiet
    }

    fn go(&mut self, t: Ps, s: RxState) {
        self.state = s;
        self.entered = t;
    }

    /// One block time at `t`; `i.block_lock` is the lock the lock diagram reports.
    pub fn step(&mut self, t: Ps, i: &RxInput) {
        let d = t - self.entered;
        let tqr = lim("E7.tqr", TQR.0 as i64) as u64;
        match self.state {
            RxState::Active => {
                self.block_lock = i.block_lock;
                if i.block_lock && i.li {
                    self.go(t, RxState::Sleep);
                }
            }
            RxState::Sleep => {
                if i.block_lock && i.other {
                    self.go(t, RxState::Active);
                } else if d >= tqr && !i.energy {
                    self.go(t, RxState::LinkFail);
                    self.block_lock = false;
                } else if !i.block_lock && d < tqr {
                    self.go(t, RxState::Quiet);
                }
            }
            RxState::Quiet => {
                if i.energy {
                    self.go(t, RxState::Wake);
                } else if d >= tqr {
                    self.go(t, RxState::LinkFail);
                    self.block_lock = false;
                }
            }
            RxState::Wake => {
                if i.block_lock && i.other {
                    self.go(t, RxState::Active);
                } else if i.block_lock && i.li {
                    self.go(t, RxState::Sleep);
                } else if d >= lim("E7.twr", TWR_MAX as i64) as u64 {
                    self.wake_errors += 1;
                    self.go(t, RxState::Wtf);
                }
            }
            RxState::Wtf => {
                if i.block_lock && i.other {
                    self.go(t, RxState::Active);
                } else if i.block_lock && i.li {
                    self.go(t, RxState::Sleep);
                } else if d >= lim("E7.twtf", TWTF_MAX as i64) as u64 {
                    self.go(t, RxState::LinkFail);
                    self.block_lock = false;
                }
            }
            RxState::LinkFail => {
                self.block_lock = false;
                self.go(t, RxState::Active);
            }
        }
    }
}

/// Compares a receiving PCS's reported `rx_lpi_active`, `rx_mode == QUIET` and `block_lock` with the diagram (rule ETH-E7).
pub struct LpiRxJudge {
    pub log: Log<EeeRule>,
    pub model: LpiRx,
}

impl Default for LpiRxJudge {
    fn default() -> Self {
        LpiRxJudge::new()
    }
}

impl LpiRxJudge {
    pub fn new() -> LpiRxJudge {
        LpiRxJudge { log: Log::default(), model: LpiRx::new() }
    }

    /// One block time: TQR is 2 to 3 ms (Table 49-3), the model leaves SLEEP / QUIET at the minimum and the receiver may follow up to the maximum; TWR (11.5 us) and TWTF (10 ms) are
    /// maxima without a minimum: a receiver that has failed the link in WAKE / WTF earlier is accepted.
    pub fn sample(&mut self, t: Ps, i: &RxInput, lpi_active: bool, quiet: bool, block_lock: bool) {
        let mut next = self.model.clone();
        next.step(t, i);
        let matches = |m: &LpiRx| m.rx_lpi_active() == lpi_active && m.rx_mode_quiet() == quiet && m.block_lock == block_lock;
        if matches(&next) {
            self.model = next;
            return;
        }
        if matches(&self.model) && next.state == RxState::LinkFail && matches!(self.model.state, RxState::Sleep | RxState::Quiet) && self.model.time_in_state(t) < lim("E7.tqr_max", TQR.1 as i64) as u64 {
            return;
        }
        if matches!(self.model.state, RxState::Wake | RxState::Wtf) {
            let mut early = self.model.clone();
            early.force_link_fail(t);
            if matches(&early) {
                self.model = early;
                return;
            }
        }
        self.log.report(EeeRule::RxLpi, t, format!("receiver reports lpi_active {lpi_active} quiet {quiet} block_lock {block_lock}; the diagram is in {:?} (next {:?})", self.model.state, next.state));
        self.model = next;
    }
}

/// A scrambled LPI or idle block of a model transmitter (for tests and the Carcilator partner).
pub fn scrambled(scr: &mut Scrambler, b: &Block) -> Block {
    Block { hdr: b.hdr, payload: scr.scramble(b.payload) }
}
