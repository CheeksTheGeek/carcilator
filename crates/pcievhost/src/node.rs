// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine: one PCIe node's whole state (C `PcieModelState_t` plus every per-node static of the engine files), and the
//! port to its wrapper.
//!
//! C keeps a node's state in `pms[node]` and in arrays indexed by `node` across `pcie.c`, `ltssm.c`, `codec.c`, `codec_gen3.c`,
//! the SI files, `mem.c` and `pcie_utils.c`. Here they are fields of [`Engine`]; the engine's functions are `impl Engine` blocks
//! in `utils.rs`, `pcie.rs`, `ltssm.rs`, `displink.rs`, `mem.rs`. Field names are the C names in snake case; C statics of
//! another file keep their C name (`ltssm_linknum`). Default values are the C static initialisers of the oracle build
//! (`-DLTSSM_ABBREVIATED -DVPROC_SV`).

use crate::exec::Port;
use crate::types::{FlitCallback, OsCallback, Pkt, PktCallback, PktId, PktSlab, Ts, MAX_LINK_WIDTH};

thread_local! {
    /// `ConfigurePcie(type, value, node)` issued by another node's program: C writes `pms[node]->usrconf` directly; here each
    /// engine is owned by its own task, so the request waits here until the target engine next looks (`SendAck`).
    static REMOTE_CFG: std::cell::RefCell<Vec<(i32, i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// C `ConfigurePcie(type, value, node)` for a node other than the caller's.
pub fn configure_pcie_remote(node: i32, type_: i32, value: i32) {
    REMOTE_CFG.with(|q| q.borrow_mut().push((node, type_, value)));
}

/// Take the pending remote `ConfigurePcie` requests aimed at `node`.
pub(crate) fn take_remote_cfg(node: i32) -> Vec<(i32, i32)> {
    REMOTE_CFG.with(|q| {
        let mut q = q.borrow_mut();
        let mut mine = Vec::new();
        q.retain(|&(n, t, v)| {
            if n == node {
                mine.push((t, v));
                false
            } else {
                true
            }
        });
        mine
    })
}

/// `NUM_VIRTUAL_CHANNELS`.
pub const NUM_VIRTUAL_CHANNELS: usize = 1;
/// `FC_NUMTYPES`.
pub const FC_NUMTYPES: usize = 3;
/// `MAXCONSTDISP`.
pub const MAXCONSTDISP: usize = 256;
/// `FLIT_REPLAY_DEPTH`.
pub const FLIT_REPLAY_DEPTH: usize = 64;
/// `FLIT_SIZE`.
pub const FLIT_SIZE: usize = 256;
/// `MAX_FLIT_INJ` (pcie.c).
pub const MAX_FLIT_INJ: usize = 64;

/// `LinkEventCount_t`: ordered set and training sequence reception state.
#[derive(Clone, Debug, Default)]
pub struct LinkEventCount {
    pub idle_count: [u32; MAX_LINK_WIDTH],
    pub skip_count: [u32; MAX_LINK_WIDTH],
    pub fts_count: [u32; MAX_LINK_WIDTH],
    pub eie_count: [u32; MAX_LINK_WIDTH],
    pub ts1_count: [u32; MAX_LINK_WIDTH],
    pub ts2_count: [u32; MAX_LINK_WIDTH],
    /// Received training sequence data.
    pub last_ts: [Ts; MAX_LINK_WIDTH],
    /// Retimer Present / Two Retimers Present latch (spec 6.0 pp.419, 475, 477); observational only.
    pub retimer_latch: crate::ts_retimer::TsRetimerLatch,
    pub os_state: [i32; MAX_LINK_WIDTH],
    pub os_count: [i32; MAX_LINK_WIDTH],
    pub flagged_idle: [i32; MAX_LINK_WIDTH],
    pub tseq: [Ts; MAX_LINK_WIDTH],
}

/// `ContDisp_type`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ContDisp {
    pub control: u32,
    pub time: u64,
}

/// `UserConfig_t`: user-configurable state.
#[derive(Clone, Debug)]
pub struct UserConfig {
    pub hdr_consumption_rate: u32,
    pub data_consumption_rate: u32,
    pub ack_rate: i32,
    /// Cycles before an un-Acked TLP is auto-replayed (0 = disabled).
    pub replay_timer_limit: i32,
    /// Spec 2.8 p.259 Completion Timeout, in cycles (0 = disabled).
    pub cpl_timeout_cycles: i32,
    /// Spec 2.3.1 p.214 RRS self-init window, cycles (0 = off).
    pub crs_window_cycles: i32,
    /// Spec 2.3.2 p.220 Configuration RRS Software Visibility.
    pub rrs_sw_visibility: i32,
    pub cpl_status_check: i32,
    pub drop_next_ack: i32,
    pub completion_rate: i32,
    pub completion_spread: i32,
    pub skip_interval: i32,
    /// Per-rate SKP OS scheduling (PCIe 6.0 Table 4-2 p.308, 4.2.8.4 pp.540-541); opt-in.
    pub skp_per_rate_sched: i32,
    /// Spec-true Modified TS1/TS2 Alternate Protocol Negotiation (4.2.5.2 pp.428-431); opt-in.
    pub mod_ts_alt_proto: i32,
    pub mod_ts_vendor_id: u32,
    pub mod_ts_ap_details: u32,
    /// SRIS clocking (local scheduling mode only).
    pub sris_mode: i32,
    pub flit_stream_enable: i32,
    pub flit_drop_one: i32,
    pub flit_dup_nak: i32,
    pub tx_tc: i32,
    pub tx_prefix: i32,
    pub tx_prefix_bad_order: i32,
    pub disable_mem: i32,
    /// `CONFIG_TL_PASSTHROUGH` (tl.rs): received TLPs go to the TL callback, no RAM service, no automatic completion.
    pub tl_passthrough: i32,
    /// `CONFIG_TL_FC_BY_CONSUMPTION` (tl.rs): receive credits are returned by `consume_credits`, not by the timer.
    pub tl_fc_by_consumption: i32,
    /// `CONFIG_TL_ALLOW_DOWNSHIFT` (link_opts.rs): a speed change to a lower rate switches the coding back.
    pub allow_downshift: i32,
    /// `CONFIG_TL_NEGOTIATE_WIDTH` (link_opts.rs): Configuration negotiates the link width.
    pub negotiate_width: i32,
    /// `CONFIG_TL_LANE_REVERSAL` (link_opts.rs): this end supports lane reversal.
    pub lane_reversal: i32,
    /// `CONFIG_TL_X12` (link_opts.rs): x12 is a valid width.
    pub x12: i32,
    /// `CONFIG_TL_SPEED_EI` (link_opts.rs): Recovery.Speed with electrical idle and the fallback.
    pub speed_ei: i32,
    /// `CONFIG_TL_AUTONOMOUS` (link_opts.rs): the PCI Express capability offset when this end may request changes (0 = off).
    pub autonomous: i32,
    /// `CONFIG_TL_FAIL_RATE` (link_opts.rs): the generation whose new-rate RcvrLock this end fails (0 = none).
    pub fail_rate: i32,
    pub disable_ack: i32,
    pub disable_fc: i32,
    pub disable_skips: i32,
    pub disable_ur_cpl: i32,
    pub disable_scrambling: i32,
    pub disable_8b10b: i32,
    pub disable_ecrc_cmpl: i32,
    pub disable_crc_chk: i32,
    pub back_node_num: i32,
    pub inject_lcrc_error: i32,
    pub inject_ecrc_error: i32,
    pub inject_poison: i32,
    pub inject_nullify: i32,
    pub data_rate: i32,
    pub precoding_enable: i32,
    pub tx_precode_on: i32,
    pub rx_deprecode_on: i32,
    pub use_128b130b: i32,
    pub si_mode_enable: i32,
    pub flit_mode_enable: i32,
    pub inject_flit_errors: i32,
    pub inject_length_error: i32,
    pub err_sig_enable: i32,
    pub link_caps2: u32,
    pub ts2_retimer_present: i32,
    pub ts2_two_retimers: i32,
    pub contdisp: Vec<ContDisp>,
    pub active_cont_disp: u32,
    pub cont_disp_idx: i32,
    pub init_fc_data_cr: [[u32; FC_NUMTYPES]; NUM_VIRTUAL_CHANNELS],
    pub init_fc_hdr_cr: [[u32; FC_NUMTYPES]; NUM_VIRTUAL_CHANNELS],
}

impl Default for UserConfig {
    /// All zero, as the C struct before `InitPcieState` fills it.
    fn default() -> Self {
        UserConfig {
            hdr_consumption_rate: 0,
            data_consumption_rate: 0,
            ack_rate: 0,
            replay_timer_limit: 0,
            cpl_timeout_cycles: 0,
            crs_window_cycles: 0,
            rrs_sw_visibility: 0,
            cpl_status_check: 0,
            drop_next_ack: 0,
            completion_rate: 0,
            completion_spread: 0,
            skip_interval: 0,
            skp_per_rate_sched: 0,
            mod_ts_alt_proto: 0,
            mod_ts_vendor_id: 0,
            mod_ts_ap_details: 0,
            sris_mode: 0,
            flit_stream_enable: 0,
            flit_drop_one: 0,
            flit_dup_nak: 0,
            tx_tc: 0,
            tx_prefix: 0,
            tx_prefix_bad_order: 0,
            disable_mem: 0,
            tl_passthrough: 0,
            tl_fc_by_consumption: 0,
            allow_downshift: 0,
            negotiate_width: 0,
            lane_reversal: 0,
            x12: 0,
            speed_ei: 0,
            autonomous: 0,
            fail_rate: 0,
            disable_ack: 0,
            disable_fc: 0,
            disable_skips: 0,
            disable_ur_cpl: 0,
            disable_scrambling: 0,
            disable_8b10b: 0,
            disable_ecrc_cmpl: 0,
            disable_crc_chk: 0,
            back_node_num: 0,
            inject_lcrc_error: 0,
            inject_ecrc_error: 0,
            inject_poison: 0,
            inject_nullify: 0,
            data_rate: 0,
            precoding_enable: 0,
            tx_precode_on: 0,
            rx_deprecode_on: 0,
            use_128b130b: 0,
            si_mode_enable: 0,
            flit_mode_enable: 0,
            inject_flit_errors: 0,
            inject_length_error: 0,
            err_sig_enable: 0,
            link_caps2: 0,
            ts2_retimer_present: 0,
            ts2_two_retimers: 0,
            contdisp: vec![ContDisp::default(); MAXCONSTDISP],
            active_cont_disp: 0,
            cont_disp_idx: 0,
            init_fc_data_cr: [[0; FC_NUMTYPES]; NUM_VIRTUAL_CHANNELS],
            init_fc_hdr_cr: [[0; FC_NUMTYPES]; NUM_VIRTUAL_CHANNELS],
        }
    }
}

type Fc = [[u32; FC_NUMTYPES]; NUM_VIRTUAL_CHANNELS];

/// `FlowControl_t`.
#[derive(Clone, Debug, Default)]
pub struct FlowControl {
    pub flow_cntl_hdr_credits: Fc,
    pub flow_cntl_data_credits: Fc,
    pub tx_hdr_credits: Fc,
    pub tx_data_credits: Fc,
    pub consumed_data_credits: Fc,
    pub consumed_hdr_credits: Fc,
    pub advertised_data_credits: Fc,
    pub advertised_hdr_credits: Fc,
    pub consumed_data_updated: Fc,
    pub consumed_hdr_updated: Fc,
    pub rx_hdr_credits: Fc,
    pub rx_data_credits: Fc,
    pub last_sent_fc_time: Fc,
    pub fc_init_count: [u32; NUM_VIRTUAL_CHANNELS],
    pub fc_state: [u32; NUM_VIRTUAL_CHANNELS],
    pub rx_fc_state: [u32; NUM_VIRTUAL_CHANNELS],
}

/// One node: `PcieModelState_t` and the per-node statics of the engine files.
pub struct Engine {
    /// The wrapper (VProc's `VWrite`/`VRead`).
    pub port: Port,
    /// Every packet of this node (the C `malloc`ed `sPkt_t`s); holders at [`crate::types::ACK_HOLDER`]/[`crate::types::NAK_HOLDER`].
    pub pkts: PktSlab,
    /// `pms[node] != NULL`: `InitialisePcie` has run.
    pub initialised: bool,

    // ---- PcieModelState_t
    pub thisnode: i32,
    pub link_width: i32,
    pub endpoint: i32,
    pub rand_num: u32,
    /// "Real" time (cycle count).
    pub ticks_since_reset: u32,
    /// Send queue.
    pub head_p: Option<PktId>,
    pub send_p: Option<PktId>,
    pub end_p: Option<PktId>,
    /// Completion delay queue.
    pub cpl_head_p: Option<PktId>,
    pub cpl_end_p: Option<PktId>,
    /// AckNak state.
    pub ack_to_send_p: Option<PktId>,
    pub nak_to_send_p: Option<PktId>,
    pub curr_ack: i32,
    /// Spec ACKD_SEQ (-1 = none yet).
    pub ackd_seq: i32,
    pub replay_timer_start: u32,
    pub replay_num: i32,
    pub crs_window_end: u32,
    pub rrs_seen: i32,
    pub outstanding_tags: [u8; 256],
    pub pending_err_cor_msgs: i32,
    /// TC of the request being completed (spec 2.2.9).
    pub completion_tc: i32,
    pub curr_nak: i32,
    pub seq: u32,
    pub last_tx_skip_time: i32,
    pub skip_scheduled: i32,
    pub skip_os_index: i32,
    pub skip_os_kind_due: i32,
    pub flit_tx: crate::flit_stream::FlitTxStream,
    pub flit_rx: crate::flit_stream::FlitRxStream,
    pub next_tx_flit_seq: u32,
    pub rx_last_flit_seq: i32,
    pub replay_buf: Vec<[u8; FLIT_SIZE]>,
    pub replay_valid: [i32; FLIT_REPLAY_DEPTH],
    pub ackd_flit_seq: i32,
    pub nak_ignore_seq: i32,
    pub nak_win_last_good: i32,
    pub rx_ack_pend: i32,
    pub rx_nak_pend: i32,
    pub rx_nak_one: i32,
    pub completion_event: i32,
    pub outstanding_completions: i32,
    /// Completion Timeout observer (`cto`): the outstanding Non-Posted Requests; bookkeeping only, off unless the harness enables it.
    pub cto: crate::cto::CtoObs,
    pub cpl_id: i32,
    /// `vuser_cb` (`usrptr` is the closure's captures).
    pub vuser_cb: Option<PktCallback>,
    /// The TL callback of pass-through mode (`register_tl_callback`).
    pub tl_cb: Option<crate::tl::TlCallback>,
    pub rx_active: bool,
    pub rx_data_idx: i32,
    /// NEXT_RCV_SEQ (-1 = unsynced).
    pub rx_next_seq: i32,
    pub rx_nak_scheduled: i32,
    /// `pRxPktData`: the packet being received.
    pub p_rx_pkt_data: Option<Pkt>,
    pub vuser_os_cb: Option<OsCallback>,
    pub vuser_flit_cb: Option<FlitCallback>,
    pub linkevent: LinkEventCount,
    pub usrconf: UserConfig,
    pub flwcntl: FlowControl,
    pub draining_queue: bool,
    pub tx_disabled: bool,

    // ---- pcie_utils.c statics
    /// `delay_order_ctr[node]` (AddPktToQueueDelay).
    pub delay_order_ctr: u32,

    // ---- pcie.c statics
    /// `flit_inj_pkt[node]`: the packet whose payload bytes were corrupted (restored after transmission).
    pub flit_inj_pkt: Option<PktId>,
    pub flit_inj_pos: [i32; MAX_FLIT_INJ],
    pub flit_inj_cnt: i32,

    // ---- codec.c / codec_gen3.c per-node state (the 128b/130b TX and RX scrambler banks are `codec.gen3_tx`/`gen3_rx`)
    pub codec: crate::codec::CodecState,

    // ---- SI per-node state (codec_si.c, si_*.c)
    pub si: crate::si::codec_si::SiNodeState,

    // ---- mem.c
    pub mem: crate::mem::MemState,

    // ---- per-file extensions: state an engine group finds it needs (each group owns its struct, in its own file)
    pub utils_x: crate::utils::UtilsState,
    pub pcie_x: crate::pcie::PcieState,
    pub ltssm_x: crate::ltssm::LtssmState,
    pub displink_x: crate::displink::DispState,

    // ---- ltssm.c statics
    pub ltssm_linknum: i32,
    pub ltssm_ts_ctl: i32,
    pub ltssm_n_fts: i32,
    pub ltssm_max_link_width: i32,
    pub ltssm_max_link_mask: i32,
    pub ltssm_detect_quiet_to: i32,
    pub ltssm_enable_tests: i32,
    pub ltssm_force_tests: i32,
    pub ltssm_poll_tx_count: i32,
    pub ltssm_disable_disp_state: i32,
    pub ltssm_gen6_lane_fail: i32,
    pub ltssm_gen6_altproto: i32,
    pub ltssm_gen6_nego_width: i32,
    pub ltssm_gen6_altproto_adv: i32,
    pub ltssm_tx_n_fts: i32,
    pub ltssm_committed_rate: i32,
    pub ltssm_modts_result: i32,
    pub ltssm_flit_mode_nego: i32,
    pub ltssm_modts_ctx: crate::mod_ts::ModTsApCtx,
    pub ltssm_modts_peer: i32,
    pub config_disable: bool,
    pub config_loopback: bool,
    pub polling_compliance: bool,
}

/// `ltssm.c` defaults (`-DLTSSM_ABBREVIATED`, the oracle build).
pub mod ltssm_defaults {
    pub const DEFAULT_N_FTS: i32 = 4;
    pub const DEFAULT_TS_CTL: i32 = 0;
    pub const DEFAULT_LINKNUM: i32 = 0;
    pub const PCIE_POLLING_ACTIVE_TX_COUNT: i32 = 16;
    pub const DEFAULT_DETECT_QUIET_TIMEOUT: i32 = 1500;
    pub const DEFAULT_MAX_LINK_WIDTH: i32 = 16;
    pub const DEFAULT_MAX_LINK_WIDTH_MASK: i32 = (1 << DEFAULT_MAX_LINK_WIDTH) - 1;
    pub const DEFAULT_ENABLED_TESTS: i32 = 0;
    pub const DEFAULT_FORCE_TESTS: i32 = 0;
    pub const DEFAULT_DISABLE_DISP_STATE: i32 = 0;
    /// `ALTP_PCIE` (gen6_nego.h).
    pub const ALTP_PCIE: i32 = 0x01;
    /// `TS_DATA_RATE_GEN1` (pci_express.h).
    pub const TS_DATA_RATE_GEN1: i32 = 0x02;
}

impl Engine {
    /// A node before `InitialisePcie`: every field at its C static initial value.
    pub fn new(port: Port) -> Self {
        use ltssm_defaults::*;
        let node = port.params().node;
        Engine {
            port,
            pkts: PktSlab::default(),
            initialised: false,
            thisnode: 0,
            link_width: 0,
            endpoint: 0,
            rand_num: 0,
            ticks_since_reset: 0,
            head_p: None,
            send_p: None,
            end_p: None,
            cpl_head_p: None,
            cpl_end_p: None,
            ack_to_send_p: None,
            nak_to_send_p: None,
            curr_ack: 0,
            ackd_seq: 0,
            replay_timer_start: 0,
            replay_num: 0,
            crs_window_end: 0,
            rrs_seen: 0,
            outstanding_tags: [0; 256],
            pending_err_cor_msgs: 0,
            completion_tc: 0,
            curr_nak: 0,
            seq: 0,
            last_tx_skip_time: 0,
            skip_scheduled: 0,
            skip_os_index: 0,
            skip_os_kind_due: 0,
            flit_tx: Default::default(),
            flit_rx: Default::default(),
            next_tx_flit_seq: 0,
            rx_last_flit_seq: 0,
            replay_buf: vec![[0u8; FLIT_SIZE]; FLIT_REPLAY_DEPTH],
            replay_valid: [0; FLIT_REPLAY_DEPTH],
            ackd_flit_seq: 0,
            nak_ignore_seq: 0,
            nak_win_last_good: 0,
            rx_ack_pend: 0,
            rx_nak_pend: 0,
            rx_nak_one: 0,
            completion_event: 0,
            outstanding_completions: 0,
            cto: Default::default(),
            cpl_id: 0,
            vuser_cb: None,
            tl_cb: None,
            rx_active: false,
            rx_data_idx: 0,
            rx_next_seq: 0,
            rx_nak_scheduled: 0,
            p_rx_pkt_data: None,
            vuser_os_cb: None,
            vuser_flit_cb: None,
            linkevent: LinkEventCount::default(),
            usrconf: UserConfig::default(),
            flwcntl: FlowControl::default(),
            draining_queue: false,
            tx_disabled: false,
            delay_order_ctr: 0,
            flit_inj_pkt: None,
            flit_inj_pos: [0; MAX_FLIT_INJ],
            flit_inj_cnt: 0,
            codec: Default::default(),
            // (the SI lane generators are seeded from the node number)
            si: crate::si::codec_si::SiNodeState::new(node as usize),
            mem: Default::default(),
            utils_x: Default::default(),
            pcie_x: Default::default(),
            ltssm_x: Default::default(),
            displink_x: Default::default(),
            ltssm_linknum: DEFAULT_LINKNUM,
            ltssm_ts_ctl: DEFAULT_TS_CTL,
            ltssm_n_fts: DEFAULT_N_FTS,
            ltssm_max_link_width: DEFAULT_MAX_LINK_WIDTH,
            ltssm_max_link_mask: DEFAULT_MAX_LINK_WIDTH_MASK,
            ltssm_detect_quiet_to: DEFAULT_DETECT_QUIET_TIMEOUT,
            ltssm_enable_tests: DEFAULT_ENABLED_TESTS,
            ltssm_force_tests: DEFAULT_FORCE_TESTS,
            ltssm_poll_tx_count: PCIE_POLLING_ACTIVE_TX_COUNT,
            ltssm_disable_disp_state: DEFAULT_DISABLE_DISP_STATE,
            ltssm_gen6_lane_fail: 0,
            ltssm_gen6_altproto: ALTP_PCIE,
            ltssm_gen6_nego_width: 0,
            // ALTP_PCIE | ALTP_CXL_ALL (gen6_nego.h: CXL_IO 0x02, CXL_CACHE 0x04, CXL_MEM 0x08)
            ltssm_gen6_altproto_adv: ALTP_PCIE | 0x0e,
            ltssm_tx_n_fts: 0,
            ltssm_committed_rate: TS_DATA_RATE_GEN1,
            ltssm_modts_result: -1,
            ltssm_flit_mode_nego: 0,
            ltssm_modts_ctx: Default::default(),
            ltssm_modts_peer: 0,
            config_disable: false,
            config_loopback: false,
            polling_compliance: false,
        }
    }
}
