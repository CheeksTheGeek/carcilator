// SPDX-License-Identifier: GPL-3.0-or-later
//! C: pcie.c. Engine port (PORTING.md sections 5 and 6): the user API (TLP creators, DLLPs, ordered sets and training
//! sequences), `SendPacket` and the lane loops, the Gen6 flit stream carrier and replay, error injection, `ConfigurePcie`.
//!
//! Shape notes:
//! * The TLP creators are split into a synchronous *front* (checks, template, header, CRCs, injection) and a *tail*
//!   (`WaitTxSeqWindow`, sequence commit, credit stall, enqueue, send). The `async` tail ([`Engine::tlp_issue`]) waits by
//!   driving `SendPacket` as C does; the queue-only tail ([`Engine::tlp_issue_q`], behind every `_q` function) does what C's
//!   re-entered `SendPacket` does at a point that would stall: print the re-entry error and stop (PVH_FATAL).
//! * The static `Maybe*` injectors take the packet id (the C data pointer is the template, which is the packet).
//! * `CONFIG_*` (pcie.h `config_e`) are defined here.

#![allow(clippy::needless_return, clippy::collapsible_if, clippy::collapsible_else_if)]

use crate::bus::addr::{CLK_COUNT, DISABLE_8B10B, DISABLE_SCRAMBLING, EP_ADDR, GEN2_CLK, LANESADDR, LINKADDR0, PVH_FATAL};
use crate::consts as c;
use crate::fec::{fec_encode, FEC_BYTES, FLIT_DATA_BYTES};
use crate::flit::FLIT_OFF_DLP;
use crate::flit_dlp::{
    flit_dlp_ack_nak, flit_dlp_encode, flit_dlp_nop, flit_dlp_payload, flit_opt_fc_encode, FlitDlp, FlitOptFc,
    DLP_SEQ_MASK, DLP_USAGE_IDLE_NOP,
};
use crate::flit_stream::{flit_stream_rx_init, flit_stream_tx_build_flit, flit_stream_tx_init, flit_stream_tx_push, FLIT_TX_QDEPTH};
use crate::ltssm_rate::{ts_eq_symbol_value, ts_rate_symbol, TsEqPayload, TS_EQ_SYM_FIRST, TS_EQ_SYM_LAST};
use crate::node::{Engine, FLIT_REPLAY_DEPTH, FLIT_SIZE, MAX_FLIT_INJ};
use crate::si::codec_si::{
    si_configure, si_get_margin_offsets, si_get_params, si_init, si_process_symbol_tx, si_reset_lane_signal,
    si_set_margin_offsets, SI_DIR_TX, SI_MAX_LANES,
};
use crate::ts_retimer::{ts_retimer_encode_control, ts_retimer_is_rate_2p5, ts_retimer_latch_reset, ts_retimer_link_status2};
#[allow(unused_imports)]
use crate::types::*;

// ---------------------------------------------------------------------------------------------------------------------
// pcie.h `config_e` (extracted mechanically from the enum, in order)
// ---------------------------------------------------------------------------------------------------------------------

pub const CONFIG_FC_HDR_RATE: i32 = 0;
pub const CONFIG_FC_DATA_RATE: i32 = 1;
pub const CONFIG_ENABLE_FC: i32 = 2;
pub const CONFIG_DISABLE_FC: i32 = 3;
pub const CONFIG_ENABLE_ACK: i32 = 4;
pub const CONFIG_DISABLE_ACK: i32 = 5;
pub const CONFIG_ENABLE_MEM: i32 = 6;
pub const CONFIG_DISABLE_MEM: i32 = 7;
pub const CONFIG_ENABLE_SKIPS: i32 = 8;
pub const CONFIG_DISABLE_SKIPS: i32 = 9;
pub const CONFIG_ENABLE_UR_CPL: i32 = 10;
pub const CONFIG_DISABLE_UR_CPL: i32 = 11;
pub const CONFIG_POST_HDR_CR: i32 = 12;
pub const CONFIG_POST_DATA_CR: i32 = 13;
pub const CONFIG_NONPOST_HDR_CR: i32 = 14;
pub const CONFIG_NONPOST_DATA_CR: i32 = 15;
pub const CONFIG_CPL_HDR_CR: i32 = 16;
pub const CONFIG_CPL_DATA_CR: i32 = 17;
pub const CONFIG_CPL_DELAY_RATE: i32 = 18;
pub const CONFIG_CPL_DELAY_SPREAD: i32 = 19;
pub const CONFIG_LTSSM_LINKNUM: i32 = 20;
pub const CONFIG_LTSSM_N_FTS: i32 = 21;
pub const CONFIG_LTSSM_TS_CTL: i32 = 22;
pub const CONFIG_LTSSM_DETECT_QUIET_TO: i32 = 23;
pub const CONFIG_LTSSM_ENABLE_TESTS: i32 = 24;
pub const CONFIG_LTSSM_FORCE_TESTS: i32 = 25;
pub const CONFIG_LTSSM_POLL_ACTIVE_TX_COUNT: i32 = 26;
pub const CONFIG_LTSSM_DISABLE_DISP_STATE: i32 = 27;
pub const CONFIG_DISABLE_SCRAMBLING: i32 = 28;
pub const CONFIG_ENABLE_SCRAMBLING: i32 = 29;
pub const CONFIG_DISABLE_8B10B: i32 = 30;
pub const CONFIG_ENABLE_8B10B: i32 = 31;
pub const CONFIG_DISABLE_ECRC_CMPL: i32 = 32;
pub const CONFIG_ENABLE_ECRC_CMPL: i32 = 33;
pub const CONFIG_DISABLE_CRC_CHK: i32 = 34;
pub const CONFIG_ENABLE_CRC_CHK: i32 = 35;
pub const CONFIG_DISABLE_DISPLINK_COLOUR: i32 = 36;
pub const CONFIG_ENABLE_DISPLINK_COLOUR: i32 = 37;
pub const CONFIG_DISP_BCK_NODE_NUM: i32 = 38;
pub const CONFIG_DATA_RATE_GEN1: i32 = 39;
pub const CONFIG_DATA_RATE_GEN2: i32 = 40;
pub const CONFIG_DATA_RATE_GEN3: i32 = 41;
pub const CONFIG_DATA_RATE_GEN4: i32 = 42;
pub const CONFIG_DATA_RATE_GEN5: i32 = 43;
pub const CONFIG_DATA_RATE_GEN6: i32 = 44;
pub const CONFIG_DATA_RATE_GEN7: i32 = 45;
pub const CONFIG_ENABLE_PRECODING: i32 = 46;
pub const CONFIG_DISABLE_PRECODING: i32 = 47;
pub const CONFIG_ENABLE_128B130B: i32 = 48;
pub const CONFIG_DISABLE_128B130B: i32 = 49;
pub const CONFIG_INJECT_LCRC_ERROR: i32 = 50;
pub const CONFIG_CLEAR_LCRC_ERROR: i32 = 51;
pub const CONFIG_INJECT_FLIT_ERRORS: i32 = 52;
pub const CONFIG_INJECT_LENGTH_ERROR: i32 = 53;
pub const CONFIG_SET_TX_SEQ: i32 = 54;
pub const CONFIG_SET_ACKD_SEQ: i32 = 55;
pub const CONFIG_REPLAY_TIMER: i32 = 56;
pub const CONFIG_SKP_PER_RATE_SCHED: i32 = 57;
pub const CONFIG_SRIS_MODE: i32 = 58;
pub const CONFIG_FLIT_STREAM: i32 = 59;
pub const CONFIG_FLIT_DROP_ONE: i32 = 60;
pub const CONFIG_FLIT_DUP_NAK: i32 = 61;
pub const CONFIG_TX_TC: i32 = 62;
pub const CONFIG_TX_PREFIX: i32 = 63;
pub const CONFIG_TX_PREFIX_BADORDER: i32 = 64;
pub const CONFIG_CPL_TIMEOUT: i32 = 65;
pub const CONFIG_CRS_WINDOW: i32 = 66;
pub const CONFIG_RRS_SW_VISIBILITY: i32 = 67;
pub const CONFIG_CPL_STATUS_CHECK: i32 = 68;
pub const CONFIG_DROP_NEXT_ACK: i32 = 69;
pub const CONFIG_INJECT_ECRC_ERROR: i32 = 70;
pub const CONFIG_CLEAR_ECRC_ERROR: i32 = 71;
pub const CONFIG_INJECT_POISON: i32 = 72;
pub const CONFIG_CLEAR_POISON: i32 = 73;
pub const CONFIG_INJECT_NULLIFY: i32 = 74;
pub const CONFIG_CLEAR_NULLIFY: i32 = 75;
pub const CONFIG_ENABLE_SI: i32 = 76;
pub const CONFIG_DISABLE_SI: i32 = 77;
pub const CONFIG_ENABLE_FLIT_MODE: i32 = 78;
pub const CONFIG_DISABLE_FLIT_MODE: i32 = 79;
pub const CONFIG_SI_CHANNEL_LOSS_DB: i32 = 80;
pub const CONFIG_SI_NOISE_RMS_UV: i32 = 81;
pub const CONFIG_SI_RJ_RMS_MUI: i32 = 82;
pub const CONFIG_SI_DJ_PK_MUI: i32 = 83;
pub const CONFIG_GEN6_LANE_FAIL: i32 = 84;
pub const CONFIG_GEN6_ALTPROTO_ADV: i32 = 85;
pub const CONFIG_SI_MARGIN_TIME_MUI: i32 = 86;
pub const CONFIG_SI_MARGIN_VOLT_MV: i32 = 87;
pub const CONFIG_TX_PRECODE_ON: i32 = 88;
pub const CONFIG_TX_PRECODE_OFF: i32 = 89;
pub const CONFIG_RX_DEPRECODE_ON: i32 = 90;
pub const CONFIG_RX_DEPRECODE_OFF: i32 = 91;
pub const CONFIG_ENABLE_ERR_MSGS: i32 = 92;
pub const CONFIG_DISABLE_ERR_MSGS: i32 = 93;
pub const CONFIG_LINK_CAPS2: i32 = 94;
pub const CONFIG_TS2_RETIMER_PRESENT: i32 = 95;
pub const CONFIG_TS2_TWO_RETIMERS: i32 = 96;
pub const CONFIG_MOD_TS_ALT_PROTO: i32 = 97;
pub const CONFIG_MOD_TS_VENDOR_ID: i32 = 98;
pub const CONFIG_MOD_TS_AP_DETAILS: i32 = 99;

// ---------------------------------------------------------------------------------------------------------------------
// Typed views of the pcie.h / pci_express.h constants used here
// ---------------------------------------------------------------------------------------------------------------------

const SDP: PktData = c::SDP as PktData;
const STP: PktData = c::STP as PktData;
const END: PktData = c::END as PktData;
const EDB: PktData = c::EDB as PktData;
const PAD: PktData = c::PAD as PktData;
const COM: PktData = c::COM as PktData;
const IDL: i32 = c::IDL as i32;
const SKP: i32 = c::SKP as i32;
const FTS: i32 = c::FTS as i32;
const EIE: i32 = c::EIE as i32;
const TS1_ID: i32 = c::TS1_ID as i32;
const TS2_ID: i32 = c::TS2_ID as i32;
const PAD_I: i32 = c::PAD as i32;
const NULLACK: i32 = c::NULLACK as i32;
const SEQ_MASK: u32 = c::SEQ_MASK as u32;
const DLLP_SEQ_OFFSET: usize = c::DLLP_SEQ_OFFSET as usize;
const LCRC_TERMINATION_LOOKAHEAD: usize = c::LCRC_TERMINATION_LOOKAHEAD as usize;
const ECRC_TERMINATION_LOOKAHEAD: usize = c::ECRC_TERMINATION_LOOKAHEAD as usize;
const MAX_RAW_PKT_SIZE: usize = c::MAX_RAW_PKT_SIZE as usize;
const TLP_LENGTH_OFFSET: usize = c::TLP_LENGTH_OFFSET as usize;
const TLP_TYPE_BYTE_OFFSET: usize = c::TLP_TYPE_BYTE_OFFSET as usize;
const TL_TYPE_WRITE: PktData = c::TL_TYPE_WRITE as PktData;
const MAX_PAYLOAD_BYTES: i32 = c::MAX_PAYLOAD_BYTES as i32;
const MASK_4K_BITS: u64 = c::MASK_4K_BITS as u64;
const ADDR_DW_OFFSET_MASK: u64 = c::ADDR_DW_OFFSET_MASK as u64;
const ADDR_LO_BIT_MASK: u64 = c::ADDR_LO_BIT_MASK as u64;
const TLP_CFG_LO_ADDR_MASK: u64 = c::TLP_CFG_LO_ADDR_MASK as u64;
const FLIT_CARRIER_ADDR: u64 = c::FLIT_CARRIER_ADDR as u64;
const MAX_DLLP_BYTES: usize = c::MAX_DLLP_BYTES as usize;
const FC_POST: usize = c::FC_POST as usize;
const FC_NONPOST: usize = c::FC_NONPOST as usize;
const FC_CMPL: usize = c::FC_CMPL as usize;
const OS_LENGTH: usize = c::OS_LENGTH as usize;
const TS_COMMA_SEQ: usize = c::TS_COMMA_SEQ as usize;
const TS_LINK_NUM_SEQ: usize = c::TS_LINK_NUM_SEQ as usize;
const TS_LANE_NUM_SEQ: usize = c::TS_LANE_NUM_SEQ as usize;
const TS_N_FTS_SEQ: usize = c::TS_N_FTS_SEQ as usize;
const TS_DATA_RATE_SEQ: usize = c::TS_DATA_RATE_SEQ as usize;
const TS_CONTROL_SEQ: usize = c::TS_CONTROL_SEQ as usize;
const TS_DATA_RATE_GEN1: i32 = c::TS_DATA_RATE_GEN1 as i32;
const TS_DATA_RATE_GEN2: i32 = c::TS_DATA_RATE_GEN2 as i32;
const TS_DATA_RATE_GEN3: i32 = c::TS_DATA_RATE_GEN3 as i32;
const TS_DATA_RATE_GEN4: i32 = c::TS_DATA_RATE_GEN4 as i32;
const TS_DATA_RATE_GEN5: i32 = c::TS_DATA_RATE_GEN5 as i32;
const TS_DATA_RATE_GEN6: i32 = c::TS_DATA_RATE_GEN6 as i32;
const TS_DATA_RATE_GEN7: i32 = c::TS_DATA_RATE_GEN7 as i32;
const TS_DATA_RATE_MASK: i32 = c::TS_DATA_RATE_MASK as i32;
const MSG_ERR_COR: i32 = c::MSG_ERR_COR as i32;
const MSG_ERR_NONFATAL: i32 = c::MSG_ERR_NONFATAL as i32;

/// `FMT_RED` / `FMT_NORMAL` (displink.h, colour build).
const FMT_RED: &str = "\x1b[31m";
const FMT_NORMAL: &str = "\x1b[0m";

// ---------------------------------------------------------------------------------------------------------------------
// pcie.h header field macros (free functions on a packet)
// ---------------------------------------------------------------------------------------------------------------------

/// `SEQ_LE(a, b)`: mod-4096 window compare (spec Eq 3-1/3-2).
pub fn seq_le(a: i32, b: i32) -> bool {
    (b.wrapping_sub(a) & c::SEQ_MASK as i32) < 2048
}

/// `SEQ_LT(a, b)`.
pub fn seq_lt(a: i32, b: i32) -> bool {
    (a & c::SEQ_MASK as i32) != (b & c::SEQ_MASK as i32) && seq_le(a, b)
}

/// `SET_TLP_TAG` (note: `% 0xff`, as in C).
pub fn set_tlp_tag(p: &mut Pkt, tag: i32) {
    p.put(c::TLP_TAG_OFFSET as usize, (tag % 0xff) as PktData);
}

/// `SET_CPL_TAG` (unmasked).
pub fn set_cpl_tag(p: &mut Pkt, tag: i32) {
    p.put(c::CPL_TAG_OFFSET as usize, tag as PktData);
}

/// `SET_CFG_TAG` (unmasked).
pub fn set_cfg_tag(p: &mut Pkt, tag: i32) {
    p.put(c::CFG_TAG_OFFSET as usize, tag as PktData);
}

/// `SET_TLP_TC`.
pub fn set_tlp_tc(p: &mut Pkt, tc: i32) {
    let o = c::TLP_TC_BYTE_OFFSET as usize;
    let v = (p.at(o) & 0x8f) | (((tc & 0x7) << 4) as PktData);
    p.put(o, v);
}

/// `SET_TLP_EP`.
pub fn set_tlp_ep(p: &mut Pkt, ep: i32) {
    let o = c::TLP_EP_BYTE_OFFSET as usize;
    let v = (p.at(o) & 0xbf) | (((ep & 0x1) << 6) as PktData);
    p.put(o, v);
}

fn set_id16(p: &mut Pkt, off: usize, id: u32) {
    p.put(off, ((id >> 8) & 0xff) as PktData);
    p.put(off + 1, (id & 0xff) as PktData);
}

/// `SET_TLP_RID`.
pub fn set_tlp_rid(p: &mut Pkt, rid: u32) {
    set_id16(p, c::TLP_RID_OFFSET as usize, rid);
}

/// `SET_CPL_CID`.
pub fn set_cpl_cid(p: &mut Pkt, cid: u32) {
    set_id16(p, c::CPL_CID_OFFSET as usize, cid);
}

/// `SET_CPL_RID`.
pub fn set_cpl_rid(p: &mut Pkt, rid: u32) {
    set_id16(p, c::CPL_RID_OFFSET as usize, rid);
}

/// `SET_CFG_RID`.
pub fn set_cfg_rid(p: &mut Pkt, rid: u32) {
    set_id16(p, c::CFG_RID_OFFSET as usize, rid);
}

/// `SET_CPL_BYTE_COUNT`.
pub fn set_cpl_byte_count(p: &mut Pkt, count: i32) {
    let o = c::CPL_BYTE_COUNT_OFFSET as usize;
    let v = (p.at(o) & 0xf0) | (((count >> 8) & 0x0f) as PktData);
    p.put(o, v);
    p.put(o + 1, (count & 0xff) as PktData);
}

/// `SET_CPL_STATUS`.
pub fn set_cpl_status(p: &mut Pkt, status: i32) {
    let o = c::CPL_STATUS_OFFSET as usize;
    let v = (p.at(o) & 0x1f) | (((status << 5) & 0xe0) as PktData);
    p.put(o, v);
}

/// `SET_CPL_LOW_ADDR`.
pub fn set_cpl_low_addr(p: &mut Pkt, addr: u64) {
    p.put(c::CPL_LOW_ADDR_OFFSET as usize, (addr & 0x7f) as PktData);
}

/// `SET_DLLP_SEQ`.
pub fn set_dllp_seq(p: &mut Pkt, seq: u32) {
    p.put(DLLP_SEQ_OFFSET, ((seq >> 8) & 0x0f) as PktData);
    p.put(DLLP_SEQ_OFFSET + 1, (seq & 0xff) as PktData);
}

/// `SET_CFG_CID`.
pub fn set_cfg_cid(p: &mut Pkt, cid: u32) {
    p.put(c::CFG_DEV_OFFSET as usize, (cid & 0xff) as PktData);
    p.put(c::CFG_BUS_OFFSET as usize, ((cid >> 8) & 0xff) as PktData);
}

/// `SET_MSG_CODE`.
pub fn set_msg_code(p: &mut Pkt, code: i32) {
    p.put(c::MSG_CODE_OFFSET as usize, (code & 0xff) as PktData);
}

/// `GET_DLLP_SEQ`.
pub fn get_dllp_seq(p: &Pkt) -> i32 {
    (((p.at(DLLP_SEQ_OFFSET) & 0x0f) as i32) << 8) | p.at(DLLP_SEQ_OFFSET + 1) as i32
}

/// `GET_TLP_LENGTH_ADJ`: the DW length field, 0 meaning 1024.
pub fn get_tlp_length_adj(p: &Pkt) -> i32 {
    let raw = (((p.at(TLP_LENGTH_OFFSET) & 0x3) as i32) << 8) | (p.at(TLP_LENGTH_OFFSET + 1) & 0xff) as i32;
    if raw != 0 { raw } else { 1024 }
}

/// `GET_TLP_TAG`.
pub fn get_tlp_tag(p: &Pkt) -> i32 {
    (p.at(c::TLP_TAG_OFFSET as usize) & 0xff) as i32
}

/// `TLP_HAS_DIGEST`.
pub fn tlp_has_digest(p: &Pkt) -> bool {
    p.at(c::TLP_TD_BYTE_OFFSET as usize) & 0x80 != 0
}

/// The data credits a TLP of DW length `len` takes: `len/4 + (len%4 ? 1 : 0)` (the C credit update expression).
pub fn data_credits_for(len: i32) -> u32 {
    (len / 4 + if len % 4 != 0 { 1 } else { 0 }) as u32
}

/// One symbol of a training sequence as `SendTsInternal` lays it out (`sequence` 0..15 on lane `lane`).
#[allow(clippy::too_many_arguments)]
pub fn ts_symbol(
    sequence: usize,
    lane: usize,
    identifier: i32,
    lane_num: i32,
    link_num: i32,
    n_fts: i32,
    control: i32,
    rate_sym: i32,
    eq: Option<&TsEqPayload>,
    modts_sym: Option<&[i32]>,
    ts2_retimer_present: i32,
    ts2_two_retimers: i32,
) -> PktData {
    if sequence == TS_COMMA_SEQ {
        COM
    } else if let Some(m) = modts_sym {
        // Modified TS: symbols 1..15 verbatim from ModTsEncode(), except the lane-number symbol which must stay per-lane
        // so the receiver can still identify lanes.
        if sequence == TS_LANE_NUM_SEQ && lane_num != PAD_I { lane as PktData } else { m[sequence] as PktData }
    } else if sequence == TS_LINK_NUM_SEQ {
        if link_num == PAD_I { PAD } else { link_num as PktData }
    } else if sequence == TS_LANE_NUM_SEQ {
        if lane_num == PAD_I { PAD } else { lane as PktData }
    } else if sequence == TS_N_FTS_SEQ {
        n_fts as PktData
    } else if sequence == TS_DATA_RATE_SEQ {
        rate_sym as PktData
    } else if sequence == TS_CONTROL_SEQ {
        // TS2 Symbol 5 bits 5:4 are Retimer Present / Two Retimers Present (spec 6.0 p.419), defined ONLY at 2.5 GT/s. In
        // TS1 the same two positions mean Compliance Receive / Transmit Modified Compliance Pattern in Loopback (p.414),
        // so the overlay is applied to TS2 ONLY.
        if identifier == TS2_ID && (ts2_retimer_present != 0 || ts2_two_retimers != 0) {
            ts_retimer_encode_control(control, ts2_retimer_present, ts2_two_retimers, ts_retimer_is_rate_2p5(rate_sym))
                as PktData
        } else {
            control as PktData
        }
    } else if let Some(e) = eq.filter(|_| sequence as i32 >= TS_EQ_SYM_FIRST && sequence as i32 <= TS_EQ_SYM_LAST) {
        // Gen3+ Recovery.Equalization payload overlaid on symbols 7..13.
        ts_eq_symbol_value(e, sequence as i32) as PktData
    } else {
        identifier as PktData
    }
}

/// One symbol of an ordered set as `SendOs` lays it out.
pub fn os_symbol(sequence: usize, oslen: usize, type_: i32) -> PktData {
    if sequence == 0 {
        COM
    } else if sequence == oslen - 1 && type_ == EIE {
        TS1_ID as PktData
    } else {
        type_ as PktData
    }
}

/// `getPcieVersionString` text as `snprintf(sbuf, bufsize, ...)` leaves it (at most `bufsize - 1` characters).
pub fn pcie_version_string(bufsize: i32) -> Option<String> {
    if bufsize <= 0 {
        return None;
    }
    let mut s = format!("pcieVHost version {}.{}.{}\n", c::PCIE_MAJOR_VER, c::PCIE_MINOR_VER, c::PCIE_PATCH_VER);
    s.truncate((bufsize - 1) as usize);
    Some(s)
}

/// Per-node state of pcie.c that `node::Engine` does not already hold (`Engine::pcie_x`). `Default` equals the C initial
/// values.
#[derive(Clone, Debug, Default)]
pub struct PcieState {
    /// `SendTsInternal`'s `LinkOut[TS_LENGTH][MAX_LINK_WIDTH]`: C displays all 16 rows at the end of each stripe, including
    /// rows of this TS not yet written (stack contents, normally the previous TS). Kept across calls to mirror that.
    pub ts_link_out: [[PktData; MAX_LINK_WIDTH]; TS_LENGTH],
}

/// What the common tail of a TLP creator does once the packet is built (the parts that differ between the C creators).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TlpTail {
    /// Flow-control class (`FC_POST`, `FC_NONPOST`, `FC_CMPL`).
    fc: usize,
    /// Calls `WaitTxSeqWindow` (every creator but `MessageVendorDigest`).
    wait_window: bool,
    /// Non-posted request: `OutstandingCompletions++` and the tag marked outstanding.
    expect_cpl: bool,
    /// Consumes data credits (`GET_TLP_LENGTH_ADJ` in the credit check and the credit update; else 0 / none).
    data_credits: bool,
    /// Completions stamp `TimeStamp` and may go to the delay queue.
    completion: bool,
    delay: bool,
}

impl Engine {
    // -----------------------------------------------------------------------------------------------------------------
    // Local helpers
    // -----------------------------------------------------------------------------------------------------------------

    /// The C `node` argument (the wrapper's node number; `thisnode` is 0 before `InitialisePcie`).
    fn pcie_node(&self) -> i32 {
        self.port.params().node as i32
    }

    // CONTRACT: `fmterrstr`/`fmtnormstr` are process globals of displink.c (group E3) that have no Engine field yet. Stand-in:
    // the colour strings `ContDisp` installs at `InitPcieState` (the oracle default), "" before initialisation. Wire to E3's
    // fields when they land.
    fn fmt_err(&self) -> &'static str {
        if self.initialised { FMT_RED } else { "" }
    }

    // CONTRACT: see `fmt_err`.
    fn fmt_norm(&self) -> &'static str {
        if self.initialised { FMT_NORMAL } else { "" }
    }

    /// `VWrite(PVH_FATAL, 0, 0, node)`.
    fn fatal(&self) {
        self.port.stop(PVH_FATAL);
    }

    /// Run `f` on a packet's data buffer (the C functions that take `PktData_t *`).
    fn with_pkt_data<R>(&mut self, p: PktId, f: impl FnOnce(&mut Engine, &mut Vec<PktData>) -> R) -> R {
        let mut d = std::mem::take(&mut self.pkts[p].data);
        let r = f(self, &mut d);
        self.pkts[p].data = d;
        r
    }

    /// What C's `SendPacket` does when it is entered while `draining_queue` is set: the error and a fatal stop. Used by the
    /// queue-only (`_q`) paths at every point where C would call `SendPacket` (a sequence-window or credit stall).
    fn send_packet_reentered(&mut self) {
        let node = self.pcie_node();
        crate::vprint!("SendPacket: {}***Error --- Re-entered SendPacket() at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
        self.fatal();
    }

    /// `pms == NULL || this == NULL`: the "called before initialisation" error. Returns true when it stopped.
    fn not_initialised(&mut self, fname: &str) -> bool {
        if !self.initialised {
            let node = self.pcie_node();
            crate::vprint!(
                "{}: {}***Error --- Called before initialisation. Call InitialisePcie() first from node {}{}\n",
                fname,
                self.fmt_err(),
                node,
                self.fmt_norm()
            );
            self.fatal();
            return true;
        }
        false
    }

    /// The shared CRC + error-injection sequence of every TLP creator.
    fn tlp_crc_and_inject(&mut self, p: PktId, digest: bool) {
        if digest {
            self.with_pkt_data(p, |e, d| e.calc_ecrc(d));
        }
        self.with_pkt_data(p, |e, d| e.calc_lcrc(d));
        self.maybe_inject_poison(p);
        self.maybe_inject_ecrc_error(p);
        self.maybe_inject_lcrc_error(p);
        self.maybe_add_flit_fec(p);
        self.maybe_inject_flit_errors(p);
        self.maybe_inject_length_error(p);
        self.maybe_inject_nullify(p);
    }

    /// The C `packet->NextPkt = NULL; packet->data = pkt_p;` step (the template is the packet).
    fn tlp_packet_init(&mut self, p: PktId) {
        self.pkts[p].next = None;
    }

    /// `packet->seq = this->seq; packet->Retry = 0; [TimeStamp]; this->seq++; [outstanding bookkeeping]`.
    fn tlp_commit(&mut self, p: PktId, t: TlpTail) {
        self.pkts[p].seq = self.seq as i32;
        self.pkts[p].retry = 0;
        if t.completion {
            self.pkts[p].time_stamp = self.ticks_since_reset;
        }

        // 12-bit wrap (spec Eq 3-2)
        self.seq = self.seq.wrapping_add(1) & SEQ_MASK;

        if t.expect_cpl {
            self.outstanding_completions += 1;

            // Mark the tag outstanding so the RX path can spot an Unexpected Completion (spec 2.3.2 p.220). Bookkeeping only
            // -- no effect unless CONFIG_CPL_STATUS_CHECK is enabled.
            let tag = get_tlp_tag(&self.pkts[p]) as usize;
            self.outstanding_tags[tag] = 1;
            self.cto_issue(tag as u8);
        }
    }

    /// The `CheckCredits(...)` condition of the credit stall.
    fn tlp_credits_ok(&mut self, p: PktId, t: TlpTail) -> bool {
        let len = if t.data_credits { get_tlp_length_adj(&self.pkts[p]) } else { 0 };
        let f = &self.flwcntl;
        let (st, hc, dc, th, td) = (
            f.fc_state[0],
            f.flow_cntl_hdr_credits[0][t.fc],
            f.flow_cntl_data_credits[0][t.fc],
            f.tx_hdr_credits[0][t.fc],
            f.tx_data_credits[0][t.fc],
        );
        let dis = self.usrconf.disable_fc;
        self.check_credits(dis, st, hc, dc, th, td, len) != 0
    }

    /// `AddPktToQueue` (or the delayed-completion branch) and the transmit credit update. False when it stopped.
    fn tlp_enqueue(&mut self, p: PktId, t: TlpTail) -> bool {
        if t.delay {
            // DL sequencing (spec 3.6.2.1): a delayed completion must NOT consume a sequence number now -- later TLPs would
            // transmit first with higher seqs and the peer's NEXT_RCV_SEQ tracking would Nak the inversion. Return the
            // number to the pool; CheckDelayQueue() assigns the real seq (and recomputes the LCRC) at DEQUEUE time, in
            // transmit order. Flit mode: delayed completions unsupported with this scheme (the FEC parity also covers the
            // seq) -- fail loudly rather than corrupt.
            let node = self.pcie_node();
            if self.usrconf.flit_mode_enable != 0 {
                crate::vprint!(
                    "PartCompletionLockDelay: {}***Error --- delayed completions are not supported in flit mode at node {}{}\n",
                    self.fmt_err(),
                    node,
                    self.fmt_norm()
                );
                self.fatal();
                return false;
            }
            if self.usrconf.inject_lcrc_error != 0 || self.usrconf.inject_nullify != 0 || self.usrconf.inject_length_error != 0 {
                crate::vprint!(
                    "PartCompletionLockDelay: {}***Warning --- armed error injection on a DELAYED completion is healed by the \
                     dequeue-time LCRC restamp; combine injection with immediate completions instead{}\n",
                    self.fmt_err(),
                    self.fmt_norm()
                );
            }
            self.seq = self.seq.wrapping_sub(1) & SEQ_MASK; // un-consume
            self.pkts[p].seq = -2; // "seq unassigned" sentinel
            self.add_pkt_to_queue_delay(p);
        } else {
            self.add_pkt_to_queue(p);
        }

        if self.usrconf.disable_fc == 0 {
            self.flwcntl.tx_hdr_credits[0][t.fc] = self.flwcntl.tx_hdr_credits[0][t.fc].wrapping_add(1);
            if t.data_credits {
                let len = get_tlp_length_adj(&self.pkts[p]);
                self.flwcntl.tx_data_credits[0][t.fc] = self.flwcntl.tx_data_credits[0][t.fc].wrapping_add(data_credits_for(len));
            }
        }
        true
    }

    /// The tail of a TLP creator, waiting (by driving `SendPacket`) where C waits.
    async fn tlp_issue(&mut self, p: PktId, t: TlpTail, queue: bool) -> Option<PktId> {
        if t.wait_window {
            // Eq 3-1: hold new TLPs at >=2048 outstanding
            self.wait_tx_seq_window().await;
            if self.port.stopped() {
                return None;
            }
        }
        self.tlp_commit(p, t);

        // Check there's enough space. If not call SendPacket to force out any packets on queue (that do have space), or idle
        // if queue empty
        if self.usrconf.disable_fc == 0 {
            while !self.tlp_credits_ok(p, t) {
                self.send_packet().await;
                if self.port.stopped() {
                    return None;
                }
            }
        }

        if !self.tlp_enqueue(p, t) {
            return None;
        }

        if !queue {
            self.send_packet().await;
            None
        } else {
            Some(p)
        }
    }

    /// The tail of a TLP creator with `queue = true` inside the drain: a stall is C's re-entered `SendPacket`.
    fn tlp_issue_q(&mut self, p: PktId, t: TlpTail) -> Option<PktId> {
        if t.wait_window {
            self.wait_tx_seq_window_q();
            if self.port.stopped() {
                return None;
            }
        }
        self.tlp_commit(p, t);

        if self.usrconf.disable_fc == 0 && !self.tlp_credits_ok(p, t) {
            self.send_packet_reentered();
            return None;
        }

        if !self.tlp_enqueue(p, t) {
            return None;
        }
        Some(p)
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Raw TLPs (tl.rs, TL4): no C counterpart
    // -----------------------------------------------------------------------------------------------------------------

    /// Register the TL callback of pass-through mode (`CONFIG_TL_PASSTHROUGH`). Call it after `initialise_pcie`, which
    /// clears it.
    pub fn register_tl_callback(&mut self, cb: crate::tl::TlCallback) {
        self.tl_cb = Some(cb);
    }

    /// The synchronous front of `send_raw_tlp`: validate, frame, set the sequence number, CRCs and injection.
    fn send_raw_tlp_front(&mut self, hdr: &[u32], payload: &[u32], digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("SendRawTlp") {
            return None;
        }
        let f = crate::tl::tlp_fields(hdr);
        let hdr_dws = if f.fmt & 1 != 0 { 4 } else { 3 };
        let has_data = f.fmt & 2 != 0;
        let class = crate::tl::classify(f.fmt, f.type_);
        let bad = if hdr.len() != hdr_dws {
            Some("header length does not match the Fmt 4DW bit")
        } else if class.is_none() {
            Some("unsupported Fmt/Type")
        } else if has_data != !payload.is_empty() {
            Some("payload does not match the Fmt data bit")
        } else if payload.len() > (MAX_PAYLOAD_BYTES / 4) as usize {
            Some("payload longer than 1024 DWs")
        } else {
            None
        };
        if let Some(why) = bad {
            crate::vprint!("SendRawTlp: {}***Error --- {} at node {}{}\n", self.fmt_err(), why, node, self.fmt_norm());
            self.fatal();
            return None;
        }
        let class = class?;

        // STP, seq (filled below), header and payload DWs big-endian, ECRC placeholder (if any), LCRC placeholder, END
        let tail = if digest { c::TAILDWDIGEST } else { c::TAILDWNODIGEST } as usize;
        let mut d: Vec<PktData> = Vec::with_capacity(3 + 4 * (hdr.len() + payload.len()) + tail + 2);
        d.extend_from_slice(&[STP, 0, 0]);
        for w in hdr.iter().chain(payload) {
            d.extend(w.to_be_bytes().iter().map(|&b| PktData::from(b)));
        }
        d.resize(d.len() + tail, 0);
        d.push(END);
        d.push(PKT_TERMINATION);
        // TD bit (header byte 2, bit 7) set iff a digest is sent
        let td = c::TLP_TD_BYTE_OFFSET as usize;
        d[td] = if digest { d[td] | 0x80 } else { d[td] & !0x80 };

        let p = self.pkts.alloc(Pkt { data: d, ..Default::default() });
        let seq = self.seq;
        set_dllp_seq(&mut self.pkts[p], seq);
        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let fc = match class {
            crate::tl::TlpClass::Posted => FC_POST,
            crate::tl::TlpClass::NonPosted => FC_NONPOST,
            crate::tl::TlpClass::Completion => FC_CMPL,
        };
        let t = TlpTail {
            fc,
            wait_window: true,
            expect_cpl: class == crate::tl::TlpClass::NonPosted,
            data_credits: has_data,
            completion: class == crate::tl::TlpClass::Completion,
            delay: false,
        };
        Some((p, t))
    }

    /// Send an arbitrary TLP: `hdr` is the 3 or 4 header DWs exactly as given (big-endian wire order; the TD bit is set iff
    /// `digest`), `payload` the data DWs (empty iff the header's Fmt has no data). Framing, sequence number, ECRC (if
    /// `digest`), LCRC, error injection, credit stall and issue are those of every other TLP creator; the flow-control class
    /// comes from the header's Fmt/Type, non-posted requests are counted as outstanding by tag. `queue` true only queues it.
    pub async fn send_raw_tlp(&mut self, hdr: &[u32], payload: &[u32], digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.send_raw_tlp_front(hdr, payload, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// `send_raw_tlp` with `queue = true` from inside the drain (a sequence-window or credit stall is fatal).
    pub fn send_raw_tlp_q(&mut self, hdr: &[u32], payload: &[u32], digest: bool) -> Option<PktId> {
        let (p, t) = self.send_raw_tlp_front(hdr, payload, digest)?;
        self.tlp_issue_q(p, t)
    }

    /// The `CreateTlpTemplate` call and its failure stop.
    fn tlp_template(&mut self, fname: &str, type_: i32, addr: u64, length: i32, digest: bool) -> Option<(PktId, usize)> {
        let mut data_p = 0usize;
        match self.create_tlp_template(type_, addr, length, i32::from(digest), &mut data_p) {
            Some(p) => Some((p, data_p)),
            None => {
                let node = self.pcie_node();
                crate::vprint!("{}: {}***Error --- CreateTlpTemplate failed at node {}{}\n", fname, self.fmt_err(), node, self.fmt_norm());
                self.fatal();
                None
            }
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Error injection
    // -----------------------------------------------------------------------------------------------------------------

    /// Error-injection hook (additive, off by default). When the per-node InjectLcrcError flag is armed, flip a single bit
    /// in the just-computed LCRC of the next transmitted TLP so the wire CRC is wrong, then disarm (one-shot). The LCRC is
    /// located the way CalcLcrc() places it.
    // C: pcie.c:MaybeInjectLcrcError
    pub(crate) fn maybe_inject_lcrc_error(&mut self, pkt: PktId) {
        if self.usrconf.inject_lcrc_error == 0 {
            return;
        }

        let p = &mut self.pkts[pkt];
        let mut i = DLLP_SEQ_OFFSET;
        while p.at(i + LCRC_TERMINATION_LOOKAHEAD) != PKT_TERMINATION {
            i += 1;
        }

        // Corrupt the first LCRC byte (single bit flip). A single bit is deliberately *not* the bitwise inverse used to mark
        // a nullified TLP, so the receiver takes the bad-CRC -> NAK path.
        let v = p.at(i) ^ 0x01;
        p.put(i, v);

        // One-shot: disarm so subsequent TLPs are clean again.
        self.usrconf.inject_lcrc_error = 0;

        let node = self.pcie_node();
        crate::vprint!("MaybeInjectLcrcError: Info --- injected LCRC bit error into next TLP at node {}\n", node);
    }

    /// Gen6 flit mode (#3/#7): FEC-protect the framed TLP on the wire. When flit mode is enabled, compute FEC_BYTES of
    /// Reed-Solomon parity per FLIT_DATA_BYTES chunk of the framed TLP (seq..LCRC) and insert them before END, so the
    /// parity travels with the packet. Gated: flit mode off => no-op => byte-identical.
    // C: pcie.c:MaybeAddFlitFec
    pub(crate) fn maybe_add_flit_fec(&mut self, pkt: PktId) {
        if self.usrconf.flit_mode_enable == 0 {
            return;
        }

        let p = &mut self.pkts[pkt];

        // Locate END (a control symbol > a data byte; immediately follows the LCRC). Stop at ANY terminator (END/EDB/TERM)
        // so a malformed frame can never take the scan past its allocation; only END-terminated frames are FEC-framed.
        let mut e = DLLP_SEQ_OFFSET;
        while e < MAX_RAW_PKT_SIZE && p.at(e) != END && p.at(e) != EDB && p.at(e) != PKT_TERMINATION {
            e += 1;
        }
        if e >= MAX_RAW_PKT_SIZE || p.at(e) != END {
            return; // no END: not framed
        }

        // FEC covers the framed TLP payload bytes pkt[DLLP_SEQ_OFFSET..e-1] (the STP at pkt[0] is excluded).
        let n = e as i32 - DLLP_SEQ_OFFSET as i32;
        if n <= 0 {
            return;
        }

        // STRIPE into FLIT_SIZE flits: each carries up to FLIT_DATA_BYTES of data followed by its own FEC_BYTES of parity.
        let nchunks = (n + FLIT_DATA_BYTES - 1) / FLIT_DATA_BYTES;
        let added = (nchunks * FEC_BYTES) as usize;

        // Shift END + PKT_TERMINATION right by the total parity added.
        p.put(e + added, END);
        p.put(e + added + 1, PKT_TERMINATION);

        // Walk chunks BACK TO FRONT: each chunk moves right by c*FEC_BYTES, so going backwards never overwrites source bytes
        // of a chunk not yet encoded.
        let mut flit = [0u8; FLIT_SIZE];
        for ch in (0..nchunks).rev() {
            let off = ch * FLIT_DATA_BYTES;
            let chunk = if ch == nchunks - 1 { n - off } else { FLIT_DATA_BYTES };
            let dst = DLLP_SEQ_OFFSET + (off + ch * FEC_BYTES) as usize;

            for i in 0..chunk as usize {
                flit[i] = (p.at(DLLP_SEQ_OFFSET + off as usize + i) & 0xff) as u8;
            }
            flit[chunk as usize..(chunk + FEC_BYTES) as usize].fill(0);
            fec_encode(&mut flit, chunk + FEC_BYTES);

            for i in 0..(chunk + FEC_BYTES) as usize {
                p.put(dst + i, flit[i] as PktData);
            }
        }
    }

    /// Undo an injected flit corruption, so the replayed packet goes out clean (as a real retry buffer would). Called on
    /// the NAK replay rewind.
    // C: pcie.c:RestoreFlitErrors
    pub(crate) fn restore_flit_errors(&mut self) {
        let Some(id) = self.flit_inj_pkt else {
            return;
        };

        // C-BUG: the C keeps a raw pointer; paths that free the packet without clearing it (the DisableAck purge) leave it
        // dangling and this writes freed memory. Here a freed packet is skipped.
        if self.pkts.live(id) {
            for i in 0..self.flit_inj_cnt.max(0) as usize {
                let pos = self.flit_inj_pos[i] as usize;
                let v = self.pkts[id].at(pos) ^ 0x5A; // XOR is its own inverse
                self.pkts[id].put(pos, v);
            }
        }

        let node = self.pcie_node();
        crate::vprint!("RestoreFlitErrors: Info --- replaying repaired TLP ({} byte(s)) at node {}\n", self.flit_inj_cnt, node);

        self.flit_inj_pkt = None;
        self.flit_inj_cnt = 0;
    }

    /// Corrupt InjectFlitErrors bytes of the next TLP, AFTER the flit FEC parity has been added, to exercise the receiver's
    /// flit FEC + replay (#7). <=6 scattered byte errors are corrected by the RS-FEC; more are uncorrectable so the LCRC
    /// fails -> NAK -> replay. One-shot. The corrupted positions are recorded so the replay can undo them.
    // C: pcie.c:MaybeInjectFlitErrors
    pub(crate) fn maybe_inject_flit_errors(&mut self, pkt: PktId) {
        // Gate on flit mode too: with no parity block present, `last` below would point before the LCRC.
        if self.usrconf.inject_flit_errors <= 0 || self.usrconf.flit_mode_enable == 0 {
            return;
        }

        // Locate END (now after the FEC block: [...LCRC, FEC(FEC_BYTES), END, TERM]).
        let mut e = DLLP_SEQ_OFFSET;
        while e < MAX_RAW_PKT_SIZE && self.pkts[pkt].at(e) != END {
            e += 1;
        }
        if e >= MAX_RAW_PKT_SIZE {
            return;
        }

        // Corrupt bytes BACKWARD from the last LCRC byte (just before the FEC block), i.e. the LCRC + trailing payload --
        // NOT the header/length -- so receiver flow-control accounting stays valid.
        let last = e as i32 - FEC_BYTES - 1; // last LCRC byte
        let count = self.usrconf.inject_flit_errors;
        self.flit_inj_pkt = Some(pkt);
        self.flit_inj_cnt = 0;
        for i in 0..count {
            let p = last - i;
            if p <= DLLP_SEQ_OFFSET as i32 + 8 {
                break; // never touch header/length bytes
            }
            let v = self.pkts[pkt].at(p as usize) ^ 0x5A;
            self.pkts[pkt].put(p as usize, v);
            if (self.flit_inj_cnt as usize) < MAX_FLIT_INJ {
                self.flit_inj_pos[self.flit_inj_cnt as usize] = p; // remember, to undo on replay
                self.flit_inj_cnt += 1;
            }
        }

        let node = self.pcie_node();
        crate::vprint!("MaybeInjectFlitErrors: Info --- corrupted {} flit byte(s) in next TLP at node {}\n", count, node);
        self.usrconf.inject_flit_errors = 0; // one-shot
    }

    /// Spec Eq 3-1 (p.289): the transmitter must CEASE ACCEPTING TLPs while (NEXT_TRANSMIT_SEQ - ACKD_SEQ) mod 4096 >=
    /// 2048. Spins SendPacket like the credit waits so acks can arrive.
    // C: pcie.c:WaitTxSeqWindow
    pub(crate) async fn wait_tx_seq_window(&mut self) {
        let mut warned = false;

        if self.usrconf.disable_ack != 0 {
            return; // no ack machinery: window bookkeeping not meaningful
        }

        while self.ackd_seq >= 0 && (self.seq.wrapping_sub(self.ackd_seq as u32) & SEQ_MASK) >= 2048 {
            if !warned {
                self.wait_tx_seq_window_warn();
                warned = true;
            }
            self.send_packet().await;
            if self.port.stopped() {
                return;
            }
        }
    }

    fn wait_tx_seq_window_warn(&mut self) {
        let node = self.pcie_node();
        crate::vprint!(
            "WaitTxSeqWindow: Info --- TX seq window stall (Eq 3-1): {} outstanding at node {}\n",
            (self.seq.wrapping_sub(self.ackd_seq as u32) & SEQ_MASK) as i32,
            node
        );
    }

    /// `WaitTxSeqWindow` inside the drain: a full window is C's re-entered `SendPacket` (after the stall warning).
    // C: pcie.c:WaitTxSeqWindow
    pub(crate) fn wait_tx_seq_window_q(&mut self) {
        if self.usrconf.disable_ack != 0 {
            return;
        }
        if self.ackd_seq >= 0 && (self.seq.wrapping_sub(self.ackd_seq as u32) & SEQ_MASK) >= 2048 {
            self.wait_tx_seq_window_warn();
            self.send_packet_reentered();
        }
    }

    /// Corrupt a header LENGTH byte of the next TLP after LCRC/FEC generation (a wire error on the length field). One-shot.
    /// Recorded in the flit_inj tables so the NAK replay rewind (RestoreFlitErrors) undoes it.
    // C: pcie.c:MaybeInjectLengthError
    pub(crate) fn maybe_inject_length_error(&mut self, pkt: PktId) {
        if self.usrconf.inject_length_error == 0 {
            return;
        }

        let v = self.pkts[pkt].at(TLP_LENGTH_OFFSET + 1) ^ 0x5A; // same XOR RestoreFlitErrors undoes
        self.pkts[pkt].put(TLP_LENGTH_OFFSET + 1, v);

        self.flit_inj_pkt = Some(pkt);
        self.flit_inj_cnt = 0;
        if (self.flit_inj_cnt as usize) < MAX_FLIT_INJ {
            self.flit_inj_pos[self.flit_inj_cnt as usize] = (TLP_LENGTH_OFFSET + 1) as i32;
            self.flit_inj_cnt += 1;
        }

        let node = self.pcie_node();
        crate::vprint!("MaybeInjectLengthError: Info --- corrupted LENGTH byte of next TLP at node {}\n", node);
        self.usrconf.inject_length_error = 0; // one-shot
    }

    /// Error-injection hook: when armed AND the next TLP carries a digest, flip a bit of its ECRC and recompute the LCRC,
    /// so the link CRC stays valid but the end-to-end ECRC check fails. One-shot (disarmed regardless).
    // C: pcie.c:MaybeInjectEcrcError
    pub(crate) fn maybe_inject_ecrc_error(&mut self, pkt: PktId) {
        if self.usrconf.inject_ecrc_error == 0 {
            return;
        }

        // Disarm regardless (one-shot); only act on digest TLPs.
        self.usrconf.inject_ecrc_error = 0;

        if !tlp_has_digest(&self.pkts[pkt]) {
            return;
        }

        let mut i = DLLP_SEQ_OFFSET;
        while self.pkts[pkt].at(i + ECRC_TERMINATION_LOOKAHEAD) != PKT_TERMINATION {
            i += 1;
        }

        // Corrupt the first ECRC byte, then refresh the LCRC so the link CRC passes and only the end-to-end ECRC is wrong.
        let v = self.pkts[pkt].at(i) ^ 0x01;
        self.pkts[pkt].put(i, v);
        self.with_pkt_data(pkt, |e, d| e.calc_lcrc(d));

        let node = self.pcie_node();
        crate::vprint!("MaybeInjectEcrcError: Info --- injected ECRC bit error into next TLP at node {}\n", node);
    }

    /// Error-injection hook: set the EP (poison) bit on the next TLP and recompute the LCRC -- a valid poisoned TLP (data
    /// poisoning / error forwarding, not a CRC error). One-shot.
    // C: pcie.c:MaybeInjectPoison
    pub(crate) fn maybe_inject_poison(&mut self, pkt: PktId) {
        if self.usrconf.inject_poison == 0 {
            return;
        }

        self.usrconf.inject_poison = 0;

        // Set the EP bit, then refresh the LCRC so the poisoned TLP is otherwise valid. The EP bit is invariant for ECRC.
        set_tlp_ep(&mut self.pkts[pkt], 1);
        self.with_pkt_data(pkt, |e, d| e.calc_lcrc(d));

        let node = self.pcie_node();
        crate::vprint!("MaybeInjectPoison: Info --- set EP (poison) bit on next TLP at node {}\n", node);
    }

    /// Error-injection hook: nullify the next TLP (END -> EDB and the 4 LCRC bytes inverted); the receiver discards it
    /// silently. One-shot.
    // C: pcie.c:MaybeInjectNullify
    pub(crate) fn maybe_inject_nullify(&mut self, pkt: PktId) {
        if self.usrconf.inject_nullify == 0 {
            return;
        }

        self.usrconf.inject_nullify = 0;

        let p = &mut self.pkts[pkt];
        let mut i = DLLP_SEQ_OFFSET;
        while p.at(i + LCRC_TERMINATION_LOOKAHEAD) != PKT_TERMINATION {
            i += 1;
        }

        // Invert the 4 LCRC bytes and turn the END terminator into EDB.
        for j in 0..4 {
            let v = p.at(i + j) ^ 0xff;
            p.put(i + j, v);
        }
        p.put(i + 4, EDB);

        let node = self.pcie_node();
        crate::vprint!("MaybeInjectNullify: Info --- nullified next TLP (EDB + inverted LCRC) at node {}\n", node);
    }

    // -----------------------------------------------------------------------------------------------------------------
    // SendPacket
    // -----------------------------------------------------------------------------------------------------------------

    /// Drop the head-of-queue packets a received Ack/Nak acknowledges (`SEQ_LE(seq, upto)`, or DLLPs).
    fn purge_acked(&mut self, upto: i32) {
        while let Some(h) = self.head_p {
            if Some(h) == self.send_p {
                break;
            }
            let s = self.pkts[h].seq;
            if !((s != DLLP_SEQ_ID && seq_le(s, upto)) || s == DLLP_SEQ_ID) {
                break;
            }
            self.head_p = self.pkts[h].next;
            // Drop any injection record pointing at this buffer before it is freed.
            if self.flit_inj_pkt == Some(h) {
                self.flit_inj_pkt = None;
                self.flit_inj_cnt = 0;
            }
            self.pkts.take(h);
        }
        if self.head_p.is_none() {
            self.head_p = self.send_p;
            self.end_p = self.send_p;
        }
    }

    /// Snapshot a pending Ack/Nak into its holder and put it at the front of the send list (the holder's data is the
    /// first `MAX_DLLP_BYTES` symbols, as C copies into its stack holder).
    fn hold_dllp(&mut self, src: PktId, holder: PktId) {
        let s = &self.pkts[src];
        let mut h = s.clone();
        h.data = (0..MAX_DLLP_BYTES).map(|i| s.at(i)).collect();
        h.next = self.send_p;
        self.pkts[holder] = h;
        self.send_p = Some(holder);
        self.pkts.take(src);
    }

    /// Processes the send queue (with Ack/Nak and replay housekeeping first), striping it across the lanes until it is
    /// exhausted, receiving one lane input per lane write.
    // C: pcie.c:SendPacket
    pub async fn send_packet(&mut self) {
        let node = self.pcie_node();
        let mut idx: usize = 0;
        let mut link_in = [0u32; MAX_LINK_WIDTH];
        let mut link_out = [0 as PktData; MAX_LINK_WIDTH];
        let mut padding = false;
        let mut sdp_output = false;

        if self.draining_queue {
            crate::vprint!("SendPacket: {}***Error --- Re-entered SendPacket() at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return;
        }

        self.draining_queue = true;

        // If we have outstanding Acks, clear the head of the queue for the acknowledged packets
        if self.usrconf.disable_ack == 0 {
            // Service received acknowledges
            if self.curr_ack != NULLACK {
                let upto = self.curr_ack;
                self.purge_acked(upto);
                self.ackd_seq = self.curr_ack; // spec: load ACKD_SEQ from the Ack field

                // 16C: REPLAY_TIMER restarts on any Ack that leaves TLPs outstanding (spec p.289 'reset and restart').
                if self.head_p.is_some() && self.head_p != self.send_p {
                    self.replay_timer_start = self.get_cycle_count();
                }
                self.replay_num = 0; // spec: progress-making Ack resets REPLAY_NUM

                self.curr_ack = NULLACK;
            }

            // If we have received a NAK, reset the send pointer to the NAK'ed packet
            if self.curr_nak != NULLACK {
                // Undo any injected flit corruption: the error was on the wire, so the replayed TLP goes out clean.
                self.restore_flit_errors();

                // Spec p.298 purge-then-replay: the Nak's field is LAST-GOOD, so it ACKNOWLEDGES everything through that
                // seq -- purge those from the retry buffer (loading ACKD_SEQ), then replay from the oldest remaining TLP.
                let upto = self.curr_nak;
                self.purge_acked(upto);
                self.ackd_seq = self.curr_nak; // Nak's ack-part loads ACKD_SEQ too
                self.send_p = self.head_p; // replay from the oldest remaining

                // 16C: spec p.293 -- REPLAY_NUM increments on EVERY replay initiation (Nak included, by 2 in NFM at
                // <=32GT); rollover past the 3-replay budget mandates LTSSM retrain -- model logs and rearms the timer.
                self.replay_num += 2;
                if self.replay_num > 6 {
                    crate::vprint!(
                        "SendPacket: {}***Warning --- REPLAY_NUM rollover (Nak-initiated) at node {}; spec mandates retrain -- \
                         model keeps replaying{}\n",
                        self.fmt_err(),
                        node,
                        self.fmt_norm()
                    );
                    self.replay_num = 0;
                }
                if self.usrconf.replay_timer_limit > 0 {
                    self.replay_timer_start = self.get_cycle_count(); // spec: reset on Nak
                }
                self.curr_nak = NULLACK;
            }

            // REPLAY_TIMER (spec 3.6.2.1, simplified cycle-count limit; 0 = off). If the oldest transmitted TLP has waited
            // unacknowledged longer than the limit, auto-replay from it.
            if self.usrconf.replay_timer_limit > 0 {
                let outstanding = match self.head_p {
                    Some(h) => Some(h) != self.send_p && self.pkts[h].seq != DLLP_SEQ_ID,
                    None => false,
                };
                if outstanding {
                    let h = self.head_p.unwrap();
                    if self.replay_timer_start == 0 {
                        self.replay_timer_start = self.get_cycle_count();
                    } else if self.get_cycle_count().wrapping_sub(self.replay_timer_start) > self.usrconf.replay_timer_limit as u32 {
                        self.replay_num += 2; // spec p.293: +2 per replay in NFM at <=32GT
                        crate::vprint!(
                            "SendPacket: Info --- REPLAY_TIMER expired (num {}): replaying from seq {} at node {}\n",
                            self.replay_num,
                            self.pkts[h].seq,
                            node
                        );

                        // Replay Timer Timeout, Transmitter (spec Table 6-4 p.686): correctable -> ERR_COR. Deferred:
                        // Message() from inside the drain would re-enter SendPacket, so count now, queue after the drain.
                        if self.usrconf.err_sig_enable != 0 {
                            self.pending_err_cor_msgs += 1;
                        }

                        // Rollover at >6, not >3: REPLAY_NUM increments by 2 per replay in NFM at <=32GT (spec p.293).
                        if self.replay_num > 6 {
                            crate::vprint!(
                                "SendPacket: {}***Warning --- REPLAY_NUM rollover at node {}; spec mandates LTSSM retrain -- \
                                 model keeps replaying (simplification){}\n",
                                self.fmt_err(),
                                node,
                                self.fmt_norm()
                            );
                            self.replay_num = 0;

                            // REPLAY_NUM Rollover, Transmitter (spec Table 6-4 p.687): correctable -> ERR_COR (deferred).
                            if self.usrconf.err_sig_enable != 0 {
                                self.pending_err_cor_msgs += 1;
                            }
                        }
                        self.send_p = self.head_p;
                        self.replay_timer_start = self.get_cycle_count();
                    }
                } else {
                    self.replay_timer_start = 0; // nothing outstanding: disarm
                    self.replay_num = 0;
                }
            }

            // If we've Ack/Naks to send, insert to front of send list
            if let Some(nk) = self.nak_to_send_p {
                if self.get_cycle_count().wrapping_sub(self.pkts[nk].time_stamp) > self.usrconf.ack_rate as u32 {
                    // Snap shot the Nak to send (it may get overwritten by new input), free it, mark as sent
                    self.hold_dllp(nk, NAK_HOLDER);
                    self.nak_to_send_p = None;
                }
            }

            if let Some(ak) = self.ack_to_send_p {
                if self.get_cycle_count().wrapping_sub(self.pkts[ak].time_stamp) > self.usrconf.ack_rate as u32 {
                    self.hold_dllp(ak, ACK_HOLDER);
                    self.ack_to_send_p = None;
                }
            }
        }

        // Main output packet loop
        loop {
            let mut lanes = 0;
            while lanes < self.link_width {
                let l = lanes as usize;

                // Flag when an SDP is output for this cycle (sticky)
                if !sdp_output && !padding {
                    if let Some(sp) = self.send_p {
                        sdp_output = self.pkts[sp].at(idx) == SDP;
                    }
                }

                // Whilst in padding mode, encode to end of lanes with PAD, else encode data; nothing to send: IDLE
                link_out[l] = if padding {
                    PAD
                } else if let Some(sp) = self.send_p {
                    let v = self.pkts[sp].at(idx);
                    idx += 1;
                    v
                } else {
                    0
                };

                // Gen3 128b/130b: at each TLP/DLLP framing token (STP/SDP) reset all TX scrambler banks to their per-lane
                // seeds; the receiver resets on the same token (ExtractPhyInput), keeping the two banks lock-step.
                if self.usrconf.use_128b130b != 0 && (link_out[l] == STP || link_out[l] == SDP) {
                    crate::codec::gen3_reset_tx_banks(&mut self.codec);
                }

                // SI substrate: reset this lane's TX waveform state at the framing token. Gated on SI mode.
                if self.usrconf.si_mode_enable != 0 && (link_out[l] == STP || link_out[l] == SDP) {
                    si_reset_lane_signal(&mut self.si, l, SI_DIR_TX);
                }

                // Encode the data. For Gen3 128b/130b, mark whether this symbol is packet content (a TLP/DLLP is being
                // transmitted and we are not padding) so only packet payload bytes are scrambled.
                let in_packet = i32::from(self.send_p.is_some() && !padding);
                let mut code = crate::codec::encode(
                    link_out[l] as i32,
                    self.usrconf.disable_scrambling,
                    self.usrconf.disable_8b10b,
                    lanes,
                    self.link_width,
                    &mut self.codec,
                    self.usrconf.use_128b130b,
                    in_packet,
                    self.usrconf.tx_precode_on,
                );

                // SI substrate (gated, off by default): drive the encoded symbol through the per-lane sampled-waveform
                // sublayer before it goes on the wire.
                if self.usrconf.si_mode_enable != 0 {
                    code = si_process_symbol_tx(&mut self.si, code, l);
                }

                // Output codes to current lanes and read input
                link_in[l] = self.port.vwrite(LINKADDR0 + lanes as u32, code, lanes != self.link_width - 1).await;

                // Last lane
                if lanes == self.link_width - 1 {
                    // Display raw data
                    self.disp_raw(&link_out, 0);

                    // Process input values
                    self.extract_phy_input(&link_in);

                    // Clear any padding status on last lane
                    padding = false;
                    sdp_output = false;
                } else {
                    // If not already padding, monitor for padding status; i.e. Output DLLP and next to send is DLLP, or
                    // nothing to send.
                    if !padding {
                        padding = match self.send_p {
                            Some(sp) => {
                                let p = &self.pkts[sp];
                                p.at(idx) == PKT_TERMINATION && sdp_output && p.next.is_some_and(|n| self.pkts[n].seq == DLLP_SEQ_ID)
                            }
                            None => false,
                        };
                    }
                }

                // At end of packet move to next unless padding
                if let Some(sp) = self.send_p {
                    if !padding && self.pkts[sp].at(idx) == PKT_TERMINATION {
                        // At the end of the packet output DLLP/TLP to display
                        if self.pkts[sp].at(0) == SDP {
                            self.disp_dll(sp, false);
                        } else {
                            self.disp_tl(sp, false);
                        }

                        self.pkts[sp].retry += 1;
                        self.send_p = self.pkts[sp].next;
                        idx = 0;
                        padding = self.send_p.is_none();
                    }
                }

                lanes += 1;
            }

            if self.send_p.is_none() {
                break;
            }
        }

        // If acknowledges disabled, then delete all the packets on the queue---the user code is responsible for retries
        if self.usrconf.disable_ack != 0 {
            while let Some(h) = self.head_p {
                self.head_p = self.pkts[h].next;
                self.pkts.take(h);
            }
            self.head_p = None;
            self.end_p = None;
            self.send_p = None;
        }

        self.draining_queue = false;

        // Autonomous ERR_COR for TX-side detections that fired inside the drain above (REPLAY_TIMER expiry / REPLAY_NUM
        // rollover, spec Table 6-4 pp.686-687), queued now (queue=true -- they transmit on the next drain).
        while self.pending_err_cor_msgs > 0 {
            self.pending_err_cor_msgs -= 1;
            self.pcie_send_err_msg(MSG_ERR_COR, "REPLAY_TIMER expiry / REPLAY_NUM rollover");
            if self.port.stopped() {
                return;
            }
        }

        // Send out any accumulated skips
        while self.skip_scheduled != 0 && self.usrconf.disable_skips == 0 {
            self.send_os(SKP).await;
            if self.port.stopped() {
                return;
            }
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Gen6 flit-mode continuous-stream TX (spec 4.2.3.4.1 p.357) and the P6 flit retry mechanism (spec 4.2.3.4.2.1).
    // Each 256-byte flit goes on the wire as the payload of a Memory Write to FLIT_CARRIER_ADDR. All Ack/Nak/replay sends
    // are queued so they are safe from inside the RX drain.
    // -----------------------------------------------------------------------------------------------------------------

    fn flit_carrier_data(flit: &[u8]) -> Vec<PktData> {
        (0..FLIT_SIZE).map(|i| flit[i] as PktData).collect()
    }

    /// Put one 256-byte flit on the wire as a carrier Memory Write.
    // C: pcie.c:FlitCarrierEmit
    pub(crate) async fn flit_carrier_emit(&mut self, flit: &[u8], queue: i32) {
        let carrier = Self::flit_carrier_data(flit);
        let node = self.pcie_node();
        self.mem_write_digest(FLIT_CARRIER_ADDR, &carrier, FLIT_SIZE as i32, 0, (node + 1) as u32, false, queue != 0).await;
    }

    /// `FlitCarrierEmit` with `queue = true` from inside the drain.
    // C: pcie.c:FlitCarrierEmit
    pub fn flit_carrier_emit_q(&mut self, flit: &[u8]) {
        let carrier = Self::flit_carrier_data(flit);
        let node = self.pcie_node();
        self.mem_write_digest_q(FLIT_CARRIER_ADDR, &carrier, FLIT_SIZE as i32, 0, (node + 1) as u32, false);
    }

    /// Retain a transmitted Payload flit so a Nak can replay it (keyed by seq).
    // C: pcie.c:FlitReplayStore
    pub(crate) fn flit_replay_store(&mut self, seq: i32, flit: &[u8]) {
        let slot = (seq % FLIT_REPLAY_DEPTH as i32) as usize;
        self.replay_buf[slot].copy_from_slice(&flit[..FLIT_SIZE]);
        self.replay_valid[slot] = seq;
    }

    /// Ack (Replay 01b): the peer confirms it received up to `seq`. Purge every retained flit with seq <= acked (mod-1024
    /// window).
    // C: pcie.c:FlitStreamAck
    pub fn flit_stream_ack(&mut self, seq: i32) {
        self.ackd_flit_seq = seq;
        for k in 0..FLIT_REPLAY_DEPTH {
            let v = self.replay_valid[k];
            if v >= 0 && (seq.wrapping_sub(v) as u32 & DLP_SEQ_MASK) < FLIT_REPLAY_DEPTH as u32 {
                self.replay_valid[k] = -1;
            }
        }
    }

    /// `FlitStreamAck` (synchronous already; the receive path's name for it).
    // C: pcie.c:FlitStreamAck
    pub fn flit_stream_ack_q(&mut self, seq: i32) {
        self.flit_stream_ack(seq);
    }

    /// The retained flits `FlitStreamReplayFrom(last_good)` replays, in seq order (with the C wire-path loop guard).
    fn flit_replay_list(&self, last_good: i32) -> Vec<[u8; FLIT_SIZE]> {
        let mut out = Vec::new();
        let mut guard = 0;
        let mut s2 = (last_good.wrapping_add(1) as u32) & DLP_SEQ_MASK;
        while s2 != (self.next_tx_flit_seq & DLP_SEQ_MASK) {
            let slot = (s2 % FLIT_REPLAY_DEPTH as u32) as usize;
            if self.replay_valid[slot] == s2 as i32 {
                out.push(self.replay_buf[slot]);
            }
            guard += 1;
            if guard > FLIT_REPLAY_DEPTH * 2 {
                break; // wire-path loop guard
            }
            s2 = (s2 + 1) & DLP_SEQ_MASK;
        }
        out
    }

    /// Replay every retained flit with seq strictly after `last_good`, in seq order, up to NextTxFlitSeq-1. Queued.
    // C: pcie.c:FlitStreamReplayFrom
    pub async fn flit_stream_replay_from(&mut self, last_good: i32) {
        let list = self.flit_replay_list(last_good);
        for f in &list {
            self.flit_carrier_emit(f, 1).await;
            if self.port.stopped() {
                return;
            }
        }
        let node = self.pcie_node();
        crate::vprint!("---> FLITREPLAY node {} replayed {} flit(s) after seq {}\n", node, list.len(), last_good);
    }

    /// `FlitStreamReplayFrom` from inside the drain.
    // C: pcie.c:FlitStreamReplayFrom
    pub fn flit_stream_replay_from_q(&mut self, last_good: i32) {
        let list = self.flit_replay_list(last_good);
        for f in &list {
            self.flit_carrier_emit_q(f);
            if self.port.stopped() {
                return;
            }
        }
        let node = self.pcie_node();
        crate::vprint!("---> FLITREPLAY node {} replayed {} flit(s) after seq {}\n", node, list.len(), last_good);
    }

    /// Flit CRC then ECC over a flit whose DLP bytes are in place.
    fn flit_seal(flit: &mut [u8; FLIT_SIZE]) {
        let (msg, rest) = flit.split_at_mut(crate::flit::FLIT_OFF_CRC);
        crate::flit6_codec::flit6_crc_calc(msg, &mut rest[..crate::flit6_codec::FLIT6_CRC_LEN]);
        crate::flit6_codec::flit6_ecc_encode(flit);
    }

    /// An IDLE carrier flit carrying an Optimized_Update_FC as its DLP payload (spec Table 4-18).
    fn flit_update_fc_flit(vc: i32, nprh: i32, prh: i32, prd: i32) -> [u8; FLIT_SIZE] {
        let mut flit = [0u8; FLIT_SIZE];
        let mut dlp = [0u8; 6];
        let f = FlitOptFc { vc: vc as u32, nprh: nprh as u32, prh: prh as u32, prd: prd as u32 };

        let d = FlitDlp {
            usage: DLP_USAGE_IDLE_NOP,
            dllp_is_optfc: 1, // Type of DLLP Payload = 1b
            dllp: flit_opt_fc_encode(&f),
            ..Default::default()
        };
        flit_dlp_encode(&d, &mut dlp);

        flit[FLIT_OFF_DLP..FLIT_OFF_DLP + 6].copy_from_slice(&dlp);
        Self::flit_seal(&mut flit);
        flit
    }

    /// Send an Optimized_Update_FC (spec Table 4-18) as the DLP payload of an IDLE carrier flit -- a DLP-carried DLLP on
    /// the wire (P5/P6). Type of DLLP Payload = 1b, bit 31 = 0 marks it Optimized_Update_FC. Queued.
    // C: pcie.c:FlitStreamSendUpdateFc
    pub async fn flit_stream_send_update_fc(&mut self, vc: i32, nprh: i32, prh: i32, prd: i32) {
        let flit = Self::flit_update_fc_flit(vc, nprh, prh, prd);
        self.flit_carrier_emit(&flit, 1).await;
    }

    fn flit_ack_nak_flit(replay_cmd: i32, last_seq: i32) -> [u8; FLIT_SIZE] {
        let mut flit = [0u8; FLIT_SIZE];
        let mut dlp = [0u8; 6];
        flit_dlp_ack_nak(replay_cmd, last_seq as u32, &mut dlp);
        flit[FLIT_OFF_DLP..FLIT_OFF_DLP + 6].copy_from_slice(&dlp);
        Self::flit_seal(&mut flit);
        flit
    }

    /// Send an Ack or Nak carrier flit (a DLP-only IDLE flit) to the peer. Queued.
    // C: pcie.c:FlitStreamSendAckNak
    pub async fn flit_stream_send_ack_nak(&mut self, replay_cmd: i32, last_seq: i32) {
        let flit = Self::flit_ack_nak_flit(replay_cmd, last_seq);
        self.flit_carrier_emit(&flit, 1).await;
    }

    /// `FlitStreamSendAckNak` from inside the drain.
    // C: pcie.c:FlitStreamSendAckNak
    pub fn flit_stream_send_ack_nak_q(&mut self, replay_cmd: i32, last_seq: i32) {
        let flit = Self::flit_ack_nak_flit(replay_cmd, last_seq);
        self.flit_carrier_emit_q(&flit);
    }

    /// Cut every full flit currently available from the TL byte stream (NOP-padding the tail), stamp its DLP bytes, retain
    /// Payload flits for replay and put each on the wire as a carrier Memory Write. No-op unless FlitStreamEnable.
    // C: pcie.c:FlitStreamFlush
    pub async fn flit_stream_flush(&mut self) {
        let mut flit = [0u8; FLIT_SIZE];

        if self.usrconf.flit_stream_enable == 0 {
            return;
        }

        // Bounded: FLIT_TX_QDEPTH*8 flits is far above any legitimate drain and guarantees termination.
        let mut flush_guard = 0;

        while self.flit_tx.qcount > 0 || self.flit_tx.cur_rem > 0 {
            flush_guard += 1;
            if flush_guard > FLIT_TX_QDEPTH * 8 {
                let node = self.pcie_node();
                crate::vprint!(
                    "FlitStreamFlush: {}***Error --- flush runaway at node {}; aborting (qcount={} cur_rem={}){}\n",
                    self.fmt_err(),
                    node,
                    self.flit_tx.qcount,
                    self.flit_tx.cur_rem,
                    self.fmt_norm()
                );
                break;
            }
            let real = flit_stream_tx_build_flit(&mut self.flit_tx, &mut flit);

            // P5: stamp the DLP bytes (spec 4.2.3.4.2, Table 4-16). A flit that carried real TLP bytes is a Payload Flit and
            // consumes a Flit Sequence Number; an all-NOP flit is a NOP Flit and does NOT (footnote 56). CRC/ECC are
            // recomputed after the DLP is written.
            {
                let mut dlp = [0u8; 6];
                let mut this_seq = -1;
                if real > 0 {
                    this_seq = self.next_tx_flit_seq as i32;
                    flit_dlp_payload(self.next_tx_flit_seq, &mut dlp);
                    self.next_tx_flit_seq = (self.next_tx_flit_seq + 1) & DLP_SEQ_MASK;
                    if self.next_tx_flit_seq == 0 {
                        self.next_tx_flit_seq = 1; // skip IDLE seq 0
                    }
                } else {
                    flit_dlp_nop(self.next_tx_flit_seq, &mut dlp);
                }
                flit[FLIT_OFF_DLP..FLIT_OFF_DLP + 6].copy_from_slice(&dlp);
                Self::flit_seal(&mut flit);

                // P6: retain Payload flits for replay before they go on the wire.
                if this_seq >= 0 {
                    self.flit_replay_store(this_seq, &flit);
                }

                // Close the Nak Ignore Window once we transmit a NEW payload flit beyond the replayed range (spec p.363).
                if this_seq >= 0 && self.nak_ignore_seq >= 0 && this_seq > self.nak_ignore_seq {
                    self.nak_ignore_seq = -1;
                    self.nak_win_last_good = -1;
                }

                // P6 test hook: drop exactly one Payload flit on the wire (still retained, still consumed a seq). One-shot.
                if this_seq >= 0 && self.usrconf.flit_drop_one != 0 {
                    self.usrconf.flit_drop_one = 0;
                    let node = self.pcie_node();
                    crate::vprint!("---> FLITDROP node {} dropping Payload flit seq={} (test)\n", node, this_seq);
                    continue;
                }
            }

            self.flit_carrier_emit(&flit, 0).await;
            if self.port.stopped() {
                return;
            }
        }
    }

    /// Register the flit-stream RX callback (one reassembled TLP per call).
    // C: pcie.c:RegisterFlitCallback
    pub fn register_flit_callback(&mut self, cb: Option<FlitCallback>) {
        self.vuser_flit_cb = cb;
    }

    /// Append one TLP's raw bytes to the TL byte stream and flush. Gated on FlitStreamEnable.
    // C: pcie.c:FlitStreamSendTlp
    pub async fn flit_stream_send_tlp(&mut self, tlp: &[u8], len: i32) {
        let node = self.pcie_node();
        if self.usrconf.flit_stream_enable == 0 {
            crate::vprint!(
                "FlitStreamSendTlp: {}***Warning --- FlitStreamEnable is off at node {}; TLP dropped{}\n",
                self.fmt_err(),
                node,
                self.fmt_norm()
            );
            return;
        }
        if flit_stream_tx_push(&mut self.flit_tx, tlp, len) != 0 {
            crate::vprint!("FlitStreamSendTlp: {}***Error --- flit TX stream full at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            return;
        }
        self.flit_stream_flush().await;
    }

    // -----------------------------------------------------------------------------------------------------------------
    // TLP creators
    // -----------------------------------------------------------------------------------------------------------------

    /// User request to send a memory write packet (with digest). `queue` true only adds it to the queue.
    // C: pcie.c:MemWrite
    pub async fn mem_write(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.mem_write_digest(addr, data, length, tag, rid, true, queue).await
    }

    /// The front of `MemWriteDigest`: checks, template, header, payload, CRCs and injection.
    fn mem_write_digest_front(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("MemWriteDigest") {
            return None;
        }

        if !(0..=MAX_PAYLOAD_BYTES).contains(&length) {
            crate::vprint!(
                "MemWriteDigest: {}***Error --- invalid payload length ({}) at node {}{}\n",
                self.fmt_err(),
                length,
                node,
                self.fmt_norm()
            );
            self.fatal();
            return None;
        } else if length != 0 && (addr.wrapping_add((length - 1) as u64) & !MASK_4K_BITS) > (addr & !MASK_4K_BITS) {
            crate::vprint!("MemWriteDigest: {}***Error --- address + length crosses 4K boundary at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        }

        // Create a template for a mem write
        let (p, data_p) = self.tlp_template("MemWriteDigest", c::TL_MWR64 as i32, addr, length, digest)?;

        // Set the tag and sequence number of the packet
        let (tc, seq) = (self.usrconf.tx_tc, self.seq);
        let pk = &mut self.pkts[p];
        set_tlp_tag(pk, tag);
        set_tlp_tc(pk, tc); // spec 2.2.6.6: request Traffic Class
        set_tlp_rid(pk, rid);
        set_dllp_seq(pk, seq);

        for i in 0..length.max(0) as usize {
            pk.put(data_p + i, data[i]);
        }

        // Calc CRCs
        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_POST, wait_window: true, expect_cpl: false, data_credits: true, completion: false, delay: false };
        Some((p, t))
    }

    /// Memory write request with optional digest (ECRC).
    // C: pcie.c:MemWriteDigest
    pub async fn mem_write_digest(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.mem_write_digest_front(addr, data, length, tag, rid, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// `MemWriteDigest` with `queue = true` from inside the drain.
    // C: pcie.c:MemWriteDigest
    pub fn mem_write_digest_q(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool) -> Option<PktId> {
        let (p, t) = self.mem_write_digest_front(addr, data, length, tag, rid, digest)?;
        self.tlp_issue_q(p, t)
    }

    /// User request to send a memory read packet. The data arrives via the user callback; `wait_for_completion` stalls for
    /// it.
    // C: pcie.c:MemRead
    pub async fn mem_read(&mut self, addr: u64, length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.mem_read_lock_digest(addr, length, tag, rid, false, true, queue).await
    }

    /// Memory read request with optional digest.
    // C: pcie.c:MemReadDigest
    pub async fn mem_read_digest(&mut self, addr: u64, length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        self.mem_read_lock_digest(addr, length, tag, rid, false, digest, queue).await
    }

    fn mem_read_lock_digest_front(&mut self, addr: u64, length: i32, tag: i32, rid: u32, lock: bool, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("MemReadDigest") {
            return None;
        }

        if !(0..=MAX_PAYLOAD_BYTES).contains(&length) {
            crate::vprint!("MemReadDigest: {}***Error --- invalid payload ({}) at node {}{}\n", self.fmt_err(), length, node, self.fmt_norm());
            self.fatal();
            return None;
        } else if length != 0 && (addr.wrapping_add((length - 1) as u64) & !MASK_4K_BITS) > (addr & !MASK_4K_BITS) {
            crate::vprint!(
                "MemReadDigest: {}***Error --- address + length crosses 4K boundary at node {}, addr 0x{:x}, length 0x{:x}{}\n",
                self.fmt_err(),
                node,
                addr,
                length as u32,
                self.fmt_norm()
            );
            self.fatal();
            return None;
        }

        // Create a template for a mem read
        let (p, _) = self.tlp_template("MemReadDigest", c::TL_MRD64 as i32 | i32::from(lock), addr, length, digest)?;

        let (tc, seq) = (self.usrconf.tx_tc, self.seq);
        let pk = &mut self.pkts[p];
        set_tlp_tag(pk, tag);
        set_tlp_tc(pk, tc); // spec 2.2.6.6: request Traffic Class
        set_tlp_rid(pk, rid);
        set_dllp_seq(pk, seq);

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_NONPOST, wait_window: true, expect_cpl: true, data_credits: false, completion: false, delay: false };
        Some((p, t))
    }

    /// Memory read request (optionally locked) with optional digest.
    // C: pcie.c:MemReadLockDigest
    pub async fn mem_read_lock_digest(&mut self, addr: u64, length: i32, tag: i32, rid: u32, lock: bool, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.mem_read_lock_digest_front(addr, length, tag, rid, lock, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// Generate a completion packet and add it to the send queue (normally called from ProcessInput for read requests).
    // C: pcie.c:Completion
    pub async fn completion(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, length: i32, tag: i32, cid: u32, rid: u32, queue: bool) -> Option<PktId> {
        self.completion_digest(addr, data, status, fbe, lbe, length, tag, cid, rid, true, queue).await
    }

    /// Completion with optional digest: a PartCompletion whose remaining length equals its length.
    // C: pcie.c:CompletionDigest
    pub async fn completion_digest(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, length: i32, tag: i32, cid: u32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        let node = self.pcie_node();
        if self.not_initialised("CompletionDigest") {
            return None;
        }

        if length < 0 || length > MAX_PAYLOAD_BYTES / 4 {
            crate::vprint!("CompletionDigest: {}***Error --- invalid payload ({}) at node {}\n{}", self.fmt_err(), length, node, self.fmt_norm());
            self.fatal();
            return None;
        }

        // A full completion uses the PartCompletion function, where a remaining length is equal to the actual length
        // indicating no further completions.
        self.part_completion_digest(addr, data, status, fbe, lbe, length, length, tag, cid, rid, digest, queue).await
    }

    /// A delayed (queued) completion with digest.
    // C: pcie.c:CompletionDelay
    pub async fn completion_delay(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, length: i32, tag: i32, cid: u32, rid: u32) -> Option<PktId> {
        self.part_completion_delay(addr, data, status, fbe, lbe, length, length, tag, cid, rid, true, true, true).await
    }

    /// As `completion`, but the remaining length `rlength` may exceed `length` (a non-final completion).
    // C: pcie.c:PartCompletion
    pub async fn part_completion(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, queue: bool) -> Option<PktId> {
        self.part_completion_digest(addr, data, status, fbe, lbe, rlength, length, tag, cid, rid, true, queue).await
    }

    /// Part completion with digest and delay options.
    // C: pcie.c:PartCompletionDelay
    pub async fn part_completion_delay(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, digest: bool, delay: bool, queue: bool) -> Option<PktId> {
        // C-BUG: the C function has no `return` statement (its value is whatever the callee left in the return register,
        // i.e. the callee's value in practice); the callee's value is returned here.
        self.part_completion_lock_delay(addr, data, status, fbe, lbe, rlength, length, tag, cid, rid, false, digest, delay, queue).await
    }

    /// `PartCompletionDelay` with `queue = true` from inside the drain.
    // C: pcie.c:PartCompletionDelay
    pub fn part_completion_delay_q(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, digest: bool, delay: bool) -> Option<PktId> {
        self.part_completion_lock_delay_q(addr, data, status, fbe, lbe, rlength, length, tag, cid, rid, false, digest, delay)
    }

    fn part_completion_lock_delay_front(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, lock: bool, digest: bool, delay: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("PartCompletionLockDelay") {
            return None;
        }

        if length < 0 || length > MAX_PAYLOAD_BYTES / 4 {
            crate::vprint!(
                "PartCompletionLockDelay: {}***Error --- invalid payload ({}) at node {}{}\n",
                self.fmt_err(),
                length,
                node,
                self.fmt_norm()
            );
            self.fatal();
            return None;
        }

        // Create a template for a mem read completion
        let ty = (if length != 0 { c::TL_CPLD } else { c::TL_CPL }) as i32 | i32::from(lock);
        let (p, data_p) = self.tlp_template("PartCompletionLockDelay", ty, addr, length * 4, digest)?;

        let byte_count = if status != 0 { 4 } else { self.calc_byte_count(rlength, fbe, lbe) };
        let low_addr = if status != 0 { 0 } else { (addr | self.calc_lo_addr(fbe) as u64) & 0x7f };
        let (ctc, seq) = (self.completion_tc, self.seq);
        let pk = &mut self.pkts[p];
        set_cpl_tag(pk, tag);
        set_cpl_cid(pk, cid);
        set_cpl_rid(pk, rid);
        // TC echo (spec 2.2.9): a completion inherits the request's Traffic Class (CompletionTc, set from the request in
        // ProcessInput; 0 for user-initiated completions).
        set_tlp_tc(pk, ctc);
        set_cpl_status(pk, status);
        set_cpl_byte_count(pk, byte_count);
        set_cpl_low_addr(pk, low_addr);
        set_dllp_seq(pk, seq);

        for i in 0..(length * 4).max(0) as usize {
            pk.put(data_p + i, data[i] & 0xff);
        }

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        // A dataless Cpl consumes 0 data credits: its raw Length=0 must NOT go through the 0=>1024DW rule.
        let data_credits = self.pkts[p].at(TLP_TYPE_BYTE_OFFSET) & TL_TYPE_WRITE != 0;
        let t = TlpTail { fc: FC_CMPL, wait_window: true, expect_cpl: false, data_credits, completion: true, delay };
        Some((p, t))
    }

    /// Part completion, optionally locked, with digest and delay options. A delayed completion goes to the delay queue and
    /// takes its sequence number at dequeue time.
    // C: pcie.c:PartCompletionLockDelay
    pub async fn part_completion_lock_delay(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, lock: bool, digest: bool, delay: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.part_completion_lock_delay_front(addr, data, status, fbe, lbe, rlength, length, tag, cid, rid, lock, digest, delay)?;
        self.tlp_issue(p, t, queue).await
    }

    /// `PartCompletionLockDelay` with `queue = true` from inside the drain.
    // C: pcie.c:PartCompletionLockDelay
    pub fn part_completion_lock_delay_q(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, lock: bool, digest: bool, delay: bool) -> Option<PktId> {
        let (p, t) = self.part_completion_lock_delay_front(addr, data, status, fbe, lbe, rlength, length, tag, cid, rid, lock, digest, delay)?;
        self.tlp_issue_q(p, t)
    }

    /// Part completion with optional digest, not delayed.
    // C: pcie.c:PartCompletionDigest
    pub async fn part_completion_digest(&mut self, addr: u64, data: &[PktData], status: i32, fbe: i32, lbe: i32, rlength: i32, length: i32, tag: i32, cid: u32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        self.part_completion_delay(addr, data, status, fbe, lbe, rlength, length, tag, cid, rid, digest, false, queue).await
    }

    /// IO write (payload limited to 1 DW), with digest.
    // C: pcie.c:IoWrite
    pub async fn io_write(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.io_write_digest(addr, data, length, tag, rid, true, queue).await
    }

    fn io_write_digest_front(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("IoWriteDigest") {
            return None;
        }

        if (addr & ADDR_DW_OFFSET_MASK).wrapping_add(length as i64 as u64) > 4 {
            crate::vprint!("IoWriteDigest: {}***Error --- payload > 1 at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        } else if addr > ADDR_LO_BIT_MASK {
            crate::vprint!("IoWriteDigest: {}***Error --- 64 bit address at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        }

        // Create a template for an IO write
        let (p, data_p) = self.tlp_template("IoWriteDigest", c::TL_IOWR as i32, addr, length, digest)?;

        let (tc, seq) = (self.usrconf.tx_tc, self.seq);
        let pk = &mut self.pkts[p];
        set_tlp_tag(pk, tag);
        set_tlp_tc(pk, tc); // spec 2.2.6.6: request Traffic Class
        set_tlp_rid(pk, rid);
        set_dllp_seq(pk, seq);

        for i in 0..length.max(0) as usize {
            pk.put(data_p + i, data[i]);
        }

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_NONPOST, wait_window: true, expect_cpl: true, data_credits: true, completion: false, delay: false };
        Some((p, t))
    }

    /// IO write with optional digest.
    // C: pcie.c:IoWriteDigest
    pub async fn io_write_digest(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.io_write_digest_front(addr, data, length, tag, rid, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// IO read (limited to 1 DW), with digest.
    // C: pcie.c:IoRead
    pub async fn io_read(&mut self, addr: u64, length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.io_read_digest(addr, length, tag, rid, true, queue).await
    }

    fn io_read_digest_front(&mut self, addr: u64, length: i32, tag: i32, rid: u32, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("IoReadDigest") {
            return None;
        }

        if (addr & ADDR_DW_OFFSET_MASK).wrapping_add(length as i64 as u64) > 4 {
            crate::vprint!("IoReadDigest: {}***Error --- payload > 1 at bode {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        } else if addr > ADDR_LO_BIT_MASK {
            crate::vprint!("IoReadDigest: {}***Error --- 64 bit address at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        }

        // Create a template for an IO read
        let (p, _) = self.tlp_template("IoReadDigest", c::TL_IORD as i32, addr, length, digest)?;

        let (tc, seq) = (self.usrconf.tx_tc, self.seq);
        let pk = &mut self.pkts[p];
        set_tlp_tag(pk, tag);
        set_tlp_tc(pk, tc); // spec 2.2.6.6: request Traffic Class
        set_tlp_rid(pk, rid);
        set_dllp_seq(pk, seq);

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_NONPOST, wait_window: true, expect_cpl: true, data_credits: false, completion: false, delay: false };
        Some((p, t))
    }

    /// IO read with optional digest.
    // C: pcie.c:IoReadDigest
    pub async fn io_read_digest(&mut self, addr: u64, length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.io_read_digest_front(addr, length, tag, rid, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// Configuration write (limited to 1 DW), with digest.
    // C: pcie.c:CfgWrite
    pub async fn cfg_write(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.cfg_write_digest(addr, data, length, tag, rid, true, queue).await
    }

    fn cfg_write_digest_front(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("CfgWriteDigest") {
            return None;
        }

        if length > 4 {
            crate::vprint!("CfgWriteDigest: {}***Error --- payload length > 1 at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        } else if (addr & 0xffff) > TLP_CFG_LO_ADDR_MASK {
            crate::vprint!("CfgWriteDigest: {}***Error --- index out of range at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        }

        // Create a template for a cfg write
        let mut data_p = 0usize;
        let Some(p) = self.create_tlp_template(c::TL_CFGWR0 as i32, addr, length, i32::from(digest), &mut data_p) else {
            crate::vprint!("CfgWriteDigest: {}***Error --- CreateTlpTemplate failed at node{}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        };

        let seq = self.seq;
        let pk = &mut self.pkts[p];
        set_cfg_tag(pk, tag);
        set_cfg_rid(pk, rid);
        set_cfg_cid(pk, (addr >> 16) as u32);
        set_dllp_seq(pk, seq);

        for i in 0..length.max(0) as usize {
            pk.put(data_p + i, data[i]);
        }

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_NONPOST, wait_window: true, expect_cpl: true, data_credits: true, completion: false, delay: false };
        Some((p, t))
    }

    /// Configuration write with optional digest.
    // C: pcie.c:CfgWriteDigest
    pub async fn cfg_write_digest(&mut self, addr: u64, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.cfg_write_digest_front(addr, data, length, tag, rid, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// Configuration read (limited to 1 DW), with digest.
    // C: pcie.c:CfgRead
    pub async fn cfg_read(&mut self, addr: u64, length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.cfg_read_digest(addr, length, tag, rid, true, queue).await
    }

    fn cfg_read_digest_front(&mut self, addr: u64, length: i32, tag: i32, rid: u32, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("CfgReadDigest") {
            return None;
        }

        if length > 4 {
            crate::vprint!("CfgReadDigest: {}***Error --- payload length > 1 at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        } else if (addr & 0xffff) > TLP_CFG_LO_ADDR_MASK {
            crate::vprint!("CfgReadDigest: {}***Error --- index out of range at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return None;
        }

        // Create a template for a cfg read
        let (p, _) = self.tlp_template("CfgReadDigest", c::TL_CFGRD0 as i32, addr, length, digest)?;

        let (tc, seq) = (self.usrconf.tx_tc, self.seq);
        let pk = &mut self.pkts[p];
        set_tlp_tag(pk, tag);
        set_tlp_tc(pk, tc); // spec 2.2.6.6: request Traffic Class
        set_cfg_rid(pk, rid);
        set_cfg_cid(pk, (addr >> 16) as u32);
        set_dllp_seq(pk, seq);

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_NONPOST, wait_window: true, expect_cpl: true, data_credits: false, completion: false, delay: false };
        Some((p, t))
    }

    /// Configuration read with optional digest.
    // C: pcie.c:CfgReadDigest
    pub async fn cfg_read_digest(&mut self, addr: u64, length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.cfg_read_digest_front(addr, length, tag, rid, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// Generate a message packet (with digest), add it to the send queue and send (if requested).
    // C: pcie.c:Message
    pub async fn message(&mut self, code: i32, data: &[PktData], length: i32, tag: i32, rid: u32, queue: bool) -> Option<PktId> {
        self.message_vendor_digest(code, data, length, tag, rid, 0, true, queue).await
    }

    /// `Message` with `queue = true` from inside the drain.
    // C: pcie.c:Message
    pub fn message_q(&mut self, code: i32, data: &[PktData], length: i32, tag: i32, rid: u32) -> Option<PktId> {
        self.message_vendor_digest_q(code, data, length, tag, rid, 0, true)
    }

    /// Message with optional digest.
    // C: pcie.c:MessageDigest
    pub async fn message_digest(&mut self, code: i32, data: &[PktData], length: i32, tag: i32, rid: u32, digest: bool, queue: bool) -> Option<PktId> {
        self.message_vendor_digest(code, data, length, tag, rid, 0, digest, queue).await
    }

    fn message_vendor_digest_front(&mut self, code: i32, data: &[PktData], length: i32, tag: i32, rid: u32, vend_data: u64, digest: bool) -> Option<(PktId, TlpTail)> {
        let node = self.pcie_node();
        if self.not_initialised("MessageDigest") {
            return None;
        }

        let m = |v: i64| v as i32;
        let (type_, routing) = match code {
            x if x == m(c::MSG_VENDOR_0) || x == m(c::MSG_VENDOR_1) || x == m(c::MSG_SET_PWR_LIMIT) => {
                let ty = if length != 0 || code == m(c::MSG_SET_PWR_LIMIT) { c::TL_MSGD } else { c::TL_MSG };
                (m(ty), m(c::MSG_ROUTE_LOCAL))
            }
            x if x == m(c::MSG_ASSERT_INTA)
                || x == m(c::MSG_ASSERT_INTB)
                || x == m(c::MSG_ASSERT_INTC)
                || x == m(c::MSG_ASSERT_INTD)
                || x == m(c::MSG_DEASSERT_INTA)
                || x == m(c::MSG_DEASSERT_INTB)
                || x == m(c::MSG_DEASSERT_INTC)
                || x == m(c::MSG_DEASSERT_INTD)
                || x == m(c::MSG_PM_ACTIVE_NAK) =>
            {
                (m(c::TL_MSG), m(c::MSG_ROUTE_LOCAL))
            }
            x if x == m(c::MSG_ERR_COR) || x == m(c::MSG_ERR_NONFATAL) || x == m(c::MSG_ERR_FATAL) || x == m(c::MSG_PM_PME) => {
                (m(c::TL_MSG), m(c::MSG_ROUTE_ROOT))
            }
            x if x == m(c::MSG_PME_TO_ACK) => (m(c::TL_MSG), m(c::MSG_ROUTE_GATHER)),
            x if x == m(c::MSG_PME_OFF) || x == m(c::MSG_UNLOCK) => (m(c::TL_MSG), m(c::MSG_ROUTE_BCAST)),
            _ => {
                crate::vprint!(
                    "MessageDigest: {}***Error --- invalid message code ({:x}) at node {}{}\n",
                    self.fmt_err(),
                    code as u32,
                    node,
                    self.fmt_norm()
                );
                self.fatal();
                return None;
            }
        };

        // Create a template for a message
        let (p, data_p) = self.tlp_template("MessageDigest", type_ | routing, 0, length, digest)?;

        let (tc, seq) = (self.usrconf.tx_tc, self.seq);
        let pk = &mut self.pkts[p];
        if code == m(c::MSG_VENDOR_0) || code == m(c::MSG_VENDOR_1) {
            for k in 0..8usize {
                pk.put(11 + k, ((vend_data >> (8 * k)) & 0xff) as PktData);
            }
        }

        set_tlp_tag(pk, tag);
        set_tlp_tc(pk, tc); // spec 2.2.6.6: request Traffic Class
        set_tlp_rid(pk, rid);
        set_msg_code(pk, code);
        set_dllp_seq(pk, seq);

        for i in 0..length.max(0) as usize {
            pk.put(data_p + i, data[i]);
        }

        self.tlp_crc_and_inject(p, digest);
        self.tlp_packet_init(p);

        let t = TlpTail { fc: FC_POST, wait_window: false, expect_cpl: false, data_credits: length != 0, completion: false, delay: false };
        Some((p, t))
    }

    /// Message with vendor data and optional digest.
    // C: pcie.c:MessageVendorDigest
    pub async fn message_vendor_digest(&mut self, code: i32, data: &[PktData], length: i32, tag: i32, rid: u32, vend_data: u64, digest: bool, queue: bool) -> Option<PktId> {
        let (p, t) = self.message_vendor_digest_front(code, data, length, tag, rid, vend_data, digest)?;
        self.tlp_issue(p, t, queue).await
    }

    /// `MessageVendorDigest` with `queue = true` from inside the drain.
    // C: pcie.c:MessageVendorDigest
    pub fn message_vendor_digest_q(&mut self, code: i32, data: &[PktData], length: i32, tag: i32, rid: u32, vend_data: u64, digest: bool) -> Option<PktId> {
        let (p, t) = self.message_vendor_digest_front(code, data, length, tag, rid, vend_data, digest)?;
        self.tlp_issue_q(p, t)
    }

    // -----------------------------------------------------------------------------------------------------------------
    // DLLPs
    // -----------------------------------------------------------------------------------------------------------------

    /// The shared part of SendAck/SendNak: checks, and whether a new packet replaces the pending one.
    fn ack_nak_checks(&mut self, fname: &str, sequence: i32) -> bool {
        let node = self.pcie_node();
        if self.not_initialised(fname) {
            return false;
        }
        if !(0..=4095).contains(&sequence) {
            crate::vprint!("{}: {}***Error --- sequence > 4095 at node {}{}\n", fname, self.fmt_err(), node, self.fmt_norm());
            self.fatal();
            return false;
        }
        true
    }

    /// Build an Ack/Nak DLLP packet for `sequence` (seq DLLP_SEQ_ID, ByteCount 8).
    fn ack_nak_packet(&mut self, type_: i32, sequence: i32) -> Option<PktId> {
        let mut data_p = 0usize;
        let p = self.create_dllp_template(type_, &mut data_p)?;
        {
            let pk = &mut self.pkts[p];
            pk.put(data_p, 0);
            pk.put(data_p + 1, ((sequence >> 8) & 0x0f) as PktData);
            pk.put(data_p + 2, (sequence & 0xff) as PktData);
        }

        // Calc CRC
        self.with_pkt_data(p, |e, d| e.calc_dllp_crc(d));

        let pk = &mut self.pkts[p];
        pk.next = None;
        pk.seq = DLLP_SEQ_ID;
        pk.retry = 0;
        pk.byte_count = 8;
        Some(p)
    }

    /// Schedule an Ack. At most one Ack is pending: a newer sequence supersedes it (keeping its timestamp); SendPacket sends
    /// it in between other traffic.
    // C: pcie.c:SendAck
    pub fn send_ack(&mut self, sequence: i32) {
        for (t, v) in crate::node::take_remote_cfg(self.pcie_node()) {
            self.configure_pcie(t, v);
        }
        if self.initialised && self.usrconf.drop_next_ack != 0 {
            self.usrconf.drop_next_ack = 0;
            let node = self.pcie_node();
            crate::vprint!("SendAck: Info --- TEST: dropping Ack for seq {} at node {}\n", sequence, node);
            return;
        }

        if !self.ack_nak_checks("SendAck", sequence) {
            return;
        }

        // If no Ack pending, or requested Ack is higher than current sequence, generate a new packet and set Ack pointer
        let pending = self.ack_to_send_p;
        if pending.is_none_or(|a| seq_lt(get_dllp_seq(&self.pkts[a]), sequence)) {
            // Free up space for superseded Ack
            let mut old_time_stamp = 0u32;
            if let Some(a) = pending {
                old_time_stamp = self.pkts[a].time_stamp;
                self.pkts.take(a);
            }

            // Generate an Ack data template
            let Some(p) = self.ack_nak_packet(c::DL_ACK as i32, sequence) else {
                return;
            };

            // Carry over outstanding Ack's timestamp, otherwise we might never send one!
            self.pkts[p].time_stamp = if pending.is_some() { old_time_stamp } else { self.get_cycle_count() };

            self.ack_to_send_p = Some(p);
        }
    }

    /// Schedule a Nak (the lowest sequence wins); as `send_ack`.
    // C: pcie.c:SendNak
    pub fn send_nak(&mut self, sequence: i32) {
        if !self.ack_nak_checks("SendNak", sequence) {
            return;
        }

        // If no Nak pending, or requested Nak is lowest sequence, generate a new packet and set NAK pointer to it
        let pending = self.nak_to_send_p;
        if pending.is_none_or(|n| seq_lt(sequence, get_dllp_seq(&self.pkts[n]))) {
            let mut old_time_stamp = 0u32;
            if let Some(n) = pending {
                old_time_stamp = self.pkts[n].time_stamp;
                self.pkts.take(n);
            }

            let Some(p) = self.ack_nak_packet(c::DL_NAK as i32, sequence) else {
                return;
            };

            self.pkts[p].time_stamp = self.get_cycle_count();

            // Carry over outstanding Nak's timestamp, otherwise we might never send one!
            self.pkts[p].time_stamp = if pending.is_some() { old_time_stamp } else { self.get_cycle_count() };

            self.nak_to_send_p = Some(p);
        }
    }

    /// A DLLP with three payload bytes, queued (SendFC/SendPM/SendVendor).
    fn queue_dllp(&mut self, type_: i32, b: [PktData; 3]) {
        let mut data_p = 0usize;
        let Some(p) = self.create_dllp_template(type_, &mut data_p) else {
            return;
        };
        for (k, v) in b.iter().enumerate() {
            self.pkts[p].put(data_p + k, *v);
        }

        // Calc CRC
        self.with_pkt_data(p, |e, d| e.calc_dllp_crc(d));

        let pk = &mut self.pkts[p];
        pk.next = None;
        pk.seq = DLLP_SEQ_ID;
        pk.retry = 0;
        pk.byte_count = 8;

        self.add_pkt_to_queue(p);
    }

    /// Create a flow control DLLP of the given type and credits and queue it. False when it stopped.
    fn send_fc_build(&mut self, type_: i32, vc: i32, hdrfc: i32, datafc: i32) -> bool {
        let node = self.pcie_node();
        if self.not_initialised("SendFC") {
            return false;
        }

        if vc < 0 || vc >= crate::node::NUM_VIRTUAL_CHANNELS as i32 {
            crate::vprint!(
                "SendFC: {}***Error --- invalid virtual channel ({}). Maximum supported = {} at node {}{}\n",
                self.fmt_err(),
                vc,
                crate::node::NUM_VIRTUAL_CHANNELS,
                node,
                self.fmt_norm()
            );
            self.fatal();
            return false;
        } else if hdrfc < 0 || hdrfc > c::DL_MAX_HDRFC as i32 || datafc < 0 || datafc > c::DL_MAX_DATAFC as i32 {
            crate::vprint!(
                "SendFC: {}***Error --- invalid FC credits (hdr={} data={}) at node {}{}\n",
                self.fmt_err(),
                hdrfc,
                datafc,
                node,
                self.fmt_norm()
            );
            self.fatal();
            return false;
        }

        let encoding = type_ | (vc & c::DL_VC_BITS as i32);
        self.queue_dllp(
            encoding,
            [((hdrfc >> 2) as PktData) & 0x3f, (((hdrfc & 0x3) << 6) | ((datafc >> 8) & 0xf)) as PktData, (datafc & 0xff) as PktData],
        );
        true
    }

    /// Create a flow control DLLP, queue it, and send it (unless `queue`).
    // C: pcie.c:SendFC
    pub async fn send_fc(&mut self, type_: i32, vc: i32, hdrfc: i32, datafc: i32, queue: bool) {
        if self.send_fc_build(type_, vc, hdrfc, datafc) && !queue {
            self.send_packet().await;
        }
    }

    /// `SendFC` with `queue = true` from inside the drain.
    // C: pcie.c:SendFC
    pub fn send_fc_q(&mut self, type_: i32, vc: i32, hdrfc: i32, datafc: i32) {
        self.send_fc_build(type_, vc, hdrfc, datafc);
    }

    /// Send a power management DLLP of the given type.
    // C: pcie.c:SendPM
    pub async fn send_pm(&mut self, type_: i32, queue: bool) {
        if self.not_initialised("SendPM") {
            return;
        }
        self.queue_dllp(type_, [0, 0, 0]);
        if !queue {
            self.send_packet().await;
        }
    }

    /// Send a vendor DLLP carrying the low 24 bits of `data`.
    // C: pcie.c:SendVendor
    pub async fn send_vendor(&mut self, queue: bool, data: i32) {
        if self.not_initialised("SendVendor") {
            return;
        }
        self.queue_dllp(
            c::DL_VENDOR as i32,
            [((data >> 16) & 0xff) as PktData, ((data >> 8) & 0xff) as PktData, (data & 0xff) as PktData],
        );
        if !queue {
            self.send_packet().await;
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Ordered sets and training sequences
    // -----------------------------------------------------------------------------------------------------------------

    /// Send an ordered set of the given type (IDL, SKP, FTS or EIE) at once, on every lane; received replies are queued.
    // C: pcie.c:SendOs
    pub async fn send_os(&mut self, type_: i32) {
        let node = self.pcie_node();
        let old_draining_state = self.draining_queue;
        let mut link_in = [0u32; MAX_LINK_WIDTH];
        let mut link_out = [[0 as PktData; MAX_LINK_WIDTH]; TS_LENGTH];

        if self.not_initialised("SendOs") {
            return;
        }

        if type_ != IDL && type_ != SKP && type_ != FTS && type_ != EIE {
            crate::vprint!("SendOs: {}***Error --- invalid ordered set({:03x}) at node {}{}\n", self.fmt_err(), type_ as u32, node, self.fmt_norm());
            self.fatal();
            return;
        }

        if type_ == SKP {
            self.skip_scheduled -= if self.skip_scheduled != 0 { 1 } else { 0 };
        }

        // Make sure RX queues, rather than sends, any transmitted replies
        self.draining_queue = true;

        let oslen = if type_ == EIE { TS_LENGTH } else { OS_LENGTH };

        for sequence in 0..oslen {
            let mut lanes = 0;
            while lanes < self.link_width {
                let l = lanes as usize;
                link_out[sequence][l] = os_symbol(sequence, oslen, type_);

                let code = crate::codec::encode(
                    link_out[sequence][l] as i32,
                    self.usrconf.disable_scrambling,
                    self.usrconf.disable_8b10b,
                    lanes,
                    self.link_width,
                    &mut self.codec,
                    self.usrconf.use_128b130b,
                    0, // ordered set, not packet payload
                    self.usrconf.tx_precode_on,
                );
                link_in[l] = self.port.vwrite(LINKADDR0 + lanes as u32, code, lanes != self.link_width - 1).await;

                // When the last OS symbol is being output, display the OS
                if lanes == self.link_width - 1 {
                    // C-BUG: displays this stripe `oslen` times (the loop index is unused), as C does.
                    for _ in 0..oslen {
                        self.disp_raw(&link_out[sequence], 0);
                    }
                }

                if sequence == oslen - 1 {
                    self.disp_os(type_, None, lanes, false);
                }
                lanes += 1;
            }
            self.extract_phy_input(&link_in);
        }

        self.draining_queue = old_draining_state;
    }

    /// Common implementation behind SendTsGen()/SendTsEq()/SendModTs(). `eq` overlays the Gen3+ Recovery.Equalization
    /// payload on symbols 7..13; `modts_sym` (a Modified TS, spec 4.2.5.2 Table 4-27) places 16 verbatim symbols on the
    /// wire (symbol 0 stays COM and the lane-number symbol keeps per-lane numbering).
    // C: pcie.c:SendTsInternal
    pub(crate) async fn send_ts_internal(&mut self, identifier: i32, lane_num: i32, link_num: i32, n_fts: i32, control: i32, gen_: i32, change_speed: i32, change_auto: i32, eq: Option<&TsEqPayload>, modts_sym: Option<&[i32]>) {
        let node = self.pcie_node();
        let old_draining_state = self.draining_queue;
        let mut link_in = [0u32; MAX_LINK_WIDTH];
        let mut ts_data = Ts { linknum: link_num, lanenum: lane_num, n_fts, datarate: gen_, control, id: identifier, ..Default::default() };

        // Data-rate identifier symbol for this generation (Gen1->0x02, Gen2->0x06 unchanged), with any speed-change bits.
        let rate_sym = ts_rate_symbol(gen_, change_speed, change_auto);

        if let Some(e) = eq {
            ts_data.preset = e.preset;
            ts_data.coeff_cm1 = e.coeff_cm1;
            ts_data.coeff_c0 = e.coeff_c0;
            ts_data.coeff_cp1 = e.coeff_cp1;
            ts_data.fs = e.fs;
            ts_data.lf = e.lf;
            ts_data.eq_phase = e.eq_phase;
            ts_data.precode = e.precode;
        }

        if self.not_initialised("SendTs") {
            return;
        }

        if identifier != TS1_ID && identifier != TS2_ID {
            crate::vprint!("SendTs: {}***Error --- bad identifier ({:02x}) at node {}{}\n", self.fmt_err(), identifier as u32, node, self.fmt_norm());
            self.fatal();
            return;
        } else if link_num != PAD_I && (link_num < 0 || link_num > c::TS_LINK_NUM_MAX_VALUE as i32) {
            crate::vprint!("SendTs: {}***Error --- bad link number ({:02x}) at node {}{}\n", self.fmt_err(), link_num as u32, node, self.fmt_norm());
            self.fatal();
            return;
        } else if n_fts < 0 || n_fts > c::TS_N_FTS_MAX_VALUE as i32 {
            crate::vprint!("SendTs: {}***Error --- bad N FTS ({:02x}) at node {}{}\n", self.fmt_err(), n_fts as u32, node, self.fmt_norm());
            self.fatal();
            return;
        } else if control < 0 || control > c::TS_CNTL_MAX_VALUE as i32 {
            crate::vprint!("SendTs: {}***Error --- bad control ({:02x}) at node {}{}\n", self.fmt_err(), control as u32, node, self.fmt_norm());
            self.fatal();
            return;
        }

        // Make sure RX queues, rather than sends, any transmitted replies
        self.draining_queue = true;

        for sequence in 0..TS_LENGTH {
            let mut lanes = 0;
            while lanes < self.link_width {
                let l = lanes as usize;
                let sym = ts_symbol(
                    sequence,
                    l,
                    identifier,
                    lane_num,
                    link_num,
                    n_fts,
                    control,
                    rate_sym,
                    eq,
                    modts_sym,
                    self.usrconf.ts2_retimer_present,
                    self.usrconf.ts2_two_retimers,
                );
                // CONFIG_TL_LANE_REVERSAL: the upstream port's Lanenum.Wait reflects the lane numbers it received
                let sym = if self.usrconf.lane_reversal != 0 && sequence == TS_LANE_NUM_SEQ && lane_num != PAD_I && modts_sym.is_none() && self.ltssm_x.tx_lane_map[l] >= 0 {
                    self.ltssm_x.tx_lane_map[l] as PktData
                } else {
                    sym
                };
                self.pcie_x.ts_link_out[sequence][l] = sym;

                let code = crate::codec::encode(
                    sym as i32,
                    1,
                    self.usrconf.disable_8b10b,
                    lanes,
                    self.link_width,
                    &mut self.codec,
                    self.usrconf.use_128b130b,
                    0, // training sequence, not packet payload
                    self.usrconf.tx_precode_on,
                );
                // CONFIG_TL_NEGOTIATE_WIDTH: a failed lane (CONFIG_GEN6_LANE_FAIL) drives nothing (lane 0 cannot fail)
                let code = if self.usrconf.negotiate_width != 0 && l != 0 && (self.ltssm_gen6_lane_fail >> l) & 1 != 0 { 0 } else { code };
                link_in[l] = self.port.vwrite(LINKADDR0 + lanes as u32, code, lanes != self.link_width - 1).await;

                // When the last TS symbol is being output, display the TS
                if lanes == self.link_width - 1 {
                    // C-BUG: displays all 16 rows each stripe, including rows of this TS not yet written (see PcieState).
                    for seq in 0..TS_LENGTH {
                        let row = self.pcie_x.ts_link_out[seq];
                        self.disp_raw(&row, 0);
                    }
                }

                // In the last stripe, output the training sequence OS
                if sequence == TS_LENGTH - 1 {
                    // Get the lane number from its slot in the sequence (either PAD or the current lane #)
                    ts_data.lanenum = self.pcie_x.ts_link_out[TS_LANE_NUM_SEQ][l] as i32;
                    self.disp_os(identifier, Some(&ts_data), lanes, false);
                }
                lanes += 1;
            }
            self.extract_phy_input(&link_in);
        }

        self.draining_queue = old_draining_state;
    }

    /// Put a Modified TS1/TS2 Ordered Set on the wire (spec 4.2.5.2, Table 4-27 pp.421-423): `sym` is the 16-symbol image
    /// from ModTsEncode(); symbol 0 is forced to COM and the lane-number symbol keeps per-lane numbering.
    // C: pcie.c:SendModTs
    pub async fn send_mod_ts(&mut self, identifier: i32, sym: &[i32]) {
        self.send_ts_internal(identifier, 0, 0, 0, 0, TS_DATA_RATE_GEN1, 0, 0, None, Some(sym)).await;
    }

    /// Send a training sequence (TS1_ID or TS2_ID) with the given fields at data rate `gen_`.
    // C: pcie.c:SendTsGen
    pub async fn send_ts_gen(&mut self, identifier: i32, lane_num: i32, link_num: i32, n_fts: i32, control: i32, gen_: i32) {
        self.send_ts_internal(identifier, lane_num, link_num, n_fts, control, gen_, 0, 0, None, None).await;
    }

    /// Send a training sequence carrying the Gen3+ equalization payload and speed-change bits.
    // C: pcie.c:SendTsEq
    pub async fn send_ts_eq(&mut self, identifier: i32, lane_num: i32, link_num: i32, n_fts: i32, control: i32, gen_: i32, change_speed: i32, change_auto: i32, preset: i32, coeff_cm1: i32, coeff_c0: i32, coeff_cp1: i32, fs: i32, lf: i32, eq_phase: i32, precode: i32) {
        let eq = TsEqPayload { preset, coeff_cm1, coeff_c0, coeff_cp1, fs, lf, eq_phase, precode };
        self.send_ts_internal(identifier, lane_num, link_num, n_fts, control, gen_, change_speed, change_auto, Some(&eq), None).await;
    }

    /// This node's local receiver's precoding request (PCIe 6.0 4.2.2.5), advertised in the EQ TS.
    // C: pcie.c:GetPrecodeRequest
    pub fn get_precode_request(&mut self) -> i32 {
        self.usrconf.precoding_enable
    }

    /// Modified TS alternate-protocol knob (spec 4.2.5.2).
    // C: pcie.c:GetModTsAltProto
    pub fn get_mod_ts_alt_proto(&mut self) -> i32 {
        self.usrconf.mod_ts_alt_proto
    }

    /// Modified TS alternate-protocol vendor ID.
    // C: pcie.c:GetModTsVendorId
    pub fn get_mod_ts_vendor_id(&mut self) -> u32 {
        self.usrconf.mod_ts_vendor_id
    }

    /// Modified TS alternate-protocol details.
    // C: pcie.c:GetModTsApDetails
    pub fn get_mod_ts_ap_details(&mut self) -> u32 {
        self.usrconf.mod_ts_ap_details
    }

    /// Raw 16-symbol image of the last TS received on a lane, for ModTsDecode(). C returns NULL for a lane out of range;
    /// here that is all zeros.
    // C: pcie.c:GetRawTsSymbols
    pub fn get_raw_ts_symbols(&mut self, lane: i32) -> [i32; TS_LENGTH] {
        if (0..MAX_LINK_WIDTH as i32).contains(&lane) {
            self.linkevent.last_ts[lane as usize].rawsym
        } else {
            [0; TS_LENGTH]
        }
    }

    /// Send a Gen1 or Gen2 training sequence.
    // C: pcie.c:SendTs
    pub async fn send_ts(&mut self, identifier: i32, lane_num: i32, link_num: i32, n_fts: i32, control: i32, is_gen2: bool) {
        self.send_ts_gen(identifier, lane_num, link_num, n_fts, control, if is_gen2 { TS_DATA_RATE_GEN2 } else { TS_DATA_RATE_GEN1 }).await;
    }

    /// Send idle data for at least `ticks` symbol times.
    // C: pcie.c:SendIdle
    pub async fn send_idle(&mut self, ticks: i32) {
        // (int = int + uint32_t, then compared with the uint32_t counter: unsigned)
        let target_time = (ticks as u32).wrapping_add(self.ticks_since_reset);
        let node = self.pcie_node();

        if self.not_initialised("SendIdle") {
            return;
        }

        if ticks < 1 {
            crate::vprint!(
                "SendIdle: {}***Error --- Ticks argument ({}) cannot be less than 1 at node {}{}\n",
                self.fmt_err(),
                ticks,
                node,
                self.fmt_norm()
            );
            self.fatal();
            return;
        }

        while target_time > self.ticks_since_reset {
            self.send_packet().await;
            if self.port.stopped() {
                return;
            }
        }
    }

    /// Wait for `count` completion events, idling meanwhile. Bounded by the Completion Timeout (spec 2.8 p.259, a cycle
    /// budget here; 0 = disabled): on expiry the wait aborts, ERR_NONFATAL is signalled (when enabled) and partial arrivals
    /// are discarded.
    // C: pcie.c:WaitForCompletionN
    pub async fn wait_for_completion_n(&mut self, count: u32) {
        let mut waited: u32 = 0;
        let node = self.pcie_node();

        if self.not_initialised("WaitForCompletionN") {
            return;
        }

        while (self.completion_event as u32) < count {
            self.send_idle(1).await;
            if self.port.stopped() {
                return;
            }

            // Completion Timeout (spec 2.8 p.259). 0 = disabled.
            if self.usrconf.cpl_timeout_cycles > 0 && {
                waited = waited.wrapping_add(1);
                waited >= self.usrconf.cpl_timeout_cycles as u32
            } {
                crate::vprint!(
                    "WaitForCompletionN: {}***Error --- COMPLETION TIMEOUT (spec 2.8) after {} cycles waiting on {} completion(s) \
                     at node {}; {} arrived, {} outstanding. Aborting the wait instead of hanging.{}\n",
                    self.fmt_err(),
                    self.usrconf.cpl_timeout_cycles,
                    count as i32,
                    node,
                    self.completion_event,
                    self.outstanding_completions,
                    self.fmt_norm()
                );

                // Reported error associated with the Requester Function, uncorrectable non-fatal (Table 6-5).
                self.pcie_send_err_msg(MSG_ERR_NONFATAL, "Completion Timeout");

                // Partial arrivals are DISCARDED (spec p.259 permits keeping or discarding; keeping would let stale events
                // satisfy the next wait).
                self.completion_event = 0;

                return;
            }
        }

        self.completion_event = (self.completion_event as u32).wrapping_sub(count) as i32;
    }

    /// Wait for one completion.
    // C: pcie.c:WaitForCompletion
    pub async fn wait_for_completion(&mut self) {
        self.wait_for_completion_n(1).await;
    }

    /// The C `calloc` of `PcieModelState_t`: every field of the state block back to zero.
    fn reset_pcie_model_state(&mut self) {
        self.thisnode = 0;
        self.link_width = 0;
        self.endpoint = 0;
        self.rand_num = 0;
        self.ticks_since_reset = 0;
        self.head_p = None;
        self.send_p = None;
        self.end_p = None;
        self.cpl_head_p = None;
        self.cpl_end_p = None;
        self.ack_to_send_p = None;
        self.nak_to_send_p = None;
        self.curr_ack = 0;
        self.ackd_seq = 0;
        self.replay_timer_start = 0;
        self.replay_num = 0;
        self.crs_window_end = 0;
        self.rrs_seen = 0;
        self.outstanding_tags = [0; 256];
        self.pending_err_cor_msgs = 0;
        self.completion_tc = 0;
        self.curr_nak = 0;
        self.seq = 0;
        self.last_tx_skip_time = 0;
        self.skip_scheduled = 0;
        self.skip_os_index = 0;
        self.skip_os_kind_due = 0;
        self.flit_tx = Default::default();
        self.flit_rx = Default::default();
        self.next_tx_flit_seq = 0;
        self.rx_last_flit_seq = 0;
        for b in self.replay_buf.iter_mut() {
            b.fill(0);
        }
        self.replay_valid = [0; FLIT_REPLAY_DEPTH];
        self.ackd_flit_seq = 0;
        self.nak_ignore_seq = 0;
        self.nak_win_last_good = 0;
        self.rx_ack_pend = 0;
        self.rx_nak_pend = 0;
        self.rx_nak_one = 0;
        self.completion_event = 0;
        self.outstanding_completions = 0;
        self.cto_reset();
        self.cpl_id = 0;
        self.vuser_cb = None;
        self.tl_cb = None;
        self.rx_active = false;
        self.rx_data_idx = 0;
        self.rx_next_seq = 0;
        self.rx_nak_scheduled = 0;
        self.p_rx_pkt_data = None;
        self.vuser_os_cb = None;
        self.vuser_flit_cb = None;
        self.linkevent = Default::default();
        self.usrconf = Default::default();
        self.flwcntl = Default::default();
        self.draining_queue = false;
        self.tx_disabled = false;
        self.pkts[ACK_HOLDER] = Pkt::default();
        self.pkts[NAK_HOLDER] = Pkt::default();
    }

    /// Initialise the PCIe model of this node (must be called before generating traffic): fresh state, memory, the clock
    /// count, the user completion callback, and the wrapper's link width / endpoint / coding parameters.
    // C: pcie.c:InitialisePcie
    pub fn initialise_pcie(&mut self, cb_func: Option<PktCallback>) {
        let node = self.pcie_node();
        crate::vprint!("InitialisePcie() called from node {}\n", node);

        // (C: free and calloc the state)
        self.reset_pcie_model_state();
        self.initialised = true;

        self.init_pcie_state();
        self.initialise_mem();

        // Sync clock counter to simulation
        self.ticks_since_reset = self.port.access_now(CLK_COUNT, 0, false);

        self.vuser_cb = cb_func;

        let linkwidth = self.port.access_now(LANESADDR, 0, false);
        self.endpoint = self.port.access_now(EP_ADDR, 0, false) as i32;
        self.usrconf.disable_scrambling = self.port.access_now(DISABLE_SCRAMBLING, 0, false) as i32;
        self.usrconf.disable_8b10b = self.port.access_now(DISABLE_8B10B, 0, false) as i32;

        if matches!(linkwidth, 1 | 2 | 4 | 8 | 12 | 16) {
            crate::vprint!("InitialisePcie: Info --- valid linkwidth ({}) at node {}\n", linkwidth, node);
            self.link_width = linkwidth as i32;
        } else {
            crate::vprint!(
                "InitialisePcie: {}***Error --- invalid linkwidth ({}) at node {}{}\n",
                self.fmt_err(),
                linkwidth,
                node,
                self.fmt_norm()
            );
            self.fatal();
        }
    }

    /// Register the ordered-set / training-sequence callback.
    // C: pcie.c:RegisterOsCallback
    pub fn register_os_callback(&mut self, cb_func: Option<OsCallback>) {
        self.vuser_os_cb = cb_func;
    }

    /// Clear every lane's count of an OS/TS type (0 = the flagged-idle flags). Returns -1 for a bad type, else 0.
    // C: pcie.c:ResetEventCount
    pub fn reset_event_count(&mut self, type_: i32) -> i32 {
        let le = &mut self.linkevent;
        if type_ == 0 {
            le.flagged_idle = [0; MAX_LINK_WIDTH];
        } else if type_ == IDL {
            le.idle_count = [0; MAX_LINK_WIDTH];
        } else if type_ == SKP {
            le.skip_count = [0; MAX_LINK_WIDTH];
        } else if type_ == FTS {
            le.fts_count = [0; MAX_LINK_WIDTH];
        } else if type_ == EIE {
            le.eie_count = [0; MAX_LINK_WIDTH];
        } else if type_ == TS1_ID {
            le.ts1_count = [0; MAX_LINK_WIDTH];
        } else if type_ == TS2_ID {
            le.ts2_count = [0; MAX_LINK_WIDTH];
        } else {
            let node = self.pcie_node();
            crate::vprint!("ResetEventCount: {}***Error --- invalid type ({}) at node {}{}\n", self.fmt_err(), type_, node, self.fmt_norm());
            return -1;
        }
        0
    }

    /// Copy every lane's count of an OS/TS type into `ts_data`. Returns -1 for a bad type, else 0.
    // C: pcie.c:ReadEventCount
    pub fn read_event_count(&mut self, type_: i32, ts_data: &mut [u32]) -> i32 {
        let le = &self.linkevent;
        let src: [u32; MAX_LINK_WIDTH] = if type_ == 0 {
            le.flagged_idle.map(|v| v as u32)
        } else if type_ == IDL {
            le.idle_count
        } else if type_ == SKP {
            le.skip_count
        } else if type_ == FTS {
            le.fts_count
        } else if type_ == EIE {
            le.eie_count
        } else if type_ == TS1_ID {
            le.ts1_count
        } else if type_ == TS2_ID {
            le.ts2_count
        } else {
            let node = self.pcie_node();
            crate::vprint!("ReadEventCount: {}***Error --- invalid type ({}) at node {}{}\n", self.fmt_err(), type_, node, self.fmt_norm());
            return -1;
        };

        ts_data[..MAX_LINK_WIDTH].copy_from_slice(&src);
        0
    }

    /// The last training sequence seen on a lane by ProcessOS().
    // C: pcie.c:GetTS
    pub fn get_ts(&mut self, lane: i32) -> Ts {
        self.linkevent.last_ts[lane as usize]
    }

    /// The node's Link Status 2 value: only the two Retimer bits (6, 7) are derived (spec 6.0 p.1006), gated on the Link
    /// Capabilities 2 Supported bits; every other field reads 0.
    // C: pcie.c:GetLinkStatus2
    pub fn get_link_status2(&mut self) -> u16 {
        ts_retimer_link_status2(&self.linkevent.retimer_latch, self.usrconf.link_caps2, self.link_width)
    }

    /// Clear the Retimer presence qualification state (called on entry to Configuration.Complete).
    // C: pcie.c:ResetRetimerLatch
    pub fn reset_retimer_latch(&mut self) {
        ts_retimer_latch_reset(&mut self.linkevent.retimer_latch);
    }

    /// Number of cycles since the beginning.
    // C: pcie.c:GetCycleCount
    pub fn get_cycle_count(&mut self) -> u32 {
        self.ticks_since_reset
    }

    /// User initiation of flow control initialisation.
    // C: pcie.c:InitFc
    pub async fn init_fc(&mut self) {
        self.tx_fc_init_int().await;
    }

    /// This node's Signal-Integrity mode flag (0 for an uninitialised node).
    // C: pcie.c:GetSiModeEnable
    pub fn get_si_mode_enable(&mut self) -> i32 {
        if self.initialised { self.usrconf.si_mode_enable } else { 0 }
    }

    /// `if (value > MAX) error else { InitFc*Cr[0][fc] = Consumed*[0][fc] = Advertised*[0][fc] = value }` for one credit
    /// knob. `msg` None is the C DebugVPrint (no output) before the stop.
    fn configure_init_credit(&mut self, value: i32, max: i64, fc: usize, data: bool, msg: Option<&str>) {
        if value as i64 > max {
            if let Some(m) = msg {
                let node = self.pcie_node();
                crate::vprint!("ConfigurePcie: {}***Error --- {} of {} too big at node {}{}\n", self.fmt_err(), m, value, node, self.fmt_norm());
            }
            self.fatal();
            return;
        }
        let v = value as u32;
        if data {
            self.usrconf.init_fc_data_cr[0][fc] = v;
            self.flwcntl.consumed_data_credits[0][fc] = v;
            self.flwcntl.advertised_data_credits[0][fc] = v;
        } else {
            self.usrconf.init_fc_hdr_cr[0][fc] = v;
            self.flwcntl.consumed_hdr_credits[0][fc] = v;
            self.flwcntl.advertised_hdr_credits[0][fc] = v;
        }
    }

    /// The lane-margining rate gate of CONFIG_SI_MARGIN_*: spec 4.2.18 p.550, 16 GT/s and above only. False (with the
    /// warning) when refused.
    fn margin_rate_ok(&mut self) -> bool {
        let rid = self.usrconf.data_rate & TS_DATA_RATE_MASK;
        if rid != TS_DATA_RATE_GEN4 && rid != TS_DATA_RATE_GEN5 && rid != TS_DATA_RATE_GEN6 && rid != TS_DATA_RATE_GEN7 && rid != crate::gen8::TS_DATA_RATE_GEN8 {
            let node = self.pcie_node();
            crate::vprint!(
                "ConfigurePcie: {}***Warning --- lane margining requires 16 GT/s+ (spec 4.2.18); refused at rate 0x{:02x}, node {}{}\n",
                self.fmt_err(),
                rid as u32,
                node,
                self.fmt_norm()
            );
            return false;
        }
        true
    }

    /// Update the model's configuration state (`type_` is a `CONFIG_*` value).
    // C: pcie.c:ConfigurePcie
    pub fn configure_pcie(&mut self, type_: i32, value: i32) {
        self.configure_pcie_inner(type_, value);
        crate::specphy::publish(self);
    }

    fn configure_pcie_inner(&mut self, type_: i32, value: i32) {
        let node = self.pcie_node();
        let b = i32::from;

        match type_ {
            CONFIG_FC_HDR_RATE | CONFIG_FC_DATA_RATE => {
                if value < 0 {
                    crate::vprint!("ConfigurePcie: {}***Error --- bad config value at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
                    self.fatal();
                    return;
                }
                if type_ == CONFIG_FC_HDR_RATE {
                    self.usrconf.hdr_consumption_rate = value as u32;
                } else {
                    self.usrconf.data_consumption_rate = value as u32;
                }
            }

            CONFIG_ENABLE_FC | CONFIG_DISABLE_FC => self.usrconf.disable_fc = b(type_ == CONFIG_DISABLE_FC),

            CONFIG_ENABLE_ACK | CONFIG_DISABLE_ACK => {
                self.usrconf.disable_ack = b(type_ == CONFIG_DISABLE_ACK);
                if type_ == CONFIG_ENABLE_ACK {
                    if value < 1 {
                        crate::vprint!(
                            "ConfigurePcie: {}***Error --- an ACK rate of {} is a bit daft, at node {}{}\n",
                            self.fmt_err(),
                            value,
                            node,
                            self.fmt_norm()
                        );
                        self.fatal();
                        return;
                    } else {
                        self.usrconf.ack_rate = value;
                    }
                }
            }

            CONFIG_ENABLE_MEM | CONFIG_DISABLE_MEM => self.usrconf.disable_mem = b(type_ == CONFIG_DISABLE_MEM),

            // Transaction-layer pass-through (tl.rs): new options, default off.
            crate::tl::CONFIG_TL_PASSTHROUGH => self.usrconf.tl_passthrough = b(value != 0),
            crate::tl::CONFIG_TL_FC_BY_CONSUMPTION => self.usrconf.tl_fc_by_consumption = b(value != 0),
            // Opt-in link-model options (link_opts.rs): default off.
            crate::link_opts::CONFIG_TL_ALLOW_DOWNSHIFT => self.usrconf.allow_downshift = b(value != 0),
            crate::link_opts::CONFIG_TL_NEGOTIATE_WIDTH => {
                self.usrconf.negotiate_width = b(value != 0);
                self.codec.lane0_only_ts_track = value != 0;
            }
            crate::link_opts::CONFIG_TL_LANE_REVERSAL => self.usrconf.lane_reversal = b(value != 0),
            crate::link_opts::CONFIG_TL_X12 => self.usrconf.x12 = b(value != 0),
            crate::link_opts::CONFIG_TL_SPEED_EI => self.usrconf.speed_ei = b(value != 0),
            crate::link_opts::CONFIG_TL_AUTONOMOUS => self.usrconf.autonomous = value,
            crate::link_opts::CONFIG_TL_FAIL_RATE => self.usrconf.fail_rate = value,

            CONFIG_ENABLE_SKIPS | CONFIG_DISABLE_SKIPS => {
                self.usrconf.disable_skips = b(type_ == CONFIG_DISABLE_SKIPS);
                if type_ == CONFIG_ENABLE_SKIPS {
                    if value < c::MINIMUM_SKIP_INTERVAL as i32 {
                        crate::vprint!(
                            "ConfigurePcie: {}***Error --- a skip interval of {} is a bit daft, at node {}{}\n",
                            self.fmt_err(),
                            value,
                            node,
                            self.fmt_norm()
                        );
                        self.fatal();
                        return;
                    } else {
                        self.usrconf.skip_interval = value;
                    }
                }
            }

            CONFIG_ENABLE_UR_CPL | CONFIG_DISABLE_UR_CPL => self.usrconf.disable_ur_cpl = b(type_ == CONFIG_DISABLE_UR_CPL),
            CONFIG_ENABLE_SCRAMBLING | CONFIG_DISABLE_SCRAMBLING => {
                self.usrconf.disable_scrambling = b(type_ == CONFIG_DISABLE_SCRAMBLING)
            }
            CONFIG_ENABLE_8B10B | CONFIG_DISABLE_8B10B => self.usrconf.disable_8b10b = b(type_ == CONFIG_DISABLE_8B10B),
            CONFIG_ENABLE_ECRC_CMPL | CONFIG_DISABLE_ECRC_CMPL => {
                self.usrconf.disable_ecrc_cmpl = b(type_ == CONFIG_DISABLE_ECRC_CMPL)
            }
            CONFIG_ENABLE_CRC_CHK | CONFIG_DISABLE_CRC_CHK => self.usrconf.disable_crc_chk = b(type_ == CONFIG_DISABLE_CRC_CHK),
            CONFIG_INJECT_LCRC_ERROR | CONFIG_CLEAR_LCRC_ERROR => {
                self.usrconf.inject_lcrc_error = b(type_ == CONFIG_INJECT_LCRC_ERROR)
            }
            CONFIG_INJECT_ECRC_ERROR | CONFIG_CLEAR_ECRC_ERROR => {
                self.usrconf.inject_ecrc_error = b(type_ == CONFIG_INJECT_ECRC_ERROR)
            }
            CONFIG_INJECT_POISON | CONFIG_CLEAR_POISON => self.usrconf.inject_poison = b(type_ == CONFIG_INJECT_POISON),
            CONFIG_INJECT_NULLIFY | CONFIG_CLEAR_NULLIFY => self.usrconf.inject_nullify = b(type_ == CONFIG_INJECT_NULLIFY),

            CONFIG_ENABLE_DISPLINK_COLOUR | CONFIG_DISABLE_DISPLINK_COLOUR => {
                self.config_disp_format(type_ == CONFIG_ENABLE_DISPLINK_COLOUR)
            }

            // Maximum of 9 to keep formatting alignment
            CONFIG_DISP_BCK_NODE_NUM => self.usrconf.back_node_num = value % 10,

            // Gen3+ data-rate plumbing: these set the *target* TS wire data rate only; the physical-coding switch to
            // 128b/130b happens at the negotiated rate change (CommitDataRate). Gen1/Gen2 clear any stale 128b/130b.
            CONFIG_DATA_RATE_GEN1 => {
                self.usrconf.data_rate = TS_DATA_RATE_GEN1;
                self.usrconf.use_128b130b = 0;
            }
            CONFIG_DATA_RATE_GEN2 => {
                self.usrconf.data_rate = TS_DATA_RATE_GEN2;
                self.usrconf.use_128b130b = 0;
            }
            CONFIG_DATA_RATE_GEN3 => self.usrconf.data_rate = TS_DATA_RATE_GEN3,
            CONFIG_DATA_RATE_GEN4 => self.usrconf.data_rate = TS_DATA_RATE_GEN4,
            CONFIG_DATA_RATE_GEN5 => {
                self.usrconf.data_rate = TS_DATA_RATE_GEN5;
                // Gen5 enables precoding by default (a later CONFIG_DISABLE_PRECODING turns it back off).
                self.usrconf.precoding_enable = 1;
            }

            // Gen6/Gen7 (64/128 GT/s) are FLIT MODE PAM4 rates: precoding on, flit mode on, and the SI sublayer (if active)
            // switched to 4-level signalling.
            CONFIG_DATA_RATE_GEN6 | CONFIG_DATA_RATE_GEN7 => {
                let gen6 = type_ == CONFIG_DATA_RATE_GEN6;
                self.usrconf.data_rate = if gen6 { TS_DATA_RATE_GEN6 } else { TS_DATA_RATE_GEN7 };
                self.usrconf.precoding_enable = 1;
                self.usrconf.flit_mode_enable = 1;
                if self.usrconf.si_mode_enable != 0 {
                    let mut sp = si_get_params(&mut self.si);
                    sp.levels = 4;
                    si_configure(&mut self.si, Some(&sp));
                    crate::vprint!(
                        "---> Gen{} PHY: SI sublayer switched to PAM4 (4-level signalling) at node {}\n",
                        if gen6 { 6 } else { 7 },
                        node
                    );
                }
            }

            // Gen8 (256 GT/s): NEW (docs/design/pcie-gen8.md). Same flit-mode PAM4 treatment as Gen6/Gen7, in its own arm so the
            // Gen6/Gen7 arm and its output stay byte-identical.
            crate::gen8::CONFIG_DATA_RATE_GEN8 => {
                self.usrconf.data_rate = crate::gen8::TS_DATA_RATE_GEN8;
                self.usrconf.precoding_enable = 1;
                self.usrconf.flit_mode_enable = 1;
                if self.usrconf.si_mode_enable != 0 {
                    let mut sp = si_get_params(&mut self.si);
                    sp.levels = 4;
                    si_configure(&mut self.si, Some(&sp));
                    crate::vprint!("---> Gen8 PHY: SI sublayer switched to PAM4 (4-level signalling) at node {}\n", node);
                }
            }

            // The local RECEIVER'S precoding REQUEST (PCIe 6.0 4.2.2.5), advertised in the EQ TS.
            CONFIG_ENABLE_PRECODING | CONFIG_DISABLE_PRECODING => {
                self.usrconf.precoding_enable = b(type_ == CONFIG_ENABLE_PRECODING)
            }

            // Per-direction precoding commit (driven by Recovery.Equalization).
            CONFIG_TX_PRECODE_ON | CONFIG_TX_PRECODE_OFF => self.usrconf.tx_precode_on = b(type_ == CONFIG_TX_PRECODE_ON),
            CONFIG_RX_DEPRECODE_ON | CONFIG_RX_DEPRECODE_OFF => {
                self.usrconf.rx_deprecode_on = b(type_ == CONFIG_RX_DEPRECODE_ON)
            }

            CONFIG_ENABLE_128B130B | CONFIG_DISABLE_128B130B => {
                self.usrconf.use_128b130b = b(type_ == CONFIG_ENABLE_128B130B);
                if self.usrconf.use_128b130b != 0 {
                    crate::codec::init_codec_gen3_banks(&mut self.codec);
                }
            }

            // Signal-Integrity sublayer enable/disable; enabling initialises the node's per-lane SI state.
            CONFIG_ENABLE_SI | CONFIG_DISABLE_SI => {
                self.usrconf.si_mode_enable = b(type_ == CONFIG_ENABLE_SI);
                if self.usrconf.si_mode_enable != 0 {
                    si_init(&mut self.si);
                }
            }

            CONFIG_ENABLE_FLIT_MODE | CONFIG_DISABLE_FLIT_MODE => {
                self.usrconf.flit_mode_enable = b(type_ == CONFIG_ENABLE_FLIT_MODE)
            }

            // Autonomous ERR_* signaling (spec 6.2 Tables 6-3/6-4/6-5, pp.686-690). See PcieSendErrMsg().
            CONFIG_ENABLE_ERR_MSGS | CONFIG_DISABLE_ERR_MSGS => self.usrconf.err_sig_enable = b(type_ == CONFIG_ENABLE_ERR_MSGS),

            // Retimer presence awareness (spec 6.0 pp.419, 475-477, 999-1000, 1006).
            CONFIG_LINK_CAPS2 => self.usrconf.link_caps2 = value as u32,
            CONFIG_TS2_RETIMER_PRESENT => self.usrconf.ts2_retimer_present = b(value != 0),
            CONFIG_TS2_TWO_RETIMERS => self.usrconf.ts2_two_retimers = b(value != 0),

            // SI channel insertion loss at Nyquist (dB) and the live impairments (scaled ints).
            CONFIG_SI_CHANNEL_LOSS_DB | CONFIG_SI_NOISE_RMS_UV | CONFIG_SI_RJ_RMS_MUI | CONFIG_SI_DJ_PK_MUI => {
                let mut sip = si_get_params(&mut self.si);
                match type_ {
                    CONFIG_SI_CHANNEL_LOSS_DB => sip.ch_loss_nyquist_db = value as f64,
                    CONFIG_SI_NOISE_RMS_UV => sip.noise_rms_v = value as f64 * 1e-6,
                    CONFIG_SI_RJ_RMS_MUI => sip.rj_rms_ui = value as f64 * 1e-3,
                    _ => sip.dj_pk_ui = value as f64 * 1e-3,
                }
                si_configure(&mut self.si, Some(&sip));
            }

            // Live lane-margining measurement offsets, installed on EVERY lane with SiSetMarginOffsets (not SiConfigure,
            // which would reset them); each knob preserves the other component.
            CONFIG_SI_MARGIN_TIME_MUI => {
                if self.margin_rate_ok() {
                    for mgln in 0..SI_MAX_LANES {
                        let (_mgt, mgv) = si_get_margin_offsets(&self.si, mgln);
                        si_set_margin_offsets(&mut self.si, mgln, value as f64 * 1e-3, mgv);
                    }
                }
            }
            CONFIG_SI_MARGIN_VOLT_MV => {
                if self.margin_rate_ok() {
                    for mgln in 0..SI_MAX_LANES {
                        let (mgt, _mgv) = si_get_margin_offsets(&self.si, mgln);
                        si_set_margin_offsets(&mut self.si, mgln, mgt, value as f64 * 1e-3);
                    }
                }
            }

            // Movement V (V): mark lanes failed so the next Gen6 link trains degraded.
            CONFIG_GEN6_LANE_FAIL => self.set_gen6_lane_fail(value),

            // Movement V (Y): set this node's OWN advertised alternate-protocol bitmap.
            CONFIG_GEN6_ALTPROTO_ADV => self.set_gen6_alt_proto_adv(value),

            CONFIG_INJECT_FLIT_ERRORS => self.usrconf.inject_flit_errors = value,
            CONFIG_INJECT_LENGTH_ERROR => self.usrconf.inject_length_error = value,
            CONFIG_SET_TX_SEQ => self.seq = value as u32 & SEQ_MASK,
            CONFIG_SET_ACKD_SEQ => self.ackd_seq = value & c::SEQ_MASK as i32,

            // Completion Timeout (spec 2.8 p.259), cycle budget; 0 = disabled.
            CONFIG_CPL_TIMEOUT => self.usrconf.cpl_timeout_cycles = value,

            // RRS/CRS (spec 2.3.1 p.214, 2.3.2 p.220): setting the window also arms it from the current cycle.
            CONFIG_CRS_WINDOW => {
                self.usrconf.crs_window_cycles = value;
                self.crs_window_end = self.get_cycle_count().wrapping_add(value as u32);
            }

            CONFIG_RRS_SW_VISIBILITY => self.usrconf.rrs_sw_visibility = value,
            CONFIG_CPL_STATUS_CHECK => self.usrconf.cpl_status_check = value,
            CONFIG_REPLAY_TIMER => self.usrconf.replay_timer_limit = value,

            // Per-rate SKP scheduling (spec Table 4-2 p.308, 4.2.8.4 pp.540-541); re-arm the scheduler from now.
            CONFIG_SKP_PER_RATE_SCHED => {
                self.usrconf.skp_per_rate_sched = b(value != 0);
                self.last_tx_skip_time = self.ticks_since_reset as i32;
                self.skip_os_index = 0;
            }

            // Spec-true Modified TS alternate-protocol negotiation (4.2.5.2 pp.428-431).
            CONFIG_MOD_TS_ALT_PROTO => self.usrconf.mod_ts_alt_proto = b(value != 0),
            CONFIG_MOD_TS_VENDOR_ID => self.usrconf.mod_ts_vendor_id = value as u32 & 0xFFFF,
            CONFIG_MOD_TS_AP_DETAILS => {
                self.usrconf.mod_ts_ap_details = value as u32 & ((1u32 << crate::mod_ts::MODTS_APDETAILS_WIDTH) - 1)
            }

            CONFIG_SRIS_MODE => {
                self.usrconf.sris_mode = b(value != 0);
                self.last_tx_skip_time = self.ticks_since_reset as i32;
            }

            // The spec's continuous flit TL byte stream (4.2.3.4.1 p.357). Changing it resets the stream state.
            CONFIG_FLIT_STREAM => {
                self.usrconf.flit_stream_enable = b(value != 0);
                flit_stream_tx_init(&mut self.flit_tx);
                flit_stream_rx_init(&mut self.flit_rx);
            }

            CONFIG_FLIT_DROP_ONE => self.usrconf.flit_drop_one = b(value != 0),
            CONFIG_FLIT_DUP_NAK => self.usrconf.flit_dup_nak = b(value != 0),
            CONFIG_TX_TC => self.usrconf.tx_tc = value & 0x7,
            CONFIG_TX_PREFIX => self.usrconf.tx_prefix = value,
            CONFIG_TX_PREFIX_BADORDER => self.usrconf.tx_prefix_bad_order = b(value != 0),

            CONFIG_DROP_NEXT_ACK => {
                self.usrconf.drop_next_ack = value;
                crate::vprint!("ConfigurePcie: Info --- DROP_NEXT_ACK armed (={}) at node {}\n", value, node);
            }

            CONFIG_POST_HDR_CR => self.configure_init_credit(value, c::MAX_HDR_CREDITS, FC_POST, false, Some("post header credits")),
            CONFIG_NONPOST_HDR_CR => {
                self.configure_init_credit(value, c::MAX_HDR_CREDITS, FC_NONPOST, false, Some("non-post header credits"))
            }
            CONFIG_CPL_HDR_CR => self.configure_init_credit(value, c::MAX_HDR_CREDITS, FC_CMPL, false, Some("completion header credits")),
            // (the C error here is a DebugVPrint: no output before the stop)
            CONFIG_POST_DATA_CR => self.configure_init_credit(value, c::MAX_DATA_CREDITS, FC_POST, true, None),
            CONFIG_NONPOST_DATA_CR => {
                self.configure_init_credit(value, c::MAX_DATA_CREDITS, FC_NONPOST, true, Some("non-posted data credits"))
            }
            // (C's message says "posted" for the completion data credits)
            CONFIG_CPL_DATA_CR => self.configure_init_credit(value, c::MAX_DATA_CREDITS, FC_CMPL, true, Some("posted data credits")),

            CONFIG_CPL_DELAY_RATE | CONFIG_CPL_DELAY_SPREAD => {
                if value < 0 {
                    let what = if type_ == CONFIG_CPL_DELAY_RATE { "delay" } else { "spread" };
                    crate::vprint!(
                        "ConfigurePcie: {}***Error --- Completion {} value of {} invalid at node {}{}\n",
                        self.fmt_err(),
                        what,
                        value,
                        node,
                        self.fmt_norm()
                    );
                    self.fatal();
                    return;
                } else if type_ == CONFIG_CPL_DELAY_RATE {
                    self.usrconf.completion_rate = value;
                } else {
                    self.usrconf.completion_spread = value;
                }
            }

            // For LTSSM configurations, pass to the ltssm.c API function
            CONFIG_LTSSM_LINKNUM
            | CONFIG_LTSSM_N_FTS
            | CONFIG_LTSSM_TS_CTL
            | CONFIG_LTSSM_DETECT_QUIET_TO
            | CONFIG_LTSSM_ENABLE_TESTS
            | CONFIG_LTSSM_FORCE_TESTS
            | CONFIG_LTSSM_POLL_ACTIVE_TX_COUNT
            | CONFIG_LTSSM_DISABLE_DISP_STATE => self.configure_pcie_ltssm(type_, value),

            _ => {
                crate::vprint!("ConfigurePcie: {}***Error --- bad config type at node {}{}\n", self.fmt_err(), node, self.fmt_norm());
                self.fatal();
            }
        }
    }

    /// Advance and return the node's pseudo-random number.
    // C: pcie.c:PcieRand
    pub fn pcie_rand(&mut self) -> u32 {
        self.rand_num = self.calc_new_rand(self.rand_num);
        self.rand_num
    }

    /// Seed the node's pseudo-random number.
    // C: pcie.c:PcieSeed
    pub fn pcie_seed(&mut self, seed: u32) {
        self.rand_num = seed;
    }

    /// Disable transmission.
    // C: pcie.c:SetTxDisabled
    pub fn set_tx_disabled(&mut self) {
        self.tx_disabled = true;
    }

    /// Enable transmission.
    // C: pcie.c:SetTxEnabled
    pub fn set_tx_enabled(&mut self) {
        self.tx_disabled = false;
    }

    /// The model version string, truncated as `snprintf(sbuf, bufsize, ...)` (unchanged when `bufsize <= 0`).
    // C: pcie.c:getPcieVersionString
    #[allow(clippy::ptr_arg)]
    pub fn get_pcie_version_string(&mut self, sbuf: &mut String, bufsize: i32) {
        if let Some(s) = pcie_version_string(bufsize) {
            *sbuf = s;
        }
    }

    /// Select the Gen1 clock.
    // C: pcie.c:SelectGen1Clock
    pub fn select_gen1_clock(&mut self) {
        self.port.access_now(GEN2_CLK, 0, true);
    }

    /// Select the Gen2 clock.
    // C: pcie.c:SelectGen2Clock
    pub fn select_gen2_clock(&mut self) {
        self.port.access_now(GEN2_CLK, 1, true);
    }

    /// Select the Gen3 clock (the Gen2 clock select).
    // C: pcie.c:SelectGen3Clock
    pub fn select_gen3_clock(&mut self) {
        self.port.access_now(GEN2_CLK, 1, true);
    }

    /// Select the Gen4 clock (the Gen2 clock select).
    // C: pcie.c:SelectGen4Clock
    pub fn select_gen4_clock(&mut self) {
        self.port.access_now(GEN2_CLK, 1, true);
    }

    /// Select the Gen5 clock (the Gen2 clock select).
    // C: pcie.c:SelectGen5Clock
    pub fn select_gen5_clock(&mut self) {
        self.port.access_now(GEN2_CLK, 1, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::{Params, PinsIn};
    use crate::exec::{Port, Runner};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// An engine on a live port (the runner is returned so the port's registers stay alive).
    fn engine(params: Params) -> (Engine, Runner) {
        let slot: Rc<RefCell<Option<Port>>> = Rc::new(RefCell::new(None));
        let s2 = slot.clone();
        let mut r = Runner::new(params, move |port| {
            *s2.borrow_mut() = Some(port);
            async {}
        });
        r.clock(PinsIn::default());
        let port = slot.borrow_mut().take().unwrap();
        (Engine::new(port), r)
    }

    fn pkt(data: &[PktData]) -> Pkt {
        Pkt { data: data.to_vec(), ..Default::default() }
    }

    #[test]
    fn config_enum_values_follow_pcie_h() {
        assert_eq!(CONFIG_LTSSM_LINKNUM, 20);
        assert_eq!(CONFIG_DISP_BCK_NODE_NUM, 38);
        assert_eq!(CONFIG_INJECT_LCRC_ERROR, 50);
        assert_eq!(CONFIG_FLIT_STREAM, 59);
        assert_eq!(CONFIG_ENABLE_SI, 76);
        assert_eq!(CONFIG_MOD_TS_AP_DETAILS, 99);
    }

    #[test]
    fn seq_window_compares_wrap_mod_4096() {
        assert!(seq_le(5, 5));
        assert!(seq_le(4095, 2)); // (2 - 4095) & 0xfff = 3
        assert!(!seq_le(2, 4095)); // 4093
        assert!(seq_le(0, 2047));
        assert!(!seq_le(0, 2048));
        assert!(!seq_lt(7, 7));
        assert!(!seq_lt(4096 + 7, 7)); // equal mod 4096
        assert!(seq_lt(4095, 0));
    }

    #[test]
    fn header_macros_match_the_c() {
        let mut p = pkt(&[0; 20]);
        set_tlp_tag(&mut p, 0x1fe); // % 0xff, not & 0xff
        assert_eq!(p.data[9], (0x1fe % 0xff) as PktData);
        assert_eq!(p.data[9], 0);
        set_tlp_tag(&mut p, 0xff);
        assert_eq!(p.data[9], 0);
        set_cpl_tag(&mut p, 0x1ab); // unmasked
        assert_eq!(p.data[13], 0x1ab);

        p.data[4] = 0xff;
        set_tlp_tc(&mut p, 0x5);
        assert_eq!(p.data[4], 0xdf);
        p.data[5] = 0x12;
        set_tlp_ep(&mut p, 1);
        assert_eq!(p.data[5], 0x52);

        set_tlp_rid(&mut p, 0x1234);
        assert_eq!(&p.data[7..9], &[0x12, 0x34]);
        set_dllp_seq(&mut p, 0xabc);
        assert_eq!(&p.data[1..3], &[0x0a, 0xbc]);
        assert_eq!(get_dllp_seq(&p), 0xabc);

        p.data[9] = 0xff;
        set_cpl_byte_count(&mut p, 0x9a5);
        assert_eq!(&p.data[9..11], &[0xf9, 0xa5]);
        set_cpl_status(&mut p, 2);
        assert_eq!(p.data[9], 0x59);
        set_cpl_low_addr(&mut p, 0x1ff);
        assert_eq!(p.data[14], 0x7f);
        set_cfg_cid(&mut p, 0xbeef);
        assert_eq!((p.data[11], p.data[12]), (0xbe, 0xef));
        set_msg_code(&mut p, 0x17e);
        assert_eq!(p.data[10], 0x7e);
    }

    #[test]
    fn length_and_credit_arithmetic() {
        let mut p = pkt(&[0; 8]);
        assert_eq!(get_tlp_length_adj(&p), 1024); // 0 means 1024 DW
        p.data[5] = 0xfe; // only the low 2 bits count
        p.data[6] = 0x10;
        assert_eq!(get_tlp_length_adj(&p), 0x210);
        assert_eq!(data_credits_for(0x210), 0x84);
        assert_eq!(data_credits_for(1), 1);
        assert_eq!(data_credits_for(4), 1);
        assert_eq!(data_credits_for(5), 2);
        assert_eq!(data_credits_for(1024), 256);
        p.data[5] = 0x80;
        assert!(tlp_has_digest(&p));
    }

    #[test]
    fn version_string_truncates_like_snprintf() {
        assert_eq!(pcie_version_string(100).unwrap(), "pcieVHost version 1.10.0\n");
        assert_eq!(pcie_version_string(10).unwrap(), "pcieVHost");
        assert_eq!(pcie_version_string(1).unwrap(), "");
        assert!(pcie_version_string(0).is_none());
    }

    #[test]
    fn ordered_set_and_training_sequence_symbols() {
        assert_eq!(os_symbol(0, 4, SKP), COM);
        assert_eq!(os_symbol(3, 4, SKP), SKP as PktData);
        assert_eq!(os_symbol(15, 16, EIE), TS1_ID as PktData);
        assert_eq!(os_symbol(14, 16, EIE), EIE as PktData);

        let rate = ts_rate_symbol(TS_DATA_RATE_GEN1, 0, 0);
        let s = |q, lane, id, lanen, link| ts_symbol(q, lane, id, lanen, link, 4, 0x2, rate, None, None, 0, 0);
        assert_eq!(s(0, 3, TS1_ID, 0, 0), COM);
        assert_eq!(s(1, 3, TS1_ID, 0, 7), 7);
        assert_eq!(s(1, 3, TS1_ID, 0, PAD_I), PAD);
        assert_eq!(s(2, 3, TS1_ID, 0, 0), 3);
        assert_eq!(s(2, 3, TS1_ID, PAD_I, 0), PAD);
        assert_eq!(s(3, 3, TS1_ID, 0, 0), 4);
        assert_eq!(s(4, 3, TS1_ID, 0, 0), 0x02);
        assert_eq!(s(5, 3, TS1_ID, 0, 0), 0x2);
        assert_eq!(s(9, 3, TS2_ID, 0, 0), TS2_ID as PktData);

        // TS2 retimer overlay at 2.5 GT/s only, and never on TS1
        let r = |id| ts_symbol(5, 0, id, 0, 0, 0, 0x1, rate, None, None, 1, 0);
        assert_eq!(r(TS2_ID), 0x11);
        assert_eq!(r(TS1_ID), 0x1);

        // EQ payload on symbols 7..13 only
        let eq = TsEqPayload { preset: 5, ..Default::default() };
        assert_eq!(
            ts_symbol(7, 0, TS1_ID, 0, 0, 0, 0, rate, Some(&eq), None, 0, 0),
            ts_eq_symbol_value(&eq, 7) as PktData
        );
        assert_eq!(ts_symbol(14, 0, TS1_ID, 0, 0, 0, 0, rate, Some(&eq), None, 0, 0), TS1_ID as PktData);

        // Modified TS: verbatim symbols, lane number per lane unless PAD
        let m: Vec<i32> = (0..16).map(|k| 0x40 + k).collect();
        assert_eq!(ts_symbol(0, 2, TS1_ID, 0, 0, 0, 0, rate, None, Some(&m), 0, 0), COM);
        assert_eq!(ts_symbol(2, 2, TS1_ID, 0, 0, 0, 0, rate, None, Some(&m), 0, 0), 2);
        assert_eq!(ts_symbol(2, 2, TS1_ID, PAD_I, 0, 0, 0, rate, None, Some(&m), 0, 0), 0x42);
        assert_eq!(ts_symbol(11, 2, TS1_ID, 0, 0, 0, 0, rate, None, Some(&m), 0, 0), 0x4b);
    }

    /// A hand-built framed TLP: STP, seq(2), header(12), LCRC(4), END, TERM.
    fn framed_tlp() -> Vec<PktData> {
        let mut d = vec![STP, 0x00, 0x05];
        d.extend((0..12).map(|k| 0x10 + k as PktData));
        d.extend([0xa1, 0xa2, 0xa3, 0xa4, END, PKT_TERMINATION]);
        d
    }

    #[test]
    fn lcrc_and_nullify_injection_touch_the_lcrc_only() {
        let (mut e, _r) = engine(Params { link_width: 1, ..Default::default() });
        let id = e.pkts.alloc(pkt(&framed_tlp()));

        e.maybe_inject_lcrc_error(id); // disarmed: no-op
        assert_eq!(e.pkts[id].data, framed_tlp());

        e.usrconf.inject_lcrc_error = 1;
        e.maybe_inject_lcrc_error(id);
        let mut want = framed_tlp();
        want[15] ^= 0x01;
        assert_eq!(e.pkts[id].data, want);
        assert_eq!(e.usrconf.inject_lcrc_error, 0);

        let id2 = e.pkts.alloc(pkt(&framed_tlp()));
        e.usrconf.inject_nullify = 1;
        e.maybe_inject_nullify(id2);
        let mut want = framed_tlp();
        for v in &mut want[15..19] {
            *v ^= 0xff;
        }
        want[19] = EDB;
        assert_eq!(e.pkts[id2].data, want);
        assert_eq!(e.usrconf.inject_nullify, 0);
    }

    #[test]
    fn length_error_is_recorded_and_restored_on_replay() {
        let (mut e, _r) = engine(Params { link_width: 1, ..Default::default() });
        let id = e.pkts.alloc(pkt(&framed_tlp()));
        e.usrconf.inject_length_error = 1;
        e.maybe_inject_length_error(id);
        assert_eq!(e.pkts[id].data[6], 0x13 ^ 0x5a);
        assert_eq!((e.flit_inj_pkt, e.flit_inj_cnt, e.flit_inj_pos[0]), (Some(id), 1, 6));
        assert_eq!(e.usrconf.inject_length_error, 0);

        e.restore_flit_errors();
        assert_eq!(e.pkts[id].data, framed_tlp());
        assert_eq!((e.flit_inj_pkt, e.flit_inj_cnt), (None, 0));

        // a freed packet is not written (the C writes freed memory)
        let id = e.pkts.alloc(pkt(&framed_tlp()));
        e.usrconf.inject_length_error = 1;
        e.maybe_inject_length_error(id);
        e.pkts.take(id);
        e.restore_flit_errors();
        assert_eq!(e.flit_inj_pkt, None);
    }

    #[test]
    fn flit_fec_stripes_parity_before_end_and_flit_errors_hit_the_lcrc() {
        let (mut e, _r) = engine(Params { link_width: 1, ..Default::default() });
        let id = e.pkts.alloc(pkt(&framed_tlp()));
        e.maybe_add_flit_fec(id); // flit mode off: no-op
        assert_eq!(e.pkts[id].data, framed_tlp());

        e.usrconf.flit_mode_enable = 1;
        e.maybe_add_flit_fec(id);
        let d = e.pkts[id].data.clone();
        // n = 18 bytes (seq..LCRC) -> one chunk, FEC_BYTES parity, then END, TERM
        let n = 18usize;
        assert_eq!(d.len(), 1 + n + FEC_BYTES as usize + 2);
        assert_eq!(&d[..1 + n], &framed_tlp()[..1 + n]);
        let mut flit = [0u8; FLIT_SIZE];
        for (i, v) in framed_tlp()[1..1 + n].iter().enumerate() {
            flit[i] = *v as u8;
        }
        fec_encode(&mut flit, n as i32 + FEC_BYTES);
        let parity: Vec<PktData> = flit[n..n + FEC_BYTES as usize].iter().map(|&b| b as PktData).collect();
        assert_eq!(&d[1 + n..1 + n + FEC_BYTES as usize], &parity[..]);
        assert_eq!(&d[1 + n + FEC_BYTES as usize..], &[END, PKT_TERMINATION]);

        // corrupt 3 bytes backward from the last LCRC byte (index 18)
        e.usrconf.inject_flit_errors = 3;
        e.maybe_inject_flit_errors(id);
        assert_eq!(e.flit_inj_cnt, 3);
        assert_eq!(&e.flit_inj_pos[..3], &[18, 17, 16]);
        assert_eq!(e.pkts[id].data[18], d[18] ^ 0x5a);
        assert_eq!(e.pkts[id].data[15], d[15]);
        assert_eq!(e.usrconf.inject_flit_errors, 0);
    }

    #[test]
    fn flit_fec_splits_long_tlps_into_chunks() {
        let (mut e, _r) = engine(Params { link_width: 1, ..Default::default() });
        // 300 bytes between STP and END -> chunks of 244 and 56
        let mut d = vec![STP];
        d.extend((0..300).map(|k| (k % 251) as PktData));
        d.extend([END, PKT_TERMINATION]);
        let id = e.pkts.alloc(pkt(&d));
        e.usrconf.flit_mode_enable = 1;
        e.maybe_add_flit_fec(id);
        let out = e.pkts[id].data.clone();
        let fb = FEC_BYTES as usize;
        assert_eq!(out.len(), 1 + 300 + 2 * fb + 2);
        // first chunk data then its parity, second chunk data shifted right by one parity block
        assert_eq!(&out[1..245], &d[1..245]);
        assert_eq!(&out[245 + fb..245 + fb + 56], &d[245..301]);
        let mut flit = [0u8; FLIT_SIZE];
        for (i, v) in d[245..301].iter().enumerate() {
            flit[i] = *v as u8;
        }
        fec_encode(&mut flit, 56 + FEC_BYTES);
        let par: Vec<PktData> = flit[56..56 + fb].iter().map(|&b| b as PktData).collect();
        assert_eq!(&out[301 + fb..301 + 2 * fb], &par[..]);
    }

    #[test]
    fn flit_replay_store_ack_and_replay_list() {
        let (mut e, _r) = engine(Params { link_width: 1, ..Default::default() });
        e.replay_valid = [-1; FLIT_REPLAY_DEPTH];
        for s in 1..=5 {
            e.flit_replay_store(s, &[s as u8; FLIT_SIZE]);
        }
        e.next_tx_flit_seq = 6;
        let l = e.flit_replay_list(2);
        assert_eq!(l.iter().map(|f| f[0]).collect::<Vec<_>>(), vec![3, 4, 5]);

        e.flit_stream_ack(3);
        assert_eq!(e.ackd_flit_seq, 3);
        assert_eq!(&e.replay_valid[1..6], &[-1, -1, -1, 4, 5]);
        let l = e.flit_replay_list(0);
        assert_eq!(l.iter().map(|f| f[0]).collect::<Vec<_>>(), vec![4, 5]);

        // mod-1024 window: an ack of 2 after a wrap purges seq 1023
        e.flit_replay_store(1023, &[9; FLIT_SIZE]);
        e.flit_stream_ack_q(2);
        assert_eq!(e.replay_valid[1023 % FLIT_REPLAY_DEPTH], -1);
    }

    #[test]
    fn flit_dlp_carrier_flits_are_sealed() {
        let f = Engine::flit_ack_nak_flit(crate::flit_dlp::DLP_REPLAY_ACK, 0x123);
        let mut dlp = [0u8; 6];
        flit_dlp_ack_nak(crate::flit_dlp::DLP_REPLAY_ACK, 0x123, &mut dlp);
        assert_eq!(&f[FLIT_OFF_DLP..FLIT_OFF_DLP + 6], &dlp);
        let mut crc = [0u8; 8];
        crate::flit6_codec::flit6_crc_calc(&f[..crate::flit::FLIT_OFF_CRC], &mut crc);
        assert_eq!(&f[crate::flit::FLIT_OFF_CRC..crate::flit::FLIT_OFF_CRC + 8], &crc);
        let mut g = f;
        assert_eq!(crate::flit6_codec::flit6_ecc_decode(&mut g, None), 0);

        let u = Engine::flit_update_fc_flit(1, 2, 3, 4);
        let mut d = FlitDlp::default();
        let mut b = [0u8; 6];
        b.copy_from_slice(&u[FLIT_OFF_DLP..FLIT_OFF_DLP + 6]);
        crate::flit_dlp::flit_dlp_decode(&b, &mut d);
        assert_eq!((d.usage, d.dllp_is_optfc), (DLP_USAGE_IDLE_NOP, 1));
        assert_eq!(d.dllp, flit_opt_fc_encode(&FlitOptFc { vc: 1, nprh: 2, prh: 3, prd: 4 }));
    }

    #[test]
    fn event_counts_reset_and_read() {
        let (mut e, _r) = engine(Params { link_width: 4, ..Default::default() });
        e.linkevent.skip_count = [7; MAX_LINK_WIDTH];
        e.linkevent.flagged_idle = [1; MAX_LINK_WIDTH];
        let mut out = [0u32; MAX_LINK_WIDTH];
        assert_eq!(e.read_event_count(SKP, &mut out), 0);
        assert_eq!(out, [7; MAX_LINK_WIDTH]);
        assert_eq!(e.read_event_count(0, &mut out), 0);
        assert_eq!(out, [1; MAX_LINK_WIDTH]);
        assert_eq!(e.reset_event_count(SKP), 0);
        assert_eq!(e.linkevent.skip_count, [0; MAX_LINK_WIDTH]);
        assert_eq!(e.reset_event_count(0x55), -1);
        assert_eq!(e.read_event_count(0x55, &mut out), -1);
    }

    #[test]
    fn simple_configuration_knobs() {
        let (mut e, _r) = engine(Params { link_width: 4, ..Default::default() });
        e.configure_pcie(CONFIG_DISABLE_FC, 0);
        assert_eq!(e.usrconf.disable_fc, 1);
        e.configure_pcie(CONFIG_ENABLE_ACK, 3);
        assert_eq!((e.usrconf.disable_ack, e.usrconf.ack_rate), (0, 3));
        e.configure_pcie(CONFIG_DISP_BCK_NODE_NUM, 23);
        assert_eq!(e.usrconf.back_node_num, 3);
        e.configure_pcie(CONFIG_SET_TX_SEQ, 0x1234);
        assert_eq!(e.seq, 0x234);
        e.configure_pcie(CONFIG_MOD_TS_AP_DETAILS, -1);
        assert_eq!(e.usrconf.mod_ts_ap_details, 0x7ff);
        e.configure_pcie(CONFIG_MOD_TS_VENDOR_ID, 0x12345);
        assert_eq!(e.usrconf.mod_ts_vendor_id, 0x2345);
        e.configure_pcie(CONFIG_DATA_RATE_GEN5, 0);
        assert_eq!((e.usrconf.data_rate, e.usrconf.precoding_enable), (TS_DATA_RATE_GEN5, 1));
        e.configure_pcie(CONFIG_DATA_RATE_GEN2, 0);
        assert_eq!((e.usrconf.data_rate, e.usrconf.use_128b130b), (TS_DATA_RATE_GEN2, 0));
        e.configure_pcie(crate::gen8::CONFIG_DATA_RATE_GEN8, 0);
        assert_eq!(
            (e.usrconf.data_rate, e.usrconf.precoding_enable, e.usrconf.flit_mode_enable),
            (crate::gen8::TS_DATA_RATE_GEN8, 1, 1)
        );
        e.configure_pcie(CONFIG_DATA_RATE_GEN2, 0); // back to the Gen2 state the rest of the test expects
        e.configure_pcie(CONFIG_POST_HDR_CR, 40);
        assert_eq!(
            (e.usrconf.init_fc_hdr_cr[0][FC_POST], e.flwcntl.consumed_hdr_credits[0][FC_POST], e.flwcntl.advertised_hdr_credits[0][FC_POST]),
            (40, 40, 40)
        );
        e.configure_pcie(CONFIG_CPL_DATA_CR, 100);
        assert_eq!(e.flwcntl.advertised_data_credits[0][FC_CMPL], 100);
        e.ticks_since_reset = 10;
        e.configure_pcie(CONFIG_CRS_WINDOW, 5);
        assert_eq!(e.crs_window_end, 15);
        e.configure_pcie(CONFIG_TX_TC, 0xf);
        assert_eq!(e.usrconf.tx_tc, 7);
        // margining refused below Gen4 (no change)
        e.configure_pcie(CONFIG_SI_MARGIN_TIME_MUI, 100);
        assert_eq!(si_get_margin_offsets(&e.si, 0), (0.0, 0.0));
        assert!(!e.port.stopped());
        // a bad value stops before the assignment
        e.configure_pcie(CONFIG_POST_HDR_CR, 256);
        assert!(e.port.stopped());
        assert_eq!(e.usrconf.init_fc_hdr_cr[0][FC_POST], 40);
    }

    #[test]
    fn accessors_and_clock_select() {
        let (mut e, _r) = engine(Params { link_width: 4, ..Default::default() });
        assert_eq!(e.get_si_mode_enable(), 0);
        e.pcie_seed(0xdead);
        assert_eq!(e.rand_num, 0xdead);
        e.select_gen2_clock();
        assert_eq!(e.port.access_now(GEN2_CLK, 0, false), 1);
        e.select_gen1_clock();
        assert_eq!(e.port.access_now(GEN2_CLK, 0, false), 0);
        e.set_tx_disabled();
        assert!(e.tx_disabled);
        e.set_tx_enabled();
        assert!(!e.tx_disabled);
        e.linkevent.last_ts[3].rawsym[5] = 9;
        assert_eq!(e.get_raw_ts_symbols(3)[5], 9);
        assert_eq!(e.get_raw_ts_symbols(16), [0; TS_LENGTH]);
        let mut s = String::from("x");
        e.get_pcie_version_string(&mut s, 0);
        assert_eq!(s, "x");
        e.get_pcie_version_string(&mut s, 64);
        assert_eq!(s, "pcieVHost version 1.10.0\n");
    }

    #[test]
    fn queue_only_stalls_are_a_reentry_fatal() {
        let (mut e, _r) = engine(Params { link_width: 4, ..Default::default() });
        e.ackd_seq = 0;
        e.seq = 2048;
        e.draining_queue = true;
        e.wait_tx_seq_window_q();
        assert!(e.port.stopped());

        let (mut e, _r) = engine(Params { link_width: 4, ..Default::default() });
        e.ackd_seq = 0;
        e.seq = 2047;
        e.wait_tx_seq_window_q();
        assert!(!e.port.stopped());
        e.usrconf.disable_ack = 1;
        e.seq = 3000;
        e.wait_tx_seq_window_q();
        assert!(!e.port.stopped());
    }

    #[test]
    fn uninitialised_api_calls_stop() {
        let (mut e, _r) = engine(Params { link_width: 4, ..Default::default() });
        assert!(e.message_q(c::MSG_ERR_COR as i32, &[], 0, 0, 0).is_none());
        assert!(e.port.stopped());
    }
}
