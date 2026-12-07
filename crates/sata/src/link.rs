// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Link layer (clause 9): the idle, transmit, receive and power mode state machines of 9.6 (Figures 270 - 273), ALIGNP insertion
//! (9.4.7.3), repeated primitive suppression with CONTP (9.4.7) and the scrambled, CRC protected frame (9.5).
//!
//! One call of [`Link::step`] is one Dword time on the wire: it takes the Dword that arrives and returns the Dword to transmit.

use crate::code::*;
use std::collections::VecDeque;

/// States of the Link layer (names of 9.6, `LT*`, `LR*`, `LPM*`, `LS*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum L {
    Idle,
    SyncEscape,
    NoCommErr,
    NoComm,
    SendAlign,
    HlSendChkRdy,
    DlSendChkRdy,
    SendSof,
    SendData,
    RcvrHold,
    SendHold,
    SendCrc,
    SendEof,
    Wait,
    RcvChkRdy,
    RcvWaitFifo,
    RcvData,
    Hold,
    RcvHold,
    RcvEof,
    GoodCrc,
    GoodEnd,
    BadEnd,
    TpmPartial,
    TpmSlumber,
    PmOff,
    PmDeny,
    ChkPhyRdy,
    NoCommPower,
    WakeUp1,
    WakeUp2,
    NoPmnak,
}

/// What the Transport layer tells the Link layer about a received FIS (LR7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Unrecognized,
    Error,
}

/// What the Link layer tells the Transport layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// A frame has been received; `crc_ok` says whether its CRC was valid. `fis` is without the CRC Dword.
    RxFrame { fis: Vec<u32>, crc_ok: bool },
    /// The frame sent last completed with R_OKP (`true`) or R_ERRP (`false`).
    TxDone { ok: bool },
    /// The transmission failed: SYNCP escape, PHY not ready (the error notified to the Transport layer).
    TxFailed,
    /// A received frame was aborted (SYNCP in the middle of it, PHY not ready).
    RxAborted,
    /// PHYRDY was lost (L_NoCommErr).
    NoComm,
    /// The power mode request of the Transport layer was refused (PMNAKP) or aborted.
    PmNak,
    /// The Link layer reached the Partial / Slumber state it asked for.
    PmEntered,
    /// A PMREQ was accepted and the Link layer is going to Partial (`true`) or Slumber.
    PmAccepted(bool),
}

/// Knobs.
#[derive(Clone, Copy, Debug)]
pub struct LinkCfg {
    pub host: bool,
    /// Use CONTP for sustained primitives.
    pub cont: bool,
    /// Power management requests (PMREQ_PP / PMREQ_SP) are accepted.
    pub pm_enabled: bool,
    /// Per-Dword probability in 1/256 that the transmitter has no data ready (HOLDP), and that the receiver has no FIFO space (HOLDP).
    pub tx_stall: u8,
    pub rx_stall: u8,
    /// Probability in 1/256 that X_RDYP finds the receive FIFO full (L_RcvWaitFifo).
    pub fifo_busy: u8,
    pub seed: u32,
    /// PMACKP primitives sent in L_PMOff (4 to 16).
    pub pmack_count: u32,
    /// Dwords between the two ALIGNP pairs: ALIGNP are inserted every 254 + 2 = 256 Dwords (9.4.7.3).
    pub align_interval: u32,
    /// Defects (fault injection; one rule of the checker each).
    pub f: LinkFaults,
}

/// Link layer defects: each one makes exactly one rule of the checker speak.
#[derive(Clone, Copy, Debug)]
pub struct LinkFaults {
    /// XOR into the CRC Dword (E3), of Data FIS only when `crc_data_only` (T15 runs)
    pub crc_xor: u32,
    pub crc_data_only: bool,
    /// no X_RDYP before SOFP (L2)
    pub skip_xrdy: bool,
    /// SOFP one Dword after X_RDYP without waiting for R_RDYP (L1)
    pub no_rrdy_wait: bool,
    /// HOLDP is never answered (L4)
    pub no_holda: bool,
    /// the sender answers HOLDP only after this many more Dwords (L4)
    pub holda_delay: u32,
    /// R_OKP for every frame (L7)
    pub status_ok: bool,
    /// SYNCP straight after EOFP (L6)
    pub no_wtrm: bool,
    /// WTRMP goes on this many Dwords after the status (L8)
    pub wtrm_extra: u32,
    /// the sender ignores SYNCP in the middle of a frame (L9)
    pub ignore_escape: bool,
    /// the receiver escapes (SYNCP) after this many data Dwords (legal; 0: never)
    pub escape_at: u32,
    /// R_IPP goes on for 16 Dwords after a frame (L10)
    pub idle_prim: bool,
    /// one data Dword in L_IDLE after this many Dwords (L3; 0: never)
    pub stray_data: u32,
    /// the CRC Dword is left out (L5 for a one Dword FIS)
    pub no_crc: bool,
    /// single ALIGNP instead of a pair (E5)
    pub align_odd: bool,
    /// slots of a repeated primitive before CONTP (3: two copies then CONTP; 2 sends CONTP after one copy) (E7)
    pub cont_repeat: u32,
    /// CONTP also for primitives that are not on the list (E8)
    pub cont_any: bool,
    /// CONTP right after link-up (E9)
    pub cont_no_guard: bool,
}

impl Default for LinkFaults {
    fn default() -> Self {
        LinkFaults {
            crc_xor: 0,
            crc_data_only: false,
            skip_xrdy: false,
            no_rrdy_wait: false,
            no_holda: false,
            holda_delay: 0,
            status_ok: false,
            no_wtrm: false,
            wtrm_extra: 0,
            ignore_escape: false,
            escape_at: 0,
            idle_prim: false,
            stray_data: 0,
            no_crc: false,
            align_odd: false,
            cont_repeat: 3,
            cont_any: false,
            cont_no_guard: false,
        }
    }
}

impl LinkCfg {
    pub fn new(host: bool) -> LinkCfg {
        LinkCfg { host, cont: false, pm_enabled: true, tx_stall: 0, rx_stall: 0, fifo_busy: 0, seed: 1, pmack_count: 4, align_interval: 254, f: LinkFaults::default() }
    }
}

/// The Link layer of one end.
pub struct Link {
    pub cfg: LinkCfg,
    pub st: L,
    /// Transport request: a frame (FIS Dwords, no CRC) waiting for transmission, escape request, power requests.
    tx_req: Option<Vec<u32>>,
    tx_data: VecDeque<u32>,
    tx_scr: Scrambler,
    tx_crc: u32,
    rx_scr: Scrambler,
    rx_buf: Vec<u32>,
    rx_crc_ok: bool,
    verdict: Option<Verdict>,
    pub escape: bool,
    skip_crc: bool,
    crc_xor_now: u32,
    pub rx_abort_dmatp: bool,
    pm_req: Option<bool>,
    pm_wake: bool,
    /// The Partial / Slumber signals to the Phy (LPM5).
    pub partial: bool,
    pub slumber: bool,
    pub events: VecDeque<LinkEvent>,
    rxq: VecDeque<Rx>,
    last_rx: Rx,
    cont_on: bool,
    cont_prim: Option<Prim>,
    cont_scr: Scrambler,
    tx_prev: Option<Prim>,
    tx_repeat: u32,
    tx_in_cont: bool,
    stash: Option<Dword>,
    hold_wait: u32,
    odd_done: bool,
    wait_extra: u32,
    idle_junk: u32,
    idle_n: u64,
    rx_count: u32,
    align_pending: u32,
    since_align: u32,
    no_cont_until: u32,
    nonalign_sent: u32,
    pmack_sent: u32,
    pm_kind: bool,
    rng: u32,
    /// Counters for tests: Dwords sent and received (excluding ALIGNP), frames.
    pub stats: LinkStats,
    last_tx: Dword,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LinkStats {
    pub tx_frames: u64,
    pub rx_frames: u64,
    pub rx_crc_bad: u64,
    pub holds_sent: u64,
    pub holds_rcvd: u64,
    pub aligns: u64,
    pub conts: u64,
}

impl Link {
    pub fn new(cfg: LinkCfg) -> Link {
        Link {
            cfg,
            st: L::NoComm,
            tx_req: None,
            tx_data: VecDeque::new(),
            tx_scr: Scrambler::default(),
            tx_crc: CRC_INIT,
            rx_scr: Scrambler::default(),
            rx_buf: vec![],
            rx_crc_ok: false,
            verdict: None,
            escape: false,
            skip_crc: false,
            crc_xor_now: 0,
            rx_abort_dmatp: false,
            pm_req: None,
            pm_wake: false,
            partial: false,
            slumber: false,
            events: VecDeque::new(),
            rxq: VecDeque::new(),
            last_rx: Rx::Prim(Prim::Sync),
            cont_on: false,
            cont_prim: None,
            cont_scr: Scrambler::default(),
            tx_prev: None,
            tx_repeat: 0,
            tx_in_cont: false,
            stash: None,
            hold_wait: 0,
            odd_done: false,
            wait_extra: 0,
            idle_junk: 0,
            idle_n: 0,
            rx_count: 0,
            align_pending: 0,
            since_align: 0,
            no_cont_until: 0,
            nonalign_sent: 0,
            pmack_sent: 0,
            pm_kind: false,
            rng: cfg.seed | 1,
            stats: LinkStats::default(),
            last_tx: Prim::Sync.dword(),
        }
    }

    fn rand(&mut self) -> u8 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 11) as u8
    }

    /// The Transport layer asks for the transmission of a FIS. Returns false when a transmission is already pending.
    pub fn send_frame(&mut self, fis: Vec<u32>) -> bool {
        if self.tx_req.is_some() {
            return false;
        }
        self.tx_req = Some(fis);
        true
    }

    /// Take back a frame whose transmission has not started (the Transport layer gives way to a frame it receives: HT_CmdFIS 3).
    pub fn retract(&mut self) -> Option<Vec<u32>> {
        match self.st {
            L::SendSof | L::SendData | L::RcvrHold | L::SendHold | L::SendCrc | L::SendEof | L::Wait | L::SyncEscape => None,
            st => {
                let f = self.tx_req.take()?;
                if matches!(st, L::HlSendChkRdy | L::DlSendChkRdy) {
                    self.st = L::Idle;
                }
                Some(f)
            }
        }
    }

    /// True when the Link layer has a frame to send or is sending one.
    pub fn tx_busy(&self) -> bool {
        self.tx_req.is_some() || !matches!(self.st, L::Idle)
    }

    /// The Transport layer's verdict on a frame whose CRC was good (LR7).
    pub fn verdict(&mut self, v: Verdict) {
        self.verdict = Some(v);
    }

    /// The Transport layer asks to go to Partial (`false`) or Slumber (`true`).
    pub fn request_pm(&mut self, slumber: bool) {
        self.pm_req = Some(slumber);
    }

    /// The Transport layer asks to leave Partial / Slumber.
    pub fn wakeup(&mut self) {
        self.pm_wake = true;
    }

    /// Whether the Link layer is in a state where it has stopped transmitting words (the Phy is quiescent).
    pub fn quiescent(&self) -> bool {
        matches!(self.st, L::ChkPhyRdy | L::NoCommPower)
    }

    fn ready(&mut self) -> bool {
        let p = self.cfg.tx_stall;
        p == 0 || self.rand() >= p
    }

    fn fifo_space(&mut self) -> bool {
        let p = self.cfg.rx_stall;
        p == 0 || self.rand() >= p
    }

    fn reset_frame(&mut self) {
        self.tx_data.clear();
        self.rx_buf.clear();
        self.verdict = None;
    }

    /// The Dword the current state transmits.
    fn out(&mut self) -> Dword {
        match self.st {
            L::Idle => {
                self.idle_n += 1;
                if self.idle_junk > 0 {
                    self.idle_junk -= 1;
                    Prim::RIp.dword()
                } else if self.cfg.f.stray_data != 0 && self.idle_n == u64::from(self.cfg.f.stray_data) {
                    Dword::data(0xA5A5_A5A5)
                } else {
                    Prim::Sync.dword()
                }
            }
            L::SyncEscape | L::RcvWaitFifo | L::NoPmnak => Prim::Sync.dword(),
            L::HlSendChkRdy | L::DlSendChkRdy => Prim::XRdy.dword(),
            L::SendSof => Prim::Sof.dword(),
            L::SendData => {
                let w = self.tx_data.pop_front().unwrap_or(0);
                self.tx_crc = crc_dword(self.tx_crc, w);
                Dword::data(w ^ self.tx_scr.next_dword())
            }
            L::RcvrHold | L::RcvHold => {
                if self.st == L::RcvHold && self.rx_abort_dmatp {
                    Prim::Dmat.dword()
                } else if self.cfg.f.no_holda && self.st == L::RcvHold {
                    // the receiver does not answer the sender's HOLDP: it goes on with its R_IP of L_RcvData (SYNCP here would be an escape that ends the frame, and the
                    // sender's data after it a second defect: SATA-L3)
                    Prim::RIp.dword()
                } else if self.cfg.f.no_holda {
                    // the sender does not answer the receiver's HOLDP: it goes on with the frame's data as in L_SendData (same reason)
                    let w = self.tx_data.pop_front().unwrap_or(0);
                    self.tx_crc = crc_dword(self.tx_crc, w);
                    Dword::data(w ^ self.tx_scr.next_dword())
                } else {
                    Prim::HoldA.dword()
                }
            }
            L::SendHold | L::Hold => Prim::Hold.dword(),
            L::SendCrc => Dword::data((self.tx_crc ^ self.crc_xor_now) ^ self.tx_scr.next_dword()),
            L::SendEof => Prim::Eof.dword(),
            L::Wait => Prim::Wtrm.dword(),
            L::RcvChkRdy => Prim::RRdy.dword(),
            L::RcvData => {
                if self.rx_abort_dmatp {
                    Prim::Dmat.dword()
                } else {
                    Prim::RIp.dword()
                }
            }
            L::RcvEof | L::GoodCrc => Prim::RIp.dword(),
            L::GoodEnd => Prim::ROk.dword(),
            L::BadEnd => {
                if self.cfg.f.status_ok {
                    Prim::ROk.dword()
                } else {
                    Prim::RErr.dword()
                }
            }
            L::TpmPartial => Prim::PmReqP.dword(),
            L::TpmSlumber => Prim::PmReqS.dword(),
            L::PmOff => Prim::PmAck.dword(),
            L::PmDeny => Prim::PmNak.dword(),
            L::NoComm | L::SendAlign | L::WakeUp2 | L::NoCommErr | L::WakeUp1 | L::ChkPhyRdy | L::NoCommPower => Prim::Align.dword(),
        }
    }

    fn fail_tx(&mut self) {
        self.reset_frame();
        self.tx_req = None;
        self.events.push_back(LinkEvent::TxFailed);
    }

    fn fail_rx(&mut self) {
        self.reset_frame();
        self.events.push_back(LinkEvent::RxAborted);
    }

    fn no_comm(&mut self, tx: bool, rx: bool) {
        if tx {
            self.fail_tx();
        }
        if rx {
            self.fail_rx();
        }
        self.events.push_back(LinkEvent::NoComm);
        self.st = L::NoCommErr;
    }

    /// State transition on one received Dword (the tables of 9.6.2 - 9.6.5).
    fn next(&mut self, rx: Rx, phyrdy: bool) {
        let is = |p: Prim| rx == Rx::Prim(p);
        if self.st == L::NoComm || self.st == L::NoCommErr {
            // LS1, LS2
            if self.st == L::NoCommErr {
                self.st = L::NoComm;
            } else if phyrdy {
                self.st = L::SendAlign;
            }
            return;
        }
        if !phyrdy && !matches!(self.st, L::ChkPhyRdy | L::NoCommPower | L::WakeUp1 | L::WakeUp2 | L::SendAlign) {
            let (t, r) = match self.st {
                L::HlSendChkRdy | L::DlSendChkRdy | L::SendSof | L::SendData | L::RcvrHold | L::SendHold | L::SendCrc | L::SendEof | L::Wait | L::SyncEscape => (true, false),
                L::RcvChkRdy | L::RcvWaitFifo | L::RcvData | L::Hold | L::RcvHold | L::RcvEof | L::GoodCrc => (false, true),
                _ => (false, false),
            };
            self.no_comm(t, r);
            return;
        }
        match self.st {
            L::Idle => {
                if self.tx_req.is_some() && self.cfg.f.skip_xrdy {
                    self.start_sof();
                } else if self.tx_req.is_some() {
                    // L1:1: a request of the Transport layer comes before the X_RDYP of the other end (L1:4)
                    self.st = if self.cfg.host { L::HlSendChkRdy } else { L::DlSendChkRdy };
                } else if self.pm_req.is_some() {
                    self.st = if self.pm_req == Some(true) { L::TpmSlumber } else { L::TpmPartial };
                    self.pm_req = None;
                } else if is(Prim::XRdy) {
                    self.begin_rx_wait();
                } else if is(Prim::PmReqP) || is(Prim::PmReqS) {
                    self.pm_kind = is(Prim::PmReqS);
                    if self.cfg.pm_enabled {
                        self.pmack_sent = 0;
                        self.st = L::PmOff;
                    } else {
                        self.st = L::PmDeny;
                    }
                }
            }
            L::SyncEscape => {
                if is(Prim::XRdy) || is(Prim::Sync) {
                    self.st = L::Idle;
                }
            }
            L::SendAlign => self.st = if phyrdy { L::Idle } else { L::NoCommErr },
            // ---- transmit (9.6.3)
            L::HlSendChkRdy | L::DlSendChkRdy if self.cfg.f.no_rrdy_wait => self.start_sof(),
            L::HlSendChkRdy => {
                if is(Prim::RRdy) {
                    self.start_sof();
                } else if is(Prim::XRdy) {
                    // LT1:2: both ends want the link, the host gives way
                    self.begin_rx_wait();
                }
            }
            L::DlSendChkRdy => {
                if is(Prim::RRdy) {
                    self.start_sof();
                }
            }
            L::SendSof => {
                if is(Prim::Sync) {
                    self.fail_tx();
                    self.st = L::Idle;
                } else {
                    self.st = if self.ready() { L::SendData } else { L::SendHold };
                }
            }
            L::SendData | L::RcvrHold | L::SendHold => {
                let more = !self.tx_data.is_empty();
                if self.escape {
                    self.escape = false;
                    self.fail_tx();
                    self.st = L::SyncEscape;
                } else if is(Prim::Sync) && !self.cfg.f.ignore_escape {
                    self.fail_tx();
                    self.st = L::Idle;
                } else if is(Prim::Dmat) {
                    self.st = L::SendCrc;
                    self.tx_data.clear();
                } else if !more {
                    // data transmit complete
                    self.st = if self.skip_crc { L::SendEof } else { L::SendCrc };
                } else if self.st == L::SendData {
                    self.st = if is(Prim::Hold) && self.hold_wait < self.cfg.f.holda_delay {
                        self.hold_wait += 1;
                        L::SendData
                    } else if is(Prim::Hold) {
                        self.hold_wait = 0;
                        L::RcvrHold
                    } else if !self.ready() {
                        L::SendHold
                    } else {
                        L::SendData
                    };
                } else if self.st == L::RcvrHold {
                    self.st = if is(Prim::Hold) || rx == Rx::Bad {
                        L::RcvrHold
                    } else if self.ready() {
                        L::SendData
                    } else {
                        L::SendHold
                    };
                } else {
                    // L_SendHold
                    self.st = if is(Prim::Hold) {
                        L::RcvrHold
                    } else if self.ready() {
                        L::SendData
                    } else {
                        L::SendHold
                    };
                }
                if self.st == L::SendHold {
                    self.stats.holds_sent += 1;
                }
                if is(Prim::Hold) {
                    self.stats.holds_rcvd += 1;
                }
            }
            L::SendCrc | L::SendEof => {
                if is(Prim::Sync) {
                    self.fail_tx();
                    self.st = L::Idle;
                } else if self.st == L::SendEof && self.cfg.f.no_wtrm {
                    // a defective sender that does not wait for the status
                    self.reset_frame();
                    self.tx_req = None;
                    self.events.push_back(LinkEvent::TxDone { ok: true });
                    self.st = L::Idle;
                } else {
                    self.st = if self.st == L::SendCrc { L::SendEof } else { L::Wait };
                }
            }
            L::Wait => {
                if (is(Prim::ROk) || is(Prim::RErr)) && self.wait_extra < self.cfg.f.wtrm_extra {
                    self.wait_extra += 1;
                } else if is(Prim::ROk) || is(Prim::RErr) {
                    self.wait_extra = 0;
                    let ok = is(Prim::ROk);
                    self.reset_frame();
                    self.tx_req = None;
                    self.stats.tx_frames += 1;
                    self.events.push_back(LinkEvent::TxDone { ok });
                    self.st = L::Idle;
                } else if is(Prim::Sync) {
                    self.fail_tx();
                    self.st = L::Idle;
                }
            }
            // ---- receive (9.6.4)
            L::RcvChkRdy => {
                if is(Prim::Sof) {
                    self.rx_buf.clear();
                    self.rx_count = 0;
                    self.rx_scr.reset();
                    self.st = L::RcvData;
                } else if !is(Prim::XRdy) {
                    self.st = L::Idle;
                }
            }
            L::RcvWaitFifo => {
                if is(Prim::XRdy) {
                    if self.cfg.fifo_busy == 0 || self.rand() >= self.cfg.fifo_busy {
                        self.st = L::RcvChkRdy;
                    }
                } else {
                    self.st = L::Idle;
                }
            }
            L::RcvData | L::Hold | L::RcvHold => self.rx_data(rx),
            L::RcvEof => {
                self.crc_check();
                self.st = if self.rx_crc_ok { L::GoodCrc } else { L::BadEnd };
                if !self.rx_crc_ok {
                    self.stats.rx_crc_bad += 1;
                    let fis = self.take_rx();
                    self.events.push_back(LinkEvent::RxFrame { fis, crc_ok: false });
                } else {
                    let fis = self.take_rx();
                    self.events.push_back(LinkEvent::RxFrame { fis, crc_ok: true });
                }
            }
            L::GoodCrc => {
                if is(Prim::Sync) {
                    self.st = L::Idle;
                } else {
                    match self.verdict.take() {
                        Some(Verdict::Good) => self.st = L::GoodEnd,
                        Some(_) => self.st = L::BadEnd,
                        None => {}
                    }
                }
            }
            L::GoodEnd | L::BadEnd => {
                if is(Prim::Sync) {
                    self.stats.rx_frames += 1;
                    self.st = L::Idle;
                }
            }
            // ---- power (9.6.5)
            L::TpmPartial | L::TpmSlumber => {
                if is(Prim::PmAck) {
                    self.events.push_back(LinkEvent::PmEntered);
                    if self.st == L::TpmSlumber {
                        self.slumber = true;
                    } else {
                        self.partial = true;
                    }
                    self.st = L::ChkPhyRdy;
                } else if is(Prim::XRdy) {
                    self.events.push_back(LinkEvent::PmNak);
                    self.begin_rx_wait();
                } else if is(Prim::Sync) || is(Prim::ROk) {
                } else if is(Prim::PmNak) {
                    self.events.push_back(LinkEvent::PmNak);
                    self.st = L::NoPmnak;
                } else if is(Prim::PmReqP) || is(Prim::PmReqS) {
                    if self.cfg.host {
                        self.st = L::Idle;
                    }
                } else {
                    self.events.push_back(LinkEvent::PmNak);
                    self.st = L::Idle;
                }
            }
            L::PmOff => {
                self.pmack_sent += 1;
                if self.pmack_sent >= self.cfg.pmack_count {
                    self.events.push_back(LinkEvent::PmAccepted(!self.pm_kind));
                    if self.pm_kind {
                        self.slumber = true;
                    } else {
                        self.partial = true;
                    }
                    self.st = L::ChkPhyRdy;
                }
            }
            L::PmDeny => {
                if !(is(Prim::PmReqP) || is(Prim::PmReqS)) {
                    self.st = L::Idle;
                }
            }
            L::ChkPhyRdy => {
                if !phyrdy {
                    // the Phy has lost the line: the elastic buffer and the CONTP state are flushed (a sustained PMREQ must not be replayed after the wake)
                    self.rxq.clear();
                    self.last_rx = Rx::Prim(Prim::Align);
                    self.cont_on = false;
                    self.cont_prim = None;
                    self.st = L::NoCommPower;
                }
            }
            L::NoCommPower => {
                if self.pm_wake {
                    self.pm_wake = false;
                    self.st = L::WakeUp1;
                    self.partial = false;
                    self.slumber = false;
                }
            }
            L::WakeUp1 => {
                self.partial = false;
                self.slumber = false;
                if phyrdy {
                    self.st = L::WakeUp2;
                }
            }
            L::WakeUp2 => {
                if phyrdy {
                    self.st = L::Idle;
                    self.no_cont_until = self.nonalign_sent + 10;
                } else {
                    self.st = L::NoCommErr;
                }
            }
            L::NoPmnak => {
                if !is(Prim::PmNak) {
                    self.st = L::Idle;
                }
            }
            L::NoComm | L::NoCommErr => {}
        }
    }

    fn begin_rx_wait(&mut self) {
        let busy = self.cfg.fifo_busy != 0 && self.rand() < self.cfg.fifo_busy;
        self.st = if busy { L::RcvWaitFifo } else { L::RcvChkRdy };
    }

    fn start_sof(&mut self) {
        let fis = self.tx_req.clone().unwrap_or_default();
        // defects of the frame: no CRC on a one Dword FIS (L5), CRC error on every frame or on Data FIS only (E3, T15)
        self.skip_crc = self.cfg.f.no_crc && fis.len() == 1;
        let is_data = fis.first().map(|w| *w as u8 == 0x46).unwrap_or(false);
        self.crc_xor_now = if self.cfg.f.crc_data_only && !is_data { 0 } else { self.cfg.f.crc_xor };
        self.tx_data = fis.into();
        self.tx_scr.reset();
        self.tx_crc = CRC_INIT;
        self.st = L::SendSof;
    }

    fn take_rx(&mut self) -> Vec<u32> {
        let mut v = std::mem::take(&mut self.rx_buf);
        v.pop();
        v
    }

    fn crc_check(&mut self) {
        let n = self.rx_buf.len();
        self.rx_crc_ok = n >= 2 && {
            let crc = crc_fis(&self.rx_buf[..n - 1]);
            crc == self.rx_buf[n - 1] && n - 1 <= 2063
        };
    }

    fn rx_data(&mut self, rx: Rx) {
        let is = |p: Prim| rx == Rx::Prim(p);
        if self.escape {
            self.escape = false;
            self.fail_rx();
            self.st = L::SyncEscape;
            return;
        }
        match self.st {
            L::RcvData => {
                if is(Prim::Hold) {
                    self.st = L::RcvHold;
                } else if is(Prim::Eof) {
                    self.st = L::RcvEof;
                } else if is(Prim::Wtrm) {
                    self.fail_rx();
                    self.st = L::BadEnd;
                } else if is(Prim::Sync) {
                    self.fail_rx();
                    self.st = L::Idle;
                } else if let Rx::Data(v) = rx {
                    let w = v ^ self.rx_scr.next_dword();
                    self.rx_buf.push(w);
                    self.rx_count += 1;
                    if self.cfg.f.escape_at != 0 && self.rx_count == self.cfg.f.escape_at {
                        self.escape = true;
                    }
                    if !self.fifo_space() {
                        self.st = L::Hold;
                    }
                }
            }
            L::Hold => {
                if is(Prim::Eof) {
                    self.st = L::RcvEof;
                } else if is(Prim::Sync) {
                    self.fail_rx();
                    self.st = L::Idle;
                } else if self.fifo_space() {
                    self.st = if is(Prim::Hold) { L::RcvHold } else { L::RcvData };
                    if let (Rx::Data(v), L::RcvData) = (rx, self.st) {
                        let w = v ^ self.rx_scr.next_dword();
                        self.rx_buf.push(w);
                    }
                } else if let Rx::Data(v) = rx {
                    // data that was already on its way when HOLDP went out (9.4.9): it is kept
                    let w = v ^ self.rx_scr.next_dword();
                    self.rx_buf.push(w);
                }
            }
            _ => {
                // L_RcvHold
                if is(Prim::Hold) {
                } else if is(Prim::Eof) {
                    self.st = L::RcvEof;
                } else if is(Prim::Sync) {
                    self.fail_rx();
                    self.st = L::Idle;
                } else {
                    self.st = L::RcvData;
                    if let Rx::Data(v) = rx {
                        let w = v ^ self.rx_scr.next_dword();
                        self.rx_buf.push(w);
                    }
                }
            }
        }
        if rx_data_len_exceeded(&self.rx_buf) {
            // a frame of more than 2 064 Dwords never ends well (9.5.1): the CRC check fails it
            self.rx_buf.truncate(2100);
        }
    }

    /// Feed one Dword slot of the wire. `rx` is the Dword that arrives (an ALIGNP is stripped here), `phyrdy` the Phy status; the result is the Dword to
    /// transmit in the same slot.
    pub fn step(&mut self, rx: Dword, phyrdy: bool) -> Dword {
        // reception: ALIGNP are dropped, CONTP replaces the following junk with the repeated primitive
        match classify(rx) {
            Rx::Prim(Prim::Align) => self.stats.aligns += 1,
            Rx::Prim(Prim::Cont) => {
                self.cont_on = true;
                self.stats.conts += 1;
            }
            Rx::Prim(p) => {
                self.cont_on = false;
                self.cont_prim = if p.contable() { Some(p) } else { None };
                self.rxq.push_back(Rx::Prim(p));
            }
            other => {
                if self.cont_on {
                    if let Some(p) = self.cont_prim {
                        self.rxq.push_back(Rx::Prim(p));
                    }
                } else {
                    self.rxq.push_back(other);
                }
            }
        }
        // transmission: a pending ALIGNP pair takes the slot
        if self.align_pending > 0 {
            self.align_pending -= 1;
            return self.sent(Prim::Align.dword());
        }
        if let Some(w) = self.stash.take() {
            // the Dword that waited behind the primitive that ended a CONTP run
            self.since_align += 1;
            if self.since_align >= self.cfg.align_interval {
                self.since_align = 0;
                self.align_pending = 2;
            }
            return self.sent(w);
        }
        let rx_eff = match self.rxq.pop_front() {
            Some(r) => r,
            None => match self.last_rx {
                // an elastic buffer underrun repeats a sustained primitive and is neutral otherwise
                Rx::Prim(p) if p.contable() => Rx::Prim(p),
                _ => Rx::Prim(Prim::Align),
            },
        };
        self.last_rx = rx_eff;
        let st0 = self.st;
        let mut w = if !phyrdy && matches!(st0, L::NoComm | L::NoCommErr | L::SendAlign) { Prim::Align.dword() } else { self.out() };
        self.next(rx_eff, phyrdy);
        if matches!(st0, L::SendAlign | L::WakeUp2) && self.st == L::Idle {
            self.no_cont_until = self.nonalign_sent + 10;
        }
        if matches!(st0, L::GoodEnd | L::BadEnd) && self.st == L::Idle && self.cfg.f.idle_prim {
            self.idle_junk = 16;
        }
        if self.st != L::Idle {
            self.idle_n = 0;
        }
        // CONTP for sustained primitives (9.4.7.1: at least twice before CONTP; not in the first 10 Dwords after link-up)
        if self.cfg.cont {
            if let Rx::Prim(p) = classify(w) {
                if (p.contable() || self.cfg.f.cont_any) && self.tx_prev == Some(p) {
                    self.tx_repeat += 1;
                    if self.tx_in_cont {
                        w = Dword::data(self.cont_scr.next_dword());
                    } else if self.tx_repeat >= self.cfg.f.cont_repeat && (self.nonalign_sent >= self.no_cont_until || self.cfg.f.cont_no_guard) {
                        w = Prim::Cont.dword();
                        self.tx_in_cont = true;
                    }
                } else {
                    self.tx_prev = Some(p);
                    self.tx_repeat = 1;
                    self.tx_in_cont = false;
                }
            } else {
                // data after a CONTP run: a primitive ends the junk first (9.4.7.2), the data Dword follows
                if self.tx_in_cont {
                    if let Some(p) = self.tx_prev {
                        self.stash = Some(w);
                        w = p.dword();
                    }
                }
                self.tx_prev = None;
                self.tx_repeat = 0;
                self.tx_in_cont = false;
            }
        }
        self.since_align += 1;
        if self.since_align >= self.cfg.align_interval && !matches!(st0, L::NoComm | L::NoCommErr) {
            self.since_align = 0;
            // a single ALIGNP happens once (a defect that recurs would change the Dword balance of both ends for good)
            self.align_pending = if self.cfg.f.align_odd && !self.odd_done { 1 } else { 2 };
            self.odd_done |= self.cfg.f.align_odd;
        }
        self.sent(w)
    }

    fn sent(&mut self, w: Dword) -> Dword {
        if classify(w) != Rx::Prim(Prim::Align) {
            self.nonalign_sent += 1;
        }
        self.last_tx = w;
        w
    }
}

fn rx_data_len_exceeded(b: &[u32]) -> bool {
    b.len() > 4096
}
