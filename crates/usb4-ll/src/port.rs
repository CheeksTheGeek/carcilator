// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB4 Port: Lane Initialization (USB4 4.1.2), the Lane Adapter state machine (4.2.1) for Gen 2 / Gen 3 and Gen 4, Lane Bonding, CL0s / CL1 / CL2,
//! asymmetric transitions, Gen 4 Link Recovery and compliance. It is the reference link partner of the Rust tests and the model behind the Carcilator foreign
//! module; the SystemVerilog partner in `rtl/usb4_ll_ref` implements the clean-path subset.
//!
//! Time contract (as `periph`): `step(t_ps, rx_pins) -> tx_pins` is called once per `lclk` and the result depends on the pins and on `t`.

use crate::enc23::{self, Os, Ts};
use crate::gen4::{self, Ctl, TsKind};
use crate::lane::*;
use crate::line::*;
use crate::sb::{self, lc, EltKind, LtKind, SbRegs, Txn};
use crate::sbp::{SbEv, SbPort};
use crate::t::*;
use std::collections::VecDeque;

mod clx;
mod rec;
pub use rec::Rec;
mod asym;
pub mod rxc;
pub use asym::AsymSt;
mod clx4;
mod train;
pub use clx4::{C4St, X0s};
pub use clx::{Clx, ClxSt};

/// Fault injection used by the negative tests and the fault runs (`+FAULT=n` of the testbench); each fault is local to one behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Faults {
    /// 0 none; see `Fault` constants.
    pub id: u32,
}

/// Fault ids (shared by the Rust port and the SystemVerilog partner). Their rule is in docs/ref/usb4-ll/rules.md.
pub mod fault {
    pub const NONE: u32 = 0;
    /// TS1 carries the wrong Lane Number (U4L-C3).
    pub const TS1_WRONG_LANE: u32 = 1;
    /// Only 4 TS1 are sent before TS2 (U4L-T3).
    pub const FEW_TS1: u32 = 2;
    /// Only 2 TS2 are sent before CL0 (U4L-T4).
    pub const FEW_TS2: u32 = 3;
    /// No LT_Resume Transaction (U4L-I6).
    pub const NO_LT_RESUME: u32 = 4;
    /// The Broadcast RT announces Gen 2 although the decision is Gen 3 (U4L-I5).
    pub const WRONG_GEN_BCAST: u32 = 5;
    /// The Device Router drives SBTX high before it saw tConnectRx of high SBRX (U4L-I1).
    pub const UFP_EARLY_HIGH: u32 = 6;
    /// Phase 3 does not read the Link Partner's register 12 (U4L-I2).
    pub const SKIP_READ12: u32 = 7;
    /// Broadcast RT every 1 ms (twice the specified maximum at the test scale; U4L-I3).
    pub const FAST_BCAST: u32 = 8;
    /// The transmitters start as soon as two Broadcast RT were sent and one received, without tLTPhase4 (U4L-I4).
    pub const EARLY_START: u32 = 9;
    /// Gen 4 LFPS stops 4 cycles after the detection instead of 16 (U4L-I7).
    pub const G4_SHORT_LFPS: u32 = 10;
    /// Gen 4: 300 ns of idle before TS1 instead of tPreData (U4L-I8).
    pub const G4_PREDATA: u32 = 11;
    /// Gen 4 LFPS with a 75 % duty cycle (U4L-I9).
    pub const G4_LFPS_DUTY: u32 = 12;
    /// Gen 4 TS1 leaves after 4 TS1 with Indication 2 (U4L-G7).
    pub const G4_FEW_TS1: u32 = 13;
    /// The TS4 Counter jumps from 3 to 5 (U4L-G8).
    pub const G4_TS4_SKIP: u32 = 14;
    /// The TS4 Counter leaves 0 only 500 ns after SSC activation (U4L-G9).
    pub const G4_SSC_EARLY: u32 = 15;
    /// Scrambling and pre-coding are not started after TS4(Fh) (U4L-G13).
    pub const G4_NO_SCRAMBLE: u32 = 16;
    /// The first block after TS4(Fh) is a data block, not the De-skew Block (U4L-G10).
    pub const G4_NO_DESKEW: u32 = 17;
    /// RS-FEC encoding starts without the START_RS_FEC sequence (U4L-C7).
    pub const NO_FEC_START: u32 = 18;
    /// A SKIP Ordered Set between SLOS (U4L-C9).
    pub const SKIP_IN_LOCK: u32 = 19;
    /// No de-skew Ordered Set on a Symmetric Link (U4L-C10).
    pub const NO_DESKEW: u32 = 20;
    /// LOCK1 is left as soon as 2 SLOS were received, before 2 complete SLOS1 were sent (U4L-T1).
    pub const LOCK_FAST: u32 = 21;
    /// CL1_ACK / CL2_ACK sent 300 times instead of 375 (U4L-L2).
    pub const ACK_SHORT: u32 = 22;
    /// CL_OFF sent 300 times instead of 375 (U4L-L3).
    pub const OFF_SHORT: u32 = 23;
    /// The responder answers a CLx request after 20 us (U4L-L4).
    pub const SLOW_ACK: u32 = 24;
    /// The requester keeps Transport Layer data going for 300 ns after the last CL_OFF (U4L-L6).
    pub const TXOFF_LATE: u32 = 25;
    /// The response LFPS of a CL1 / CL2 exit has 2 cycles instead of 8 (U4L-L9).
    pub const SHORT_RESP_LFPS: u32 = 26;
    /// A data Symbol between the request Ordered Sets (U4L-L1).
    pub const REQ_DATA: u32 = 27;
    /// The first CL_OFF follows the CLx_ACK after 2 us (U4L-L5).
    pub const SLOW_OFF: u32 = 28;
    /// A new CLx request 300 ns after a CL_NACK (U4L-L7).
    pub const RETRY_FAST: u32 = 29;
    /// The first Data Symbol after TS2 is not an Idle Packet (U4L-C11).
    pub const BAD_START_DATA: u32 = 30;
    /// TS2 right after SLOS2 (U4L-T5).
    pub const TS2_FIRST: u32 = 31;
    /// One control Symbol of the De-skew Block is sent as a data Symbol (U4L-G12).
    pub const G4_BAD_CTRL: u32 = 32;
    /// LOCK2 is left as soon as 2 SLOS2 were received, before 2 complete SLOS2 were sent (U4L-T2).
    pub const LOCK2_FAST: u32 = 33;
    /// The responder of a Gen 4 Link Recovery sends its ELT_Recovery after 400 us (U4L-R1).
    pub const REC_SLOW_RESP: u32 = 34;
    /// The transmitters of a Gen 4 Link Recovery go off 300 us after the partner's ELT_Recovery (U4L-R1).
    pub const REC_TXOFF_LATE: u32 = 35;
    /// No Disconnect when the Link is not in CL0 tRecoveryAbort after the ELT_Recovery (U4L-R2).
    pub const REC_NO_ABORT: u32 = 36;
    /// The Port never restarts Lane Initialization after the ELT_Recovery exchange.
    pub const REC_STALL: u32 = 37;
    /// 125 instead of 126 CL_OFF Ordered Sets on a Gen 4 CLx entry (U4L-H1).
    pub const CLX4_FEW_OFF: u32 = 38;
    /// Three more RS-FEC blocks after the last CL_OFF of a Gen 4 CLx entry before the transmitters go off (U4L-H2).
    pub const CLX4_TXOFF_LATE: u32 = 39;
    /// The Port never leaves Training.TS1: a stalled partner for the training timer tests (not a defect of its own).
    pub const TRAIN_STALL_TS1: u32 = 40;
    /// No Timeout Error: Training that does not reach CL0 within tTrainingError is not restarted at LOCK1 (U4L-D4).
    pub const TE_NEVER: u32 = 41;
    /// Disconnect after a quarter of tTrainingAbort1 / tTrainingAbort2 (U4L-D3).
    pub const ABORT_EARLY: u32 = 42;
    /// No Disconnect when the Link does not train within tTrainingAbort (U4L-D3).
    pub const NO_ABORT: u32 = 43;
    /// Lane 1 (and 2) transmit 33 ns after Lane 0 (U4L-D1).
    pub const TX_SKEW: u32 = 44;
    /// The de-skew buffer holds only 20 ns: a skew the specification requires to be tolerated restarts Training / Link Recovery (U4L-D2).
    pub const DESKEW_SMALL: u32 = 45;
    /// A Training that began from CL0 / CLx stays in Training.TS1 until the first Timeout Error: a stalled partner for the Timeout Error tests (not a defect of its own).
    pub const TRAIN_STALL_ONCE: u32 = 46;
    /// A Training that began from CL0 / CLx stays in Training.TS1 and no Timeout Error is ever raised (U4L-D4).
    pub const STALL_NO_TE: u32 = 47;
    /// A Port in CL0s (RX) never starts its own entry (it stays in CL0s even with an entry timer): the CL0s test partner (not a defect of its own).
    pub const CL0S_STAY: u32 = 48;
    /// The CL_OFF series of a CLx entry with Re-timers on the Link repeats Index 0t instead of 1 .. N (U4L-H3).
    pub const CLX4_BAD_INDEX: u32 = 49;
    /// The Port that starts a CL0s exit sends TS2 100 ns after its TS1 started, before the CL0s_EXIT with Phase 01t arrived (U4L-H9).
    pub const X0S_TS_EARLY: u32 = 50;
    /// The first CL0s_EXIT of a CL0s exit follows the LFPS only 20 us later (U4L-H6).
    pub const X0S_RESP_SLOW: u32 = 51;
    /// The CL0s_EXIT with Phase 01t is never sent (U4L-H5).
    pub const X0S_SKIP_PHASE: u32 = 52;
    /// The first LFPS of a CL1 exit response comes 42 us after the partner's (U4L-H8).
    pub const CLX4_SLOW_WARMUP: u32 = 53;
    /// tTrainingError of a Gen 4 CLx exit is 300 us (U4L-H10).
    pub const TE_EARLY: u32 = 54;
    /// A CL0s exit sends 16 CL0s_EXIT Ordered Sets per phase instead of 24 (U4L-H5).
    pub const X0S_OS_SHORT: u32 = 55;
    /// The exit training of this Port stays in TS1 for a Gen 4 CLx exit (a stalled partner for U4L-H10, not a defect of its own).
    pub const EXIT_STALL: u32 = 56;
    /// A Port in CL0s (TX) starts its exit LFPS 100 ns after its transmitters went off, before tEnterLFPS1 (U4L-H4).
    pub const CL0S_LFPS_EARLY: u32 = 57;
    /// The LFPS of a CL0s exit goes on 5 us after both conditions to stop it hold (U4L-H7).
    pub const X0S_LFPS_LATE: u32 = 58;
    /// A Gen 4 Port starts its Link Recovery 200 us after an RS-FEC Decoder Error instead of at once (U4L-R4).
    pub const REC_ERR_SLOW: u32 = 59;
    /// A Gen 4 Port does not start a Link Recovery for an RS-FEC Decoder Error (U4L-R4).
    pub const REC_ERR_IGNORED: u32 = 60;
    /// A Gen 4 Port goes on scheduling Transport Layer Packets for 100 us after it decided on a Link Recovery for an error, so for longer than tRecoveryTLPause after the ELT_Recovery left, which a busy sideband delays (U4L-R5).
    pub const REC_TL_KEEPS: u32 = 61;
    /// LT_SwitchAck 0.3 ms after LT_SwitchRx2Tx, before the 1 ms minimum of tSwitchAck (U4L-A3).
    pub const ASYM_FAST_ACK: u32 = 62;
    /// The first LFPS of the new transmitter 0.5 ms after LT_SwitchAck, before the 1 ms minimum of tActivateNewTx (U4L-A4).
    pub const ASYM_FAST_ACTIVATE: u32 = 63;
    /// The UNBOND block has 100 UNBOND Ordered Sets and 20 Sets of data instead of 120 UNBOND Ordered Sets (U4L-A1).
    pub const ASYM_NO_UNBOND: u32 = 64;
    /// The CL_OFF run of the switching lane has 100 Ordered Sets instead of 126 (U4L-A2).
    pub const ASYM_FEW_OFF: u32 = 65;
    /// The new transmitter starts its De-skew Block on its own lane only (U4L-A5).
    pub const ASYM_LONE_DESKEW: u32 = 66;
    /// Register 12 keeps the Asymmetric Decision bits of the Link before the transition (U4L-A6).
    pub const ASYM_REG12_STALE: u32 = 67;
    /// In RX Compliance mode the Port keeps the Training timeouts enabled (U4L-K2).
    pub const RXC_TIMEOUT: u32 = 68;
    /// The Completion Data of SET_RX_COMPLIANCE has a reserved bit set (U4L-K3).
    pub const RXC_RESERVED: u32 = 69;
    /// The Completion Data reports ready for SSC activation before the operation with Transmitter State 010b (U4L-K4).
    pub const RXC_EARLY2: u32 = 70;
    /// A Gen 4 Port in RX Compliance mode still runs the LFPS handshake (U4L-K5).
    pub const RXC_LFPS: u32 = 71;
    /// The PM primary answers a crossing request of its own state with a CLx_ACK instead of CL_NACK (U4L-L10).
    pub const CROSS_PRIMARY_ACKS: u32 = 72;
    /// The PM secondary answers a crossing request of its own state with CL_NACK instead of accepting it (U4L-L11).
    pub const CROSS_SECONDARY_NACKS: u32 = 73;
    /// The PM primary rejects a crossing request with 16 CL_NACK and not for as long as the partner's request arrives (U4L-L10).
    pub const CROSS_NACK_SHORT: u32 = 74;
    /// A Port that sent CL2_REQ answers the partner's CL1_REQ with CL_NACK, and one that sent CL1_REQ answers the partner's CL2_REQ with CL2_ACK (U4L-L12).
    pub const CROSS_KIND_WRONG: u32 = 75;
    /// The PM secondary answers a crossing request of its own state 1 us late, sends its request and hears nothing meanwhile (not a defect of its own: the stimulus of the U4L-L10 tests, a partner whose request outlasts a short CL_NACK).
    pub const CROSS_SECONDARY_SLOW: u32 = 76;
    /// A Symmetric Link sends its Gen 2 / Gen 3 Time Sync Notification Ordered Set on Lane 0 only (U4L-M1).
    pub const TSNOS_LANE1_MISSING: u32 = 77;
    /// A Gen 4 Port sends 23 Gen 4 TSNOS at the start of the block instead of 24 (U4L-M2).
    pub const TSNOS_FEW: u32 = 78;
    /// The Symbols Delay field of the Gen 4 TSNOS is 1001, above the 1000 the field may hold (U4L-M2).
    pub const TSNOS_DELAY_BIG: u32 = 79;
    /// The Symbols Delay field differs between the Gen 4 TSNOS of one block (U4L-M2).
    pub const TSNOS_DELAY_VARIES: u32 = 80;
}

/// One Time Sync Notification Ordered Set sent or received (USB4 7.2): `first_bit_ps` is when its first bit (Gen 2 / Gen 3) or the first bit of its RS-FEC block (Gen 4) is on the
/// line of the Port; `stamp_ps` the Time Stamp Point: for a Gen 2 / Gen 3 TSNOS the first bit, for a sent Gen 4 TSNOS the instant the Transport Layer asked, for a received Gen 4
/// TSNOS the block start minus `delay` Symbol times (7.2.2); `delay` is the Symbols Delay field (0 at Gen 2 / Gen 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TsnEv {
    pub tx: bool,
    pub first_bit_ps: u64,
    pub stamp_ps: u64,
    pub delay: u16,
}

/// Symbol Time of a Gen 4 Link in ps, rounded down (a Set of four Symbols is 1094 ps on the line unit grid, so a Symbol is 273.5 ps).
pub const SYMBOL_PS_G4: u64 = crate::t::TICK_G4_PS / 4;

#[derive(Clone, Debug)]
pub struct Cfg {
    pub dfp: bool,
    pub vendor: u16,
    pub product: u16,
    pub lanes: usize,
    pub gen3: bool,
    pub gen4: bool,
    pub bonding: bool,
    pub rsfec2: bool,
    pub rsfec3: bool,
    pub asym3tx: bool,
    pub asym3rx: bool,
    pub req_asym_tx: bool,
    pub req_asym_rx: bool,
    pub cable_gen3: bool,
    pub cable_gen4: bool,
    pub cable_asym: bool,
    /// Divisor of every timer of 1 ms and above (defined here: the specification values are `1`; the checker uses the same value).
    pub tscale: u64,
    /// Interval of the Broadcast RT Transactions in Phase 4 (1 ms .. 5 ms before scaling).
    pub t_lane_params: u64,
    pub ll: LlConfig,
    pub retimers: u8,
    pub fault: u32,
    /// CL0 residency after which this Port requests a CLx state (None: never; defined here, the Connection Manager / Transport Layer decide in a real Router).
    pub clx_delay: Option<u64>,
    /// Time in a low power state after which this Port initiates the exit (None: only in answer to the partner).
    pub clx_exit_delay: Option<u64>,
    /// Absolute time (ps) before which this Port requests no CLx state (None: no such time; defined here: two Ports with the same `clx_at` request in the same line unit, so their requests cross).
    pub clx_at: Option<u64>,
    /// This Port asks for a Time Sync Notification Ordered Set every so often (ps; None: never; defined here: stands for the Router's Time Sync Handshake timer).
    pub tsnos_every: Option<u64>,
    /// After a Disconnect (driven by this Port: SBTX low for tDisconnectTx, or seen on SBRX for tDisconnectRx) Lane Initialization starts again from Phase 2 (4.1.2; defined here, off: the
    /// Port stays disconnected, as the negative tests of the training timeouts expect).
    pub reconnect: bool,
    /// SET_TX_COMPLIANCE: the Pattern field (Table 8-66); every transmitter sends that pattern instead of training (a Port in TX Compliance mode, 8.3.2.2.1).
    pub comp: Option<u8>,
    /// tTrainingError of this Port (any value of 480 us .. 700 us, Table 4-73; defined here `T_TRAINING_ERROR_IMPL`).
    pub t_training_error: u64,
    /// Lane-to-lane skew the de-skew buffer holds (ps); more is a De-skew Buffer Error (Table 4-67). The specification requires 44 ns.
    pub deskew_buf_ps: u64,
}

impl Default for Cfg {
    fn default() -> Cfg {
        Cfg {
            dfp: true,
            vendor: 0x8086,
            product: 0x1,
            lanes: 2,
            gen3: true,
            gen4: false,
            bonding: true,
            rsfec2: true,
            rsfec3: true,
            asym3tx: false,
            asym3rx: false,
            req_asym_tx: false,
            req_asym_rx: false,
            cable_gen3: true,
            cable_gen4: false,
            cable_asym: false,
            tscale: 1,
            t_lane_params: 2 * MS,
            ll: LlConfig::default(),
            retimers: 0,
            fault: 0,
            clx_delay: None,
            clx_exit_delay: None,
            clx_at: None,
            tsnos_every: None,
            reconnect: false,
            comp: None,
            t_training_error: T_TRAINING_ERROR_IMPL,
            deskew_buf_ps: LANE_TO_LANE_SKEW_RX_MAX,
        }
    }
}

impl Cfg {
    /// A timer of the specification scaled by `tscale` (only timers of 1 ms and above are scaled).
    pub fn scaled(&self, ps: u64) -> u64 {
        if ps >= MS { ps / self.tscale.max(1) } else { ps }
    }

    pub fn link_cfg(&self) -> u32 {
        let mut v = lc::SB_SUPPORT;
        for l in 0..2 {
            if l < self.lanes && !self.ll.lane_disable[l] && (l == 0 || !self.ll.lane_disable[0]) {
                v |= if l == 0 { lc::EN_REQ_L0 } else { lc::EN_REQ_L1 };
            }
        }
        if self.bonding {
            v |= lc::BONDING;
        }
        if self.gen3 {
            v |= lc::GEN3;
        }
        if self.rsfec2 {
            v |= lc::RSFEC_G2;
        }
        if self.rsfec3 {
            v |= lc::RSFEC_G3;
        }
        if self.gen4 {
            v |= lc::GEN4;
        }
        if self.asym3tx {
            v |= lc::ASYM3TX;
        }
        if self.asym3rx {
            v |= lc::ASYM3RX;
        }
        if self.req_asym_tx {
            v |= lc::REQ_ASYM_TX;
        }
        if self.req_asym_rx {
            v |= lc::REQ_ASYM_RX;
        }
        v
    }
}

/// Outcome of Phase 3 (Table 4-30).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Decision {
    pub en: [bool; 2],
    pub bonding: bool,
    pub gn: Option<Gen>,
    pub fec: bool,
    /// 0 symmetric, 1 three transmitters, 2 three receivers.
    pub asym: u8,
}

/// Table 4-30 applied by Router A (`a`, `a_cfg`) to its own and its Link Partner's Link Configuration (`b`).
pub fn decide(a: u32, b: u32, cable_gen3: bool, cable_gen4: bool, cable_asym: bool) -> Decision {
    let en = [a & lc::EN_REQ_L0 != 0 && b & lc::EN_REQ_L0 != 0, a & lc::EN_REQ_L1 != 0 && b & lc::EN_REQ_L1 != 0];
    let both_req = a & lc::EN_REQ_L0 != 0 && a & lc::EN_REQ_L1 != 0 && b & lc::EN_REQ_L0 != 0 && b & lc::EN_REQ_L1 != 0;
    let bonding = both_req && a & lc::BONDING != 0 && b & lc::BONDING != 0;
    let gn = if a & lc::GEN4 != 0 && b & lc::GEN4 != 0 && cable_gen4 && both_req {
        Gen::G4
    } else if a & lc::GEN3 != 0 && b & lc::GEN3 != 0 && cable_gen3 {
        Gen::G3
    } else {
        Gen::G2
    };
    let fec = match gn {
        Gen::G2 => a & lc::RSFEC_G2 != 0 && b & lc::RSFEC_G2 != 0,
        Gen::G3 => a & lc::RSFEC_G3 != 0 && b & lc::RSFEC_G3 != 0,
        Gen::G4 => true,
    };
    let asym = if gn == Gen::G4 && cable_asym && a & lc::ASYM3TX != 0 && b & lc::ASYM3RX != 0 && a & lc::REQ_ASYM_TX != 0 && b & lc::REQ_ASYM_RX != 0 {
        1
    } else if gn == Gen::G4 && cable_asym && a & lc::ASYM3RX != 0 && b & lc::ASYM3TX != 0 && a & lc::REQ_ASYM_RX != 0 && b & lc::REQ_ASYM_TX != 0 {
        2
    } else {
        0
    };
    Decision { en, bonding, gn: if en[0] { Some(gn) } else { None }, fec, asym }
}

/// Port-level lane initialization phase (4.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Phase 1: SBTX driven low.
    P1,
    P2,
    P3,
    P4,
    /// Lanes are active (Phase 5 and after).
    Lanes,
    /// A disconnect is being driven (tDisconnectTx).
    Disconnecting,
}

/// Training sub-states: Gen 2 / Gen 3 Lock1 Lock2 Ts1 Ts2 (0..3), Gen 4 Ts1 Ts2 Ts3 Ts4 (0..3).
#[derive(Clone, Debug)]
pub struct LaneAd {
    pub st: AdapterState,
    pub sub: u8,
    pub tx23: LaneTx23,
    pub rx23: LaneRx23,
    pub tx4: LaneTx4,
    pub rx4: LaneRx4,
    pub tx_on: bool,
    pub rx_on: bool,
    // counters
    pub sent: u32,
    pub rx_cnt: u32,
    pub rx_kind_seen: u32,
    pub t_enter: u64,
    pub t_first_slos: u64,
    pub ts_indication: u8,
    pub ts4_counter: u8,
    pub ts4_started: bool,
    pub rx_ind_ok: bool,
    pub rx_seen_ind: u8,
    // TxFFE
    pub tx_active: bool,
    pub rx_locked: bool,
    pub resume_sent: bool,
    pub lfps_rx_cycles: u32,
    pub lfps_last: bool,
    pub lfps_tx_cycles: u32,
    pub lfps_t0: u64,
    pub deskew_sent: bool,
    pub deskew_rx: bool,
    pub blocks_rx: u64,
    pub data_started: bool,
    pub partner_rx_locked: bool,
    pub rx_ind_seen: [u32; 8],
    pub lfps_half: u64,
    pub run: [u32; 8],
    pub lat: [u32; 8],
    pub sent_ind: u32,
    pub lfps_rx_at_detect: u32,
    pub lfps_ticks: u64,
    pub lfps_rx_seen: bool,
    pub comp: Option<crate::comp::PatGen>,
    pub ts4_last: bool,
    pub deskew_cnt: u32,
    /// The conditions of Table 4-32 transition 2 hold, but the lane waits for its RS-FEC block grid to coincide with the other lane's (sends one more SLOS2 first).
    pub ts1_ready: bool,
}

impl LaneAd {
    fn new(l: usize) -> LaneAd {
        LaneAd {
            st: AdapterState::Cld,
            sub: 0,
            tx23: LaneTx23::new(Gen::G3),
            rx23: LaneRx23::new(Gen::G3),
            tx4: LaneTx4::new(l),
            rx4: LaneRx4::new(l),
            tx_on: false,
            rx_on: false,
            sent: 0,
            rx_cnt: 0,
            rx_kind_seen: 0,
            t_enter: 0,
            t_first_slos: 0,
            ts_indication: 1,
            ts4_counter: 0,
            ts4_started: false,
            rx_ind_ok: false,
            rx_seen_ind: 0,
            tx_active: false,
            rx_locked: false,
            resume_sent: false,
            lfps_rx_cycles: 0,
            lfps_last: false,
            lfps_tx_cycles: 0,
            lfps_t0: 0,
            deskew_sent: false,
            deskew_rx: false,
            blocks_rx: 0,
            data_started: false,
            partner_rx_locked: false,
            rx_ind_seen: [0; 8],
            lfps_half: 0,
            run: [0; 8],
            lat: [0; 8],
            sent_ind: 0,
            lfps_rx_at_detect: 0,
            lfps_ticks: 0,
            lfps_rx_seen: false,
            comp: None,
            ts4_last: false,
            deskew_cnt: 0,
            ts1_ready: false,
        }
    }
}

/// Purpose of an outstanding AT command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    ReadLc,
    PollTxffe(u8),
    Gen4Write(u8),
}

pub struct Port {
    pub cfg: Cfg,
    pub t_now: u64,
    pub phase: Phase,
    pub sb: SbPort,
    pub regs: SbRegs,
    pub lane: Vec<LaneAd>,
    pub dec: Decision,
    pub gn: Gen,
    pub events: VecDeque<LlEvent>,
    // sideband / init
    t_phase2_done: u64,
    bcast_tx: u32,
    bcast_rx: u32,
    last_bcast: u64,
    peer_lc: Option<u32>,
    at_pending: Option<(Txn, Purpose, u64)>,
    at_queue: VecDeque<(Txn, Purpose)>,
    at_cmds_rx_while_waiting: u32,
    sb_hi_sent: bool,
    pub rsfec: bool,
    pub bonded: bool,
    t_p4_enter: u64,
    lanes_started: bool,
    pub log: Vec<(u64, String)>,
    ssc: bool,
    gen4_phase5: bool,
    g4_flow: [G4Flow; 3],
    pub g4_out: [u8; 4],
    poll_due: [Option<u64>; 3],
    pub tl_tx: VecDeque<u8>,
    pub tl_rx: Vec<u8>,
    /// The Transport Layer is busy until this time (ps): no CLx entry is requested before it (0: never busy; set by a Transport Layer that wants CLx only on an idle Link, `usb4-int`).
    pub tl_busy_until: u64,
    g4_lfps: u8,
    g4_lfps_t: u64,
    g4_rx_lfps_end: Option<u64>,
    g4_rx_on_at: Option<u64>,
    ssc_t: u64,
    pub blocks_rx_bad: u64,
    /// Gen 4 RS-FEC blocks the decoder had to correct (the decoder fixes up to 12 Symbol errors).
    pub blocks_rx_corrected: u64,
    /// Test hook of the receive channel: the next merged Gen 4 block of a lane group arrives with 24 wrong Symbols (an uncorrectable block).
    pub rx_inject: bool,
    pub err_log: Vec<LlErr>,
    rx_buf: [VecDeque<u8>; 2],
    pending_shares: [Option<Vec<(u16, bool)>>; 3],
    ssc_on_t: u64,
    bond_done: [bool; 2],
    was_bonding: bool,
    t_bond: u64,
    p3_at: Option<u64>,
    pub clx: Clx,
    clx_lfps_seen_t: u64,
    clx_rx_enable_at: Option<u64>,
    clx_rx_off: bool,
    clx_hold: Option<(u64, u8)>,
    clx_slow: Option<(u64, ClxSt)>,
    clx_cnt: u32,
    clx_slow_off: Option<(u64, ClxSt)>,
    clx_cross_slow: Option<(u64, ClxSt)>,
    pub rec: Option<Rec>,
    rec_restarted: bool,
    pub recoveries: u32,
    pub c4: C4St,
    c4_tx_done: bool,
    pub c4_entries: u32,
    pub c4_exits: u32,
    // training timers (Table 4-73, 4.2.1.3.3): `train_t_enter` is 0 outside Training
    pub x0s: X0s,
    pub asym: u8,
    ntx: usize,
    nrx: usize,
    pub asym_st: AsymSt,
    /// RX Compliance mode (SET_RX_COMPLIANCE, 8.3), the last Transmitter State, and which Transmitter States were set since the mode started.
    pub rx_comp: bool,
    rx_comp_tx: u8,
    rx_comp_seen: [bool; 4],
    asym_k: usize,
    asym_j: usize,
    asym_to: u8,
    asym_t0: u64,
    pub asym_done: u32,
    /// The LT_SwitchRx2Tx (4) and LT_SwitchAck (7) Transactions this Port sent or received, with the time: what a Re-timer on the Link learns from the sideband it forwards (README 18).
    pub lt_log: Vec<(u64, u8)>,
    x0s_os: Option<u8>,
    x0s_os_from: u64,
    g4_lfps_hold: u64,
    exit_t0: u64,
    c4_off_t: u64,
    pub c4_cl0s_in: u32,
    pub c4_cl0s_out: u32,
    pub exit_to: u32,
    rec_err_at: Option<u64>,
    tl_pause_at: u64,
    tsn_req: Option<u64>,
    tsn_next: u64,
    tsn_prev_rx: u64,
    rx_sym_idx: usize,
    rx_blk_units: u64,
    /// Time Sync Notification Ordered Sets sent / received, oldest first (drained by the Transport Layer).
    pub tsn_ev: Vec<TsnEv>,
    pub tsn_tx: u32,
    pub tsn_rx: u32,
    /// A Symmetric Link went through Training from CL0 / CL1 / CL2 and is not bonded again yet: no Transport Layer byte is sent before it is (only Idle Packets), until `resume_bond_dl`.
    resume_bond: bool,
    resume_bond_dl: u64,
    train_t_enter: u64,
    train_from_cld: bool,
    train_t_slos1: u64,
    pub te_count: u32,
    pub dbe_count: u32,
    /// The largest lane-to-lane skew this Port's receivers measured at a De-skew Ordered Set / Block (ps).
    pub max_skew_ps: u64,
    pub disconnects: u32,
    /// Lane Initializations started again after a Disconnect (`Cfg::reconnect`).
    pub reconnects: u32,
    dsk_t: [u64; 3],
    /// The de-skew Ordered Sets of this lane were measured already: the copies that follow are ignored until another item arrives on the lane.
    dsk_skip: [bool; 3],
    /// The lane whose step is running (a lane that stepped earlier in this tick has popped its unit already).
    cur_lane: usize,
    /// Emission time (ps) of the START_RS_FEC unit of each Gen 2 / Gen 3 lane: the lanes' RS-FEC block grids must coincide modulo one block (25 units) so that the lanes of a
    /// Symmetric Link send their De-skew Ordered Sets at the same time (the transmitter skew of a Port is 8 ns, Re-Timer Table 4-6 tSkew; 26 ns at TP2).
    fec_grid: [Option<u64>; 3],
    skew_q: [VecDeque<Word>; 3],
}

#[derive(Clone, Copy, Debug, Default)]
struct G4Flow {
    req_sent: bool,
    done_seen: bool,
    complete: bool,
}

impl LogicalLayer for Port {
    fn push_tx(&mut self, bytes: &[u8]) {
        self.tl_tx.extend(bytes.iter().copied());
    }
    fn take_rx(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.tl_rx)
    }
    fn link_state(&self) -> LinkState {
        Port::link_state(self)
    }
    fn drain_events(&mut self) -> Vec<LlEvent> {
        self.events.drain(..).collect()
    }
}

impl Port {
    pub fn new(cfg: Cfg) -> Port {
        let regs = SbRegs::new(cfg.vendor, cfg.product, cfg.link_cfg());
        let nl = if cfg.gen4 && cfg.lanes >= 2 { 3 } else { cfg.lanes.max(1) };
        let lanes = (0..nl).map(LaneAd::new).collect();
        let mut p = Port {
            cfg,
            t_now: 0,
            phase: Phase::P1,
            sb: SbPort::new(),
            regs,
            lane: lanes,
            dec: Decision::default(),
            gn: Gen::G3,
            events: VecDeque::new(),
            t_phase2_done: 0,
            bcast_tx: 0,
            bcast_rx: 0,
            last_bcast: 0,
            peer_lc: None,
            at_pending: None,
            at_queue: VecDeque::new(),
            at_cmds_rx_while_waiting: 0,
            sb_hi_sent: false,
            rsfec: false,
            bonded: false,
            t_p4_enter: 0,
            lanes_started: false,
            log: Vec::new(),
            ssc: false,
            gen4_phase5: false,
            g4_flow: [G4Flow::default(); 3],
            g4_out: [0; 4],
            poll_due: [None; 3],
            tl_tx: VecDeque::new(),
            tl_rx: Vec::new(),
            tl_busy_until: 0,
            g4_lfps: 0,
            g4_lfps_t: 0,
            g4_rx_lfps_end: None,
            g4_rx_on_at: None,
            ssc_t: 0,
            blocks_rx_bad: 0,
            blocks_rx_corrected: 0,
            rx_inject: false,
            err_log: Vec::new(),
            rx_buf: [VecDeque::new(), VecDeque::new()],
            pending_shares: [None, None, None],
            ssc_on_t: 0,
            bond_done: [false; 2],
            was_bonding: false,
            t_bond: 0,
            p3_at: None,
            clx: Clx::new(),
            clx_lfps_seen_t: 0,
            clx_rx_enable_at: None,
            clx_rx_off: false,
            clx_hold: None,
            clx_slow: None,
            clx_cnt: 0,
            clx_slow_off: None,
            clx_cross_slow: None,
            rec: None,
            rec_restarted: false,
            recoveries: 0,
            c4: C4St::None,
            c4_tx_done: false,
            c4_entries: 0,
            c4_exits: 0,
            x0s: X0s::default(),
            asym: 0,
            ntx: 0,
            nrx: 0,
            asym_st: AsymSt::None,
            rx_comp: false,
            rx_comp_tx: 0,
            rx_comp_seen: [false; 4],
            asym_k: 0,
            asym_j: 0,
            asym_to: 0,
            asym_t0: 0,
            asym_done: 0,
            lt_log: Vec::new(),
            x0s_os: None,
            x0s_os_from: 0,
            g4_lfps_hold: 0,
            exit_t0: 0,
            c4_off_t: 0,
            c4_cl0s_in: 0,
            c4_cl0s_out: 0,
            exit_to: 0,
            rec_err_at: None,
            tl_pause_at: 0,
            tsn_req: None,
            tsn_next: 0,
            tsn_prev_rx: 0,
            rx_sym_idx: 0,
            rx_blk_units: 0,
            tsn_ev: Vec::new(),
            tsn_tx: 0,
            tsn_rx: 0,
            resume_bond: false,
            resume_bond_dl: 0,
            train_t_enter: 0,
            train_from_cld: false,
            train_t_slos1: 0,
            te_count: 0,
            dbe_count: 0,
            max_skew_ps: 0,
            reconnects: 0,
            disconnects: 0,
            dsk_t: [0; 3],
            dsk_skip: [false; 3],
            cur_lane: 0,
            fec_grid: [None; 3],
            skew_q: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
        };
        p.sb.idle_level = false; // Phase 1: SBTX is driven low (4.1.2.1)
        p
    }

    fn note(&mut self, s: &str) {
        self.log.push((self.t_now, s.to_string()));
    }

    pub fn link_state(&self) -> LinkState {
        let st = self.lane[0].st;
        match st {
            AdapterState::Cl0 => LinkState::Active,
            AdapterState::Cl0s | AdapterState::Cl1 | AdapterState::Cl2 => LinkState::LowPower,
            _ => LinkState::Inactive,
        }
    }

    /// The Transport Layer asks for a Time Sync Notification Ordered Set (USB4 7.2): a Gen 2 / Gen 3 Port sends it at the next Symbol, a Gen 4 Port 24 of them at the start of the
    /// next RS-FEC block, the Time Stamp Point being now.
    pub fn request_tsnos(&mut self) {
        self.request_tsnos_at(self.t_now);
    }

    /// The same for a Time Stamp Point that fell between two line units: `tsp_ps` is the instant the Local Time was sampled (at most one line unit before now; a Gen 2 / Gen 3 Port
    /// stamps the first bit of the TSNOS and ignores it).
    pub fn request_tsnos_at(&mut self, tsp_ps: u64) {
        if self.tsn_req.is_none() {
            self.tsn_req = Some(tsp_ps.min(self.t_now));
        }
    }

    pub fn tick_ps(&self) -> u64 {
        if self.phase == Phase::Lanes || self.phase == Phase::P4 { self.gn.tick_ps() } else { TICK_G23_PS }
    }

    pub fn ssc_active(&self) -> bool {
        self.ssc
    }

    /// Start Lane Initialization from Phase 2 (4.1.2.2) after the PD part of Phase 1 (cable / orientation) is known.
    pub fn start(&mut self, now: u64) {
        self.phase = Phase::P2;
        self.sb.idle_level = self.cfg.dfp || self.cfg.fault == fault::UFP_EARLY_HIGH;
        self.sb.reset_rx();
        let _ = now;
    }

    // ------------------------------------------------------------------------------------------------------------------------------------------------
    // Sideband transactions
    // ------------------------------------------------------------------------------------------------------------------------------------------------

    fn send_at(&mut self, d: Vec<u8>, why: Purpose) {
        self.at_queue.push_back((Txn::At { stx: sb::stx_at(true), data: d }, why));
    }

    fn pump_at(&mut self) {
        if self.at_pending.is_none() {
            if let Some((tx, why)) = self.at_queue.pop_front() {
                self.sb.send(&tx);
                self.at_pending = Some((tx, why, self.t_now));
                self.at_cmds_rx_while_waiting = 0;
            }
        } else if let Some((tx, why, t0)) = self.at_pending.clone() {
            if self.t_now - t0 >= self.cfg.scaled(T_AT_TIMEOUT_MIN) || self.at_cmds_rx_while_waiting >= 2 {
                self.sb.send(&tx);
                self.at_pending = Some((tx, why, self.t_now));
                self.at_cmds_rx_while_waiting = 0;
            }
        }
    }

    fn on_txn(&mut self, tx: Txn) {
        match tx {
            Txn::At { stx, data } => {
                if stx & 1 == 1 {
                    // command: answer
                    if self.at_pending.is_some() {
                        self.at_cmds_rx_while_waiting += 1;
                    }
                    let before = self.regs.read(14).map(|v| v.to_vec());
                    let r = self.regs.process(&data);
                    let resp = Txn::At { stx: sb::stx_at(false), data: r.data };
                    self.sb.send(&resp);
                    self.after_reg_write(&data, before);
                } else if let Some((_, why, _)) = self.at_pending.take() {
                    self.on_at_resp(why, &data);
                }
            }
            Txn::Rt { stx, data } => {
                if stx & 0x20 != 0 {
                    self.bcast_rx += 1;
                    self.note(&format!("broadcast RT rx {:02x}{:02x}", data.first().copied().unwrap_or(0), data.get(1).copied().unwrap_or(0)));
                } else if stx & 1 == 1 && (stx >> 1) & 0xF == 0 {
                    // an Addressed RT Command with Index 0 targets this Router (4.1.1.2.4.2)
                    let before = self.regs.read(14).map(|v| v.to_vec());
                    let r = self.regs.process(&data);
                    self.sb.send(&Txn::Rt { stx: sb::stx_rt(0, false), data: r.data });
                    self.after_reg_write(&data, before);
                } else if stx & 1 == 0 {
                    if let Some((_, why, _)) = self.at_pending.take() {
                        self.on_at_resp(why, &data);
                    }
                }
            }
            Txn::Lt { lse } => self.on_lt(lse),
            Txn::Elt { els } => self.on_elt(els),
        }
    }

    fn on_lt(&mut self, lse: u8) {
        let lane = ((lse >> 5) & 1) as usize;
        match LtKind::from_bits(lse & 7) {
            Some(LtKind::Fall) => {
                self.note("LT_Fall rx");
                if !self.cfg.dfp || true {
                    self.enter_cld(lane);
                }
            }
            Some(LtKind::Resume) => {
                if lane < self.lane.len() {
                    self.note(&format!("LT_Resume rx lane {lane}"));
                }
            }
            Some(LtKind::LrOff) => self.note("LT_LRoff rx"),
            Some(LtKind::SwitchRx2Tx) => {
                self.lt_log.push((self.t_now, 4));
                self.asym_on_switch()
            }
            Some(LtKind::SwitchAck) => {
                self.lt_log.push((self.t_now, 7));
                self.asym_on_ack()
            }
            None => {}
        }
    }

    fn on_elt(&mut self, els: u8) {
        if (els >> 4) & 3 == EltKind::Recovery as u8 {
            self.on_elt_recovery();
        }
    }

    fn after_reg_write(&mut self, data: &[u8], _before: Option<Vec<u8>>) {
        if data.len() >= 2 && data[1] & 0x80 != 0 && data[0] == 14 && self.gn == Gen::G4 {
            self.g4_react();
        }
    }

    fn on_at_resp(&mut self, why: Purpose, data: &[u8]) {
        match why {
            Purpose::ReadLc => {
                // data = REG, LEN, bytes
                if data.len() >= 5 && data[0] == 12 && data[1] == 3 {
                    let v = data[2] as u32 | (data[3] as u32) << 8 | (data[4] as u32) << 16;
                    self.peer_lc = Some(v);
                    self.finish_phase3(v);
                } else {
                    // retry the read (a zero-length response)
                    self.send_at(vec![12, 3], Purpose::ReadLc);
                }
            }
            Purpose::PollTxffe(l) => self.on_txffe_poll(l as usize, data),
            Purpose::Gen4Write(_) => {}
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------------------------
    // Lane Initialization: Phases 2 .. 4
    // ------------------------------------------------------------------------------------------------------------------------------------------------

    fn finish_phase3(&mut self, peer: u32) {
        let mine = self.regs.link_cfg();
        let d = decide(mine, peer, self.cfg.cable_gen3, self.cfg.cable_gen4, self.cfg.cable_asym);
        self.dec = d;
        let mut v = mine & !(lc::EN_DEC_L0 | lc::EN_DEC_L1 | lc::ASYM_DEC_TX | lc::ASYM_DEC_RX);
        if d.en[0] {
            v |= lc::EN_DEC_L0;
        }
        if d.en[1] {
            v |= lc::EN_DEC_L1;
        }
        if d.asym == 1 {
            v |= lc::ASYM_DEC_TX;
        }
        if d.asym == 2 {
            v |= lc::ASYM_DEC_RX;
        }
        self.regs.set_link_cfg(v);
        self.gn = d.gn.unwrap_or(Gen::G2);
        self.rsfec = d.fec;
        self.note(&format!("phase 3 decision gn={:?} fec={} bonding={} asym={} en={:?}", self.gn, d.fec, d.bonding, d.asym, d.en));
        self.phase = Phase::P4;
        self.t_p4_enter = self.t_now;
        self.last_bcast = 0;
    }

    fn bcast_params(&self) -> (u8, u8) {
        let b2 = 0x01 | if self.rsfec { 0x04 } else { 0 } | if self.gn == Gen::G4 { 0 } else { 0x08 };
        let g = match self.gn {
            Gen::G2 => 1,
            Gen::G3 => if self.cfg.fault == fault::WRONG_GEN_BCAST { 1 } else { 2 },
            Gen::G4 => 4,
        };
        let b3 = (g << 4) | ((self.dec.asym == 1) as u8) << 3 | ((self.dec.asym == 2) as u8) << 2 | (self.dec.en[1] as u8) << 1 | self.dec.en[0] as u8;
        (b2, b3)
    }

    fn step_init(&mut self, rx_sb: bool) {
        let now = self.t_now;
        match self.phase {
            Phase::P1 => {}
            Phase::P2 => {
                if let Some(t) = self.p3_at {
                    if now >= t {
                        self.p3_at = None;
                        self.enter_p3();
                    }
                }
                // a Host / DFP drives SBTX high at once; a UFP after tConnectRx of high SBRX (4.1.2.2); both then wait for tConnectRx of high SBRX
                if !self.cfg.dfp && !self.sb_hi_sent {
                    // handled by the Connect event
                }
            }
            Phase::P3 => self.pump_at(),
            Phase::P4 => {
                self.pump_at();
                if self.last_bcast == 0 || now - self.last_bcast >= if self.cfg.fault == fault::FAST_BCAST { 1 * MS } else { self.cfg.scaled(self.cfg.t_lane_params).max(250 * US) } {
                    let (b2, b3) = self.bcast_params();
                    self.sb.send(&Txn::rt_broadcast(b2, b3));
                    self.bcast_tx += 1;
                    self.last_bcast = now.max(1);
                }
                let min_elapsed = now - self.t_phase2_done >= self.cfg.scaled(T_LT_PHASE4_MIN) || self.cfg.fault == fault::EARLY_START;
                if min_elapsed && self.bcast_tx >= 2 && self.bcast_rx >= 1 && !self.lanes_started {
                    self.start_lanes();
                }
            }
            _ => {}
        }
        let _ = rx_sb;
    }

    fn enter_p3(&mut self) {
        self.phase = Phase::P3;
        self.t_phase2_done = self.t_now;
        if self.cfg.fault == fault::SKIP_READ12 {
            let own = self.regs.link_cfg();
            self.finish_phase3(own);
        } else {
            self.send_at(vec![12, 3], Purpose::ReadLc);
        }
        self.note("phase 2 done (Router detected)");
    }

    fn on_connect(&mut self) {
        if self.phase == Phase::P2 {
            if !self.cfg.dfp && !self.sb_hi_sent {
                self.sb.idle_level = true;
                self.sb_hi_sent = true;
                // SBRX has been high for tConnectRx already; the UFP waits two more tConnectRx before its first Transaction so that the DFP,
                // which only now sees SBTX of the UFP high, is not still in Phase 2 (a Transaction received in Phase 2 may be dropped, 4.1.2.2)
                self.p3_at = Some(self.t_now + 2 * self.sb.connect_rx_time);
                return;
            }
            self.enter_p3();
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------------------------
    // Lanes
    // ------------------------------------------------------------------------------------------------------------------------------------------------

    fn enter_cld(&mut self, _lane: usize) {
        for i in 0..self.lane.len() {
            self.lane[i].st = AdapterState::Cld;
            self.lane[i].tx_on = false;
            self.lane[i].rx_on = false;
        }
        self.events.push_back(LlEvent::AdapterState { lane: 0, state: AdapterState::Cld });
    }

    fn lanes_en(&self) -> usize {
        if self.dec.en[1] && self.lane.len() > 1 { 2 } else { 1 }
    }

    fn start_lanes(&mut self) {
        self.lanes_started = true;
        self.phase = Phase::Lanes;
        self.train_t_enter = self.t_now.max(1);
        self.train_from_cld = !self.rec_restarted && self.c4 != C4St::Exiting;
        self.train_t_slos1 = 0;
        let n = self.lanes_en();
        let g = self.gn;
        for l in 0..n {
            let a = &mut self.lane[l];
            a.tx23 = LaneTx23::new(g.min(Gen::G3));
            a.rx23 = LaneRx23::new(g.min(Gen::G3));
            a.st = AdapterState::Training;
            a.sub = 0;
            a.t_enter = self.t_now;
            a.tx_on = true;
            a.rx_on = true;
        }
        self.note(&format!("lanes start gn={g:?} lanes={n}"));
        if let Some(code) = self.cfg.comp {
            if let Some(pat) = crate::comp::Pat::from_code(code) {
                for l in 0..n {
                    self.lane[l].comp = Some(crate::comp::PatGen::new(pat, l));
                    self.lane[l].tx_on = true;
                    self.lane[l].rx_on = false;
                }
                self.g4_lfps = 3;
                self.note(&format!("TX compliance pattern {pat:?}"));
            }
        }
        if g == Gen::G4 {
            self.gen4_phase5 = true;
            if self.rx_comp && self.cfg.fault != fault::RXC_LFPS {
                self.g4_lfps = 2;
                self.g4_lfps_t = 0;
            }
            // Start TxFFE in the partner's Tx Status byte of each enabled lane (4.1.2.4 step 4a), LFPS on Lane 0 follows
            if !self.rec_restarted {
                for l in 0..n {
                    self.write_partner14(2 + l as u8, 0x80);
                }
            }
        } else {
            for l in 0..n {
                self.regs.set_byte(13, 2 + l, 0x80); // Tx Active (4.1.2.4 step 3b)
                self.lane[l].tx_active = true;
                let b = sb::lse(LtKind::Resume, l as u8);
                if self.cfg.fault != fault::NO_LT_RESUME {
                    self.sb.send(&Txn::Lt { lse: b });
                }
                self.lane[l].resume_sent = true;
                // receiver flow: poll the partner's Tx status
                self.send_at(vec![13, 4], Purpose::PollTxffe(l as u8));
            }
        }
    }
}

// ====================================================================================================================================================
// TxFFE negotiation (USB4 4.1.2.5)
// ====================================================================================================================================================

impl Port {
    pub fn n_lanes(&self) -> usize {
        self.lanes_en()
    }

    /// Gen 2 / Gen 3 TxFFE flows (4.1.2.5.1.1.1, 4.1.2.5.1.2.1): the partner's TxFFE register read `[13, 4, rx0, rx1, tx0, tx1]`.
    fn on_txffe_poll(&mut self, l: usize, data: &[u8]) {
        if data.len() >= 6 && data[0] == 13 && data[1] == 4 {
            let (rxb, txb) = (data[2 + l], data[4 + l]);
            if txb & 0x80 != 0 && !self.lane[l].rx_locked {
                // Tx Active: enable the receiver, Rx Active = 1; the Preset in force is accepted, so Rx Locked = Clock Switch Done = 1 (4.1.2.5.1.2.1 steps 3, 4)
                self.regs.set_byte(13, l, 0x20 | 0x10 | 0x40);
                self.lane[l].rx_locked = true;
            }
            if rxb & 0x10 != 0 {
                self.lane[l].partner_rx_locked = true;
            }
        }
        if !(self.lane[l].rx_locked && self.lane[l].partner_rx_locked) {
            self.poll_due[l] = Some(self.t_now + self.cfg.scaled(T_POLL_TXFFE_MIN));
        }
    }

    fn pump_polls(&mut self) {
        for l in 0..3 {
            if let Some(t) = self.poll_due[l] {
                if self.t_now >= t && self.at_pending.is_none() && self.at_queue.is_empty() {
                    self.poll_due[l] = None;
                    self.send_at(vec![13, 4], Purpose::PollTxffe(l as u8));
                }
            }
        }
    }

    /// Write this Port's Gen 4 receiver / transmitter status bytes into the partner's Gen 4 TxFFE register (the bytes describe this Port's own Rx / Tx).
    fn g4_write(&mut self) {
        let mut d = vec![14u8, 0x84];
        d.extend_from_slice(&self.g4_out);
        self.send_at(d, Purpose::Gen4Write(0));
    }

    fn write_partner14(&mut self, byte: u8, v: u8) {
        self.g4_out[byte as usize] = v;
        self.g4_write();
    }

    /// React to a change of this Port's own Gen 4 TxFFE register (written by the partner), Tables 4-21 .. 4-23, 4.1.2.5.1.1.2 / 4.1.2.5.1.2.2.
    fn g4_react(&mut self) {
        let Some(r) = self.regs.read(14).map(|v| v.to_vec()) else { return };
        let n = self.n_lanes();
        let mut changed = false;
        for l in 0..n {
            let req = r[l];
            let tx_idx = 2 + l;
            let out_tx = self.g4_out[tx_idx];
            if req & 0x80 != 0 && out_tx & 0x40 == 0 {
                // transmitter: load the requested preset and report it (Request Done = 1)
                self.g4_out[tx_idx] = 0x80 | 0x40 | (req & 0x3F);
                changed = true;
            } else if req & 0x80 == 0 && out_tx & 0x40 != 0 {
                // New Request cleared: Request Done = 0, Start TxFFE = 0 (the receiver clears its copy)
                self.g4_out[tx_idx] = out_tx & 0x3F;
                changed = true;
            }
            let st = r[tx_idx];
            let fl = &mut self.g4_flow[l];
            if st & 0x80 != 0 && !fl.req_sent {
                fl.req_sent = true;
                self.g4_out[l] = 0x80 | 7; // Preset 7 of the 42 of Table 3-24 (defined here)
                changed = true;
            } else if fl.req_sent && !fl.done_seen && st & 0x40 != 0 && st & 0x3F == 7 {
                fl.done_seen = true;
                self.g4_out[l] = 7; // New Request = 0
                changed = true;
            } else if fl.req_sent && fl.done_seen && st & 0x40 == 0 && !fl.complete {
                fl.complete = true;
                self.regs.set_byte(14, tx_idx, st & 0x3F); // Start TxFFE cleared (R/W SC)
            }
        }
        if changed {
            self.g4_write();
        }
    }
}

// ====================================================================================================================================================
// Gen 2 / Gen 3 lane datapath
// ====================================================================================================================================================

impl Port {
    fn idle_bytes(&mut self, n: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(n);
        if self.resume_bond && self.resume_bond_dl != 0 && self.t_now >= self.resume_bond_dl {
            self.resume_bond = false;
        }
        // the test hook `tl_pause_at` swallows the bytes; the resumed-bonding hold leaves them queued
        let paused = self.tl_pause_at != 0 && self.t_now >= self.tl_pause_at;
        let hold = self.resume_bond && !self.bonded;
        while v.len() < n {
            if let Some(b) = if hold { None } else { self.tl_tx.pop_front().filter(|_| !paused) } {
                v.push(b);
            } else {
                let k = (n - v.len()).min(4);
                v.extend_from_slice(&IDLE_PACKET[..k]);
            }
        }
        v
    }

    pub fn go_lock1(&mut self, l: usize) {
        if self.train_t_enter == 0 {
            // a Training that starts from CL0 / CL1 / CL2: tTrainingAbort2 and tTrainingError count from here (4.2.1.3.3, Table 4-67)
            self.train_t_enter = self.t_now.max(1);
            self.train_from_cld = false;
            self.train_t_slos1 = 0;
        }
        self.fec_grid[l] = None;
        let a = &mut self.lane[l];
        a.tx23.stop_fec();
        a.rx23.stop_fec();
        a.rx23.seeded = false;
        a.st = AdapterState::Training;
        a.sub = 0;
        a.sent = 0;
        a.run = [0; 8];
a.lat = [0; 8];
        a.t_enter = self.t_now;
        a.t_first_slos = 0;
        // 4.2.2.2: the Logical Layer resumes Symmetric Link operation after Training from CL0 / CL1 / CL2; this model re-bonds (Lane Bonding state) and sends no Transport Layer
        // data meanwhile: the partner's receiver, in Lane Bonding, would not deliver it
        if self.bonded && self.dec.bonding {
            self.resume_bond = true;
            self.resume_bond_dl = 0;
        }
        self.bonded = false;
        self.was_bonding = false;
        self.bond_done = [false; 2];
        self.events.push_back(LlEvent::AdapterState { lane: l as u8, state: AdapterState::Training });
    }

    fn set_sub23(&mut self, l: usize, sub: u8) {
        let now = self.t_now;
        let fec = self.rsfec;
        let a = &mut self.lane[l];
        a.ts1_ready = false;
        a.sub = sub;
        a.sent = 0;
        a.run = [0; 8];
a.lat = [0; 8];
        a.t_enter = now;
        if sub == 2 {
            // LOCK2 -> TS1: new scrambler seed (4.3.1.5), RS-FEC activation right after the last SLOS2 and before the first TS1 (4.3.1.6.1)
            a.tx23.load_seed(crate::scr23::SEED_TRAIN);
            if fec {
                let e = now + a.tx23.q.len() as u64 * TICK_G23_PS;
                self.fec_grid[l] = Some(e);
                if self.cfg.fault == fault::NO_FEC_START {
                    a.tx23.fec = true;
                } else {
                    a.tx23.start_fec();
                }
            }
        }
    }

    /// Whether this lane may start RS-FEC encoding now: its block grid must coincide with that of every lane that is already encoding (one block is 25 units);
    /// otherwise it sends one more complete SLOS2 first.
    fn fec_aligned(&self, l: usize) -> bool {
        if !self.rsfec {
            return true;
        }
        let e = self.t_now + self.lane[l].tx23.q.len() as u64 * TICK_G23_PS;
        (0..3).all(|j| j == l || self.fec_grid[j].is_none_or(|g| (e.wrapping_sub(g) / TICK_G23_PS) % 25 == 0 || self.lane.get(j).is_none_or(|x| !x.tx23.fec)))
    }

    fn eval23(&mut self, l: usize) {
        let g = self.gn;
        let (mut n_ts1, mut n_ts2) = if g == Gen::G2 { (32, 16) } else { (16, 8) };
        if self.cfg.fault == fault::FEW_TS1 {
            n_ts1 = 4;
        }
        if self.cfg.fault == fault::FEW_TS2 {
            n_ts2 = 2;
        }
        let a = &self.lane[l];
        let slos_run = a.lat[0];
        match (a.st, a.sub) {
            (AdapterState::Training, 0) => {
                if a.lat[0] >= 2 && (a.sent >= 2 && a.rx_locked || self.cfg.fault == fault::LOCK_FAST) {
                    self.set_sub23(l, 1);
                }
            }
            (AdapterState::Training, 1) => {
                if a.lat[2] >= 2 && (a.sent >= 2 || (self.cfg.fault == fault::LOCK2_FAST && a.sent >= 1)) {
                    if self.fec_aligned(l) {
                        self.set_sub23(l, 2);
                    } else {
                        self.lane[l].ts1_ready = true;
                    }
                }
            }
            (AdapterState::Training, 2) => {
                if a.lat[3] >= 2 {
                    self.set_sub23(l, 1);
                } else if a.lat[4] >= 2 && a.sent >= n_ts1 && !(self.cfg.fault == fault::TRAIN_STALL_TS1 || (self.cfg.fault == fault::TRAIN_STALL_ONCE && !self.train_from_cld && self.te_count == 0) || (self.cfg.fault == fault::STALL_NO_TE && !self.train_from_cld)) {
                    self.set_sub23(l, 3);
                }
            }
            (AdapterState::Training, 3) => {
                if slos_run >= 2 {
                    self.set_sub23(l, 1);
                } else if a.lat[5] >= 2 && a.sent >= n_ts2 {
                    self.enter_cl0_23(l);
                }
            }
            (AdapterState::Bonding, 2) => {
                if a.lat[3] >= 2 {
                    self.set_sub23(l, 1);
                    self.lane[l].st = AdapterState::Training;
                } else if a.lat[4] >= 2 && a.sent >= n_ts1 {
                    self.lane[l].sub = 3;
                    self.lane[l].sent = 0;
                    self.lane[l].run = [0; 8];
self.lane[l].lat = [0; 8];
                }
            }
            (AdapterState::Bonding, 3) => {
                if slos_run >= 2 {
                    self.lane[l].st = AdapterState::Training;
                    self.set_sub23(l, 1);
                } else if a.lat[5] >= 2 && a.sent >= n_ts2 {
                    self.enter_cl0_23(l);
                }
            }
            _ => {}
        }
    }

    fn enter_cl0_23(&mut self, l: usize) {
        let was_bonding = self.lane[l].st == AdapterState::Bonding;
        self.lane[l].st = AdapterState::Cl0;
        self.lane[l].sub = 0;
        self.lane[l].deskew_sent = false;
        self.lane[l].deskew_cnt = 0;
        self.lane[l].t_enter = self.t_now;
        self.events.push_back(LlEvent::AdapterState { lane: l as u8, state: AdapterState::Cl0 });
        self.note(&format!("lane {l} CL0 (gn {:?}{})", self.gn, if was_bonding { ", bonding" } else { "" }));
        if was_bonding {
            self.bond_done[l] = true;
            if self.bond_done[0] && self.bond_done[1] {
                self.bonded = true;
                self.resume_bond = false;
                self.note("link bonded");
            }
        } else {
            if self.resume_bond && self.resume_bond_dl == 0 {
                // the first lane of a resumed Symmetric Link is in CL0: tBonding (100 us) is the most the partner needs to bond
                self.resume_bond_dl = self.t_now + T_BONDING_MAX;
            }
            if self.cfg.dfp {
                self.events.push_back(LlEvent::HotPlug { lane: l as u8, upg: false });
            }
        }
    }

    fn on_rx23(&mut self, l: usize, it: Rx23) {
        let it_copy = it.clone();
        if l == 0 {
            if matches!(it, Rx23::Os(Os::Tsnos)) {
                // the Time Stamp Point of the first of back-to-back TSNOS (7.2.1): the start of its first bit; with RS-FEC the Symbol sits in a block of 25 units that arrived whole
                if self.tsn_prev_rx + 2 * self.gn.tick_ps() < self.t_now || self.tsn_prev_rx == 0 {
                    let tick = self.gn.tick_ps();
                    let first = if self.lane[0].rx23.fec { self.t_now.saturating_sub(24 * tick) + 2 * self.rx_sym_idx as u64 * tick } else { self.t_now };
                    self.tsn_ev.push(TsnEv { tx: false, first_bit_ps: first, stamp_ps: first, delay: 0 });
                    self.tsn_rx += 1;
                }
                self.tsn_prev_rx = self.t_now;
            } else if !matches!(it, Rx23::FecCorrected(_) | Rx23::StartFec) {
                self.tsn_prev_rx = 0;
            }
        }
        self.clx_on_item23(l, &it);
        if matches!(it, Rx23::Os(Os::Deskew)) {
            if self.lanes_en() == 2 && !self.dsk_skip[l] {
                let n = self.lanes_en();
                self.deskew_note(l, n);
            }
        } else {
            self.dsk_skip[l] = false;
        }
        let a = &mut self.lane[l];
        let r = &mut a.run;
        // run counters: 0 any SLOS, 1 unused, 2 SLOS2, 3 SLOS1, 4 TS1, 5 TS2
        let (is_slos, two, ts1, ts2) = match &it {
            Rx23::Slos { two, .. } => (true, *two, false, false),
            Rx23::Ts(t) => (false, false, !t.two, t.two),
            _ => (false, false, false, false),
        };
        if !matches!(it, Rx23::FecCorrected(_) | Rx23::StartFec) {
            r[0] = if is_slos { r[0] + 1 } else { 0 };
            r[2] = if is_slos && two { r[2] + 1 } else { 0 };
            r[3] = if is_slos && !two { r[3] + 1 } else { 0 };
            r[4] = if ts1 { r[4] + 1 } else { 0 };
            r[5] = if ts2 { r[5] + 1 } else { 0 };
            for i in 0..8 {
                a.lat[i] = a.lat[i].max(r[i]);
            }
        }
        match it {
            Rx23::Data(b) => {
                // The partner reaches CL0 when it has received 2 TS2 and sent enough of its own (Table 4-46 transition 3), and sends Transport Layer data at once, while this
                // end may still be sending its last TS2 Ordered Sets (Training.TS2, or the TS2 phase of a CL0s exit): a Data Symbol after 2 received TS2 is the partner's
                // CL0, not noise, and this receiver delivers it (a Lane Adapter that has seen the partner's TS2 is in the partner's sequence already).
                let partner_in_cl0 = a.lat[5] >= 2 && (matches!(a.st, AdapterState::Training | AdapterState::Bonding) && a.sub >= 2 || self.clx.x0s == 2 || self.clx.x0s == 4);
                // A Lane Adapter in CL0s (TX) has its transmitter off and its receiver on: the partner's transmitter is on and goes on with Transport Layer traffic (4.2.1.6.1.2).
                if matches!(a.st, AdapterState::Cl0 | AdapterState::Cl0s) || partner_in_cl0 {
                    self.rx_buf[l.min(1)].extend(b);
                }
            }
            Rx23::FecUncorrectable => {
                self.err_log.push(LlErr::Rde);
                self.events.push_back(LlEvent::ErrLink(LlErr::Rde));
                if self.lane[l].st == AdapterState::Cl0 {
                    self.go_lock1(l);
                }
            }
            Rx23::BadSync => {
                self.err_log.push(LlErr::Ale);
                self.events.push_back(LlEvent::ErrLink(LlErr::Ale));
                if self.lane[l].st == AdapterState::Cl0 {
                    self.go_lock1(l);
                }
            }
            Rx23::BadOs => {
                self.err_log.push(LlErr::Ose);
                self.events.push_back(LlEvent::ErrLink(LlErr::Ose));
            }
            _ => {}
        }
        // CL0: two SLOS in a row start Training (4.2.1.4); three TS1 in a row start Lane Bonding (4.2.1.5)
        if self.lane[l].st == AdapterState::Cl0 && self.clx.x0s == 0 {
            if self.lane[l].run[0] >= 2 {
                let two = self.lane[l].run[2] >= 2;
                self.go_lock1(l);
                if two {
                    self.lane[l].sub = 1;
                }
            } else if self.lane[l].run[4] >= 3 && self.lanes_en() == 2 && self.dec.bonding && !self.bonded && !self.was_bonding {
                self.begin_bonding();
            }
        }
        if self.clx.x0s != 0 {
            self.clx_x0s_on_item(l, &it_copy);
        }
        self.eval23(l);
    }

    fn begin_bonding(&mut self) {
        self.was_bonding = true;
        self.bond_done = [false; 2];
        self.t_bond = self.t_now;
        for l in 0..self.lanes_en() {
            let a = &mut self.lane[l];
            a.rx23.deskew_seed = Some(if l == 0 { crate::scr23::SEED_LANE0 } else { crate::scr23::SEED_LANE1 });
            a.rx23.deskew_need = if self.gn == Gen::G3 { 2 } else { 1 };
            a.rx23.deskew_cnt = 0;
            a.st = AdapterState::Bonding;
            a.sub = 2;
            a.sent = 0;
            a.run = [0; 8];
a.lat = [0; 8];
            a.t_enter = self.t_now;
        }
        self.note("lane bonding start");
    }

    fn bonding_target(&self, l: usize) -> u8 {
        let _ = l;
        if self.was_bonding { 1 } else { 0 }
    }

    /// Fill the transmit queue of Gen 2 / Gen 3 lane `l` with the next unit of the current sub-state.
    fn refill23(&mut self, l: usize) {
        if self.clx.x0s != 0 && self.clx_x0s_refill(l) {
            return;
        }
        if self.clx.st != ClxSt::None && !matches!(self.clx.st, ClxSt::Low { .. }) && self.clx_refill23(l) {
            return;
        }
        let g = self.gn;
        let (st, sub) = (self.lane[l].st, self.lane[l].sub);
        let lbt = self.bonding_target(l);
        match (st, sub) {
            (AdapterState::Training, 0) => {
                if self.lane[l].t_first_slos == 0 {
                    self.lane[l].t_first_slos = self.t_now.max(1);
                }
                if self.cfg.fault == fault::SKIP_IN_LOCK && self.lane[l].sent == 3 {
                    self.lane[l].tx23.os(Os::Skip);
                }
                self.lane[l].tx23.slos(false);
                self.lane[l].sent += 1;
                if self.train_t_slos1 == 0 {
                    self.train_t_slos1 = self.t_now.max(1);
                }
            }
            (AdapterState::Training, 1) | (AdapterState::Bonding, 1) => {
                if self.lane[l].ts1_ready && self.fec_aligned(l) {
                    // at a SLOS2 boundary the START_RS_FEC / first TS1 unit goes out exactly now
                    self.set_sub23(l, 2);
                    self.refill23(l);
                    return;
                }
                self.lane[l].tx23.slos(true);
                if self.lane[l].lat[2] >= 2 {
                    self.lane[l].sent += 1; // counted after 2 SLOS2 in a row were received (Table 4-32 transition 2)
                }
            }
            (AdapterState::Training, 2) | (AdapterState::Bonding, 2) => {
                let ln = if self.cfg.fault == fault::TS1_WRONG_LANE { 1 - l as u8 } else { l as u8 };
                self.lane[l].tx23.ts(Ts::new(self.cfg.fault == fault::TS2_FIRST, lbt, ln));
                self.lane[l].sent += 1;
            }
            (AdapterState::Training, 3) | (AdapterState::Bonding, 3) => {
                self.lane[l].tx23.ts(Ts::new(true, lbt, l as u8));
                self.lane[l].sent += 1;
            }
            (AdapterState::Cl0, _) | (AdapterState::Cl0s, _) => {
                if self.was_bonding && !self.bonded {
                    // keep sending TS2 until the other Adapter is in CL0 as well (4.2.1.5)
                    self.lane[l].tx23.ts(Ts::new(true, 1, l as u8));
                    return;
                }
                let sym = self.lane[l].tx23.data_bytes();
                let bonded = self.bonded && self.lanes_en() == 2;
                if bonded && !self.lane[0].deskew_sent {
                    if !self.rsfec && !self.lane[1].tx23.q.is_empty() {
                        // lane 1 still has units queued: one more TS2 on lane 0 keeps the lanes together, so that both send the De-skew Ordered Set in the same unit
                        self.lane[0].tx23.ts(Ts::new(true, 1, 0));
                        return;
                    }
                    if self.rsfec {
                        // both lanes must send the De-skew Ordered Set in the same unit: flush the partial RS-FEC blocks with TS2 and equalize the queues with whole TS2 blocks
                        for k in 0..2 {
                            let pend = self.lane[k].tx23.fec_pending();
                            for _ in 0..(enc23::FEC_SYMS - pend) % enc23::FEC_SYMS {
                                self.lane[k].tx23.ts(Ts::new(true, 1, k as u8));
                            }
                        }
                        // lane 0 pops before lane 1 in a tick: when lane 1 triggers the refill, lane 0's unit of this tick is gone already
                        let (e0, e1) = (self.lane[0].tx23.q.len() + usize::from(self.cur_lane == 1), self.lane[1].tx23.q.len());
                        if e0 != e1 {
                            let (short, diff) = if e0 < e1 { (0, e1 - e0) } else { (1, e0 - e1) };
                            if diff % 25 == 0 {
                                for _ in 0..enc23::FEC_SYMS * (diff / 25) {
                                    self.lane[short].tx23.ts(Ts::new(true, 1, short as u8));
                                }
                            }
                        }
                    }
                    // the De-skew Ordered Set (twice at Gen 3) is the first thing after the last TS2 on both lanes at once (4.4.4); new lane seeds follow it
                    let times = if g == Gen::G3 { 2 } else { 1 };
                    for k in 0..2 {
                        for _ in 0..times {
                            if self.cfg.fault != fault::NO_DESKEW {
                                self.lane[k].tx23.os(Os::Deskew);
                            }
                        }
                        self.lane[k].deskew_sent = true;
                        let seed = if k == 0 { crate::scr23::SEED_LANE0 } else { crate::scr23::SEED_LANE1 };
                        self.lane[k].tx23.load_seed(seed);
                    }
                    return;
                }
                if self.tsn_req.is_some() && l == 0 && self.clx.st == ClxSt::None && self.clx.x0s == 0 && (!bonded || self.lane[0].deskew_sent) {
                    // a Time Sync Notification Ordered Set instead of a Data Symbol, on both Lanes of a Symmetric Link at once (4.3.1.3.1, 7.2.1)
                    self.tsn_req = None;
                    let tick = self.gn.tick_ps();
                    let (q, idx) = (self.lane[0].tx23.q.len() as u64, self.lane[0].tx23.fec_pending() as u64);
                    let first = self.t_now + if self.rsfec && self.lane[0].tx23.fec { (q + 2 * idx) * tick } else { q * tick };
                    self.lane[0].tx23.os(Os::Tsnos);
                    if bonded {
                        if self.cfg.fault == fault::TSNOS_LANE1_MISSING {
                            let bytes = self.idle_bytes(sym);
                            self.lane[1].tx23.data_sym(&bytes);
                        } else {
                            self.lane[1].tx23.os(Os::Tsnos);
                        }
                    }
                    self.tsn_ev.push(TsnEv { tx: true, first_bit_ps: first, stamp_ps: first, delay: 0 });
                    self.tsn_tx += 1;
                    return;
                }
                if bonded {
                    if l == 0 {
                        let bytes = self.idle_bytes(2 * sym);
                        let a: Vec<u8> = bytes.iter().step_by(2).copied().collect();
                        let b: Vec<u8> = bytes.iter().skip(1).step_by(2).copied().collect();
                        self.lane[0].tx23.data_sym(&a);
                        self.lane[1].tx23.data_sym(&b);
                    }
                } else {
                    let mut bytes = self.idle_bytes(sym);
                    if self.cfg.fault == fault::BAD_START_DATA && !self.lane[l].data_started {
                        bytes = vec![0x55; sym];
                    }
                    self.lane[l].data_started = true;
                    self.lane[l].tx23.data_sym(&bytes);
                }
            }
            _ => {}
        }
    }

    /// A bonded pair in CL0 whose Lanes are produced together by Lane 0: the Data Symbols, and the Ordered Sets of a CLx entry flow (`clx_refill23`).
    pub(super) fn bonded_pair(&self) -> bool {
        self.bonded
            && self.lanes_en() == 2
            && self.lane[0].st == AdapterState::Cl0
            && self.lane[1].st == AdapterState::Cl0
            && self.clx.x0s == 0
            && matches!(self.clx.st, ClxSt::None | ClxSt::Req(_) | ClxSt::NackReq(_) | ClxSt::Ack { .. } | ClxSt::Off { .. })
    }

    fn comp_word(&mut self, l: usize) -> Option<Word> {
        let g4 = self.gn == Gen::G4;
        let pg = self.lane[l].comp.as_mut()?;
        let d = if g4 { crate::gen4::pack_set(&pg.set4()) as u128 } else { pg.unit23() };
        Some(Word { kind: Kind::Raw, s: 0, d, first: false, unk: false })
    }

    fn step_lane23(&mut self, l: usize, w: Word) -> Word {
        self.cur_lane = l;
        if let Some(cw) = self.comp_word(l) {
            return cw;
        }
        if self.lane[l].rx_on && matches!(w.kind, Kind::Blk | Kind::Fec | Kind::Raw) {
            let items = self.lane[l].rx23.push(&w);
            let mut s = 0usize;
            for it in items {
                self.rx_sym_idx = s;
                if !matches!(it, Rx23::FecCorrected(_) | Rx23::StartFec) {
                    s += 1;
                }
                self.on_rx23(l, it);
            }
        }
        let exiting = matches!(self.clx.st, ClxSt::ExitLfps { .. } | ClxSt::ExitIdle { .. } | ClxSt::RespLfps { .. });
        if !self.lane[l].tx_on && !exiting {
            // words already queued (the padding of the last RS-FEC block) still go out before the transmitter idles (within tTxOff)
            return self.lane[l].tx23.q.pop_front().unwrap_or(Word::EI);
        }
        // with RS-FEC a block is only released when its 12th Symbol is in: keep producing until a unit is ready
        let mut guard = 0;
        let pair = self.bonded_pair();
        while self.lane[l].tx23.q.is_empty() && guard < 2 * enc23::FEC_SYMS + 2 {
            // a bonded pair is produced together by lane 0 (the byte stream alternates between the lanes, 4.3.1.1)
            if pair && l == 1 && !self.lane[0].deskew_sent && !self.rsfec {
                // lane 1 ran dry before lane 0: it keeps sending TS2 until the pair is produced by lane 0 (the lanes then send the De-skew Ordered Set in the same unit)
                self.lane[1].tx23.ts(Ts::new(true, 1, 1));
            } else {
                self.refill23(if pair { 0 } else { l });
            }
            guard += 1;
        }
        self.lane[l].tx23.q.pop_front().unwrap_or(Word::EI)
    }

    /// Merge the received Data of a bonded pair (byte `2k` from lane 0, `2k + 1` from lane 1) and hand it over.
    fn merge_rx(&mut self) {
        if self.bonded && self.lanes_en() == 2 {
            while !self.rx_buf[0].is_empty() && !self.rx_buf[1].is_empty() {
                let a = self.rx_buf[0].pop_front().unwrap();
                let b = self.rx_buf[1].pop_front().unwrap();
                self.tl_rx.push(a);
                self.tl_rx.push(b);
            }
        } else {
            for l in 0..2 {
                while let Some(b) = self.rx_buf[l].pop_front() {
                    self.tl_rx.push(b);
                }
            }
        }
    }
}

// ====================================================================================================================================================
// Gen 4 training and CL0
// ====================================================================================================================================================

impl Port {
    fn g4_all(&self, f: impl Fn(&LaneAd) -> bool) -> bool {
        (0..self.n_lanes()).all(|l| f(&self.lane[l]))
    }

    // run[] flags of a Gen 4 lane: 1 TS1 seen, 2 TS2 seen, 3 TS3 seen, 4 TS4 seen, 5 TS1(2) seen, 6 TS2(4) seen, 7 TS3(6) seen
    fn on_rx4(&mut self, l: usize, it: Rx4) {
        match it {
            Rx4::Ts { kind, value, body_ok } => {
                if !body_ok {
                    self.err_log.push(LlErr::Ose);
                    return;
                }
                if self.c4 == C4St::X0sResp {
                    self.x0s_resp_ts(l, kind, value);
                    return;
                }
                let a = &mut self.lane[l];
                match kind {
                    TsKind::Ts1 => a.run[1] = 1,
                    TsKind::Ts2 => a.run[2] = 1,
                    TsKind::Ts3 => a.run[3] = 1,
                    TsKind::Ts4 => a.run[4] = 1,
                }
                if kind == TsKind::Ts1 && value == 2 {
                    a.run[5] = 1;
                }
                if kind == TsKind::Ts2 && value == 4 {
                    a.run[6] = 1;
                }
                if kind == TsKind::Ts3 && value == 6 {
                    a.run[7] = 1;
                }
                if kind == TsKind::Ts4 && value == 15 {
                    let n = self.n_lanes();
                    self.lane[l].rx4.activate(n);
                }
            }
            Rx4::Block { syms, .. } => {
                self.lane[l].blocks_rx += 1;
                self.rx_blk_units = (syms.len() / 4) as u64;
                // the lanes the block was distributed over: the share holds 504 / n Symbols
                let n = (gen4::BLOCK_SYMS / syms.len().max(1)).clamp(1, 3);
                if n == 1 {
                    self.handle_block(&syms);
                } else {
                    self.pending_shares[l] = Some(syms);
                    self.dsk_t[l] = self.t_now.max(1);
                    if (0..n).all(|k| self.pending_shares[k].is_some()) {
                        // the lanes' shares of a block complete at the same time on a link without skew (the share is the same length on every lane)
                        let (mn, mx) = (0..n).fold((u64::MAX, 0), |(a, b), k| (a.min(self.dsk_t[k]), b.max(self.dsk_t[k])));
                        self.dsk_t = [0; 3];
                        self.max_skew_ps = self.max_skew_ps.max(mx - mn);
                        let buf = if self.cfg.fault == fault::DESKEW_SMALL { 20 * NS } else { self.cfg.deskew_buf_ps };
                        if mx - mn > buf {
                            self.note(&format!("De-skew Buffer Error: skew {} ps", mx - mn));
                            self.dbe_count += 1;
                            self.err_log.push(LlErr::Dbe);
                            self.events.push_back(LlEvent::ErrLink(LlErr::Dbe));
                            self.pending_shares = [None, None, None];
                            self.initiate_recovery();
                            return;
                        }
                        let mut shares: Vec<Vec<(u16, bool)>> = (0..n).map(|k| self.pending_shares[k].take().unwrap()).collect();
                        if std::mem::take(&mut self.rx_inject) {
                            // a line error: 24 Symbols of the block arrive wrong (more than the 12 the RS(504,480) code corrects)
                            for x in shares[0].iter_mut().take(24) {
                                x.0 ^= 0x2AA;
                            }
                        }
                        match merge_block(&shares) {
                            Ok((all, c)) => {
                                if c > 0 {
                                    self.blocks_rx_corrected += 1;
                                }
                                self.handle_block(&all)
                            }
                            Err(()) => {
                                self.blocks_rx_bad += 1;
                                self.link_error4(LlErr::Rde);
                            }
                        }
                    }
                }
            }
            Rx4::BlockUncorrectable => {
                self.link_error4(LlErr::Rde);
            }
            Rx4::ClOff { state, index } => {
                if index == 0 && !self.asym_on_cl_off(l) && l == 0 {
                    self.clx4_rx_cl_off(state);
                }
            }
            Rx4::FirstOs(c) => match c {
                gen4::Ctl::Unbond => self.asym_on_unbond(l),
                gen4::Ctl::Deskew(0) => self.asym_on_deskew_first(l),
                _ => {}
            },
            _ => {}
        }
        self.eval4();
    }

    fn handle_block(&mut self, syms: &[(u16, bool)]) {
        let mut tsn_skip = 0usize;
        if syms[0].1 {
            // a block that starts with Ordered Sets: DESKEW, CL0s_EXIT, ...
            if let Some(c) = Ctl::from_trits(gen4::sym_to_trits(syms[0].0, true)) {
                self.note(&format!("gen4 OS block {c:?}"));
                match c {
                    Ctl::Deskew(_) => {
                        for l in 0..self.n_lanes() {
                            self.lane[l].deskew_rx = true;
                        }
                        self.asym_deskew_done();
                    }
                    Ctl::Cl0sExit(p) => self.x0s_on_phase(p),
                    Ctl::Unbond => self.asym_unbond_done(),
                    Ctl::Tsnos => {
                        // 24 Gen 4 TSNOS at the start of the block: the Time Stamp Point is the block's first Set (it arrived `units - 1` units before the block completed) less the
                        // Symbols Delay of the first TSNOS (7.2.2); the Symbols Delay Symbols are not Transport Layer data
                        let sets = syms.chunks(4).take_while(|g| g.len() == 4 && g[..3].iter().all(|s| s.1 && s.0 == syms[0].0) && !g[3].1).count();
                        let delay = syms[3].0;
                        let first = self.t_now.saturating_sub(self.rx_blk_units.saturating_sub(1) * crate::t::TICK_G4_PS);
                        self.tsn_ev.push(TsnEv { tx: false, first_bit_ps: first, stamp_ps: first.saturating_sub(delay as u64 * crate::t::TICK_G4_PS / 4), delay });
                        self.tsn_rx += 1;
                        tsn_skip = sets * 4;
                    }
                    _ => {}
                }
            }
        }
        // Transport Layer bits: the 11-bit Data Symbols of the block in order, MSB first
        let mut bits: Vec<u8> = Vec::with_capacity(480 * 11);
        for s in syms.iter().take(480).skip(tsn_skip).filter(|s| !s.1) {
            for b in (0..11).rev() {
                bits.push(((s.0 >> b) & 1) as u8);
            }
        }
        for c in bits.chunks_exact(8) {
            self.tl_rx.push(c.iter().fold(0u8, |a, &b| (a << 1) | b));
        }
    }

    fn sub4_ind(&self) -> u8 {
        match self.lane[0].sub {
            0 => {
                if self.g4_all(|x| x.run[1] >= 1 || x.run[2] >= 1) { 2 } else { 1 }
            }
            1 => {
                if (0..self.n_lanes()).all(|l| self.g4_flow[l].complete) { 4 } else { 3 }
            }
            2 => {
                if self.g4_all(|x| x.run[3] >= 1 || x.run[4] >= 1) { 6 } else { 5 }
            }
            _ => 0,
        }
    }

    fn eval4(&mut self) {
        if self.cfg.fault == fault::EXIT_STALL && self.exit_to == 0 && self.c4 == C4St::Exiting {
            return;
        }
        let sub = self.lane[0].sub;
        let need = if self.cfg.fault == fault::G4_FEW_TS1 && self.lane[0].sub == 0 { 4 } else { 16 };
        let ind = self.sub4_ind();
        // every enabled lane has sent its 16 Training Sequences of this Indication (Table 4-34)
        let sent_ok = (0..self.n_lanes()).all(|l| self.lane[l].sent_ind >= need && self.lane[l].ts_indication == ind);
        match sub {
            0 => {
                if self.sub4_ind() == 2 && sent_ok && self.g4_all(|x| x.run[5] >= 1 || x.run[2] >= 1) {
                    self.set_sub4(1);
                }
            }
            1 => {
                if self.sub4_ind() == 4 && sent_ok && self.g4_all(|x| x.run[6] >= 1 || x.run[3] >= 1 || x.run[4] >= 1) {
                    self.set_sub4(2);
                }
            }
            2 => {
                if self.sub4_ind() == 6 && sent_ok && self.g4_all(|x| x.run[7] >= 1 || x.run[4] >= 1) {
                    self.set_sub4(3);
                }
            }
            _ => {}
        }
    }

    fn set_sub4(&mut self, sub: u8) {
        let now = self.t_now;
        for l in 0..self.n_lanes() {
            let a = &mut self.lane[l];
            a.sub = sub;
            a.sent = 0;
            a.sent_ind = 0;
            a.t_enter = now;
            if sub == 1 {
                a.tx4.ts.load_prts(l);
            }
            if sub == 3 {
                a.ts4_counter = 0;
                a.ts4_started = false;
                a.ts4_last = false;
            }
        }
        self.note(&format!("gen4 sub-state {sub}"));
    }

    fn refill4(&mut self, l: usize) {
        let n = self.n_lanes();
        if l == 0 && self.lane[0].st == AdapterState::Training && self.lane[0].sub == 3 && self.lane[0].ts4_last {
            // TS4 with Counter Fh has been sent on every enabled lane: scrambling, pre-coding and RS-FEC start together (4.2.1.3.2.2, 4.4.1.2)
            for k in 0..n {
                self.g4_to_cl0(k);
            }
        }
        if self.lane[l].st == AdapterState::Training {
            {
                let sub = self.lane[l].sub;
                let ind = self.sub4_ind();
                if self.lane[l].ts_indication != ind {
                    // the 16 TS the transitions of Table 4-34 ask for are counted with the Indication that is in force
                    self.lane[l].ts_indication = ind;
                    self.lane[l].sent_ind = 0;
                }
                match sub {
                    0 => self.lane[l].tx4.ts(TsKind::Ts1, ind),
                    1 => self.lane[l].tx4.ts(TsKind::Ts2, ind),
                    2 => self.lane[l].tx4.ts(TsKind::Ts3, ind),
                    _ => {
                        if l == 0 {
                            if !self.lane[0].ts4_started {
                                self.lane[0].ts4_started = true;
                                self.ssc_t = self.t_now;
                            }
                            if !self.ssc && self.t_now >= self.ssc_t + 2 * US {
                                self.ssc = true;
                                self.ssc_on_t = self.t_now;
                            }
                        }
                        let c = self.lane[0].ts4_counter;
                        self.lane[l].tx4.ts(TsKind::Ts4, c);
                        if c == 15 {
                            self.lane[l].ts4_last = true;
                        }
                        let dwell = if self.cfg.fault == fault::G4_SSC_EARLY { 500 * NS } else { 3 * US };
                        if l + 1 == n && self.ssc && self.t_now >= self.ssc_on_t + dwell && c < 15 {
                            // advance the shared counter once all lanes have taken this value (every lane increments simultaneously, 4.2.1.3.2.2)
                            let nc = if self.cfg.fault == fault::G4_TS4_SKIP && c == 3 { 5 } else { c + 1 };
                            for k in 0..n {
                                self.lane[k].ts4_counter = nc;
                            }
                        }
                    }
                }
                if sub < 3 {
                    self.lane[l].sent_ind += 1;
                }
                return;
            }
        }
        let nt = self.ntx_v();
        if matches!(self.lane[l].st, AdapterState::Cl0 | AdapterState::Cl0s) && self.lane[l].tx_on && (l == 0 || nt == 1) {
            // De-skew Block first, then data blocks; a CL0s exit puts 24 CL0s_EXIT Ordered Sets at the start of a block (4.2.1.6.5.1.2); an asymmetric transition an UNBOND block
            // (4.2.2.5.2 step 2) and, on the responder, a De-skew Block over one transmitter more (4.2.2.5.1 step 12)
            let os = if self.lane[0].deskew_sent && self.t_now >= self.x0s_os_from { self.x0s_os.take() } else { None };
            let unbond = self.asym_st == AsymSt::IUnbond && self.lane[0].deskew_sent;
            let deskew_all = self.asym_deskew_block_due();
            let mut n_dist = nt;
            let payload: Vec<(u16, bool)> = if unbond {
                let cnt = if self.cfg.fault == fault::ASYM_NO_UNBOND { 100 } else { gen4::BLOCK_PAYLOAD_SETS };
                let mut p: Vec<(u16, bool)> = (0..cnt).flat_map(|_| [(gen4::Ctl::Unbond.binary(), true); 4]).collect();
                p.resize(480, (0, false));
                p
            } else if deskew_all {
                n_dist = if self.cfg.fault == fault::ASYM_LONE_DESKEW { nt } else { nt + 1 };
                gen4::deskew_payload(n_dist)
            } else if let Some(ph) = os {
                let cnt = if self.cfg.fault == fault::X0S_OS_SHORT { 16 } else { 24 };
                let mut p: Vec<(u16, bool)> = Vec::with_capacity(480);
                for _ in 0..cnt {
                    p.extend([(gen4::Ctl::Cl0sExit(ph).binary(), true); 4]);
                }
                let nsyms = 480 - p.len();
                let b = self.idle_bytes(nsyms * 11 / 8);
                let mut bits = Vec::with_capacity(nsyms * 11);
                for &x in &b {
                    for k in (0..8).rev() {
                        bits.push((x >> k) & 1);
                    }
                }
                p.extend(bits.chunks(11).map(|c| (c.iter().fold(0u16, |a, &b| (a << 1) | b as u16), false)));
                p
            } else if !self.lane[0].deskew_sent {
                for k in 0..n {
                    self.lane[k].deskew_sent = true;
                }
                if self.cfg.fault == fault::G4_NO_DESKEW {
                    (0..480u16).map(|i| ((i * 5 + 1) & 0x7FF, false)).collect()
                } else {
                    let mut p = gen4::deskew_payload(n);
                    if self.cfg.fault == fault::G4_BAD_CTRL {
                        p[5].1 = false;
                    }
                    p
                }
            } else if let Some(tsp) = self.tsn_req.filter(|_| self.lane[0].deskew_sent) {
                // 24 Gen 4 TSNOS at the start of the block after the Time Stamp Point, each with the Symbols Delay from the Time Stamp Point to the block start (7.2.2, 4.3.2.6.5)
                self.tsn_req = None;
                let mut delay = (self.t_now.saturating_sub(tsp) * 4 / crate::t::TICK_G4_PS) as u16;
                if self.cfg.fault == fault::TSNOS_DELAY_BIG {
                    delay = 1001;
                }
                let cnt = if self.cfg.fault == fault::TSNOS_FEW { 23 } else { 24 };
                let mut p: Vec<(u16, bool)> = Vec::with_capacity(480);
                for i in 0..cnt {
                    let d = if self.cfg.fault == fault::TSNOS_DELAY_VARIES { delay + (i % 2) as u16 } else { delay };
                    p.extend([(gen4::Ctl::Tsnos.binary(), true), (gen4::Ctl::Tsnos.binary(), true), (gen4::Ctl::Tsnos.binary(), true), (d, false)]);
                }
                let nsyms = 480 - p.len();
                let b = self.idle_bytes(nsyms * 11 / 8 + 1);
                let mut bits = Vec::with_capacity(nsyms * 11 + 8);
                for &x in &b {
                    for k in (0..8).rev() {
                        bits.push((x >> k) & 1);
                    }
                }
                p.extend(bits.chunks_exact(11).take(nsyms).map(|c| (c.iter().fold(0u16, |a, &b| (a << 1) | b as u16), false)));
                self.tsn_ev.push(TsnEv { tx: true, first_bit_ps: self.t_now, stamp_ps: tsp, delay });
                self.tsn_tx += 1;
                p
            } else {
                let b = self.idle_bytes(660);
                let mut bits = Vec::with_capacity(5280);
                for &x in &b {
                    for k in (0..8).rev() {
                        bits.push((x >> k) & 1);
                    }
                }
                bits.chunks(11).map(|c| (c.iter().fold(0u16, |a, &b| (a << 1) | b as u16), false)).collect()
            };
            let blk = gen4::fec_block(&payload);
            let per = blk.distribute(n_dist);
            for k in 0..n_dist {
                self.lane[k].tx4.block(&per[k]);
            }
            if unbond {
                // the switching lane (the last one) carries its share of the UNBOND block, then CL_OFF with state 1t and Index 0t (and one run per Re-timer), then goes off
                let k = self.asym_k;
                let cnt = if self.cfg.fault == fault::ASYM_FEW_OFF { 100 } else { 126 };
                self.lane[k].tx4.os_sets(gen4::Ctl::ClOff(1, 0), cnt);
                for i in 1..=self.cfg.retimers {
                    self.lane[k].tx4.os_sets(gen4::Ctl::ClOff(1, i), 126);
                }
                self.ntx = nt - 1;
                self.asym_st = AsymSt::IClOff;
            }
            if deskew_all {
                self.ntx = nt + 1;
                let kn = self.asym_k;
                self.lane[kn].st = AdapterState::Cl0;
                self.finish_asym(false);
            }
        }
    }

    fn g4_to_cl0(&mut self, l: usize) {
        self.lane[l].st = AdapterState::Cl0;
        self.lane[l].t_enter = self.t_now;
        self.lane[l].deskew_sent = false;
        if self.cfg.fault != fault::G4_NO_SCRAMBLE {
            self.lane[l].tx4.activate();
        }
        self.events.push_back(LlEvent::AdapterState { lane: l as u8, state: AdapterState::Cl0 });
        self.note(&format!("gen4 lane {l} CL0"));
        if l + 1 == self.n_lanes() {
            if self.asym == 0 {
                self.ntx = self.n_lanes();
                self.nrx = self.n_lanes();
            }
            self.rec_done();
            self.clx4_done();
        }
        if self.cfg.dfp && !self.rec_restarted && self.c4 != C4St::X0sInit {
            self.events.push_back(LlEvent::HotPlug { lane: l as u8, upg: false });
        }
    }

    fn step_lane4(&mut self, l: usize, w: Word) -> Word {
        if let Some(cw) = self.comp_word(l) {
            return cw;
        }
        let n = self.n_lanes();
        // Lane 0 LFPS handshake of Phase 4 (4.1.2.4 step 4)
        if self.lane[l].st == AdapterState::Training && self.g4_lfps < 3 {
            if l == 0 {
                return self.g4_lfps_step(w);
            }
            return Word::EI;
        }
        if let Some(at) = self.g4_rx_on_at {
            if self.t_now >= at {
                let nk = if self.c4 == C4St::X0sResp { self.lane.len().min(3) } else { n };
                for k in 0..nk {
                    if self.c4 != C4St::X0sResp || self.x0s.rmask & (1 << k) != 0 {
                        self.lane[k].rx_on = true;
                    }
                }
                self.g4_rx_on_at = None;
            }
        }
        if l == self.x0s.rlane() {
            self.x0s_resp_lfps(&w);
        }
        if self.lane[l].rx_on {
            if let Some(it) = self.lane[l].rx4.push(&w) {
                self.on_rx4(l, it);
            }
        }
        if self.c4 == C4St::X0sInit {
            if let Some(o) = self.x0s_init_tx(l) {
                return o;
            }
        }
        if !self.lane[l].tx_on {
            return Word::EI;
        }
        if self.lane[l].tx4.q.is_empty() && !matches!(self.c4, C4St::Entering { tx_sent: true, .. }) {
            self.refill4(l);
        }
        self.lane[l].tx4.q.pop_front().unwrap_or(Word::EI)
    }

    fn g4_lfps_step(&mut self, w: Word) -> Word {
        let tick = self.gn.tick_ps();
        let half = (20 * NS + tick / 2) / tick; // 20 ns high, 20 ns low: tPeriod 40 ns (Table 3-33: 20 .. 80 ns), duty 50 %
        let a = &mut self.lane[0];
        if w.kind == Kind::Lfps {
            let lvl = w.d & 1 == 1;
            if lvl && !a.lfps_last {
                a.lfps_rx_cycles += 1;
                if a.lfps_rx_cycles == 1 {
                    a.lfps_rx_at_detect = a.lfps_tx_cycles;
                }
            }
            a.lfps_last = lvl;
            a.lfps_rx_seen = true;
            self.g4_rx_lfps_end = None;
        } else if a.lfps_rx_seen && self.g4_rx_lfps_end.is_none() {
            self.g4_rx_lfps_end = Some(self.t_now);
            self.g4_rx_on_at = Some(self.t_now + T_CLX_IDLE_RX_MIN + 20 * NS);
        }
        match self.g4_lfps {
            0 => {
                if self.t_now < self.g4_lfps_hold {
                    return Word::EI;
                }
                self.g4_lfps = 1;
                self.lane[0].lfps_ticks = 0;
                self.lane[0].lfps_tx_cycles = 0;
                self.lfps_out(half)
            }
            1 => {
                let a = &self.lane[0];
                let need = if self.cfg.fault == fault::G4_SHORT_LFPS { 4 } else { 16 };
                let ready = a.lfps_rx_cycles >= 1 && a.lfps_tx_cycles >= a.lfps_rx_at_detect + need;
                if ready && a.lfps_ticks % (2 * half) == 0 {
                    self.g4_lfps = 2;
                    self.g4_lfps_t = self.t_now;
                    return Word::EI;
                }
                self.lfps_out(half)
            }
            _ => {
                if self.t_now >= self.g4_lfps_t + if self.cfg.fault == fault::G4_PREDATA { 300 * NS } else { 100 * NS } {
                    self.g4_lfps = 3;
                    for k in 0..self.n_lanes() {
                        self.lane[k].tx_on = true;
                        self.lane[k].tx4 = LaneTx4::new(k);
                        self.lane[k].sub = 0;
                        self.lane[k].sent_ind = 0;
                        self.lane[k].t_enter = self.t_now;
                    }
                    self.note("gen4 training TS1 start");
                    // lane 0 starts together with the other lanes
                    self.refill4(0);
                    return self.lane[0].tx4.q.pop_front().unwrap_or(Word::EI);
                }
                Word::EI
            }
        }
    }

    fn lfps_out(&mut self, half: u64) -> Word {
        let t = self.lane[0].lfps_ticks;
        let lvl = if self.cfg.fault == fault::G4_LFPS_DUTY { (t % (2 * half)) < (2 * half) * 3 / 4 } else { (t / half) % 2 == 0 };
        self.lane[0].lfps_ticks = t + 1;
        if lvl && t % (2 * half) == 0 {
            self.lane[0].lfps_tx_cycles += 1;
        }
        Word::lfps(lvl)
    }

    // ------------------------------------------------------------------------------------------------------------------------------------------------

    pub fn step(&mut self, t: u64, rx: &Pins) -> Pins {
        self.t_now = t;
        if self.phase == Phase::Disconnecting && self.cfg.reconnect && t >= self.sb.force_low_until {
            self.reinit();
        }
        let sbl = rx.sb.unwrap_or(false);
        let out_sb = self.sb.step(t, sbl);
        while let Some(e) = self.sb.pop_event() {
            match e {
                SbEv::Txn(x) => self.on_txn(x),
                SbEv::Connect => self.on_connect(),
                SbEv::Disconnect => {
                    self.rx_comp_exit();
                    if self.cfg.reconnect && !self.rx_comp && matches!(self.phase, Phase::P3 | Phase::P4 | Phase::Lanes) {
                        self.reinit();
                    }
                }
                _ => {}
            }
        }
        self.step_init(sbl);
        self.rec_tick();
        self.clx4_tick(rx);
        self.asym_tick(rx);
        if matches!(self.phase, Phase::Lanes) {
            self.pump_at();
        }
        self.pump_polls();
        let mut out = Pins { lane: [Word::EI; 3], sb: Some(out_sb), ssc: self.ssc };
        if self.phase == Phase::Lanes {
            let n = if self.gn == Gen::G4 { self.n_lanes().max(self.ntx_v()).max(self.nrx_v()).max(if self.asym_st != AsymSt::None { 3 } else { 0 }).min(self.lane.len()) } else { self.n_lanes() };
            for l in 0..n {
                out.lane[l] = if self.gn == Gen::G4 { self.step_lane4(l, rx.lane[l]) } else { self.step_lane23(l, rx.lane[l]) };
            }
            if let Some(every) = self.cfg.tsnos_every {
                if self.lane[0].st == AdapterState::Cl0 && self.clx.st == ClxSt::None && self.c4 == C4St::None {
                    if self.tsn_next == 0 {
                        self.tsn_next = self.t_now + every;
                    } else if self.t_now >= self.tsn_next {
                        self.request_tsnos();
                        self.tsn_next = self.t_now + every;
                    }
                }
            }
            if self.gn != Gen::G4 {
                self.merge_rx();
                self.bonding_trigger();
                self.clx_step(rx);
                self.train_timers();
            }
            if self.cfg.fault == fault::TX_SKEW {
                self.tx_skew(&mut out);
            }
        }
        out.ssc = self.ssc;
        out
    }

    fn bonding_trigger(&mut self) {
        if self.lanes_en() == 2 && !self.bonded && !self.was_bonding && self.dec.bonding && self.cfg.ll.lane_bonding && self.cfg.dfp {
            if self.lane.iter().take(2).all(|a| a.st == AdapterState::Cl0) {
                self.begin_bonding();
            }
        }
        if self.was_bonding && !self.bonded && self.t_now > self.t_bond + 100 * US {
            // Lane Bonding did not complete within tBonding: disconnect (4.2.2.2)
            self.note("tBonding expired");
            self.disconnect();
        }
    }

    fn clx_step(&mut self, rx: &Pins) {
        let now = self.t_now;
        if let Some((t, st)) = self.clx_slow_off {
            if now >= t {
                self.clx_slow_off = None;
                self.clx.st = st;
                for k in 0..self.lanes_en() {
                    self.lane[k].rx_on = self.lane[k].rx_on && !matches!(st, ClxSt::Off { kind, .. } if kind != 0);
                }
            }
        }
        if let Some((t, st)) = self.clx_slow {
            if now >= t && self.clx.st == ClxSt::None {
                self.clx_slow = None;
                self.clx.requested = Some(255);
                self.clx.st = st;
            }
        }
        if let Some((t, st)) = self.clx_cross_slow {
            if now >= t && matches!(self.clx.st, ClxSt::Req(_)) {
                self.clx_cross_slow = None;
                self.clx.requested = Some(255);
                self.clx.st = st;
            }
        }
        if let ClxSt::NackReq(k) = self.clx.st {
            // the partner's request is no longer arriving: the rejection is over and this Port may request again (4.2.1.6.1.2)
            if now > self.clx.req_rx_t + T_CLX_CROSS_QUIET {
                self.clx.st = ClxSt::Req(k);
                self.clx.req_produced = false;
                self.clx.requested = Some(k);
                self.clx_note(format!("partner request ended: CL{k}_REQ again"));
            }
        }
        if self.lane[0].st == AdapterState::Cl0 {
            self.clx_tick();
        }
        if matches!(self.clx.st, ClxSt::Low { .. } | ClxSt::ExitLfps { .. } | ClxSt::RespWarm { .. } | ClxSt::RespLfps { .. } | ClxSt::ExitIdle { .. }) || (self.clx.x0s == 0 && false) {
            self.clx_low_tick(rx);
        }
        if self.clx.x0s == 5 && now >= self.clx.x0s_t {
            self.clx.x0s = 2;
            self.clx.x0s_sent = 0;
        }
        if let Some(at) = self.clx_rx_enable_at {
            if now >= at {
                for l in 0..self.lanes_en() {
                    self.lane[l].rx_on = true;
                }
                self.clx_rx_enable_at = None;
            }
        }
    }

    /// A Disconnect is over: the Port forgets the Link and starts Lane Initialization again, keeping what a test or the Transport Layer reads (logs, counters, events).
    fn reinit(&mut self) {
        let now = self.t_now;
        let cfg = self.cfg.clone();
        let (log, events, err_log, tsn_ev) = (std::mem::take(&mut self.log), std::mem::take(&mut self.events), std::mem::take(&mut self.err_log), std::mem::take(&mut self.tsn_ev));
        let (disc, tsn_tx, tsn_rx, entered, exited, reconn) = (self.disconnects, self.tsn_tx, self.tsn_rx, self.clx.entered, self.clx.exited, self.reconnects);
        *self = Port::new(cfg);
        self.log = log;
        self.events = events;
        self.err_log = err_log;
        self.tsn_ev = tsn_ev;
        (self.disconnects, self.tsn_tx, self.tsn_rx, self.clx.entered, self.clx.exited, self.reconnects) = (disc, tsn_tx, tsn_rx, entered, exited, reconn + 1);
        self.t_now = now;
        self.note("Disconnect over: Lane Initialization starts again");
        self.start(now);
    }

    pub fn disconnect(&mut self) {
        self.sb.drive_low(self.t_now, self.cfg.scaled(T_DISCONNECT_TX_MIN));
        for l in 0..self.lane.len() {
            self.lane[l].st = AdapterState::Cld;
            self.lane[l].tx_on = false;
            self.lane[l].rx_on = false;
        }
        self.phase = Phase::Disconnecting;
        self.train_t_enter = 0;
        self.disconnects += 1;
    }
}

// ====================================================================================================================================================
// Test hooks (`#[doc(hidden)]`): the boundary tests of `tests/boundary_core2.rs` put the Port in a state set from outside and read the state that no output shows.
// ====================================================================================================================================================

impl Port {
    #[doc(hidden)]
    pub fn test_get(&self, k: &str) -> u64 {
        match k {
            "bcast_tx" => self.bcast_tx as u64,
            "bcast_rx" => self.bcast_rx as u64,
            "last_bcast" => self.last_bcast,
            "t_phase2_done" => self.t_phase2_done,
            "lanes_started" => self.lanes_started as u64,
            "at_cmds" => self.at_cmds_rx_while_waiting as u64,
            "sb_hi_sent" => self.sb_hi_sent as u64,
            "train_from_cld" => self.train_from_cld as u64,
            "rec_restarted" => self.rec_restarted as u64,
            "resume_bond" => self.resume_bond as u64,
            "resume_bond_dl" => self.resume_bond_dl,
            "tl_pause_at" => self.tl_pause_at,
            "tsn_prev_rx" => self.tsn_prev_rx,
            "at_pending" => self.at_pending.is_some() as u64,
            "at_t0" => self.at_pending.as_ref().map(|p| p.2).unwrap_or(0),
            "at_queue" => self.at_queue.len() as u64,
            "p3_at" => self.p3_at.unwrap_or(0),
            "peer_lc" => self.peer_lc.map(|v| v as u64 + 1).unwrap_or(0),
            "poll_due0" => self.poll_due[0].unwrap_or(0),
            "poll_due1" => self.poll_due[1].unwrap_or(0),
            "t_p4_enter" => self.t_p4_enter,
            "train_t_enter" => self.train_t_enter,
            "tsn_next" => self.tsn_next,
            "ssc_t" => self.ssc_t,
            "ssc_on_t" => self.ssc_on_t,
            "g4_out0" => self.g4_out[0] as u64,
            "g4_out1" => self.g4_out[1] as u64,
            "g4_out2" => self.g4_out[2] as u64,
            "g4_out3" => self.g4_out[3] as u64,
            "fl0_req" => self.g4_flow[0].req_sent as u64,
            "fl0_done" => self.g4_flow[0].done_seen as u64,
            "fl0_complete" => self.g4_flow[0].complete as u64,
            "was_bonding" => self.was_bonding as u64,
            "t_bond" => self.t_bond,
            "rx_buf0" => self.rx_buf[0].len() as u64,
            "ssc" => self.ssc as u64,
            "tsn_req" => self.tsn_req.is_some() as u64,
            "x0s_os" => self.x0s_os.map(|v| v as u64 + 1).unwrap_or(0),
            "g4_lfps" => self.g4_lfps as u64,
            "g4_lfps_t" => self.g4_lfps_t,
            "g4_rx_on_at" => self.g4_rx_on_at.unwrap_or(0),
            "g4_rx_lfps_end" => self.g4_rx_lfps_end.unwrap_or(0),
            "ntx" => self.ntx as u64,
            "nrx" => self.nrx as u64,
            "clx_cross_slow" => self.clx_cross_slow.map(|c| c.0).unwrap_or(0),
            "fl1_req" => self.g4_flow[1].req_sent as u64,
            "fl1_done" => self.g4_flow[1].done_seen as u64,
            "fl1_complete" => self.g4_flow[1].complete as u64,
            "bond_done0" => self.bond_done[0] as u64,
            "bond_done1" => self.bond_done[1] as u64,
            _ => panic!("test_get: unknown key {k}"),
        }
    }

    #[doc(hidden)]
    pub fn test_set(&mut self, k: &str, v: u64) {
        match k {
            "bcast_tx" => self.bcast_tx = v as u32,
            "bcast_rx" => self.bcast_rx = v as u32,
            "last_bcast" => self.last_bcast = v,
            "t_phase2_done" => self.t_phase2_done = v,
            "lanes_started" => self.lanes_started = v != 0,
            "at_cmds" => self.at_cmds_rx_while_waiting = v as u32,
            "sb_hi_sent" => self.sb_hi_sent = v != 0,
            "train_from_cld" => self.train_from_cld = v != 0,
            "rec_restarted" => self.rec_restarted = v != 0,
            "resume_bond" => self.resume_bond = v != 0,
            "resume_bond_dl" => self.resume_bond_dl = v,
            "tl_pause_at" => self.tl_pause_at = v,
            "tsn_prev_rx" => self.tsn_prev_rx = v,
            "p3_at" => self.p3_at = if v == 0 { None } else { Some(v) },
            "poll_due0" => self.poll_due[0] = if v == 0 { None } else { Some(v) },
            "poll_due1" => self.poll_due[1] = if v == 0 { None } else { Some(v) },
            "tsn_next" => self.tsn_next = v,
            "ssc_t" => self.ssc_t = v,
            "ssc_on_t" => self.ssc_on_t = v,
            "g4_out0" => self.g4_out[0] = v as u8,
            "g4_out1" => self.g4_out[1] = v as u8,
            "g4_out2" => self.g4_out[2] = v as u8,
            "g4_out3" => self.g4_out[3] = v as u8,
            "was_bonding" => self.was_bonding = v != 0,
            "bonded" => self.bonded = v != 0,
            "t_bond" => self.t_bond = v,
            "ssc" => self.ssc = v != 0,
            "g4_lfps" => self.g4_lfps = v as u8,
            "x0s_os" => self.x0s_os = if v == 0 { None } else { Some(v as u8 - 1) },
            "x0s_os_from" => self.x0s_os_from = v,
            "g4_lfps_t" => self.g4_lfps_t = v,
            "g4_lfps_hold" => self.g4_lfps_hold = v,
            "g4_rx_on_at" => self.g4_rx_on_at = if v == 0 { None } else { Some(v) },
            "ntx" => self.ntx = v as usize,
            "nrx" => self.nrx = v as usize,
            "fl0_req" => self.g4_flow[0].req_sent = v != 0,
            "fl0_done" => self.g4_flow[0].done_seen = v != 0,
            "fl0_complete" => self.g4_flow[0].complete = v != 0,
            "fl1_req" => self.g4_flow[1].req_sent = v != 0,
            "fl1_done" => self.g4_flow[1].done_seen = v != 0,
            "fl1_complete" => self.g4_flow[1].complete = v != 0,
            _ => panic!("test_set: unknown key {k}"),
        }
    }

    /// Queue an AT command of purpose 0 = ReadLc, 1 = PollTxffe(l), 2 = Gen4Write.
    #[doc(hidden)]
    pub fn test_send_at(&mut self, d: Vec<u8>, why: u8, l: u8) {
        let p = match why {
            0 => Purpose::ReadLc,
            1 => Purpose::PollTxffe(l),
            _ => Purpose::Gen4Write(0),
        };
        self.send_at(d, p);
    }

    #[doc(hidden)]
    pub fn test_pump_at(&mut self) {
        self.pump_at();
    }

    #[doc(hidden)]
    pub fn test_on_txn(&mut self, t: Txn) {
        self.on_txn(t);
    }

    #[doc(hidden)]
    pub fn test_on_lt(&mut self, lse: u8) {
        self.on_lt(lse);
    }

    #[doc(hidden)]
    pub fn test_after_reg_write(&mut self, data: &[u8]) {
        self.after_reg_write(data, None);
    }

    #[doc(hidden)]
    pub fn test_on_at_resp(&mut self, why: u8, l: u8, data: &[u8]) {
        let p = match why {
            0 => Purpose::ReadLc,
            1 => Purpose::PollTxffe(l),
            _ => Purpose::Gen4Write(0),
        };
        self.on_at_resp(p, data);
    }

    #[doc(hidden)]
    pub fn test_finish_phase3(&mut self, peer: u32) {
        self.finish_phase3(peer);
    }

    #[doc(hidden)]
    pub fn test_step_init(&mut self) {
        self.step_init(false);
    }

    #[doc(hidden)]
    pub fn test_on_connect(&mut self) {
        self.on_connect();
    }

    #[doc(hidden)]
    pub fn test_lanes_en(&self) -> usize {
        self.lanes_en()
    }

    #[doc(hidden)]
    pub fn test_start_lanes(&mut self) {
        self.start_lanes();
    }

    #[doc(hidden)]
    pub fn test_on_txffe_poll(&mut self, l: usize, data: &[u8]) {
        self.on_txffe_poll(l, data);
    }

    #[doc(hidden)]
    pub fn test_pump_polls(&mut self) {
        self.pump_polls();
    }

    #[doc(hidden)]
    pub fn test_g4_react(&mut self) {
        self.g4_react();
    }

    #[doc(hidden)]
    pub fn test_idle_bytes(&mut self, n: usize) -> Vec<u8> {
        self.idle_bytes(n)
    }

    #[doc(hidden)]
    pub fn test_on_rx23(&mut self, l: usize, it: Rx23) {
        self.on_rx23(l, it);
    }

    #[doc(hidden)]
    pub fn test_enter_cl0_23(&mut self, l: usize) {
        self.enter_cl0_23(l);
    }

    #[doc(hidden)]
    pub fn test_eval4(&mut self) {
        self.eval4();
    }

    #[doc(hidden)]
    pub fn test_sub4_ind(&self) -> u8 {
        self.sub4_ind()
    }

    #[doc(hidden)]
    pub fn test_refill4(&mut self, l: usize) {
        self.refill4(l);
    }

    #[doc(hidden)]
    pub fn test_on_rx4(&mut self, l: usize, it: Rx4) {
        self.on_rx4(l, it);
    }

    #[doc(hidden)]
    pub fn test_refill23(&mut self, l: usize) {
        self.refill23(l);
    }

    #[doc(hidden)]
    pub fn test_handle_block(&mut self, syms: &[(u16, bool)]) {
        self.handle_block(syms);
    }

    #[doc(hidden)]
    pub fn test_set_sub4(&mut self, sub: u8) {
        self.set_sub4(sub);
    }

    #[doc(hidden)]
    pub fn test_step_lane23(&mut self, l: usize, w: Word) -> Word {
        self.step_lane23(l, w)
    }

    #[doc(hidden)]
    pub fn test_g4_lfps_step(&mut self, w: Word) -> Word {
        self.g4_lfps_step(w)
    }

    #[doc(hidden)]
    pub fn test_g4_to_cl0(&mut self, l: usize) {
        self.g4_to_cl0(l);
    }

    #[doc(hidden)]
    pub fn test_step_lane4(&mut self, l: usize, w: Word) -> Word {
        self.step_lane4(l, w)
    }

    #[doc(hidden)]
    pub fn test_eval23(&mut self, l: usize) {
        self.eval23(l);
    }
}
