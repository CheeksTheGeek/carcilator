// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flit Mode Data Link Layer engine: PCIe 6.0 4.2.3.4.2.1 (Flit Sequence Number and Retry Mechanism, pp.362-382). One flit per
//! call in each direction. Every state variable of the specification has a field of the same name (`NEXT_TX_FLIT_SEQ_NUM` ->
//! `next_tx_flit_seq_num`), and the Ack / Nak / Discard schedule actions are the named functions of 4.2.3.4.2.1.5.
//!
//! Interface to the layers around it:
//! * above: a [`TlpPacker`] supplies the 236 TLP bytes of a new payload flit, but only when the DLL accepts new TLPs (not during a
//!   replay, not above `MAX_UNACKNOWLEDGED_FLITS`); received TLP bytes come back in [`RxOut::deliver`] in sequence order;
//! * beside: the DLLP to put into DLP2..5 is passed in (arbitration among DLLPs is the caller's, 3.6.1 priorities);
//! * below: the 242-byte flit body goes to a [`crate::phy::FlitPhy`] (CRC, FEC, scrambling are the PHY's); an uncorrectable or
//!   CRC-failing flit arrives as "invalid".

use std::collections::VecDeque;

use crate::dlp::{DlpPayload, Dllp, Dlp, Flit, FlitKind, FlitMarker, FlitStatus, FlitUsage, ReplayCmd, SEQ_MOD};
use crate::stream::TlpPacker;

/// "mod 1023" subtraction of the specification (values 0..=1023; 1023 is congruent to 0).
pub fn sub(a: u16, b: u16) -> i32 {
    (a as i32 - b as i32).rem_euclid(SEQ_MOD)
}
/// Increment with rollover from 1023 to 1.
pub fn inc(x: u16) -> u16 {
    if x >= 1023 { 1 } else { x + 1 }
}
/// Decrement with rollover from 1 to 1023.
pub fn dec(x: u16) -> u16 {
    if x <= 1 { 1023 } else { x - 1 }
}

/// Configuration of one Port's DLL.
#[derive(Clone, Debug)]
pub struct DllConfig {
    /// MAX_UNACKNOWLEDGED_FLITS: the lesser of the TX Retry Buffer size and 511 (p.366).
    pub max_unacknowledged_flits: u16,
    /// Capacity of the RX Retry Buffer in flits (selective Nak). 0 disables Selective Nak.
    pub rx_retry_buffer_flits: usize,
    /// Choose Selective Nak when the RX Retry Buffer allows it (Nak Schedule 7 allows going back to Standard at any time).
    pub selective_nak: bool,
    /// True at 64.0 GT/s (FLIT_REPLAY_NUM steps by 1, rolls over at 111b); false at <= 32.0 GT/s (steps by 2, limit 110b).
    pub rate_64gt: bool,
    /// Replay timeout in flits (REPLAY_TIMEOUT_FLIT_COUNT threshold): 1500 = 2 x the 748 maximum OS interval (footnote 60).
    pub replay_timeout_flits: u16,
    /// Nak Ignore Window length in flit times. The specification gives "the lesser of measured Ack/Nak latency + 1 maximum SKP OS
    /// + 2 flits, or 300 ns"; this model counts flits: defined here.
    pub nak_ignore_window_flits: u32,
    /// Nak Schedule 4 choice: true = turn the Selective Nak into a Standard Nak when the RX Retry Buffer is full; false =
    /// continue with the Selective Nak and set RX_RETRY_BUFFER_OVERFLOW.
    pub overflow_to_standard: bool,
    /// Flits in the Sequence Number Handshake Phase before the Port must enter Recovery: 512 with 1b/1b, 256 otherwise (p.369).
    pub handshake_flit_limit: u32,
}

impl Default for DllConfig {
    fn default() -> Self {
        DllConfig {
            max_unacknowledged_flits: 511,
            rx_retry_buffer_flits: 64,
            selective_nak: true,
            rate_64gt: true,
            replay_timeout_flits: 1500,
            nak_ignore_window_flits: 6,
            overflow_to_standard: false,
            handshake_flit_limit: 512,
        }
    }
}

/// Flit exchange phase (4.2.3.4.2.1.1 .. 4.2.3.4.2.1.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// IDLE Flit Handshake Phase (LTSSM in Configuration.Idle / Recovery.Idle).
    IdleHandshake,
    /// Sequence Number Handshake Phase.
    SeqHandshake,
    /// Normal Flit Exchange Phase.
    Normal,
}

/// Nak type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NakType {
    /// STANDARD_NAK.
    Standard,
    /// SELECTIVE_NAK.
    Selective,
}

/// Why the DLL asks the LTSSM for Recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryReason {
    /// FLIT_REPLAY_NUM rollover (Replay Transmit Rule 2): "A REPLAY_NUM Rollover error is logged, the Port must enter Recovery".
    ReplayNumRollover,
    /// More than the allowed number of flits in the Sequence Number Handshake Phase (p.369).
    HandshakeTimeout,
}

/// Events the DLL reports (error log entries, 6.2, and requests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DllEvent {
    /// A Data Link Protocol Error would be logged (the named condition).
    DataLinkProtocolError(&'static str),
    /// Replay Timer Timeout error (Replay Schedule Rule 0).
    ReplayTimerTimeout,
    /// The DLL requests Recovery.
    EnterRecovery(RecoveryReason),
}

/// One flit stored in a retry buffer.
#[derive(Clone, Debug)]
pub struct Stored {
    /// Flit Sequence Number.
    pub seq: u16,
    /// 236 TLP bytes.
    pub tl: [u8; 236],
    /// Flit_Status.
    pub status: FlitStatus,
}

/// TLP bytes delivered upward.
#[derive(Clone, Debug)]
pub struct Delivered {
    /// Flit Sequence Number.
    pub seq: u16,
    /// 236 TLP bytes.
    pub tl: [u8; 236],
    /// Flit_Status of the flit.
    pub status: FlitStatus,
}

/// Result of receiving one flit.
#[derive(Clone, Debug, Default)]
pub struct RxOut {
    /// TLP bytes to hand to the Transaction Layer, in order. Empty when the flit was discarded.
    pub deliver: Vec<Delivered>,
    /// The DLP payload of a valid flit that was not discarded entirely (DLLP, Optimized_Update_FC or Flit_Marker status is
    /// already folded into `deliver`).
    pub dllp: Option<DlpPayload>,
    /// Name of the schedule action taken (for traces and tests), e.g. `"Ack Schedule 0"`.
    pub action: &'static str,
}

/// The DLL.
#[derive(Debug)]
pub struct Dll {
    /// Configuration.
    pub cfg: DllConfig,
    /// TX phase.
    pub tx_phase: Phase,
    /// RX phase.
    pub rx_phase: Phase,
    // ---- transmit state (names follow 4.2.3.4.2.1 "Flags and Counters")
    /// NEXT_TX_FLIT_SEQ_NUM.
    pub next_tx_flit_seq_num: u16,
    /// TX_ACKNAK_FLIT_SEQ_NUM.
    pub tx_acknak_flit_seq_num: u16,
    /// CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLITS.
    pub consecutive_tx_explicit_seq_num_flits: u8,
    /// CONSECUTIVE_TX_NAK_FLITS (saturates at 7).
    pub consecutive_tx_nak_flits: u8,
    /// ACKD_FLIT_SEQ_NUM.
    pub ackd_flit_seq_num: u16,
    /// REPLAY_SCHEDULED.
    pub replay_scheduled: bool,
    /// REPLAY_SCHEDULED_TYPE.
    pub replay_scheduled_type: NakType,
    /// REPLAY_IN_PROGRESS.
    pub replay_in_progress: bool,
    /// TX_REPLAY_FLIT_SEQ_NUM.
    pub tx_replay_flit_seq_num: u16,
    /// FLIT_REPLAY_NUM (3 bits).
    pub flit_replay_num: u8,
    /// REPLAY_TIMEOUT_FLIT_COUNT (saturates at 7FFh).
    pub replay_timeout_flit_count: u16,
    /// NAK_IGNORE_FLIT_SEQ_NUM.
    pub nak_ignore_flit_seq_num: u16,
    nak_ignore_window: u32,
    /// The TX Retry Buffer.
    pub tx_retry: VecDeque<Stored>,
    replay_next: u16,
    last_tx_payload: bool,
    last_nak_type: NakType,
    // ---- receive state
    /// NEXT_EXPECTED_RX_FLIT_SEQ_NUM.
    pub next_expected_rx_flit_seq_num: u16,
    /// IMPLICIT_RX_FLIT_SEQ_NUM.
    pub implicit_rx_flit_seq_num: u16,
    /// NON_IDLE_EXPLICIT_SEQ_NUM_FLIT_RCVD.
    pub non_idle_explicit_seq_num_flit_rcvd: bool,
    /// NAK_SCHEDULED.
    pub nak_scheduled: bool,
    /// NAK_SCHEDULED_TYPE.
    pub nak_scheduled_type: NakType,
    /// NAK_WITHDRAWAL_ALLOWED.
    pub nak_withdrawal_allowed: bool,
    /// NEXT_RX_FLIT_SEQ_NUM_TO_STORE.
    pub next_rx_flit_seq_num_to_store: u16,
    /// RX_RETRY_BUFFER_OVERFLOW.
    pub rx_retry_buffer_overflow: bool,
    /// RX_RETRY_BUFFER_LAST_FLIT_SEQ_NUM.
    pub rx_retry_buffer_last_flit_seq_num: u16,
    /// The RX Retry Buffer.
    pub rx_retry: VecDeque<Stored>,
    idle_run: u32,
    // ---- handshake bookkeeping
    hs_flits: u32,
    hs_rx_explicit_nonzero: bool,
    hs_tx_ack_nonzero: u32,
    hs_tx_explicit_nonzero: u32,
    /// Events since the last [`Dll::take_events`].
    pub events: Vec<DllEvent>,
    /// Counters for tests / statistics.
    pub stats: DllStats,
}

/// Statistics.
#[derive(Clone, Copy, Debug, Default)]
pub struct DllStats {
    /// Payload flits transmitted new.
    pub tx_payload: u64,
    /// Flits transmitted as replays.
    pub tx_replayed: u64,
    /// NOP flits transmitted.
    pub tx_nop: u64,
    /// Nak flits transmitted.
    pub tx_nak: u64,
    /// Invalid flits received.
    pub rx_invalid: u64,
    /// Standard / Selective replays started.
    pub replays_standard: u64,
    /// Selective replays started.
    pub replays_selective: u64,
    /// Replay timeouts.
    pub replay_timeouts: u64,
}

impl Dll {
    /// A DLL in DL_Inactive reset state.
    pub fn new(cfg: DllConfig) -> Dll {
        Dll::new_raw(cfg)
    }

    /// DL_Inactive: reset all state (the retry buffers are discarded, 3.2.1).
    pub fn reset_inactive(&mut self) {
        let cfg = self.cfg.clone();
        let stats = self.stats;
        *self = Dll { stats, ..Dll::new_raw(cfg) };
    }

    fn new_raw(cfg: DllConfig) -> Dll {
        Dll {
            cfg,
            tx_phase: Phase::IdleHandshake,
            rx_phase: Phase::IdleHandshake,
            next_tx_flit_seq_num: 1,
            tx_acknak_flit_seq_num: 1023,
            consecutive_tx_explicit_seq_num_flits: 0,
            consecutive_tx_nak_flits: 0,
            ackd_flit_seq_num: 1023,
            replay_scheduled: false,
            replay_scheduled_type: NakType::Standard,
            replay_in_progress: false,
            tx_replay_flit_seq_num: 0,
            flit_replay_num: 0,
            replay_timeout_flit_count: 0,
            nak_ignore_flit_seq_num: 0,
            nak_ignore_window: 0,
            tx_retry: VecDeque::new(),
            replay_next: 0,
            last_tx_payload: false,
            last_nak_type: NakType::Standard,
            next_expected_rx_flit_seq_num: 1,
            implicit_rx_flit_seq_num: 0,
            non_idle_explicit_seq_num_flit_rcvd: false,
            nak_scheduled: false,
            nak_scheduled_type: NakType::Standard,
            nak_withdrawal_allowed: false,
            next_rx_flit_seq_num_to_store: 0,
            rx_retry_buffer_overflow: false,
            rx_retry_buffer_last_flit_seq_num: 0,
            rx_retry: VecDeque::new(),
            idle_run: 0,
            hs_flits: 0,
            hs_rx_explicit_nonzero: false,
            hs_tx_ack_nonzero: 0,
            hs_tx_explicit_nonzero: 0,
            events: Vec::new(),
            stats: DllStats::default(),
        }
    }

    /// Re-enter the IDLE Flit Handshake Phase (LTSSM entered Configuration.Idle / Recovery.Idle): the handshake counters and the
    /// per-phase flags reset; the sequence state (retry buffer, counters) survives Recovery.
    pub fn enter_idle_handshake(&mut self) {
        self.tx_phase = Phase::IdleHandshake;
        self.rx_phase = Phase::IdleHandshake;
        self.consecutive_tx_explicit_seq_num_flits = 0;
        self.consecutive_tx_nak_flits = 0;
        self.non_idle_explicit_seq_num_flit_rcvd = false;
        self.idle_run = 0;
        self.hs_flits = 0;
        self.hs_rx_explicit_nonzero = false;
        self.hs_tx_ack_nonzero = 0;
        self.hs_tx_explicit_nonzero = 0;
    }

    /// The LTSSM entered L0: the transmitter moves to the Sequence Number Handshake Phase.
    pub fn ltssm_l0(&mut self) {
        if self.tx_phase == Phase::IdleHandshake {
            self.tx_phase = Phase::SeqHandshake;
        }
    }

    /// Take and clear the event list.
    pub fn take_events(&mut self) -> Vec<DllEvent> {
        std::mem::take(&mut self.events)
    }

    /// True when new TLPs may be accepted from the Transaction Layer (not replaying, below MAX_UNACKNOWLEDGED_FLITS, Normal phase).
    pub fn accepts_tlps(&self) -> bool {
        self.tx_phase == Phase::Normal && !self.replay_in_progress && !self.over_max_unacked()
    }

    fn over_max_unacked(&self) -> bool {
        sub(self.next_tx_flit_seq_num, self.ackd_flit_seq_num) > self.cfg.max_unacknowledged_flits as i32
    }

    // =====================================================================================================================
    // Transmit
    // =====================================================================================================================

    fn choose_cmd(&mut self) -> TxCmd {
        let nak_pending = self.nak_scheduled;
        let nak_cmd = |t: NakType| if t == NakType::Standard { TxCmd::StdNak } else { TxCmd::SelNak };
        match self.tx_phase {
            Phase::IdleHandshake => TxCmd::Idle,
            Phase::SeqHandshake => {
                if self.consecutive_tx_explicit_seq_num_flits < 3 {
                    TxCmd::Explicit
                } else if nak_pending {
                    nak_cmd(self.nak_scheduled_type)
                } else {
                    TxCmd::Ack
                }
            }
            Phase::Normal => {
                // a Nak that was started is sent at least three times in a row (p.370)
                if (1..3).contains(&self.consecutive_tx_nak_flits) {
                    return nak_cmd(self.last_nak_type);
                }
                let explicit_wanted = self.replay_scheduled
                    || self.replay_in_progress
                    || self.consecutive_tx_explicit_seq_num_flits > 0
                    || (!self.replay_scheduled && !self.replay_in_progress && self.nak_ignore_flit_seq_num != 0);
                let nak_ok = self.consecutive_tx_nak_flits == 0 || self.consecutive_tx_nak_flits > 2;
                if explicit_wanted && self.consecutive_tx_explicit_seq_num_flits < 3 && nak_ok {
                    TxCmd::Explicit
                } else if nak_pending {
                    nak_cmd(self.nak_scheduled_type)
                } else {
                    TxCmd::Ack
                }
            }
        }
    }

    fn replay_rate_limit_ok(&self) -> bool {
        if self.cfg.rate_64gt { self.flit_replay_num < 7 } else { self.flit_replay_num < 6 }
    }

    /// Produce the next flit to send. `dllp` is the DLP2..5 content the caller wants sent (it is overridden by the Flit_Marker of
    /// a flit with Flit_Status, which has the highest priority, 3.6.1); `new_status` is the Flit_Status for a new payload flit
    /// (a nullified or poisoned last TLP, 4.2.3.4.1).
    pub fn next_tx(&mut self, tl: &mut TlpPacker, dllp: Option<DlpPayload>, new_status: FlitStatus) -> Flit {
        // ---- timers
        if self.nak_ignore_window > 0 {
            self.nak_ignore_window -= 1;
        }
        if self.tx_phase == Phase::SeqHandshake {
            self.hs_flits += 1;
            if self.hs_flits > self.cfg.handshake_flit_limit {
                self.events.push(DllEvent::EnterRecovery(RecoveryReason::HandshakeTimeout));
                self.hs_flits = 0;
            }
        }
        // Replay Schedule Rule 0: replay timeout
        if self.replay_timeout_flit_count >= self.cfg.replay_timeout_flits && !self.replay_scheduled && !self.replay_in_progress && self.tx_phase == Phase::Normal {
            self.replay_scheduled = true;
            self.replay_scheduled_type = NakType::Standard;
            self.tx_replay_flit_seq_num = inc(self.ackd_flit_seq_num);
            self.consecutive_tx_explicit_seq_num_flits = 0;
            self.consecutive_tx_nak_flits = 0;
            self.replay_timeout_flit_count = 0;
            self.stats.replay_timeouts += 1;
            self.events.push(DllEvent::ReplayTimerTimeout);
        }
        let cmd = self.choose_cmd();
        if cmd == TxCmd::Idle {
            return Flit { tl: [0; 236], dlp: Dlp::idle() };
        }
        let (replay_cmd, explicit) = match cmd {
            TxCmd::Explicit => (ReplayCmd::Explicit, true),
            TxCmd::StdNak => (ReplayCmd::NakStandard, false),
            TxCmd::SelNak => (ReplayCmd::NakSelective, false),
            _ => (ReplayCmd::Ack, false),
        };

        // ---- decide the TLP bytes of this flit
        let mut start_replay = false;
        if explicit && self.consecutive_tx_explicit_seq_num_flits == 0 && self.replay_scheduled && !self.replay_in_progress {
            if self.replay_rate_limit_ok() {
                start_replay = true;
            } else {
                // Replay Transmit Rule 2: replay rollover
                self.flit_replay_num = if self.cfg.rate_64gt { 0 } else { (self.flit_replay_num + 2) & 7 };
                self.events.push(DllEvent::DataLinkProtocolError("REPLAY_NUM Rollover"));
                self.events.push(DllEvent::EnterRecovery(RecoveryReason::ReplayNumRollover));
                self.replay_scheduled = false;
            }
        }
        if start_replay {
            self.flit_replay_num = (self.flit_replay_num + if self.replay_scheduled_type == NakType::Standard && !self.cfg.rate_64gt { 2 } else { 1 }) & 7;
            self.replay_in_progress = true;
            self.replay_scheduled = false;
            self.replay_next = self.tx_replay_flit_seq_num;
            if self.replay_scheduled_type == NakType::Standard {
                self.stats.replays_standard += 1;
            } else {
                self.stats.replays_selective += 1;
            }
        }
        let mut seq_field;
        let flit_tl;
        let mut status = FlitStatus::None;
        let mut kind_payload = false;
        let mut was_replay = false;
        if self.replay_in_progress {
            // send the next stored flit
            let pos = self.tx_retry.iter().position(|e| e.seq == self.replay_next).or(if self.tx_retry.is_empty() { None } else { Some(0) });
            match pos {
                Some(p) => {
                    let e = self.tx_retry[p].clone();
                    flit_tl = e.tl;
                    status = e.status;
                    seq_field = e.seq;
                    kind_payload = true;
                    was_replay = true;
                    self.replay_next = inc(e.seq);
                    if self.nak_ignore_flit_seq_num != 0 && explicit && e.seq == inc(self.nak_ignore_flit_seq_num) {
                        self.nak_ignore_window = self.cfg.nak_ignore_window_flits;
                    }
                    let done = match self.replay_scheduled_type {
                        NakType::Selective => true,
                        NakType::Standard => p + 1 >= self.tx_retry.len(),
                    };
                    if done {
                        self.replay_in_progress = false;
                    }
                }
                None => {
                    // everything was acknowledged meanwhile
                    self.replay_in_progress = false;
                    flit_tl = [0; 236];
                    seq_field = 0;
                }
            }
            if !kind_payload {
                seq_field = dec(self.next_tx_flit_seq_num);
            }
        } else if self.accepts_tlps() && !tl.idle() {
            let f = tl.next_flit();
            if f.payload {
                flit_tl = f.bytes;
                status = new_status;
                seq_field = self.next_tx_flit_seq_num;
                kind_payload = true;
                self.tx_retry.push_back(Stored { seq: seq_field, tl: flit_tl, status });
                self.next_tx_flit_seq_num = inc(self.next_tx_flit_seq_num);
                self.stats.tx_payload += 1;
            } else {
                flit_tl = f.bytes;
                seq_field = dec(self.next_tx_flit_seq_num);
            }
        } else {
            flit_tl = [0; 236];
            seq_field = dec(self.next_tx_flit_seq_num);
        }
        if was_replay {
            self.stats.tx_replayed += 1;
        }
        // ---- DLP
        if !explicit {
            seq_field = self.tx_acknak_flit_seq_num;
        }
        let payload_dlp = if kind_payload && status != FlitStatus::None {
            Some(DlpPayload::FlitMarker(FlitMarker { status, ptm: false }))
        } else {
            dllp
        };
        let (special, dbytes) = match payload_dlp {
            None => (false, Dllp::Nop2.encode()),
            Some(DlpPayload::Dllp(d)) => (false, d.encode()),
            Some(DlpPayload::OptUpdateFc(o)) => (true, o.to_u32().to_be_bytes()),
            Some(DlpPayload::FlitMarker(m)) => (true, m.to_u32().to_be_bytes()),
        };
        let dlp = Dlp {
            usage: if kind_payload { FlitUsage::Payload } else { FlitUsage::IdleOrNop },
            prior_payload: self.last_tx_payload,
            dllp_special: special,
            replay: replay_cmd,
            seq: seq_field,
            dllp: dbytes,
        };
        // ---- counters
        if explicit {
            self.consecutive_tx_explicit_seq_num_flits = (self.consecutive_tx_explicit_seq_num_flits + 1).min(3);
        } else {
            self.consecutive_tx_explicit_seq_num_flits = 0;
        }
        if matches!(cmd, TxCmd::StdNak | TxCmd::SelNak) {
            self.consecutive_tx_nak_flits = (self.consecutive_tx_nak_flits + 1).min(7);
            self.last_nak_type = if cmd == TxCmd::StdNak { NakType::Standard } else { NakType::Selective };
            self.stats.tx_nak += 1;
        } else {
            self.consecutive_tx_nak_flits = 0;
        }
        if !self.tx_retry.is_empty() {
            self.replay_timeout_flit_count = (self.replay_timeout_flit_count + 1).min(0x7ff);
        }
        if !kind_payload {
            self.stats.tx_nop += 1;
        }
        self.last_tx_payload = kind_payload;
        if self.tx_phase == Phase::SeqHandshake {
            if explicit && seq_field != 0 {
                self.hs_tx_explicit_nonzero += 1;
            }
            if replay_cmd == ReplayCmd::Ack && seq_field != 0 && self.hs_rx_explicit_nonzero {
                self.hs_tx_ack_nonzero += 1;
            }
            if self.hs_tx_ack_nonzero >= 3 && self.hs_tx_explicit_nonzero >= 9 {
                self.tx_phase = Phase::Normal;
                self.rx_phase = Phase::Normal;
            }
        }
        Flit { tl: flit_tl, dlp }
    }

    // =====================================================================================================================
    // Receive
    // =====================================================================================================================

    /// Process one received flit. `body` is the 242 flit bytes if `valid` (CRC good after FEC), ignored otherwise.
    pub fn rx(&mut self, valid: bool, body: &[u8; 242]) -> RxOut {
        let mut out = RxOut::default();
        let flit = if valid { Some(Flit::from_body(body)) } else { None };
        // A reserved Flit Usage or Flit_Status makes the flit invalid (p.359).
        let flit = flit.filter(|f| match f.dlp.usage {
            FlitUsage::Reserved(_) => {
                self.events.push(DllEvent::DataLinkProtocolError("reserved Flit Usage"));
                false
            }
            _ => {
                if let DlpPayload::FlitMarker(FlitMarker { status: FlitStatus::Reserved, .. }) = f.dlp.dlp_payload() {
                    self.events.push(DllEvent::DataLinkProtocolError("reserved Flit_Status"));
                    false
                } else {
                    true
                }
            }
        });
        let Some(f) = flit else {
            self.stats.rx_invalid += 1;
            self.idle_run = 0;
            if self.rx_phase == Phase::IdleHandshake {
                out.action = "discard (idle handshake)";
                return out;
            }
            self.update_implicit(None);
            self.invalid_flit(&mut out);
            return out;
        };
        let kind = f.dlp.kind().expect("reserved usage filtered");
        // ---- IDLE Flit Handshake Phase: all flits discarded; two consecutive valid IDLE flits end it
        if self.rx_phase == Phase::IdleHandshake {
            if kind == FlitKind::Idle {
                self.idle_run += 1;
                if self.idle_run >= 2 {
                    self.rx_phase = Phase::SeqHandshake;
                }
            } else {
                self.idle_run = 0;
            }
            out.action = "discard (idle handshake)";
            return out;
        }
        if kind == FlitKind::Idle {
            if self.rx_phase == Phase::Normal {
                self.events.push(DllEvent::DataLinkProtocolError("IDLE flit in Normal Flit Exchange Phase"));
                out.action = "Flit Discard 2";
                self.nak_withdrawal_allowed = false;
                return out;
            }
            // Sequence Number Handshake Phase: the partner may still be sending IDLE flits; nothing to do
            out.action = "idle";
            return out;
        }
        let explicit = f.dlp.is_explicit();
        if explicit && f.dlp.seq != 0 && self.rx_phase == Phase::SeqHandshake {
            self.hs_rx_explicit_nonzero = true;
        }
        self.update_implicit(Some(&f));
        // ---- Ack / Nak carried by this flit (4.2.3.4.2.1.4)
        if f.dlp.replay.is_ack_nak() {
            self.process_ack_nak(f.dlp.replay, f.dlp.seq);
        }
        // ---- Ack / Nak / Discard rules for the TLP bytes (4.2.3.4.2.1.5)
        let is_nop = kind == FlitKind::Nop;
        let status = match f.dlp.dlp_payload() {
            DlpPayload::FlitMarker(m) => m.status,
            _ => FlitStatus::None,
        };
        self.valid_flit(&f, explicit, is_nop, status, &mut out);
        match f.dlp.dlp_payload() {
            DlpPayload::FlitMarker(_) => {}
            p => {
                if !out.action.starts_with("Flit Discard 1") && !out.action.starts_with("Flit Discard 2") {
                    out.dllp = Some(p);
                }
            }
        }
        out
    }

    /// IMPLICIT_RX_FLIT_SEQ_NUM Rules (p.368). `f` is `None` for an invalid flit.
    fn update_implicit(&mut self, f: Option<&Flit>) {
        let wd = self.nak_withdrawal_allowed;
        let Some(f) = f else {
            // invalid flit
            if self.non_idle_explicit_seq_num_flit_rcvd {
                self.implicit_rx_flit_seq_num = inc(self.implicit_rx_flit_seq_num);
            }
            return;
        };
        let kind = f.dlp.kind().expect("usage checked");
        let explicit = f.dlp.is_explicit();
        if kind == FlitKind::Idle || (explicit && f.dlp.seq == 0) {
            return;
        }
        if explicit {
            self.implicit_rx_flit_seq_num = f.dlp.seq;
            self.non_idle_explicit_seq_num_flit_rcvd = true;
            return;
        }
        // valid non-explicit flit
        if !self.non_idle_explicit_seq_num_flit_rcvd {
            return;
        }
        let prior = f.dlp.prior_payload;
        match kind {
            FlitKind::Nop => {
                if wd && !prior {
                    self.implicit_rx_flit_seq_num = dec(self.implicit_rx_flit_seq_num);
                }
            }
            FlitKind::Payload => {
                if !wd || prior {
                    self.implicit_rx_flit_seq_num = inc(self.implicit_rx_flit_seq_num);
                }
            }
            FlitKind::Idle => {}
        }
    }

    fn bad_sequence_number(&self) -> bool {
        sub(self.next_expected_rx_flit_seq_num, self.implicit_rx_flit_seq_num) > 511
    }
    fn bad_nop_sequence_number(&self) -> bool {
        self.bad_sequence_number() || self.implicit_rx_flit_seq_num == self.next_expected_rx_flit_seq_num
    }
    fn duplicate_sequence_number(&self) -> bool {
        sub(self.tx_acknak_flit_seq_num, self.implicit_rx_flit_seq_num) < 511
    }

    fn pick_nak_type(&self) -> NakType {
        if self.cfg.selective_nak && self.cfg.rx_retry_buffer_flits > 0 { NakType::Selective } else { NakType::Standard }
    }

    fn invalid_flit(&mut self, out: &mut RxOut) {
        if self.nak_scheduled {
            if self.nak_scheduled_type == NakType::Standard {
                // Flit Discard 1
                self.nak_withdrawal_allowed = false;
                out.action = "Flit Discard 1";
            } else {
                // Nak Schedule 6
                self.nak_scheduled_type = NakType::Standard;
                self.rx_retry_buffer_overflow = false;
                self.nak_withdrawal_allowed = false;
                self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
                self.rx_retry.clear();
                out.action = "Nak Schedule 6";
            }
        } else if self.nak_withdrawal_allowed {
            // Nak Schedule 1 (two consecutive invalid flits: Standard)
            self.nak_scheduled = true;
            self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
            self.nak_scheduled_type = NakType::Standard;
            self.nak_withdrawal_allowed = false;
            out.action = "Nak Schedule 1";
        } else {
            // Nak Schedule 0
            self.nak_withdrawal_allowed = true;
            out.action = "Nak Schedule 0";
        }
    }

    fn accept(&self, f: &Flit, status: FlitStatus, out: &mut RxOut) {
        out.deliver.push(Delivered { seq: self.implicit_rx_flit_seq_num, tl: f.tl, status });
    }

    fn valid_flit(&mut self, f: &Flit, explicit: bool, is_nop: bool, status: FlitStatus, out: &mut RxOut) {
        if self.rx_phase == Phase::Normal && explicit && f.dlp.seq == 0 {
            // Flit Discard 2
            self.events.push(DllEvent::DataLinkProtocolError("explicit sequence number 0 in Normal Flit Exchange Phase"));
            self.nak_withdrawal_allowed = false;
            out.action = "Flit Discard 2";
            return;
        }
        if self.nak_withdrawal_allowed {
            self.nak_withdrawal_allowed = false;
            if f.dlp.prior_payload {
                if is_nop {
                    // schedule a Standard or Selective Nak; NEXT_EXPECTED_RX_FLIT_SEQ_NUM does not change
                    self.nak_scheduled = true;
                    self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
                    self.nak_scheduled_type = self.pick_nak_type();
                    self.next_rx_flit_seq_num_to_store = inc(self.next_expected_rx_flit_seq_num);
                    out.action = "Nak (withdrawal expired, prior flit was payload)";
                } else if self.pick_nak_type() == NakType::Standard {
                    self.standard_nak_procedure(f, explicit, status, out);
                } else {
                    // schedule a Selective Nak for the flit that was invalid, then process this flit under it
                    self.nak_scheduled = true;
                    self.nak_scheduled_type = NakType::Selective;
                    self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
                    self.next_rx_flit_seq_num_to_store = inc(self.next_expected_rx_flit_seq_num);
                    self.selective_nak_procedure(f, explicit, status, out);
                }
            } else if self.bad_sequence_number() || self.bad_nop_sequence_number() {
                self.nak_schedule_2(out);
            } else {
                out.action = "Nak withdrawn";
                if (!is_nop && self.duplicate_sequence_number()) || is_nop {
                    self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
                    // TLP bytes discarded
                }
                if !is_nop && self.next_expected_rx_flit_seq_num == self.implicit_rx_flit_seq_num {
                    // Ack Schedule 3
                    self.tx_acknak_flit_seq_num = self.implicit_rx_flit_seq_num;
                    self.next_expected_rx_flit_seq_num = inc(self.implicit_rx_flit_seq_num);
                    self.accept(f, status, out);
                    out.action = "Ack Schedule 3";
                }
            }
        } else if is_nop {
            if self.bad_nop_sequence_number() {
                self.nak_schedule_2(out);
            } else {
                // Flit Discard 0
                self.nak_withdrawal_allowed = false;
                out.action = "Flit Discard 0";
            }
        } else if self.nak_scheduled {
            if self.nak_scheduled_type == NakType::Standard {
                self.standard_nak_procedure(f, explicit, status, out);
            } else {
                self.selective_nak_procedure(f, explicit, status, out);
            }
        } else if self.duplicate_sequence_number() {
            self.flit_discard_0(out);
        } else if self.bad_sequence_number() {
            self.nak_schedule_2(out);
        } else {
            // Ack Schedule 0: forward progress
            self.tx_acknak_flit_seq_num = self.next_expected_rx_flit_seq_num;
            self.next_expected_rx_flit_seq_num = inc(self.next_expected_rx_flit_seq_num);
            self.accept(f, status, out);
            out.action = "Ack Schedule 0";
        }
    }

    fn flit_discard_0(&mut self, out: &mut RxOut) {
        self.nak_withdrawal_allowed = false;
        out.action = "Flit Discard 0";
    }

    fn nak_schedule_2(&mut self, out: &mut RxOut) {
        self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
        self.nak_scheduled = true;
        self.nak_scheduled_type = NakType::Standard;
        self.rx_retry_buffer_last_flit_seq_num = 0;
        self.nak_withdrawal_allowed = false;
        out.action = "Nak Schedule 2";
    }

    fn standard_nak_procedure(&mut self, f: &Flit, explicit: bool, status: FlitStatus, out: &mut RxOut) {
        if self.duplicate_sequence_number() {
            if self.nak_scheduled {
                self.flit_discard_0(out);
            } else {
                self.nak_schedule_2(out);
            }
        } else if explicit && self.implicit_rx_flit_seq_num == self.next_expected_rx_flit_seq_num {
            // Ack Schedule 1
            self.nak_scheduled = false;
            self.tx_acknak_flit_seq_num = self.implicit_rx_flit_seq_num;
            self.next_expected_rx_flit_seq_num = inc(self.implicit_rx_flit_seq_num);
            self.accept(f, status, out);
            out.action = "Ack Schedule 1";
        } else if self.nak_scheduled {
            self.flit_discard_0(out);
        } else {
            self.nak_schedule_2(out);
        }
    }

    fn selective_nak_procedure(&mut self, f: &Flit, explicit: bool, status: FlitStatus, out: &mut RxOut) {
        if self.duplicate_sequence_number() {
            self.flit_discard_0(out);
        } else if explicit && self.implicit_rx_flit_seq_num == self.next_expected_rx_flit_seq_num {
            if self.rx_retry_buffer_overflow {
                // Nak Schedule 5
                self.nak_scheduled = true;
                self.nak_scheduled_type = NakType::Standard;
                self.tx_acknak_flit_seq_num = self.rx_retry_buffer_last_flit_seq_num;
                self.rx_retry_buffer_overflow = false;
                self.nak_withdrawal_allowed = false;
                self.next_expected_rx_flit_seq_num = inc(self.rx_retry_buffer_last_flit_seq_num);
                self.rx_retry_buffer_last_flit_seq_num = 0;
                self.accept(f, status, out);
                self.drain_rx_retry(out);
                out.action = "Nak Schedule 5";
            } else {
                // Ack Schedule 2
                self.nak_scheduled = false;
                self.accept(f, status, out);
                let n = self.implicit_rx_flit_seq_num;
                if self.rx_retry.is_empty() {
                    self.tx_acknak_flit_seq_num = n;
                    self.next_expected_rx_flit_seq_num = inc(n);
                } else {
                    self.tx_acknak_flit_seq_num = self.rx_retry_buffer_last_flit_seq_num;
                    self.next_expected_rx_flit_seq_num = inc(self.rx_retry_buffer_last_flit_seq_num);
                    self.drain_rx_retry(out);
                }
                self.rx_retry_buffer_last_flit_seq_num = 0;
                out.action = "Ack Schedule 2";
            }
        } else if self.implicit_rx_flit_seq_num == self.next_rx_flit_seq_num_to_store {
            if self.rx_retry.len() >= self.cfg.rx_retry_buffer_flits {
                // Nak Schedule 4
                if self.cfg.overflow_to_standard {
                    self.nak_scheduled_type = NakType::Standard;
                    self.tx_acknak_flit_seq_num = dec(self.next_expected_rx_flit_seq_num);
                    self.rx_retry.clear();
                    self.rx_retry_buffer_last_flit_seq_num = 0;
                } else {
                    self.rx_retry_buffer_overflow = true;
                }
                self.nak_withdrawal_allowed = false;
                out.action = "Nak Schedule 4";
            } else {
                // Nak Schedule 3: store
                self.rx_retry.push_back(Stored { seq: self.implicit_rx_flit_seq_num, tl: f.tl, status });
                self.rx_retry_buffer_last_flit_seq_num = self.implicit_rx_flit_seq_num;
                self.next_rx_flit_seq_num_to_store = inc(self.next_rx_flit_seq_num_to_store);
                self.nak_withdrawal_allowed = false;
                out.action = "Nak Schedule 3";
            }
        } else {
            self.nak_schedule_2(out);
        }
    }

    fn drain_rx_retry(&mut self, out: &mut RxOut) {
        while let Some(s) = self.rx_retry.pop_front() {
            out.deliver.push(Delivered { seq: s.seq, tl: s.tl, status: s.status });
        }
    }

    /// Received Ack and Nak Processing (4.2.3.4.2.1.4) plus Replay Schedule Rules 1 and 2.
    fn process_ack_nak(&mut self, cmd: ReplayCmd, n: u16) {
        if n == 0 {
            return;
        }
        let max = self.cfg.max_unacknowledged_flits as i32;
        if !(sub(dec(self.next_tx_flit_seq_num), n) <= max && sub(n, self.ackd_flit_seq_num) <= max) {
            self.events.push(DllEvent::DataLinkProtocolError("invalid Flit Sequence Number in Ack/Nak"));
            return;
        }
        // purge everything older than and including N
        let before = self.tx_retry.len();
        while let Some(front) = self.tx_retry.front() {
            if sub(n, front.seq) <= max {
                self.tx_retry.pop_front();
            } else {
                break;
            }
        }
        if self.tx_retry.len() != before {
            self.replay_timeout_flit_count = 0;
        }
        if sub(n, self.ackd_flit_seq_num) > 0 {
            self.flit_replay_num = 0;
            self.ackd_flit_seq_num = n;
        }
        match cmd {
            ReplayCmd::Ack => {
                self.nak_ignore_flit_seq_num = 0;
                if sub(n, self.tx_replay_flit_seq_num) < max {
                    self.tx_replay_flit_seq_num = 0;
                }
            }
            ReplayCmd::NakStandard | ReplayCmd::NakSelective => {
                let last = dec(self.next_tx_flit_seq_num);
                if n == last {
                    self.nak_ignore_flit_seq_num = n;
                }
                if n != self.nak_ignore_flit_seq_num && n != last {
                    self.nak_ignore_flit_seq_num = 0;
                }
                let window_active = self.nak_ignore_window > 0;
                let stored = self.tx_retry.iter().any(|e| e.seq == inc(n));
                // Replay Schedule Rule 1
                if stored && !self.replay_scheduled && !self.replay_in_progress && (self.nak_ignore_flit_seq_num != n || !window_active) {
                    self.replay_scheduled = true;
                    self.tx_replay_flit_seq_num = inc(n);
                    self.nak_ignore_flit_seq_num = n;
                    self.replay_scheduled_type = if cmd == ReplayCmd::NakStandard { NakType::Standard } else { NakType::Selective };
                } else if cmd == ReplayCmd::NakStandard
                    // Replay Schedule Rule 2
                    && n == self.tx_replay_flit_seq_num
                    && self.replay_scheduled
                    && !self.replay_in_progress
                    && self.replay_scheduled_type == NakType::Selective
                {
                    self.replay_scheduled_type = NakType::Standard;
                }
            }
            ReplayCmd::Explicit => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TxCmd {
    Idle,
    Explicit,
    StdNak,
    SelNak,
    Ack,
}
