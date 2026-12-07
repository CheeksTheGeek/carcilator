// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A complete USB Type-C + USB PD port as a *time driven* model: the Type-C state machine (`typec`), the BMC PHY (edge level), the Protocol Layer (MessageID, GoodCRC, retry,
//! collision avoidance), the Policy Engine (Source and Sink contract negotiation, Hard / Soft Reset, DR / PR / VCONN swaps, EPR entry, VDM discovery) and a script of
//! Atomic Message Sequences to start. It is the golden link partner of the Carcilator runs and the generator of the compliant (and, with a [`Fault`], defective) traffic the
//! rule checker is tested with. `eval(t, inputs)` acts on an input change when it sees it and on a timer when `t` reaches its deadline (`wake`).

use crate::bmc::{self, Sop};
use crate::cc::{MS, PinDrive, Ps, RpLevel, Sense, US};
use crate::msg::{self, Hdr, Msg, Pdo, Rdo, ctl, dat, ext};
use crate::typec::{self, In, Port, PortRole, St};
use std::collections::VecDeque;

/// Policy timers (USB PD R3.3 Table 7.10 / 4.x), the windows of the specification; a node picks values inside them from its seed.
pub mod t {
    use crate::cc::{MS, Ps, US};
    pub const T_RECEIVE: (Ps, Ps) = (900 * US, 1100 * US);
    pub const T_RETRY_MAX: Ps = 195 * US;
    pub const T_TRANSMIT_MAX: Ps = 195 * US;
    pub const T_INTER_FRAME_GAP: Ps = 25 * US;
    pub const T_END_DRIVE_MAX: Ps = 23 * US;
    pub const T_HOLD_LOW_MIN: Ps = US;
    pub const N_RETRY: u32 = 2;
    pub const T_FIRST_SOURCE_CAP_MAX: Ps = 250 * MS;
    pub const T_TYPEC_SEND_SOURCE_CAP: (Ps, Ps) = (100 * MS, 200 * MS);
    pub const N_CAPS_COUNT: u32 = 50;
    pub const T_SENDER_RESPONSE: (Ps, Ps) = (27 * MS, 33 * MS);
    pub const T_RECEIVER_RESPONSE_MAX: Ps = 15 * MS;
    pub const T_SRC_TRANSITION: (Ps, Ps) = (25 * MS, 35 * MS);
    pub const T_SRC_TRANS_REQ_MAX: Ps = 325 * MS;
    pub const T_PS_TRANSITION: (Ps, Ps) = (450 * MS, 550 * MS);
    pub const T_SINK_WAIT_CAP: (Ps, Ps) = (310 * MS, 620 * MS);
    pub const T_PS_SOURCE_OFF: (Ps, Ps) = (750 * MS, 920 * MS);
    pub const T_PS_SOURCE_ON: (Ps, Ps) = (390 * MS, 480 * MS);
    pub const T_SRC_TRANS_OFF_MAX: Ps = 690 * MS;
    pub const T_SRC_TRANS_ON_MAX: Ps = 280 * MS;
    pub const T_SWAP_SOURCE_START_MIN: Ps = 20 * MS;
    pub const T_PS_HARD_RESET: (Ps, Ps) = (25 * MS, 35 * MS);
    pub const T_SAFE0V_MAX: Ps = 650 * MS;
    pub const T_SAFE5V_MAX: Ps = 275 * MS;
    pub const T_SRC_RECOVER: (Ps, Ps) = (660 * MS, 1000 * MS);
    pub const T_SRC_TURN_ON_MAX: Ps = 275 * MS;
    pub const T_HARD_RESET_MAX: Ps = 5 * MS;
    pub const T_SINK_TX: (Ps, Ps) = (16 * MS, 20 * MS);
    pub const T_SINK_DELAY_MAX: Ps = 5 * MS;
    pub const T_VCONN_SOURCE_ON_MAX: Ps = 50 * MS;
    pub const T_VCONN_SOURCE_OFF_MAX: Ps = 25 * MS;
    pub const T_VCONN_SOURCE_TIMEOUT: (Ps, Ps) = (100 * MS, 200 * MS);
    pub const T_AMS_REPEAT_MIN: Ps = 100 * MS;
    pub const T_ENTER_EPR: (Ps, Ps) = (450 * MS, 550 * MS);
    pub const T_VDM_SENDER_RESPONSE: (Ps, Ps) = (24 * MS, 30 * MS);
    pub const T_VDM_RECEIVER_RESPONSE_MAX: Ps = 15 * MS;
    pub const T_SOFT_RESET_MAX: Ps = 15 * MS;
    pub const T_CHUNK_RECEIVER_REQUEST_MAX: Ps = 15 * MS;
    pub const T_CHUNK_RECEIVER_RESPONSE_MAX: Ps = 15 * MS;
    pub const T_CHUNK_SENDER_REQUEST: (Ps, Ps) = (24 * MS, 30 * MS);
    pub const T_CHUNK_SENDER_RESPONSE: (Ps, Ps) = (24 * MS, 30 * MS);
    pub const T_DR_SWAP_HARD_RESET_MAX: Ps = 15 * MS;
    pub const T_SEND_SOURCE_CAP_IDLE: (Ps, Ps) = (100 * MS, 5000 * MS);
    pub const T_FRS_TX: (Ps, Ps) = (60 * US, 120 * US);
    pub const T_DATA_RESET: (Ps, Ps) = (200 * MS, 250 * MS);
    pub const T_VDM_BUSY: Ps = 55 * MS;
    pub const T_PPS_REQUEST_NOM: Ps = 9_000 * MS;
    pub const T_PPS_TIMEOUT: (Ps, Ps) = (12_000 * MS, 15_000 * MS);
    pub const T_SINK_EPR_KEEP_ALIVE: Ps = 375 * MS;
    pub const T_SOURCE_EPR_KEEP_ALIVE: Ps = 875 * MS;
    pub const T_DATA_RESET_FAIL_UFP_MIN: Ps = 450 * MS;
    pub const T_FRS_RX_DETECT: Ps = 40 * US;
    pub const T_FRS_RESPONSE: Ps = 50 * MS;
}

/// A fault a node can be told to commit (the negative tests and the fault runs inject these; the rule that must catch it is given with each).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// Every GoodCRC is sent `late` after the message (P-rule tTransmit).
    GoodCrcLate,
    /// GoodCRC carries the wrong MessageID.
    GoodCrcWrongId,
    /// No GoodCRC at all for received messages.
    NoGoodCrc,
    /// MessageID does not increment (the counter sticks).
    IdStuck,
    /// A transmitted message has a flipped CRC bit.
    BadCrc,
    /// The preamble is 62 bits.
    ShortPreamble,
    /// The bit rate drifts by 1 % after the preamble.
    BitRateDrift,
    /// The unit interval is 4 us.
    UiTooLong,
    /// The line is released 40 us after the last bit.
    SlowRelease,
    /// A transmission starts 10 us after the previous frame.
    NoInterFrameGap,
    /// The first Source_Capabilities come 400 ms after vSafe5V.
    LateSourceCap,
    /// The Source_Capabilities message has the first PDO not vSafe5V fixed.
    BadCapsOrder,
    /// The Source answers a Request after 40 ms.
    SlowAccept,
    /// PS_RDY is sent before tSrcTransition.
    EarlyPsRdy,
    /// A message is retried four times instead of two.
    TooManyRetries,
    /// A retry is sent with a new MessageID.
    RetryNewId,
    /// The power role bit of the header is wrong.
    WrongPowerRole,
    /// The data role bit of the header is wrong.
    WrongDataRole,
    /// A Request for an object position that does not exist (sink).
    BadRequestPos,
    /// A Request for more current than the PDO offers (sink).
    OverCurrentRequest,
    /// No Hard Reset after PS_RDY timeout (sink).
    NoHardResetOnTimeout,
    /// The Source does not remove VBUS after a Hard Reset.
    NoVbusOffOnHardReset,
    /// The Source re-applies VBUS too early after a Hard Reset.
    EarlyRecover,
    /// A Soft_Reset with MessageID 1.
    SoftResetId,
    /// A power role swap where the new source applies VBUS before PS_RDY.
    PrSwapEarlyVbus,
    /// The old Source in a power role swap keeps VBUS on at PS_RDY.
    PrSwapKeepVbus,
    /// A VCONN swap where the old VCONN source drops VCONN before the new one is on.
    VconnBreakBeforeMake,
    /// A message chunk with the wrong size.
    ShortChunk,
    /// The chunk request comes after 40 ms.
    SlowChunkRequest,
    /// Sink starts an AMS while Rp is SinkTxNG.
    SinkTxWhileNg,
    /// Source starts an AMS without the SinkTxNG / tSinkTx.
    NoSinkTxNg,
    /// A repeat of the same AMS after a Reject, before tAMSRepeat.
    AmsRepeatEarly,
    /// The responder to Discover Identity answers after 40 ms.
    SlowVdm,
    /// The Discover Identity ACK has too few VDOs.
    ShortIdentity,
    /// Not_Supported is not sent for a reserved message type (silence).
    NoNotSupported,
    /// DR_Swap accepted but the data role is kept.
    DrSwapNoFlip,
    /// The first message after a power role swap reuses the stale MessageID handling (stored ID not reset).
    PrSwapKeepStoredId,
    /// Rp is not restored to SinkTxOK after the AMS.
    NoSinkTxOk,
    /// A duplicate (retry) is processed again.
    DuplicateProcessed,
    /// The EPR Enter Succeeded comes before Enter Acknowledged.
    EprOrder,
    /// SOP' message by a port that is not the VCONN source.
    CableMsgNoVconn,
    /// A BIST Shared Test Mode message (deprecated) is sent.
    BistSharedTest,
    /// A Request with a deprecated, unequal Maximum Operating Current.
    RdoMaxOpCurrent,
    /// The Source_Capabilities offers two PDOs of the same voltage.
    DuplicateVoltagePdo,
    /// The sink Request is sent after tSenderResponse (50 ms).
    SlowRequest,
    /// The Soft_Reset Accept comes with MessageID != 0.
    SoftResetAcceptId,
    /// An unchunked extended message above 26 bytes.
    UnchunkedLong,
    /// The Source does not send PS_RDY after the Accept of a Request (the Sink's PSTransitionTimer expires).
    NoPsRdy,
    /// The first GoodCRC the node receives is ignored (the node retries: the partner sees a duplicate).
    IgnoreFirstGoodCrc,
    /// The old Source of a power role swap never sends its PS_RDY (the Initial Sink's PSSourceOffTimer expires).
    NoPrsPsRdyOld,
    /// The new Source of a power role swap never sends its PS_RDY (the old Source's PSSourceOnTimer expires).
    NoPrsPsRdyNew,
    /// The Initial Sink never sends FR_Swap after it detected the FRS signal.
    NoFrSwap,
    /// The FRS signal lasts 130 us.
    FrsLongSignal,
    /// The DFP never sends Data_Reset_Complete.
    NoDataResetComplete,
    /// The Sink in PPS Mode never repeats its Request (the Source's SourcePPSCommTimer expires).
    NoPpsKeepAlive,
    /// The Sink in EPR Mode never sends EPR_KeepAlive (the Source's SourceEPRKeepAliveTimer expires).
    NoEprKeepAlive,
    /// The Source never sends Source_Capabilities after the first (a retry of the Source_Capabilities after a Hard Reset is not sent either).
    NoSourceCapAfterReset,
    /// While it is not attached the node sends a PD message (MessageID 0, and its two retries) to the partner on the CC pin it senses a termination on; it ignores the answer. A partner
    /// that is not attached must not answer (TC Table 4-18): the node is the stimulus of that check, not a defect of its own.
    PreAttachMsg,
}

/// An Atomic Message Sequence the node starts by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    GetSourceCap,
    GetSinkCap,
    DrSwap,
    PrSwap,
    VconnSwap,
    SoftReset,
    HardReset,
    DiscoverIdentity,
    DiscoverSvids,
    DiscoverModes,
    EnterMode,
    ExitMode,
    /// A new Request for object position `pos` with `ma10` (10 mA units) current.
    Request(u8, u16),
    EnterEpr,
    GetSourceCapExt,
    /// Send a reserved control message type.
    Reserved(u8),
    /// A Get_Source_Cap again, right after a Reject / Wait (AMS repetition).
    GetSourceCapAgain,
    /// BIST carrier mode request (mode 5) to the partner.
    BistCarrier,
    /// A BIST message with this data object.
    BistRaw(u32),
    /// The Initial Source lost its external power: stop sourcing VBUS and signal a Fast Role Swap.
    FastRoleSwap,
    /// Enter Mode of the DisplayPort Alternate Mode (SVID FF01h, object position 1).
    EnterModeDp,
    /// Exit Mode of the DisplayPort Alternate Mode.
    ExitModeDp,
    /// The DisplayPort SVID-specific Status Update command (command 16, SVID FF01h).
    DpStatus,
    /// The UFP's Attention command for its active Alternate Mode.
    Attention,
    /// A Data_Reset message to the partner (USB PD 7.1.2).
    DataReset,
}

#[derive(Clone, Debug)]
pub struct NodeCfg {
    pub tc: typec::Cfg,
    pub src_pdos: Vec<Pdo>,
    pub snk_pdos: Vec<Pdo>,
    /// The highest fixed voltage (mV) the Sink asks for.
    pub snk_max_mv: u32,
    /// The sink's operating current in 10 mA units for the Request.
    pub snk_op_ma10: u16,
    pub rev: u8,
    pub ui: Ps,
    /// Gap between the end of a received frame and our GoodCRC.
    pub good_crc_gap: Ps,
    pub epr: bool,
    pub faults: Vec<Fault>,
    pub seed: u64,
    pub script: Vec<(Ps, Act)>,
    /// The node accepts power role / data role / VCONN swaps.
    pub accept_swaps: bool,
    pub vconn_capable: bool,
    /// The VDM identity (ID Header VDO, Cert Stat VDO, Product VDO) it answers Discover Identity with.
    pub identity: [u32; 3],
    /// Enable PD (a Type-C-only node does not talk).
    pub pd: bool,
    /// The port is ready for a Fast Role Swap as the Initial Sink (it detects the FRS signal and becomes the New Source).
    pub frs: bool,
    /// The port supports Data_Reset (USB PD 6.3.14).
    pub data_reset: bool,
    /// The Sink asks for the PPS APDO of the Source (9 V, 2 A) when there is one.
    pub snk_pps: bool,
    /// The Sink asks for the AVS APDO (SPR AVS 9 V, EPR AVS 20 V) when there is one.
    pub snk_avs: bool,
    /// The first `busy_enter` Enter Mode requests are answered BUSY (PD-ECN Allow BUSY Response to Enter Mode Command).
    pub busy_enter: u32,
}

impl NodeCfg {
    pub fn new(role: PortRole, seed: u64) -> NodeCfg {
        let mut tc = typec::Cfg::new(role);
        tc.timers = typec::Timers::seeded(seed);
        NodeCfg {
            tc,
            src_pdos: vec![Pdo::fixed(5000, 3000), Pdo::fixed(9000, 3000), Pdo::fixed(15000, 3000), Pdo::fixed(20000, 3250)],
            snk_pdos: vec![Pdo::fixed(5000, 900), Pdo::fixed(9000, 2000), Pdo::fixed(20000, 3000)],
            snk_max_mv: 9000,
            snk_op_ma10: 100,
            rev: 2,
            ui: bmc::UI_NOM,
            good_crc_gap: 40 * US,
            epr: false,
            faults: vec![],
            seed,
            script: vec![],
            accept_swaps: true,
            vconn_capable: true,
            identity: [0x6000_0000 | 0x18d1, 0, 0x0001_0000],
            pd: true,
            frs: false,
            data_reset: true,
            snk_pps: false,
            snk_avs: false,
            busy_enter: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum S {
    /// No PD (not attached, or PD off).
    Idle,
    SrcStartup(Ps),
    SrcWaitReq(Ps),
    SrcCapsRetry(Ps),
    SrcTransition(Ps),
    SrcPsRdy(Ps),
    SnkWaitCaps(Ps),
    SnkWaitAccept(Ps),
    SnkWaitPsRdy(Ps),
    Ready,
    /// An AMS we started, waiting for the response until `by`.
    WaitResp(Ams, Ps),
    /// Power role swap: old source waits tSrcTransition, then removes VBUS and sends PS_RDY.
    PrOldSrcOff(Ps),
    PrOldSrcWaitOn(Ps),
    PrNewSrcWaitOff(Ps),
    PrNewSrcSettle(Ps),
    SwapSourceStart(Ps),
    /// Fast Role Swap, Initial Source: the FRS signal is sent, waiting for the FR_Swap message until `by` (tFRSResponse).
    FrsWaitSwap(Ps),
    /// Fast Role Swap, Initial Sink: the FRS signal is detected, FR_Swap is sent at the time.
    FrsInit(Ps),
    /// Fast Role Swap, New Sink: asserts Rd and sends PS_RDY at the time.
    FrsNewSinkPsRdy(Ps),
    /// Data Reset in progress (USB PD 7.1.2).
    DrRun,
    /// VCONN swap: waiting for the PS_RDY of the partner until `by`; `on` = we turn VCONN on first.
    VcWaitPsRdy(Ps),
    VcOn(Ps),
    /// A hard reset in progress: phase and the time the phase ends.
    Hr(Hr, Ps),
    /// Soft reset sent, waiting for Accept.
    SoftWait(Ps),
    /// Waiting for chunks.
    EprWaitSucceeded(Ps),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hr {
    /// Source: wait tPSHardReset, then take VBUS away.
    SrcWait,
    /// Source: VBUS is going / gone: wait tSrcRecover, then restore.
    SrcOff,
    /// Source: restored VBUS, waiting for vSafe5V.
    SrcOn,
    /// Sink: wait for VBUS to go away and come back.
    SnkWait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ams {
    GetSourceCap,
    GetSinkCap,
    DrSwap,
    PrSwap,
    FrSwap,
    DataReset,
    VconnSwap,
    Vdm(u8),
    EnterEpr,
    GetSourceCapExt,
    Other,
}

struct Job {
    msg: Msg,
    earliest: Ps,
    /// First message of an AMS the node starts (needs the collision avoidance rules).
    ams_start: bool,
    /// A retransmission of the message in flight.
    retry: bool,
}

struct Tx {
    edges: Vec<(Ps, bool)>,
    end: Ps,
    release: Ps,
    is_good_crc: bool,
    msg: Option<Msg>,
}

struct Inflight {
    msg: Msg,
    id: u8,
    retries: u32,
    /// The retry is due at.
    timer: Option<Ps>,
}

/// A Data Reset in progress (the process of USB PD 7.1.2, steps 1 .. 5).
#[derive(Clone, Copy, Debug)]
struct Dr {
    /// The last bit of the GoodCRC of the Accept.
    t0: Ps,
    /// This port supplied VCONN when the process began.
    holder_me: bool,
    off_at: Option<Ps>,
    on_done: bool,
    ps_queued: bool,
    /// The GoodCRC of the PS_RDY of the partner (this port is the DFP and not the VCONN source).
    ps_gc: Option<Ps>,
}

#[derive(Clone, Debug, Default)]
pub struct Contract {
    pub pos: u8,
    pub mv: u32,
    pub ma: u32,
    pub apdo: bool,
    /// The contract is on a PPS APDO (PPS Mode: keep alive Requests, USB PD 7.31.16).
    pub pps: bool,
}

/// What the node drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeOut {
    pub drive: [PinDrive; 2],
    /// The voltage the node supplies on VBUS (0: none).
    pub vbus_mv: u32,
    pub vconn: [bool; 2],
}

mod pe;

/// A PD event of the node for logs and tests.
#[derive(Clone, Debug)]
pub struct Ev {
    pub t: Ps,
    pub what: String,
}

pub struct Node {
    pub cfg: NodeCfg,
    pub tc: Port,
    rng: periph::Rng,
    // phy
    rx_edges: Vec<(Ps, bool)>,
    rx_level: bool,
    rx_last: Ps,
    tx: Option<Tx>,
    txq: VecDeque<Job>,
    last_busy: Ps,
    // protocol layer
    txid: [u8; 3],
    rxid: [Option<u8>; 3],
    infl: Option<Inflight>,
    pending_gc: Option<(Ps, u8, Sop)>,
    // policy engine
    s: S,
    t_ready: Option<Ps>,
    script: VecDeque<(Ps, Act)>,
    pub contract: Option<Contract>,
    pub pr_src: bool,
    pub dfp: bool,
    pub vconn_src: bool,
    pub epr_mode: bool,
    caps_count: u32,
    hr_count: u32,
    /// What the node supplies on VBUS (mV).
    pub vbus_out: u32,
    vbus_seen: u32,
    next_wake: Option<Ps>,
    /// The state to enter when the GoodCRC of the message just queued arrives.
    pub log: Vec<Ev>,
    src_caps_rx: Vec<Pdo>,
    req_pos: u8,
    last_reject_at: Option<Ps>,
    last_ams_end: Ps,
    rp_ng_at: Option<Ps>,
    ext_rx: Vec<u8>,
    ext_type: u8,
    ext_size: usize,
    ext_next: u8,
    hr_started: Ps,
    contract_t: Option<Ps>,
    swap_kind: Option<Ams>,
    accept_gc_t: Ps,
    vbus_ready_t: Option<Ps>,
    attached_at: Option<Ps>,
    partner_rev: u8,
    pub hr_sent: Option<Ps>,
    chunk_tx: Vec<Msg>,
    chunk_hdr: Hdr,
    last_rp_sense: Option<RpLevel>,
    contract_pending: Option<Contract>,
    vbus_pinned: bool,
    tc_vbus: bool,
    pending_epr_caps: bool,
    soft_reset_pending: bool,
    partner_epr: bool,
    pending_pdo: Option<Pdo>,
    hr_pending_tx: bool,
    saw_low: bool,
    hr_low_at: Option<Ps>,
    bist_carrier_at: Option<Ps>,
    bist_td: bool,
    ignored_gc: bool,
    lo_since: Option<Ps>,
    frs_hit: bool,
    pub frs_signal_at: Option<Ps>,
    dr: Option<Dr>,
    pub dr_done: u32,
    /// The end of the last frame on the link (either direction): the keep alive timers count from it.
    last_traffic: Ps,
    apdo_req: Option<(u8, Pdo, bool)>,
    /// The Alternate Modes entered (SVID, object position).
    pub alt_active: Vec<(u16, u8)>,
    alt_svids: Vec<u16>,
    alt_busy_left: u32,
    alt_busy_init: bool,
    alt_retry: Option<(Ps, u16, u8)>,
    pub alt_busy_seen: u32,
    /// `PreAttachMsg`: the transmissions sent so far, and the CC pin of the one in flight.
    pre_sent: u32,
    tx_pin: Option<usize>,
}

fn pos_of(sop: Sop) -> usize {
    match sop {
        Sop::Sop => 0,
        Sop::SopP => 1,
        _ => 2,
    }
}

impl Node {
    pub fn new(cfg: NodeCfg) -> Node {
        let tc = Port::new(cfg.tc, 0);
        let rng = periph::Rng::new(cfg.seed ^ 0x9e37_79b9);
        let script = cfg.script.iter().cloned().collect();
        Node {
            tc,
            rng,
            rx_edges: vec![],
            rx_level: false,
            rx_last: 0,
            tx: None,
            txq: VecDeque::new(),
            last_busy: 0,
            txid: [0; 3],
            rxid: [None; 3],
            infl: None,
            pending_gc: None,
            s: S::Idle,
            t_ready: None,
            script,
            contract: None,
            pr_src: false,
            dfp: false,
            vconn_src: false,
            epr_mode: false,
            caps_count: 0,
            hr_count: 0,
            vbus_out: 0,
            vbus_seen: 0,
            next_wake: None,
            log: vec![],
            src_caps_rx: vec![],
            req_pos: 0,
            last_reject_at: None,
            last_ams_end: 0,
            rp_ng_at: None,
            ext_rx: vec![],
            ext_type: 0,
            ext_size: 0,
            ext_next: 0,
            hr_started: 0,
            contract_t: None,
            swap_kind: None,
            accept_gc_t: 0,
            vbus_ready_t: None,
            attached_at: None,
            partner_rev: 2,
            hr_sent: None,
            chunk_tx: vec![],
            chunk_hdr: Hdr::default(),
            last_rp_sense: None,
            contract_pending: None,
            vbus_pinned: false,
            tc_vbus: false,
            pending_epr_caps: false,
            soft_reset_pending: false,
            partner_epr: false,
            pending_pdo: None,
            hr_pending_tx: false,
            saw_low: false,
            hr_low_at: None,
            bist_carrier_at: None,
            bist_td: false,
            ignored_gc: false,
            lo_since: None,
            frs_hit: false,
            frs_signal_at: None,
            dr: None,
            dr_done: 0,
            last_traffic: 0,
            apdo_req: None,
            alt_active: vec![],
            alt_svids: vec![],
            alt_busy_left: 0,
            alt_busy_init: false,
            alt_retry: None,
            alt_busy_seen: 0,
            pre_sent: 0,
            tx_pin: None,
            cfg,
        }
    }

    pub fn has(&self, f: Fault) -> bool {
        self.cfg.faults.contains(&f)
    }

    fn pick(&mut self, w: (Ps, Ps)) -> Ps {
        w.0 + self.rng.next_u64() % (w.1 - w.0 + 1)
    }

    fn note(&mut self, t: Ps, s: impl Into<String>) {
        self.log.push(Ev { t, what: s.into() });
    }

    fn arm(&mut self, at: Ps) {
        if at == Ps::MAX {
            return;
        }
        self.next_wake = Some(self.next_wake.map_or(at, |n| n.min(at)));
    }

    pub fn wake(&self) -> Option<Ps> {
        [self.next_wake, self.tc.wake()].into_iter().flatten().min()
    }

    pub fn state_name(&self) -> String {
        format!("{:?}", self.s)
    }

    pub fn ready(&self) -> bool {
        self.s == S::Ready
    }

    fn attached(&self) -> bool {
        matches!(self.tc.st, St::AttachedSrc | St::AttachedSnk)
    }

    fn orient(&self) -> usize {
        self.tc.orient.unwrap_or(0)
    }

    fn hdr(&self, mtype: u8, sop: Sop) -> Hdr {
        let mut h = Hdr { mtype, rev: self.cfg.rev, ..Default::default() };
        if sop == Sop::Sop {
            h.b8 = self.pr_src ^ self.has(Fault::WrongPowerRole);
            h.drole = self.dfp ^ self.has(Fault::WrongDataRole);
        } else {
            h.b8 = false;
        }
        h
    }

    // ---- sending ---------------------------------------------------------------------------------------------------------------

    fn queue(&mut self, t: Ps, sop: Sop, m: Msg, ams_start: bool, delay: Ps) {
        let mut m = m;
        m.sop = sop;
        if self.bist_td && sop != Sop::HardReset {
            // BIST Test Data Mode: no message but GoodCRC until Hard Reset
            return;
        }
        self.txq.push_back(Job { msg: m, earliest: t + delay, ams_start, retry: false });
    }

    fn ctl(&mut self, t: Ps, mtype: u8, ams_start: bool) {
        let h = self.hdr(mtype, Sop::Sop);
        self.queue(t, Sop::Sop, Msg::control(Sop::Sop, h), ams_start, 0);
    }

    fn data(&mut self, t: Ps, mtype: u8, objs: Vec<u32>, ams_start: bool) {
        let h = self.hdr(mtype, Sop::Sop);
        self.queue(t, Sop::Sop, Msg::data(Sop::Sop, h, objs), ams_start, 0);
    }

    fn ext_msg(&mut self, t: Ps, mtype: u8, bytes: Vec<u8>) {
        let h = self.hdr(mtype, Sop::Sop);
        if self.has(Fault::UnchunkedLong) {
            let eh = msg::ExtHdr { chunked: false, chunk_no: 0, req_chunk: false, data_size: bytes.len() as u16 };
            self.queue(t, Sop::Sop, Msg::extended(Sop::Sop, h, eh, bytes), false, 0);
            return;
        }
        let mut cs = msg::chunks(Sop::Sop, h, &bytes);
        let first = cs.remove(0);
        self.chunk_tx = cs;
        self.chunk_hdr = h;
        self.queue(t, Sop::Sop, first, false, 0);
    }

    fn start_tx(&mut self, t: Ps, job: Job) {
        let mut msg = job.msg.clone();
        let pos = pos_of(msg.sop);
        let is_gc = msg.hdr.is_control() && msg.hdr.mtype == ctl::GOOD_CRC;
        let is_reset = msg.sop.is_reset();
        let id = if is_gc || is_reset || job.retry {
            msg.hdr.id
        } else {
            let id = self.txid[pos];
            msg.hdr.id = id;
            id
        };
        let mut payload = if is_reset { vec![] } else { msg.payload() };
        let mut data = bmc::bits(msg.sop, &payload);
        if self.has(Fault::ShortPreamble) && !is_gc {
            data.drain(..2);
        }
        if self.has(Fault::BadCrc) && !is_gc && !msg.hdr.is_control() {
            let n = data.len();
            data[n - 12] = !data[n - 12];
        }
        let mut ui = self.cfg.ui;
        if self.has(Fault::UiTooLong) && !is_gc {
            ui = 4 * US;
        }
        let (mut edges, end) = bmc::edges(&data, t, ui);
        if self.has(Fault::BitRateDrift) && !is_gc {
            // after the preamble every cell is 1 % longer
            let pre_end = t + 64 * ui;
            for e in edges.iter_mut() {
                if e.0 >= pre_end {
                    e.0 += (e.0 - pre_end) / 100;
                }
            }
        }
        let end = edges.last().map_or(end, |_| end.max(edges.last().unwrap().0 + ui / 2));
        let hold = if self.has(Fault::SlowRelease) { 40 * US } else { 5 * US };
        let release = end + hold;
        payload.clear();
        self.note(t, format!("tx {:?} type {} id {} ndo {}", msg.sop, msg.hdr.mtype, msg.hdr.id, msg.hdr.ndo));
        if !is_gc && !is_reset && self.infl.is_none() {
            self.infl = Some(Inflight { msg: msg.clone(), id, retries: 0, timer: None });
        }
        self.tx = Some(Tx { edges, end, release, is_good_crc: is_gc, msg: Some(msg) });
    }

    // ---- the eval -----------------------------------------------------------------------------------------------------------------

    pub fn eval(&mut self, t: Ps, sense: &[Sense; 2], vbus_mv: u32) -> NodeOut {
        self.next_wake = None;
        self.vbus_seen = vbus_mv;
        let prev_st = self.tc.st;
        let tco = self.tc.eval(t, &In { sense: *sense, vbus_mv });
        self.tc_vbus = tco.vbus;
        if tco.st != prev_st {
            self.on_typec(t, prev_st, tco.st);
        }
        self.last_rp_sense = match sense[self.orient()].snk {
            crate::cc::Snk::Rp(l) => Some(l),
            _ => None,
        };
        self.frs_detect(t, sense);
        self.phy_rx(t, sense);
        self.phy_tx_progress(t);
        self.pl_timers(t);
        self.pe_timers(t);
        self.pre_attach_msg(t, sense);
        self.start_pending(t);
        let drive = self.drive(t, &tco);
        // the supply
        let vconn = tco.vconn;
        NodeOut { drive, vbus_mv: self.vbus_out, vconn }
    }

    fn drive(&mut self, t: Ps, tco: &typec::Out) -> [PinDrive; 2] {
        let mut d = [PinDrive::of(tco.term[0]), PinDrive::of(tco.term[1])];
        let o = self.tx_pin.unwrap_or_else(|| self.orient());
        if let Some(tx) = &self.tx {
            // the strong driver: from the first edge until the release
            let lvl = tx.edges.iter().rev().find(|e| e.0 <= t).map(|e| e.1);
            if t >= tx.edges[0].0 && t < tx.release {
                d[o].oe = true;
                d[o].tx = lvl.unwrap_or(false);
            }
            self.arm_edges(t);
        }
        d
    }

    fn arm_edges(&mut self, t: Ps) {
        if let Some(tx) = &self.tx {
            let nxt = tx.edges.iter().map(|e| e.0).find(|&e| e > t);
            let at = nxt.unwrap_or(tx.release);
            let at = if t < tx.release { at.min(tx.release) } else { at };
            self.arm(at);
        }
    }

    /// `PreAttachMsg`: from 30 ms on, while the node is not attached, a Get_Sink_Cap (a Source) or Get_Source_Cap (a Sink) with MessageID 0 and the same message again 1.5 ms and 3 ms
    /// later (the retries of a sender that gets no GoodCRC), on the pin where the partner's termination is sensed.
    fn pre_attach_msg(&mut self, t: Ps, sense: &[Sense; 2]) {
        if !self.has(Fault::PreAttachMsg) || self.pre_sent >= 3 || self.attached() || self.tx.is_some() {
            return;
        }
        let at = 30 * MS + u64::from(self.pre_sent) * 1500 * US;
        if t < at {
            self.arm(at);
            return;
        }
        let Some(p) = (0..2).find(|&p| sense[p].src == crate::cc::Src::Rd || matches!(sense[p].snk, crate::cc::Snk::Rp(_))) else {
            self.arm(t + MS);
            return;
        };
        let mtype = if sense[p].src == crate::cc::Src::Rd { ctl::GET_SINK_CAP } else { ctl::GET_SOURCE_CAP };
        let mut h = Hdr { mtype, rev: self.cfg.rev, ..Default::default() };
        h.b8 = sense[p].src == crate::cc::Src::Rd;
        h.drole = h.b8;
        self.tx_pin = Some(p);
        self.pre_sent += 1;
        self.start_tx(t, Job { msg: Msg::control(Sop::Sop, h), earliest: t, ams_start: false, retry: true });
        self.infl = None;
    }

    fn on_typec(&mut self, t: Ps, from: St, to: St) {
        match to {
            St::AttachedSrc | St::AttachedSnk if !matches!(from, St::AttachedSrc | St::AttachedSnk) => {
                self.attached_at = Some(t);
                self.dr = None;
                self.frs_hit = false;
                self.lo_since = None;
                self.reset_link();
                self.pr_src = to == St::AttachedSrc;
                self.dfp = to == St::AttachedSrc;
                self.vconn_src = to == St::AttachedSrc && self.cfg.tc.vconn;
                self.vbus_pinned = false;
                self.contract = None;
                self.epr_mode = false;
                self.caps_count = 0;
                self.hr_count = 0;
                self.script = self.cfg.script.iter().cloned().collect();
                self.t_ready = None;
                self.note(t, format!("attached as {:?}", to));
                if to == St::AttachedSnk {
                    self.vbus_out = 0;
                    self.s = if self.cfg.pd { S::SnkWaitCaps(t + self.pick(t::T_SINK_WAIT_CAP)) } else { S::Idle };
                } else {
                    self.s = S::Idle;
                    self.vbus_out = 0;
                    self.vbus_ready_t = None;
                }
            }
            _ if matches!(from, St::AttachedSrc | St::AttachedSnk) && !matches!(to, St::AttachedSrc | St::AttachedSnk) => {
                self.note(t, format!("detached ({:?})", to));
                self.dr = None;
                self.s = S::Idle;
                self.txq.clear();
                self.infl = None;
                self.tx = None;
                self.vbus_out = 0;
                self.contract = None;
                self.vbus_ready_t = None;
                self.tc.hold = false;
                self.tc.rp_off = false;
                self.tc.vbus_ovr = None;
                self.tc.vconn_ovr = None;
            }
            _ => {}
        }
    }

    fn reset_link(&mut self) {
        self.txid = [0; 3];
        self.rxid = [None; 3];
        self.infl = None;
        self.pending_gc = None;
        self.txq.clear();
        self.chunk_tx.clear();
        self.ext_rx.clear();
    }

    // ---- PHY receive -------------------------------------------------------------------------------------------------------------------

    fn phy_rx(&mut self, t: Ps, sense: &[Sense; 2]) {
        if !self.attached() {
            self.rx_edges.clear();
            return;
        }
        let o = self.orient();
        let lvl = sense[o].line.bit();
        let own_tx = self.tx.as_ref().is_some_and(|x| t >= x.edges[0].0 && t < x.release);
        if own_tx {
            self.rx_edges.clear();
            self.rx_level = lvl;
            self.rx_last = t;
            self.last_busy = t;
            return;
        }
        if lvl != self.rx_level {
            self.rx_level = lvl;
            self.rx_edges.push((t, lvl));
            self.rx_last = t;
            self.last_busy = t;
        }
        // end of a reception: no edge for 20 us
        if !self.rx_edges.is_empty() {
            let end = self.rx_last + 20 * US;
            if t >= end {
                let edges = std::mem::take(&mut self.rx_edges);
                self.on_frame(t, edges);
            } else {
                self.arm(end);
            }
        }
    }

    fn on_frame(&mut self, t: Ps, edges: Vec<(Ps, bool)>) {
        let mut rx = bmc::decode(&edges, edges.last().unwrap().0 + bmc::UI_NOM);
        if !rx.ok() && edges.len() > 1 && !edges.last().unwrap().1 {
            // the line falls to its idle level when the transmitter lets go of it after a final high level: that is the release, not a cell
            let n = edges.len() - 1;
            let r2 = bmc::decode(&edges[..n], edges[n].0);
            if r2.ok() {
                rx = r2;
            }
        }
        if !rx.ok() {
            self.note(t, format!("rx garbled {:?}", rx.defects));
            return;
        }
        let sop = rx.sop.unwrap();
        let t_end = rx.end;
        if sop == Sop::HardReset {
            self.note(t, "rx hard reset");
            self.start_hard_reset(t, t_end, false);
            return;
        }
        if sop == Sop::CableReset {
            return;
        }
        let Some(m) = Msg::parse(sop, &rx.payload) else { return };
        self.on_msg_frame(t, t_end, m);
    }

    // ---- PHY transmit --------------------------------------------------------------------------------------------------------------------

    fn phy_tx_progress(&mut self, t: Ps) {
        if let Some(tx) = &self.tx {
            if t >= tx.release {
                let tx = self.tx.take().unwrap();
                self.tx_pin = None;
                self.last_busy = tx.release.max(tx.end);
                self.tx_done(t, tx);
            } else {
                self.arm_edges(t);
            }
        }
    }

    fn tx_done(&mut self, t: Ps, tx: Tx) {
        if tx.is_good_crc {
            return;
        }
        if tx.msg.as_ref().is_some_and(|m| m.sop == Sop::HardReset) {
            self.hr_sent = Some(tx.end);
            self.start_hard_reset(t, tx.end, true);
            return;
        }
        if tx.msg.is_none() {
            return;
        }
        let tr = self.pick(t::T_RECEIVE);
        if let Some(inf) = &mut self.infl {
            inf.timer = Some(tx.end + tr);
        }
        let Some(m) = tx.msg else { return };
        if m.hdr.mtype == ctl::SOFT_RESET && m.hdr.is_control() {
            // a Soft_Reset restarts the counters on transmission
        }
        let _ = t;
    }

    fn bus_idle(&self, t: Ps, gap: Ps) -> bool {
        self.tx.is_none() && self.rx_edges.is_empty() && t >= self.last_busy + gap
    }

    fn start_pending(&mut self, t: Ps) {
        if self.tx.is_some() || !self.attached() {
            return;
        }
        // GoodCRC first
        if let Some((at, id, sop)) = self.pending_gc {
            if t >= at && self.bus_idle(t, 0) {
                self.pending_gc = None;
                let mut h = Hdr { mtype: ctl::GOOD_CRC, rev: self.cfg.rev, ..Default::default() };
                h.id = id;
                if sop == Sop::Sop {
                    h.b8 = self.pr_src;
                    h.drole = self.dfp;
                }
                let m = Msg::control(sop, h);
                self.start_tx(t, Job { msg: m, earliest: t, ams_start: false, retry: false });
                return;
            } else if t < at {
                self.arm(at);
                return;
            } else {
                self.arm(t + US);
                return;
            }
        }
        let Some(front) = self.txq.front() else { return };
        if t < front.earliest {
            let at = front.earliest;
            self.arm(at);
            return;
        }
        // one message at a time: a message waits for the GoodCRC of the previous one
        if self.infl.is_some() && !front.retry && front.msg.sop != Sop::HardReset {
            return;
        }
        let ams = front.ams_start && front.msg.sop != Sop::HardReset;
        let gap = if self.has(Fault::NoInterFrameGap) { 10 * US } else { t::T_INTER_FRAME_GAP + 5 * US };
        if !self.bus_idle(t, gap) {
            let at = (self.last_busy + gap).max(t + US);
            self.arm(at);
            return;
        }
        // collision avoidance
        if ams && self.cfg.rev >= 2 && self.partner_rev >= 2 && self.contract.is_some() {
            if self.pr_src {
                if !self.has(Fault::NoSinkTxNg) {
                    if self.tc.rp() != RpLevel::A15 {
                        self.tc.set_rp(RpLevel::A15);
                        let w = self.pick(t::T_SINK_TX);
                        // the Rp change reaches the pin at the next evaluation: count tSinkTx from there
                        self.rp_ng_at = Some(t + US + w);
                        self.arm(t + US);
                    }
                    if let Some(at) = self.rp_ng_at {
                        if t < at {
                            self.arm(at);
                            return;
                        }
                    }
                }
            } else {
                let sens = self.last_rp_sense;
                if sens != Some(RpLevel::A30) && !self.has(Fault::SinkTxWhileNg) {
                    self.arm(t + MS);
                    return;
                }
            }
        }
        let job = self.txq.pop_front().unwrap();
        self.start_tx(t, job);
    }
}
