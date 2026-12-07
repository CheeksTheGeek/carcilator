// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UCIe Physical Layer rule checker: it watches the pins both modules drive (every tick, four-state) and the LTSM state of each module (the monitor output of the module, as in
//! the usb4 `t0d` taps), decodes the sideband packets and the mainband framing, and reports violations of `rules.rs`. It does not know the modules: the lane mapping (reversal,
//! repair, degrade) is learned from the Per Lane ID patterns and from the repair / degrade messages themselves. Every numeric limit goes through `mutation::lim`.
//! Per tick the sideband is decoded before the state of the module is looked at, so a packet that ends in the tick of a state change is seen first.

use crate::d2d::{self, FLIT, Hdr};
use crate::flit256::{self, Class};
use crate::mgchk::{Finding, MgPath};
use crate::mpg::{self, Mpm};
use crate::fmt2::{self, Ev2, F2_FLIT, PdsBody, Stream2Rx};
use crate::lane::{self, LaneMap, Lfsr};
use crate::msg::{self, Msg};
use crate::mutation::{limu, off};
use crate::phy::state_final;
use crate::rlt;
use crate::pins::{Dir, Geometry, Level, Lv, SB_UI_TICKS, TICK_PS};
use crate::regs::{self, RegFile};
use crate::sbrepair;
use crate::rules::Rule;
use crate::sb::{self, PATTERN};
use crate::seq_table::*;
use periph::rules::Violation;

type V = Violation<Rule>;

pub fn state_name(s: u8) -> &'static str {
    match s {
        S_RESET => "RESET",
        S_SBINIT => "SBINIT",
        S_MBINIT_PARAM => "MBINIT.PARAM",
        S_MBINIT_CAL => "MBINIT.CAL",
        S_MBINIT_REPAIRCLK => "MBINIT.REPAIRCLK",
        S_MBINIT_REPAIRVAL => "MBINIT.REPAIRVAL",
        S_MBINIT_REVERSALMB => "MBINIT.REVERSALMB",
        S_MBINIT_REPAIRMB => "MBINIT.REPAIRMB",
        S_MBTRAIN_VALVREF => "MBTRAIN.VALVREF",
        S_MBTRAIN_DATAVREF => "MBTRAIN.DATAVREF",
        S_MBTRAIN_SPEEDIDLE => "MBTRAIN.SPEEDIDLE",
        S_MBTRAIN_TXSELFCAL => "MBTRAIN.TXSELFCAL",
        S_MBTRAIN_RXCLKCAL => "MBTRAIN.RXCLKCAL",
        S_MBTRAIN_VALTRAINCENTER => "MBTRAIN.VALTRAINCENTER",
        S_MBTRAIN_VALTRAINVREF => "MBTRAIN.VALTRAINVREF",
        S_MBTRAIN_DATATRAINCENTER1 => "MBTRAIN.DATATRAINCENTER1",
        S_MBTRAIN_DATATRAINVREF => "MBTRAIN.DATATRAINVREF",
        S_MBTRAIN_RXDESKEW => "MBTRAIN.RXDESKEW",
        S_MBTRAIN_DATATRAINCENTER2 => "MBTRAIN.DATATRAINCENTER2",
        S_MBTRAIN_LINKSPEED => "MBTRAIN.LINKSPEED",
        S_MBTRAIN_REPAIR => "MBTRAIN.REPAIR",
        S_LINKINIT => "LINKINIT",
        S_ACTIVE => "ACTIVE",
        S_PHYRETRAIN => "PHYRETRAIN",
        S_TRAINERROR => "TRAINERROR",
        S_L1 => "L1",
        S_L2 => "L2",
        _ => "?",
    }
}

/// The arcs of the LTSM (Figures 4-33, 4-34, 4-41).
pub fn arc_ok(a: u8, b: u8) -> bool {
    if b == S_TRAINERROR {
        return a != S_RESET;
    }
    matches!(
        (a, b),
        (S_RESET, S_SBINIT)
            | (S_SBINIT, S_MBINIT_PARAM)
            | (S_MBINIT_PARAM, S_MBINIT_CAL)
            | (S_MBINIT_CAL, S_MBINIT_REPAIRCLK)
            | (S_MBINIT_REPAIRCLK, S_MBINIT_REPAIRVAL)
            | (S_MBINIT_REPAIRVAL, S_MBINIT_REVERSALMB)
            | (S_MBINIT_REVERSALMB, S_MBINIT_REPAIRMB)
            | (S_MBINIT_REPAIRMB, S_MBTRAIN_VALVREF)
            | (S_MBTRAIN_VALVREF, S_MBTRAIN_DATAVREF)
            | (S_MBTRAIN_DATAVREF, S_MBTRAIN_SPEEDIDLE)
            | (S_MBTRAIN_SPEEDIDLE, S_MBTRAIN_TXSELFCAL)
            | (S_MBTRAIN_TXSELFCAL, S_MBTRAIN_RXCLKCAL)
            | (S_MBTRAIN_RXCLKCAL, S_MBTRAIN_VALTRAINCENTER)
            | (S_MBTRAIN_VALTRAINCENTER, S_MBTRAIN_VALTRAINVREF)
            | (S_MBTRAIN_VALTRAINVREF, S_MBTRAIN_DATATRAINCENTER1)
            | (S_MBTRAIN_DATATRAINCENTER1, S_MBTRAIN_DATATRAINVREF)
            | (S_MBTRAIN_DATATRAINVREF, S_MBTRAIN_RXDESKEW)
            | (S_MBTRAIN_RXDESKEW, S_MBTRAIN_DATATRAINCENTER1)
            | (S_MBTRAIN_RXDESKEW, S_MBTRAIN_DATATRAINCENTER2)
            | (S_MBTRAIN_DATATRAINCENTER2, S_MBTRAIN_LINKSPEED)
            | (S_MBTRAIN_LINKSPEED, S_LINKINIT)
            | (S_MBTRAIN_LINKSPEED, S_MBTRAIN_REPAIR)
            | (S_MBTRAIN_LINKSPEED, S_MBTRAIN_SPEEDIDLE)
            | (S_MBTRAIN_LINKSPEED, S_PHYRETRAIN)
            | (S_MBTRAIN_REPAIR, S_MBTRAIN_TXSELFCAL)
            | (S_LINKINIT, S_ACTIVE)
            | (S_ACTIVE, S_PHYRETRAIN)
            | (S_ACTIVE, S_L1)
            | (S_ACTIVE, S_L2)
            | (S_PHYRETRAIN, S_MBTRAIN_TXSELFCAL)
            | (S_PHYRETRAIN, S_MBTRAIN_SPEEDIDLE)
            | (S_PHYRETRAIN, S_MBTRAIN_REPAIR)
            | (S_L1, S_MBTRAIN_SPEEDIDLE)
            | (S_L2, S_RESET)
            | (S_TRAINERROR, S_RESET)
    )
}

/// The mainband Transmitter has to be tri-stated in these states (4.5.3).
fn tri_state(s: u8) -> bool {
    matches!(s, S_RESET | S_SBINIT | S_MBINIT_PARAM | S_MBINIT_CAL | S_TRAINERROR | S_L1 | S_L2)
}

#[derive(Clone, Debug)]
struct Outst {
    m: &'static Msg,
    t: u64,
}

/// The Per Lane ID windows and the LFSR windows of one transmitter.
#[derive(Clone, Debug, Default)]
struct Win {
    on: bool,
    uis: u32,
    cur: Vec<u16>,
    first: Vec<Option<u16>>,
    zlane: Vec<bool>,
    bad_iter: bool,
}

/// Management Port Gateway timing of the sideband path (UC-MG5 .. MG7), per module: the tick of its Capabilities message and of its Init Done, of its last message, and the tick at which
/// the module's own gateway went down (Heartbeat or 'Init Done' timeout, or a control parity error received) with the cause (true: 'Init Done' timeout).
#[derive(Clone, Copy, Debug, Default)]
struct MgTime {
    cap_t: Option<u64>,
    idone_t: Option<u64>,
    last_tx: Option<u64>,
    down: Option<(u64, bool)>,
    hb_flag: bool,
}

/// Ticks after the tick a gateway went down in which a message it handed to the sideband transmitter earlier may still appear (defined here: two serial words with their gaps).
const MG_FLIGHT_TICKS: u64 = 3000;

/// What the checker keeps per module (per transmit direction).
struct Side {
    // sideband framing
    ck_prev: bool,
    last_rise: Option<u64>,
    bits: u32,
    word: u64,
    low_run: u64,
    hdr: Option<(u64, u64)>,
    pat_start: Option<u64>,
    pat_last: u64,
    pat_prev_start: Option<u64>,
    // LTSM
    st: u8,
    st_t0: u64,
    out: Vec<Outst>,
    sent_final: bool,
    got_final: bool,
    exit_hs: bool,
    te_req_t: Option<u64>,
    /// Tick of the write of 1 to Force Link Reset that the module has not yet answered with TRAINERROR (UC-CP6).
    flr_t: Option<u64>,
    /// Tick of a sideband packet with a wrong parity that this module received and has not yet answered with TRAINERROR (UC-SB16).
    uie_t: Option<u64>,
    /// Runtime Link Testing (3.9): the strap of the Error and Link Testing Control register, this module's {ParityFeature.Req} that has no response yet, the Link
    /// negotiated for its transmit direction (Ack seen) for the next Active period, the model of its transmitter in this one, the declared injection of one bad parity byte, and
    /// what its receiver has to show in the registers (the Parity Log, Correctable Error Status bit 4, bit 9 of the Control register).
    rlt_ctl: Option<u32>,
    pf_req: bool,
    pf_ok: bool,
    rlt_tx: Option<rlt::Tx>,
    rlt_decl: bool,
    rlt_late: bool,
    rlt_log: u64,
    rlt_log_pending: u64,
    rlt_ce: bool,
    rlt_nak: bool,
    /// Bits a host wrote 1 to (write-1-to-clear) in the Correctable Error Status (0x1c): a hardware-driven bit that then reads 1 although the model expects 0 is the write's doing (UC-RG3).
    w1_ce: u32,
    /// Same for the Error and Link Testing Control (0x30, Nak bit 9).
    w1_ctl: u32,
    /// Tick at which this module's Adapter must have taken the Link to TRAINERROR: a flit CRC error without Retry (UC-AD18, declared by `declare_flit_error`) or a parameter exchange
    /// without a common format (UC-AD19).
    crc_uie_t: Option<u64>,
    /// The next flit of this module with a wrong CRC is a declared line error (the transmitter is not at fault, `declare_flit_error_at_tx`).
    line_flit: bool,
    nf_t: Option<u64>,
    /// Tick at which the Adapter has to answer a line error: the two CRC / format deadlines are judged in `tick`.
    /// LinkReset / Disabled (UC-LD1, UC-LD2): the state (RDI encoding) of the Adapter LSM handshake that is through, this module's {LinkMgmt.RDI.Rsp.*} sent / received, and the tick
    /// at which the RDI handshake was complete.
    ld_adapter: Option<u8>,
    /// The Adapter LSM PM handshake that is through ({LinkMgmt.Adapter0.Rsp.L1 / L2} seen), RDI encoding (UC-PM6).
    pm_adapter: Option<u8>,
    /// The UCIe Link Control register of this module as the harness wrote it before the Link trained (UC-RG6).
    lc: Option<u32>,
    /// The Link went up (RDI Active) since the last RESET: a TRAINERROR then is a LinkError of the RDI that sets Internal Error (UC-RG5).
    rdi_up: bool,
    /// Runtime Recalibration (UC-RC1, UC-RC2): the Track pattern of this module runs (init resp sent), the tick of the last change, the done req of the partner that ends it, iterations served.
    rc: bool,
    rc_t: u64,
    rc_stop: Option<u64>,
    rc_served: u32,
    /// Advanced Package clock / track / Valid repair flow of this module as the Transmitter of the rounds (UC-CR1 .. UC-CR7).
    ck: crate::ckchk::CkTrack,
    ld_rsp_sent: bool,
    ld_rsp_got: bool,
    ld_down_t: Option<u64>,
    /// The retrain encoding of the {PHYRETRAIN.retrain start req} this module sent in the current PHYRETRAIN visit.
    rt_req: Option<u8>,
    /// Sideband Feature Extensions: SFES / MTP bits of the requests this module sent, and whether its transmit direction negotiated Management Port Messages.
    sfes_req: bool,
    sfes_resp: bool,
    mtp_req: bool,
    sb_tx_ok: bool,
    te_hs: bool,
    req_rate: u8,
    req_cont: bool,
    resp_rate: Option<(u8, bool)>,
    rate: u8,
    // mainband
    ckp_prev: Level,
    last_edge: u64,
    gated: bool,
    diff_low_run: u64,
    frame: Option<u32>,
    edges_after_frame: u32,
    seen_frame: bool,
    first_frame_t: Option<u64>,
    park: Option<bool>,
    data_prev: Lv,
    clk_edges: u32,
    clk_bursts: u32,
    val_frames: u32,
    // windows
    id: Win,
    lf: Win,
    lfsr: Vec<Lfsr>,
    lfsr_armed_id: bool,
    lfsr_armed_lf: bool,
    orient: Option<bool>,
    map_logical: Vec<Option<usize>>,
    /// Physical lanes of a Standard Package Transmitter that took a width degrade and must stay tri-stated (UC-LN3), set at the start of each LFSR window.
    tri_exp: Vec<bool>,
    bad: Vec<usize>,
    /// Receiver lanes (bit q) that failed in the last Per Lane ID test of this module as the Transmitter of MBINIT.REPAIRMB (from the partner's results response; UC-LN5).
    res_fail: Option<u64>,
    /// Per Lane ID windows this module completed in MBINIT.REPAIRMB, and the count when its {Apply repair req} went out (UC-LN6).
    rmb_ids: u32,
    rmb_apply: Option<u32>,
    /// Advanced Package sideband repair (4.5.3.2): the Result[3:0] this module sent in {SBINIT Out of Reset}, the pair (data redundant, clock redundant) it drives its words on once
    /// both Out of Reset messages are through (step 8), and which of UC-SR1 / UC-SR3 were reported for this die in this training (once each).
    oor_res: Option<u8>,
    sb_pair: Option<(bool, bool)>,
    sb_pend: Option<((bool, bool), u64)>,
    sb_rep: u8,
    code: u8,
    id_done_in_state: bool,
    regs: Vec<(u8, u8, u64, u32, u32, u8)>,
    /// The register file of this module as the sideband writes of the partner shape it (UC-RG1 .. RG4).
    shadow: RegFile,
    abandoned: Vec<(&'static str, u64)>,
    prev_st: u8,
    last_resp: u64,
    // flits of ACTIVE
    act_lfsr: Vec<Lfsr>,
    act_byte: Vec<u8>,
    chunks: Vec<u8>,
    last_new: u8,
    acked: u8,
    replay_next: Option<u8>,
    nak_wait: Option<(u8, u32)>,
    /// A replay was running when the Nak was sent: the next number of that replay, which the transmitter keeps sending until the Nak reaches it (error during a replay).
    nak_inflight: Option<u8>,
    /// Format 2 deframer, Format 1 word reassembly.
    r2: Stream2Rx,
    raw_buf: Vec<u8>,
    raw_n: u64,
    /// PM: the PM request of this module not yet answered (kind, tick), the PM response it sent / received, the tick of the last PMNAK it received.
    pm_req: Option<(u8, u64)>,
    pm_rsp_sent: bool,
    pm_rsp_rx: bool,
    pmnak_rx: Option<u64>,
    adv: Option<u64>,
    fin: Option<u64>,
    /// Sequence Number Handshake Phase of the flits this module transmits.
    hs: Hs,
    /// The stack of the last flit this module sent when it was a payload flit (stack multiplexing: no consecutive flits of one stack).
    last_stack: Option<u8>,
    /// A 68B payload flit was seen since the last PDS token: a replay that starts at a stream offset other than 0 is then a missing PDS (UC-AD14); NOP flits that follow the PDS
    /// (stack multiplexing inserts them in front of a replayed flit) do not count.
    pay_since_pds: bool,
    /// The Sideband Mailbox access this module's trigger write calls for (opcode, Byte Enables, address, write data), not yet seen on the sideband, and the tag of the one in flight.
    mbx: Option<(u8, u8, u32, Option<u64>)>,
    mbx_tag: Option<u8>,
    /// When the mailbox state of this module last changed (trigger, completion): its volatile registers are not compared across it.
    mbx_t: u64,
    /// Adapter Compliance Mode in force (the Adapter Compliance Control seen at the last RDI Retrain entry), Link State requests sent per enable of each stack, matching requests
    /// received and not answered yet per stack (Link State Injection, response type).
    acm: u8,
    /// The flit that was on the wire in pieces when the Link left ACTIVE is sent again from the retry buffer after the Retrain although the checker never saw it whole: one
    /// payload flit with the next sequence number is not new then (UC-CP1).
    acm_resend: u8,
    lsi_sent: [u32; 2],
    lsi_due: [u32; 2],
    /// The Management Port Message whose payload QWORDs are still arriving on the sideband: header, payload so far, QWORDs expected.
    mpm: Option<(u64, Vec<u64>, usize)>,
    /// {AdvCap.CXL} data of this module and whether it sent {FinCap.Adapter}.
    cxl_adv: Option<u64>,
    fin_adapter_sent: bool,
    /// The tick at which this module's {AdvCap.Adapter} was completely on the wire.
    adv_t: u64,
}

/// The Sequence Number Handshake Phase as observed at the pins (UCIe 4.0 3.8, 10.2.8; PCIe Base 6.0 4.2.3.4.2.1.2).
#[derive(Clone, Copy, Debug, Default)]
struct Hs {
    on: bool,
    /// Flits of the phase seen, consecutive Explicit Sequence Number Flits just before, Explicit flits (non-zero number) and Ack flits (non-zero number, sent after the partner's
    /// Explicit flit was seen) of the phase.
    sent: u32,
    consec: u32,
    expl: u32,
    acks: u32,
    /// An Explicit Sequence Number Flit with a non-zero number of the partner was seen since this module entered ACTIVE.
    rx_expl: bool,
}

impl Side {
    fn new(g: Geometry) -> Side {
        Side {
            ck_prev: false,
            last_rise: None,
            bits: 0,
            word: 0,
            low_run: 1000,
            hdr: None,
            pat_start: None,
            pat_last: 0,
            pat_prev_start: None,
            st: S_RESET,
            st_t0: 0,
            out: Vec::new(),
            sent_final: false,
            got_final: false,
            exit_hs: false,
            te_req_t: None,
            flr_t: None,
            uie_t: None,
            rlt_ctl: None,
            pf_req: false,
            pf_ok: false,
            rlt_tx: None,
            rlt_decl: false,
            rlt_late: false,
            rlt_log: 0,
            rlt_log_pending: 0,
            rlt_ce: false,
            rlt_nak: false,
            w1_ce: 0,
            w1_ctl: 0,
            crc_uie_t: None,
            line_flit: false,
            nf_t: None,
            ld_adapter: None,
            pm_adapter: None,
            lc: None,
            rdi_up: false,
            rc: false,
            rc_t: 0,
            rc_stop: None,
            rc_served: 0,
            ck: crate::ckchk::CkTrack::new(),
            ld_rsp_sent: false,
            ld_rsp_got: false,
            ld_down_t: None,
            rt_req: None,
            sfes_req: false,
            sfes_resp: false,
            mtp_req: false,
            sb_tx_ok: false,
            te_hs: false,
            req_rate: 0,
            req_cont: false,
            resp_rate: None,
            rate: 0,
            ckp_prev: Level::Z,
            last_edge: 0,
            gated: true,
            diff_low_run: 0,
            frame: None,
            edges_after_frame: 0,
            seen_frame: false,
            first_frame_t: None,
            park: None,
            data_prev: Lv::all_z(g.lanes()),
            clk_edges: 0,
            clk_bursts: 0,
            val_frames: 0,
            id: Win::default(),
            lf: Win::default(),
            lfsr: (0..68).map(Lfsr::seeded).collect(),
            lfsr_armed_id: false,
            lfsr_armed_lf: false,
            orient: None,
            map_logical: (0..g.lanes()).map(|p| if p < g.n { Some(p) } else { None }).collect(),
            tri_exp: vec![false; g.lanes()],
            bad: Vec::new(),
            res_fail: None,
            rmb_ids: 0,
            rmb_apply: None,
            oor_res: None,
            sb_pair: None,
            sb_pend: None,
            sb_rep: 0,
            code: lane::LM_ALL16,
            id_done_in_state: false,
            regs: Vec::new(),
            shadow: RegFile::new(),
            abandoned: Vec::new(),
            prev_st: S_RESET,
            last_resp: 0,
            act_lfsr: (0..68).map(Lfsr::seeded).collect(),
            act_byte: vec![0; g.lanes()],
            chunks: Vec::new(),
            last_new: 0,
            acked: 255,
            replay_next: None,
            nak_wait: None,
            nak_inflight: None,
            r2: Stream2Rx::new(true),
            raw_buf: Vec::new(),
            raw_n: 0,
            pm_req: None,
            pm_rsp_sent: false,
            pm_rsp_rx: false,
            pmnak_rx: None,
            adv: None,
            fin: None,
            hs: Hs::default(),
            last_stack: None,
            pay_since_pds: false,
            mpm: None,
            mbx: None,
            mbx_tag: None,
            mbx_t: 0,
            acm: 0,
            acm_resend: 0,
            lsi_sent: [0; 2],
            lsi_due: [0; 2],
            cxl_adv: None,
            fin_adapter_sent: false,
            adv_t: 0,
        }
    }
}

/// The checker.
pub struct Checker {
    pub g: Geometry,
    /// Ticks in one millisecond of the timers (the scaled value shared with the modules, or 8,000,000).
    pub ms: u64,
    t: u64,
    /// Declared line errors (`declare_line_error`).
    line_err: [bool; 2],
    /// Management Port Gateway timing of the sideband path.
    mgt: [MgTime; 2],
    /// Heartbeat messages seen (credit returns without credits).
    pub mg_hb: u64,
    s: [Side; 2],
    /// Declared defects of the clock, track and Valid pins of the channel module `i` -> its partner.
    pin_def: [crate::pindef::PinDefects; 2],
    pub v: Vec<V>,
    neg_rate: u8,
    cont: bool,
    /// The first RESET of the run starts at tick 0 (the harness releases the reset then): its dwell is checked too.
    pub strict_initial_reset: bool,
    /// Decode the data of ACTIVE as flits (off for runs whose data is not a flit stream).
    pub flit_mode: bool,
    /// Counters for the harness.
    pub msgs: u64,
    pub frames: u64,
    pub id_windows: u64,
    pub lfsr_windows: u64,
    pub flits: u64,
    /// 68B flits and PDS tokens, Raw words decoded from the pins.
    pub f2_flits: u64,
    pub pds_tokens: u64,
    pub raw_words: u64,
    /// L1 / L2 entries and exits seen on the pins (LTSM states).
    pub pm_l1_in: u64,
    /// Runtime Recalibration iterations completed (the {RECAL.track pattern done resp} seen).
    pub recals: u64,
    /// Adapter LSM PM handshakes seen: {Rsp.L1 / L2} (both Adapters in PM), {Rsp.PMNAK}, and PM exits ({Rsp.Active} of an L1 exit).
    pub pm_ad_rsp: u64,
    pub pm_ad_nak: u64,
    pub pm_ad_exit: u64,
    /// Entries of either module into PHYRETRAIN.
    pub retrains: u64,
    /// Entries of either module into MBTRAIN.REPAIR.
    pub repairs: u64,
    /// Entries of either module into TRAINERROR.
    pub trainerrors: u64,
    pub pm_l1_out: u64,
    pub pm_l2_in: u64,
    pub pm_l2_out: u64,
    /// Sequence Number Handshake Phases completed (as observed: 9 Explicit flits and 3 Ack flits).
    pub shp_exits: u64,
    /// The Management Transport paths: 0 sideband, 1 mainband. `sb_mgmt`: the sideband path is declared negotiated by the harness (the SBFE negotiation of MBINIT.PARAM is not modelled).
    pub sb_mgmt: bool,
    /// The mailbox registers of module i are written by a script on that module itself (no sideband write the checker could see): an access without a trigger write is not a violation there.
    pub mbx_local: [bool; 2],
    /// The Test/Compliance injection registers of module i are set by the harness on that module itself (no sideband write to see): Test flits and CRC errors it injects are legal.
    pub inj_local: [bool; 2],
    /// Test flits seen (legal ones).
    pub test_flits: u64,
    mg: [MgPath; 2],
    /// Width degrades announced ({apply degrade req} with a lane map code other than all lanes).
    pub degrades: u64,
    /// Management flits and sideband Management Port Messages seen.
    pub mg_flits: u64,
    pub mg_sb_msgs: u64,
    /// {FinCap.CXL} as observed (the protocols of the CXL stack).
    cxl_fin: Option<u64>,
    /// CXL flits seen per protocol identifier (CXL.io, CXL.cachemem, ARB/MUX).
    pub cxl_flits: [u64; 3],
}

fn partner_pat_since(partner_last: u64, p: u64) -> bool {
    partner_last > p
}

fn msg_resp(name: &str) -> Option<&'static str> {
    msg::all().iter().find(|m| m.name == name).and_then(|m| m.resp_of_req()).map(|m| m.name)
}

/// Runtime Link Testing at the pins (UC-RL1): the chunk `chunk` (one byte per functional Lane) of module `i` is either data (counted into the running parity, left in `chunk`) or, when
/// the interval of 256 * 256 * N data bytes is full, a chunk of the 64 * N parity bytes (compared with the parity the checker computed, taken out of `chunk`). A chunk that cannot be
/// parity (a byte with bits 7:1 set) where the insert is due is data: the insert is late or missing, reported once per insert (the bytes that went out meanwhile count into the parity).
/// An insert that is early looks like data (its bytes are 0 and 1): "defined here", the framing rules see it.
fn rlt_filter(s: &mut Side, i: usize, chunk: &mut Vec<u8>, vs: &mut Vec<(Rule, String)>) {
    let Some(tx) = s.rlt_tx.as_mut() else { return };
    if !tx.due() {
        tx.data(chunk);
        return;
    }
    if chunk.iter().any(|b| *b > 1) {
        if !s.rlt_late {
            s.rlt_late = true;
            vs.push((Rule::RlParity, format!("module {i}: data where the parity insert is due after {} bytes", tx.count())));
        }
        tx.data(chunk);
        return;
    }
    s.rlt_late = false;
    let x0 = tx.next_x();
    let want = tx.parity(chunk.len()).unwrap_or_default();
    let bad_bytes: Vec<usize> = chunk.iter().enumerate().filter(|(k, b)| **b != want[*k]).map(|(k, _)| x0 + k).collect();
    if !bad_bytes.is_empty() {
        // the receiver sees a parity error whatever the cause and logs it (UC-RL3); only an undeclared one is the transmitter's fault
        for x in &bad_bytes {
            s.rlt_log_pending |= 1 << (x % chunk.len());
        }
        if !std::mem::take(&mut s.rlt_decl) {
            vs.push((Rule::RlParity, format!("module {i}: parity bytes {bad_bytes:?} of the insert differ from the data of the interval")));
        }
    }
    chunk.clear();
}

fn clock_pattern_state_of(st: u8) -> bool {
    st == S_MBINIT_REPAIRCLK
}

/// Ticks in one microsecond (defined here: 1 us / 125 ps = 8000).
const PM_US_TICKS: u64 = 8000;

fn lim_ui(name: &str, v: u32) -> u32 {
    limu(name, u64::from(v)) as u32
}

fn is_training_clock_state(s: u8) -> bool {
    (S_MBINIT_REPAIRVAL..=S_MBTRAIN_REPAIR).contains(&s) && s != S_MBINIT_REPAIRCLK && !(0x26..0x30).contains(&s) || s == S_LINKINIT || s == S_PHYRETRAIN
}

/// Ticks between the decode of {RECAL.track pattern init resp} and the first tick the Track pattern is judged (defined here: the Transmitter starts the pattern when the response word
/// is out, 5 ticks after the checker decodes it at the last falling clock edge, plus a margin).
const RC_GRACE_TICKS: u64 = 16;
/// Ticks between the arrival of the later {SBINIT Out of Reset} and the earliest apply of the functional sideband (defined here: the line delay plus the Receiver detecting the message).
const SB_APPLY_TICKS: u64 = 2;

fn track_low_state(s: u8) -> bool {
    (S_MBINIT_REVERSALMB..=S_MBTRAIN_REPAIR).contains(&s) && !(0x26..0x30).contains(&s) || matches!(s, S_LINKINIT | S_ACTIVE | S_PHYRETRAIN)
}

impl Checker {
    pub fn new(g: Geometry, ms: u64) -> Checker {
        Checker { g, ms, t: 0, line_err: [false; 2], mgt: [MgTime::default(); 2], mg_hb: 0, s: [Side::new(g), Side::new(g)], pin_def: Default::default(), v: Vec::new(), neg_rate: 0, cont: false, strict_initial_reset: false, flit_mode: true, msgs: 0, frames: 0, id_windows: 0, lfsr_windows: 0, flits: 0, f2_flits: 0, pds_tokens: 0, raw_words: 0, pm_l1_in: 0, recals: 0, pm_ad_rsp: 0, pm_ad_nak: 0, pm_ad_exit: 0, retrains: 0, repairs: 0, trainerrors: 0, pm_l1_out: 0, pm_l2_in: 0, pm_l2_out: 0, shp_exits: 0, sb_mgmt: false, mbx_local: [false; 2], inj_local: [false; 2], test_flits: 0, degrades: 0, mg: [MgPath::default(), MgPath::default()], mg_flits: 0, mg_sb_msgs: 0, cxl_fin: None, cxl_flits: [0; 3] }
    }

    fn ps(&self) -> u64 {
        self.t * TICK_PS
    }

    fn report(&mut self, rule: Rule, msg: String) {
        if off(rule.id()) {
            return;
        }
        let t = self.ps();
        if self.v.iter().filter(|x| x.rule == rule).count() < 4 {
            self.v.push(Violation { rule, t, msg });
        }
    }

    /// Sorted rule IDs of what was reported.
    pub fn rule_ids(&self) -> Vec<&'static str> {
        let mut r: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        r.sort_unstable();
        r.dedup();
        r
    }

    fn ui_ticks(&self, i: usize) -> u64 {
        if self.s[i].rate >= 1 { limu("ui_ticks_8", 1) } else { limu("ui_ticks_4", 2) }
    }

    /// One tick: the pins module A and module B drive and their LTSM states.
    pub fn tick(&mut self, a: &Dir, b: &Dir, sa: u8, sb_: u8) {
        self.t += 1;
        let dirs = [a, b];
        let sts = [sa, sb_];
        for i in 0..2 {
            self.sideband(i, dirs[i]);
        }
        for i in 0..2 {
            self.state_track(i, sts[i]);
            if self.g.adv() {
                let mut rx = *dirs[i];
                self.pin_def[i].apply(&mut rx);
                let u = self.ui_ticks(i);
                let t = self.t;
                self.s[i].ck.tick(t, u, dirs[i], &rx);
            }
            self.mainband(i, dirs[i]);
        }
        self.timeouts();
    }

    // ---- LTSM state tracking ------------------------------------------------------------------------------------------------------

    fn state_track(&mut self, i: usize, st: u8) {
        let t = self.t;
        let ms = self.ms;
        if st != self.s[i].st {
            let old = self.s[i].st;
            let age = t - self.s[i].st_t0;
            if st == S_PHYRETRAIN {
                self.retrains += 1;
            }
            if st == S_MBTRAIN_REPAIR {
                self.repairs += 1;
            }
            if st == S_TRAINERROR {
                self.trainerrors += 1;
                // 9.5.3.2: "Internal Error: ... if LinkError state was detected on the RDI" (not when the Link goes down through the RDI LinkReset / Disabled handshake)
                if self.s[i].rdi_up && self.s[i].ld_down_t.is_none() {
                    self.s[i].shadow.hw_write(1, 0x10, 1 << 2, 1 << 2);
                }
            }
            if !arc_ok(old, st) {
                self.report(Rule::LtGraph, format!("module {i}: {} -> {}", state_name(old), state_name(st)));
            }
            if old == S_RESET && (self.s[i].st_t0 > 0 || self.strict_initial_reset) && age < limu("reset_dwell_ms", 4) * ms {
                self.report(Rule::LtResetDwell, format!("module {i}: RESET for {age} ticks"));
            }
            if st == S_TRAINERROR && !matches!(old, S_SBINIT | S_RESET) {
                // the requester counts the 8 ms from the start of its request word, the checker sees the word one sideband word later: that word time is allowed on top
                let word = u64::from(lim_ui("sb_word_ui", 64)) * 10;
                let timed_out = self.s[i].te_req_t.is_some_and(|t0| t + word - t0 >= limu("timeout_ms", 8) * ms);
                if !self.s[i].te_hs && !timed_out {
                    self.report(Rule::LtTrainerror, format!("module {i}: {} -> TRAINERROR without the handshake", state_name(old)));
                }
            }
            if state_final(old).is_some() && st != S_TRAINERROR && st != S_PHYRETRAIN && !self.s[i].exit_hs {
                let s = &self.s[i];
                if !(s.sent_final && s.got_final) {
                    let (sf, gf) = (s.sent_final, s.got_final);
                    self.report(Rule::LtExit, format!("module {i}: left {} to {} (answered own final {gf}, answered partner's final {sf})", state_name(old), state_name(st)));
                }
            }
            if old == S_MBINIT_PARAM {
                self.param_check(i);
            }
            if st == S_MBINIT_REPAIRCLK && self.g.adv() {
                self.s[i].ck.begin();
            }
            if st == S_RESET {
                self.s[i].ck = crate::ckchk::CkTrack::new();
            }
            if st == S_MBTRAIN_SPEEDIDLE {
                // the rate switches at the end of SPEEDIDLE; see `resp_seen`
            }
            if matches!(st, S_L1 | S_L2) {
                if st == S_L1 { self.pm_l1_in += 1 } else { self.pm_l2_in += 1 }
                let s = &self.s[i];
                if !(s.pm_rsp_sent && s.pm_rsp_rx) {
                    let (a, b) = (s.pm_rsp_sent, s.pm_rsp_rx);
                    self.report(Rule::PmEntry, format!("module {i}: entered {} (PM response sent {a}, received {b})", state_name(st)));
                }
            }
            match old {
                S_L1 => self.pm_l1_out += 1,
                S_L2 => self.pm_l2_out += 1,
                _ => {}
            }
            let g = self.g;
            let acm_now = self.cview(i, d2d::CI_ACM);
            let s = &mut self.s[i];
            if matches!(st, S_L1 | S_L2) {
                s.pm_adapter = None;
            }
            if st == S_ACTIVE {
                s.rdi_up = true;
                // 3.9: "When entering Active state with Parity insertion enabled, the number of data bytes elapsed begins counting from 0"; the negotiation is gone with the Active period
                s.rlt_tx = if s.pf_ok { s.rlt_ctl.and_then(rlt::n_of).map(rlt::Tx::new) } else { None };
                s.pf_ok = false;
                s.pf_req = false;
            } else if old == S_ACTIVE {
                s.rlt_tx = None;
            }
            if st == S_ACTIVE || old == S_ACTIVE {
                s.rc = false;
                s.rc_stop = None;
                s.rc_served = 0;
                s.rc_t = self.t;
            }
            if matches!(old, S_L1 | S_L2) || st == S_ACTIVE {
                s.pm_rsp_sent = false;
                s.pm_rsp_rx = false;
                s.pm_req = None;
            }
            if matches!(st, S_RESET | S_TRAINERROR) {
                // a Runtime Link Testing handshake does not survive the Link going down
                s.pf_req = false;
                s.pf_ok = false;
            }
            if st == S_RESET {
                // "Any RDI transition to LINKERROR when this field is either 01b or 10b does not reset any registers" (9.5.4.4.1): with the Compliance Mode field at 00b / 11b the
                // Adapter reinitialises (registers at their reset values, normal mode), otherwise the registers, the mode and the negotiated format are kept
                let keep = matches!(s.shadow.read(2, d2d::CI_ACM) & 3, 1 | 2);
                s.rdi_up = false;
                if !keep {
                    // (the error status bits are sticky: they survive the Link going down)
                    let ue = s.shadow.read(1, 0x10);
                    s.shadow = RegFile::new();
                    s.shadow.hw_write(1, 0x10, u32::MAX, ue);
                    s.acm = 0;
                    s.lsi_sent = [0; 2];
                }
                s.flr_t = None;
                s.uie_t = None;
                s.crc_uie_t = None;
                s.nf_t = None;
                s.ld_adapter = None;
                s.ld_rsp_sent = false;
                s.ld_rsp_got = false;
                s.ld_down_t = None;
                let keep_fmt = keep && s.acm != 0;
                // the Link goes through RESET (L2 exit, TRAINERROR): the Adapters start again with sequence number 1 and a new parameter exchange
                s.last_new = 0;
                s.acked = 255;
                s.replay_next = None;
                s.nak_wait = None;
                s.nak_inflight = None;
                s.chunks.clear();
                s.r2.clear();
                s.raw_buf.clear();
                s.raw_n = 0;
                if !keep_fmt {
                    s.adv = None;
                    s.fin = None;
                    s.cxl_adv = None;
                    s.fin_adapter_sent = false;
                }
                self.mg[0].reset();
                self.mg[1].reset();
                self.mgt = [MgTime::default(); 2];
            }
            if st == S_ACTIVE {
                // every ACTIVE entry is an FDI Active entry: the Sequence Number Handshake Phase starts
                s.hs = Hs { on: s.acm == 0, ..Hs::default() };
            }
            if st == S_ACTIVE || st == S_RESET {
                s.last_stack = None;
                s.pay_since_pds = false;
            }
            s.prev_st = s.st;
            s.st = st;
            s.st_t0 = t;
            let gone: Vec<(&'static str, u64)> = s.out.drain(..).map(|o| (o.m.name, t)).collect();
            s.abandoned.extend(gone);
            s.sent_final = false;
            s.got_final = false;
            s.exit_hs = false;
            s.park = None;
            s.pat_start = None;
            s.pat_prev_start = None;
            // ACTIVE -> PHYRETRAIN (RDI Retrain handshake): the Transmitter finishes the frame it is sending and the clock gates after its postamble, so the frame tracking and the
            // postamble count go on across the state change (4.1.2: frames are 8 UI; a frame is not cut by an LTSM state change). Every other state change starts a new window.
            if !(old == S_ACTIVE && st == S_PHYRETRAIN) {
                s.frame = None;
                s.edges_after_frame = 0;
                s.seen_frame = false;
            }
            s.clk_edges = 0;
            s.clk_bursts = 0;
            s.val_frames = 0;
            s.id.on = false;
            s.lf.on = false;
            s.lfsr_armed_id = false;
            s.lfsr_armed_lf = false;
            s.id_done_in_state = false;
            if st == S_ACTIVE {
                s.first_frame_t = None;
            }
            if st == S_PHYRETRAIN {
                s.rt_req = None;
                // "Any write to this register takes effect after the next entry of RDI state status to Retrain" (9.5.4.4.1); 11b is reserved: normal
                let m = (acm_now & 3) as u8;
                s.acm = if m == 3 { 0 } else { m };
            }
            if st == S_LINKINIT {
                s.act_lfsr = (0..68).map(Lfsr::seeded).collect();
                // a Retrain (L1 exit, PHYRETRAIN) keeps the retry state: sequence numbers go on; a partial flit is discarded (3.3.2.1)
                s.acm_resend = if !s.chunks.is_empty() || s.r2.mid_stream() { limu("acm_resend_flits", 1) as u8 } else { 0 };
                s.chunks.clear();
                s.r2.clear();
                s.raw_buf.clear();
            }
            if st == S_TRAINERROR {
                // keep te_hs for the check above; cleared on RESET
            }
            if matches!(st, S_RESET | S_SBINIT) {
                // the sideband repair of the training that ends (4.5.3.2) does not carry into the next one
                s.oor_res = None;
                s.sb_pair = None;
                s.sb_pend = None;
                s.sb_rep = 0;
            }
            if st == S_RESET {
                s.sfes_req = false;
                s.sfes_resp = false;
                s.mtp_req = false;
                s.sb_tx_ok = false;
                s.te_req_t = None;
                s.te_hs = false;
                s.orient = None;
                s.res_fail = None;
                s.rmb_ids = 0;
                s.rmb_apply = None;
                s.oor_res = None;
                s.sb_pair = None;
                s.sb_pend = None;
                s.sb_rep = 0;
                s.bad.clear();
                s.code = lane::LM_ALL16;
                s.rate = 0;
                s.map_logical = (0..g.lanes()).map(|p| if p < g.n { Some(p) } else { None }).collect();
                s.tri_exp = vec![false; g.lanes()];
            }
        }
    }

    fn timeouts(&mut self) {
        let t = self.t;
        let ms = self.ms;
        let limit = limu("timeout_ms", 8) * ms * 3 / 2;
        for i in 0..2 {
            let st = self.s[i].st;
            let age = t - self.s[i].st_t0;
            let timed = !matches!(st, S_RESET | S_ACTIVE | S_L1 | S_L2 | S_TRAINERROR);
            if timed && age == limit + 1 && self.s[i].te_req_t.is_none() {
                self.report(Rule::LtTimeout, format!("module {i}: {} for {age} ticks", state_name(st)));
            }
            if self.s[i].regs.iter().any(|r| t - r.2 > limit) {
                self.report(Rule::SbTimeout, format!("module {i}: register access unanswered for more than 12 ms"));
                self.s[i].regs.retain(|r| t - r.2 <= limit);
            }
            if let Some(t0) = self.s[i].ld_down_t {
                if st == S_RESET {
                    self.s[i].ld_down_t = None;
                } else if t - t0 > limu("ld_ms", 8) * ms {
                    self.s[i].ld_down_t = None;
                    self.report(Rule::LdDown, format!("module {i}: the RDI LinkReset / Disabled handshake is through {} ticks ago and the Link is still in {}", t - t0, state_name(st)));
                }
            }
            // Management Port Gateway timing of the sideband path (8.2.4.4, 8.2.5.1.3)
            {
                let j = 1 - i;
                let (m, o) = (self.mgt[i], self.mgt[j]);
                if m.down.is_none() {
                    if let (Some(c), None) = (m.cap_t, o.idone_t)
                        && t > c + limu("mg_init_ms", 16) * ms
                    {
                        self.mgt[i].down = Some((c + limu("mg_init_ms", 16) * ms, true));
                    } else if let (Some(_), Some(b)) = (m.idone_t, o.idone_t) {
                        let last = o.last_tx.unwrap_or(0).max(b);
                        if t > last + limu("mg_rx_ms", 8) * ms {
                            self.mgt[i].down = Some((last + limu("mg_rx_ms", 8) * ms, false));
                        }
                    }
                }
                if let (Some(_), Some(last)) = (m.idone_t, m.last_tx)
                    && m.down.is_none()
                    && !m.hb_flag
                    && t > last + limu("mg_hb_ms", 4) * ms
                {
                    self.mgt[i].hb_flag = true;
                    self.report(Rule::MpgHeartbeat, format!("module {i}: no Management Port Message for {} ticks after its Init Done", t - last));
                }
            }
            if let Some(t0) = self.s[i].uie_t {
                if st == S_TRAINERROR || self.s[i].te_req_t.is_some() {
                    self.s[i].uie_t = None;
                } else if t - t0 > limu("sb_uie_ms", 8) * ms {
                    self.s[i].uie_t = None;
                    self.report(Rule::SbUie, format!("module {i}: a sideband packet with a wrong parity was received {} ticks ago, the Link has not gone to TRAINERROR", t - t0));
                }
            }
            if let Some(t0) = self.s[i].crc_uie_t {
                if st == S_TRAINERROR || self.s[i].te_req_t.is_some() {
                    self.s[i].crc_uie_t = None;
                } else if t - t0 > limu("sb_uie_ms", 8) * ms {
                    self.s[i].crc_uie_t = None;
                    self.report(Rule::NrCrc, format!("module {i}: a flit with a CRC error (no Retry) was received {} ticks ago, the Link has not gone to TRAINERROR", t - t0));
                }
            }
            if let Some(t0) = self.s[i].nf_t {
                if st == S_TRAINERROR || self.s[i].te_req_t.is_some() {
                    self.s[i].nf_t = None;
                } else if t - t0 > limu("pe_timeout_ms", 12) * ms {
                    self.s[i].nf_t = None;
                    self.report(Rule::NoFormat, format!("module {i}: the two {{AdvCap.Adapter}} have no common format, {} ticks later the Link has not gone to TRAINERROR", t - t0));
                }
            }
            if let Some(t0) = self.s[i].flr_t {
                if st == S_TRAINERROR {
                    self.s[i].flr_t = None;
                } else if t - t0 > limu("flr_ms", 8) * ms {
                    self.s[i].flr_t = None;
                    self.report(Rule::CpFlr, format!("module {i}: Force Link Reset written {} ticks ago, the Link has not gone through TRAINERROR", t - t0));
                }
            }
            if let Some((_, t0)) = self.s[i].pm_req
                && t - t0 > limu("pm_rsp_us", 2) * PM_US_TICKS
            {
                self.report(Rule::PmResponse, format!("module {i}: PM request unanswered for {} ticks", t - t0));
                self.s[i].pm_req = None;
                self.s[i].out.retain(|o| !o.m.name.starts_with("LinkMgmt.RDI.Req.L"));
            }
            let late: Vec<&'static str> = self.s[i].out.iter().filter(|o| t - o.t > limit).map(|o| o.m.name).collect();
            if let Some(n) = late.first() {
                self.report(Rule::SbTimeout, format!("module {i}: `{n}` unanswered for more than 12 ms"));
                self.s[i].out.retain(|o| t - o.t <= limit);
            }
        }
    }

    /// LinkReset / Disabled (UC-LD1, UC-LD2): the Adapter LSM handshake ({LinkMgmt.Adapter0.Rsp.LinkReset / Disable}) must precede the RDI handshake of the same state, and a completed
    /// RDI handshake takes the Link down.
    fn ld_msg(&mut self, i: usize, m: &'static Msg, t: u64) {
        let j = 1 - i;
        let kind = |n: &str| if n.ends_with(".LinkReset") { Some(crate::phy::RDI_LINKRESET) } else if n.ends_with(".Disable") { Some(crate::phy::RDI_DISABLED) } else { None };
        match m.name {
            "LinkMgmt.Adapter0.Rsp.LinkReset" | "LinkMgmt.Adapter0.Rsp.Disable" => {
                let k = kind(m.name);
                self.s[0].ld_adapter = k;
                self.s[1].ld_adapter = k;
            }
            "LinkMgmt.RDI.Req.LinkReset" | "LinkMgmt.RDI.Req.Disable" => {
                if self.s[i].ld_adapter != kind(m.name) {
                    self.report(Rule::LdOrder, format!("module {i}: `{}` before the Adapter LSM handshake of that state", m.name));
                }
            }
            "LinkMgmt.RDI.Rsp.LinkReset" | "LinkMgmt.RDI.Rsp.Disable" => {
                self.s[i].ld_rsp_sent = true;
                self.s[j].ld_rsp_got = true;
                for x in [i, j] {
                    if self.s[x].ld_rsp_sent && self.s[x].ld_rsp_got && self.s[x].ld_down_t.is_none() {
                        self.s[x].ld_down_t = Some(t);
                    }
                }
            }
            _ => {}
        }
    }

    /// {ParityFeature.*} (3.9): Req only outside Active, the requester does not ask for the RDI to leave Retrain / L1 before the response; Ack arms the transmit direction of the
    /// requester for the next Active period, Nak is what its Control register shows in bit 9.
    fn rlt_msg(&mut self, i: usize, m: &'static Msg) {
        let j = 1 - i;
        match m.name {
            "ParityFeature.Req" => {
                if self.s[i].st == S_ACTIVE {
                    self.report(Rule::RlOrder, format!("module {i}: {{ParityFeature.Req}} while the RDI is Active"));
                }
                self.s[i].pf_req = true;
            }
            "ParityFeature.Ack" | "ParityFeature.Nak" => {
                if self.s[j].pf_req {
                    self.s[j].pf_req = false;
                    if m.name.ends_with("Ack") {
                        self.s[j].pf_ok = true;
                    } else {
                        self.s[j].rlt_nak = true;
                    }
                }
            }
            "LinkMgmt.RDI.Req.Active" if self.s[i].pf_req => {
                self.report(Rule::RlOrder, format!("module {i}: {{LinkMgmt.RDI.Req.Active}} before the response to its {{ParityFeature.Req}}"));
                self.s[i].pf_req = false;
            }
            _ => {}
        }
    }

    /// The RDI PM handshake of 10.1.7: request only from ACTIVE with no traffic (every flit of both modules acknowledged), responses, PMNAK spacing, {Rsp.Active} only once retrained.
    fn pm_msg(&mut self, i: usize, m: &'static Msg, t: u64) {
        let j = 1 - i;
        match m.name {
            "LinkMgmt.Adapter0.Rsp.L1" | "LinkMgmt.Adapter0.Rsp.L2" => {
                let k = if m.name.ends_with("L1") { crate::phy::RDI_L1 } else { crate::phy::RDI_L2 };
                self.s[0].pm_adapter = Some(k);
                self.s[1].pm_adapter = Some(k);
                self.pm_ad_rsp += 1;
            }
            "LinkMgmt.Adapter0.Rsp.PMNAK" => self.pm_ad_nak += 1,
            "RECAL.track pattern init resp" => {
                self.s[i].rc = true;
                self.s[i].rc_t = t;
                self.s[i].rc_stop = None;
            }
            "RECAL.track pattern done req" => {
                if self.s[j].rc {
                    self.s[j].rc_stop = Some(t);
                }
            }
            "RECAL.track pattern done resp" => {
                let s = &mut self.s[i];
                if s.rc {
                    s.rc = false;
                    s.rc_t = t;
                    s.rc_stop = None;
                    s.rc_served += 1;
                    self.recals += 1;
                }
            }
            "LinkMgmt.Adapter0.Rsp.Active" if self.s[i].st == S_ACTIVE && self.pm_l1_out > self.pm_ad_exit => self.pm_ad_exit += 1,
            "LinkMgmt.Adapter0.Req.Active" if self.s[i].st != S_ACTIVE => {
                let st = self.s[i].st;
                self.report(Rule::PmAdapterUp, format!("module {i}: {{LinkMgmt.Adapter0.Req.Active}} in {} (the RDI is not Active)", state_name(st)));
            }
            "LinkMgmt.Adapter0.Req.L1" | "LinkMgmt.Adapter0.Req.L2" => {
                // Figure 3-28: "Once both vLSMs are in PM, Retry buffer empty, then do Adapter LSM handshake"
                let (a, b) = (&self.s[i], &self.s[j]);
                let quiet = (a.last_new == 0 || a.acked == a.last_new) && (b.last_new == 0 || b.acked == b.last_new);
                if a.st != S_ACTIVE || !quiet {
                    let (st, ai, bi) = (a.st, a.acked, b.acked);
                    self.report(Rule::PmRequest, format!("module {i}: {} in {} with unacknowledged flits (acked {ai} / {bi})", m.name, state_name(st)));
                }
            }
            "LinkMgmt.RDI.Req.L1" | "LinkMgmt.RDI.Req.L2" => {
                let k = if m.name.ends_with("L1") { crate::phy::RDI_L1 } else { crate::phy::RDI_L2 };
                if self.s[i].pm_adapter != Some(k) {
                    self.report(Rule::PmAdapter, format!("module {i}: {} before the Adapter LSM handshake of that state", m.name));
                }
                let (a, b) = (&self.s[i], &self.s[j]);
                let quiet = (a.last_new == 0 || a.acked == a.last_new) && (b.last_new == 0 || b.acked == b.last_new);
                if a.st != S_ACTIVE || !quiet {
                    let (st, ai, bi) = (a.st, a.acked, b.acked);
                    self.report(Rule::PmRequest, format!("module {i}: {} in {} with unacknowledged flits (acked {ai} / {bi})", m.name, state_name(st)));
                }
                let spacing = limu("pm_retry_us", 2) * PM_US_TICKS;
                if self.s[i].pmnak_rx.is_some_and(|tn| t - tn < spacing) && self.s[j].pm_req.is_none() {
                    self.report(Rule::PmRetry, format!("module {i}: {} less than 2 us after a PMNAK", m.name));
                }
                self.s[i].pmnak_rx = None;
                self.s[i].pm_req = Some((u8::from(m.name.ends_with("L1")), t));
            }
            "LinkMgmt.RDI.Rsp.L1" | "LinkMgmt.RDI.Rsp.L2" => {
                self.s[i].pm_rsp_sent = true;
                self.s[j].pm_rsp_rx = true;
                self.s[j].pm_req = None;
            }
            "LinkMgmt.RDI.Rsp.PMNAK" => {
                self.s[j].pmnak_rx = Some(t);
                self.s[j].pm_req = None;
            }
            "LinkMgmt.RDI.Rsp.Active" if !matches!(self.s[i].st, S_LINKINIT | S_ACTIVE) => {
                let st = self.s[i].st;
                self.report(Rule::PmExit, format!("module {i}: {{LinkMgmt.RDI.Rsp.Active}} in {} (Link retraining not finished)", state_name(st)));
            }
            _ => {}
        }
    }

    fn param_check(&mut self, i: usize) {
        let j = 1 - i;
        let want = self.s[j].sfes_req && self.s[i].sfes_req;
        if self.s[i].sfes_resp != want {
            self.report(Rule::SfesNeg, format!("module {i}: configuration resp SFES {} for requests {} / {}", self.s[i].sfes_resp, self.s[j].sfes_req, self.s[i].sfes_req));
        }
        if let Some((rate, cont)) = self.s[i].resp_rate {
            let want = self.s[j].req_rate.min(self.s[i].req_rate);
            if rate != want || cont != self.s[j].req_cont {
                self.report(Rule::LtParam, format!("module {i}: configuration resp rate {rate} cont {cont}, requests {} / {}", self.s[j].req_rate, self.s[i].req_rate));
            }
            self.neg_rate = want;
            self.cont = cont;
        }
    }

    // ---- sideband -------------------------------------------------------------------------------------------------------------------

    /// Module `i` sent {SBINIT Out of Reset} with `Result[3:0]` in MsgInfo (Advanced Package, 4.5.3.2 step 6): the Result is what its Receivers saw of the partner's pattern on the
    /// channel with the declared defects (UC-SR2); once both Results are out the Transmitters apply the functional sideband (step 8).
    fn oor_seen(&mut self, i: usize, info: u16) {
        let j = 1 - i;
        if std::env::var_os("UCIE_SB_DEBUG").is_some() {
            eprintln!("oor_seen t={} i={} st={:?}/{:?} res={:?}/{:?}", self.t, i, self.s[i].st, self.s[j].st, self.s[i].oor_res, self.s[j].oor_res);
        }
        let want = sbrepair::expected_result(&self.pin_def[j]);
        if (info & 0xf) as u8 != want {
            self.report(Rule::SbResult, format!("module {i}: {{SBINIT Out of Reset}} Result[3:0] = {:04b}, its Receivers saw {:04b}", info & 0xf, want));
        }
        self.s[i].oor_res = Some((info & 0xf) as u8);
        if let (Some(a), Some(b)) = (self.s[i].oor_res, self.s[j].oor_res)
            && self.s[j].st == S_SBINIT
        {
            // the functional sideband takes hold at the first gap between words after the later message arrived (a repeat of the message that was already on its way is still sent on
            // both pairs: a module repeats {SBINIT Out of Reset} until it has received the partner's, step 7)
            let ta = self.t + SB_APPLY_TICKS;
            self.s[i].sb_pend = sbrepair::tx_pair(b).map(|p| (p, ta));
            self.s[j].sb_pend = sbrepair::tx_pair(a).map(|p| (p, ta));
        }
    }

    /// Sideband register 9.5.3.39 bits 23:16 as module `i` must read them: its Transmitter field is the partner's Result, its Receiver field its own.
    fn sb_reg(&self, i: usize) -> u32 {
        match (self.s[1 - i].oor_res, self.s[i].oor_res, self.s[i].sb_pair) {
            (Some(p), Some(r), Some(_)) => sbrepair::reg_bits(p, r),
            _ => 0,
        }
    }

    fn sideband(&mut self, i: usize, d: &Dir) {
        let t = self.t;
        let adv = self.g.adv();
        let known = |l: Level| !matches!(l, Level::X | Level::Z);
        if !known(d.sb_d) || !known(d.sb_ck) || (adv && (!known(d.sb_drd) || !known(d.sb_ckrd))) {
            self.report(Rule::PnX, format!("module {i}: sideband pin {:?} / {:?} / {:?} / {:?}", d.sb_d, d.sb_ck, d.sb_drd, d.sb_ckrd));
            return;
        }
        if let Some((p, ta)) = self.s[i].sb_pend
            && self.t >= ta
            && self.s[i].low_run >= 2 * SB_UI_TICKS
            && !d.sb_ck.is_hi()
        {
            self.s[i].sb_pair = Some(p);
            self.s[i].sb_pend = None;
        }
        // the redundant pair: a copy of the main pair until the functional sideband is applied (steps 1, 7), then low unless it is the functional one (step 9)
        let pair = self.s[i].sb_pair.filter(|_| adv);
        if adv {
            let (flag, bad, why) = match pair {
                None => (1u8, d.sb_drd != d.sb_d || d.sb_ckrd != d.sb_ck, "differs from the main pair before the functional sideband is applied"),
                Some((rd, rk)) => (2u8, (rd && d.sb_d != Level::Lo) || (!rd && d.sb_drd != Level::Lo) || (rk && d.sb_ck != Level::Lo) || (!rk && d.sb_ckrd != Level::Lo), "is not held low after the apply"),
            };
            if bad && self.s[i].sb_rep & flag == 0 {
                self.s[i].sb_rep |= flag;
                self.report(
                    if flag == 1 { Rule::SbMirror } else { Rule::SbFunctional },
                    format!("module {i}: the sideband pin pair that carries no message {why} (pins {:?} {:?} {:?} {:?}, state {}, own Result {:?}, partner's {:?})", d.sb_d, d.sb_ck, d.sb_drd, d.sb_ckrd, state_name(self.s[i].st), self.s[i].oor_res, self.s[1 - i].oor_res),
                );
            }
        }
        let (rd, rk) = pair.unwrap_or((false, false));
        let ck = (if rk { d.sb_ckrd } else { d.sb_ck }).is_hi();
        let dat = (if rd { d.sb_drd } else { d.sb_d }).is_hi();
        let ui = 10u64;
        let mut vs: Vec<(Rule, String)> = Vec::new();
        let mut done: Option<u64> = None;
        {
            let s = &mut self.s[i];
            if ck && !s.ck_prev {
                match s.last_rise {
                    Some(pr) if s.bits > 0 && t - pr == ui => s.bits += 1,
                    Some(pr) if s.bits > 0 && t - pr < 2 * ui => {
                        vs.push((Rule::SbClock, format!("module {i}: sideband clock period {} ticks", t - pr)));
                        s.bits += 1;
                    }
                    Some(pr) => {
                        let gap_ui = ((t - pr) / ui).saturating_sub(1) as u32;
                        if s.bits > 0 && s.bits != lim_ui("sb_word_ui", 64) {
                            vs.push((Rule::SbWordLen, format!("module {i}: word of {} UI", s.bits)));
                        }
                        if gap_ui < lim_ui("sb_gap_ui", 32) {
                            vs.push((Rule::SbGap, format!("module {i}: gap of {gap_ui} UI")));
                        }
                        s.bits = 1;
                        s.word = 0;
                    }
                    None => s.bits = 1,
                }
                if s.bits > lim_ui("sb_word_ui", 64) {
                    vs.push((Rule::SbWordLen, format!("module {i}: more than 64 clock pulses in a word")));
                    s.bits = 1;
                    s.word = 0;
                }
                s.last_rise = Some(t);
                s.low_run = 0;
            }
            if !ck && s.ck_prev {
                if let Some(r) = s.last_rise
                    && t - r != 5
                {
                    vs.push((Rule::SbClock, format!("module {i}: sideband clock high for {} ticks", t - r)));
                }
                if s.bits >= 1 && s.bits <= 64 {
                    s.word |= u64::from(dat) << (s.bits - 1);
                }
                if s.bits == 64 {
                    done = Some(s.word);
                    s.word = 0;
                }
            }
            if !ck {
                s.low_run += 1;
                if s.low_run > ui && dat && (s.bits == 0 || s.bits >= 64) {
                    vs.push((Rule::SbIdle, format!("module {i}: sideband data high while idle")));
                }
                if s.low_run == 3 * ui {
                    if s.bits > 0 && s.bits < 64 {
                        vs.push((Rule::SbWordLen, format!("module {i}: word of {} UI", s.bits)));
                    }
                    s.bits = 0;
                    s.word = 0;
                    s.hdr = s.hdr.filter(|(_, ts)| t - ts < 4000);
                }
            }
            s.ck_prev = ck;
        }
        for (r, m) in vs {
            self.report(r, m);
        }
        if let Some(w) = done {
            self.word_done(i, w);
        }
    }

    fn word_done(&mut self, i: usize, w: u64) {
        let t = self.t;
        if w == PATTERN {
            self.pattern_word(i);
            return;
        }
        self.s[i].pat_start = None;
        self.s[i].pat_prev_start = None;
        // a Management Port Message: the payload QWORDs follow the header
        if let Some((h, mut v, n)) = self.s[i].mpm.take() {
            v.push(w);
            if v.len() == n {
                self.mpm_packet(i, h, &v);
            } else {
                self.s[i].mpm = Some((h, v, n));
            }
            return;
        }
        // the data word of a message with data is not a header, whatever its low bits are
        if let Some((h, _)) = self.s[i].hdr.take() {
            self.packet(i, h, Some(w));
            return;
        }
        match sb::opcode(w) {
            sb::OP_MPM => {
                self.mpm_packet(i, w, &[]);
                return;
            }
            sb::OP_MPM_DATA => {
                self.s[i].mpm = Some((w, Vec::new(), mpg::sb_payload_len(w).unwrap_or(1)));
                return;
            }
            _ => {}
        }
        if sb::has_data(sb::opcode(w)) == Some(true) {
            self.s[i].hdr = Some((w, t));
        } else {
            self.packet(i, w, None);
        }
    }

    fn pattern_word(&mut self, i: usize) {
        let t = self.t;
        let ms = self.ms;
        let slack = 5000;
        let partner_last = self.s[1 - i].pat_last;
        let mut vs = Vec::new();
        let s = &mut self.s[i];
        if s.pat_start.is_none() || t - s.pat_last > 2000 {
            s.pat_prev_start = s.pat_start;
            s.pat_start = Some(t);
            // a module that detected the partner's pattern since its last burst began sends four more iterations at once (4.5.3.2 step 4): that is not a new burst of the 2 ms cycle
            if let Some(p) = s.pat_prev_start
                && t - p + slack < limu("pat_period_ms", 2) * ms
                && !partner_pat_since(partner_last, p)
            {
                vs.push(format!("module {i}: pattern bursts {} ticks apart", t - p));
            }
        }
        s.pat_last = t;
        if let Some(b0) = s.pat_start
            && s.st == S_SBINIT
            && t - b0 > limu("pat_burst_ms", 1) * ms + slack
        {
            vs.push(format!("module {i}: pattern burst lasts {} ticks", t - b0));
            s.pat_start = Some(t);
        }
        for m in vs {
            self.report(Rule::LtPattern, m);
        }
    }

    fn packet(&mut self, i: usize, h: u64, d: Option<u64>) {
        let t = self.t;
        self.msgs += 1;
        let op = sb::opcode(h);
        if op == 0b11110 || op == 0b11111 {
            self.report(Rule::SbPriority, format!("module {i}: priority packet opcode {op:05b} (word {h:016x})"));
            return;
        }
        let fl = sb::faults(h, d);
        if self.parity_error(i, &fl) {
            return;
        }
        for f in fl {
            let (r, m) = match f {
                sb::Fault::ControlParity => (Rule::SbCp, "control parity"),
                sb::Fault::DataParity => (Rule::SbDp, "data parity"),
                sb::Fault::ReservedOpcode => (Rule::SbOpcode, "opcode"),
                sb::Fault::ReservedBits => (Rule::SbReserved, "reserved bits"),
                sb::Fault::Ids => (Rule::SbIds, "srcid / dstid"),
            };
            self.report(r, format!("module {i}: {m} of header {h:016x}"));
        }
        if sb::is_reg_req(op) {
            let tag = sb::tag(h);
            if tag >= 24 {
                // a Sideband Mailbox access (tags 24 .. 31): it must be the one a trigger write called for
                let got = (op, sb::be(h), sb::addr(h), d);
                match self.s[i].mbx.take() {
                    None if self.mbx_local[i] => {}
                    None => self.report(Rule::MbxAccess, format!("module {i}: mailbox access {op:05b} without a trigger")),
                    Some(e) if e != got => self.report(Rule::MbxAccess, format!("module {i}: mailbox access {got:x?}, the Index / Data registers call for {e:x?}")),
                    Some(_) => {}
                }
                self.s[i].mbx_tag = Some(tag);
            }
            if self.s[i].regs.iter().any(|r| r.0 == tag) {
                self.report(Rule::SbTag, format!("module {i}: tag {tag} reused while outstanding"));
            }
            // the register file the request addresses is the partner's: a write changes its shadow when its completion arrives (a request that is never answered changes nothing),
            // a read is compared with the shadow when its completion arrives (the partner serves in order, so every earlier write has been completed by then)
            let expect = d.unwrap_or(0) as u32;
            self.s[i].regs.push((tag, op, t, sb::addr(h), expect, sb::be(h)));
            return;
        }
        if sb::is_cpl(op) {
            self.cpl(i, h, op, d);
            return;
        }
        if !sb::is_msg(op) {
            return;
        }
        let Some(m) = msg::find(op == sb::OP_MSG_DATA, sb::msgcode(h), sb::msgsub(h)) else {
            self.report(Rule::SbMsgCode, format!("module {i}: message code {:02x} sub {:02x} opcode {op:05b}", sb::msgcode(h), sb::msgsub(h)));
            return;
        };
        self.msg(i, m, sb::msginfo(h), d.unwrap_or(0), t);
    }

    /// A packet of module `i` with a wrong Control or Data Parity: its receiver must take the Link to TRAINERROR (UC-SB16, 7.1.3.1 / 7.1.3.2). Returns true when the packet was a declared
    /// line error (`declare_line_error`): the transmitter is not at fault (no UC-SB5 / UC-SB6) and the receiver discards the packet, so nothing else is judged about it.
    fn parity_error(&mut self, i: usize, faults: &[sb::Fault]) -> bool {
        if !faults.iter().any(|f| matches!(f, sb::Fault::ControlParity | sb::Fault::DataParity)) {
            return false;
        }
        let j = 1 - i;
        if !matches!(self.s[j].st, S_RESET | S_TRAINERROR) && self.s[j].uie_t.is_none() {
            self.s[j].uie_t = Some(self.t);
        }
        std::mem::take(&mut self.line_err[i])
    }

    /// Test hook: the Finalized Configuration of module `i` (as after its parameter exchange).
    /// Declare the defects of the clock, track and Valid pins of the channel from module `i` to its partner (what the harness injected): the checker applies them to the pins the
    /// module drives to see what the partner's Receivers saw (UC-CR2).
    pub fn declare_pin_defects(&mut self, i: usize, d: crate::pindef::PinDefects) {
        self.pin_def[i] = d;
    }

    pub fn assume_fin(&mut self, i: usize, fin: u64) {
        self.s[i].fin = Some(fin);
    }

    /// The UCIe Link Control register of module `i` was written with `lc` before the Link trained.
    pub fn set_link_control(&mut self, i: usize, lc: u32) {
        self.s[i].lc = Some(lc);
    }

    /// Test hook: the Adapter LSM PM handshake of state `k` (RDI encoding) is through for module `i` (UC-PM6).
    pub fn assume_pm_adapter(&mut self, i: usize, k: u8) {
        self.s[i].pm_adapter = Some(k);
    }

    /// The Runtime Link Testing registers of module `i` as software wrote them before the Link trained (the harness stands for software, 9.5.3.9): the checker needs N.
    pub fn set_rlt_control(&mut self, i: usize, ctl: u32) {
        self.s[i].rlt_ctl = Some(ctl);
        self.s[i].shadow.write(1, 0x30, ctl, 0xf);
    }

    /// Module `tx` corrupts one parity byte on purpose (a bit error of the Link seen by its partner's Receiver): the transmitter is not at fault (no UC-RL1), the partner has to log it.
    pub fn declare_parity_error_at_tx(&mut self, tx: usize) {
        self.s[tx].rlt_decl = true;
    }

    /// Test hook: the Runtime Link Testing Transmitter of module `i` is on for N (the negotiation and the Active entry as the checker would have seen them).
    pub fn assume_rlt(&mut self, i: usize, n: u32) {
        self.s[i].rlt_tx = Some(rlt::Tx::new(n));
    }

    /// Test hook: one chunk (a byte per functional Lane) of module `i` in ACTIVE goes through the Runtime Link Testing filter; returns the chunk that is data (empty for parity).
    pub fn feed_rlt_chunk(&mut self, i: usize, chunk: &[u8]) -> Vec<u8> {
        let mut c = chunk.to_vec();
        let mut vs: Vec<(Rule, String)> = Vec::new();
        rlt_filter(&mut self.s[i], i, &mut c, &mut vs);
        for (r, m) in vs {
            self.report(r, m);
        }
        let add = std::mem::take(&mut self.s[i].rlt_log_pending);
        if add != 0 {
            self.s[1 - i].rlt_log |= add;
            self.s[1 - i].rlt_ce = true;
        }
        c
    }

    /// Test hook / harness: a flit with a CRC error (a line error) arrives at module `rx`, which has no Retry: its Adapter has to take the Link to TRAINERROR (UC-AD18).
    pub fn declare_flit_error(&mut self, rx: usize) {
        if !matches!(self.s[rx].st, S_RESET | S_TRAINERROR) && self.s[rx].crc_uie_t.is_none() {
            self.s[rx].crc_uie_t = Some(self.t);
        }
    }

    /// Module `tx` sends a flit with a wrong CRC as a line error (a bit error of the Link): the transmitter is not at fault (no UC-AD1 / UC-AD8), its partner's Adapter has to take the Link
    /// to TRAINERROR (UC-AD18).
    pub fn declare_flit_error_at_tx(&mut self, tx: usize) {
        self.s[tx].line_flit = true;
        self.declare_flit_error(1 - tx);
    }

    /// Test hook: the two {AdvCap.Adapter} have no common format as of now (UC-AD19).
    pub fn assume_no_format(&mut self) {
        self.s[0].nf_t = Some(self.t);
        self.s[1].nf_t = Some(self.t);
    }

    /// Test hook: module `i` has sent a packet with a wrong Control Parity (a line error when `declare_line_error` came first).
    pub fn inject_parity_error(&mut self, i: usize) {
        self.parity_error(i, &[sb::Fault::ControlParity]);
    }

    /// The next packet of module `i` with a wrong parity is an error of the line, not of the transmitter (a harness flipped a bit): no UC-SB5 / UC-SB6 for it.
    pub fn declare_line_error(&mut self, i: usize) {
        self.line_err[i] = true;
    }

    /// The timing rules of the sideband Management Port Gateway for a message of module `i` (UC-MG6, UC-MG7) and the bookkeeping of the others.
    fn mg_time_tx(&mut self, i: usize, m: &Mpm) -> Vec<Finding> {
        let t = self.t;
        let mut out = Vec::new();
        if let Some((td, init)) = self.mgt[i].down
            && t > td + MG_FLIGHT_TICKS
        {
            let (r, why) = if init { (Rule::MpgInitTimeout, "'Init Done' timeout") } else { (Rule::MpgDown, "Heartbeat timeout") };
            out.push((r, format!("module {i}: a Management Port Message {} ticks after its {why}", t - td)));
        }
        if matches!(m, Mpm::Credit { a: None, b: None, .. }) {
            self.mg_hb += 1;
        }
        let s = &mut self.mgt[i];
        match m {
            Mpm::Cap { .. } => {
                s.cap_t.get_or_insert(t);
            }
            Mpm::InitDone { .. } => {
                s.idone_t.get_or_insert(t);
            }
            _ => {}
        }
        s.last_tx = Some(t);
        s.hb_flag = false;
        out
    }

    /// Test hook: module `i` sent the Management Port Message `m` on the sideband (encoded and sealed like a gateway would).
    pub fn inject_mpm(&mut self, i: usize, m: &Mpm) {
        let (h, pl) = mpg::sb_encode(m);
        let d = if pl.is_empty() { None } else { Some(pl.iter().fold(0, |a, w| a ^ w)) };
        let h = sb::seal(h, d);
        self.mpm_packet(i, h, &pl);
    }

    /// Test hook: module `i` sent a Management Port Message without credits whose Control Parity is wrong (the gateway of the receiver invokes the Heartbeat timeout flow).
    pub fn inject_mpm_cp_error(&mut self, i: usize) {
        let (h, pl) = mpg::sb_encode(&Mpm::Credit { rxq: 0, a: None, b: None });
        let h = sb::seal(h, None) ^ (1 << 62);
        self.mpm_packet(i, h, &pl);
    }

    /// A Management Port Message of module `i` on the sideband (header and payload QWORDs): the packet format (Parity, Ids, reserved bits), UC-MT1 when the path was not negotiated, else
    /// UC-MG1 for the message format and the Management Transport rules of `MgPath`.
    fn mpm_packet(&mut self, i: usize, h: u64, payload: &[u64]) {
        self.msgs += 1;
        self.mg_sb_msgs += 1;
        let d = if payload.is_empty() { None } else { Some(payload.iter().fold(0, |a, w| a ^ w)) };
        let fl = sb::faults(h, d);
        // a wrong Control Parity of an MPM is the Management Port Gateway's (Heartbeat timeout flow, 8.2.5.1.3), a wrong Data Parity is the UIE of 7.1.3.2
        let dp_only: Vec<sb::Fault> = fl.iter().copied().filter(|f| *f == sb::Fault::DataParity).collect();
        if self.parity_error(i, &dp_only) {
            return;
        }
        if fl.contains(&sb::Fault::ControlParity) {
            // the receiver's gateway invokes the Heartbeat timeout flow
            let j = 1 - i;
            if self.mgt[j].down.is_none() {
                self.mgt[j].down = Some((self.t, false));
            }
            if std::mem::take(&mut self.line_err[i]) {
                return;
            }
        }
        for f in fl {
            let (r, m) = match f {
                sb::Fault::ControlParity => (Rule::SbCp, "control parity"),
                sb::Fault::DataParity => (Rule::SbDp, "data parity"),
                sb::Fault::ReservedOpcode => (Rule::SbOpcode, "opcode"),
                sb::Fault::ReservedBits => (Rule::SbReserved, "reserved bits"),
                sb::Fault::Ids => (Rule::SbIds, "srcid / dstid"),
            };
            self.report(r, format!("module {i}: {m} of header {h:016x}"));
        }
        if !self.sb_mgmt && !self.s[i].sb_tx_ok {
            self.report(Rule::MtOpcode, format!("module {i}: Management Port Message opcode {:05b}", sb::opcode(h)));
            return;
        }
        let found: Vec<Finding> = match mpg::sb_decode(h, payload) {
            Ok(m) => {
                let mut v = self.mg[0].mpm(i, &m);
                v.extend(self.mg_time_tx(i, &m));
                v
            }
            Err(b) => vec![(Rule::MpmFormat, format!("module {i}: Management Port Message {h:016x}: {b:?}"))],
        };
        for (r, m) in found {
            self.report(r, m);
        }
    }

    /// The bits of a register of module `i` that the hardware drives and the checker predicts from what it saw on the pins: (mask, value, bits to leave unjudged). Only while the module is
    /// in ACTIVE (a Link in training or in PM has no single answer here).
    fn hw_bits(&self, i: usize, blk: u8, off: u32) -> (u32, u32, u32) {
        let s = &self.s[i];
        let fmt = s.fin.map_or(0, |f| u32::from(d2d::fmt_of(f)));
        let lanes = match self.tx_code(i) {
            lane::LM_ALL16 => self.g.n,
            c => lane::std_map_lanes(c).map_or(self.g.n, |(_, n)| n),
        };
        let width = match lanes {
            8 => 1u32,
            16 => 2,
            32 => 3,
            64 => 4,
            _ => 0,
        };
        match (blk, off) {
            (0, 0x14) => {
                let mask = 1 | 0xf << 7 | 0xf << 11 | 1 << 15 | 1 << 16 | 0xf << 22;
                if s.st == S_ACTIVE && fmt != 0 {
                    (mask, u32::from(fmt == 1) | width << 7 | u32::from(s.rate) << 11 | 1 << 15 | fmt << 22, 0)
                } else {
                    (0, 0, mask)
                }
            }
            // (the Adapter Timeout encoding in bits 3:0 is the hardware's, not judged here)
            (1, 0x2c) => {
                if s.st == S_ACTIVE && fmt != 0 { (1 << 13 | 0xf << 14, 1 << 13 | fmt << 14, 0xf) } else { (0, 0, 1 << 13 | 0xf << 14 | 0xf) }
            }
            // Adapter Timeout (bit 0 of the Uncorrectable Error Status) is set by the hardware after a handshake that ran out of time: not judged
            (1, 0x10) => (0, 0, 0x1),
            // CRC Error Detected / Adapter LSM transition to Retrain depend on bit errors the checker does not see: not judged
            (1, 0x1c) => {
                if s.st == S_ACTIVE { (1 << 4, u32::from(s.rlt_ce) << 4, 0x3) } else { (0, 0, 0x13) }
            }
            // Runtime Link Testing Parity Log (9.5.3.10) and the Nak received bit of the Error and Link Testing Control register (9.5.3.9)
            (1, 0x34) => if s.st == S_ACTIVE { (u32::MAX, s.rlt_log as u32, 0) } else { (0, 0, u32::MAX) },
            (1, 0x38) => if s.st == S_ACTIVE { (u32::MAX, (s.rlt_log >> 32) as u32, 0) } else { (0, 0, u32::MAX) },
            (1, 0x30) => if s.st == S_ACTIVE { (1 << 9, u32::from(s.rlt_nak) << 9, 0) } else { (0, 0, 1 << 9) },
            // 9.5.3.39 Clock, Track, Valid and Sideband Repair (Advanced Package): the result of the repair flow the checker followed (the sideband fields are not driven)
            (1, 0x1134) if self.g.adv() => if s.st == S_ACTIVE && s.ck.run { (0xff_0fff, s.ck.reg() | self.sb_reg(i), 0) } else { (0, 0, 0xff_0fff) },
            _ => (0, 0, 0),
        }
    }

    /// A completion from module `i` answers a register access request of the other module.
    fn cpl(&mut self, i: usize, h: u64, op: u8, d: Option<u64>) {
        let j = 1 - i;
        let tag = sb::tag(h);
        let st = sb::status(h);
        let Some(pos) = self.s[j].regs.iter().position(|r| r.0 == tag) else {
            self.report(Rule::SbCpl, format!("module {i}: completion for tag {tag} without request"));
            return;
        };
        let (_, rop, rt, raddr, wdata, rbe) = self.s[j].regs[pos];
        let read = matches!(rop, sb::OP_MEM_RD32 | sb::OP_CFG_RD32 | sb::OP_MEM_RD64 | sb::OP_CFG_RD64 | 0b00010 | 0b01010);
        let wide = sb::is_64(rop);
        let ok_status = matches!(st, sb::ST_SC | sb::ST_UR | sb::ST_CA | sb::ST_STALL);
        let ok_form = match st {
            sb::ST_SC if read => op == if wide { sb::OP_CPL64 } else { sb::OP_CPL32 },
            sb::ST_SC => op == sb::OP_CPL,
            sb::ST_UR | sb::ST_CA => op == sb::OP_CPL64 || (st == sb::ST_UR && op == sb::OP_CPL),
            _ => true,
        };
        if !ok_status || !ok_form {
            self.report(Rule::SbCpl, format!("module {i}: completion opcode {op:05b} status {st} for request opcode {rop:05b}"));
        }
        let cfg_op = matches!(rop, sb::OP_CFG_RD32 | sb::OP_CFG_WR32);
        let (blk, off) = d2d::reg_target(cfg_op, raddr).unwrap_or((9, 0));
        if blk != 9 && st == sb::ST_SC && matches!(rop, sb::OP_MEM_WR32 | sb::OP_CFG_WR32) {
            let before = self.s[i].shadow.read(0, d2d::MBX_CONTROL) & 1;
            let flr_before = self.s[i].shadow.read(2, d2d::CI_ACM) >> 2 & 1;
            self.s[i].shadow.write(blk, off, wdata, rbe);
            if blk == 1 && off == 0x1c {
                self.s[i].w1_ce |= wdata;
            }
            if blk == 1 && off == 0x30 {
                self.s[i].w1_ctl |= wdata;
            }
            if blk == 2 && off == d2d::CI_ACM && flr_before == 0 && self.s[i].shadow.read(2, d2d::CI_ACM) >> 2 & 1 != 0 && self.s[i].st != S_TRAINERROR {
                self.s[i].flr_t = Some(self.t);
            }
            if blk == 2 && (off == d2d::CI_LSI0 || off == d2d::CI_LSI1) && self.s[i].shadow.read(2, off) & 1 == 0 {
                self.s[i].lsi_sent[usize::from(off == d2d::CI_LSI1)] = 0;
            }
            // a write of 1 to the mailbox trigger (from 0): the access of the Index and Data registers is due
            if blk == 0 && off == d2d::MBX_CONTROL && before == 0 && self.s[i].shadow.read(0, d2d::MBX_CONTROL) & 1 != 0 {
                let sh = &self.s[i].shadow;
                let (il, ih, dl, dh) = (sh.read(0, d2d::MBX_INDEX_LOW), sh.read(0, d2d::MBX_INDEX_HIGH), sh.read(0, d2d::MBX_DATA_LOW), sh.read(0, d2d::MBX_DATA_HIGH));
                let op = (il & 0x1f) as u8;
                let data = matches!(op, sb::OP_MEM_WR32 | sb::OP_CFG_WR32 | sb::OP_MEM_WR64 | sb::OP_CFG_WR64).then(|| if sb::is_64(op) { u64::from(dl) | u64::from(dh) << 32 } else { u64::from(dl) });
                self.s[i].mbx_t = self.t;
                self.s[i].mbx = Some((op, ((il >> 5) & 0xff) as u8, (il >> 13) | (ih & 0x1f) << 19, data));
            }
        }
        // the completion of a mailbox access (module j's, tags 24 .. 31): Data registers, Write/Read status and the trigger bit of module j's mailbox change
        if tag >= 24 && self.s[j].mbx_tag == Some(tag) {
            self.s[j].mbx_tag = None;
            self.s[j].mbx_t = self.t;
            let sh = &mut self.s[j].shadow;
            if st == sb::ST_SC && read && let Some(v) = d {
                sh.hw_write(0, d2d::MBX_DATA_LOW, u32::MAX, v as u32);
                sh.hw_write(0, d2d::MBX_DATA_HIGH, u32::MAX, (v >> 32) as u32);
            }
            sh.hw_write(0, d2d::MBX_STATUS, 3, match st {
                sb::ST_SC => 3,
                sb::ST_UR => 1,
                _ => 0,
            });
            sh.hw_write(0, d2d::MBX_CONTROL, 1, 0);
        }
        let volatile = blk == 0 && (d2d::MBX_DATA_LOW..=d2d::MBX_STATUS).contains(&off) && (self.s[i].mbx_t >= rt || self.s[i].mbx.is_some() || self.s[i].mbx_tag.is_some()) || (blk == 2 && off == d2d::CI_TEST_STATUS);   // the Adapter Test Status is driven by the hardware
        if blk != 9 && !volatile && st == sb::ST_SC && matches!(rop, sb::OP_MEM_RD32 | sb::OP_CFG_RD32) && op == sb::OP_CPL32 {
            let (hw_mask, hw_val, ignore) = self.hw_bits(i, blk, off);
            let expect = (self.s[i].shadow.read(blk, off) & !hw_mask) | (hw_val & hw_mask);
            let got = d.unwrap_or(0) as u32;
            let mut diff = (got ^ expect) & !ignore;
            // Internal Error (a LinkError of the RDI sets it, a write of 1 clears it): the shadow has the events; a bit the hardware should have set that reads 0 is the hardware's (UC-RG5)
            if blk == 1 && off == 0x10 && expect & !got & (1 << 2) != 0 {
                self.report(Rule::RgHw, format!("module {i}: Internal Error of {off:#x} reads {got:08x}, a LinkError of the RDI was seen"));
                diff &= !(1 << 2);
            }
            if diff & hw_mask != 0 {
                // the Runtime Link Testing registers are UC-RL3, the others UC-RG5
                let w1 = if off == 0x1c { self.s[i].w1_ce } else if off == 0x30 { self.s[i].w1_ctl } else { 0 };
                let set_by_write = blk == 1 && w1 != 0 && diff & hw_mask & !(got & !expect & w1) == 0;
                let w1_set = set_by_write;
                let rule = if w1_set {
                    Rule::RgW1c
                } else if blk == 1 && matches!(off, 0x34 | 0x38 | 0x1c | 0x30) {
                    Rule::RlLog
                } else {
                    Rule::RgHw
                };
                self.report(rule, format!("module {i}: hardware-driven bits of {off:#x} read {got:08x}, expected {expect:08x}"));
                diff &= !hw_mask;
            }
            if diff != 0 {
                match regs::dword(blk, off) {
                    None => self.report(Rule::RgUndef, format!("module {i}: read of the undefined dword {off:#x} returned {got:08x}")),
                    Some(dw) => {
                        if diff & dw.rw != 0 {
                            self.report(Rule::RgRead, format!("module {i}: read of {off:#x} returned {got:08x}, expected {expect:08x}"));
                        }
                        if diff & dw.w1c != 0 {
                            self.report(Rule::RgW1c, format!("module {i}: write-1-to-clear bits of {off:#x} read {got:08x}, expected {expect:08x}"));
                        }
                        if diff & !(dw.rw | dw.w1c) != 0 {
                            self.report(Rule::RgRo, format!("module {i}: read-only / reserved bits of {off:#x} read {got:08x}, expected {expect:08x}"));
                        }
                    }
                }
            }
        }
        if st == sb::ST_STALL {
            let t = self.t;
            self.s[j].regs[pos].2 = t;
        } else {
            self.s[j].regs.remove(pos);
        }
    }

    /// Test hook: set the state of module `i` without any check.
    pub fn assume_state(&mut self, i: usize, st: u8) {
        self.s[i].st = st;
        self.s[i].st_t0 = self.t;
        if st == S_ACTIVE {
            self.s[i].hs = Hs { on: true, ..Hs::default() };
        }
    }

    /// Test hook: a flit of module `i` (as if descrambled from its pins).
    pub fn feed_flit(&mut self, i: usize, f: &[u8; FLIT]) {
        self.flits += 1;
        self.flit(i, f);
    }

    /// Test hook: module `i` sent this request (as if decoded from the sideband).
    pub fn inject(&mut self, i: usize, name: &str, info: u16, data: u64) {
        let m = msg::by_name(name);
        let t = self.t;
        self.msg(i, m, info, data, t);
    }

    /// Test hook: module `i` is in Adapter Compliance Mode `m` (as after a Retrain entry with that Adapter Compliance Control).
    pub fn assume_acm(&mut self, i: usize, m: u8) {
        self.s[i].acm = m;
    }

    /// The tick the checker stands at (125 ps ticks since its first `tick`).
    pub fn now(&self) -> u64 {
        self.t
    }

    /// Test hook: arm the Per Lane ID window of module `i`.
    pub fn arm_id(&mut self, i: usize) {
        self.s[i].lfsr_armed_id = true;
        self.s[i].id = Win::default();
    }

    /// The Advanced Package repair flow (UC-CR1 .. UC-CR7): module `i` sent `m`.
    fn ck_msg(&mut self, i: usize, m: &'static Msg, info: u16) {
        let j = 1 - i;
        if m.is_resp() {
            self.s[j].ck.resp(m.name, info);
        } else {
            self.s[j].ck.partner_applied(m.name, info);
        }
        if m.is_req() || m.name == "TRAINERROR Entry req" {
            let found = self.s[i].ck.send(m.name, info);
            for (r, text) in found {
                self.report(r, format!("module {i}: {text}"));
            }
        }
    }

    fn msg(&mut self, i: usize, m: &'static Msg, info: u16, data: u64, t: u64) {
        let j = 1 - i;
        self.pm_msg(i, m, t);
        self.rlt_msg(i, m);
        self.ld_msg(i, m, t);
        self.comp_msg(i, m);
        if self.g.adv() {
            self.ck_msg(i, m, info);
        }
        match m.name {
            "SBINIT out of Reset" if self.g.adv() => self.oor_seen(i, info),
            "MBINIT.PARAM configuration req" => self.s[i].sfes_req = data >> 14 & 1 != 0,
            "MBINIT.PARAM configuration resp" => {
                // 4.5.3.3.1.1: SFES is set in the response when the request had it and this module advertised it in its own request
                self.s[i].sfes_resp = data >> 14 & 1 != 0;
            }
            "MBINIT.PARAM SBFE req" => {
                self.s[i].mtp_req = data & 1 != 0;
                if !(self.s[j].sfes_resp && self.s[i].sfes_req) {
                    self.report(Rule::SfesNeg, format!("module {i}: {{MBINIT.PARAM SBFE req}} although SFES was not negotiated"));
                }
            }
            "MBINIT.PARAM SBFE resp" => {
                let mtp = data & 1 != 0;
                if mtp && !self.s[j].mtp_req {
                    self.report(Rule::MtpBit, format!("module {i}: SBFE resp with the MTP bit set, the request had it clear"));
                }
                // the partner's transmit direction is negotiated when its request had MTP and this response has it
                self.s[j].sb_tx_ok = mtp && self.s[j].mtp_req;
            }
            _ => {}
        }
        if m.name == "PHYRETRAIN.retrain start resp"
            && let (Some(mine), Some(peer)) = (self.s[i].rt_req, self.s[j].rt_req)
        {
            // 4.5.3.7.1 step 5: the response carries the encoding resolved from the two requests (Tables 4-10 .. 4-12)
            let want = crate::phy::resolve_retrain(mine, peer);
            if (info & 7) as u8 != want {
                self.report(Rule::RtResolve, format!("module {i}: {{PHYRETRAIN.retrain start resp}} with encoding {:03b}, requests {mine:03b} / {peer:03b} resolve to {want:03b}", info & 7));
            }
        }
        if m.is_resp() {
            let pos = self.s[j].out.iter().position(|o| o.m.resp_of_req().map(|r| r.name) == Some(m.name) || (m.name == "LinkMgmt.RDI.Rsp.PMNAK" && o.m.name.starts_with("LinkMgmt.RDI.Req.L")) || (m.name == "LinkMgmt.Adapter0.Rsp.PMNAK" && o.m.name.starts_with("LinkMgmt.Adapter0.Req.L")) || (o.m.name == "ParityFeature.Req" && matches!(m.name, "ParityFeature.Ack" | "ParityFeature.Nak")));
            match pos {
                Some(p) => {
                    let o = self.s[j].out.remove(p);
                    self.s[j].last_resp = t;
                    self.resp_seen(i, o.m, data);
                }
                None => {
                    // a request abandoned at a state change may still be answered (4.5.3.4.12)
                    let limit = limu("timeout_ms", 8) * self.ms * 3 / 2;
                    let ab = self.s[j].abandoned.iter().position(|(n, ta)| (msg_resp(n) == Some(m.name) || (*n == "ParityFeature.Req" && m.name == "ParityFeature.Nak")) && t - ta <= limit);
                    match ab {
                        Some(p) => {
                            self.s[j].abandoned.remove(p);
                        }
                        // an injected response of a module in Adapter Compliance Mode may answer nothing the partner asked (CP4 judges it)
                        None if self.s[i].acm == 2 && m.name.starts_with("LinkMgmt.Adapter") => {}
                        None => self.report(Rule::SbOrphan, format!("module {i}: `{}` without request", m.name)),
                    }
                }
            }
            if m.name == "TRAINERROR Entry resp" {
                self.s[j].te_hs = true;
                self.s[i].te_hs = true;
            }
            return;
        }
        if m.name.starts_with("LinkMgmt.Adapter1.") && !self.mux_on(i) {
            self.report(Rule::StackMsg, format!("module {i}: `{}` although Stack 1 is not enabled", m.name));
        }
        match m.name {
            "AdvCap.CXL" => {
                self.s[i].cxl_adv = Some(data);
                if !(self.s[0].fin_adapter_sent || self.s[1].fin_adapter_sent) {
                    self.report(Rule::CxlOrder, format!("module {i}: {{AdvCap.CXL}} before {{FinCap.Adapter}}"));
                }
            }
            "FinCap.CXL" => {
                let dp = self.s[i].adv.is_some_and(|a| a & d2d::ADV_DP != 0);
                if !dp || !(self.s[0].cxl_adv.is_some() && self.s[1].cxl_adv.is_some()) {
                    self.report(Rule::CxlOrder, format!("module {i}: {{FinCap.CXL}} from a module that is not the Downstream Port or before both {{AdvCap.CXL}}"));
                }
                if let (Some(a0), Some(a1)) = (self.s[0].cxl_adv, self.s[1].cxl_adv) {
                    let want = (a0 & a1) & (d2d::CXL_IO | d2d::CXL_MEM | d2d::CXL_CACHE | d2d::CXL_68B_VH);
                    if data != want {
                        self.report(Rule::CxlFin, format!("module {i}: {{FinCap.CXL}} {data:05x}, expected {want:05x} for {a0:05x} / {a1:05x}"));
                    }
                }
                self.cxl_fin = Some(data);
            }
            "AdvCap.Adapter" => {
                if let Some(lc) = self.s[i].lc
                    && data & (0x1f << 23) & !(u64::from(lc >> 13 & 0x1f) << 23) != 0
                {
                    self.report(Rule::RgLink, format!("module {i}: {{AdvCap.Adapter}} {data:x} advertises a flit format whose enable bit of the Link Control register ({lc:08x}) is clear"));
                }
                self.s[i].adv = Some(data);
                self.s[i].adv_t = t;
                let cxl_caps = data & (d2d::ADV_CXL256 | d2d::ADV_68B) != 0 && data & (d2d::ADV_STREAM | d2d::ADV_PCIE) == 0;
                // the Upstream Port begins its packet (64 UI of 10 ticks, started `t - 635` ticks ago) only after the Downstream Port's {AdvCap.Adapter} arrived
                if cxl_caps && data & d2d::ADV_UP != 0 && (self.s[1 - i].adv.is_none() || t.saturating_sub(635) < self.s[1 - i].adv_t) {
                    self.report(Rule::CxlOrder, format!("module {i}: Upstream Port {{AdvCap.Adapter}} before the Downstream Port's"));
                }
                if let (Some(a0), Some(a1)) = (self.s[0].adv, self.s[1].adv) {
                    let f = d2d::resolve(a0, a1);
                    if d2d::fmt_of(f) == 0 && f & (d2d::ADV_CXL256 | d2d::ADV_68B) == 0 {
                        // 3.2.1.2, 9.5.3.2: no valid protocol or Flit Format: the parameter exchange does not complete and times out (UC-AD19)
                        self.s[0].nf_t = Some(t);
                        self.s[1].nf_t = Some(t);
                    }
                    if f & d2d::ADV_STREAM != 0 {
                        // Streaming: no FinCap is exchanged, the format follows from the two AdvCaps (Table 3-10)
                        self.s[0].fin = Some(f);
                        self.s[1].fin = Some(f);
                    }
                }
            }
            "FinCap.Adapter" => {
                self.s[i].fin = Some(data);
                if self.is_cxl(i) {
                    // CXL: only the Downstream Port sends {FinCap.Adapter}, it holds for both modules
                    self.s[1 - i].fin = Some(data);
                }
                self.s[i].fin_adapter_sent = true;
                if self.s[i].adv.is_some_and(|a| a & d2d::ADV_UP != 0) {
                    self.report(Rule::CxlOrder, format!("module {i}: {{FinCap.Adapter}} from the Upstream Port"));
                }
                if let (Some(a0), Some(a1)) = (self.s[0].adv, self.s[1].adv) {
                    let f = d2d::resolve(a0, a1);
                    if f & d2d::ADV_STREAM != 0 {
                        self.report(Rule::AdParam, format!("module {i}: FinCap {data:08x} sent although Streaming was negotiated (AdvCap {a0:08x} / {a1:08x})"));
                    } else if data != f {
                        self.report(Rule::AdParam, format!("module {i}: FinCap {data:08x} for AdvCap {a0:08x} / {a1:08x}"));
                    }
                }
            }
            _ => {}
        }
        if !m.is_req() {
            return;
        }
        // the state the module was in when it began to send the packet (a packet takes 64 UI = 640 ticks)
        let start = t.saturating_sub(635);
        let st = if start + 10 < self.s[i].st_t0 { self.s[i].prev_st } else { self.s[i].st };
        let ok = match msg::owner_state(m.name) {
            Some(o) => o == st,
            None if msg::is_d2c(m) => st == S_MBINIT_REPAIRMB || (0x30..=0x3C).contains(&st),
            None if m.name.starts_with("LinkMgmt.RDI") => matches!(st, S_LINKINIT | S_ACTIVE | S_L1 | S_L2 | S_PHYRETRAIN),
            None if m.name.starts_with("PHYRETRAIN") => st == S_PHYRETRAIN,
            None if m.name == "TRAINERROR Entry req" => !matches!(st, S_RESET | S_SBINIT),
            None => true,
        };
        if !ok {
            self.report(Rule::LtOwner, format!("module {i}: `{}` in {}", m.name, state_name(st)));
        }
        let training = |n: &str| PROGRAM.iter().any(|p| p.req == n) || n.starts_with("SBINIT done");
        if training(m.name)
            && let Some(o) = self.s[i].out.iter().find(|o| training(o.m.name))
        {
            let n = o.m.name;
            self.report(Rule::LtOrder, format!("module {i}: `{}` sent while `{n}` is unanswered", m.name));
        } else if training(m.name) && start + 30 < self.s[i].last_resp {
            self.report(Rule::LtOrder, format!("module {i}: `{}` begun before the response of the previous request arrived", m.name));
        }
        match m.name {
            "TRAINERROR Entry req" => self.s[i].te_req_t = Some(t),
            "PHYRETRAIN.retrain start req" => self.s[i].rt_req = Some((info & 7) as u8),
            "MBINIT.PARAM configuration req" => {
                self.s[i].req_rate = (data & 0xf) as u8;
                self.s[i].req_cont = data >> 9 & 1 != 0;
            }
            "MBINIT.REPAIRCLK init req" => {
                self.s[i].clk_bursts = 0;
                self.s[i].clk_edges = 0;
            }
            "MBINIT.REPAIRVAL init req" => self.s[i].val_frames = 0,
            "MBINIT.REPAIRCLK result req" if !self.g.adv() => {
                let n = self.s[i].clk_bursts;
                if n != lim_ui("iter", 128) {
                    self.report(Rule::TrClock, format!("module {i}: {n} clock repair iterations"));
                }
            }
            "MBINIT.REPAIRVAL result req" if !self.g.adv() => {
                let n = self.s[i].val_frames;
                if n != lim_ui("iter", 128) {
                    self.report(Rule::TrValid, format!("module {i}: {n} VALTRAIN iterations"));
                }
            }
            "MBINIT.REVERSALMB result req" | "Tx Init D to C results req" => self.end_window(i, m.name),
            "MBINIT.REPAIRMB Apply repair req" | "MBTRAIN.REPAIR Apply repair req" => {
                let mut bad = Vec::new();
                for k in 0..4 {
                    let a = ((data >> (8 * k)) & 0xff) as usize;
                    if a != 0xff && a != 0xf0 && !(a == 0 && k > 0) && !(k == 2 && a < 0x20) {
                        bad.push(a);
                    }
                }
                if m.name == "MBINIT.REPAIRMB Apply repair req" {
                    // 4.5.3.3.6 (REPAIRMB step 4): the repair names the Transmitter lanes whose Receiver lanes failed, the lower of a group in TRD_P[0] / [2], the upper in TRD_P[1] / [3]
                    let n = self.g.n;
                    let rev = self.s[i].orient.unwrap_or(false);
                    let failed: Vec<usize> = (0..n).filter(|q| self.s[i].res_fail.is_some_and(|f| f >> q & 1 != 0)).map(|q| if rev { n - 1 - q } else { q }).collect();
                    let repairable = (0..n / 32).all(|gi| failed.iter().filter(|&&x| x / 32 == gi).count() <= 2);
                    let mut want = failed;
                    want.sort_unstable();
                    let mut got = bad.clone();
                    got.sort_unstable();
                    if self.g.adv() && repairable && self.s[i].res_fail.is_some() && want != got {
                        self.report(Rule::LnApply, format!("module {i}: {{MBINIT.REPAIRMB Apply repair req}} names Transmitter lanes {got:?}, the failed Receiver lanes of the partner's results are {want:?}"));
                    }
                    self.s[i].rmb_apply = Some(self.s[i].rmb_ids);
                }
                self.s[i].bad = bad;
                if self.g.adv() {
                    // the lanes of the data tests and of ACTIVE follow the repair from now on (a late repair of MBTRAIN.REPAIR has no Per Lane ID window to learn it from)
                    let mut map = LaneMap::new(self.g);
                    map.reversed = self.s[i].orient.unwrap_or(false);
                    map.bad = self.s[i].bad.clone();
                    let tl = map.tx_logical();
                    self.s[i].map_logical = tl;
                }
            }
            "MBINIT.REPAIRMB end req" => {
                // step 6: an applied repair is checked by repeating the test (a new Per Lane ID window) before the substate ends
                if self.s[i].rmb_apply.take().is_some_and(|c| c == self.s[i].rmb_ids) {
                    self.report(Rule::LnRetest, format!("module {i}: {{MBINIT.REPAIRMB end req}} after an Apply repair without a repeated test"));
                }
            }
            "MBINIT.REPAIRMB apply degrade req" | "MBTRAIN.REPAIR Apply degrade req" => {
                self.s[i].code = (info & 7) as u8;
                if info & 7 != u16::from(lane::LM_ALL16) {
                    self.degrades += 1;
                }
            }
            _ => {}
        }
        if m.resp_of_req().is_some() {
            self.s[i].out.push(Outst { m, t });
        }
    }

    /// Module `i` answered request `req` of module `j`.
    fn resp_seen(&mut self, i: usize, req: &'static Msg, data: u64) {
        let j = 1 - i;
        match req.name {
            "MBINIT.PARAM configuration req" => self.s[i].resp_rate = Some(((data & 0xf) as u8, data >> 9 & 1 != 0)),
            "MBTRAIN.SPEEDIDLE done req" => self.s[j].rate = self.neg_rate,
            "Tx Init D to C results req" if self.s[j].st == S_MBINIT_REPAIRMB && self.g.adv() => {
                let n = self.g.n;
                self.s[j].res_fail = Some(!data & if n >= 64 { u64::MAX } else { (1u64 << n) - 1 });
            }
            "LFSR_clear_error req" => {
                let sj = self.s[j].st;
                if sj == S_MBINIT_REPAIRMB {
                    self.arm_id(j);
                } else if (0x30..=0x3C).contains(&sj) {
                    let s = &mut self.s[j];
                    s.lfsr = (0..68).map(Lfsr::seeded).collect();
                    s.lfsr_armed_lf = true;
                    s.lf = Win::default();
                }
            }
            "MBINIT.REVERSALMB clear error req" => self.arm_id(j),
            "MBTRAIN.LINKSPEED exit to repair req" | "MBTRAIN.LINKSPEED exit to speed degrade req" => {
                self.s[j].exit_hs = true;
                self.s[i].exit_hs = true;
            }
            _ => {}
        }
        if state_final(self.s[j].st) == Some(req.name) {
            self.s[j].got_final = true;
            if self.s[i].st == self.s[j].st {
                self.s[i].sent_final = true;
            }
        }
        if state_final(self.s[i].st) == Some(req.name) && self.s[i].st == self.s[j].st {
            self.s[i].sent_final = true;
        }
    }


    // ---- mainband -------------------------------------------------------------------------------------------------------------------

    fn mainband(&mut self, i: usize, d_phys: &Dir) {
        // the pins as the logical lanes of the repaired Transmitter (4.3.4, 4.3.7)
        let dl = self.s[i].ck.unmap_dir(d_phys);
        let d = &dl;
        let t = self.t;
        let g = self.g;
        let u = self.ui_ticks(i);
        let st = self.s[i].st;
        let age = t - self.s[i].st_t0;
        let mask = g.mask();
        let mut vs: Vec<(Rule, String)> = Vec::new();
        // unknown values
        let xs = d.data.x_in(mask);
        let singles = [d.vld, d.rdvld, d.ckp, d.ckn, d.trk, d.rdck];
        if xs != 0 || singles.contains(&Level::X) {
            vs.push((Rule::PnX, format!("module {i}: unknown mainband pin (data lanes {xs:x})")));
        }
        // tri-state states
        if tri_state(st) && age > 8 {
            let zl = d.data.z_in(mask);
            let all_z = zl == mask && singles.iter().all(|l| *l == Level::Z);
            if !all_z {
                vs.push((Rule::PnTri, format!("module {i}: mainband Transmitter driven in {}", state_name(st))));
            }
        }
        if track_low_state(st) && st != S_ACTIVE && age > 8 && d.trk != Level::Lo {
            vs.push((Rule::PnTrack, format!("module {i}: track {:?} in {}", d.trk, state_name(st))));
        }
        if st == S_ACTIVE && age > 8 {
            // Runtime Recalibration (4.6): the pattern while an iteration runs, else the level the iterations alternate to (low until the first one)
            let s = &self.s[i];
            if s.rc {
                if s.rc_stop.is_none_or(|ts| t + 4 < ts) && t > s.rc_t + RC_GRACE_TICKS && d.trk.known() && d.ckp.known() && d.trk != d.ckp {
                    vs.push((Rule::RecalTrack, format!("module {i}: Track {:?} while the forwarded clock is {:?} during a Runtime Recalibration iteration", d.trk, d.ckp)));
                }
            } else if t > s.rc_t + 8 {
                let want = if s.rc_served % 2 == 1 { Level::Hi } else { Level::Lo };
                if d.trk != want {
                    let r = if s.rc_served == 0 { Rule::PnTrack } else { Rule::RecalIdle };
                    vs.push((r, format!("module {i}: Track {:?} in ACTIVE after {} iterations, expected {:?}", d.trk, s.rc_served, want)));
                }
            }
        }
        // an Advanced Package module sends the clock repair pattern on one pin at a time (UC-CR1 judges it): no forwarded clock edges to follow
        let adv_rounds = g.adv() && st == S_MBINIT_REPAIRCLK;
        let raw_edge = d.ckp.known() && self.s[i].ckp_prev.known() && d.ckp != self.s[i].ckp_prev && !adv_rounds;
        // the falling edge of a restart from a clock parked high is the start of the differential-low preamble, not a sampling edge
        let edge = raw_edge && !(self.s[i].gated && self.s[i].ckp_prev == Level::Hi && d.ckp == Level::Lo && !clock_pattern_state_of(st));
        let clock_pattern_state = st == S_MBINIT_REPAIRCLK && !adv_rounds;
        let diff_low = d.ckp == Level::Lo && d.ckn == Level::Hi;
        {
            let s = &mut self.s[i];
            s.diff_low_run = if diff_low { s.diff_low_run + 1 } else { 0 };
            // data to clock: known values change only at a clock edge
            if st >= S_MBINIT_REVERSALMB && !tri_state(st) && !edge {
                let both = !d.data.u & !s.data_prev.u & mask;
                if (d.data.v ^ s.data_prev.v) & both != 0 {
                    vs.push((Rule::MbDataClock, format!("module {i}: data lanes changed without a clock edge")));
                }
            }
            s.data_prev = d.data;
        }
        if edge {
            let s = &mut self.s[i];
            let quiet = t - s.last_edge;
            if !clock_pattern_state && d.ckn.known() && d.ckn == d.ckp {
                vs.push((Rule::MbClkDiff, format!("module {i}: CKP and CKN equal")));
            }
            if s.gated {
                if clock_pattern_state && s.clk_bursts > 0 && quiet < limu("clk_quiet_ui", 16) * u {
                    vs.push((Rule::TrClock, format!("module {i}: clock repair pattern quiet for {quiet} ticks")));
                }
            } else if quiet != u && quiet <= 2 * u + 2 {
                vs.push((Rule::MbUi, format!("module {i}: clock edge after {quiet} ticks, UI is {u}")));
            }
            s.gated = false;
            s.last_edge = t;
            s.clk_edges += 1;
        }
        // gating event: the clock stopped
        let quiet_now = t - self.s[i].last_edge;
        if !adv_rounds && !self.s[i].gated && quiet_now == 4 * u && self.s[i].last_edge > 0 {
            self.s[i].gated = true;
            let parked = d.ckp.is_hi();
            if clock_pattern_state {
                let n = self.s[i].clk_edges;
                if n == lim_ui("clk_burst_edges", 32) {
                    self.s[i].clk_bursts += 1;
                } else {
                    vs.push((Rule::TrClock, format!("module {i}: clock repair burst of {n} edges")));
                }
                self.s[i].clk_edges = 0;
            } else {
                if self.s[i].seen_frame && !self.cont && self.s[i].edges_after_frame < lim_ui("postamble_ui", 16) {
                    vs.push((Rule::MbPostamble, format!("module {i}: clock gated {} UI after the last frame", self.s[i].edges_after_frame)));
                }
                self.s[i].seen_frame = false;
                self.s[i].edges_after_frame = 0;
                self.s[i].clk_edges = 0;
                if is_training_clock_state(st) && !diff_low {
                    vs.push((Rule::PnClock, format!("module {i}: gated clock parked at {:?}/{:?} in {}", d.ckp, d.ckn, state_name(st))));
                }
                if st == S_ACTIVE && !self.cont {
                    if self.s[i].park == Some(parked) {
                        vs.push((Rule::MbPark, format!("module {i}: clock parked at the same level twice")));
                    }
                    self.s[i].park = Some(parked);
                }
                let free = self.cont && (S_MBTRAIN_RXCLKCAL..=S_MBTRAIN_LINKSPEED).contains(&st) || self.cont && matches!(st, S_LINKINIT | S_ACTIVE);
                if free && age > 256 {
                    vs.push((Rule::MbContinuous, format!("module {i}: clock gated in {} with continuous mode", state_name(st))));
                }
            }
        }
        if self.cont && self.s[i].gated && age == 256 && ((S_MBTRAIN_RXCLKCAL..=S_MBTRAIN_LINKSPEED).contains(&st) || matches!(st, S_LINKINIT | S_ACTIVE)) {
            vs.push((Rule::MbContinuous, format!("module {i}: clock not running 256 ticks into {}", state_name(st))));
        }
        // frames and lane windows, at each clock edge
        if edge {
            self.frame_ui(i, d, &mut vs);
        }
        for (r, m) in vs {
            self.report(r, m);
        }
        let add = std::mem::take(&mut self.s[i].rlt_log_pending);
        if add != 0 {
            // module `i` sent a parity byte that is not the parity of its data: its partner's Receiver logs it (UC-RL3)
            self.s[1 - i].rlt_log |= add;
            self.s[1 - i].rlt_ce = true;
        }
        self.s[i].ckp_prev = d.ckp;
    }

    /// The functional lanes of the Transmitter of module `i` after a width degrade: its own lane map code, or the partner's when its own is all lanes (the link runs at the width of
    /// the degraded direction, `Phy::degrade_decide`).
    fn tx_code(&self, i: usize) -> u8 {
        if self.s[i].code != lane::LM_ALL16 { self.s[i].code } else { self.s[1 - i].code }
    }

    fn frame_ui(&mut self, i: usize, d: &Dir, vs: &mut Vec<(Rule, String)>) {
        let tcode = self.tx_code(i);
        let t = self.t;
        let g = self.g;
        let u = self.ui_ticks(i);
        let st = self.s[i].st;
        let v = d.vld;
        let cont = self.cont;
        let s = &mut self.s[i];
        let mut in_frame = false;
        let mut fpos = 0u32;
        let mut fpos_start = false;
        match s.frame {
            None => {
                if v == Level::Hi {
                    if st == S_ACTIVE {
                        match s.first_frame_t {
                            None => s.first_frame_t = Some(t),
                            Some(f0) => {
                                if (t - f0) % (lim_ui("frame_ui", 8) as u64 * u) != 0 {
                                    vs.push((Rule::MbValid, format!("module {i}: frame starts {} ticks after the first one", t - f0)));
                                }
                            }
                        }
                    }
                    s.frame = Some(0);
                    s.seen_frame = true;
                    in_frame = true;
                    fpos_start = true;
                } else {
                    s.edges_after_frame += 1;
                    if !cont && !s.rc && s.seen_frame && s.edges_after_frame == lim_ui("postamble_ui", 16) + 9 && st != S_MBINIT_REPAIRCLK {
                        vs.push((Rule::MbStrobe, format!("module {i}: clock keeps toggling {} UI after the last frame in strobe mode", s.edges_after_frame)));
                    }
                }
            }
            Some(k) => {
                let k1 = k + 1;
                fpos = k1;
                in_frame = true;
                let want = k1 < lim_ui("frame_high_ui", 4);
                if v.known() && v.is_hi() != want {
                    vs.push((Rule::MbValid, format!("module {i}: Valid {:?} at UI {k1} of a frame", v)));
                }
                if k1 >= lim_ui("frame_ui", 8) - 1 {
                    s.frame = None;
                    s.edges_after_frame = 0;
                    self.frames += 1;
                    if st == S_MBINIT_REPAIRVAL {
                        s.val_frames += 1;
                    }
                } else {
                    s.frame = Some(k1);
                }
            }
        }
        let _ = fpos;
        if st == S_MBINIT_REPAIRVAL && in_frame && d.data.known_in(g.mask()) & d.data.val() != 0 {
            vs.push((Rule::TrValid, format!("module {i}: data lanes not low during VALTRAIN")));
        }
        // a pause in the middle of a 68B data stream (3.3.2.1: lp_valid is not de-asserted before the PDS token and its padding are through)
        if st == S_ACTIVE && self.flit_mode && s.frame.is_none() && s.r2.mid_stream() && d2d::fmt_of(s.fin.unwrap_or(0)) == 2 && s.edges_after_frame == lim_ui("f2_idle_ui", 16) {
            vs.push((Rule::PdsIdle, format!("module {i}: no data for {} UI in the middle of a 68B stream", s.edges_after_frame)));
        }
        if !in_frame {
            return;
        }
        // lane windows
        let n = g.lanes();
        if s.lfsr_armed_id && (st == S_MBINIT_REVERSALMB || st == S_MBINIT_REPAIRMB) {
            if !s.id.on {
                s.id = Win { on: true, uis: 0, cur: vec![0; n], first: vec![None; n], zlane: vec![false; n], bad_iter: false };
            }
            let w = &mut s.id;
            let pos = w.uis % 16;
            for p in 0..n {
                match d.data.bit(p) {
                    Level::Hi => w.cur[p] |= 1 << pos,
                    Level::Lo => {}
                    _ => w.zlane[p] = true,
                }
            }
            w.uis += 1;
            if w.uis % 16 == 0 {
                for p in 0..n {
                    if w.zlane[p] {
                        w.cur[p] = 0;
                        continue;
                    }
                    let c = w.cur[p];
                    match w.first[p] {
                        None => {
                            if c & 0xf != 0xa || c >> 12 != 0xa || ((c >> 4) & 0xff) as usize >= 68 || (((c >> 4) & 0xff) as usize >= g.n && ((c >> 4) & 0xff) < 64) {
                                w.bad_iter = true;
                            }
                            w.first[p] = Some(c);
                        }
                        Some(f) => {
                            if f != c {
                                w.bad_iter = true;
                            }
                        }
                    }
                    w.cur[p] = 0;
                }
            }
        }
        if s.lfsr_armed_lf && (0x30..=0x3C).contains(&st) {
            if !s.lf.on {
                s.lf = Win { on: true, uis: 0, cur: Vec::new(), first: Vec::new(), zlane: vec![false; n], bad_iter: false };
            }
            if s.lf.uis == 0 {
                // the functional set at the start of the window: a Standard Package Transmitter that took a width degrade (in MBINIT.REPAIRMB or in MBTRAIN.REPAIR, so also one
                // that no Per Lane ID window followed) keeps the lanes outside it tri-stated (UCIe 4.0 4.3.7, 4.5.3.3.6, Table 4-9); `tri_exp[p]` = lane p must stay tri-stated
                if !g.adv() && tcode != lane::LM_ALL16 {
                    let mut m = LaneMap::new(g);
                    m.reversed = s.orient.unwrap_or(false);
                    let func: Vec<usize> = lane::std_map_lanes(tcode).map(|(f, c)| (f..f + c).filter(|l| *l < g.n).collect()).unwrap_or_else(|| (0..g.n).collect());
                    let tl = m.tx_logical();
                    for p in 0..n {
                        let off = !tl[p].is_some_and(|l| func.contains(&l));
                        s.tri_exp[p] = off;
                        if off {
                            s.map_logical[p] = None;
                        }
                    }
                } else {
                    s.tri_exp = vec![false; n];
                }
            }
            let tl: Vec<Option<usize>> = s.map_logical.clone();
            for p in 0..n {
                let b = d.data.bit(p);
                if s.tri_exp[p] && b != Level::Z {
                    vs.push((Rule::LnDegrade, format!("module {i}: lane {p} outside the functional set (lane map code {:03b}) is driven in an LFSR pattern test", tcode)));
                    s.tri_exp[p] = false;
                }
                let Some(l) = tl[p] else { continue };
                if !b.known() {
                    continue;
                }
                let exp = s.lfsr[l].scramble(false);
                if exp != b.is_hi() {
                    s.lf.bad_iter = true;
                }
            }
            s.lf.uis += 1;
        }
        // the Transmitter of a module that entered PHYRETRAIN from ACTIVE finishes the blocks it has queued; the partner (still ACTIVE) receives them whole, so they are decoded here too
        // (the partial flit is dropped at LINKINIT)
        if (st == S_ACTIVE || st == S_PHYRETRAIN && s.prev_st == S_ACTIVE) && self.flit_mode {
            let kpos = if fpos_start { 0 } else { fpos };
            let func: Vec<usize> = match lane::std_map_lanes(tcode) {
                Some((f, c)) if !g.adv() => (f..f + c).filter(|l| *l < g.n).collect(),
                _ => (0..g.n).collect(),
            };
            if kpos == 0 {
                s.act_byte = vec![0; n];
            }
            for p in 0..n {
                let Some(l) = s.map_logical[p] else {
                    if s.tri_exp[p] && d.data.bit(p) != Level::Z {
                        vs.push((Rule::LnDegrade, format!("module {i}: lane {p} outside the functional set (lane map code {:03b}) is driven in ACTIVE", tcode)));
                        s.tri_exp[p] = false;
                    }
                    continue;
                };
                let b = d.data.bit(p);
                if !b.known() {
                    continue;
                }
                let plain = s.act_lfsr[l].scramble(b.is_hi());
                if let Some(bi) = func.iter().position(|x| *x == l) {
                    s.act_byte[bi] |= u8::from(plain) << kpos;
                }
            }
            if kpos == 7 {
                let mut chunk: Vec<u8> = s.act_byte.iter().take(func.len()).copied().collect();
                // Runtime Link Testing (3.9): when the Transmitter inserts parity the checker takes the parity chunks out of the stream and judges them (UC-RL1)
                rlt_filter(s, i, &mut chunk, vs);
                let fmt = d2d::fmt_of(s.fin.unwrap_or(d2d::FIN_STD_END));
                match fmt {
                    1 => {
                        let mut raw_done = 0;
                        s.raw_buf.extend_from_slice(&chunk);
                        while s.raw_buf.len() >= 64 {
                            let k = s.raw_n;
                            let w: Vec<u8> = s.raw_buf.drain(..64).collect();
                            s.raw_n += 1;
                            raw_done += 1;
                            if (0..64).any(|j| w[j] != d2d::raw_byte(k, j)) {
                                vs.push((Rule::RawData, format!("module {i}: Raw word {k} differs from the Protocol Layer's bytes")));
                            }
                        }
                        self.raw_words += raw_done;
                    }
                    2 => {
                        s.r2.push(&chunk);
                        self.f2_stream(i);
                    }
                    _ => {
                        s.chunks.extend_from_slice(&chunk);
                        if s.chunks.len() >= FLIT {
                            let mut f = [0u8; FLIT];
                            f.copy_from_slice(&s.chunks[..FLIT]);
                            s.chunks.drain(..FLIT);
                            self.flits += 1;
                            self.flit(i, &f);
                        }
                    }
                }
            }
        }
    }

    /// Events of the Format 2 byte stream of module `i`.
    fn f2_stream(&mut self, i: usize) {
        loop {
            let s = &mut self.s[i];
            let next_new = if s.last_new == 0 { 1 } else { d2d::next_seq(s.last_new) };
            s.r2.expected = fmt2::pds_seq_field(next_new);
            s.r2.retry = s.fin.is_none_or(|f| f & d2d::ADV_RETRY != 0);
            let off_before = s.r2.off;
            let Some(ev) = s.r2.next_event() else { break };
            match ev {
                Ev2::Flit(f) => {
                    let off_flit = (off_before) % 256;
                    self.flits += 1;
                    self.f2_flits += 1;
                    self.flit2(i, &f, off_flit);
                }
                Ev2::Pds { hdr, body, .. } => {
                    self.pds_tokens += 1;
                    self.s[i].pay_since_pds = false;
                    let (b0, b1) = (hdr[0], hdr[1]);
                    let seq = (b0 & 0xf) << 4 | (b1 & 0xf);
                    if self.nr(i) {
                        // Table 3-2: a PDS Flit Header without Retry drives byte 0 bit 4 and byte 1 bit 7; the other bits are reserved
                        if b0 & 0xf != 0 || b1 & 0x7f != 0 {
                            self.report(Rule::NrHdr, format!("module {i}: PDS Flit Header {b0:02x}{b1:02x} without Retry"));
                        }
                    } else {
                        if b0 & 0x10 == 0 || b1 & 0xc0 != 0xc0 {
                            self.report(Rule::PdsHdr, format!("module {i}: PDS Flit Header {b0:02x}{b1:02x}"));
                        }
                        if b1 & 0x30 != 0 || seq != fmt2::pds_seq_field(next_new) {
                            self.report(Rule::PdsSeq, format!("module {i}: PDS sequence field {seq:02x}, expected {:02x}", fmt2::pds_seq_field(next_new)));
                        }
                    }
                    match body {
                        PdsBody::Short => self.report(Rule::PdsLen, format!("module {i}: data resumes inside the PDS token")),
                        PdsBody::NonZero => self.report(Rule::PdsZero, format!("module {i}: nonzero byte in a PDS token")),
                        PdsBody::Zero => {}
                    }
                }
            }
        }
    }

    /// A flit of module `i` (descrambled from its pins in ACTIVE).
    /// The negotiated capabilities: the resolution of the two {AdvCap.Adapter} (a wrong {FinCap.Adapter} is UC-AD7 and does not change what the Link negotiated), else the
    /// {FinCap.Adapter} one of the modules sent.
    fn caps(&self, i: usize) -> Option<u64> {
        match (self.s[0].adv, self.s[1].adv) {
            (Some(a0), Some(a1)) => Some(d2d::resolve(a0, a1)),
            _ => self.s[i].fin.or(self.s[1 - i].fin),
        }
    }

    /// Retry was not negotiated for a flit format (2 .. 6): the flits have the headers of Tables 3-2 / 3-4 and the sequence numbers are implicit.
    fn nr(&self, i: usize) -> bool {
        self.caps(i).is_some_and(|c| {
            let f = d2d::fmt_of(c);
            f >= 2 && c & d2d::ADV_RETRY == 0
        })
    }

    /// The implicit sequence number of the next new protocol flit of module `i` (the count of its protocol flits so far, wrapping 255 -> 1).
    fn next_new(&self, i: usize) -> u8 {
        if self.s[i].last_new == 0 { 1 } else { d2d::next_seq(self.s[i].last_new) }
    }

    fn flit(&mut self, i: usize, f: &[u8; FLIT]) {
        let fin = self.s[i].fin.or(self.s[1 - i].fin).unwrap_or(0);
        let cxl = self.is_cxl(i);
        let mg_on = self.mgmt_main(i);
        let lay = self.caps(i).and_then(|c| flit256::layout(d2d::fmt_of(c), Class::Stream)).unwrap_or_else(|| flit256::layout(3, Class::Stream).expect("Format 3"));
        let (b0, b1) = lay.header(f);
        let mut h = Hdr { pid: b0 >> 6, stack: b0 & 0x20 != 0, dlp_kind: b0 & 0x10 != 0, ftype: b1 >> 6, an: (b1 >> 4) & 3, seq: (b0 & 0xf) << 4 | (b1 & 0xf) };
        if self.nr(i) {
            // Table 3-4: byte 0 bits 3:0 and byte 1 bits 5:0 are reserved (no Ack / Nak and sequence number fields)
            if b0 & 0xf != 0 || b1 & 0x3f != 0 {
                self.report(Rule::NrHdr, format!("module {i}: Format {} flit header {b0:02x}{b1:02x} without Retry", lay.fmt));
            }
            (h.an, h.seq) = (d2d::AN_EXPLICIT, if h.is_nop() { 0 } else { self.next_new(i) });
        }
        // CXL.io flits have the DLP bytes (Figures 3-18, 3-20, 3-23): the class of the flit follows from its protocol identifier
        let lay = if cxl && h.pid == 1 { flit256::layout(lay.fmt, Class::Io).unwrap_or(lay) } else { lay };
        // Management flits (flit type 10b) have their own layout with the CRD bytes
        let lay = if mg_on && h.ftype == d2d::FT_MGMT { flit256::layout(lay.fmt, Class::Mgmt).unwrap_or(lay) } else { lay };
        if !lay.crc_ok(f) && !self.ri_ok(i) && !std::mem::take(&mut self.s[i].line_flit) {
            self.report(Rule::AdCrc, format!("module {i}: Format {} flit CRC", lay.fmt));
        }
        if cxl && !h.is_nop() && h.an == d2d::AN_EXPLICIT && h.ftype == d2d::FT_PAYLOAD {
            if (1..=3).contains(&h.pid) {
                self.cxl_flits[usize::from(h.pid) - 1] += 1;
            }
            if h.pid == 1 && !lay.dlp_ok(f, h.seq) {
                self.report(Rule::CxlDlp, format!("module {i}: CXL.io flit {} with wrong DLP bytes", h.seq));
            }
            if h.pid >= 2 && h.dlp_kind {
                self.report(Rule::CxlDlp, format!("module {i}: Flit Header byte 0 bit 4 set in a CXL.cachemem / ARB/MUX flit"));
            }
        }
        if !lay.rsvd_zero(f) || h.an == 3 || (h.ftype == d2d::FT_TEST && !self.test_ok(i)) || (h.ftype == 3) || (fin & d2d::ADV_STREAM != 0 && h.dlp_kind) {
            self.report(Rule::AdHeader, format!("module {i}: Format {} flit header / reserved bytes {b0:02x}{b1:02x}", lay.fmt));
        }
        if h.ftype == d2d::FT_TEST && self.test_ok(i) {
            self.test_flits += 1;
            if self.s[i].acm == 1 {
                self.report(Rule::CpMode, format!("module {i}: Test flit {} in PHY only Link Training mode", h.seq));
            }
        }
        let pay = lay.payload(f);
        // a replayed Management flit repeats messages the checker has already seen: only the first transmission counts
        let next_new = if self.s[i].last_new == 0 { 1 } else { d2d::next_seq(self.s[i].last_new) };
        if mg_on && h.ftype == d2d::FT_MGMT && h.an == d2d::AN_EXPLICIT && h.seq == next_new {
            self.mg_flit(i, &lay, f);
        }
        self.stack_route(i, h, &pay);
        let zero = pay.iter().all(|b| *b == 0);
        self.flit_common(i, h, zero, None);
    }

    /// Test hook: a write of the harness to a register of the Test/Compliance Register Block of module `i` (nothing the checker could see on the sideband).
    pub fn local_write(&mut self, i: usize, off: u32, val: u32) {
        let flr_before = self.s[i].shadow.read(2, d2d::CI_ACM) >> 2 & 1;
        self.s[i].shadow.write(2, off, val, 0xf);
        if off == d2d::CI_ACM && flr_before == 0 && val >> 2 & 1 != 0 && self.s[i].st != S_TRAINERROR {
            self.s[i].flr_t = Some(self.t);
        }
        if (off == d2d::CI_LSI0 || off == d2d::CI_LSI1) && val & 1 == 0 {
            self.s[i].lsi_sent[usize::from(off == d2d::CI_LSI1)] = 0;
        }
    }

    /// A register of the Test/Compliance Register Block of module `i` as the module sees it: the shadow of the completed writes, then the writes of the partner that are on their way (a
    /// request is effective at the module before its completion is back at the requester, and the module's engines start at once).
    fn cview(&self, i: usize, off: u32) -> u32 {
        let mut v = self.s[i].shadow.read(2, off);
        for (_, op, _, addr, data, be) in &self.s[1 - i].regs {
            if matches!(*op, sb::OP_MEM_WR32) && d2d::reg_target(false, *addr) == Some((2, off)) {
                let mut m = 0u32;
                for b in 0..4 {
                    if be >> b & 1 != 0 {
                        m |= 0xff << (8 * b);
                    }
                }
                v = (v & !m) | (data & m);
            }
        }
        v
    }

    /// The Link State Injection Control register of `stack` of module `i`: (enable, Injection Type, Link Request, Link Response).
    fn lsi_reg(&self, i: usize, st: usize) -> (bool, bool, u16, u16) {
        let r = self.cview(i, if st == 0 { d2d::CI_LSI0 } else { d2d::CI_LSI1 });
        (r & 1 != 0, r >> 1 & 1 != 0, (r >> 2 & 0xf) as u16, (r >> 6 & 0xf) as u16)
    }

    /// Adapter compliance (UC-CP2 .. CP5): messages of module `i` in a compliance mode, and the bookkeeping of the requests the partner's response injection has to answer.
    fn comp_msg(&mut self, i: usize, m: &'static Msg) {
        let n = m.name;
        let stack = if n.starts_with("LinkMgmt.Adapter0.") {
            Some(0)
        } else if n.starts_with("LinkMgmt.Adapter1.") {
            Some(1)
        } else {
            None
        };
        let j = 1 - i;
        if let Some(st) = stack
            && n.contains(".Req.")
            && self.s[j].acm == 2
        {
            let (en, typ, rq, _) = self.lsi_reg(j, st);
            if en && typ && u16::from(m.sub) == rq {
                self.s[j].lsi_due[st] += 1;
            }
        }
        let acm = self.s[i].acm;
        if acm == 0 {
            return;
        }
        if n.starts_with("AdvCap") || n.starts_with("FinCap") {
            self.report(Rule::CpParam, format!("module {i}: `{n}` in Adapter Compliance Mode {acm}"));
            return;
        }
        let Some(st) = stack else { return };
        if acm == 1 {
            self.report(Rule::CpMode, format!("module {i}: `{n}` in PHY only Link Training mode"));
            return;
        }
        let (en, typ, rq, rs) = self.lsi_reg(i, st);
        if n.contains(".Req.") {
            let ok = en && !typ && u16::from(m.sub) == rq && self.s[i].lsi_sent[st] < limu("lsi_requests_per_enable", 1) as u32;
            self.s[i].lsi_sent[st] += 1;
            if !ok {
                self.report(Rule::CpReq, format!("module {i}: `{n}` (enable {en}, type {}, Link Request {rq:x}, requests of this enable so far {})", u8::from(typ), self.s[i].lsi_sent[st] - 1));
            }
        } else {
            let due = self.s[i].lsi_due[st];
            let ok = en && typ && due > 0 && u16::from(m.sub) == rs;
            self.s[i].lsi_due[st] = due.saturating_sub(1);
            if !ok {
                self.report(Rule::CpRsp, format!("module {i}: `{n}` (enable {en}, type {}, Link Response {rs:x}, {due} matching request(s) due)", u8::from(typ)));
            }
        }
    }

    /// Test flits are legal from a module whose Flit Tx Injection Control (9.5.4.4.2) the checker saw enabled with Flit Type 001b / 010b, or whose registers the harness sets itself.
    fn test_ok(&self, i: usize) -> bool {
        let v = self.cview(i, d2d::CI_FLIT_TX);
        self.inj_local[i] || (v & 1 != 0 && matches!(v >> 1 & 7, 1 | 2))
    }

    /// Flit CRC errors are legal from a module with Retry Injection (9.5.4.4.6) enabled (error type nonzero).
    fn ri_ok(&self, i: usize) -> bool {
        let v = self.cview(i, d2d::CI_RETRY);
        self.inj_local[i] || (v & 1 != 0 && (v >> 1 & 7) != 0)
    }

    /// Management Transport negotiated on the mainband: the Management Transport bit of the Adapter capabilities and a 256B flit format (8.2.5.2.3).
    fn mgmt_main(&self, i: usize) -> bool {
        self.caps(i).is_some_and(|c| c & d2d::FIN_MGMT != 0 && matches!(d2d::fmt_of(c), 3..=6))
    }

    /// The Management Port Messages and the Credit Return DWORD of a Management flit of module `i` (valid CRC).
    fn mg_flit(&mut self, i: usize, lay: &flit256::Layout, f: &[u8; FLIT]) {
        self.mg_flits += 1;
        let bytes = lay.payload(f);
        let qws: Vec<u64> = bytes.chunks_exact(8).map(|c| u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]])).collect();
        let mut found: Vec<Finding> = Vec::new();
        let mut msgs: Vec<Mpm> = Vec::new();
        let mut k = 0;
        while k < qws.len() {
            match mpg::mb_decode(&qws[k..]) {
                Ok(None) => k += 1,
                Ok(Some((m, n))) => {
                    msgs.push(m);
                    k += n;
                }
                Err(b) => {
                    found.push((Rule::MpmFormat, format!("module {i}: Management flit QWORD {k} {:016x}: {b:?}", qws[k])));
                    break;
                }
            }
        }
        let crd = lay.crd(f).unwrap_or(0);
        let (rxq, a, b, rsvd_ok) = mpg::crd_decode(crd);
        if !rsvd_ok {
            found.push((Rule::MpmFormat, format!("module {i}: Credit Return DWORD {crd:08x} has reserved bits set")));
        }
        if (a.is_some() || b.is_some()) && msgs.iter().any(|m| matches!(m, Mpm::Cap { .. })) {
            found.push((Rule::MpgInit, format!("module {i}: Credit Return DWORD {crd:08x} in the flit of the Capabilities message")));
        }
        // the credits of the CRD come with the flit: they are processed before the messages of the same flit (Init Done may carry the last credits)
        if a.is_some() || b.is_some() {
            found.extend(self.mg[1].credit(i, rxq, a, b));
        }
        for m in &msgs {
            found.extend(self.mg[1].mpm(i, m));
        }
        for (r, m) in found {
            self.report(r, m);
        }
    }

    /// CXL 68B or 256B Flit Mode was negotiated.
    fn is_cxl(&self, i: usize) -> bool {
        self.caps(i).is_some_and(|c| c & (d2d::ADV_STREAM | d2d::ADV_PCIE) == 0 && c & (d2d::ADV_CXL256 | d2d::ADV_68B) != 0)
    }

    /// The protocol identifier `pid` of a payload flit is one of the enabled CXL protocols (Table 3-4, {FinCap.CXL}).
    fn cxl_pid_ok(&self, pid: u8) -> bool {
        let Some(f) = self.cxl_fin else { return (1..=3).contains(&pid) };
        let (io, cm) = (f & d2d::CXL_IO != 0, f & (d2d::CXL_CACHE | d2d::CXL_MEM) != 0);
        match pid {
            1 => io,
            2 => cm,
            3 => io && cm,
            _ => false,
        }
    }

    /// Stack multiplexing is negotiated (Multi_Protocol_Enable and Stack 1 enabled).
    fn mux_on(&self, i: usize) -> bool {
        self.caps(i).is_some_and(|c| c & d2d::ADV_MULTI != 0 && c & d2d::ADV_STACK1 != 0)
    }

    /// UC-ST3: the payload of a payload flit is the pattern of the stack named by its header (checked when two stacks are enabled).
    fn stack_route(&mut self, i: usize, h: Hdr, payload: &[u8]) {
        let cxl = self.is_cxl(i);
        if h.is_nop() || h.an != d2d::AN_EXPLICIT || h.ftype != d2d::FT_PAYLOAD || !(self.mux_on(i) || cxl) {
            return;
        }
        let base = d2d::stub_base(u8::from(h.stack), h.seq) ^ d2d::kind_mask(h.pid);
        if payload.iter().enumerate().any(|(j, b)| *b != d2d::stub_byte(base, j)) {
            let rule = if cxl { Rule::CxlRoute } else { Rule::StackRoute };
            self.report(rule, format!("module {i}: payload flit {} (protocol identifier {}, Stack Identifier {}) carries the payload of another protocol / stack", h.seq, h.pid, u8::from(h.stack)));
        }
    }

    /// A 68B flit of module `i`; `off` is the stream offset (bytes since the last 256B boundary) at which it started.
    fn flit2(&mut self, i: usize, f: &[u8; F2_FLIT], off: usize) {
        if !fmt2::crc_ok2(f) && !std::mem::take(&mut self.s[i].line_flit) {
            self.report(Rule::AdCrc2, format!("module {i}: 68B flit CRC"));
        }
        let (b0, b1) = (f[0], f[1]);
        let nr = self.nr(i);
        if nr {
            // Table 3-2: byte 0 bits 3:0 and byte 1 bits 6:0 are reserved, byte 1 bit 7 = 0 for a regular flit header
            if b0 & 0xf != 0 || b1 != 0 {
                self.report(Rule::NrHdr, format!("module {i}: Format 2 flit header {b0:02x}{b1:02x} without Retry"));
            }
        } else if b1 >> 6 != 0 || (b1 >> 4) & 3 == 3 {
            self.report(Rule::AdHdr2, format!("module {i}: Format 2 flit header {b0:02x}{b1:02x}"));
        }
        let mut h = Hdr { pid: b0 >> 6, stack: b0 & 0x20 != 0, dlp_kind: false, ftype: d2d::FT_PAYLOAD, an: (b1 >> 4) & 3, seq: (b0 & 0xf) << 4 | (b1 & 0xf) };
        if nr {
            (h.an, h.seq) = (d2d::AN_EXPLICIT, if h.is_nop() { 0 } else { self.next_new(i) });
        }
        self.stack_route(i, h, &f[2..66]);
        let zero = f[2..66].iter().all(|b| *b == 0);
        self.flit_common(i, h, zero, Some(off));
    }

    /// What every format shares: Management flits, the Stack Identifier, NOP flits (Ack / Nak), payload flits with their sequence numbers and replays. `off` is the stream offset
    /// of a Format 2 flit (a replay must start at 0).
    fn flit_common(&mut self, i: usize, h: Hdr, payload_zero: bool, off: Option<usize>) {
        let j = 1 - i;
        let fin = self.s[i].fin.or(self.s[j].fin).unwrap_or(0);
        let nop = h.is_nop();
        if h.ftype == d2d::FT_MGMT && !self.mgmt_main(i) {
            self.report(Rule::MtFlit, format!("module {i}: Management flit"));
            return;
        }
        let mux = self.mux_on(i);
        if h.stack && !mux {
            self.report(Rule::PrStack, format!("module {i}: Stack Identifier 1 although Stack 1 is not enabled"));
        }
        if mux {
            // 3.1: no consecutive flits from the same protocol stack; a NOP flit (D2D Adapter protocol identifier) ends the adjacency
            let st = u8::from(h.stack);
            if !nop && self.s[i].last_stack == Some(st) {
                self.report(Rule::StackAlternate, format!("module {i}: two consecutive flits of stack {st} (sequence number {})", h.seq));
            }
            self.s[i].last_stack = if nop { None } else { Some(st) };
        }
        self.shp_observe(i, h, nop);
        if nop {
            if !payload_zero {
                self.report(Rule::AdNop, format!("module {i}: NOP flit with payload"));
            }
            match h.an {
                d2d::AN_ACK | d2d::AN_NAK => self.ack_nak(i, h),
                _ => {}
            }
            return;
        }
        // payload flit
        if self.s[i].acm != 0 && self.s[i].st == S_ACTIVE && h.ftype != d2d::FT_TEST && h.seq == (if self.s[i].last_new == 0 { 1 } else { d2d::next_seq(self.s[i].last_new) }) {
            if self.s[i].acm_resend > 0 {
                self.s[i].acm_resend -= 1;
            } else {
                self.report(Rule::CpPayload, format!("module {i}: new protocol flit {} in Adapter Compliance Mode {}", h.seq, self.s[i].acm));
            }
        }
        let pid_bad = if h.ftype == d2d::FT_MGMT { h.pid != 1 } else if self.is_cxl(i) { !self.cxl_pid_ok(h.pid) } else { h.pid != d2d::pid_of(fin) || h.pid == d2d::PID_NOP };
        if pid_bad {
            self.report(Rule::PrFormat, format!("module {i}: protocol identifier {} for FinCap {fin:08x}", h.pid));
        }
        if h.an != d2d::AN_EXPLICIT {
            // a payload flit that carries Ack / Nak information is permitted by the specification; the models send them in NOP flits
            self.ack_nak(i, h);
            return;
        }
        let s = &mut self.s[i];
        let mut errs: Vec<(Rule, String)> = Vec::new();
        let next_new = if s.last_new == 0 { 1 } else { d2d::next_seq(s.last_new) };
        // The checker sees the pins of the transmitters, not whether an Ack or Nak arrived intact: a replay may start at or behind the N of a pending Nak (a lost Nak is answered
        // by the replay timeout), or anywhere at or behind the last number sent when none is pending; only a replay that starts ahead of N is UC-AD5, only a number ahead of the
        // next new one (or the reserved 0) is UC-AD3.
        let behind = |a: u8, b: u8| d2d::seq_dist(a, b) < 128; // a is at or behind b
        if h.seq == next_new {
            s.last_new = h.seq;
            s.replay_next = None;
        } else if h.seq == 0 || s.last_new == 0 || !behind(h.seq, s.last_new) {
            errs.push((Rule::AdSeq, format!("flit {} after {} (acked {})", h.seq, s.last_new, s.acked)));
            // a flit just ahead of the expectation (a lost flit) is adopted so that the tracking goes on with what the module really sent; a wild number is not
            if h.seq != 0 && d2d::seq_dist(next_new, h.seq) <= 2 {
                s.last_new = h.seq;
            }
            s.replay_next = None;
        } else if let Some(r) = s.replay_next {
            // inside a replay: sequential, or a restart at or behind; flits the partner acknowledged meanwhile are not replayed (the replay goes on with the first unacknowledged one)
            let r = if s.acked != 0 && behind(r, s.acked) { d2d::next_seq(s.acked) } else { r };
            if h.seq != r && !behind(h.seq, r) {
                errs.push((Rule::AdReplay, format!("replay sends {} instead of {r}", h.seq)));
            }
            s.replay_next = if h.seq == s.last_new { None } else { Some(d2d::next_seq(h.seq)) };
        } else if s.nak_wait.is_some() && s.nak_inflight == Some(h.seq) {
            // the Nak of a flit of the replay in progress was sent, the transmitter does not know yet and sends the next flit of that replay (the same latency as for new flits)
            s.nak_inflight = if h.seq == s.last_new { None } else { Some(d2d::next_seq(h.seq)) };
        } else {
            s.nak_inflight = None;
            // a replay flit: at or behind the Naked flit
            if let Some(o) = off
                && o != 0
                && s.pay_since_pds
            {
                errs.push((Rule::PdsReplay, format!("replay of flit {} starts {o} bytes after a 256B boundary", h.seq)));
            }
            if let Some((n, _)) = s.nak_wait
                // flits the partner acknowledged after the Nak (an Ack for a duplicate) are not replayed: the replay starts at the first unacknowledged flit
                && !behind(h.seq, if s.acked != 0 && behind(n, d2d::next_seq(s.acked)) { d2d::next_seq(s.acked) } else { n })
            {
                errs.push((Rule::AdReplay, format!("replay starts at {} after a Nak for {n}", h.seq)));
            }
            s.nak_wait = None;
            s.replay_next = if h.seq == s.last_new { None } else { Some(d2d::next_seq(h.seq)) };
        }
        s.pay_since_pds = true;
        for (r, m) in errs {
            self.report(r, format!("module {i}: {m}"));
        }
    }

    /// The Sequence Number Handshake Phase of module `i` (UC-SH1 .. SH3) and the NOP Explicit Sequence Number Flit rule (UC-SH2). The phase applies when Retry was negotiated in a
    /// flit format with sequence numbers (not Raw Format) and starts at every ACTIVE entry of the module; its end is judged from the flits on the pins: 9 Explicit Sequence Number
    /// Flits and 3 Ack Flits (non-zero numbers, sent after the partner's Explicit flit was seen).
    fn shp_observe(&mut self, i: usize, h: Hdr, nop: bool) {
        let j = 1 - i;
        // the negotiated capabilities are the resolution of the two {AdvCap.Adapter} (a wrong {FinCap.Adapter} is UC-AD7 and does not change what the Link negotiated)
        let caps = self.caps(i);
        let applies = caps.is_some_and(|f| f & d2d::ADV_RETRY != 0 && d2d::fmt_of(f) != 1);
        if !applies {
            return;
        }
        let explicit = h.an == d2d::AN_EXPLICIT;
        let mut errs: Vec<(Rule, String)> = Vec::new();
        if nop && explicit {
            let last = self.s[i].last_new;
            let want = if last == 0 { 255 } else { last };
            if h.seq != want {
                errs.push((Rule::ShpNopSeq, format!("module {i}: NOP Explicit Sequence Number Flit carries {}, expected {want}", h.seq)));
            }
        }
        let hs = &mut self.s[i].hs;
        if hs.on {
            if hs.sent >= limu("shp_flits", 128) as u32 {
                // 128 flits transmitted without leaving the phase: the Adapter must have stopped and requested Retrain
                hs.on = false;
                errs.push((Rule::ShpTimeout, format!("module {i}: flit {} of the Sequence Number Handshake Phase ({} Explicit, {} Ack flits counted)", hs.sent + 1, hs.expl, hs.acks)));
            } else {
                hs.sent += 1;
                if explicit {
                    if hs.consec >= limu("shp_consec", 1) as u32 {
                        errs.push((Rule::ShpAlternate, format!("module {i}: Explicit Sequence Number Flit after {} Explicit flit(s) in the phase (flit {})", hs.consec, hs.sent)));
                    }
                    hs.consec += 1;
                    if h.seq != 0 {
                        hs.expl += 1;
                    }
                } else {
                    if hs.consec == 0 {
                        errs.push((Rule::ShpAlternate, format!("module {i}: Ack / Nak Flit without an Explicit Sequence Number Flit before it in the phase (flit {})", hs.sent)));
                    }
                    hs.consec = 0;
                    if h.an == d2d::AN_ACK && h.seq != 0 && hs.rx_expl {
                        hs.acks += 1;
                    }
                }
                if hs.expl >= limu("shp_expl", 9) as u32 && hs.acks >= limu("shp_acks", 3) as u32 {
                    hs.on = false;
                    self.shp_exits += 1;
                }
            }
        }
        if explicit && h.seq != 0 {
            self.s[j].hs.rx_expl = true;
        }
        for (r, m) in errs {
            self.report(r, m);
        }
    }

    fn ack_nak(&mut self, i: usize, h: Hdr) {
        let j = 1 - i;
        // "Sequence number 0 is reserved and if present, it implies no Ack or Nak is sent" (Table 3-5): nothing to check
        if h.seq == 0 {
            return;
        }
        // before any flit was sent / acknowledged the numbers stand at their initial value 255 (3.8: 1023 becomes 255)
        let (acked, last_new) = (if self.s[j].acked == 0 { 255 } else { self.s[j].acked }, if self.s[j].last_new == 0 { 255 } else { self.s[j].last_new });
        let ok = d2d::seq_dist(acked, h.seq) <= d2d::seq_dist(acked, last_new);
        if !ok {
            self.report(Rule::AdAckNak, format!("module {i}: {} S={} for flits {}..{} of the partner", if h.an == d2d::AN_ACK { "Ack" } else { "Nak" }, h.seq, d2d::next_seq(acked), last_new));
            return;
        }
        self.s[j].acked = h.seq;
        if h.an == d2d::AN_NAK {
            self.s[j].nak_wait = Some((d2d::next_seq(h.seq), 0));
            self.s[j].nak_inflight = self.s[j].replay_next;
            self.s[j].replay_next = None;
        }
    }

    /// The pattern of module `i` ended (the results request was sent).
    fn end_window(&mut self, i: usize, req: &str) {
        let g = self.g;
        let st = self.s[i].st;
        if self.s[i].id.on && (st == S_MBINIT_REVERSALMB || st == S_MBINIT_REPAIRMB) {
            self.id_windows += 1;
            if st == S_MBINIT_REPAIRMB {
                self.s[i].rmb_ids += 1;
            }
            let w = self.s[i].id.clone();
            self.s[i].id.on = false;
            self.s[i].lfsr_armed_id = false;
            if w.uis != lim_ui("iter", 128) * 16 || w.bad_iter {
                self.report(Rule::TrLaneId, format!("module {i}: Per Lane ID pattern of {} UI (bad iteration {})", w.uis, w.bad_iter));
            } else {
                self.lane_ids(i, &w);
            }
        } else if self.s[i].lf.on && (0x30..=0x3C).contains(&st) {
            self.lfsr_windows += 1;
            let w = self.s[i].lf.clone();
            self.s[i].lf.on = false;
            self.s[i].lfsr_armed_lf = false;
            if w.uis != lim_ui("lfsr_ui", 4096) || w.bad_iter {
                self.report(Rule::TrLfsr, format!("module {i}: LFSR pattern of {} UI (mismatch {})", w.uis, w.bad_iter));
            }
        } else if matches!(st, S_MBINIT_REVERSALMB | S_MBINIT_REPAIRMB) || (0x30..=0x3C).contains(&st) {
            // a results request without a pattern
            let _ = (g, req);
        }
    }

    fn lane_ids(&mut self, i: usize, w: &Win) {
        let g = self.g;
        let n = g.n;
        let st = self.s[i].st;
        let id: Vec<Option<usize>> = (0..g.lanes()).map(|p| if w.zlane[p] { None } else { w.first[p].map(|c| ((c >> 4) & 0xff) as usize) }).collect();
        let functional: Vec<usize> = match lane::std_map_lanes(self.tx_code(i)) {
            Some((f, c)) if !g.adv() => (f..f + c).filter(|l| *l < g.n).collect(),
            _ => (0..n).collect(),
        };
        let mk = |rev: bool, bad: &[usize]| {
            let mut m = LaneMap::new(g);
            m.reversed = rev;
            m.bad = bad.to_vec();
            m.functional = functional.clone();
            (0..g.lanes()).map(|p| m.test_id(p).filter(|x| *x >= n || functional.contains(x))).collect::<Vec<_>>()
        };
        let bad = self.s[i].bad.clone();
        let (e_norm, e_rev) = (mk(false, &bad), mk(true, &bad));
        let orient = if id == e_norm {
            Some(false)
        } else if id == e_rev {
            Some(true)
        } else {
            None
        };
        match orient {
            Some(o) => {
                if let Some(prev) = self.s[i].orient
                    && prev != o
                    && st != S_MBINIT_REVERSALMB
                {
                    self.report(Rule::LnReversal, format!("module {i}: lane order flipped after REVERSALMB"));
                }
                if st == S_MBINIT_REVERSALMB || self.s[i].orient.is_none() {
                    self.s[i].orient = Some(o);
                }
                let m = self.s[i].orient.unwrap_or(o);
                let mut map = LaneMap::new(g);
                map.reversed = m;
                map.bad = bad;
                let tl = map.tx_logical();
                self.s[i].map_logical = (0..g.lanes()).map(|p| tl[p].filter(|x| *x >= n || functional.contains(x))).collect();
            }
            None => {
                // not the normal or the reversed mapping: the rule broken depends on what the module announced (a repair, a degrade) before the pattern
                let rule = if !self.s[i].bad.is_empty() {
                    Rule::LnRepair
                } else if self.tx_code(i) != lane::LM_ALL16 {
                    Rule::LnDegrade
                } else {
                    Rule::LnReversal
                };
                self.report(rule, format!("module {i}: lane IDs {:?} match neither the normal nor the reversed mapping", &id[..id.len().min(20)]));
            }
        }
    }
}
