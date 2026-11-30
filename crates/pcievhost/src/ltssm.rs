// SPDX-License-Identifier: GPL-3.0-or-later
//! C: ltssm.c. Engine port (PORTING.md sections 5 and 6): the PCIe LTSSM (Detect, Polling, Configuration, Recovery with
//! the Gen3+ rate negotiation and Recovery.Equalization, Disabled, Loopback, Hot Reset, L0s, L1, L2) and its user API.
//!
//! The model is "NOT COMPLETE, and is meant only to be able to power up a link to L0" (C banner). The oracle is built with
//! `LTSSM_ABBREVIATED`: shortened sequences and timeouts (the values below and in `node::ltssm_defaults`).
//!
//! Every TS/OS send keeps the C order exactly: the order of sends is the lane trace.
//!
//! Process-global C state: the legacy Gen6 alternate-protocol path of `Recovery` reads the PARTNER node's advertisement
//! knob (`ltssm_gen6_altproto_adv[node ^ 1]`), which only works in C because both link ends live in one process. Here the
//! advertisements of all nodes are an [`AltProtoAdvBoard`] that both engines of a link must share
//! ([`Engine::share_gen6_altproto_adv_board`]); unshared, each engine has its own board at the C defaults.

#![allow(clippy::needless_return, clippy::collapsible_if, clippy::collapsible_else_if)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::bus::addr::{LINK_STATE, PVH_FATAL};
use crate::gen6_nego::{gen6_alt_proto_negotiate, gen6_cxl_enabled, gen6_degrade, Gen6LinkConfig, ALTP_CXL_ALL, ALTP_CXL_CACHE, ALTP_CXL_IO, ALTP_CXL_MEM, ALTP_PCIE};
use crate::ltssm_rate::{is_gen6_plus, ts_rate_id, ts_rate_to_gen, PcieGen, TS_DATA_RATE_CHANGE_AUTO, TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN3, TS_DATA_RATE_GEN4, TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN6, TS_DATA_RATE_GEN7, TS_DATA_RATE_GEN8, TS_DATA_RATE_MASK, TS_EQ_COEFF_MASK};
use crate::mod_ts::{
    mod_ts_ap_build_ts1, mod_ts_ap_build_ts2, mod_ts_ap_details, mod_ts_ap_init, mod_ts_ap_observe_ts1, mod_ts_ap_observe_ts2, mod_ts_ap_resolve, mod_ts_decode, mod_ts_encode, ModTs,
    ModTsApOutcome, MODTS_APDETAILS_WIDTH, MODTS_RATE_FLIT_MODE_SUP, MODTS_USAGE_ALT_PROTOCOL,
};
use crate::node::Engine;
#[allow(unused_imports)]
use crate::types::*;

// ---- pci_express.h / pcie.h constants used here
const PAD: i32 = consts::PAD as i32;
const SKP: i32 = consts::SKP as i32;
const FTS: i32 = consts::FTS as i32;
const IDL: i32 = consts::IDL as i32;
const TS1_ID: i32 = consts::TS1_ID as i32;
const TS2_ID: i32 = consts::TS2_ID as i32;
const TS_CNTL_HOT_RESET: i32 = consts::TS_CNTL_HOT_RESET as i32;
const TS_CNTL_DISABLE_LINK: i32 = consts::TS_CNTL_DISABLE_LINK as i32;
const TS_CNTL_LOOPBACK: i32 = consts::TS_CNTL_LOOPBACK as i32;
const TS_CNTL_MAX_VALUE: i32 = consts::TS_CNTL_MAX_VALUE as i32;
const ENABLE_DISABLE: i32 = consts::ENABLE_DISABLE as i32;
const ENABLE_COMPLIANCE: i32 = consts::ENABLE_COMPLIANCE as i32;
const ENABLE_LOOPBACK: i32 = consts::ENABLE_LOOPBACK as i32;
/// `VP_MAX_NODES` (pcie.h).
pub const VP_MAX_NODES: usize = consts::VP_MAX_NODES as usize;

// CONTRACT: `config_t` (pcie.h `enum config_e`) has no Rust definition yet; these are its values in the oracle build
// (printed from the C header by a compiled probe). They belong with `ConfigurePcie` (pcie.rs, group E1).
pub(crate) const CONFIG_LTSSM_LINKNUM: i32 = 20;
pub(crate) const CONFIG_LTSSM_N_FTS: i32 = 21;
pub(crate) const CONFIG_LTSSM_TS_CTL: i32 = 22;
pub(crate) const CONFIG_LTSSM_DETECT_QUIET_TO: i32 = 23;
pub(crate) const CONFIG_LTSSM_ENABLE_TESTS: i32 = 24;
pub(crate) const CONFIG_LTSSM_FORCE_TESTS: i32 = 25;
pub(crate) const CONFIG_LTSSM_POLL_ACTIVE_TX_COUNT: i32 = 26;
pub(crate) const CONFIG_LTSSM_DISABLE_DISP_STATE: i32 = 27;
pub(crate) const CONFIG_DATA_RATE_GEN1: i32 = 39;
pub(crate) const CONFIG_DATA_RATE_GEN2: i32 = 40;
pub(crate) const CONFIG_DATA_RATE_GEN3: i32 = 41;
pub(crate) const CONFIG_DATA_RATE_GEN4: i32 = 42;
pub(crate) const CONFIG_DATA_RATE_GEN5: i32 = 43;
pub(crate) const CONFIG_DATA_RATE_GEN6: i32 = 44;
pub(crate) const CONFIG_DATA_RATE_GEN7: i32 = 45;
pub(crate) use crate::gen8::CONFIG_DATA_RATE_GEN8;
pub(crate) const CONFIG_ENABLE_PRECODING: i32 = 46;
pub(crate) const CONFIG_DISABLE_PRECODING: i32 = 47;
pub(crate) const CONFIG_ENABLE_128B130B: i32 = 48;
pub(crate) const CONFIG_DISABLE_128B130B: i32 = 49;
pub(crate) const CONFIG_TX_PRECODE_ON: i32 = 88;
pub(crate) const CONFIG_TX_PRECODE_OFF: i32 = 89;
pub(crate) const CONFIG_RX_DEPRECODE_ON: i32 = 90;
pub(crate) const CONFIG_RX_DEPRECODE_OFF: i32 = 91;

// ---- ltssm.c defines (LTSSM_ABBREVIATED)

// LTSSM substate watchdog (spec 4.2.6). The spec's own value is 24 ms for most substates, with an explicit generation
// exception in the Equalization phases: p.494 states the timeout is "24 ms for 8.0, 16.0, and 32.0 GT/s and 48 ms for
// 64.0 GT/s". Tolerance is "-0 ms and +2 ms" (p.495), which this model does not need to represent since it is a hard upper
// bound, not a race.
const LTSSM_SUBSTATE_TIMEOUT: i32 = 20000;
const LTSSM_EQ_TIMEOUT: i32 = 40000;

const ENABLE_LANENUMS: i32 = 0;
const TS_CTL_LOOPBACK: i32 = 0x04;

const LTSSM_DETECT: i32 = 0;
const LTSSM_POLLING: i32 = 1;
const LTSSM_CONFIG: i32 = 2;
const LTSSM_RECOVERY: i32 = 3;
const LTSSM_DISABLED: i32 = 4;
const LTSSM_HOTRESET: i32 = 5;
const LTSSM_LOOPBACK: i32 = 6;
const LTSSM_L0: i32 = 7;
#[allow(dead_code)]
const LTSSM_L0S: i32 = 8;
const LTSSM_L1: i32 = 9;
const LTSSM_L2: i32 = 10;

// Number of EQ TS1s to receive on lane 0 before advancing an Equalization phase. Behavioural threshold only (mirrors the
// Polling/Config counters).
const PCIE_EQ_PHASE_TS_COUNT: u32 = 8;

const LTSSM_SET_MINIMUM: i32 = 0;

/// `IS_GEN3_PLUS(g)` (pci_express.h): set membership, not magnitude (the spec encodings are not monotonic).
fn is_gen3_plus(g: i32) -> bool {
    let r = ts_rate_id(g);
    r == TS_DATA_RATE_GEN3 || r == TS_DATA_RATE_GEN4 || r == TS_DATA_RATE_GEN5 || r == TS_DATA_RATE_GEN6 || r == TS_DATA_RATE_GEN7 || r == TS_DATA_RATE_GEN8
}

/// `ltssm_gen6_altproto_adv[VP_MAX_NODES]`: every node's own advertised alternate-protocol bitmap, shared by the engines
/// of one simulation (the C static array both nodes index).
pub type AltProtoAdvBoard = Rc<RefCell<Vec<i32>>>;

/// A board at the C initial value (`ALTP_PCIE | ALTP_CXL_ALL` at every node).
pub fn new_altproto_adv_board() -> AltProtoAdvBoard {
    Rc::new(RefCell::new(vec![i32::from(ALTP_PCIE | ALTP_CXL_ALL); VP_MAX_NODES]))
}

/// Per-node state of ltssm.c that `node::Engine` does not already hold (`Engine::ltssm_x`). The owning engine group adds
/// fields here instead of editing `node.rs`; `Default` must equal the C initial values.
#[derive(Clone, Debug)]
pub struct LtssmState {
    /// What the LTSSM is doing, readable from outside the engine's task ([`LtssmObs`]): the shell models of the
    /// `pcie4_uscale_plus` family report it as `cfg_ltssm_state` / `cfg_current_speed` / `cfg_negotiated_width`.
    pub obs: Rc<LtssmObs>,
    /// The process-global `ltssm_gen6_altproto_adv[]` (see the module doc); `Engine::ltssm_gen6_altproto_adv` is this node's
    /// entry and is kept equal to it.
    pub altproto_adv_board: AltProtoAdvBoard,
    /// What the oracle's `Configuration()` finds in its uninitialised `ts2_count[0]` (see `configuration`): the
    /// `rawsym[14]` of the `ts_status` the preceding `Polling()` call left in the same stack slot.
    pub cfg_stale_ts2_count0: u32,
    /// The lanes that received TS2s in the last Polling (`CONFIG_TL_NEGOTIATE_WIDTH` only: the C `LinkState()` loses them).
    pub polled_lanes: i32,
    /// `CONFIG_TL_LANE_REVERSAL`: the lane number this end sends on physical lane l in Lanenum.Wait (reflecting the lane numbers it
    /// receives); -1 = the lane's own index.
    pub tx_lane_map: [i32; 16],
    /// `Engine::ltssm_change_width`: the width the Configuration that follows may negotiate at most (0 = no cap) and whether that
    /// Configuration is a re-negotiation of a link that is up (it keeps the rate the link runs at).
    pub width_cap: i32,
    pub reconfig: bool,
    /// The change in progress was requested autonomously by this end (`Engine::ltssm_autonomous_change`): its training sequences
    /// carry the Autonomous Change bit.
    pub change_auto: bool,
    /// The partner's training sequences of the change in progress carried the Autonomous Change bit.
    pub partner_auto: bool,
    /// The speed change in progress fell back to the previous rate (`CONFIG_TL_SPEED_EI`): `ltssm_change_rate` then records the rate
    /// the link is at, not the target that failed.
    pub fell_back: bool,
}

impl Default for LtssmState {
    fn default() -> Self {
        LtssmState {
            obs: Rc::new(LtssmObs::default()),
            altproto_adv_board: new_altproto_adv_board(),
            cfg_stale_ts2_count0: 0,
            polled_lanes: 0,
            tx_lane_map: [-1; 16],
            width_cap: 0,
            reconfig: false,
            change_auto: false,
            partner_auto: false,
            fell_back: false,
        }
    }
}

/// A window on one engine's LTSSM for code outside its task (the engine lives inside its program's future, so nothing else
/// can read its fields). Purely observational: the engine only writes it, nothing in the model reads it back.
#[derive(Debug)]
pub struct LtssmObs {
    /// The PG213 `cfg_ltssm_state` code (`docs/ref/pg213-axis.md` section 5.3) of the sub-state last entered: 0x00 Detect.Quiet,
    /// 0x01 Detect.Active, 0x02 Polling.Active, 0x03 Polling.Compliance, 0x04 Polling.Configuration, 0x05..0x0a
    /// Configuration.*, 0x0b..0x0e Recovery.*, 0x10 L0, 0x17/0x18 L1, 0x20 Disabled, 0x21..0x26 Loopback, 0x27 Hot_Reset,
    /// 0x28..0x2b Recovery.Equalization phases 0..3.
    pub state: Cell<u8>,
    /// The TS data-rate identifier (`TS_DATA_RATE_GENn`) the link runs at: Gen1 until a rate is committed.
    pub rate: Cell<i32>,
    /// Lanes of the link, valid once L0 was reached (0 before).
    pub width: Cell<u8>,
    /// Times L0 was entered.
    pub l0_entries: Cell<u32>,
    /// Link Status events the LTSSM has seen since the observer's reader last took them ([`BW_MGMT`], [`BW_AUTONOMOUS`]).
    pub bw_events: Cell<u8>,
    /// Recovery.Equalization ran since the link last came up from Detect (Link Status 2 "Equalization Complete").
    pub eq_complete: Cell<bool>,
    /// `CONFIG_TL_LANE_REVERSAL`: this end found its lanes reversed in Configuration.
    pub lane_reversed: Cell<bool>,
    /// `CONFIG_TL_SPEED_EI`: speed changes that fell back to the previous rate.
    pub speed_fallbacks: Cell<u32>,
    /// `CONFIG_TL_SPEED_EI`: EIOS sequences sent by Recovery.Speed.
    pub eios_sent: Cell<u32>,
    /// LTSSM substate watchdogs that expired (a training that only completed because a state gave up waiting).
    pub watchdog_timeouts: Cell<u32>,
}

/// [`LtssmObs::bw_events`] bit: Link Bandwidth Management Status (Link Status bit 14): a retraining started through Retrain Link
/// (raised by the shell), or a change made to correct unreliable operation (the speed fallback).
pub const BW_MGMT: u8 = 1;
/// [`LtssmObs::bw_events`] bit: Link Autonomous Bandwidth Status (Link Status bit 15): a speed or width change indicated as
/// autonomous, for a reason other than correcting unreliable operation. An autonomous change raises this bit only.
pub const BW_AUTONOMOUS: u8 = 2;

impl Default for LtssmObs {
    fn default() -> Self {
        LtssmObs {
            state: Cell::new(0),
            rate: Cell::new(TS_DATA_RATE_GEN1),
            width: Cell::new(0),
            l0_entries: Cell::new(0),
            bw_events: Cell::new(0),
            eq_complete: Cell::new(false),
            lane_reversed: Cell::new(false),
            speed_fallbacks: Cell::new(0),
            eios_sent: Cell::new(0),
            watchdog_timeouts: Cell::new(0),
        }
    }
}

/// `ConfigLinkInit_t` (ltssm.h): `LINK_INIT_NO_CHANGE` (-1) leaves a setting as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigLinkInit {
    pub ltssm_linknum: i32,
    pub ltssm_n_fts: i32,
    pub ltssm_ts_ctl: i32,
    pub ltssm_detect_quiet_to: i32,
    pub ltssm_enable_tests: i32,
    pub ltssm_force_tests: i32,
    pub ltssm_poll_active_tx_count: i32,
    pub ltssm_disable_disp_state: i32,
}

/// `LINK_INIT_NO_CHANGE`.
pub const LINK_INIT_NO_CHANGE: i32 = -1;

impl Default for ConfigLinkInit {
    /// `INIT_CFG_LINK_STRUCT`: every field `LINK_INIT_NO_CHANGE`.
    fn default() -> Self {
        let n = LINK_INIT_NO_CHANGE;
        ConfigLinkInit { ltssm_linknum: n, ltssm_n_fts: n, ltssm_ts_ctl: n, ltssm_detect_quiet_to: n, ltssm_enable_tests: n, ltssm_force_tests: n, ltssm_poll_active_tx_count: n, ltssm_disable_disp_state: n }
    }
}

/// The Configuration link width from the active-lane bitmap (the `lnkwidth` ladder of `Configuration()`).
fn config_link_width(active_lanes: i32) -> i32 {
    if active_lanes & 0x8000 != 0 {
        16
    } else if active_lanes & 0x80 != 0 {
        8
    } else if active_lanes & 0x8 != 0 {
        4
    } else if active_lanes & 0x2 != 0 {
        2
    } else {
        1
    }
}

/// `((1 << width) - 1) & 0xffff`: the lane mask of a link width (int arithmetic, x86 shift-count masking).
fn link_mask(width: i32) -> i32 {
    1i32.wrapping_shl(width as u32).wrapping_sub(1) & 0xffff
}

/// The `config_t` that `CommitDataRate()` records for a committed TS data rate.
fn data_rate_config(committed_rate: i32) -> i32 {
    match ts_rate_to_gen(committed_rate) {
        PcieGen::Gen2 => CONFIG_DATA_RATE_GEN2,
        PcieGen::Gen3 => CONFIG_DATA_RATE_GEN3,
        PcieGen::Gen4 => CONFIG_DATA_RATE_GEN4,
        PcieGen::Gen5 => CONFIG_DATA_RATE_GEN5,
        PcieGen::Gen6 => CONFIG_DATA_RATE_GEN6,
        PcieGen::Gen7 => CONFIG_DATA_RATE_GEN7,
        PcieGen::Gen8 => CONFIG_DATA_RATE_GEN8,
        PcieGen::Gen1 => CONFIG_DATA_RATE_GEN1,
    }
}

/// The TS data-rate identifier `Recovery()` advertises for a target `gen` (`ts_rate`).
fn recovery_ts_rate(gen_: i32) -> i32 {
    if is_gen3_plus(gen_) {
        gen_
    } else if gen_ & 0x4 != 0 {
        TS_DATA_RATE_GEN2
    } else {
        TS_DATA_RATE_GEN1
    }
}

/// The negotiated-protocol string of the Gen6 "APPLIED" print (`protostr`).
fn gen6_proto_str(altp: u8) -> String {
    let mut protostr = String::from("PCIe");
    if gen6_cxl_enabled(altp) != 0 {
        protostr = format!(
            "CXL ({}{}{})",
            if altp & ALTP_CXL_IO != 0 { "io" } else { "" },
            if altp & ALTP_CXL_CACHE != 0 { "+cache" } else { "" },
            if altp & ALTP_CXL_MEM != 0 { "+mem" } else { "" }
        );
    }
    protostr
}

/// The new configuration value of `ConfigLinkInit()` for one field: unchanged on `LINK_INIT_NO_CHANGE`, else `cfg & mask`.
fn link_init_field(cur: i32, cfg: i32, mask: i32) -> i32 {
    if cfg == LINK_INIT_NO_CHANGE { cur } else { cfg & mask }
}

impl Engine {
    /// Publish the PG213 `cfg_ltssm_state` code of the sub-state being entered ([`LtssmObs::state`]).
    fn obs(&self, code: u8) {
        self.ltssm_x.obs.state.set(code);
    }

    /// L0 reached: the observer shows L0, the lane count and the rate the link runs at (`rate`).
    fn obs_l0(&self, rate: i32) {
        let o = &self.ltssm_x.obs;
        o.state.set(0x10);
        o.rate.set(rate);
        // (CONFIG_TL_NEGOTIATE_WIDTH: the lanes the data path runs on, else the configured ones)
        o.width.set(if self.usrconf.negotiate_width != 0 { self.link_width } else { self.ltssm_max_link_width } as u8);
        o.l0_entries.set(o.l0_entries.get() + 1);
    }

    /// The C `node` argument: this node's VProc node number.
    fn ltssm_node(&self) -> i32 {
        self.port.params().node as i32
    }

    /// `!ltssm_disable_disp_state[node]`.
    fn ltssm_disp(&self) -> bool {
        self.ltssm_disable_disp_state == 0
    }

    /// Link the process-global advertisement board (`ltssm_gen6_altproto_adv[]`) with the other engines of the simulation:
    /// every engine of a link must be given the same board (the C array is one for all nodes). This node's current
    /// advertisement is written into it.
    pub fn share_gen6_altproto_adv_board(&mut self, board: AltProtoAdvBoard) {
        let node = self.ltssm_node();
        if node >= 0 && (node as usize) < VP_MAX_NODES {
            board.borrow_mut()[node as usize] = self.ltssm_gen6_altproto_adv;
        }
        self.ltssm_x.altproto_adv_board = board;
    }

    // C: ltssm.c:GetGen6NegoWidth
    /// Query the negotiated Gen6 link width (after any lane-failure degradation).
    pub fn get_gen6_nego_width(&mut self) -> i32 {
        self.ltssm_gen6_nego_width
    }

    // C: ltssm.c:SetGen6LaneFail
    /// Set the failed-lane bitmap for a node (called via ConfigurePcie's CONFIG_GEN6_LANE_FAIL). A degraded link then trains
    /// at the best valid width over the surviving contiguous low lanes.
    pub fn set_gen6_lane_fail(&mut self, mask: i32) {
        self.ltssm_gen6_lane_fail = mask;
    }

    // C: ltssm.c:SetGen6AltProtoAdv
    /// Set this node's OWN advertised alternate-protocol bitmap (called via ConfigurePcie's CONFIG_GEN6_ALTPROTO_ADV). Only
    /// the ALTP_* bits are kept.
    pub fn set_gen6_alt_proto_adv(&mut self, mask: i32) {
        let v = mask & i32::from(ALTP_PCIE | ALTP_CXL_ALL);
        self.ltssm_gen6_altproto_adv = v;
        let node = self.ltssm_node();
        if node >= 0 && (node as usize) < VP_MAX_NODES {
            self.ltssm_x.altproto_adv_board.borrow_mut()[node as usize] = v;
        }
    }

    // C: ltssm.c:GetGen6AltProtoAdv
    /// Query this node's OWN advertised alternate-protocol bitmap.
    pub fn get_gen6_alt_proto_adv(&mut self) -> i32 {
        self.ltssm_gen6_altproto_adv
    }

    // C: ltssm.c:GetGen6AltProto
    /// Query the negotiated Gen6 alternate protocol (ALTP_* bitmap) for a node.
    pub fn get_gen6_alt_proto(&mut self) -> i32 {
        self.ltssm_gen6_altproto
    }

    // C: ltssm.c:GetFlitModeNegotiated
    /// Whether the wire negotiated Flit Mode (TS Symbol 4 bit 0 set by both partners; observational only).
    pub fn get_flit_mode_negotiated(&mut self) -> i32 {
        self.ltssm_flit_mode_nego
    }

    // C: ltssm.c:LtssmWatchdog
    /// Bounds an LTSSM substate loop (spec 4.2.6 -- "the next state is Detect after a 24 ms timeout" and friends).
    /// Increments `*count` and returns 1 once the limit is passed, logging loudly. Callers break to Detect, which is the
    /// spec's own recovery for an expired substate.
    pub(crate) fn ltssm_watchdog(&mut self, count: &mut i32, limit: i32, substate: &str) -> i32 {
        *count += 1;
        if *count > limit {
            let o = &self.ltssm_x.obs;
            o.watchdog_timeouts.set(o.watchdog_timeouts.get() + 1);
            vprint!(
                "LTSSM: ***Error --- {} TIMEOUT after {} cycles at node {} (spec 4.2.6: next state is Detect). Peer stopped responding; failing to Detect instead of hanging.\n",
                substate,
                limit,
                self.ltssm_node()
            );
            return 1;
        }
        0
    }

    // C: ltssm.c:Detect
    /// Detect.Quiet then Detect.Active; exits to Polling.
    pub(crate) async fn detect(&mut self, link_width: i32) -> i32 {
        let node = self.ltssm_node();
        let mut i = 0;
        let mut rcvr_idle_status: u32;

        self.ltssm_max_link_width = link_width;
        self.ltssm_max_link_mask = link_mask(self.ltssm_max_link_width);
        if self.usrconf.negotiate_width != 0 {
            // a (re)training starts from the full port; Configuration narrows it again
            self.link_width = self.port.params().link_width as i32;
        }
        if self.usrconf.lane_reversal != 0 {
            // CONFIG_TL_LANE_REVERSAL: a (re)training finds the lane order again
            self.port.access_now(crate::link_opts::LANE_REVERSE, 0, true);
            self.ltssm_x.tx_lane_map = [-1; 16];
            self.ltssm_x.obs.lane_reversed.set(false);
        }
        self.ltssm_x.obs.eq_complete.set(false);

        // Quiet
        self.obs(0x00);
        self.ltssm_x.obs.width.set(0);
        if self.ltssm_disp() {
            vprint!("---> Detect Quiet (node {})\n", node);
        }

        // Loop until rcvr_idle_status indicates at least one lane not idle
        loop {
            self.send_idle(1).await;
            rcvr_idle_status = self.port.access_now(LINK_STATE, 0, false);
            i += 1;
            let mask = self.ltssm_max_link_mask as u32;
            if !((i < self.ltssm_detect_quiet_to) && ((rcvr_idle_status & mask) == mask)) {
                break;
            }
        }

        // Active (If no rcvr detect, assume all 16 lanes are present)
        self.obs(0x01);
        if self.ltssm_disp() {
            vprint!("---> Detect Active (node {})\n", node);
        }
        rcvr_idle_status = self.port.access_now(LINK_STATE, 0, false);
        if self.ltssm_disp() {
            vprint!("---> rcvr_idle_status = {:x} (node {})\n", rcvr_idle_status & self.ltssm_max_link_mask as u32, node);
        }

        // Exit to polling
        LTSSM_POLLING
    }

    // C: ltssm.c:Polling
    /// Polling (optional forced/random Compliance, Active, Config); exits to Configuration. `active_lanes[0]` receives the
    /// lanes that saw TS2s.
    pub(crate) async fn polling(&mut self, active_lanes: &mut [i32], gen_: i32) -> i32 {
        let node = self.ltssm_node();
        let mut ts1_count = [0u32; MAX_LINK_WIDTH];
        let mut ts2_count = [0u32; MAX_LINK_WIDTH];
        let mut ts_status: Ts;
        let is_gen2 = gen_ & 0x4 != 0;

        // Assumes here that what is on lane 0 is common to all lanes

        // Clear TS  rx state
        self.reset_event_count(TS1_ID);
        self.reset_event_count(TS2_ID);

        // --- force compliance ---
        if !self.polling_compliance
            && ((self.ltssm_force_tests & ENABLE_COMPLIANCE) != 0 || ((self.ltssm_enable_tests & ENABLE_COMPLIANCE) != 0 && self.pcie_rand().is_multiple_of(3)))
        {
            self.obs(0x03);
            if self.ltssm_disp() {
                vprint!("---> Polling Compliance (node {})\n", node);
            }
            self.polling_compliance = true;
            let r = self.pcie_rand() % (self.ltssm_max_link_width as u32);
            let v = 1u32.wrapping_shl(r) | !(self.ltssm_max_link_mask as u32);
            self.port.access_now(LINK_STATE, v, true);

            // This is a very nasty hack, of which I am appropriately ashamed. It is an open loop delay long enough for
            // endpoint to timeout in polling.active and go to compliance for a while, before we continue to
            // polling.active.
            self.send_idle(28000 / 4).await;
        }

        // --- Active ---
        self.obs(0x02);
        if self.ltssm_disp() {
            vprint!("---> Polling Active (node {})\n", node);
        }
        let mut i = 0;
        self.port.access_now(LINK_STATE, (!self.ltssm_max_link_mask as u32) & 0xffff, true);
        loop {
            self.send_ts(TS1_ID, PAD, PAD, self.ltssm_n_fts, self.ltssm_ts_ctl, is_gen2).await;
            self.read_event_count(TS1_ID, &mut ts1_count);
            self.read_event_count(TS2_ID, &mut ts2_count);
            ts_status = self.get_ts(0);
            if ts1_count[0] != 0 || ts2_count[0] != 0 || i != 0 {
                i += 1;
            }
            if (ts1_count[0] != 0 || ts2_count[0] != 0) && (ts_status.linknum != PAD || ts_status.lanenum != PAD) {
                ts1_count[0] = 0;
                ts2_count[0] = 0;
            }
            if !(((ts1_count[0] < 8) && (ts2_count[0] < 8)) || (i < self.ltssm_poll_tx_count)) {
                break;
            }
        }

        // --- Config ---
        self.obs(0x04);
        if self.ltssm_disp() {
            vprint!("---> Polling Config (node {})\n", node);
        }
        i = 0;
        self.reset_event_count(TS2_ID);
        loop {
            self.send_ts(TS2_ID, PAD, PAD, self.ltssm_n_fts, self.ltssm_ts_ctl, is_gen2).await;
            self.read_event_count(TS2_ID, &mut ts2_count);
            ts_status = self.get_ts(0);
            if ts2_count[0] != 0 || i != 0 {
                i += 1;
            }
            if ts2_count[0] != 0 && (ts_status.linknum != PAD || ts_status.lanenum != PAD) {
                ts2_count[0] = 0;
                self.reset_event_count(TS2_ID);
            }
            if !((ts2_count[0] < 8) || (i < 16)) {
                break;
            }
        }
        // C-BUG: (oracle stack aliasing, -O0) this frame's `ts_status.rawsym[14]` occupies the slot of the uninitialised
        // `ts2_count[0]` of the `Configuration()` call that always follows from the same `LinkState()` frame.
        self.ltssm_x.cfg_stale_ts2_count0 = ts_status.rawsym[14] as u32;

        let mut al = 0i32;
        for (k, &c) in ts2_count.iter().enumerate() {
            al |= i32::from(c != 0) << k;
        }
        active_lanes[0] = al;
        self.ltssm_x.polled_lanes = al;
        if self.ltssm_disp() {
            vprint!("---> Active lanes = 0x{:04x} (node {})\n", al as u32, node);
        }

        // Exit to configuration
        LTSSM_CONFIG
    }

    // C: ltssm.c:Configuration
    /// Configuration (Linkwidth.Start/Accept, Lanenum.Wait with the Modified TS alternate-protocol negotiation,
    /// Lanenum.Accept, Complete, Idle); exits to L0, or to Disabled/Loopback when a test is enabled/forced.
    pub(crate) async fn configuration(&mut self, active_lanes: i32, gen_: i32, target_state: i32) -> i32 {
        let _ = target_state;
        let node = self.ltssm_node();
        let mut wdog = 0; // LTSSM substate watchdog (spec 4.2.6)
        let mut ts1_count = [0u32; MAX_LINK_WIDTH];
        let mut ts2_count = [0u32; MAX_LINK_WIDTH];
        // (assigned by every loop below before it is read; the initial value only satisfies the compiler)
        #[allow(unused_assignments)]
        let mut ts_status = Ts::default();
        let is_gen2 = gen_ & 0x4 != 0;

        let mut lnkwidth = config_link_width(active_lanes);
        if self.usrconf.negotiate_width != 0 {
            // CONFIG_TL_NEGOTIATE_WIDTH (docs/design/pcie-downshift.md): the lanes that received TS2s in Polling, less this end's
            // failed lanes, give the widest valid width over the low contiguous lanes
            let mut usable = (self.ltssm_x.polled_lanes & self.ltssm_max_link_mask & !(self.ltssm_gen6_lane_fail & !1)) as u32;
            if self.ltssm_x.width_cap > 0 {
                usable &= link_mask(self.ltssm_x.width_cap) as u32; // a width change (`ltssm_change_width`)
            }
            // CONFIG_TL_X12: x12 is a valid width, but not at the flit rates (a flit does not divide into 12 lanes)
            lnkwidth = crate::link_opts::negotiated_width_x12(usable, self.ltssm_max_link_width, self.usrconf.x12 != 0 && !is_gen6_plus(gen_));
        }
        // CONFIG_TL_LANE_REVERSAL: the upstream port reflects the lane numbers it receives (Lanenum.Wait) and so finds out
        // whether its lanes are reversed
        let reflect = self.usrconf.lane_reversal != 0 && self.usrconf.negotiate_width != 0 && node != 0 && lnkwidth > 1;

        // Linkwidth.Start
        self.obs(0x05);
        if self.ltssm_disp() {
            vprint!("---> Configuration Start (node {})\n", node);
        }

        // If not done so before, randomly choose to go to disabled state
        if !self.config_disable
            && ((self.ltssm_force_tests & ENABLE_DISABLE) != 0 || ((self.ltssm_enable_tests & ENABLE_DISABLE) != 0 && self.pcie_rand().is_multiple_of(3)))
        {
            self.config_disable = true;
            if self.ltssm_disp() {
                vprint!("---> Going to Disabled from Configuration Start (node {})\n", node);
            }
            return LTSSM_DISABLED;
        }

        // If not done so before, randomly choose to go to loopback state
        if !self.config_loopback
            && ((self.ltssm_force_tests & ENABLE_LOOPBACK) != 0 || ((self.ltssm_enable_tests & ENABLE_LOOPBACK) != 0 && self.pcie_rand().is_multiple_of(3)))
        {
            self.config_loopback = true;
            if self.ltssm_disp() {
                vprint!("---> Going to Loopback from Configuration Start (node {})\n", node);
            }
            return LTSSM_LOOPBACK;
        }

        self.reset_event_count(TS1_ID);
        loop {
            self.send_ts(TS1_ID, PAD, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, is_gen2).await;
            self.read_event_count(TS1_ID, &mut ts1_count);
            ts_status = self.get_ts(0);

            if ts1_count[0] != 0 && ts_status.linknum == PAD {
                ts1_count[0] = 0;
                self.reset_event_count(TS1_ID);
            }

            if !(ts1_count[0] < 2 || ts_status.linknum != self.ltssm_linknum) {
                break;
            }
        }

        // Linkwidth.Accept (fall through state)
        self.obs(0x06);
        if self.ltssm_disp() {
            vprint!("---> Configuration Linkwidth Accept (node {})\n", node);
        }

        // Lanenum.Wait
        self.obs(0x08);
        if self.ltssm_disp() {
            vprint!("---> Configuration Lanenum Wait (node {})\n", node);
        }
        // Alternate Protocol Negotiation starts HERE (spec 4.2.5.2 p.430): "A Downstream Port that supports Alternate
        // Protocol Negotiation will start the negotiation process when it first enters Configuration.Lanenum.Wait,
        // LinkUp = 0". Node 0 is the Downstream Port in the back-to-back bench.
        if self.get_mod_ts_alt_proto() != 0 {
            let vendor = self.get_mod_ts_vendor_id();
            let details = (self.ltssm_gen6_altproto_adv as u32) & ((1u32 << MODTS_APDETAILS_WIDTH) - 1);
            mod_ts_ap_init(&mut self.ltssm_modts_ctx, i32::from(node == 0), 1, vendor, details);
            self.ltssm_modts_peer = 0;
            self.ltssm_modts_result = -1;
        }

        self.reset_event_count(TS1_ID);
        loop {
            if reflect {
                // lane j sends the lane number received on lane j once the downstream port has numbered its lanes
                for j in 0..lnkwidth {
                    let rx = self.get_ts(j);
                    self.ltssm_x.tx_lane_map[j as usize] = if rx.linknum == self.ltssm_linknum && (0..lnkwidth).contains(&rx.lanenum) { rx.lanenum } else { -1 };
                }
            }
            if self.get_mod_ts_alt_proto() != 0 {
                self.ltssm_mod_ts_step(0).await;
            } else {
                self.send_ts(TS1_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, is_gen2).await;
            }

            for i in 0..lnkwidth {
                ts_status = self.get_ts(i);
                self.read_event_count(TS1_ID, &mut ts1_count);
                let lane_ok = if reflect { (0..lnkwidth).contains(&ts_status.lanenum) } else { ts_status.lanenum == i };
                if ts_status.linknum != self.ltssm_linknum || !lane_ok {
                    ts1_count[0] = 0;
                    self.reset_event_count(TS1_ID);
                }
            }
            if !(ts1_count[0] < 2 && self.ltssm_watchdog(&mut wdog, LTSSM_SUBSTATE_TIMEOUT, "Configuration") == 0) {
                break;
            }
        }

        // Modified TS2 confirmation phase, still inside Configuration so consensus is reached "prior to transitioning to
        // Configuration.Complete substate" (p.430). "No protocol is selected unless the Downstream Port sends and receives a
        // protocol confirmation in the Modified TS2 Ordered Sets."
        //
        // Negotiated in 8b/10b at 2.5 GT/s: this is a 32.0 GT/s CAPABILITY settled during initial link training, not at the
        // Gen6 rate.
        if self.get_mod_ts_alt_proto() != 0 {
            // TS1 SETTLE. The Upstream Port "has not received two consecutive Modified TS1s to perform the evaluation" until
            // it has seen the request twice (Table 4-30), and the Downstream Port then needs to observe that answer. The
            // lane-number loop above converges on its own schedule and can exit before either has happened, so keep
            // exchanging Modified TS1 until the negotiation has something to confirm. Bounded, and still inside
            // Configuration.
            for _ in 0..32 {
                self.ltssm_mod_ts_step(0).await;
            }

            for _ in 0..16 {
                self.ltssm_mod_ts_step(1).await;
            }

            let out = mod_ts_ap_resolve(&mut self.ltssm_modts_ctx);
            let adv = self.ltssm_gen6_altproto_adv as u8;

            self.ltssm_modts_result = if out == ModTsApOutcome::Selected && self.ltssm_modts_peer != 0 {
                i32::from(adv & (self.ltssm_modts_peer as u8))
            } else {
                i32::from(ALTP_PCIE)
            };

            if self.ltssm_disp() {
                vprint!(
                    "---> Modified TS alt-protocol on the wire: local=0x{:02x} peer=0x{:02x} outcome={} result=0x{:02x} (node {})\n",
                    adv,
                    self.ltssm_modts_peer as u32,
                    if out == ModTsApOutcome::Selected { "SELECTED" } else { "FALLBACK_PCIE" },
                    self.ltssm_modts_result as u32,
                    node
                );
            }
        }

        // Lanenum.Accept
        self.obs(0x07);
        if self.ltssm_disp() {
            vprint!("---> Configuration Lanenum Accept (node {})\n", node);
        }
        if reflect {
            // The lane numbers received are a reversal of the physical order: lane 0 carries N-1, lane j carries N-1-j. From here
            // on logical lane k is physical lane N-1-k (the wrapper's LANE_REVERSE), so numbers and data run in logical order.
            let rev = (0..lnkwidth).all(|j| self.get_ts(j).lanenum == lnkwidth - 1 - j);
            self.ltssm_x.tx_lane_map = [-1; 16];
            if rev {
                self.port.access_now(crate::link_opts::LANE_REVERSE, lnkwidth as u32, true);
                self.ltssm_x.obs.lane_reversed.set(true);
                if self.ltssm_disp() {
                    vprint!("---> Configuration: lanes reversed, logical lane k is physical lane {} - k (node {})\n", lnkwidth - 1, node);
                }
            }
        }
        self.reset_event_count(TS1_ID);
        // CONFIG_TL_LANE_REVERSAL: with reversal the upstream port leaves Lanenum.Wait before the downstream one has accepted the
        // reflected numbers, so either end may find the other already in Configuration.Complete: its TS2s end Lanenum.Accept too
        // (the specification's exit of Lanenum.Accept is the receipt of TS2s)
        let partner_ahead_ok = self.usrconf.lane_reversal != 0;
        if partner_ahead_ok {
            self.reset_event_count(TS2_ID);
        }
        loop {
            self.send_ts(TS1_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, is_gen2).await;
            for i in 0..lnkwidth {
                ts_status = self.get_ts(i);
                self.read_event_count(TS1_ID, &mut ts1_count);
                if ts_status.linknum != self.ltssm_linknum && ts_status.lanenum != i {
                    ts1_count[i as usize] = 0;
                    self.reset_event_count(TS1_ID);
                }
            }
            let partner_ahead = partner_ahead_ok && {
                self.read_event_count(TS2_ID, &mut ts2_count);
                ts2_count[0] >= 2
            };
            if !(ts1_count[0] < 2 && !partner_ahead && self.ltssm_watchdog(&mut wdog, LTSSM_SUBSTATE_TIMEOUT, "Configuration") == 0) {
                break;
            }
        }

        // Complete
        self.obs(0x09);
        if self.ltssm_disp() {
            vprint!("---> Configuration Complete (node {})\n", node);
        }
        self.reset_event_count(TS2_ID);

        // Retimer Present / Two Retimers Present are latched from the eight consecutive TS2 Ordered Sets received in THIS
        // Configuration.Complete (spec 6.0 pp.475/477), and Link Status 2 reports "the most recent Link negotiation"
        // (p.1006) -- so clear any residue from an earlier pass. The latch itself is fed per-TS2 in ProcessOS(); it is
        // observational only and does not gate the loop below.
        self.reset_retimer_latch();

        // C-BUG: `ts2_count` is read below before anything in this function wrote it. The oracle (-O0) finds there the
        // `rawsym[14]` of the last `ts_status` of the preceding `Polling()` call (same stack slot, same `LinkState()` frame;
        // checked in the disassembly of lib/obj/ltssm.o: Polling's `ts_status` is rbp-0x120, Configuration's `ts2_count` is
        // rbp-0xb0). Only element 0 is ever read before `ReadEventCount` fills the array.
        ts2_count[0] = self.ltssm_x.cfg_stale_ts2_count0;
        let mut ts2_sendcount = 0;
        loop {
            self.send_ts(TS2_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, is_gen2).await;

            // Start counting sent TS2s once a TS2 has been received
            if ts2_count[0] != 0 {
                ts2_sendcount += 1;
            }
            for i in 0..lnkwidth {
                ts_status = self.get_ts(i);
                self.read_event_count(TS2_ID, &mut ts2_count);
                if ts_status.linknum != self.ltssm_linknum && ts_status.lanenum != i {
                    ts2_count[0] = 0;
                }
            }
            if !((ts2_count[0] < 8) || ts2_sendcount < 16) {
                break;
            }
        }

        self.ltssm_tx_n_fts = ts_status.n_fts;

        // Idle
        self.obs(0x0a);
        if self.ltssm_disp() {
            vprint!("---> Configuration Idle (node {})\n", node);
        }
        let mut i = 0;
        self.reset_event_count(0);
        loop {
            self.send_idle(1).await;
            self.read_event_count(0, &mut ts2_count);

            if ts2_count[0] != 0 {
                i += 1;
            }
            if !(i < 16 || ts2_count[0] < 8) {
                break;
            }
        }

        // (Gen1/Gen2: the link runs at the rate both ends advertised in their TS data-rate symbol; Gen3+ trains at Gen1
        // and switches in Recovery)
        if self.usrconf.negotiate_width != 0 {
            // the data path now runs on the negotiated lanes only; the others rest in electrical idle
            self.link_width = lnkwidth;
            self.port.access_now(LINK_STATE, !link_mask(lnkwidth) as u32 & 0xffff, true);
            if self.ltssm_disp() {
                vprint!("---> Configuration: negotiated link width x{} of x{} (node {})\n", lnkwidth, self.ltssm_max_link_width, node);
            }
        }
        if self.ltssm_x.reconfig {
            // a width change of a link that is up: the rate does not change
            self.obs_l0(self.ltssm_x.obs.rate.get());
        } else {
            self.obs_l0(if is_gen3_plus(gen_) { TS_DATA_RATE_GEN1 } else { crate::ltssm_rate::negotiate_rate(gen_, ts_status.datarate) });
        }
        if self.ltssm_disp() {
            vprint!("---> Configuration exit to L0 (node {})\n", node);
        }

        // Exit to L0
        LTSSM_L0
    }

    // C: ltssm.c:TxL0s
    /// Transmitter L0s: EIOSQ, electrical idle for `ticks`, then N_FTS FTSs and a SKP; back to L0. (Never called, in C as
    /// here.)
    #[allow(dead_code)]
    pub(crate) async fn tx_l0s(&mut self, target_state: i32, active_lanes: i32, ticks: i32) -> i32 {
        let _ = target_state;
        let node = self.ltssm_node();

        // ---------------
        if self.ltssm_disp() {
            vprint!("---> TxL0s Entry (node {})\n", node);
        }

        // Inform model that the transmitter is down (and thus queue their data)
        self.set_tx_disabled();

        self.send_eiosq().await; // was a bare single EIOS: wrong at 5.0 GT/s (needs two)
        // Shut down the lanes
        self.port.access_now(LINK_STATE, 0xffff, true);

        // ---------------
        if self.ltssm_disp() {
            vprint!("---> TxL0s Idle: sleeping for {} ticks (node {})\n", ticks, node);
        }
        self.send_idle(ticks).await;

        // ---------------
        if self.ltssm_disp() {
            vprint!("---> TxL0s FTS (node {})\n", node);
        }
        self.port.access_now(LINK_STATE, (!(active_lanes & self.ltssm_max_link_mask) & 0xffff) as u32, true);
        let mut i = 0;
        while i < self.ltssm_tx_n_fts {
            self.send_os(FTS).await;
            i += 1;
        }

        self.send_os(SKP).await;

        // The transmitter is available once again
        self.set_tx_enabled();

        LTSSM_L0
    }

    // C: ltssm.c:CommitDataRate
    /// Record the negotiated TS wire data rate where the rest of the model can read it back (the CONFIG_DATA_RATE_GENx
    /// knobs), then perform the physical-coding switch: 128b/130b for a committed Gen3+ rate (this also seeds the Gen3
    /// scrambler banks), 8b/10b for Gen1/Gen2. Both ends run this in LTSSM lockstep, so the flip happens on the same symbol
    /// tick and the post-L0 data stream stays bit-aligned.
    pub(crate) fn commit_data_rate(&mut self, committed_rate: i32) {
        let cfg = data_rate_config(committed_rate);
        self.ltssm_x.obs.rate.set(committed_rate);

        // Record the committed target rate...
        self.configure_pcie(cfg, 0);

        // ...then perform the actual physical-coding switch.
        self.configure_pcie(if is_gen3_plus(committed_rate) { CONFIG_ENABLE_128B130B } else { CONFIG_DISABLE_128B130B }, 0);
    }

    /// Opt-in downshift (`CONFIG_TL_ALLOW_DOWNSHIFT`): what Recovery.Speed undoes when the committed rate is below the rate the link
    /// came from. The Gen3+ part of `recovery` (equalization and `commit_data_rate`) has already run for a committed Gen3+ rate;
    /// this adds what only a downward change needs: the 128b/130b -> 8b/10b switch for a rate below Gen3 (`commit_data_rate`),
    /// leaving flit mode below Gen6, dropping the precoding commit below Gen3 and returning the SI sublayer to 2 levels.
    /// Both ends run it at the same point of their Recovery, so the switch is lock-step as the upward one is.
    async fn downshift_commit(&mut self, committed_rate: i32) {
        let node = self.ltssm_node();
        let g = ts_rate_to_gen(committed_rate);
        if g < PcieGen::Gen3 {
            // 8b/10b rates run no equalization: the commit that the Gen3+ branch makes after it happens here
            self.obs(0x0c);
            self.commit_data_rate(committed_rate);
            self.configure_pcie(CONFIG_TX_PRECODE_OFF, 0);
            self.configure_pcie(CONFIG_RX_DEPRECODE_OFF, 0);
            // The 8b/10b scrambler (a 16-bit LFSR shared by every lane) did not run while the link was in 128b/130b, and the two
            // ends froze it at slightly different points: re-run the TS2 handshake of Recovery.RcvrCfg in the new coding so the
            // COM of every TS2 resets both ends' LFSRs together before Recovery.Idle's scrambled idle data.
            let mut ts2_count = [0u32; MAX_LINK_WIDTH];
            let mut idl_count = [0u32; MAX_LINK_WIDTH];
            self.reset_event_count(IDL);
            self.reset_event_count(TS2_ID);
            let mut i = 0;
            loop {
                self.send_ts_gen(TS2_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, committed_rate).await;
                self.read_event_count(TS2_ID, &mut ts2_count);
                self.read_event_count(IDL, &mut idl_count);
                if idl_count[0] != 0 || ts2_count[0] == 0 {
                    i = 0;
                    self.reset_event_count(IDL);
                    self.reset_event_count(TS2_ID);
                } else {
                    i += 1;
                }
                if !(ts2_count[0] < 8 || i < 16) {
                    break;
                }
            }
        }
        self.downshift_flit_exit(committed_rate);
        if self.ltssm_disp() {
            vprint!(
                "---> Recovery: downshift to data rate 0x{:02x}, {} (node {})\n",
                (committed_rate & TS_DATA_RATE_MASK) as u32,
                if g < PcieGen::Gen3 { "8b/10b" } else { "128b/130b" },
                node
            );
        }
    }

    /// Leave flit mode when the committed rate is below Gen6 (and the SI sublayer's PAM4).
    fn downshift_flit_exit(&mut self, committed_rate: i32) {
        let node = self.ltssm_node();
        let g = ts_rate_to_gen(committed_rate);
        if g < PcieGen::Gen6 && self.usrconf.flit_mode_enable != 0 {
            self.configure_pcie(crate::pcie::CONFIG_DISABLE_FLIT_MODE, 0);
            self.ltssm_flit_mode_nego = 0;
            if self.usrconf.si_mode_enable != 0 {
                let mut sp = crate::si::codec_si::si_get_params(&mut self.si);
                sp.levels = 2;
                crate::si::codec_si::si_configure(&mut self.si, Some(&sp));
            }
            if self.ltssm_disp() {
                vprint!("---> Recovery: left flit mode for data rate 0x{:02x} (node {})\n", (committed_rate & TS_DATA_RATE_MASK) as u32, node);
            }
        }
    }

    /// The coding part of a downshift at the Recovery.Speed switch of `CONFIG_TL_SPEED_EI` (both ends are in electrical idle, so
    /// no TS2 handshake is needed to resynchronise the 8b/10b scrambler: the TS1 COMs of the new RcvrLock do it).
    fn downshift_switch(&mut self, committed_rate: i32) {
        if ts_rate_to_gen(committed_rate) < PcieGen::Gen3 {
            self.commit_data_rate(committed_rate);
            self.configure_pcie(CONFIG_TX_PRECODE_OFF, 0);
            self.configure_pcie(CONFIG_RX_DEPRECODE_OFF, 0);
        }
        self.downshift_flit_exit(committed_rate);
    }

    // C: ltssm.c:RecoveryEqualization
    /// Behavioural Recovery.Equalization. Walks EQ phases 0->1->2->3, exchanging EQ TS1 ordered sets carrying the
    /// (uncomputed) preset/coefficient/FS/LF payload and the current phase in the EC field. Each phase advances once at least
    /// PCIE_EQ_PHASE_TS_COUNT TS1s have been received on lane 0. Both ends send EQ TS1 continuously and both count received
    /// TS1s, so neither blocks waiting on the other. NO coefficient maths: the payload is carried, not computed. Only ever
    /// reached for a committed Gen3+ rate.
    pub(crate) async fn recovery_equalization(&mut self, committed_rate: i32) {
        let node = self.ltssm_node();
        let mut wdog; // LTSSM substate watchdog (spec 4.2.6)
        let mut ts1_count = [0u32; MAX_LINK_WIDTH];

        // This end's local RECEIVER'S precoding *request* (the configured PrecodingEnable). Per PCIe 6.0 §4.2.2.5 (p.337) a
        // Receiver requests precoding from its LINK PARTNER'S Transmitter via the Transmitter Precode Request bit in the EQ
        // TS, and each direction is independent. So this request is advertised in every EQ TS for the peer to act on; the
        // per-direction commit below turns OUR TX precoding on iff the PEER advertised its request, and our RX de-precoding
        // on iff WE requested.
        let precode_req = self.get_precode_request();

        for phase in 0..=3 {
            self.obs(0x28 + phase as u8);
            if self.ltssm_disp() {
                vprint!("---> Recovery.Equalization Phase {} (node {})\n", phase, node);
            }

            // Budget is PER PHASE (p.494 describes the timeout within "this phase"), so the watchdog restarts on each phase
            // rather than spanning all four.
            wdog = 0;
            self.reset_event_count(TS1_ID);
            loop {
                // Behavioural EQ payload: FS at full-scale, others zero; the phase is carried in the EC field; precode
                // carries this end's request. None of these are computed.
                self.send_ts_eq(
                    TS1_ID,
                    ENABLE_LANENUMS,
                    self.ltssm_linknum,
                    self.ltssm_n_fts,
                    self.ltssm_ts_ctl,
                    committed_rate,
                    0,
                    0,
                    /*preset*/ 0,
                    /*cm1*/ 0,
                    /*c0*/ 0,
                    /*cp1*/ 0,
                    /*fs*/ TS_EQ_COEFF_MASK,
                    /*lf*/ 0,
                    /*eq_phase*/ phase,
                    /*precode*/ precode_req,
                )
                .await;
                self.read_event_count(TS1_ID, &mut ts1_count);
                if !(ts1_count[0] < PCIE_EQ_PHASE_TS_COUNT && self.ltssm_watchdog(&mut wdog, LTSSM_EQ_TIMEOUT, "Recovery.Equalization") == 0) {
                    break;
                }
            }
        }

        // Phase D remainder: when Signal-Integrity mode is active, run the live-safe EQ convergence on each active lane
        // (scratch-isolated, so the live SI state is untouched) and install the converged coefficients. GATED: with SI mode
        // off (the default) this is skipped entirely.
        if self.get_si_mode_enable() != 0 {
            let mut eqlane = 0;
            while eqlane < self.ltssm_max_link_width {
                let eye = crate::si::eq::si_eq_converge(&mut self.si, eqlane as usize);
                if self.ltssm_disp() {
                    vprint!("---> Recovery.Equalization: converged EQ lane {} eye {:+.4} V (node {})\n", eqlane, eye, node);
                }
                eqlane += 1;
            }
        }

        self.ltssm_x.obs.eq_complete.set(true);

        // Commit the precoding PER DIRECTION (PCIe 6.0 §4.2.2.5, p.337): OUR TX precodes iff the PEER advertised its request
        // (the precode bit of its EQ TS, captured in the last-seen TS); OUR RX de-precodes iff WE requested. For Gen3 (no EQ
        // precode bit set) both directions resolve to off.
        let ts_status = self.get_ts(0);
        {
            let tx_precode_on = ts_status.precode; // peer's RX asked our TX
            let rx_deprecode_on = precode_req; // our RX asked peer's TX

            if self.ltssm_disp() {
                vprint!(
                    "---> Recovery.Equalization precode commit: TX precoding {} (peer request {}) (node {})\n",
                    if tx_precode_on != 0 { "ON" } else { "OFF" },
                    ts_status.precode,
                    node
                );
                vprint!(
                    "---> Recovery.Equalization precode commit: RX de-precode {} (local request {}) (node {})\n",
                    if rx_deprecode_on != 0 { "ON" } else { "OFF" },
                    precode_req,
                    node
                );
            }

            self.configure_pcie(if tx_precode_on != 0 { CONFIG_TX_PRECODE_ON } else { CONFIG_TX_PRECODE_OFF }, 0);
            self.configure_pcie(if rx_deprecode_on != 0 { CONFIG_RX_DEPRECODE_ON } else { CONFIG_RX_DEPRECODE_OFF }, 0);
        }
    }

    // C: ltssm.c:LtssmModTsStep
    /// Step the Modified TS exchange by ONE Ordered Set, sent IN PLACE OF the ordinary TS1/TS2 that Configuration would
    /// otherwise emit. A Modified TS carries Link Number and Lane Number in Symbols 1 and 2 exactly as an ordinary TS does
    /// (Table 4-27 p.421), so lane-number convergence is unaffected; then observe whatever the partner last put on the wire.
    pub(crate) async fn ltssm_mod_ts_step(&mut self, want_ts2: i32) {
        // C-BUG: the C `ModTs_t ts` is uninitialised and the builders leave `rate_id`/`train_ctl` unset, so Symbols 4 and 5
        // of a Modified TS carry stack garbage in C, and SendTsInternal puts them (and the parity Symbol 15) on the wire
        // verbatim. Here they are 0 (then encoded with the reserved bits cleared and the 11b marker set): a known lane-trace
        // divergence for CONFIG_MOD_TS_ALT_PROTO scenarios until the oracle's garbage is characterised.
        // Characterised (usercodeModTs, PVH_DBG print of the C `ts` before ModTsEncode): in the oracle build `train_ctl` is 0
        // on both nodes and `rate_id` equals the node number (node 0 -> 0, node 1 -> 1, constant over all 72 calls), i.e. the
        // slot holds this function's stale `node` argument from an earlier frame.
        let mut ts = ModTs { rate_id: self.ltssm_node(), ..ModTs::default() };
        let mut rxts = ModTs::default();
        let mut sym = [0i32; TS_LENGTH];

        // --- Transmit one Modified TS, carrying this node's Link/Lane Number in Symbols 1/2.
        if want_ts2 != 0 {
            // Returns 1 for a CONFIRMATION and 0 for a DECLINE. Both are legitimate Ordered Sets that must go on the wire --
            // it is a classification, not a success code.
            let _ = mod_ts_ap_build_ts2(&mut self.ltssm_modts_ctx, &mut ts);
        } else {
            mod_ts_ap_build_ts1(&self.ltssm_modts_ctx, &mut ts);
        }

        ts.link_num = self.ltssm_linknum;
        ts.lane_num = 0; // SendModTs renumbers per lane
        ts.n_fts = self.ltssm_n_fts;

        mod_ts_encode(&ts, &mut sym);
        self.send_mod_ts(if want_ts2 != 0 { TS2_ID } else { TS1_ID }, &sym).await;

        // --- Observe whatever the partner last put on the wire. ModTsDecode returns 1 on success (0 = not a well-formed
        //     Modified TS, e.g. an ordinary TS still in flight). (GetRawTsSymbols is never NULL for lane 0.)
        let rx = self.get_raw_ts_symbols(0);

        if mod_ts_decode(&rx, &mut rxts) == 1 {
            if rxts.is_ts2 != 0 {
                mod_ts_ap_observe_ts2(&mut self.ltssm_modts_ctx, &rxts);

                // A confirming Modified TS2 also carries the agreed Details (Table 4-30), so record them here as well --
                // the Downstream Port may not have observed the Upstream Port's TS1 answer before the lane-number loop
                // converged.
                if rxts.usage == MODTS_USAGE_ALT_PROTOCOL {
                    self.ltssm_modts_peer = mod_ts_ap_details(rxts.info1) as i32;
                }
            } else {
                mod_ts_ap_observe_ts1(&mut self.ltssm_modts_ctx, &rxts);

                // Remember the partner's Alternate Protocol Details as they arrived on the wire. Nothing is read from the
                // peer's knob.
                if rxts.usage == MODTS_USAGE_ALT_PROTOCOL {
                    self.ltssm_modts_peer = mod_ts_ap_details(rxts.info1) as i32;
                }
            }
        }
    }

    /// A Recovery training sequence at `ts_rate`: `send_ts_gen` unless a Speed Change or Autonomous Change bit is to be set in the
    /// data-rate symbol (the opt-in autonomous change and `CONFIG_TL_SPEED_EI`).
    async fn send_ts_rec(&mut self, id: i32, ts_rate: i32, change_speed: bool, change_auto: bool) {
        if !change_speed && !change_auto {
            self.send_ts_gen(id, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, ts_rate).await;
        } else {
            self.send_ts_internal(id, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, ts_rate, i32::from(change_speed), i32::from(change_auto), None, None).await;
        }
    }

    /// RcvrCfg of a speed change under `CONFIG_TL_SPEED_EI`: TS2 with the Speed Change bit (and the Autonomous Change bit when this
    /// end asked for it) until 8 TS2 were received and `need` sent after the first one received, or until the partner's EIOS arrives
    /// after 8 TS2 (the partner was first to leave for Recovery.Speed, and the TS2 stream that would complete the count has
    /// stopped). PCIe Base 6.0 4.2.7.4.4: at least 32 TS2 with speed_change for 8b/10b, at least 128 for 128b/130b and 1b/1b.
    async fn rcvr_cfg_speed(&mut self, ts_rate: i32, auto: bool, need: u32) {
        let mut ts2_count = [0u32; MAX_LINK_WIDTH];
        let mut idl_count = [0u32; MAX_LINK_WIDTH];
        self.reset_event_count(IDL);
        self.reset_event_count(TS2_ID);
        let mut i = 0;
        loop {
            self.send_ts_rec(TS2_ID, ts_rate, true, auto).await;
            self.read_event_count(TS2_ID, &mut ts2_count);
            self.read_event_count(IDL, &mut idl_count);
            if idl_count[0] != 0 && ts2_count[0] >= 8 {
                break;
            }
            if idl_count[0] != 0 || ts2_count[0] == 0 {
                i = 0;
                self.reset_event_count(IDL);
                self.reset_event_count(TS2_ID);
            } else {
                i += 1;
            }
            if !(ts2_count[0] < 8 || i < need) {
                break;
            }
        }
    }

    /// The EIOS sequence, electrical idle on every lane for `ticks` engine clocks, with `mid` run in the middle (the rate and coding
    /// switch: both ends are silent then, so the switch needs no alignment tighter than half the idle time).
    async fn speed_electrical_idle(&mut self, entry_rate: i32, ticks: i32, mid: impl FnOnce(&mut Self)) {
        let o = &self.ltssm_x.obs;
        o.eios_sent.set(o.eios_sent.get() + 1);
        self.send_os(IDL).await;
        if ts_rate_to_gen(entry_rate) == PcieGen::Gen2 {
            self.send_os(IDL).await; // two EIOSs at 5.0 GT/s
        }
        self.port.access_now(LINK_STATE, 0xffff, true);
        self.send_idle(ticks / 2).await;
        mid(self);
        self.send_idle(ticks - ticks / 2).await;
    }

    /// Recovery.Speed with electrical idle (`CONFIG_TL_SPEED_EI`, docs/design/pcie-downshift.md section 4): EIOS sequence,
    /// electrical idle for at least 800 ns of the rate being left, the switch to the target rate (observed rate, and below Gen3 the
    /// coding), then Recovery.RcvrLock and RcvrCfg at the new rate with a bounded lock. When the lock fails (nothing received within
    /// `SPEED_LOCK_TIMEOUT` engine clocks) both ends return to the previous rate: EIOS, electrical idle, the old rate, RcvrLock and
    /// RcvrCfg again. Returns the rate the link is at: `target`, or `entry_rate` after the fallback.
    async fn recovery_speed(&mut self, entry_rate: i32, target: i32, ts_rate: i32) -> i32 {
        use crate::link_opts::{speed_ei_ticks, speed_ei_ticks_ns, SPEED_EI_MIN_FALLBACK_NS, SPEED_LOCK_TIMEOUT};
        let node = self.ltssm_node();
        let auto = self.ltssm_x.change_auto;
        let ei = speed_ei_ticks(entry_rate);
        let lanes_up = (!link_mask(self.link_width)) as u32 & 0xffff;
        let dead = self.usrconf.fail_rate != 0 && ts_rate_to_gen(target) as i32 == self.usrconf.fail_rate;

        self.obs(0x0c);
        if self.ltssm_disp() {
            vprint!("---> Recovery.Speed: EIOS, electrical idle {} clocks, data rate 0x{:02x} -> 0x{:02x} (node {})\n", ei, (entry_rate & TS_DATA_RATE_MASK) as u32, (target & TS_DATA_RATE_MASK) as u32, node);
        }
        self.speed_electrical_idle(entry_rate, ei, |s| {
            s.ltssm_x.obs.rate.set(target);
            if s.usrconf.allow_downshift != 0 && ts_rate_to_gen(target) < ts_rate_to_gen(entry_rate) {
                s.downshift_switch(target);
            }
        })
        .await;

        // Recovery.RcvrLock at the new rate (a failed rate: this end stays silent and deaf)
        if !dead {
            self.port.access_now(LINK_STATE, lanes_up, true);
        }
        self.obs(0x0b);
        self.reset_event_count(TS1_ID);
        self.reset_event_count(TS2_ID);
        let mut ts1_count = [0u32; MAX_LINK_WIDTH];
        let mut ts2_count = [0u32; MAX_LINK_WIDTH];
        let t0 = self.ticks_since_reset;
        let mut locked = false;
        loop {
            if dead {
                self.send_idle(1).await;
            } else {
                self.send_ts_rec(TS1_ID, ts_rate, false, auto).await;
                self.read_event_count(TS1_ID, &mut ts1_count);
                self.read_event_count(TS2_ID, &mut ts2_count);
                if ts1_count[0] >= 8 || ts2_count[0] >= 8 {
                    locked = true;
                    break;
                }
            }
            if self.ticks_since_reset.wrapping_sub(t0) > SPEED_LOCK_TIMEOUT as u32 {
                break;
            }
        }
        if locked {
            self.obs(0x0d);
            self.rcvr_cfg_new_rate(ts_rate, auto).await;
            return target;
        }

        // Fallback: back to the previous rate
        vprint!(
            "---> Recovery.Speed: RcvrLock failed at data rate 0x{:02x}, falling back to data rate 0x{:02x} (node {})\n",
            (target & TS_DATA_RATE_MASK) as u32,
            (entry_rate & TS_DATA_RATE_MASK) as u32,
            node
        );
        let o = &self.ltssm_x.obs;
        o.speed_fallbacks.set(o.speed_fallbacks.get() + 1);
        o.bw_events.set(o.bw_events.get() | crate::ltssm::BW_MGMT);
        self.ltssm_x.fell_back = true;
        self.obs(0x0c);
        // The fallback is a Recovery.Speed entry after an unsuccessful speed negotiation (PCIe Base 6.0 4.2.7.4.3): at least 6 us of
        // electrical idle, and the EIOS sequence and the idle are those of the rate being left, which is the failed new rate.
        self.speed_electrical_idle(target, speed_ei_ticks_ns(target, SPEED_EI_MIN_FALLBACK_NS), |s| {
            // (the coding of a Gen3+ entry rate is re-committed by the equalization that follows in `recovery`)
            s.ltssm_x.obs.rate.set(entry_rate);
            // the target rate the application configured goes back to the rate the link is at
            s.configure_pcie(data_rate_config(entry_rate), 0);
        })
        .await;
        self.port.access_now(LINK_STATE, lanes_up, true);
        self.obs(0x0b);
        self.reset_event_count(TS1_ID);
        self.reset_event_count(TS2_ID);
        loop {
            self.send_ts_rec(TS1_ID, ts_rate, false, auto).await;
            self.read_event_count(TS1_ID, &mut ts1_count);
            self.read_event_count(TS2_ID, &mut ts2_count);
            if ts1_count[0] >= 8 || ts2_count[0] >= 8 {
                break;
            }
        }
        self.obs(0x0d);
        self.rcvr_cfg_new_rate(ts_rate, auto).await;
        entry_rate
    }

    /// RcvrCfg after the Recovery.Speed switch: the ordinary exit (8 TS2 received, 16 sent).
    async fn rcvr_cfg_new_rate(&mut self, ts_rate: i32, auto: bool) {
        let mut ts2_count = [0u32; MAX_LINK_WIDTH];
        let mut idl_count = [0u32; MAX_LINK_WIDTH];
        self.reset_event_count(IDL);
        self.reset_event_count(TS2_ID);
        let mut i = 0;
        loop {
            self.send_ts_rec(TS2_ID, ts_rate, false, auto).await;
            self.read_event_count(TS2_ID, &mut ts2_count);
            self.read_event_count(IDL, &mut idl_count);
            if idl_count[0] != 0 || ts2_count[0] == 0 {
                i = 0;
                self.reset_event_count(IDL);
                self.reset_event_count(TS2_ID);
            } else {
                i += 1;
            }
            if !(ts2_count[0] < 8 || i < 16) {
                break;
            }
        }
    }

    // C: ltssm.c:Recovery
    /// Recovery (RcvrLock, RcvrCfg, the Gen3+ rate negotiation with Recovery.Equalization and the Gen6 link config, Idle);
    /// exits to L0.
    pub(crate) async fn recovery(&mut self, gen_: i32, target_state: i32) -> i32 {
        let _ = target_state;
        let node = self.ltssm_node();
        let mut ts1_count = [0u32; MAX_LINK_WIDTH];
        let mut ts2_count = [0u32; MAX_LINK_WIDTH];
        let mut idl_count = [0u32; MAX_LINK_WIDTH];

        // TS data-rate identifier to advertise during Recovery. For Gen1/Gen2 this is byte-identical to the legacy
        // "gen & 0x4" collapse (0 -> Gen1, 4 -> Gen2). For a Gen3+ target we must advertise the *real* rate so the peer's
        // TS data-rate symbol reports Gen3+ and NegotiateRate() below commits the higher rate.
        let ts_rate = recovery_ts_rate(gen_);

        // The rate the link runs at on entering Recovery (read only by the opt-in downshift below).
        let entry_rate = self.ltssm_x.obs.rate.get();
        // Opt-in (CONFIG_TL_SPEED_EI, Engine::ltssm_autonomous_change): Recovery.Speed with electrical idle; the Autonomous Change bit
        let ei = self.usrconf.speed_ei != 0;
        let auto_flag = self.ltssm_x.change_auto;

        // --- RcvrLock ---
        self.obs(0x0b);
        if self.ltssm_disp() {
            vprint!("---> Recovery Lock (node {})\n", node);
        }
        // Clear TS  rx state
        self.reset_event_count(TS1_ID);
        self.reset_event_count(TS2_ID);

        // One in 16 chance of altering the configuration (C: `if (1 || (PcieRand(node) & 0xf) == 0)`: PcieRand is never
        // called)
        let change_config = true;

        // Send TS1 ordered sets (no speed change for now) and look for TS1 or TS2 training sequences. Exit when seen at
        // least 8
        loop {
            if auto_flag {
                self.send_ts_rec(TS1_ID, ts_rate, false, true).await;
            } else {
                self.send_ts_gen(TS1_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, ts_rate).await;
            }
            self.read_event_count(TS1_ID, &mut ts1_count);
            self.read_event_count(TS2_ID, &mut ts2_count);
            if !((ts1_count[0] < 8) && (ts2_count[0] < 8)) {
                break;
            }
        }

        if change_config {
            self.ltssm_n_fts = (self.pcie_rand() % 252 + 4) as i32; // at least 4
        }

        // --- RcvrCfg ---
        // Clear TS  rx state
        self.obs(0x0d);
        if self.ltssm_disp() {
            vprint!("---> Recovery RcvrCfg (node {})\n", node);
        }
        self.reset_event_count(IDL);
        self.reset_event_count(TS2_ID);

        // Send TS2 ordered sets and look for TS2 training sequemces. Exit when 8 consecutive TS's received, and at least 16
        // have been sent after first sequence without interruption from an EIOS.
        let mut i = 0;
        let speed_ahead = ei && {
            let peek = self.get_ts(0);
            crate::ltssm_rate::negotiate_rate(gen_, peek.datarate) != entry_rate
        };
        if speed_ahead {
            // TS2s with speed_change to send: 32 at the 8b/10b rates, 128 above (the coding of the rate being left)
            let need = if ts_rate_to_gen(entry_rate) <= PcieGen::Gen2 { 32 } else { 128 };
            self.rcvr_cfg_speed(ts_rate, auto_flag, need).await;
        } else {
            loop {
                if auto_flag {
                    self.send_ts_rec(TS2_ID, ts_rate, false, true).await;
                } else {
                    self.send_ts_gen(TS2_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, self.ltssm_ts_ctl, ts_rate).await;
                }
                self.read_event_count(TS2_ID, &mut ts2_count);
                self.read_event_count(IDL, &mut idl_count);
                if idl_count[0] != 0 || (ts2_count[0] == 0) {
                    i = 0;
                    self.reset_event_count(IDL);
                    self.reset_event_count(TS2_ID);
                } else {
                    i += 1;
                }

                if !((ts2_count[0] < 8) || (i < 16)) {
                    break;
                }
            }
        }

        let ts_status = self.get_ts(0);
        self.ltssm_tx_n_fts = ts_status.n_fts;
        self.ltssm_x.partner_auto = ts_status.datarate & TS_DATA_RATE_CHANGE_AUTO != 0;

        // --- Gen3+ rate negotiation + Recovery.Equalization (additive) ---
        // Commit the slower (min) of our local target rate and the rate the remote advertised in its TS data-rate symbol.
        // Only when a Gen3+ rate is committed do we run the Equalization phases. For a committed Gen1/Gen2 rate this whole
        // block is a no-op (no extra TS, no prints, no state change).
        let mut link_rate = crate::ltssm_rate::negotiate_rate(gen_, ts_status.datarate);
        let mut did_speed_ei = false;
        if ei && link_rate != entry_rate {
            link_rate = self.recovery_speed(entry_rate, link_rate, ts_rate).await;
            did_speed_ei = true;
        }
        if link_rate != self.ltssm_x.obs.rate.get() {
            // Recovery.Speed (the Gen3+ rates run Recovery.Equalization after it, at the new rate)
            self.obs(0x0c);
            self.ltssm_x.obs.rate.set(link_rate);
        }
        {
            let committed_rate = link_rate;

            // Flit Mode is negotiated iff BOTH ends advertised Flit Mode Supported (Symbol 4 bit 0): our committed rate
            // symbol AND the peer's advertised rate symbol. Observational.
            {
                let both = (committed_rate & MODTS_RATE_FLIT_MODE_SUP) != 0 && (ts_status.datarate & MODTS_RATE_FLIT_MODE_SUP) != 0;
                self.ltssm_flit_mode_nego = i32::from(both);
                if both && self.ltssm_disp() {
                    vprint!("---> Flit Mode negotiated on the wire (both ends set Flit Mode Supported) (node {})\n", node);
                }
            }

            if is_gen3_plus(committed_rate) {
                // Recovery.Speed: the link changes speed here, so the equalization phases run at the new rate (the
                // 128b/130b coding switch of the engine itself follows `commit_data_rate` after them)
                self.obs(0x0c);
                self.ltssm_x.obs.rate.set(committed_rate);
                if self.ltssm_disp() {
                    vprint!("---> Recovery: negotiated data rate 0x{:02x} (node {})\n", (committed_rate & TS_DATA_RATE_MASK) as u32, node);
                }

                self.recovery_equalization(committed_rate).await;

                // Stash the committed rate so the encoder/scrambler switch (keyed on usrconf.Use128b130b) can pick it up.
                self.commit_data_rate(committed_rate);

                // At a committed Gen6+ rate, run the Gen6 link negotiation extras live -- width/rate degradation policy
                // (Gen6Degrade over the usable-lane mask) and the CXL alternate-protocol selection. GATED on IS_GEN6_PLUS so
                // Gen1-5 link-up is byte-identical.
                if is_gen6_plus(committed_rate) {
                    // Negotiate the Gen6 link config from the live policy and APPLY it to queryable link state
                    // (GetGen6NegoWidth / GetGen6AltProto), not just log it. (The physical PHY stays fixed-width in the
                    // back-to-back testbench, so the datapath keeps transacting.)
                    let lane_ok: u32 = (1u32.wrapping_shl(self.ltssm_max_link_width as u32).wrapping_sub(1) & 0xffff) & !(self.ltssm_gen6_lane_fail as u32);
                    let want = Gen6LinkConfig { width: self.ltssm_max_link_width, ts_rate: committed_rate };
                    let deg = gen6_degrade(want, lane_ok, 1);
                    // Alternate-protocol negotiation. Each end supplies its OWN advertised bitmap so the AND is meaningful.
                    //
                    // HONEST LIMITATION: on the legacy path the advertisement is NOT carried on the wire; the peer's
                    // advertisement is read directly from the partner node's knob. The pairing is node^1, which is exactly
                    // how the back-to-back testbenches are wired (node 0 <-> node 1). If the partner index is out of range,
                    // fall back to this node's own advertisement.
                    let peer = node ^ 1;
                    let local_adv = self.ltssm_gen6_altproto_adv;
                    let altp: u8 = if self.get_mod_ts_alt_proto() != 0 {
                        // SPEC-TRUE PATH (4.2.5.2 pp.428-431). The exchange itself already happened ON THE WIRE in
                        // Configuration.Lanenum.Wait; this simply consumes the latched result. -1 means Configuration did
                        // not run the exchange this link-up (e.g. the knob was set after training), so fall back to PCIe
                        // rather than silently inventing a protocol.
                        if self.ltssm_modts_result >= 0 { self.ltssm_modts_result as u8 } else { ALTP_PCIE }
                    } else {
                        // LEGACY out-of-band path. Reads the partner NODE's knob directly (node^1), which only works because
                        // both link ends live in one process (here: the shared advertisement board).
                        let remote_adv = if peer >= 0 && (peer as usize) < VP_MAX_NODES {
                            self.ltssm_x.altproto_adv_board.borrow()[peer as usize]
                        } else {
                            local_adv
                        };
                        gen6_alt_proto_negotiate(local_adv as u8, remote_adv as u8)
                    };
                    // (CONFIG_TL_NEGOTIATE_WIDTH: Configuration already settled the width; a failure after it is not acted on)
                    self.ltssm_gen6_nego_width = if self.usrconf.negotiate_width != 0 { deg.width.min(self.link_width) } else { deg.width }; // applied to link state
                    self.ltssm_gen6_altproto = i32::from(altp); // applied to link state
                    if self.ltssm_disp() {
                        // Print the ACTUAL negotiated CXL sub-protocols.
                        let protostr = gen6_proto_str(altp);
                        vprint!(
                            "---> Gen6 link config APPLIED (node {}): nego width x{} (from 0x{:04x} fail mask), rate 0x{:02x}, protocol {}\n",
                            node,
                            deg.width,
                            self.ltssm_gen6_lane_fail as u32,
                            (committed_rate & TS_DATA_RATE_MASK) as u32,
                            protostr
                        );
                    }
                }
            }
        }

        // Opt-in (CONFIG_TL_ALLOW_DOWNSHIFT, docs/design/pcie-downshift.md): a rate below the one the link entered Recovery at
        // also switches the coding back. Strictly a no-op for a same-rate or upward change, so every other path is unchanged.
        if self.usrconf.allow_downshift != 0 && ts_rate_to_gen(link_rate) < ts_rate_to_gen(entry_rate) && !did_speed_ei {
            self.downshift_commit(link_rate).await;
        }

        // If we're updating (C: `if (0 && change_config)`: never taken)

        // --- Idle ---
        // (not for a width change, `ltssm_change_width`: Recovery.RcvrCfg leads to Configuration, which does not wait for idle data
        // the partner may already have stopped sending; the RcvrCfg exit depends on this end's own count of TS2s sent, so it needs no
        // alignment with the partner)
        if !self.ltssm_x.reconfig {
            self.obs(0x0e);
            if self.ltssm_disp() {
                vprint!("---> Recovery Idle (node {})\n", node);
            }
            i = 0;
            self.reset_event_count(0);
            loop {
                self.send_idle(1).await;
                self.read_event_count(0, &mut ts2_count);

                if ts2_count[0] != 0 {
                    i += 1;
                }
                if !(i < 16 || ts2_count[0] < 8) {
                    break;
                }
            }
        }

        // Link Status events: a speed change this end or the partner asked for autonomously (Link Autonomous Bandwidth Status).
        // Observation only; the PCI Express capability's reader takes them.
        if link_rate != entry_rate && (self.ltssm_x.change_auto || self.ltssm_x.partner_auto) {
            let o = &self.ltssm_x.obs;
            o.bw_events.set(o.bw_events.get() | crate::ltssm::BW_AUTONOMOUS);
        }
        self.obs_l0(link_rate);
        if self.ltssm_disp() {
            vprint!("---> Leaving Recovery (node {})\n", node);
        }
        // Exit to L0
        LTSSM_L0
    }

    // C: ltssm.c:Disabled
    /// Disabled: 16 TS1s with Disable Link set, the EIOS exit handshake with the lanes still active, then electrical idle;
    /// exits to Detect.
    pub(crate) async fn disabled(&mut self, gen_: i32) -> i32 {
        let node = self.ltssm_node();
        let mut wdog = 0; // LTSSM substate watchdog (spec 4.2.6)
        let mut idl_count = [0u32; MAX_LINK_WIDTH];
        let is_gen2 = gen_ & 0x4 != 0;

        self.obs(0x20);
        if self.ltssm_disp() {
            vprint!("---> Disabled (node {})\n", node);
        }

        self.reset_event_count(IDL);
        // Transmit 16 TS1 OS's with disabled set
        for _ in 0..16 {
            self.send_ts(TS1_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, TS_CNTL_DISABLE_LINK, is_gen2).await;
        }

        // EIOS exit handshake -- performed with the lanes still ACTIVE. When both ends drive Disabled symmetrically each end
        // must see a peer EIOS to leave. Two things make this skew-robust: (1) keep transmitting EIOS every iteration, and
        // (2) do it BEFORE dropping to electrical idle -- an EIOS sent once the lanes are already idle (LINK_STATE=0xffff) is
        // not received/counted by the peer. Only after the handshake are the lanes idled.
        loop {
            self.read_event_count(IDL, &mut idl_count);
            self.send_os(IDL).await;
            if !(idl_count[0] == 0 && self.ltssm_watchdog(&mut wdog, LTSSM_SUBSTATE_TIMEOUT, "Disabled") == 0) {
                break;
            }
        }

        // Handshake done: now drop the lanes to electrical idle for the quiet period.
        self.port.access_now(LINK_STATE, 0xffff, true);

        // Send a random amount of idles (i.e. wait for a set time---this link is electrically idle)
        // (C: rand_idle = (PcieRand(node) % 1000) + 25; commented out)
        let rand_idle = 100;

        if self.ltssm_disp() {
            vprint!("---> Waiting for {} ticks (node {})\n", rand_idle, node);
        }
        self.send_idle(rand_idle).await;

        if self.ltssm_disp() {
            vprint!("---> Leaving Disabled for Detect (node {})\n", node);
        }

        LTSSM_DETECT
    }

    // C: ltssm.c:Loopback
    /// Loopback (Entry: TS1+Loopback handshake, Active, Exit: the EIOS handshake then electrical idle); exits to Detect.
    pub(crate) async fn loopback(&mut self, gen_: i32) -> i32 {
        let node = self.ltssm_node();
        let mut wdog = 0; // LTSSM substate watchdog (spec 4.2.6)
        let mut count = [0u32; MAX_LINK_WIDTH];
        let mut ts_status: Ts;
        let is_gen2 = gen_ & 0x4 != 0;

        self.obs(0x21);
        if self.ltssm_disp() {
            vprint!("---> Loopback (node {})\n", node);
        }

        // ---- Loopback.Entry ----

        self.reset_event_count(TS1_ID);

        // Transmit TS1s OS's with loopback set until a TS1 with loopback set is received
        loop {
            self.send_ts(TS1_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, TS_CTL_LOOPBACK, is_gen2).await;
            self.read_event_count(TS1_ID, &mut count);
            ts_status = self.get_ts(0);
            if self.ltssm_disp() {
                vprint!("count[0] = {:x} ts_status.control = {:x}\n", count[0], ts_status.control as u32);
            }
            if !((count[0] == 0 || (ts_status.control & TS_CNTL_LOOPBACK) == 0) && self.ltssm_watchdog(&mut wdog, LTSSM_SUBSTATE_TIMEOUT, "Loopback.Entry") == 0) {
                break;
            }
        }

        // ---- Loopback.Active ----
        self.obs(0x22);
        if self.ltssm_disp() {
            vprint!("---> Loopback.Active (node {})\n", node);
        }

        // Stay in Loopback.Active for a while
        for _ in 0..64 {
            self.send_ts(TS1_ID, ENABLE_LANENUMS, self.ltssm_linknum, self.ltssm_n_fts, TS_CTL_LOOPBACK, is_gen2).await;
        }

        // ---- Loopback.Exit ----

        self.obs(0x23);
        if self.ltssm_disp() {
            vprint!("---> Loopback.Exit (node {})\n", node);
        }
        self.reset_event_count(IDL);

        // EIOS exit handshake -- performed with the lanes still ACTIVE. With both ends driving Loopback symmetrically each
        // end must observe a peer EIOS to leave Loopback.Exit: keep transmitting EIOS every iteration, and do it BEFORE
        // dropping to electrical idle. Only after the handshake are the lanes idled.
        loop {
            self.read_event_count(IDL, &mut count);
            self.send_os(IDL).await;
            if !(count[0] == 0 && self.ltssm_watchdog(&mut wdog, LTSSM_SUBSTATE_TIMEOUT, "Loopback.Exit") == 0) {
                break;
            }
        }

        // Handshake done: now drop the lanes to electrical idle for the quiet period.
        self.port.access_now(LINK_STATE, 0xffff, true);

        // Send a random amount of idles (i.e. wait for a set time---this link is electrically idle)
        // (C: rand_idle = (PcieRand(node) % 1000) + 25; commented out)
        let rand_idle = 1000;

        if self.ltssm_disp() {
            vprint!("---> Waiting for {} ticks (node {})\n", rand_idle, node);
        }
        self.send_idle(rand_idle).await;

        if self.ltssm_disp() {
            vprint!("---> Leaving Loopback for Detect (node {})\n", node);
        }

        LTSSM_DETECT
    }

    // C: ltssm.c:HotReset
    /// Hot Reset: at least two TS1s with the Hot Reset control bit; exits to Detect.
    pub(crate) async fn hot_reset(&mut self, hot_reset_to: i32, gen_: i32) -> i32 {
        let mut loops = hot_reset_to;

        if loops < 2 {
            loops = 2;
        }

        self.obs(0x27);
        for _ in 0..loops {
            self.send_ts(TS1_ID, 0, self.ltssm_linknum, self.ltssm_n_fts, TS_CNTL_HOT_RESET, gen_ & 0x4 != 0).await;
        }

        LTSSM_DETECT
    }

    // C: ltssm.c:SendEiosq
    /// Electrical Idle Ordered Set Sequence (spec 4.2.5.3 p.431): ONE EIOS at 2.5/8/16/32/64 GT/s, TWO consecutive EIOSs at
    /// 5.0 GT/s only. Must precede every entry to Electrical Idle unless otherwise specified.
    pub(crate) async fn send_eiosq(&mut self) {
        self.send_os(IDL).await;
        if (self.ltssm_committed_rate & TS_DATA_RATE_MASK) == TS_DATA_RATE_GEN2 {
            self.send_os(IDL).await; // second EIOS, 5.0 GT/s only
        }
    }

    // C: ltssm.c:L1
    /// L1: EIOSQ, lanes to electrical idle for at least 30 ticks; exits to Recovery.
    pub(crate) async fn l1(&mut self, time_in_l1_param: i32) -> i32 {
        let mut time_in_l1 = time_in_l1_param;

        if time_in_l1 < 30 {
            time_in_l1 = 30;
        }

        // Spec 4.2.5.3 p.431: an EIOSQ must always precede Electrical Idle entry.
        self.obs(0x17);
        self.send_eiosq().await;
        self.obs(0x18);

        // Shut down the lanes
        self.port.access_now(LINK_STATE, 0xffff, true);

        // Stay in L1 state for a minimum amount of time
        self.send_idle(time_in_l1).await;

        LTSSM_RECOVERY
    }

    // C: ltssm.c:L2
    /// L2: EIOSQ, lanes to electrical idle for at least 10 ticks; exits to Detect.
    pub(crate) async fn l2(&mut self, time_in_l2_param: i32) -> i32 {
        let mut time_in_l2 = time_in_l2_param;

        if time_in_l2 < 10 {
            time_in_l2 = 10;
        }

        // Spec 4.2.5.3 p.431: EIOSQ must precede Electrical Idle (round-5 F1).
        self.send_eiosq().await;

        // Shut down the lanes
        self.port.access_now(LINK_STATE, 0xffff, true);

        // Stay in L2 state for a minimum amount of time
        self.send_idle(time_in_l2).await;

        LTSSM_DETECT
    }

    // C: ltssm.c:LinkState
    /// Top level LTSSM state machine function: runs one state and returns the next.
    pub(crate) async fn link_state(&mut self, ltssm_state: i32, target_state: i32, link_width: i32, gen_: i32) -> i32 {
        // C-BUG: `active_lanes` is a local of this function, so the Polling result never reaches Configuration (a separate
        // call); Configuration always sees 0 (link width 1).
        let mut active_lanes = [0i32; 1];

        match ltssm_state {
            LTSSM_DETECT => return self.detect(link_width).await,
            LTSSM_POLLING => return self.polling(&mut active_lanes, gen_).await,
            LTSSM_CONFIG => return self.configuration(active_lanes[0], gen_, target_state).await,
            LTSSM_DISABLED => return self.disabled(gen_).await,
            LTSSM_LOOPBACK => return self.loopback(gen_).await,
            LTSSM_HOTRESET => return self.hot_reset(LTSSM_SET_MINIMUM, gen_).await,
            LTSSM_L1 => return self.l1(LTSSM_SET_MINIMUM).await,
            LTSSM_L2 => return self.l2(LTSSM_SET_MINIMUM).await,
            LTSSM_RECOVERY => return self.recovery(gen_, target_state).await,
            _ => {
                // LTSSM_L0s and anything else
                vprint!("LinkState(): ***Error: InitLink() reached unsupported or invalid LTSSM state ({})\n", ltssm_state);
                self.port.stop(PVH_FATAL);
                return ltssm_state;
            }
        }
    }

    // C: ltssm.c:InitLinkGen
    /// Exported user function to initiate a PCIe link initialisation, targeting data rate `gen_` (a TS data rate).
    pub async fn init_link_gen(&mut self, link_width: i32, gen_: i32) {
        let mut ltssm_state = LTSSM_DETECT;
        let mut done_recovery = false;

        loop {
            ltssm_state = self.link_state(ltssm_state, LTSSM_L0, link_width, gen_).await;
            // (a fatal stop in LinkState: C never returns from that exchange)
            if self.port.stopped() {
                return;
            }

            // For a Gen3+ target rate the initial Detect->Polling->Config walk trains the link to L0 at the default (Gen1)
            // rate; the speed change to 8 GT/s and the Recovery.Equalization phase exchange happen in Recovery, exactly as on
            // real silicon. So on first reaching L0 with a Gen3+ target, divert once through Recovery -- then return to L0.
            // For Gen1/Gen2 this is skipped entirely.
            if ltssm_state == LTSSM_L0 && is_gen3_plus(gen_) && !done_recovery {
                done_recovery = true;
                ltssm_state = LTSSM_RECOVERY;
            }
            if ltssm_state == LTSSM_L0 {
                break;
            }
        }

        // Record the rate the link came up at so retrain/L1 recover at this rate.
        self.ltssm_committed_rate = gen_;
    }

    // C: ltssm.c:InitLink
    /// Exported user function: link initialisation at Gen1.
    pub async fn init_link(&mut self, link_width: i32) {
        self.init_link_gen(link_width, TS_DATA_RATE_GEN1).await;
    }

    // C: ltssm.c:LtssmChangeRate
    /// Exported user function for a *dynamic*, software-initiated link speed change while the link is already operating at
    /// L0: drives L0 -> Recovery -> L0 with the new target `gen_`, reusing Recovery() unchanged (NegotiateRate +
    /// Recovery.Equalization + CommitDataRate). Both back-to-back nodes call this symmetrically.
    pub async fn ltssm_change_rate(&mut self, gen_: i32) {
        let node = self.ltssm_node();
        let mut ltssm_state = LTSSM_RECOVERY;

        // Update this end's RECEIVER'S precoding *request* to match the new target rate (Gen5 requests precoding by
        // default; lower rates do not). Deliberately do NOT touch the live Use128b130b selection here: CommitDataRate
        // performs the atomic coding switch at the end of Recovery in lockstep on both ends.
        self.configure_pcie(if ts_rate_to_gen(gen_) >= PcieGen::Gen5 { CONFIG_ENABLE_PRECODING } else { CONFIG_DISABLE_PRECODING }, 0);

        if self.ltssm_disp() {
            vprint!("---> LtssmChangeRate: L0 -> Recovery, target data rate 0x{:02x} (node {})\n", (gen_ & TS_DATA_RATE_MASK) as u32, node);
        }

        // Drive L0 -> Recovery -> L0. Recovery() always returns LTSSM_L0; the loop mirrors InitLinkGen() and tolerates any
        // future intermediate state.
        loop {
            ltssm_state = self.link_state(ltssm_state, LTSSM_L0, self.ltssm_max_link_width, gen_).await;
            if self.port.stopped() {
                return;
            }
            if ltssm_state == LTSSM_L0 {
                break;
            }
        }

        // Record the now-committed rate so a later retrain/L1 recovers at this rate. (A speed change that fell back under
        // CONFIG_TL_SPEED_EI left the link at the rate it came from: that is the rate to recover at, not the failed target.)
        self.ltssm_committed_rate = if std::mem::take(&mut self.ltssm_x.fell_back) { self.ltssm_x.obs.rate.get() } else { gen_ };

        if self.ltssm_disp() {
            vprint!("---> LtssmChangeRate: back at L0 (node {})\n", node);
        }
    }

    /// Why this end may not ask for an autonomous speed (`speed`) or width change now, `None` when it may (`CONFIG_TL_AUTONOMOUS`
    /// is on and the capability's Hardware Autonomous Speed Disable (Link Control 2 bit 5) / Hardware Autonomous Width Disable
    /// (Link Control bit 9) is clear). The capability is read from this engine's own configuration space.
    ///
    /// Hardware Autonomous Width Disable refuses only a width **reduction**: "A Port must not initiate reducing the Link width for
    /// reasons other than reliability if the Hardware Autonomous Width Disable bit ... is set" (PCIe Base 6.0 4.2.7.5, L0), and
    /// an up-size to the fully configured width stays allowed (4.2.7.5, L0p rules); `narrower` is that fact for a width request.
    /// Hardware Autonomous Speed Disable refuses every autonomous speed change (7.5.3.x Link Control 2 bit 5).
    pub fn autonomous_refusal(&mut self, speed: bool, narrower: bool) -> Option<&'static str> {
        let cap = self.usrconf.autonomous as u32;
        if cap == 0 {
            return Some("CONFIG_TL_AUTONOMOUS is off");
        }
        if speed && self.read_config_space(cap + 0x30) & (1 << 5) != 0 {
            return Some("Hardware Autonomous Speed Disable is set");
        }
        if !speed && narrower && self.read_config_space(cap + 0x10) & (1 << 9) != 0 {
            return Some("Hardware Autonomous Width Disable is set");
        }
        None
    }

    /// Opt-in (`CONFIG_TL_AUTONOMOUS`): this end asks for a speed change to `gen_` on its own account (bandwidth or power, not
    /// reliability). Its training sequences carry the Autonomous Change bit and, when the rate changes, the Link Status event
    /// of `LtssmObs::bw_events` (both ends) is Link Autonomous Bandwidth Status (only). Refused
    /// (returns false, nothing runs) when `autonomous_refusal` says so. The partner runs its half with `ltssm_change_rate` at the
    /// same time, as for any speed change.
    pub async fn ltssm_autonomous_change(&mut self, gen_: i32) -> bool {
        if let Some(why) = self.autonomous_refusal(true, false) {
            if self.ltssm_disp() {
                vprint!("---> LtssmAutonomousChange: refused, {} (node {})\n", why, self.ltssm_node());
            }
            return false;
        }
        self.ltssm_x.change_auto = true;
        self.ltssm_change_rate(gen_).await;
        self.ltssm_x.change_auto = false;
        true
    }

    /// Opt-in (`CONFIG_TL_AUTONOMOUS`, needs `CONFIG_TL_NEGOTIATE_WIDTH`): this end asks for a width change to `width` on its own
    /// account. Refused when `autonomous_refusal` says so. The partner runs its half with `ltssm_change_width(width, false)`.
    pub async fn ltssm_autonomous_width(&mut self, width: i32) -> bool {
        if let Some(why) = self.autonomous_refusal(false, width < self.link_width) {
            if self.ltssm_disp() {
                vprint!("---> LtssmAutonomousWidth: refused, {} (node {})\n", why, self.ltssm_node());
            }
            return false;
        }
        self.ltssm_change_width(width, true).await;
        true
    }

    /// Opt-in (`CONFIG_TL_NEGOTIATE_WIDTH`): change the width of the running link to at most `width` lanes (narrower, or wider
    /// again up to the ports'): L0 -> Recovery -> Configuration -> L0 at the rate the link runs at. Both ends call it with the same
    /// width. `autonomous` marks the training sequences with the Autonomous Change bit. The lanes outside the new width go to
    /// electrical idle at the end of Configuration (`configuration`), as at the first training.
    pub async fn ltssm_change_width(&mut self, width: i32, autonomous: bool) {
        let node = self.ltssm_node();
        if self.usrconf.negotiate_width == 0 {
            vprint!("LtssmChangeWidth: ***Error --- a width change needs CONFIG_TL_NEGOTIATE_WIDTH at node {}\n", node);
            self.port.stop(PVH_FATAL);
            return;
        }
        if self.ltssm_disp() {
            vprint!("---> LtssmChangeWidth: L0 -> Recovery -> Configuration -> L0, at most x{} (node {})\n", width, node);
        }
        self.ltssm_x.width_cap = width;
        self.ltssm_x.reconfig = true;
        self.ltssm_x.change_auto = autonomous;
        // every lane of the port drives again for the re-negotiation
        self.link_width = self.port.params().link_width as i32;
        self.port.access_now(LINK_STATE, (!self.ltssm_max_link_mask as u32) & 0xffff, true);
        let rate = self.ltssm_committed_rate;
        let _ = self.recovery(rate, LTSSM_L0).await;
        if self.port.stopped() {
            return;
        }
        let _ = self.configuration(0, rate, LTSSM_L0).await;
        if self.ltssm_x.change_auto || self.ltssm_x.partner_auto {
            let o = &self.ltssm_x.obs;
            o.bw_events.set(o.bw_events.get() | BW_AUTONOMOUS);
        }
        self.ltssm_x.width_cap = 0;
        self.ltssm_x.reconfig = false;
        self.ltssm_x.change_auto = false;
        if self.ltssm_disp() {
            vprint!("---> LtssmChangeWidth: back at L0, x{} (node {})\n", self.link_width, node);
        }
    }

    // C: ltssm.c:LtssmRetrain
    /// Exported user function modelling the PCIe "Retrain Link" bit: L0 -> Recovery -> L0 at the *current* committed rate
    /// (re-equalizes at a Gen3+ rate; the 128b/130b coding does not flip).
    pub async fn ltssm_retrain(&mut self) {
        if self.ltssm_disp() {
            vprint!(
                "---> LtssmRetrain: re-equalize/retrain at current data rate 0x{:02x} (node {})\n",
                (self.ltssm_committed_rate & TS_DATA_RATE_MASK) as u32,
                self.ltssm_node()
            );
        }

        self.ltssm_change_rate(self.ltssm_committed_rate).await;
    }

    // C: ltssm.c:LtssmHotReset
    /// Exported user function modelling an in-band Hot Reset initiated from L0: L0 -> HotReset -> Detect -> Polling ->
    /// Configuration -> L0, a full re-train at Gen1; the committed rate is reset to Gen1.
    pub async fn ltssm_hot_reset(&mut self) {
        let node = self.ltssm_node();
        let mut ltssm_state = LTSSM_HOTRESET;

        if self.ltssm_disp() {
            vprint!("---> LtssmHotReset: L0 -> HotReset -> Detect (full retrain) (node {})\n", node);
        }

        // HotReset() returns LTSSM_DETECT; the subsequent Detect/Polling/Config walk drives back to L0 at the default Gen1
        // rate.
        loop {
            ltssm_state = self.link_state(ltssm_state, LTSSM_L0, self.ltssm_max_link_width, TS_DATA_RATE_GEN1).await;
            if self.port.stopped() {
                return;
            }
            if ltssm_state == LTSSM_L0 {
                break;
            }
        }

        // Hot reset re-trains at the default rate.
        self.ltssm_committed_rate = TS_DATA_RATE_GEN1;

        if self.ltssm_disp() {
            vprint!("---> LtssmHotReset: back at L0 (Gen1) (node {})\n", node);
        }
    }

    // C: ltssm.c:LtssmL1Entry
    /// Exported user function modelling ASPM/PCI-PM L1 low-power entry and exit from L0: L0 -> L1 (electrical idle dwell)
    /// -> Recovery -> L0 at the current committed rate (state-machine drive only; the PM DLLP handshake is the caller's).
    pub async fn ltssm_l1_entry(&mut self) {
        let node = self.ltssm_node();

        if self.ltssm_disp() {
            vprint!("---> LtssmL1Entry: L0 -> L1 -> Recovery -> L0 (node {})\n", node);
        }

        // L1 entry: L1() drives the lanes to electrical idle for a minimum dwell and returns LTSSM_RECOVERY (the L1 exit
        // path).
        let mut ltssm_state = self.link_state(LTSSM_L1, LTSSM_L0, self.ltssm_max_link_width, self.ltssm_committed_rate).await;

        // L1 left the local TX lanes in electrical idle (LINK_STATE = 0xffff) and Recovery() does not itself re-enable
        // them, so explicitly bring the active lanes back up before driving Recovery -- otherwise the Recovery TS never reach
        // the peer and both ends deadlock in RcvrLock.
        self.port.access_now(LINK_STATE, (!self.ltssm_max_link_mask as u32) & 0xffff, true);

        // L1 exit: Recovery() retrains at the current committed rate back to L0.
        loop {
            ltssm_state = self.link_state(ltssm_state, LTSSM_L0, self.ltssm_max_link_width, self.ltssm_committed_rate).await;
            if self.port.stopped() {
                return;
            }
            if ltssm_state == LTSSM_L0 {
                break;
            }
        }

        if self.ltssm_disp() {
            vprint!("---> LtssmL1Entry: back at L0 (node {})\n", node);
        }
    }

    // C: ltssm.c:LtssmEnterL0s
    /// Exported user function modelling fast L0s entry and exit from L0 -- the link stays UP: EIOSQ, a brief
    /// electrical-idle dwell, re-enable the lanes, then the partner's N_FTS FTSs and a SKP (the fast re-lock). Refused in
    /// Flit Mode (spec p.623).
    pub async fn ltssm_enter_l0s(&mut self) {
        let node = self.ltssm_node();
        // Round-5 F4: L0s exit must send the number of FTSs the LINK PARTNER requested (captured from its TS), not this
        // node's own advertised value.
        let mut n_fts = self.ltssm_tx_n_fts;

        if n_fts < 1 {
            n_fts = 1;
        }

        // Spec p.623: "Flit Mode does not support L0s" -- refuse rather than silently drive a Gen6 flit link into an
        // unsupported state.
        if is_gen6_plus(self.ltssm_committed_rate) {
            vprint!("LtssmEnterL0s: ***Warning --- L0s is not supported in Flit Mode (spec p.623); ignored at node {}\n", node);
            return;
        }

        if self.ltssm_disp() {
            vprint!("---> LtssmEnterL0s: L0 -> L0s -> L0 (fast low-power, link stays up) (node {})\n", node);
        }

        // EIOSQ marks entry into L0s electrical idle (two EIOSs at 5.0 GT/s).
        self.send_eiosq().await;

        // Drive the active lanes to electrical idle for a brief dwell.
        self.port.access_now(LINK_STATE, 0xffff, true);
        self.send_idle(8).await;

        // L0s exit: re-enable the active lanes, then send N_FTS Fast Training Sequences and a SKP OS so the receiver
        // re-locks -- the L0s fast exit.
        self.port.access_now(LINK_STATE, (!self.ltssm_max_link_mask as u32) & 0xffff, true);

        for _ in 0..n_fts {
            self.send_os(FTS).await;
        }
        self.send_os(SKP).await;

        if self.ltssm_disp() {
            vprint!("---> LtssmEnterL0s: back at L0 (node {})\n", node);
        }
    }

    // C: ltssm.c:LtssmLoopback
    /// Exported user function driving the LTSSM into Loopback test mode from L0; exits to Detect (link down: the caller
    /// re-runs InitLink()/InitLinkGen()).
    pub async fn ltssm_loopback(&mut self) {
        let node = self.ltssm_node();
        if self.ltssm_disp() {
            vprint!("---> LtssmLoopback: L0 -> Loopback -> Detect (link down) (node {})\n", node);
        }

        // Loopback() returns LTSSM_DETECT with the lanes parked in electrical idle.
        let _ = self.link_state(LTSSM_LOOPBACK, LTSSM_L0, self.ltssm_max_link_width, self.ltssm_committed_rate).await;

        if self.ltssm_disp() {
            vprint!("---> LtssmLoopback: link down at Detect; call InitLink() to recover (node {})\n", node);
        }
    }

    // C: ltssm.c:LtssmLinkDisable
    /// Exported user function driving the LTSSM into the Disabled state from L0 (the Link Disable control bit); exits to
    /// Detect (link down: the caller re-runs InitLink()/InitLinkGen()).
    pub async fn ltssm_link_disable(&mut self) {
        let node = self.ltssm_node();
        if self.ltssm_disp() {
            vprint!("---> LtssmLinkDisable: L0 -> Disabled -> Detect (link down) (node {})\n", node);
        }

        // Disabled() returns LTSSM_DETECT with the lanes parked in electrical idle.
        let _ = self.link_state(LTSSM_DISABLED, LTSSM_L0, self.ltssm_max_link_width, self.ltssm_committed_rate).await;

        if self.ltssm_disp() {
            vprint!("---> LtssmLinkDisable: link down at Detect; call InitLink() to recover (node {})\n", node);
        }
    }

    // C: ltssm.c:LtssmEnterL2
    /// Exported user function driving the LTSSM into the L2 deep power-down state from L0; exits to Detect (link down: the
    /// caller re-runs InitLink()/InitLinkGen()).
    pub async fn ltssm_enter_l2(&mut self) {
        let node = self.ltssm_node();
        if self.ltssm_disp() {
            vprint!("---> LtssmEnterL2: L0 -> L2 -> Detect (deep power-down, link down) (node {})\n", node);
        }

        // L2() returns LTSSM_DETECT with the lanes parked in electrical idle.
        let _ = self.link_state(LTSSM_L2, LTSSM_L0, self.ltssm_max_link_width, self.ltssm_committed_rate).await;

        if self.ltssm_disp() {
            vprint!("---> LtssmEnterL2: link down at Detect; call InitLink() to recover (node {})\n", node);
        }
    }

    // C: ltssm.c:ConfigLinkInit
    /// Unless specified as a 'no change', update the configurations for this node with limiting masks to avoid bad values.
    pub fn config_link_init(&mut self, cfg: crate::ltssm::ConfigLinkInit) {
        self.ltssm_linknum = link_init_field(self.ltssm_linknum, cfg.ltssm_linknum, 0xff);
        self.ltssm_n_fts = link_init_field(self.ltssm_n_fts, cfg.ltssm_n_fts, 0xff);
        self.ltssm_ts_ctl = link_init_field(self.ltssm_ts_ctl, cfg.ltssm_ts_ctl, TS_CNTL_MAX_VALUE);
        self.ltssm_detect_quiet_to = link_init_field(self.ltssm_detect_quiet_to, cfg.ltssm_detect_quiet_to, -1);
        self.ltssm_enable_tests = link_init_field(self.ltssm_enable_tests, cfg.ltssm_enable_tests, -1);
        self.ltssm_force_tests = link_init_field(self.ltssm_force_tests, cfg.ltssm_force_tests, -1);
        self.ltssm_poll_tx_count = link_init_field(self.ltssm_poll_tx_count, cfg.ltssm_poll_active_tx_count, -1);
        self.ltssm_disable_disp_state = link_init_field(self.ltssm_disable_disp_state, cfg.ltssm_disable_disp_state, -1);
    }

    // C: ltssm.c:ConfigurePcieLtssm
    /// API function to configure the LTSSM (the CONFIG_LTSSM_* `config_t` types).
    pub fn configure_pcie_ltssm(&mut self, type_: i32, value: i32) {
        let mut ltssm_cfg = ConfigLinkInit::default();
        let ltssm_cfg_updated;

        match type_ {
            CONFIG_LTSSM_LINKNUM => {
                ltssm_cfg.ltssm_linknum = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_N_FTS => {
                ltssm_cfg.ltssm_n_fts = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_TS_CTL => {
                ltssm_cfg.ltssm_ts_ctl = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_DETECT_QUIET_TO => {
                ltssm_cfg.ltssm_detect_quiet_to = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_ENABLE_TESTS => {
                ltssm_cfg.ltssm_enable_tests = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_FORCE_TESTS => {
                ltssm_cfg.ltssm_force_tests = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_POLL_ACTIVE_TX_COUNT => {
                ltssm_cfg.ltssm_poll_active_tx_count = value;
                ltssm_cfg_updated = true;
            }
            CONFIG_LTSSM_DISABLE_DISP_STATE => {
                ltssm_cfg.ltssm_disable_disp_state = value;
                ltssm_cfg_updated = true;
            }
            _ => {
                vprint!("ConfigurePcieLtssm: ***Error --- bad config type at node {}\n", self.ltssm_node());
                self.port.stop(PVH_FATAL);
                return;
            }
        }

        if ltssm_cfg_updated {
            self.config_link_init(ltssm_cfg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Params;
    use crate::exec::Runner;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Run `f` on a fresh engine (node `node`) inside a runner, and return what it produced. Only synchronous engine code
    /// runs here (the async LTSSM states call other groups' sends).
    fn with_engine<T: 'static>(node: u32, f: impl FnOnce(&mut Engine) -> T + 'static) -> T {
        let out: Rc<RefCell<Option<T>>> = Rc::new(RefCell::new(None));
        let o2 = out.clone();
        let mut r = Runner::new(Params { node, link_width: 16, ..Default::default() }, move |port| async move {
            let mut e = Engine::new(port);
            *o2.borrow_mut() = Some(f(&mut e));
        });
        r.clock(Default::default());
        out.take().expect("program ran")
    }

    #[test]
    fn config_constants_match_the_c_enum_and_headers() {
        // values printed from pcie.h / mod_ts.h by a compiled probe of the oracle headers
        assert_eq!(CONFIG_LTSSM_LINKNUM, 20);
        assert_eq!(CONFIG_LTSSM_DISABLE_DISP_STATE, 27);
        assert_eq!(CONFIG_DATA_RATE_GEN1, 39);
        assert_eq!(CONFIG_DATA_RATE_GEN7, 45);
        assert_eq!(CONFIG_ENABLE_PRECODING, 46);
        assert_eq!(CONFIG_DISABLE_128B130B, 49);
        assert_eq!(CONFIG_TX_PRECODE_ON, 88);
        assert_eq!(CONFIG_RX_DEPRECODE_OFF, 91);
        assert_eq!(ModTsApOutcome::Selected as i32, 1);
        assert_eq!(VP_MAX_NODES, 64);
    }

    #[test]
    fn gen3_plus_is_set_membership_on_the_rate_id() {
        for (g, want) in [(0x02, false), (0x06, false), (0x0e, true), (0x1e, true), (0x3e, true), (0x2f, true), (0x3f, true), (0x00, false), (0x04, false)] {
            assert_eq!(is_gen3_plus(g), want, "rate {g:#x}");
        }
        // the change-speed/auto flag bits are ignored
        assert!(is_gen3_plus(0x0e | 0x80 | 0x40));
        assert!(!is_gen3_plus(0x06 | 0x80));
    }

    #[test]
    fn configuration_link_width_ladder() {
        assert_eq!(config_link_width(0), 1);
        assert_eq!(config_link_width(0x1), 1);
        assert_eq!(config_link_width(0x3), 2);
        assert_eq!(config_link_width(0xf), 4);
        assert_eq!(config_link_width(0xff), 8);
        assert_eq!(config_link_width(0xffff), 16);
        // highest-priority bit wins, independent of the rest
        assert_eq!(config_link_width(0x8000), 16);
        assert_eq!(config_link_width(0x0082), 8);
        assert_eq!(config_link_width(0x000a), 4);
    }

    #[test]
    fn detect_lane_masks() {
        assert_eq!(link_mask(1), 0x1);
        assert_eq!(link_mask(4), 0xf);
        assert_eq!(link_mask(8), 0xff);
        assert_eq!(link_mask(16), 0xffff);
        assert_eq!(link_mask(0), 0);
        // (1 << 20) - 1 truncated to 16 bits
        assert_eq!(link_mask(20), 0xffff);
    }

    #[test]
    fn commit_data_rate_selects_the_config_of_the_rate() {
        assert_eq!(data_rate_config(0x02), CONFIG_DATA_RATE_GEN1);
        assert_eq!(data_rate_config(0x06), CONFIG_DATA_RATE_GEN2);
        assert_eq!(data_rate_config(0x0e), CONFIG_DATA_RATE_GEN3);
        assert_eq!(data_rate_config(0x1e), CONFIG_DATA_RATE_GEN4);
        assert_eq!(data_rate_config(0x3e), CONFIG_DATA_RATE_GEN5);
        assert_eq!(data_rate_config(0x2f), CONFIG_DATA_RATE_GEN6);
        assert_eq!(data_rate_config(0x3f), CONFIG_DATA_RATE_GEN7);
        // unknown encodings default to Gen1; flag bits are masked
        assert_eq!(data_rate_config(0x00), CONFIG_DATA_RATE_GEN1);
        assert_eq!(data_rate_config(0x0e | 0x80), CONFIG_DATA_RATE_GEN3);
    }

    #[test]
    fn recovery_advertises_the_legacy_rate_collapse_below_gen3() {
        assert_eq!(recovery_ts_rate(0x02), TS_DATA_RATE_GEN1);
        assert_eq!(recovery_ts_rate(0x06), TS_DATA_RATE_GEN2);
        assert_eq!(recovery_ts_rate(0x00), TS_DATA_RATE_GEN1);
        assert_eq!(recovery_ts_rate(0x04), TS_DATA_RATE_GEN2);
        assert_eq!(recovery_ts_rate(0x0e), 0x0e);
        assert_eq!(recovery_ts_rate(0x3e | 0x80), 0x3e | 0x80);
    }

    #[test]
    fn gen6_protocol_string_lists_the_negotiated_cxl_subprotocols() {
        assert_eq!(gen6_proto_str(ALTP_PCIE), "PCIe");
        assert_eq!(gen6_proto_str(ALTP_PCIE | ALTP_CXL_ALL), "CXL (io+cache+mem)");
        assert_eq!(gen6_proto_str(ALTP_CXL_IO | ALTP_CXL_MEM), "CXL (io+mem)");
        assert_eq!(gen6_proto_str(ALTP_CXL_IO), "CXL (io)");
    }

    #[test]
    fn link_init_fields_mask_or_keep() {
        assert_eq!(link_init_field(7, LINK_INIT_NO_CHANGE, 0xff), 7);
        assert_eq!(link_init_field(7, 0x1234, 0xff), 0x34);
        assert_eq!(link_init_field(7, 0x7f, TS_CNTL_MAX_VALUE), 0x3f);
        assert_eq!(link_init_field(7, 123456, -1), 123456);
        // -1 is the no-change marker even for unmasked fields
        assert_eq!(link_init_field(9, -1, -1), 9);
        assert_eq!(link_init_field(9, -2, -1), -2);
    }

    #[test]
    fn watchdog_fires_once_the_limit_is_passed() {
        let (fired_at, count) = with_engine(0, |e| {
            let mut c = 0;
            let mut fired_at = 0;
            for k in 1..=5 {
                if e.ltssm_watchdog(&mut c, 3, "Test") != 0 {
                    fired_at = k;
                    break;
                }
            }
            (fired_at, c)
        });
        assert_eq!(fired_at, 4);
        assert_eq!(count, 4);
    }

    #[test]
    fn config_link_init_and_configure_pcie_ltssm() {
        let got = with_engine(1, |e| {
            // defaults (LTSSM_ABBREVIATED)
            let d = (e.ltssm_linknum, e.ltssm_n_fts, e.ltssm_ts_ctl, e.ltssm_detect_quiet_to, e.ltssm_poll_tx_count);
            e.configure_pcie_ltssm(CONFIG_LTSSM_LINKNUM, 0x1a5);
            e.configure_pcie_ltssm(CONFIG_LTSSM_N_FTS, 0x10f);
            e.configure_pcie_ltssm(CONFIG_LTSSM_TS_CTL, 0xff);
            e.configure_pcie_ltssm(CONFIG_LTSSM_DETECT_QUIET_TO, 99999);
            e.configure_pcie_ltssm(CONFIG_LTSSM_ENABLE_TESTS, 3);
            e.configure_pcie_ltssm(CONFIG_LTSSM_FORCE_TESTS, 4);
            e.configure_pcie_ltssm(CONFIG_LTSSM_POLL_ACTIVE_TX_COUNT, 1024);
            e.configure_pcie_ltssm(CONFIG_LTSSM_DISABLE_DISP_STATE, 1);
            let a = (
                e.ltssm_linknum,
                e.ltssm_n_fts,
                e.ltssm_ts_ctl,
                e.ltssm_detect_quiet_to,
                e.ltssm_enable_tests,
                e.ltssm_force_tests,
                e.ltssm_poll_tx_count,
                e.ltssm_disable_disp_state,
            );
            // a no-change struct changes nothing
            e.config_link_init(ConfigLinkInit::default());
            let b = (e.ltssm_linknum, e.ltssm_n_fts, e.ltssm_ts_ctl);
            (d, a, b, e.port.stopped())
        });
        assert_eq!(got.0, (0, 4, 0, 1500, 16));
        assert_eq!(got.1, (0xa5, 0x0f, 0x3f, 99999, 3, 4, 1024, 1));
        assert_eq!(got.2, (0xa5, 0x0f, 0x3f));
        assert!(!got.3);
    }

    #[test]
    fn a_bad_ltssm_config_type_is_fatal() {
        let stopped = with_engine(0, |e| {
            e.configure_pcie_ltssm(CONFIG_DATA_RATE_GEN1, 0);
            e.port.stopped()
        });
        assert!(stopped);
    }

    #[test]
    fn gen6_knobs_and_the_shared_advertisement_board() {
        let got = with_engine(1, |e| {
            let d = (e.get_gen6_alt_proto_adv(), e.get_gen6_alt_proto(), e.get_gen6_nego_width(), e.get_flit_mode_negotiated());
            let board = new_altproto_adv_board();
            e.share_gen6_altproto_adv_board(board.clone());
            e.set_gen6_alt_proto_adv(0xf5);
            e.set_gen6_lane_fail(0x00f0);
            let a = (e.get_gen6_alt_proto_adv(), board.borrow()[1], board.borrow()[0], e.ltssm_gen6_lane_fail);
            (d, a)
        });
        assert_eq!(got.0, (0x0f, 0x01, 0, 0));
        // only the ALTP_* bits are kept, and the node's slot of the shared board follows
        assert_eq!(got.1, (0x05, 0x05, 0x0f, 0x00f0));
    }
}
