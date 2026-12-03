// SPDX-License-Identifier: GPL-3.0-or-later
//! C: pcie_utils.c. Engine port (PORTING.md sections 5 and 6): flow control, Ack/Nak, the transmit and completion-delay
//! queues, CRCs, TLP/DLLP templates, and the receive path (`ExtractPhyInput` -> `ProcessInput`/`ProcessOS`).
//!
//! The receive path is synchronous: every send it makes is a queue-only `_q` variant of the `pcie.c` send (group E1). Until
//! E1 lands, the `_q` functions and the two display format strings of `displink.c` (group E3) are declared in the
//! (The `CONTRACT` stand-ins for other groups' functions were removed at the merge.)

#![allow(clippy::needless_return, clippy::collapsible_if, clippy::collapsible_else_if)]

use crate::bus::addr::PVH_FATAL;
use crate::codec::{decode, gen3_reset_rx_banks, init_codec, pci_crc, BITREV8};
use crate::consts as c;
use crate::fec::{fec_decode, FEC_BYTES, FLIT_DATA_BYTES};
use crate::flit::FLIT_OFF_DLP;
use crate::flit_dlp::{
    flit_dlp_decode, flit_marker_decode, flit_opt_fc_decode, FlitDlp, FlitMarker, FlitOptFc, DLP_REPLAY_ACK,
    DLP_REPLAY_NAK_ALL, DLP_REPLAY_NAK_ONE, DLP_SEQ_MASK, DLP_SEQ_MOD, DLP_USAGE_PAYLOAD,
};
use crate::flit_stream::{
    flit_stream_rx_init, flit_stream_rx_pop, flit_stream_rx_push_flit, flit_stream_tx_init, FLIT_RX_BUFBYTES,
    FLIT_TX_QDEPTH,
};
use crate::ltssm_rate::{
    ts_rate_id, TS_EQ_COEFF_MASK, TS_EQ_PHASE_MASK, TS_EQ_PRECODE_BIT, TS_EQ_PRESET_MASK, TS_EQ_SYM_C0, TS_EQ_SYM_CM1,
    TS_EQ_SYM_CP1, TS_EQ_SYM_FIRST, TS_EQ_SYM_FS, TS_EQ_SYM_LAST, TS_EQ_SYM_LF, TS_EQ_SYM_PHASE, TS_EQ_SYM_PRESET,
};
use crate::mod_ts::MODTS_CTL_MARKER;
use crate::node::{Engine, FLIT_REPLAY_DEPTH, FLIT_SIZE, FC_NUMTYPES, NUM_VIRTUAL_CHANNELS};
use crate::si::codec_si::{si_process_symbol_rx, si_reset_lane_signal, SI_DIR_RX};
use crate::skp_sched::{skp_os_kind, skp_sched_interval_symbols, SkpOsKind};
use crate::tlp_prefix::tlp_prefix_skip;
use crate::ts_retimer::{ts_retimer_is_rate_2p5, ts_retimer_latch_observe_ts2, ts_retimer_latch_reset};
use crate::types::*;

/// Per-node state of pcie_utils.c that `node::Engine` does not already hold (`Engine::utils_x`). The owning engine group adds
/// fields here instead of editing `node.rs`; `Default` must equal the C initial values. (Every pcie_utils.c per-node static,
/// `delay_order_ctr`, is already an `Engine` field.)
#[derive(Clone, Debug, Default)]
pub struct UtilsState {}

// ---- constants of the C headers, typed at their use

const PKT_TERM: PktData = PKT_TERMINATION;
const COM: i32 = c::COM as i32;
const STP: i32 = c::STP as i32;
const SDP: i32 = c::SDP as i32;
const END: i32 = c::END as i32;
const EDB: i32 = c::EDB as i32;
const SKP: i32 = c::SKP as i32;
const FTS: i32 = c::FTS as i32;
const IDL: i32 = c::IDL as i32;
const EIE: i32 = c::EIE as i32;
const TS1_ID: i32 = c::TS1_ID as i32;
const TS2_ID: i32 = c::TS2_ID as i32;
const SEQ_MASK: i32 = c::SEQ_MASK as i32;
const NULLACK: i32 = c::NULLACK as i32;
const FC_POST: usize = c::FC_POST as usize;
const FC_NONPOST: usize = c::FC_NONPOST as usize;
const FC_CMPL: usize = c::FC_CMPL as usize;
const DLLP_SEQ_OFFSET: usize = c::DLLP_SEQ_OFFSET as usize;
const DLLP_CRC_OFFSET: usize = c::DLLP_CRC_OFFSET as usize;
const LCRC_TERMINATION_LOOKAHEAD: usize = c::LCRC_TERMINATION_LOOKAHEAD as usize;
const ECRC_TERMINATION_LOOKAHEAD: usize = c::ECRC_TERMINATION_LOOKAHEAD as usize;
const TLP_TYPE_BYTE_OFFSET: usize = c::TLP_TYPE_BYTE_OFFSET as usize;
const TLP_EP_BYTE_OFFSET: usize = c::TLP_EP_BYTE_OFFSET as usize;
const TLP_ADDR_OFFSET: usize = c::TLP_ADDR_OFFSET as usize;
const TLP_DATA_OFFSET32: usize = c::TLP_DATA_OFFSET32 as usize;
const TLP_DATA_OFFSET64: usize = c::TLP_DATA_OFFSET64 as usize;
const TL_TYPE_WRITE: u32 = c::TL_TYPE_WRITE as u32;
/// `TLP_EP_BYTE_MASK` (`BIT6MASK`).
const TLP_EP_BYTE_MASK: u32 = c::BIT6MASK as u32;
/// `TLP_TD_BYTE_MASK` (`BIT7MASK`).
const TLP_TD_BYTE_MASK: u32 = c::BIT7MASK as u32;
const BYTE_MASK: u32 = c::BYTE_MASK as u32;
const MAX_HDR_CREDITS: usize = c::MAX_HDR_CREDITS as usize;
const MAX_BYTE_BLOCK: usize = c::MAX_BYTE_BLOCK as usize;
const MAX_RAW_PKT_SIZE: usize = c::MAX_RAW_PKT_SIZE as usize;
/// `FEC_OVERHEAD(n)` (fec.h): parity bytes added when striping `n` data bytes into flits.
const fn fec_overhead(n: usize) -> usize {
    n.div_ceil(FLIT_DATA_BYTES as usize) * FEC_BYTES as usize
}
/// `MAX_RX_PKT_SIZE`: a flit-striped frame is longer than the un-striped one by `FEC_OVERHEAD`, so the RX reassembly buffer
/// and every scan bound must allow for it.
const MAX_RX_PKT_SIZE: usize = MAX_RAW_PKT_SIZE + fec_overhead(MAX_RAW_PKT_SIZE);
/// `TLP_CRC_INITIAL_VALUE` (codec.h).
const TLP_CRC_INITIAL_VALUE: u32 = 0xffff_ffff;
/// `DLLP_CRC_INITIAL_VALUE` (codec.h).
const DLLP_CRC_INITIAL_VALUE: u32 = 0xffff;
/// `TLPPOLY` (codec.h).
const TLPPOLY: u32 = 0x04c1_1db7;
/// `TLPCRCSIZE` (codec.h).
const TLPCRCSIZE: u32 = 32;
/// `DLLPPOLY` (codec.h).
const DLLPPOLY: u32 = 0x100b;
/// `DLLPCRCSIZE` (codec.h).
const DLLPCRCSIZE: u32 = 16;

/// `PRN_CHECKTAB_INIT`.
const CHECKTAB: [u32; 32] = [
    0xf7011641, 0x19033ac3, 0xc50763c7, 0x8a0ec78e, 0xe31c995d, 0x313824fb, 0x627049f6, 0x33e185ad, 0x90c21d1b, 0x21843a36,
    0xb409622d, 0x9f13d21b, 0xc926b277, 0x924d64ee, 0x249ac9dc, 0x493593b8, 0x656a3131, 0xcad46262, 0x95a8c4c4, 0x2b518988,
    0x56a31310, 0xad462620, 0xad8d5a01, 0xac1ba243, 0x58374486, 0xb06e890c, 0x97dc0459, 0x2fb808b2, 0x5f701164, 0xbee022c8,
    0x7dc04590, 0xfb808b20,
];

/// `PARITY_ARRAY_INIT`: the parity of each byte value.
const BYTE_PARITY: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = (i as u32).count_ones() & 1;
        i += 1;
    }
    t
};

/// `PcieOddParity(_X)`.
const fn pcie_odd_parity(x: u32) -> u32 {
    BYTE_PARITY[(x & 0xff) as usize]
        ^ BYTE_PARITY[((x >> 8) & 0xff) as usize]
        ^ BYTE_PARITY[((x >> 16) & 0xff) as usize]
        ^ BYTE_PARITY[((x >> 24) & 0xff) as usize]
}

/// `SEQ_LE(_a,_b)`.
fn seq_le(a: i32, b: i32) -> bool {
    (b.wrapping_sub(a) & SEQ_MASK) < 2048
}

/// `SEQ_LT(_a,_b)`.
fn seq_lt(a: i32, b: i32) -> bool {
    (a & SEQ_MASK) != (b & SEQ_MASK) && seq_le(a, b)
}

/// `IS_GEN3_PLUS(g)` (pci_express.h).
fn is_gen3_plus(g: i32) -> bool {
    let r = ts_rate_id(g);
    r == c::TS_DATA_RATE_GEN3 as i32
        || r == c::TS_DATA_RATE_GEN4 as i32
        || r == c::TS_DATA_RATE_GEN5 as i32
        || r == c::TS_DATA_RATE_GEN6 as i32
        || r == c::TS_DATA_RATE_GEN7 as i32
        || r == crate::gen8::TS_DATA_RATE_GEN8
}

/// `pkt[i]` of a wire-built buffer; past its end reads as `PKT_TERMINATION` (C read past the allocation there).
fn at(pkt: &[PktData], i: usize) -> PktData {
    pkt.get(i).copied().unwrap_or(PKT_TERM)
}

/// `GET_TLP_LENGTH_RAW(_PKT)`.
fn get_tlp_length_raw(pkt: &[PktData]) -> u32 {
    ((u32::from(at(pkt, 5)) & 0x3) << 8) | (u32::from(at(pkt, 6)) & BYTE_MASK)
}

/// `GET_TLP_LENGTH_ADJ(_PKT)` (= `GET_TLP_LENGTH`): raw 0 encodes 1024 DW.
fn get_tlp_length(pkt: &[PktData]) -> u32 {
    let r = get_tlp_length_raw(pkt);
    if r != 0 { r } else { 1024 }
}

/// `TLP_HAS_DIGEST(_PKT)`.
fn tlp_has_digest(pkt: &[PktData]) -> u32 {
    if u32::from(at(pkt, 5)) & TLP_TD_BYTE_MASK != 0 { 1 } else { 0 }
}

/// `TLP_HDR_4DW(_PKT)`.
fn tlp_hdr_4dw(pkt: &[PktData]) -> u32 {
    if at(pkt, TLP_TYPE_BYTE_OFFSET) & 0x20 != 0 { 1 } else { 0 }
}

/// `GET_TLP_FBE(_PKT)`.
fn get_tlp_fbe(pkt: &[PktData]) -> u32 {
    u32::from(at(pkt, 10)) & 0xf
}

/// `GET_TLP_LBE(_PKT)`.
fn get_tlp_lbe(pkt: &[PktData]) -> u32 {
    (u32::from(at(pkt, 10)) >> 4) & 0xf
}

/// `GET_TLP_RID(_PKT)`.
fn get_tlp_rid(pkt: &[PktData]) -> u32 {
    ((u32::from(at(pkt, 7)) & BYTE_MASK) << 8) | (u32::from(at(pkt, 8)) & BYTE_MASK)
}

/// `GET_TLP_TAG(_PKT)`.
fn get_tlp_tag(pkt: &[PktData]) -> u32 {
    u32::from(at(pkt, 9)) & BYTE_MASK
}

/// `GET_HDR_FC(_DATA)`.
fn get_hdr_fc(d: &[PktData]) -> u32 {
    (u32::from(at(d, 2)) << 2) | ((u32::from(at(d, 3)) & 0xc0) >> 6)
}

/// `GET_DATA_FC(_DATA)`.
fn get_data_fc(d: &[PktData]) -> u32 {
    ((u32::from(at(d, 3)) & 0xf) << 8) | (u32::from(at(d, 4)) & BYTE_MASK)
}

/// The 32-bit TLP address at `TLP_ADDR_OFFSET` (3DW header).
fn tlp_addr32(d: &[PktData]) -> u64 {
    (u64::from(at(d, TLP_ADDR_OFFSET)) << 24)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 1)) << 16)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 2)) << 8)
        | u64::from(at(d, TLP_ADDR_OFFSET + 3))
}

/// The 64-bit TLP address at `TLP_ADDR_OFFSET` (4DW header).
fn tlp_addr64(d: &[PktData]) -> u64 {
    (u64::from(at(d, TLP_ADDR_OFFSET)) << 56)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 1)) << 48)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 2)) << 40)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 3)) << 32)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 4)) << 24)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 5)) << 16)
        | (u64::from(at(d, TLP_ADDR_OFFSET + 6)) << 8)
        | u64::from(at(d, TLP_ADDR_OFFSET + 7))
}

/// `pdata` of the C: a copy of the packet data from `off` to its end.
fn tail(d: &[PktData], off: usize) -> Vec<PktData> {
    d.get(off..).map(<[PktData]>::to_vec).unwrap_or_default()
}

/// Build the [`TlTlp`](crate::tl::TlTlp) of a received frame `STP seq(2) header payload [ECRC] LCRC(4) END TERM`, bounded by
/// the frame's own terminator (a corrupt Length field cannot make it read past the frame).
fn tl_from_frame(d: &[PktData], status: i32) -> crate::tl::TlTlp {
    let byte = |i: usize| u32::from(at(d, i)) & BYTE_MASK;
    let mut term = TLP_TYPE_BYTE_OFFSET;
    while term < d.len() && d[term] != PKT_TERM {
        term += 1;
    }
    // END/EDB sits just before TERM and the LCRC before that
    let body_end = term.saturating_sub(1 + 4).max(TLP_TYPE_BYTE_OFFSET);
    let body: Vec<u32> = (TLP_TYPE_BYTE_OFFSET..body_end).map(byte).collect();
    let dw = |b: &[u32]| b.iter().fold(0u32, |a, &x| (a << 8) | x) << (8 * (4 - b.len()));
    let hdr_dws = if tlp_hdr_4dw(d) != 0 { 4 } else { 3 };
    let hdr_bytes = (hdr_dws * 4).min(body.len());
    let mut hdr: Vec<u32> = body[..hdr_bytes].chunks(4).map(dw).collect();
    hdr.resize(hdr_dws, 0);
    let mut rest = &body[hdr_bytes..];
    let mut digest = None;
    if tlp_has_digest(d) != 0 && rest.len() >= 4 {
        digest = Some(dw(&rest[rest.len() - 4..]));
        rest = &rest[..rest.len() - 4];
    }
    let payload = rest.chunks(4).map(dw).collect();
    crate::tl::TlTlp { hdr, payload, digest, status }
}

impl Engine {
    /// `RX_NAK_FIELD(state)`: Ack/Nak DLLPs carry (NEXT_RCV_SEQ - 1), the LAST GOOD sequence number (spec p.304), never the
    /// bad/missing one, and never a value read from a corrupt TLP. Pre-sync (`rx_next_seq < 0`) uses the spec's initial value
    /// 0xFFF.
    fn rx_nak_field(&self) -> i32 {
        if self.rx_next_seq < 0 { 0xFFF } else { (self.rx_next_seq - 1) & SEQ_MASK }
    }

    /// `(state->vuser_cb)(pkt, status, state->usrptr)` if a callback is registered: the packet moves to the callee. Returns
    /// false (the packet stays in the slab) when none is registered.
    fn user_cb(&mut self, pkt: PktId, status: i32) -> bool {
        match self.vuser_cb.take() {
            Some(mut cb) => {
                let p = self.pkts.take(pkt);
                cb(p, status);
                if self.vuser_cb.is_none() {
                    self.vuser_cb = Some(cb);
                }
                true
            }
            None => false,
        }
    }

    /// The C pattern "return the packet to the user callback if registered, otherwise `CheckFree` it".
    fn user_cb_or_free(&mut self, pkt: PktId, status: i32) {
        if !self.user_cb(pkt, status) {
            self.pkts.take(pkt);
        }
    }

    /// Pass-through mode (tl.rs): hand a received TLP to the TL callback (header and payload DWs, status) and free it. Without
    /// a registered TL callback the TLP is dropped. Outside pass-through (`raw` is `None`) this is `user_cb_or_free`.
    fn deliver_tlp(&mut self, pkt: PktId, status: i32, raw: &Option<Vec<PktData>>) {
        let Some(raw) = raw else {
            self.user_cb_or_free(pkt, status);
            return;
        };
        self.pkts.take(pkt);
        let tlp = tl_from_frame(raw, status);
        if let Some(mut cb) = self.tl_cb.take() {
            cb(tlp);
            if self.tl_cb.is_none() {
                self.tl_cb = Some(cb);
            }
        }
    }

    /// `CalcLcrc(pkt->data)` on a slab packet.
    fn calc_lcrc_pkt(&mut self, pkt: PktId) {
        let mut d = std::mem::take(&mut self.pkts[pkt].data);
        self.calc_lcrc(&mut d);
        self.pkts[pkt].data = d;
    }

    // C: pcie_utils.c:CalcNewRxCredits
    /// Calculate the new absolute received credit count.
    pub(crate) fn calc_new_rx_credits(&mut self, rxfc: u32, currfc: u32, maxcredits: u32, hdrcheck: i32) -> u32 {
        let mut newfc = currfc;

        // If the bottom bits of current credits are greater than received credits then we've wrapped and must add a whole
        // (maxcredits+1) block, to keep an absolute count.
        if (newfc & maxcredits) > (rxfc & maxcredits) {
            newfc = newfc.wrapping_add(maxcredits.wrapping_add(1));
        }

        newfc = (newfc & !maxcredits) | (rxfc & maxcredits);

        // exactly 127 outstanding is legal (checks for 2.6.1 PCIE 1.1 pg 110)
        if hdrcheck != 0 && newfc > currfc.wrapping_add(127) {
            // C-BUG: the format ends "%d\%sn": `\%` is `%`, so the normal-colour string is followed by a literal 'n' and no
            // newline.
            vprint!(
                "CalcNewRxCredits(): {}***Error --- Received Hdr FC advertising more than 127 credits NewFC {} OldFC {}{}n",
                self.fmterrstr(),
                newfc as i32,
                currfc as i32,
                self.fmtnormstr()
            );
            self.port.stop(PVH_FATAL);
            return newfc;
        } else if newfc > currfc.wrapping_add(2047) {
            // exactly 2047 outstanding is legal
            vprint!(
                "CalcNewRxCredits(): {}***Error --- Received Data FC advertising more than 2047 credits NewFC {} OldFC {}{}\n",
                self.fmterrstr(),
                newfc as i32,
                currfc as i32,
                self.fmtnormstr()
            );
            self.port.stop(PVH_FATAL);
            return newfc;
        }

        newfc
    }

    /// One "count a received credit, fatal on overflow" step of `ProcessRxFlowControl`. Returns false after a stop.
    fn rx_fc_count(&mut self, hdr: bool, t: usize, add: u32, what: &str) -> bool {
        let flw = &mut self.flwcntl;
        let (rx, consumed) = if hdr {
            (&mut flw.rx_hdr_credits[0][t], flw.consumed_hdr_credits[0][t])
        } else {
            (&mut flw.rx_data_credits[0][t], flw.consumed_data_credits[0][t])
        };
        if consumed != 0 {
            *rx = rx.wrapping_add(add);
            if *rx > consumed {
                vprint!("ProcessRxFlowControl(): {}***Error --- Overflow on {}{}", self.fmterrstr(), what, self.fmtnormstr());
                self.port.stop(PVH_FATAL);
                return false;
            }
        }
        true
    }

    // C: pcie_utils.c:ProcessRxFlowControl
    /// Count received packet credits.
    pub(crate) fn process_rx_flow_control(&mut self, intype: i32, payload_length: i32) {
        let mut type_ = intype;
        let dl_route_mask = c::DL_ROUTE_MASK as i32;

        if (type_ & dl_route_mask) == c::TL_MSG as i32 || (type_ & dl_route_mask) == c::TL_MSGD as i32 {
            type_ &= dl_route_mask;
        }

        let data_cr = (payload_length / 4 + if payload_length % 4 != 0 { 1 } else { 0 }) as u32;

        match type_ as i64 {
            c::TL_MWR32 | c::TL_MWR64 | c::TL_MSGD => {
                if !self.rx_fc_count(true, FC_POST, 1, "Posted header Credits") {
                    return;
                }
                self.rx_fc_count(false, FC_POST, data_cr, "Posted Data Credits");
            }
            c::TL_MSG => {
                self.rx_fc_count(true, FC_POST, 1, "Posted header Credits");
            }
            c::TL_CPL | c::TL_CPLLK => {
                self.rx_fc_count(true, FC_CMPL, 1, "Completion header Credits");
            }
            c::TL_CPLD | c::TL_CPLDLK => {
                if !self.rx_fc_count(true, FC_CMPL, 1, "Completion header Credits") {
                    return;
                }
                self.rx_fc_count(false, FC_CMPL, data_cr, "Completion data Credits");
            }
            c::TL_MRD32 | c::TL_MRD64 | c::TL_MRDLCK32 | c::TL_MRDLCK64 | c::TL_IORD | c::TL_CFGRD0 | c::TL_CFGRD1 => {
                self.rx_fc_count(true, FC_NONPOST, 1, "Non-posted header Credits");
            }
            _ => {
                if !self.rx_fc_count(true, FC_NONPOST, 1, "Non-posted header Credits") {
                    return;
                }
                self.rx_fc_count(false, FC_NONPOST, data_cr, "Non-posted data Credits");
            }
        }
    }

    // C: pcie_utils.c:UpdateConsumedFC
    /// Called every cycle to increment the flow control counts at a steady 'rate', and send UpdateFC DLLPs when required.
    // (`%` kept: a zero consumption rate divides by zero, as in C)
    #[allow(clippy::manual_is_multiple_of)]
    pub(crate) fn update_consumed_fc(&mut self) {
        let mut no_change = true;
        let mut fc_timeout = [false; FC_NUMTYPES];

        if self.usrconf.disable_fc != 0
            || self.flwcntl.fc_state[0] != c::INITFC_FI2 as u32
            || self.flwcntl.fc_init_count[0] < c::FC_INIT_SENT_MIN as u32
        {
            return;
        }

        let current_cycle = self.get_cycle_count();

        // Consume headers at defined rate until none left (not in consumption mode: `consume_credits` does it, tl.rs)
        if self.usrconf.tl_fc_by_consumption == 0 && current_cycle % self.usrconf.hdr_consumption_rate == 0 {
            for i in 0..FC_NUMTYPES {
                let flw = &mut self.flwcntl;
                if flw.consumed_hdr_credits[0][i] != 0
                    && flw.consumed_hdr_credits[0][i].wrapping_sub(flw.rx_hdr_credits[0][i]) < self.usrconf.init_fc_hdr_cr[0][i]
                {
                    flw.consumed_hdr_credits[0][i] = flw.consumed_hdr_credits[0][i].wrapping_add(1);
                    flw.consumed_hdr_updated[0][i] = 1;
                    no_change = false;
                }
            }
        }

        // Consume received data at defined rate until none left (not in consumption mode)
        if self.usrconf.tl_fc_by_consumption == 0 && current_cycle % self.usrconf.data_consumption_rate == 0 {
            for i in 0..FC_NUMTYPES {
                let flw = &mut self.flwcntl;
                if flw.consumed_data_credits[0][i] != 0
                    && flw.consumed_data_credits[0][i].wrapping_sub(flw.rx_data_credits[0][i])
                        < self.usrconf.init_fc_data_cr[0][i]
                {
                    flw.consumed_data_credits[0][i] = flw.consumed_data_credits[0][i].wrapping_add(1);
                    flw.consumed_data_updated[0][i] = 1;
                    no_change = false;
                }
            }
        }

        // Flag if a flow control timeout for any of the types
        for (i, t) in fc_timeout.iter_mut().enumerate() {
            // If a timeout, pretend there's been a change to force sending of flow control
            *t = self.get_cycle_count().wrapping_sub(self.flwcntl.last_sent_fc_time[0][i]) > c::DEFAULT_FC_TIME as u32;
            if *t {
                no_change = false;
            }
        }
        // (no_change is computed but never read, as in C)
        let _ = no_change;

        // We need to send an update if not both header and data infinite, if there's been a change in consumed credits and if
        // no header space left or data space less than max payload size (or equal 0 for non-posted).
        // (C reads `state->send_p` at each condition: an earlier SendFC in this call may have queued a packet.)

        // Non-posted
        let f = &self.flwcntl;
        let t = FC_NONPOST;
        if f.consumed_hdr_credits[0][t] != 0 || f.consumed_data_credits[0][t] != 0 {
            if (f.consumed_hdr_updated[0][t] != 0 && f.advertised_hdr_credits[0][t].wrapping_sub(f.rx_hdr_credits[0][t]) == 0)
                || (f.consumed_data_updated[0][t] != 0
                    && f.advertised_data_credits[0][t].wrapping_sub(f.rx_data_credits[0][t]) == 0)
                || ((f.consumed_hdr_updated[0][t] != 0 || f.consumed_data_updated[0][t] != 0) && self.send_p.is_none())
                || fc_timeout[t]
            {
                self.update_fc_send(c::DL_UPDATEFC_NP as i32, t);
            }
        }

        // Completions
        let f = &self.flwcntl;
        let t = FC_CMPL;
        if f.consumed_hdr_credits[0][t] != 0 || f.consumed_data_credits[0][t] != 0 {
            if (f.consumed_hdr_updated[0][t] != 0 && f.advertised_hdr_credits[0][t].wrapping_sub(f.rx_hdr_credits[0][t]) == 0)
                || (f.consumed_data_updated[0][t] != 0
                    && f.advertised_data_credits[0][t].wrapping_sub(f.rx_data_credits[0][t])
                        < c::DEFAULT_MAX_PAYLOAD_SIZE as u32)
                || ((f.consumed_hdr_updated[0][t] != 0 || f.consumed_data_updated[0][t] != 0) && self.send_p.is_none())
                || fc_timeout[t]
            {
                self.update_fc_send(c::DL_UPDATEFC_CPL as i32, t);
            }
        }

        // Posted
        let f = &self.flwcntl;
        let t = FC_POST;
        if f.consumed_hdr_credits[0][t] != 0 || f.consumed_data_credits[0][t] != 0 {
            if (f.consumed_hdr_updated[0][t] != 0 && f.advertised_hdr_credits[0][t].wrapping_sub(f.rx_hdr_credits[0][t]) == 0)
                || (f.consumed_data_updated[0][t] != 0
                    && f.advertised_data_credits[0][t].wrapping_sub(f.rx_data_credits[0][t])
                        < c::DEFAULT_MAX_PAYLOAD_SIZE as u32)
                || ((f.consumed_hdr_updated[0][t] != 0 || f.consumed_data_updated[0][t] != 0) && self.send_p.is_none())
                || fc_timeout[t]
            {
                self.update_fc_send(c::DL_UPDATEFC_P as i32, t);
            }
        }
    }

    /// Consumption-mode credit return (tl.rs `CONFIG_TL_FC_BY_CONSUMPTION`): the user logic has taken a TLP of flow-control
    /// class `fc_type` (0 posted, 1 non-posted, 2 completion), freeing `hdr` header credits and `data` data credits (16-byte
    /// units, as `process_rx_flow_control` counts them). Increments the consumed counters one credit at a time under exactly
    /// the bound the periodic path in `update_consumed_fc` applies (an infinite class, counter 0, never moves). Changes
    /// counters only; the next `update_consumed_fc` call (every tick) decides whether an UpdateFC goes out, so this is safe
    /// to call outside the receive drain.
    pub fn consume_credits(&mut self, fc_type: usize, hdr: u32, data: u32) {
        if fc_type >= FC_NUMTYPES || self.usrconf.disable_fc != 0 {
            return;
        }
        let i = fc_type;
        for _ in 0..hdr {
            let flw = &mut self.flwcntl;
            if flw.consumed_hdr_credits[0][i] != 0
                && flw.consumed_hdr_credits[0][i].wrapping_sub(flw.rx_hdr_credits[0][i]) < self.usrconf.init_fc_hdr_cr[0][i]
            {
                flw.consumed_hdr_credits[0][i] = flw.consumed_hdr_credits[0][i].wrapping_add(1);
                flw.consumed_hdr_updated[0][i] = 1;
            }
        }
        for _ in 0..data {
            let flw = &mut self.flwcntl;
            if flw.consumed_data_credits[0][i] != 0
                && flw.consumed_data_credits[0][i].wrapping_sub(flw.rx_data_credits[0][i]) < self.usrconf.init_fc_data_cr[0][i]
            {
                flw.consumed_data_credits[0][i] = flw.consumed_data_credits[0][i].wrapping_add(1);
                flw.consumed_data_updated[0][i] = 1;
            }
        }
    }

    /// The send-and-record block of `UpdateConsumedFC` for one credit type.
    fn update_fc_send(&mut self, dllp_type: i32, t: usize) {
        // C passes state->draining_queue as the queue argument: the receive path only runs inside SendPacket's drain.
        assert!(self.draining_queue, "UpdateConsumedFC: SendFC outside SendPacket's drain would send directly");
        let hdr = self.flwcntl.consumed_hdr_credits[0][t] % (c::DL_MAX_HDRFC as u32 + 1);
        let data = self.flwcntl.consumed_data_credits[0][t] % (c::DL_MAX_DATAFC as u32 + 1);
        self.send_fc_q(dllp_type, 0, hdr as i32, data as i32);
        self.flwcntl.advertised_hdr_credits[0][t] = self.flwcntl.consumed_hdr_credits[0][t];
        self.flwcntl.advertised_data_credits[0][t] = self.flwcntl.consumed_data_credits[0][t];
        self.flwcntl.last_sent_fc_time[0][t] = self.get_cycle_count();
        self.flwcntl.consumed_hdr_updated[0][t] = 0;
        self.flwcntl.consumed_data_updated[0][t] = 0;
    }

    // C: pcie_utils.c:CheckSkips
    /// Checks time since last skip OS and flags a requirement if necessary (OS sequences are not queued, so this flags to
    /// SendPacket, which inserts it at an appropriate time).
    pub(crate) fn check_skips(&mut self) {
        // Scheduling interval, in Symbol Times (== model ticks). Default path (SkpPerRateSched == 0) is the legacy single
        // interval for every data rate. Opt-in path applies the per-rate rules of spec Section 4.2.8.4 (pp.540-541): 1180
        // Symbol Times for 8b/10b, 370 Blocks for 128b/130b, 740 Blocks for 1b/1b, with the tighter SRIS variants. At
        // Gen1/Gen2 non-SRIS this resolves to 1180, identical to DEFAULT_SKIP_INTERVAL.
        let mut interval = self.usrconf.skip_interval;

        if self.usrconf.skp_per_rate_sched != 0 {
            interval = skp_sched_interval_symbols(self.usrconf.data_rate, self.usrconf.sris_mode);
        }

        if self.ticks_since_reset.wrapping_sub(self.last_tx_skip_time as u32) > interval as u32 {
            self.skip_scheduled = self.skip_scheduled.wrapping_add(1);
            self.last_tx_skip_time = self.ticks_since_reset as i32;

            if self.usrconf.skp_per_rate_sched != 0 {
                // Resolve which SKP OS Table 4-2 (p.308) makes due at this rate, then advance the Standard/Control
                // alternation phase. NOT YET ON THE WIRE: the transmit path still emits the single existing SKP ordered set.
                self.skip_os_kind_due =
                    skp_os_kind(self.usrconf.data_rate, self.usrconf.flit_mode_enable, self.skip_os_index) as i32;
                self.skip_os_index = self.skip_os_index.wrapping_add(1);
            }
        }
    }

    // C: pcie_utils.c:AckNakFieldValid
    /// Fig 3-21 (p.297/299): a received Ack/Nak whose field lies outside (ACKD_SEQ, NEXT_TRANSMIT_SEQ-1] must be discarded and
    /// logged as a DL Protocol Error. Returns 1 if the field is valid.
    pub(crate) fn ack_nak_field_valid(&mut self, sequence: i32) -> i32 {
        let last_tx = (self.seq.wrapping_sub(1) & SEQ_MASK as u32) as i32; // NEXT_TRANSMIT_SEQ - 1

        if self.ackd_seq < 0 {
            return seq_le(sequence, last_tx) as i32; // nothing acked yet: allow up to last tx
        }
        if sequence == self.ackd_seq {
            return 1; // re-ack of current ACKD_SEQ: benign
        }
        (seq_lt(self.ackd_seq, sequence) && seq_le(sequence, last_tx)) as i32
    }

    // C: pcie_utils.c:AckPkt
    /// Acknowledge: update `curr_ack` to the acknowledged sequence, only if it is higher and there is no higher outstanding
    /// Nak.
    pub(crate) fn ack_pkt(&mut self, sequence: i32) {
        if self.ack_nak_field_valid(sequence) == 0 {
            vprint!(
                "AckPkt: {}***Warning --- DL Protocol Error: Ack field {} outside ({}, {}]; discarded{}\n",
                self.fmterrstr(),
                sequence,
                self.ackd_seq,
                (self.seq.wrapping_sub(1) & SEQ_MASK as u32) as i32,
                self.fmtnormstr()
            );
            return;
        }

        // Spec p.294: only an Ack specifying a STRICTLY LATER sequence supersedes an outstanding Nak; an equal field merely
        // re-acknowledges the same TLPs and must not cancel the pending replay.
        if self.curr_nak != NULLACK && seq_lt(self.curr_nak, sequence) {
            self.curr_nak = NULLACK;
        }

        if (self.curr_nak == NULLACK || seq_lt(sequence, self.curr_nak))
            && (self.curr_ack == NULLACK || seq_lt(self.curr_ack, sequence))
        {
            self.curr_ack = sequence;
        }
    }

    // C: pcie_utils.c:NakPkt
    /// Update `curr_nak` with the Nak sequence, but only if lower than an outstanding Nak (Nak'd earlier, not yet retrying, and
    /// a later packet also gets Nak'd).
    pub(crate) fn nak_pkt(&mut self, sequence: i32) {
        if self.ack_nak_field_valid(sequence) == 0 {
            vprint!(
                "NakPkt: {}***Warning --- DL Protocol Error: Nak field {} outside ({}, {}]; discarded{}\n",
                self.fmterrstr(),
                sequence,
                self.ackd_seq,
                (self.seq.wrapping_sub(1) & SEQ_MASK as u32) as i32,
                self.fmtnormstr()
            );
            return;
        }

        if self.curr_nak == NULLACK || seq_lt(sequence, self.curr_nak) {
            self.curr_nak = sequence;
        }
    }

    // C: pcie_utils.c:CheckDelayQueue
    /// Move every completion whose processing time has come from the delay queue to the transmit queue.
    pub(crate) fn check_delay_queue(&mut self) {
        while let Some(head) = self.cpl_head_p {
            if self.pkts[head].time_stamp > self.ticks_since_reset {
                break;
            }
            let tmp = self.pkts[head].next;

            // DL sequencing fix (spec 3.6.2.1): the sequence number was stamped at CREATION, but this packet then sat in the
            // delay queue while later TLPs transmitted. Re-stamp with the CURRENT next-transmit seq at DEQUEUE time and
            // recompute the LCRC (which covers the seq bytes). Skipped under flit mode (delayed completions + flit mode is an
            // unsupported combination).
            if self.pkts[head].seq == -2 {
                let seq = self.seq;
                let p = &mut self.pkts[head];
                p.seq = seq as i32;
                p.put(DLLP_SEQ_OFFSET, ((seq >> 8) & 0xf) as PktData);
                p.put(DLLP_SEQ_OFFSET + 1, (seq & 0xff) as PktData);
                self.calc_lcrc_pkt(head);
                self.seq = (self.seq.wrapping_add(1)) & SEQ_MASK as u32;
            }

            self.add_pkt_to_queue(head);
            self.cpl_head_p = tmp;
        }
    }

    // C: pcie_utils.c:checkBars
    /// Check an access against the BARs. True if within a configured BAR's region, or if this node's configuration space or
    /// its mask is not configured (all address space available).
    pub(crate) fn check_bars(&mut self, addr: u64, bytelen: u32) -> bool {
        let mut ok_to_access = false;
        let mut buf = [0 as PktData; 4];
        let bar_off = c::CFG_BAR_HDR_OFFSET as u32;
        let loc64 = c::CFG_BAR_LOCATABLE_64_BIT as u32;
        let word = |b: &[PktData; 4]| -> u64 {
            u64::from(b[0]) | (u64::from(b[1]) << 8) | (u64::from(b[2]) << 16) | (u64::from(b[3]) << 24)
        };
        let hiword = |b: &[PktData; 4]| -> u64 {
            (u64::from(b[0]) << 32) | (u64::from(b[1]) << 40) | (u64::from(b[2]) << 48) | (u64::from(b[3]) << 56)
        };

        // Go through all six BARs
        let mut idx: u32 = 0;
        while idx < 6 {
            let cur = idx;
            idx += 1;
            let mut bar: u64;
            let mut barmask: u64;
            let locatable: u32;

            // Read the first word of the BAR. Returns true if a config space configured.
            if self.read_config_space_buf_chk(bar_off + 4 * cur, &mut buf, 4, false) {
                locatable = (u32::from(buf[0]) >> 1) & 0x3;

                // Set BAR lower address bits and mask lower type/locatable and prefetchable bits
                bar = word(&buf) & 0xffff_ffff_ffff_fff0;

                if locatable == loc64 {
                    // Read the upper BAR bits and OR into BAR value.
                    self.read_config_space_buf_chk(bar_off + 4 + 4 * cur, &mut buf, 4, false);
                    bar |= hiword(&buf);
                }
            } else {
                // If no config space configured, always allow access
                ok_to_access = true;
                break;
            }

            // Read the first word of the BAR mask. Returns true if a config space mask configured.
            if self.read_config_space_mask_buf_chk(bar_off + 4 * cur, &mut buf, 4, false) {
                barmask = word(&buf);

                if locatable == loc64 {
                    self.read_config_space_mask_buf_chk(bar_off + 4 + 4 * cur, &mut buf, 4, false);
                    barmask |= hiword(&buf);

                    // Skip over upper bits of 64-bit BAR
                    idx += 1;
                }
            } else {
                // If no config space masks configured, always allow access
                ok_to_access = true;
                break;
            }

            // An all-ones mask marks the BAR as UNIMPLEMENTED: skip such BARs. (A genuine full-size 4GB/2^64 BAR window is
            // not representable.)
            if barmask == 0xffff_ffff || barmask == 0xffff_ffff_ffff_ffff {
                continue;
            }

            // Calculate the length from the mask bits (never wraps: all-ones masks were skipped above).
            let length = barmask.wrapping_add(1);

            // Calculate end address of burst
            let endaddr = addr.wrapping_add(u64::from(bytelen));

            // Check if all addresses are within the BAR's range. endaddr is the EXCLUSIVE end of the burst, so a burst that
            // exactly fills the BAR window is valid.
            if addr >= bar
                && addr < bar.wrapping_add(length)
                && endaddr > bar
                && endaddr <= bar.wrapping_add(length)
            {
                ok_to_access = true;
                break;
            }
        }

        if !ok_to_access {
            // Log the rejection: a silently-dropped write surfaces later as a baffling uninitialised-RAM read error.
            vprint!(
                "checkBars: {}***Warning --- access 0x{:x}..0x{:x} ({} bytes) outside all configured BAR windows at node {}; dropped{}\n",
                self.fmterrstr(),
                addr,
                addr.wrapping_add(u64::from(bytelen)).wrapping_sub(1),
                bytelen,
                self.thisnode,
                self.fmtnormstr()
            );
        }

        ok_to_access
    }

    // C: pcie_utils.c:PcieSendErrMsg
    /// Autonomous error signaling (spec 6.2, Tables 6-3/6-4/6-5, pp.686-690): when enabled the detecting agent sends an ERR_*
    /// message routed to the Root Complex. The message is QUEUED, never sent directly (the receive path runs inside
    /// SendPacket's drain). RID: the node's captured completer ID if a config write has set it, else the node number.
    pub fn pcie_send_err_msg(&mut self, code: i32, reason: &str) {
        if self.usrconf.err_sig_enable != 0 {
            let rid: u32 = if self.cpl_id != 0 { self.cpl_id as u32 } else { self.thisnode as u32 };

            vprint!(
                "PcieSendErrMsg: Info --- sending {} ({}) from node {}\n",
                if code == c::MSG_ERR_COR as i32 {
                    "ERR_COR"
                } else if code == c::MSG_ERR_NONFATAL as i32 {
                    "ERR_NONFATAL"
                } else {
                    "ERR_FATAL"
                },
                reason,
                self.thisnode
            );

            self.message_q(code, &[], 0, 0, rid);
        }
    }

    // C: pcie_utils.c:FlitLcrcOk
    /// Non-destructively test whether a packet's LCRC validates (used to decide whether a received frame really was
    /// flit-framed). Works on a scratch copy because `calc_lcrc` writes the recomputed CRC into the buffer it is given.
    pub(crate) fn flit_lcrc_ok(&mut self, pkt: &mut [PktData]) -> i32 {
        // Locate the LCRC exactly the way CalcLcrc() will: scan LINEARLY for the frame's PKT_TERMINATION and take the 4 bytes
        // ahead of the lookahead stop.
        let lcrc_pos;
        {
            let mut term = DLLP_SEQ_OFFSET;
            while term < MAX_RX_PKT_SIZE && at(pkt, term) != PKT_TERM {
                term += 1;
            }
            if term >= MAX_RX_PKT_SIZE || (term as i64 - LCRC_TERMINATION_LOOKAHEAD as i64) < (DLLP_SEQ_OFFSET + 4) as i64 {
                return 0; // no TERM, or frame too short to hold an LCRC
            }
            lcrc_pos = term - LCRC_TERMINATION_LOOKAHEAD; // where CalcLcrc will write
        }

        let span = lcrc_pos + LCRC_TERMINATION_LOOKAHEAD + 1; // through the TERM
        let mut scratch: Vec<PktData> = (0..span).map(|i| at(pkt, i)).collect();

        self.calc_lcrc(&mut scratch); // recomputes and writes at lcrc_pos..+3

        for i in 0..4 {
            if scratch[lcrc_pos + i] != at(pkt, lcrc_pos + i) {
                return 0;
            }
        }

        1
    }

    // C: pcie_utils.c:StripFlitFec
    /// Gen6 flit-mode RX: when an incoming TLP carries `FEC_BYTES` of Reed-Solomon parity per flit between the LCRC and END,
    /// locate the flit via END, `fec_decode` each flit to correct in-capacity byte errors in place, then strip the parity so
    /// the rest of `process_input` sees the exact pre-FEC layout. Uncorrectable corruption falls through to the normal LCRC
    /// path (NAK -> replay). A frame that already validates is never stripped. Returns the number of symbols corrected, 0 when
    /// nothing was done, or -1 for a malformed/truncated flit.
    pub(crate) fn strip_flit_fec(&mut self, pkt: &mut [PktData]) -> i32 {
        let mut total = 0;
        let mut flit = [0u8; FLIT_SIZE];
        let fec_bytes = FEC_BYTES as usize;
        let flit_size = FLIT_SIZE;
        let flit_data_bytes = FLIT_DATA_BYTES as usize;
        let end = END as PktData;
        let edb = EDB as PktData;

        // Whether a frame is flit-framed is a property of the SENDER. If the frame already validates as-is it is NOT
        // flit-framed, whatever this node's own config says: never run a destructive strip on a good packet.
        if self.flit_lcrc_ok(pkt) != 0 {
            return 0;
        }

        // Locate END. Stop at ANY frame terminator (END, EDB or PKT_TERMINATION) so the scan never leaves the RX allocation.
        // EDB/TERM-terminated frames are not flit-processed: a nullified TLP is cancelled by the normal path.
        let mut epos = DLLP_SEQ_OFFSET;
        while epos < MAX_RX_PKT_SIZE && at(pkt, epos) != end && at(pkt, epos) != edb && at(pkt, epos) != PKT_TERM {
            epos += 1;
        }
        if epos >= MAX_RX_PKT_SIZE || at(pkt, epos) != end {
            return 0; // EDB / bare TERM / none: leave as-is
        }
        if epos < DLLP_SEQ_OFFSET + fec_bytes {
            return 0; // too short to carry a FEC block
        }

        // The wire carries n bytes of striped flits: FLIT_SIZE each (FLIT_DATA_BYTES of data + FEC_BYTES parity), with a
        // possibly-short final flit, so the flit count is ceil(n / FLIT_SIZE).
        let n = epos - DLLP_SEQ_OFFSET;
        let nchunks = n.div_ceil(flit_size);

        // Snapshot before modifying: strip, then VERIFY; if the frame was not flit-framed by the peer, roll back and hand the
        // untouched frame to the normal path.
        let snaplen = (epos + 2).min(MAX_RX_PKT_SIZE);
        let snapshot: Vec<PktData> = (0..snaplen).map(|i| at(pkt, i)).collect();

        // Decode each flit and COMPACT the data down over the parity. The destination always trails the source, so a forward
        // walk is safe in place.
        let mut dstoff = 0usize;
        for ch in 0..nchunks {
            let srcoff = ch * flit_size;
            let avail = n as i64 - srcoff as i64; // bytes left, parity included
            let chunk = if avail >= flit_size as i64 { flit_data_bytes as i64 } else { avail - fec_bytes as i64 };

            if chunk <= 0 {
                return -1; // malformed / truncated flit
            }
            let chunk = chunk as usize;

            for (i, f) in flit.iter_mut().enumerate().take(chunk + fec_bytes) {
                *f = (at(pkt, DLLP_SEQ_OFFSET + srcoff + i) & 0xff) as u8;
            }

            let mut corrected = 0;
            fec_decode(&mut flit, (chunk + fec_bytes) as i32, Some(&mut corrected));
            total += corrected;

            for (i, f) in flit.iter().enumerate().take(chunk) {
                pkt[DLLP_SEQ_OFFSET + dstoff + i] = PktData::from(*f);
            }
            dstoff += chunk;
        }

        // Re-terminate after the compacted data, restoring the exact pre-FEC layout.
        pkt[DLLP_SEQ_OFFSET + dstoff] = end;
        pkt[DLLP_SEQ_OFFSET + dstoff + 1] = PKT_TERM;

        // Decide keep-vs-rollback GEOMETRICALLY: a genuine flit frame destripes to exactly the length its header implies (its
        // LCRC position, 4 bytes before the new END, equals the header-derived lcrc_offset); a bogus destripe comes out short.
        // An uncorrectable real flit frame is KEPT stripped so the normal LCRC path sees the corrupt LCRC and drives NAK.
        {
            let type_b = u32::from(at(pkt, TLP_TYPE_BYTE_OFFSET));
            let has_data = type_b & TL_TYPE_WRITE != 0;
            let hdr_off = 15
                + 4 * ((if has_data { get_tlp_length(pkt) } else { 0 }) + tlp_has_digest(pkt) + tlp_hdr_4dw(pkt)) as i64;

            // Stripped frame's LCRC sits 4 bytes before the new END.
            let scan_off = (DLLP_SEQ_OFFSET + dstoff) as i64 - 4;

            if scan_off != hdr_off {
                let k = snaplen.min(pkt.len());
                pkt[..k].copy_from_slice(&snapshot[..k]);
                return 0;
            }
        }

        total
    }

    // C: pcie_utils.c:ProcessInput
    /// Called for every DLLP or TLP seen at the input link: processes Acks/Naks and flow control DLLPs, the receiver sequence
    /// checks, local memory reads and writes (generating completions), config accesses (endpoints), and passes returned
    /// completions and unsupported packets to the user callback.
    pub(crate) fn process_input(&mut self, pkt: PktId, edb: i32) {
        // Set an optimistic packet status
        let mut status = c::PKT_STATUS_GOOD as i32;

        // DLLP
        if self.pkts[pkt].seq == DLLP_SEQ_ID {
            // (a runt DLLP made the C read and write past its allocation; keep the CRC slots addressable)
            if self.pkts[pkt].data.len() < DLLP_CRC_OFFSET + 2 {
                self.pkts[pkt].data.resize(DLLP_CRC_OFFSET + 2, PKT_TERM);
            }

            // Check if CRC good
            let crc0 = self.pkts[pkt].data[5];
            let crc1 = self.pkts[pkt].data[6];
            {
                let mut d = std::mem::take(&mut self.pkts[pkt].data);
                self.calc_dllp_crc(&mut d);
                self.pkts[pkt].data = d;
            }

            let gotcrc = ((u32::from(crc0) << 8) | u32::from(crc1)) as PktData;
            let d = &self.pkts[pkt].data;
            let expcrc = ((u32::from(d[5]) << 8) | u32::from(d[6])) as PktData;

            self.disp_dll(pkt, true);

            // If good CRC ...
            if expcrc == gotcrc || self.usrconf.disable_crc_chk != 0 {
                let d = &self.pkts[pkt].data;
                let mut type_ = u32::from(at(d, 1));
                // C-BUG: "Mask VC bits for FC DLLPs" tests bits 3:2, not the VC bits 2:0.
                type_ &= if type_ & 0xc != 0 { 0xf8 } else { 0xff };
                let vc = (at(d, 1) & 0x7) as usize;
                let hdr_fc = get_hdr_fc(d);
                let data_fc = get_data_fc(d);
                let ack_field = ((i32::from(at(d, 3)) & 0xf) << 8) | (i32::from(at(d, 4)) & 0xff);

                match i64::from(type_) {
                    c::DL_ACK => {
                        if self.usrconf.disable_ack != 0 {
                            // C-BUG: with no callback registered the packet is never freed (leaks in the slab).
                            self.user_cb(pkt, status);
                        } else {
                            self.ack_pkt(ack_field);
                            self.pkts.take(pkt);
                        }
                    }
                    c::DL_NAK => {
                        if self.usrconf.disable_ack != 0 {
                            // C-BUG: leaks without a callback, as above.
                            self.user_cb(pkt, status);
                        } else {
                            self.nak_pkt(ack_field);
                            self.pkts.take(pkt);
                        }
                    }
                    c::DL_UPDATEFC_P | c::DL_UPDATEFC_NP | c::DL_UPDATEFC_CPL => {
                        self.fc_init_note_fi2_trigger(); // spec 3.4.1: UpdateFC while FI1 -> FI2
                        if self.usrconf.disable_fc != 0 {
                            // C-BUG: leaks without a callback, as above.
                            self.user_cb(pkt, status);
                        } else {
                            let t = match i64::from(type_) {
                                c::DL_UPDATEFC_P => FC_POST,
                                c::DL_UPDATEFC_NP => FC_NONPOST,
                                _ => FC_CMPL,
                            };
                            // (a VC other than 0 indexed past the C's one-VC arrays; here it panics)
                            let cur = self.flwcntl.flow_cntl_data_credits[vc][t];
                            let v = self.calc_new_rx_credits(data_fc, cur, c::DL_MAX_DATAFC as u32, c::FC_DATA_CHK as i32);
                            if self.port.stopped() {
                                return;
                            }
                            self.flwcntl.flow_cntl_data_credits[vc][t] = v;
                            let cur = self.flwcntl.flow_cntl_hdr_credits[vc][t];
                            let v = self.calc_new_rx_credits(hdr_fc, cur, c::DL_MAX_HDRFC as u32, c::FC_HDR_CHK as i32);
                            if self.port.stopped() {
                                return;
                            }
                            self.flwcntl.flow_cntl_hdr_credits[vc][t] = v;
                            self.pkts.take(pkt);
                        }
                    }
                    c::DL_INITFC1_P | c::DL_INITFC2_P | c::DL_INITFC1_NP | c::DL_INITFC2_NP | c::DL_INITFC1_CPL
                    | c::DL_INITFC2_CPL => {
                        if self.usrconf.disable_fc != 0 {
                            // C-BUG: leaks without a callback, as above.
                            self.user_cb(pkt, status);
                        } else {
                            self.rx_fc_init(type_ as i32, hdr_fc as i32, data_fc as i32);
                            self.pkts.take(pkt);
                        }
                    }
                    _ => {
                        // Return unsupported packet to user process, if one registered. Otherwise discard.
                        if !self.user_cb(pkt, status) {
                            // When processing internally, flag that DLLP is unsupported
                            status = c::PKT_STATUS_UNSUPPORTED as i32;
                            let _ = status;
                            self.pkts.take(pkt);
                        }
                    }
                }
            } else {
                // Bad CRC
                status = c::PKT_STATUS_BAD_DLLP_CRC as i32;

                // Bad DLLP (spec 3.6.2.1 p.296: "a corrupt received DLLP is discarded... a reported error"): correctable ->
                // ERR_COR.
                self.pcie_send_err_msg(c::MSG_ERR_COR as i32, "bad DLLP CRC");

                // Return bad packet to user process, if one registered. Otherwise discard.
                // C-BUG: "otherwise discard" is not done: without a callback the packet leaks.
                self.user_cb(pkt, status);
            }
            return;
        }

        // ---- TLP

        // Gen6 flit-mode RX: FEC-correct + strip the on-wire parity before any LCRC/header processing.
        let fec_corrected = {
            let mut d = std::mem::take(&mut self.pkts[pkt].data);
            let r = self.strip_flit_fec(&mut d);
            self.pkts[pkt].data = d;
            r
        };
        if fec_corrected > 0 {
            vprint!("ProcessInput: Info --- flit FEC corrected {} byte(s) at node {}\n", fec_corrected, self.thisnode);
        }

        // TLP Prefix handling (spec 2.2.10.1, p.199): skips 1DW prefixes to the underlying header and flags the two Malformed
        // rules. Inert for prefix-free traffic (Fmt != 100b).
        {
            let mut npfx = 0;
            let d = &mut self.pkts[pkt].data;
            // (C passed MAX_RAW_PKT_SIZE - TLP_TYPE_BYTE_OFFSET readable elements, past the received frame's allocation: the
            // shift is bounded to the frame here; a runt frame with no room for a header is left to the length check below)
            let malformed = if d.len() >= TLP_TYPE_BYTE_OFFSET + 4 {
                let hdr = &mut d[TLP_TYPE_BYTE_OFFSET..];
                let n = hdr.len() as i32;
                tlp_prefix_skip(hdr, n, Some(&mut npfx))
            } else {
                0
            };
            if malformed != 0 {
                vprint!(
                    "ProcessInput: {}***Error --- Malformed TLP (TLP Prefix rule, spec 2.2.10.1) at node {}; discarding + reporting{}\n",
                    self.fmterrstr(),
                    self.thisnode,
                    self.fmtnormstr()
                );
                self.pcie_send_err_msg(c::MSG_ERR_NONFATAL as i32, "Malformed TLP (TLP Prefix)");
                self.pkts.take(pkt);
                return; // discard, NO completion (spec: reported error, not UR)
            }
        }

        // Pass-through (tl.rs): snapshot the received frame (after FEC strip and prefix skip, before the CRC recomputation
        // overwrites its LCRC/ECRC) for delivery to the TL callback. Off by default: nothing changes.
        let tl_pass = self.usrconf.tl_passthrough != 0;
        let tl_raw: Option<Vec<PktData>> = if tl_pass { Some(self.pkts[pkt].data.clone()) } else { None };

        let d = &self.pkts[pkt].data;
        let type_ = u32::from(at(d, TLP_TYPE_BYTE_OFFSET));
        let payload_length = get_tlp_length(d);

        let has_data = type_ & TL_TYPE_WRITE != 0;
        let ecrc_present = tlp_has_digest(d) != 0;
        let gen_cmpl_ecrc = ecrc_present && self.usrconf.disable_ecrc_cmpl == 0;

        // Check LCRC
        let lcrc_offset: u32 = 15
            + 4 * ((if has_data { get_tlp_length(d) } else { 0 }) + (if ecrc_present { 1 } else { 0 }) + tlp_hdr_4dw(d));

        // LENGTH-FIELD integrity: lcrc_offset is derived from the header, but CalcLcrc() writes the recomputed CRC at the
        // position implied by the frame's actual terminator. If the header LENGTH was corrupted in flight the two diverge and
        // the compare below would silently ACCEPT the corrupt TLP. Detect the divergence and treat it as an LCRC failure.
        {
            let mut term = DLLP_SEQ_OFFSET;
            while term < MAX_RX_PKT_SIZE && at(d, term) != PKT_TERM {
                term += 1; // linear: never reads past the TERM
            }
            let frame_lcrc = term as i32 - LCRC_TERMINATION_LOOKAHEAD as i32;
            if term >= MAX_RX_PKT_SIZE || frame_lcrc as u32 != lcrc_offset {
                vprint!(
                    "ProcessInput: Info --- {}Tlp header/frame length mismatch (hdr LCRC@{}, frame LCRC@{}){}. Sending NAK from node {}\n",
                    self.fmterrstr(),
                    lcrc_offset,
                    frame_lcrc,
                    self.fmtnormstr(),
                    self.thisnode
                );
                if self.usrconf.disable_ack == 0 && self.rx_nak_scheduled == 0 {
                    let f = self.rx_nak_field();
                    self.send_nak(f); // spec: last-good, never the corrupt TLP's field
                    self.rx_nak_scheduled = 1; // discard until the replay arrives
                }
                status |= c::PKT_STATUS_BAD_LCRC as i32;

                // Bad TLP, Receiver (spec Table 6-4 p.686): correctable -> ERR_COR.
                self.pcie_send_err_msg(c::MSG_ERR_COR as i32, "Bad TLP (header/frame length mismatch)");

                self.deliver_tlp(pkt, status, &tl_raw);
                return;
            }
        }

        let lo = lcrc_offset as usize;
        let crc: [PktData; 4] = std::array::from_fn(|i| self.pkts[pkt].data[lo + i]);
        self.calc_lcrc_pkt(pkt);

        let mut ecrc = [0 as PktData; 4];
        let mut eo = 0usize;
        if ecrc_present {
            eo = lo - 4;
            ecrc = std::array::from_fn(|i| self.pkts[pkt].data[eo + i]);
            let mut d = std::mem::take(&mut self.pkts[pkt].data);
            self.calc_ecrc(&mut d);
            self.pkts[pkt].data = d;
        }

        self.disp_tl(pkt, true);

        let pseq = self.pkts[pkt].seq;

        // Bad CRC
        let lcrc_now: [PktData; 4] = std::array::from_fn(|i| self.pkts[pkt].data[lo + i]);
        if self.usrconf.disable_crc_chk == 0 && crc != lcrc_now {
            // Check to see if it isn't a discarded TLP, and NAK if not.
            if edb != 0 && (0..4).all(|i| (!u32::from(crc[i]) & 0xff) == u32::from(lcrc_now[i])) {
                status |= c::PKT_STATUS_NULLIFIED as i32;
                // The TX-side injector consumes a sequence number for the nullified TLP (documented deviation from spec
                // p.293). Advance NEXT_RCV_SEQ to match, or the next good TLP looks like a gap and draws a spurious Nak.
                if self.rx_next_seq >= 0 && pseq == self.rx_next_seq {
                    self.rx_next_seq = (pseq + 1) & SEQ_MASK;
                }
            } else {
                vprint!(
                    "ProcessInput: Info --- {}Tlp LCRC failure{}. Sending NAK from node {}\n",
                    self.fmterrstr(),
                    self.fmtnormstr(),
                    self.thisnode
                );
                if self.usrconf.disable_ack == 0 && self.rx_nak_scheduled == 0 {
                    let f = self.rx_nak_field();
                    self.send_nak(f); // spec: last-good, never the corrupt TLP's field
                    self.rx_nak_scheduled = 1; // discard until the replay arrives
                }
                status |= c::PKT_STATUS_BAD_LCRC as i32;

                // Bad TLP, Receiver (spec Table 6-4 p.686): correctable -> ERR_COR.
                self.pcie_send_err_msg(c::MSG_ERR_COR as i32, "Bad TLP (LCRC failure)");
            }

            // Return bad packet data to user process, if registered. Otherwise discard
            self.deliver_tlp(pkt, status, &tl_raw);
            return;
        }

        // Check ECRC, if present
        if self.usrconf.disable_crc_chk == 0
            && ecrc_present
            && (0..4).any(|i| ecrc[i] != self.pkts[pkt].data[eo + i])
        {
            vprint!(
                "ProcessInput: Info --- {}Tlp ECRC failure at node {}{}\n",
                self.fmterrstr(),
                self.thisnode,
                self.fmtnormstr()
            );
            status |= c::PKT_STATUS_BAD_ECRC as i32;

            // ECRC Check Failed, Receiver (spec Table 6-5 p.687): uncorrectable non-fatal -> ERR_NONFATAL.
            self.pcie_send_err_msg(c::MSG_ERR_NONFATAL as i32, "ECRC check failed");
            // ECRC is END-TO-END: at the DL level this TLP was accepted (good LCRC), so NEXT_RCV_SEQ must advance.
            if self.rx_next_seq >= 0 && pseq == self.rx_next_seq {
                self.rx_next_seq = (pseq + 1) & SEQ_MASK;
            }
            self.deliver_tlp(pkt, status, &tl_raw);
            return;
        }

        // Receiver sequence check (spec 3.6.3.1, NEXT_RCV_SEQ). Without this, a replayed-but-already-delivered TLP was
        // APPLIED TWICE, and after a Nak the receiver kept processing subsequent TLPs.
        if self.rx_next_seq < 0 {
            self.rx_next_seq = pseq & SEQ_MASK; // sync on first good TLP
        }

        if pseq != self.rx_next_seq {
            // Spec p.301: duplicate iff (NEXT_RCV_SEQ - seq) mod 4096 <= 2048
            if ((self.rx_next_seq.wrapping_sub(pseq) & SEQ_MASK) - 1) < 2048 {
                // DUPLICATE (e.g. our Ack was lost and the peer replayed): re-Ack so the peer's retry queue drains, but do
                // NOT deliver.
                vprint!(
                    "ProcessInput: Info --- duplicate TLP seq {} (expected {}) re-Acked and discarded at node {}\n",
                    pseq,
                    self.rx_next_seq,
                    self.thisnode
                );
                if self.usrconf.disable_ack == 0 {
                    // Spec p.304: Acks always carry NEXT_RCV_SEQ-1, not the duplicate's own (older) seq.
                    let f = self.rx_nak_field();
                    self.send_ack(f);
                }
            } else {
                // GAP / out-of-order: Nak once (NAK_SCHEDULED suppresses repeats), then discard everything until the replay
                // arrives.
                if self.rx_nak_scheduled == 0 {
                    vprint!(
                        "ProcessInput: Info --- out-of-order TLP seq {} (expected {}): Nak + discard at node {}\n",
                        pseq,
                        self.rx_next_seq,
                        self.thisnode
                    );
                    if self.usrconf.disable_ack == 0 {
                        let f = self.rx_nak_field();
                        self.send_nak(f); // spec: last-good
                    }
                    self.rx_nak_scheduled = 1;
                }
            }
            self.pkts.take(pkt);
            return;
        }

        // TC echo (spec 2.2.9): a Completion inherits the Traffic Class of the associated Request.
        self.completion_tc = ((i32::from(at(&self.pkts[pkt].data, 4))) >> 4) & 0x7;

        // In-sequence: accept, advance NEXT_RCV_SEQ, clear NAK_SCHEDULED.
        self.fc_init_note_fi2_trigger(); // spec 3.4.1: TLP while FI1 -> FI2
        self.rx_next_seq = (pseq + 1) & SEQ_MASK;
        self.rx_nak_scheduled = 0;

        // Good CRC, so send an Ack
        if self.usrconf.disable_ack == 0 {
            self.send_ack(pseq);
        }

        let tl_mwr32 = c::TL_MWR32 as u32;
        let tl_mwr64 = c::TL_MWR64 as u32;

        // Poisoned TLP (EP=1): per spec 2.7.2 the receiver must not consume the poisoned payload. Flag it, skip the memory
        // update, and hand it to the user callback with the status set.
        if (u32::from(at(&self.pkts[pkt].data, TLP_EP_BYTE_OFFSET)) & TLP_EP_BYTE_MASK) != 0
            && (type_ == tl_mwr32 || type_ == tl_mwr64)
        {
            vprint!(
                "ProcessInput: Info --- Poisoned TLP (EP=1) received at node {}; payload NOT written\n",
                self.thisnode
            );
            status |= c::PKT_STATUS_POISONED as i32;

            // Poisoned TLP Received, Receiver (spec Table 6-5 p.687): uncorrectable non-fatal -> ERR_NONFATAL.
            self.pcie_send_err_msg(c::MSG_ERR_NONFATAL as i32, "Poisoned TLP received");
            self.deliver_tlp(pkt, status, &tl_raw);
            return;
        }

        let is = |v: i64| type_ == v as u32;

        if self.usrconf.disable_mem == 0 && !tl_pass && (type_ == tl_mwr32 || type_ == tl_mwr64) {
            // If mem write: update memory
            let d = &self.pkts[pkt].data;
            let addr = if type_ == tl_mwr32 { tlp_addr32(d) } else { tlp_addr64(d) };
            let length = get_tlp_length(d);
            let data_off = if type_ == tl_mwr32 { TLP_DATA_OFFSET32 } else { TLP_DATA_OFFSET64 };

            // FLIT-STREAM WIRE CARRIER (FLIT_PROGRAM.md P3/P4). A Memory Write to FLIT_CARRIER_ADDR does not touch RAM: its
            // 256-byte payload is one flit. Feed it to the deframer (ECC-correct then CRC-check), then deliver every
            // fully-reassembled TLP to the flit callback.
            if self.usrconf.flit_stream_enable != 0
                && addr == c::FLIT_CARRIER_ADDR as u64
                && length.wrapping_mul(4) == FLIT_SIZE as u32
            {
                self.process_flit_carrier(pkt, data_off);
                return;
            }

            // Check if address is ok to to use
            if self.check_bars(addr, length.wrapping_mul(4)) {
                let d = &self.pkts[pkt].data;
                let pdata = tail(d, data_off);
                let fbe = get_tlp_fbe(d);
                let lbe = get_tlp_lbe(d);
                self.write_ram_byte_block(addr, &pdata, fbe as i32, lbe as i32, length.wrapping_mul(4) as i32);
            }

            self.pkts.take(pkt);
        } else if self.usrconf.disable_mem == 0
            && !tl_pass
            && (is(c::TL_MRD32) || is(c::TL_MRD64) || is(c::TL_MRDLCK32) || is(c::TL_MRDLCK64))
        {
            // If mem read: construct completion and add to queue
            let is_locked = is(c::TL_MRDLCK32) || is(c::TL_MRDLCK64);
            let d = &self.pkts[pkt].data;
            let addr = if is(c::TL_MRD32) || is(c::TL_MRDLCK32) { tlp_addr32(d) } else { tlp_addr64(d) };

            let length = get_tlp_length(d);
            let fbe = get_tlp_fbe(d);
            let lbe = get_tlp_lbe(d);
            let rid = get_tlp_rid(d);
            let cid = self.cpl_id as u32;
            let tag = get_tlp_tag(d);
            let delay = self.usrconf.completion_rate != 0;
            let mut buff = vec![0 as PktData; MAX_BYTE_BLOCK];

            // Check address is good for an access
            if self.check_bars(addr, length.wrapping_mul(4)) {
                if self.read_ram_byte_block(addr, &mut buff, length.wrapping_mul(4) as i32) != 0 {
                    vprint!(
                        "ProcessInput: {}***Error --- ReadRamByteBlock for address {:x} returned bad status at node {}{}\n",
                        self.fmterrstr(),
                        addr,
                        self.thisnode,
                        self.fmtnormstr()
                    );
                    self.port.stop(PVH_FATAL);
                    return;
                }

                let rlen = if length != 0 { length as i32 } else { (c::MAX_PAYLOAD_BYTES / 4) as i32 };
                self.part_completion_lock_delay_q(
                    addr,
                    &buff,
                    c::CPL_SUCCESS as i32,
                    fbe as i32,
                    lbe as i32,
                    rlen,
                    rlen,
                    tag as i32,
                    cid,
                    rid,
                    is_locked,
                    gen_cmpl_ecrc,
                    delay,
                );
            } else {
                self.part_completion_lock_delay_q(
                    0,
                    &[],
                    c::CPL_UNSUPPORTED as i32,
                    0x0,
                    0x0,
                    0,
                    0,
                    tag as i32,
                    cid,
                    rid,
                    is_locked,
                    gen_cmpl_ecrc,
                    delay,
                );
            }

            self.pkts.take(pkt);
        } else if is(c::TL_CPLD) || is(c::TL_CPL) || is(c::TL_CPLLK) || is(c::TL_CPLDLK) {
            // If Completion TLP...
            let d = &self.pkts[pkt].data;
            let byte_count = ((u32::from(at(d, 9)) & 0xf) << 8) | (u32::from(at(d, 10)) & BYTE_MASK);
            let length = get_tlp_length(d);
            let cto_tag = (at(d, 13) & 0xff) as u8; // the Requester's Tag of the Completion (Completion Timeout observer)

            // Completion Status inspection (spec 2.3.2 p.220).
            {
                let cpl_status = ((i32::from(at(d, 9))) & 0xe0) >> 5;
                let cpl_tag = (i32::from(at(d, 13))) & 0xff; // offset 13, NOT TLP_TAG_OFFSET

                // Unexpected Completion: "The agent receiving an Unexpected Completion must discard the Completion. An
                // Unexpected Completion is a reported error associated with the Receiving Port." Gated by CplStatusCheck.
                if self.usrconf.cpl_status_check != 0 && self.outstanding_tags[cpl_tag as usize] == 0 {
                    vprint!(
                        "ProcessInput: {}***Error --- Unexpected Completion (tag {} has no outstanding Request) at node {}; discarding (spec 2.3.2 p.220){}\n",
                        self.fmterrstr(),
                        cpl_tag,
                        self.thisnode,
                        self.fmtnormstr()
                    );

                    status |= c::PKT_STATUS_UNEXPECTED_CPL as i32;
                    self.pcie_send_err_msg(c::MSG_ERR_NONFATAL as i32, "Unexpected Completion");

                    self.deliver_tlp(pkt, status, &tl_raw);
                    return; // discarded: does NOT count toward CompletionEvent
                }

                if self.usrconf.cpl_status_check != 0 {
                    self.outstanding_tags[cpl_tag as usize] = 0;
                }

                // The status-derived flags are gated by CplStatusCheck (DEFAULT OFF): enabling them by default changes the
                // status bits every existing consumer sees (the Gen1 sim's 20 UR completions), so the spec-correct behaviour
                // is opt-in.
                if self.usrconf.cpl_status_check == 0 {
                    // status bits left untouched: legacy behaviour
                } else if cpl_status == c::CPL_CRS as i32 {
                    // "Receipt by the Requester of a Completion with RRS Completion Status terminates the Configuration
                    // Request."
                    self.rrs_seen = self.rrs_seen.wrapping_add(1);
                    status |= c::PKT_STATUS_CPL_RRS as i32;

                    vprint!(
                        "ProcessInput: Info --- Completion with Request Retry Status (RRS #{}, tag {}) at node {}\n",
                        self.rrs_seen,
                        cpl_tag,
                        self.thisnode
                    );

                    // Configuration RRS Software Visibility (spec 2.3.2 p.220). NOT MODELLED: automatic re-issue of the
                    // Configuration Request.
                    if self.usrconf.rrs_sw_visibility != 0 {
                        vprint!(
                            "ProcessInput: Info --- RRS Software Visibility: synthesising Vendor ID 0x{:04x} at node {}\n",
                            c::RRS_SW_VISIBLE_VENDOR_ID,
                            self.thisnode
                        );
                    }
                } else if cpl_status != c::CPL_SUCCESS as i32 {
                    // Completions with a status other than Successful or RRS must cause the Requester to free completion
                    // buffer space and other resources associated with the Request.
                    status |= c::PKT_STATUS_CPL_ERROR as i32;

                    vprint!(
                        "ProcessInput: Info --- Completion with non-Successful status {} (tag {}) at node {} (spec 2.3.2 p.220)\n",
                        cpl_status,
                        cpl_tag,
                        self.thisnode
                    );
                }
            }

            // Return read data to user process, if registered. Otherwise discard
            self.deliver_tlp(pkt, status, &tl_raw);

            // If a last completion increment the completion event counter
            if is(c::TL_CPL) || is(c::TL_CPLLK) || length.wrapping_mul(4) >= byte_count {
                self.completion_event = self.completion_event.wrapping_add(1);
                self.cto_complete(cto_tag);
            }
        } else if (self.usrconf.disable_mem == 0 || tl_pass) && self.endpoint != 0 && (is(c::TL_CFGWR0) || is(c::TL_CFGRD0)) {
            // Config reads and writes (for Endpoints only)
            let d = &self.pkts[pkt].data;
            // (C shifts the promoted int: a top byte >= 0x80 sign-extends into the 64-bit address)
            let sx = |v: PktData, s: u32| -> u64 { ((i32::from(v)).wrapping_shl(s)) as i64 as u64 };
            let addr = sx(at(d, TLP_ADDR_OFFSET), 24)
                | sx(at(d, TLP_ADDR_OFFSET + 1), 16)
                | sx(at(d, TLP_ADDR_OFFSET + 2), 8)
                | sx(at(d, TLP_ADDR_OFFSET + 3), 0);

            let pdata = tail(d, TLP_DATA_OFFSET32);
            let fbe = get_tlp_fbe(d);
            let rid = get_tlp_rid(d);
            let cid = self.cpl_id as u32;
            let tag = get_tlp_tag(d);
            let delay = self.usrconf.completion_rate != 0;
            let mut buff = vec![0 as PktData; MAX_BYTE_BLOCK];

            // Request Retry Status (spec 2.3.1 p.214): a device may 'hold off' initial configuration via RRS. RRS is legal
            // ONLY for Configuration Requests. 0 = disabled (default).
            if self.usrconf.crs_window_cycles > 0 && self.get_cycle_count() < self.crs_window_end {
                vprint!(
                    "ProcessInput: Info --- Config Request during self-init window: completing with RRS (spec 2.3.1) at node {}\n",
                    self.thisnode
                );

                // RRS carries no data, for reads or writes alike.
                self.part_completion_delay_q(
                    0,
                    &[],
                    c::CPL_CRS as i32,
                    0x0,
                    0x0,
                    0,
                    0,
                    tag as i32,
                    cid,
                    rid,
                    gen_cmpl_ecrc,
                    delay,
                );

                self.pkts.take(pkt);
                return;
            }

            if is(c::TL_CFGRD0) {
                // Read a word (4 bytes) from the config space and put in buffer
                self.read_config_space_buf((addr & 0xfff) as u32, &mut buff, 4);

                self.part_completion_delay_q(
                    0,
                    &buff,
                    c::CPL_SUCCESS as i32,
                    0xf,
                    0x0,
                    1,
                    1,
                    tag as i32,
                    cid,
                    rid,
                    gen_cmpl_ecrc,
                    delay,
                );
            } else {
                // The device completer ID is always updated on config writes
                let d = &self.pkts[pkt].data;
                self.cpl_id = (((i32::from(at(d, 11))) & 0xff) << 8) | ((i32::from(at(d, 12))) & 0xff);
                self.write_config_space_buf((addr & 0xfff) as u32, &pdata, fbe as i32, 0, 4, true);

                // C-BUG: the completion carries the completer ID captured BEFORE this write updated CplId.
                self.part_completion_delay_q(
                    0,
                    &buff,
                    c::CPL_SUCCESS as i32,
                    0xf,
                    0x0,
                    0,
                    0,
                    tag as i32,
                    cid,
                    rid,
                    gen_cmpl_ecrc,
                    delay,
                );
            }

            self.pkts.take(pkt);
        } else {
            // Messages, config accesses (not endpoint), memory accesses (if internal mem disabled), and IO accesses
            let d = &self.pkts[pkt].data;
            let rid = get_tlp_rid(d);
            let cid = self.cpl_id as u32;
            let tag = get_tlp_tag(d);
            let dl_route_mask = c::DL_ROUTE_MASK as u32;

            // Accesses, other than messages and memory write accesses, require a completion of some sort, unless
            // specifically disabled or internal memory disabled where all packets get sent to any registered user callback
            if self.usrconf.disable_ur_cpl == 0
                && self.usrconf.disable_mem == 0
                && !tl_pass
                && (type_ & dl_route_mask) != c::TL_MSG as u32
                && (type_ & dl_route_mask) != c::TL_MSGD as u32
                && !is(c::TL_MWR32)
                && !is(c::TL_MWR64)
                && !is(c::TL_MRD32)
                && !is(c::TL_MRD64)
                && !is(c::TL_MRDLCK32)
                && !is(c::TL_MRDLCK64)
            {
                let delay = self.usrconf.completion_rate != 0;
                self.part_completion_delay_q(
                    0,
                    &[],
                    c::CPL_UNSUPPORTED as i32,
                    0x0,
                    0x0,
                    0,
                    0,
                    tag as i32,
                    cid,
                    rid,
                    gen_cmpl_ecrc,
                    delay,
                );
            }

            // Return unsupported packet to user process, if one registered. Otherwise discard.
            self.deliver_tlp(pkt, status, &tl_raw);
        }

        // Update Rx flow control counts for received data
        if self.usrconf.disable_fc == 0 {
            self.process_rx_flow_control(type_ as i32, payload_length as i32);
        }
    }

    /// The flit-stream wire-carrier branch of `ProcessInput` (a Memory Write to `FLIT_CARRIER_ADDR` whose 256-byte payload is
    /// one flit). Frees the packet.
    fn process_flit_carrier(&mut self, pkt: PktId, data_off: usize) {
        let mut flit = [0u8; FLIT_SIZE];
        let mut tlp_out = vec![0u8; FLIT_RX_BUFBYTES];
        let mut tlp_len = 0i32;
        let mut crc_ok = 0;
        let mut corrected = 0;

        {
            let d = &self.pkts[pkt].data;
            for (k, f) in flit.iter_mut().enumerate() {
                *f = (at(d, data_off + k) & 0xff) as u8;
            }
        }

        // P5: decode the DLP bytes BEFORE deframing (the flit is valid past CRC/ECC). Track the flit sequence number and flag
        // any gap (the hook P6 replay builds on).
        {
            let mut fd = FlitDlp::default();
            let dlp: &[u8; 6] = flit[FLIT_OFF_DLP..FLIT_OFF_DLP + 6].try_into().expect("6 DLP bytes");
            flit_dlp_decode(dlp, &mut fd);

            // P6 retry (spec 4.2.3.4.2.1). Replay Command tells us what this flit is: an Ack purges our replay buffer; a Nak
            // replays from the peer's last-good seq; a Payload flit advances the RX seq and, on a gap, draws a Nak back to
            // the sender. All reverse sends are queued (safe from this RX drain).
            if fd.usage == DLP_USAGE_PAYLOAD {
                let expect: u32 = if self.rx_last_flit_seq < 0 {
                    fd.seq
                } else {
                    (self.rx_last_flit_seq as u32).wrapping_add(1) & DLP_SEQ_MASK
                };
                if fd.seq != expect && self.rx_last_flit_seq >= 0 {
                    // Gap. Send a Standard Nak ONCE per unmet expectation (RxNakPend latches the expected seq), then drop
                    // out-of-order flits silently until the replay delivers `expect` in order (no Nak storm).
                    if self.rx_nak_pend != expect as i32 {
                        vprint!(
                            "ProcessInput: {}***Warning --- flit seq gap at node {} (got {} expected {}); sending Nak{}\n",
                            self.fmterrstr(),
                            self.thisnode,
                            fd.seq,
                            expect,
                            self.fmtnormstr()
                        );
                        self.flit_stream_send_ack_nak_q(DLP_REPLAY_NAK_ALL, self.rx_last_flit_seq);
                        self.rx_nak_pend = expect as i32;

                        // P6 test hook: emit a DUPLICATE Nak for the same gap. A spec-conformant transmitter must ignore it
                        // (Nak Ignore Window) and replay ONCE.
                        if self.usrconf.flit_dup_nak != 0 {
                            self.usrconf.flit_dup_nak = 0;
                            vprint!(
                                "ProcessInput: Info --- sending DUPLICATE Nak (test) at node {}\n",
                                self.thisnode
                            );
                            self.flit_stream_send_ack_nak_q(DLP_REPLAY_NAK_ALL, self.rx_last_flit_seq);
                        }
                    }
                    self.pkts.take(pkt);
                    return;
                }
                self.rx_last_flit_seq = fd.seq as i32;
                self.rx_nak_pend = -1; // gap closed
                vprint!("---> FLITSEQ node {} Payload flit seq={}\n", self.thisnode, fd.seq);
                // Ack the good flit so the sender can free its buffer.
                self.flit_stream_send_ack_nak_q(DLP_REPLAY_ACK, fd.seq as i32);
            } else if fd.replay_cmd == DLP_REPLAY_ACK {
                self.flit_stream_ack_q(fd.seq as i32);
                self.pkts.take(pkt);
                return; // Ack flit carries no TLPs
            } else if fd.replay_cmd == DLP_REPLAY_NAK_ALL || fd.replay_cmd == DLP_REPLAY_NAK_ONE {
                // Nak Ignore Window (spec p.363). If a window is active and this Nak's last-good is at or before the one that
                // opened it, the receiver had not yet seen the earlier replay: ignore this duplicate rather than replay again.
                if self.nak_ignore_seq >= 0 && (fd.seq as i32) <= self.nak_win_last_good {
                    vprint!(
                        "---> FLITNAK node {} Nak (last-good {}) IGNORED (in Nak Ignore Window <= seq {})\n",
                        self.thisnode,
                        fd.seq,
                        self.nak_win_last_good
                    );
                } else {
                    vprint!(
                        "---> FLITNAK node {} received Nak (cmd {}) last-good seq={}; replaying\n",
                        self.thisnode,
                        fd.replay_cmd,
                        fd.seq
                    );
                    self.flit_stream_replay_from_q(fd.seq as i32);
                    // Open the window: cover every flit just replayed (up to NEXT_TX_FLIT_SEQ_NUM - 1).
                    self.nak_ignore_seq =
                        (self.next_tx_flit_seq.wrapping_add(DLP_SEQ_MOD).wrapping_sub(1) & DLP_SEQ_MASK) as i32;
                    self.nak_win_last_good = fd.seq as i32;
                }
                self.pkts.take(pkt);
                return; // Nak flit carries no TLPs
            } else if fd.dllp_is_optfc != 0 {
                // DLP-carried DLLP (P5): bit 31 selects Optimized_Update_FC (Table 4-18) vs Flit_Marker (Table 4-19).
                let mut ufc = FlitOptFc::default();
                let mut mk = FlitMarker::default();
                if flit_opt_fc_decode(fd.dllp, &mut ufc) != 0 {
                    vprint!(
                        "---> FLITUPDFC node {} Optimized_Update_FC VC={} NPRH={} PRH={} PRD={}\n",
                        self.thisnode,
                        ufc.vc,
                        ufc.nprh,
                        ufc.prh,
                        ufc.prd
                    );
                } else if flit_marker_decode(fd.dllp, &mut mk) != 0 {
                    vprint!(
                        "---> FLITMARK node {} Flit_Marker status={} ptm={}\n",
                        self.thisnode,
                        mk.flit_status,
                        mk.ptm
                    );
                }
                self.pkts.take(pkt);
                return;
            }
        }

        let rc = flit_stream_rx_push_flit(&mut self.flit_rx, &mut flit, Some(&mut corrected), Some(&mut crc_ok));
        if rc != 0 || crc_ok == 0 {
            vprint!(
                "ProcessInput: {}***Error --- flit carrier failed ECC/CRC (rc={} crc_ok={}) at node {}{}\n",
                self.fmterrstr(),
                rc,
                crc_ok,
                self.thisnode,
                self.fmtnormstr()
            );
        } else {
            // FlitStreamRxPop returns 0 on SUCCESS (a TLP was popped), 1 = need more flits, 2 = desync. Loop WHILE it
            // returns 0. The `guard` cap is defence-in-depth: a wire-path loop must never be trusted to terminate on its own.
            let mut guard = 0usize;
            while flit_stream_rx_pop(&mut self.flit_rx, Some(&mut tlp_out[..]), Some(&mut tlp_len)) == 0 {
                if let Some(mut cb) = self.vuser_flit_cb.take() {
                    cb(&tlp_out[..tlp_len.max(0) as usize]);
                    if self.vuser_flit_cb.is_none() {
                        self.vuser_flit_cb = Some(cb);
                    }
                }
                guard += 1;
                if guard > FLIT_TX_QDEPTH * 4 {
                    vprint!(
                        "ProcessInput: {}***Error --- flit RX pop runaway at node {}; aborting drain{}\n",
                        self.fmterrstr(),
                        self.thisnode,
                        self.fmtnormstr()
                    );
                    break;
                }
            }
        }

        self.pkts.take(pkt);
    }

    // C: pcie_utils.c:ProcessOS
    /// Maintains state on received ordered sets and training sequences, or passes each event to the registered OS callback.
    /// (Reshaped: the callback is `self.vuser_os_cb`, and the training sequence is passed by value.)
    pub(crate) fn process_os(&mut self, lane: i32, type_: i32, ts_data: Option<Ts>) {
        if let Some(mut cb) = self.vuser_os_cb.take() {
            cb(type_, lane, ts_data.as_ref());
            if self.vuser_os_cb.is_none() {
                self.vuser_os_cb = Some(cb);
            }
            return;
        }

        let l = lane as usize;
        let le = &mut self.linkevent;
        if type_ == 0 {
            // OS/TS sequence broken
            le.flagged_idle[l] = le.flagged_idle[l].wrapping_add(1);
        } else {
            if type_ == IDL {
                le.idle_count[l] = le.idle_count[l].wrapping_add(1);
            } else if type_ == SKP {
                le.skip_count[l] = le.skip_count[l].wrapping_add(1);
            } else if type_ == FTS {
                le.fts_count[l] = le.fts_count[l].wrapping_add(1);
            } else if type_ == EIE {
                le.eie_count[l] = le.eie_count[l].wrapping_add(1);
            } else if type_ == TS1_ID {
                let ts = ts_data.expect("ProcessOS: a TS1 event carries its training sequence");
                le.ts1_count[l] = le.ts1_count[l].wrapping_add(1);
                le.last_ts[l] = ts;
            } else if type_ == TS2_ID {
                let ts = ts_data.expect("ProcessOS: a TS2 event carries its training sequence");
                le.ts2_count[l] = le.ts2_count[l].wrapping_add(1);
                le.last_ts[l] = ts;

                // Retimer Present (Symbol 5 bit 4) / Two Retimers Present (Symbol 5 bit 5) run tracking: spec 6.0 p.419 for
                // the bit positions, pp.475/477 for the "eight consecutive TS2 Ordered Sets with identical Retimer Present"
                // qualification. No-op unless the data rate is 2.5 GT/s, where alone these bits are defined.
                ts_retimer_latch_observe_ts2(
                    &mut le.retimer_latch,
                    lane,
                    ts.control,
                    ts_retimer_is_rate_2p5(ts.datarate),
                );
            }

            self.disp_os(type_, ts_data.as_ref(), lane, true);
        }
    }

    // C: pcie_utils.c:CheckFree
    /// `free` with a NULL check. In the port a packet is freed with `self.pkts.take(id)` at the call site, and a `PktId` is
    /// never null, so the C's only other behaviour (print and `exit` on a NULL pointer) cannot arise: nothing to do.
    pub fn check_free(&mut self) {}

    // C: pcie_utils.c:CalcNewRand
    /// Platform independent PRN generation function.
    pub fn calc_new_rand(&mut self, seed: u32) -> u32 {
        let mut new_num: u32 = 0;
        for (i, t) in CHECKTAB.iter().enumerate() {
            new_num |= pcie_odd_parity(seed & t) << i;
        }
        new_num
    }

    // C: pcie_utils.c:PcieCompare
    /// The comparator for re-ordering the completion delay queue: by timestamp, then (equal timestamps) by the monotonic
    /// enqueue counter, so equal-delay completions keep creation order. (Reshaped: takes the two packets.)
    pub(crate) fn pcie_compare(&self, p1: PktId, p2: PktId) -> i32 {
        let (pkt1, pkt2) = (&self.pkts[p1], &self.pkts[p2]);

        if pkt1.time_stamp > pkt2.time_stamp {
            return 1;
        } else if pkt1.time_stamp < pkt2.time_stamp {
            return -1;
        }

        if pkt1.delay_order != pkt2.delay_order {
            return if pkt1.delay_order < pkt2.delay_order { -1 } else { 1 };
        }

        0
    }

    // C: pcie_utils.c:PcieSortQueue
    /// Reorder the completion delay queue starting at `head_p` by timestamp (set by `add_pkt_to_queue_delay` to a processing
    /// time). Returns the new head; `cpl_end_p` is updated to the new tail. (Reshaped: C's `end` out-pointer is always
    /// `&state->cpl_end_p`.)
    pub(crate) fn pcie_sort_queue(&mut self, head_p: Option<PktId>) -> Option<PktId> {
        let cap = MAX_HDR_CREDITS + 1;
        let mut array: Vec<PktId> = Vec::with_capacity(cap);
        let mut tmp_p = head_p;

        // Troll through linked list, placing pointers into an array
        while let Some(p) = tmp_p {
            if array.len() >= cap {
                break;
            }
            array.push(p);
            tmp_p = self.pkts[p].next;
        }

        // Check we haven't overflowed
        if array.len() == cap && tmp_p.is_some() {
            vprint!("PcieSortQueue(): {}***Error --- completion queue overflow{}\n", self.fmterrstr(), self.fmtnormstr());
            self.port.stop(PVH_FATAL);
            return head_p;
        }

        // If less than 2 elements, no need to sort
        if array.len() <= 1 {
            return head_p;
        }

        // Perform sorting (the comparator is a total order over distinct packets, so qsort's instability cannot show)
        array.sort_by(|a, b| self.pcie_compare(*a, *b).cmp(&0));

        // Reconstruct list
        let len = array.len();
        for idx in 0..len {
            if idx < len - 1 {
                self.pkts[array[idx]].next = Some(array[idx + 1]);
            } else {
                self.pkts[array[idx]].next = None;
                self.cpl_end_p = Some(array[idx]);
            }
        }

        Some(array[0])
    }

    // C: pcie_utils.c:CalcByteCount
    /// TLP completion header byte count calculator.
    pub fn calc_byte_count(&mut self, len: i32, fbe: i32, lbe: i32) -> i32 {
        if len == 0 && fbe == 0xf && lbe == 0xf {
            vprint!(
                "CalcByteCount: {}***Error --- Len = 0, with valid byte enables{}\n",
                self.fmterrstr(),
                self.fmtnormstr()
            );
            std::process::exit(1);
        }

        if lbe == 0 {
            if (fbe & 0x9) == 0x9 {
                4
            } else if (fbe & 0xd) == 0x5 || (fbe & 0xb) == 0xa {
                3
            } else if fbe == 0x3 || fbe == 0x6 || fbe == 0xc {
                2
            } else {
                1
            }
        } else {
            len.wrapping_mul(4)
                - (if fbe == 0xe {
                    1
                } else if fbe == 0xc {
                    2
                } else if fbe == 0x8 {
                    3
                } else {
                    0
                })
                - (if lbe == 0x7 {
                    1
                } else if lbe == 0x3 {
                    2
                } else if lbe == 0x1 {
                    3
                } else {
                    0
                })
        }
    }

    // C: pcie_utils.c:CalcLoAddr
    /// The two lowest address bits implied by the first byte enable field of a TLP header.
    pub fn calc_lo_addr(&mut self, fbe: i32) -> i32 {
        if fbe == 0 || (fbe & 0x1) != 0 {
            0
        } else if fbe & 0x2 != 0 {
            1
        } else if fbe & 0x4 != 0 {
            2
        } else {
            3
        }
    }

    // C: pcie_utils.c:CalcBe
    /// The 8 bit LBE/FBE TLP header field for an address and byte length.
    pub fn calc_be(&mut self, inaddr: i32, byte_len: i32) -> i32 {
        let addr = inaddr & 0x3;
        let mut endpos = addr.wrapping_add(byte_len);

        // First BE
        let mut val = (0xf << (addr & 0x3)) & 0xf;

        if endpos <= 4 {
            // Only one double word: combine start and end BEs
            val &= 0xf_i32.wrapping_shr(4_i32.wrapping_sub(endpos) as u32);
        } else {
            // More than one DW
            endpos %= 4;
            endpos += if endpos != 0 { 0 } else { 4 };
            val |= (0xf0 >> (4 - endpos)) & 0xf0;
        }
        val
    }

    // C: pcie_utils.c:CalcDllpCrc
    /// 16 bit DLLP CRC (polynomial 0x100b), written into the packet's two CRC bytes.
    pub fn calc_dllp_crc(&mut self, dllp: &mut [PktData]) {
        let mut crc = DLLP_CRC_INITIAL_VALUE;

        for &d in &dllp[1..5] {
            crc = pci_crc(u32::from(d), crc, 8, DLLPPOLY, DLLPCRCSIZE);
        }

        dllp[DLLP_CRC_OFFSET] = (BITREV8[((crc >> 8) & BYTE_MASK) as usize] ^ BYTE_MASK) as PktData;
        dllp[DLLP_CRC_OFFSET + 1] = (BITREV8[(crc & BYTE_MASK) as usize] ^ BYTE_MASK) as PktData;
    }

    // C: pcie_utils.c:CalcEcrc
    /// 32 bit ECRC, masking the variant fields, written into the 4 elements before the LCRC. The packet must have its digest
    /// (TD) bit set, else nothing is done.
    pub fn calc_ecrc(&mut self, pkt: &mut [PktData]) {
        let mut i = TLP_TYPE_BYTE_OFFSET;
        let mut crc = TLP_CRC_INITIAL_VALUE;

        if (u32::from(pkt[c::TLP_TD_BYTE_OFFSET as usize]) & c::TLP_DIGEST_MASK as u32) == 0 {
            // Digest bit not set. Not adding Ecrc.
            return;
        }

        // Terminate CRC generation on the byte before the ECRC position
        while pkt[i + ECRC_TERMINATION_LOOKAHEAD] != PKT_TERM {
            let invariant_mask: u32 = if i == TLP_TYPE_BYTE_OFFSET {
                c::TLP_TYPE_VARIANT_BIT as u32
            } else if i == TLP_EP_BYTE_OFFSET {
                c::TLP_EP_VARIANT_BIT as u32
            } else {
                0
            };
            crc = pci_crc(u32::from(pkt[i]) | invariant_mask, crc, 8, TLPPOLY, TLPCRCSIZE);
            i += 1;
        }

        // Add CRC to packet
        for sh in [24, 16, 8, 0] {
            pkt[i] = (BITREV8[((crc >> sh) & BYTE_MASK) as usize] ^ BYTE_MASK) as PktData;
            i += 1;
        }
    }

    // C: pcie_utils.c:CalcLcrc
    /// 32 bit LCRC over the sequence number and the TLP (with its ECRC, if any), written into the 4 elements before END.
    pub fn calc_lcrc(&mut self, pkt: &mut [PktData]) {
        let mut i = DLLP_SEQ_OFFSET;
        let mut crc = TLP_CRC_INITIAL_VALUE;

        // Terminate CRC calculation at byte before LCRC position
        while pkt[i + LCRC_TERMINATION_LOOKAHEAD] != PKT_TERM {
            crc = pci_crc(u32::from(pkt[i]), crc, 8, TLPPOLY, TLPCRCSIZE);
            i += 1;
        }

        // Add CRC to packet
        for sh in [24, 16, 8, 0] {
            pkt[i] = (BITREV8[((crc >> sh) & BYTE_MASK) as usize] ^ BYTE_MASK) as PktData;
            i += 1;
        }
    }

    /// Print the C's "total_length not DWORD aligned" diagnostics of `CreateTlpTemplate`.
    fn tlp_template_misaligned(&self, total: i64, header: i64, tail: i64, payload: i64, actual: Option<i64>, bytelen: i32, endpos: i64, addr: u64) {
        vprint!(
            "CreateTlpTemplate(): {}***Error --- total_length not DWORD aligned{}\n",
            self.fmterrstr(),
            self.fmtnormstr()
        );
        match actual {
            Some(a) => vprint!(
                "total_length={} header_length={} tail_length={} payload_length={} actual_length={} bytelen={} endpos={} (addr & 0x3)={:x}\n",
                total as i32,
                header as i32,
                tail as i32,
                payload as i32,
                a as i32,
                bytelen,
                endpos as i32,
                (addr as u32) & 0x3
            ),
            None => vprint!(
                "total_length={} header_length={} tail_length={} payload_length={} bytelen={} endpos={} (addr & 0x3)={:x}\n",
                total as i32,
                header as i32,
                tail as i32,
                payload as i32,
                bytelen,
                endpos as i32,
                (addr as u32) & 0x3
            ),
        }
    }

    // C: pcie_utils.c:CreateTlpTemplate
    /// Create a TLP of the requested type in the slab, with the fields at their defaults (overwritten by the caller). Its data
    /// runs from STP to `PKT_TERMINATION` (the C buffer's extra FEC headroom is not carried: growth uses `Pkt::put`).
    /// `payload_start` receives the index of the first enabled payload byte. `None` on a bad length or type.
    pub fn create_tlp_template(&mut self, type_: i32, addr: u64, bytelen: i32, digest_present: i32, payload_start: &mut usize) -> Option<PktId> {
        // `ctype` is the C `Type` argument, `type_` the C local `type`
        let ctype = type_;

        if bytelen < 0 || bytelen as i64 > c::MAX_PAYLOAD_BYTES {
            vprint!(
                "CreateTlpTemplate(): {}***Error --- bytelen out of range ({}){}\n",
                self.fmterrstr(),
                bytelen,
                self.fmtnormstr()
            );
            return None;
        }
        let mut type_ = ctype;

        // If a message, mask routing type for switch statement
        if (i64::from(type_) & c::MSG_IDENTIFIER_BITS) == c::MSG_IDENTIFIER_VALUE {
            type_ &= c::MSG_ROUTE_BIT_MASK as i32;
        }

        let dwoff = (addr & c::ADDR_DW_OFFSET_MASK as u64) as i64;

        // Calculate the common numbers
        let endpos = ((dwoff as u32).wrapping_add(bytelen as u32) & c::ADDR_DW_OFFSET_MASK as u32) as i64;
        let mut payload_length: i64 = if bytelen != 0 {
            i64::from(bytelen) + dwoff + if endpos != 0 { (4 - endpos) % 4 } else { 0 }
        } else {
            0
        };
        if payload_length == 0 {
            // We have to deal with special zero byte reads and writes having non-zero payloads
            let t = i64::from(ctype);
            if t == c::TL_MRD64 || t == c::TL_MRD32 || t == c::TL_MRDLCK64 || t == c::TL_MRDLCK32 || t == c::TL_MWR64 || t == c::TL_MWR32 {
                payload_length = 4;
            }
        }

        let tail_length = if digest_present != 0 { c::TAILDWDIGEST } else { c::TAILDWNODIGEST };
        let len_dw = payload_length / 4;
        let hdr1 = |t: i32| -> [PktData; 4] {
            [
                (i64::from(t) & c::TLP_TYPE_MASK) as PktData,
                0, // default TC of 0
                ((i64::from(digest_present & 1) << 7) | ((len_dw >> 8) & 0x3)) as PktData, // defaults attr = 0 and EP = 0
                (len_dw & c::BYTE_MASK) as PktData,
            ]
        };
        let mut pmem: Vec<PktData> = Vec::new();

        match i64::from(type_) {
            c::TL_MRD32 | c::TL_MRD64 | c::TL_MRDLCK32 | c::TL_MRDLCK64 | c::TL_MWR32 | c::TL_MWR64 | c::TL_IOWR | c::TL_IORD => {
                // If upper 32 bits of 64 bit address are clear, PCIE requires the packet to be a 32 bit address TLP type
                if addr & c::ADDR_HI_BIT_MASK as u64 == 0 {
                    type_ &= c::TL_ADDR64_MASK as i32;
                }

                // 3 or 4 DW header?
                let addr64 = i64::from(type_) & !c::TL_ADDR64_MASK != 0;
                let header_length = if addr64 { c::HDR4DW } else { c::HDR3DW };

                // Actual payload length may be different
                let t = i64::from(type_);
                let actual_length = if t == c::TL_MWR32 || t == c::TL_MWR64 || t == c::TL_IOWR { payload_length } else { 0 };

                let total_length = header_length + actual_length + tail_length + c::FIXED_OVERHEAD_LENGTH;

                if total_length % 4 != 0 {
                    self.tlp_template_misaligned(total_length, header_length, tail_length, payload_length, Some(actual_length), bytelen, endpos, addr);
                    return None;
                }

                // Return index of the first enabled byte (un-enabled start/end bytes have undefined values)
                *payload_start = (c::FIXED_OVERHEAD_START + header_length + dwoff) as usize;

                // Preamble (seq number defaults to 0)
                pmem.extend_from_slice(&[STP as PktData, 0, 0]);
                // Header 1
                pmem.extend_from_slice(&hdr1(type_));
                // Header 2 (req id defaults to 0, tag defaults to 0)
                pmem.extend_from_slice(&[0, 0, 0, self.calc_be(addr as i32, bytelen) as PktData]);

                // 64 bit header
                if addr64 {
                    let addr32 = (addr >> 32) as u32;
                    pmem.extend_from_slice(&[
                        ((addr32 >> 24) & BYTE_MASK) as PktData,
                        ((addr32 >> 16) & BYTE_MASK) as PktData,
                        ((addr32 >> 8) & BYTE_MASK) as PktData,
                        (addr32 & BYTE_MASK) as PktData,
                    ]);
                }

                let addr32 = (addr & c::ADDR_LO_BIT_MASK as u64) as u32;
                pmem.extend_from_slice(&[
                    ((addr32 >> 24) & BYTE_MASK) as PktData,
                    ((addr32 >> 16) & BYTE_MASK) as PktData,
                    ((addr32 >> 8) & BYTE_MASK) as PktData,
                    (addr32 & c::ADDR_LO_BYTE_MASK as u32) as PktData,
                ]);

                // Jump over payload and tail
                pmem.resize(pmem.len() + (actual_length + tail_length) as usize, 0);
            }

            c::TL_CPL | c::TL_CPLD | c::TL_CPLLK | c::TL_CPLDLK => {
                let header_length = c::HDR3DW;
                let total_length = header_length + payload_length + tail_length + c::FIXED_OVERHEAD_LENGTH;

                if total_length % 4 != 0 {
                    self.tlp_template_misaligned(total_length, header_length, tail_length, payload_length, None, bytelen, endpos, addr);
                    return None;
                }

                *payload_start = (c::FIXED_OVERHEAD_START + header_length + dwoff) as usize;

                // Preamble
                pmem.extend_from_slice(&[STP as PktData, 0, 0]);
                // Header 1
                pmem.extend_from_slice(&hdr1(type_));
                // Header 2 (Cmpl ID default of 0; status = success, BCM = 0)
                pmem.extend_from_slice(&[0, 0, ((bytelen >> 8) & 0xf) as PktData, (bytelen & 0xff) as PktData]);
                // Header 3 (req id defaults to 0, tag defaults to 0, lower addr bits)
                pmem.extend_from_slice(&[0, 0, 0, (addr & c::TLP_CPL_LO_ADDR_MASK as u64) as PktData]);

                // Jump over payload and tail
                pmem.resize(pmem.len() + (payload_length + tail_length) as usize, 0);
            }

            c::TL_CFGRD0 | c::TL_CFGWR0 | c::TL_CFGRD1 | c::TL_CFGWR1 => {
                let header_length = c::HDR3DW;
                let t = i64::from(type_);
                let actual_length = if t == c::TL_CFGWR0 || t == c::TL_CFGWR1 { payload_length } else { 0 };
                let total_length = header_length + actual_length + tail_length + c::FIXED_OVERHEAD_LENGTH;

                if total_length % 4 != 0 {
                    self.tlp_template_misaligned(total_length, header_length, tail_length, payload_length, None, bytelen, endpos, addr);
                    return None;
                }

                *payload_start = (c::FIXED_OVERHEAD_START + header_length + dwoff) as usize;

                // Preamble
                pmem.extend_from_slice(&[STP as PktData, 0, 0]);
                // Header 1
                pmem.extend_from_slice(&hdr1(type_));
                // Header 2 (req id defaults to 0, tag defaults to 0)
                pmem.extend_from_slice(&[0, 0, 0, self.calc_be(addr as i32, bytelen) as PktData]);
                // Header 3
                // C-BUG: `(addr >> 8)` is stored unmasked, truncated to the 16-bit symbol, not to a byte.
                pmem.extend_from_slice(&[0, 0, (addr >> 8) as PktData, (addr & c::ADDR_LO_BYTE_MASK as u64) as PktData]);

                // Jump over payload and tail
                pmem.resize(pmem.len() + (actual_length + tail_length) as usize, 0);
            }

            c::TL_MSG | c::TL_MSGD => {
                let header_length = c::HDR4DW;
                let total_length = header_length + payload_length + tail_length + c::FIXED_OVERHEAD_LENGTH;

                if total_length % 4 != 0 {
                    self.tlp_template_misaligned(total_length, header_length, tail_length, payload_length, None, bytelen, endpos, addr);
                    return None;
                }

                *payload_start = (c::FIXED_OVERHEAD_START + header_length + dwoff) as usize;

                // Preamble
                pmem.extend_from_slice(&[STP as PktData, 0, 0]);
                // Header 1 (the unmasked Type, with its routing bits)
                pmem.extend_from_slice(&hdr1(ctype));
                // Header 2 (req id defaults to 0, tag defaults to 0, message code defaults to 0 (unlock))
                pmem.extend_from_slice(&[0, 0, 0, 0]);
                // Header 3
                pmem.extend_from_slice(&[0, 0, 0, 0]);
                // Header 4
                pmem.extend_from_slice(&[0, 0, 0, 0]);

                // Jump over payload and tail
                pmem.resize(pmem.len() + (payload_length + tail_length) as usize, 0);
            }

            _ => {
                vprint!("CreateTlpTemplate(): {}***Error --- Unrecognised type{}\n", self.fmterrstr(), self.fmtnormstr());
                return None;
            }
        }

        pmem.push(END as PktData);
        pmem.push(PKT_TERM);
        Some(self.pkts.alloc(Pkt { data: pmem, ..Default::default() }))
    }

    // C: pcie_utils.c:CreateDllpTemplate
    /// Create a DLLP of the given type in the slab, with its fields at their defaults. `payload_start` receives the index of
    /// its first payload byte (2). `None` for an unrecognised type.
    pub fn create_dllp_template(&mut self, type_: i32, payload_start: &mut usize) -> Option<PktId> {
        let mut switch_type = i64::from(type_);

        // For selecting the requested type, the virtual channel bits ([2:0]) are masked, except DL_PM_ENTER_L1 where they have
        // a different meaning.
        if (i64::from(type_) & c::DL_VC_MASK) != c::DL_PM_ENTER_L1 {
            switch_type &= c::DL_VC_MASK;
        }

        match switch_type {
            c::DL_ACK
            | c::DL_NAK
            | c::DL_INITFC1_P
            | c::DL_INITFC2_P
            | c::DL_INITFC1_NP
            | c::DL_INITFC2_NP
            | c::DL_INITFC1_CPL
            | c::DL_INITFC2_CPL
            | c::DL_UPDATEFC_P
            | c::DL_UPDATEFC_NP
            | c::DL_UPDATEFC_CPL
            | c::DL_PM_ENTER_L1
            | c::DL_PM_ENTER_L23
            | c::DL_PM_REQ_L1
            | c::DL_PM_REQ_ACK
            | c::DL_VENDOR => {
                let data = vec![SDP as PktData, type_ as PktData, 0, 0, 0, 0, 0, END as PktData, PKT_TERM];
                *payload_start = 2;
                Some(self.pkts.alloc(Pkt { data, ..Default::default() }))
            }
            _ => {
                vprint!("CreateDllpTemplate(): {}***Error --- Unrecognised type{}\n", self.fmterrstr(), self.fmtnormstr());
                None
            }
        }
    }

    // C: pcie_utils.c:CheckCredits
    /// True (1) if there are enough credits to send a packet.
    pub fn check_credits(&mut self, disable_fc: i32, fc_state: u32, hdr_credits: u32, data_credits: u32, tx_hdr: u32, tx_data: u32, payload_len: i32) -> i32 {
        let need = (payload_len / 4 + if payload_len % 4 != 0 { 1 } else { 0 }) as u32;
        (disable_fc != 0
            || ((hdr_credits.wrapping_sub(tx_hdr) > 0 || hdr_credits == 0)
                && fc_state == c::INITFC_FI2 as u32
                && (data_credits.wrapping_sub(tx_data) >= need || data_credits == 0))) as i32
    }

    // C: pcie_utils.c:InitPcieState
    /// Initialise the PCIe state of this node (the node number is the wrapper's `NodeNum` parameter).
    pub fn init_pcie_state(&mut self) {
        let node = self.port.params().node as i32;

        // Set default state for this node
        self.thisnode = node;
        self.link_width = c::MAX_LINK_WIDTH as i32;
        self.cpl_head_p = None;
        self.head_p = None;
        self.send_p = None;
        self.end_p = None;
        self.ack_to_send_p = None;
        self.nak_to_send_p = None;
        self.curr_ack = NULLACK;
        self.curr_nak = NULLACK;
        self.seq = 0;

        for fc_vc in 0..NUM_VIRTUAL_CHANNELS {
            for fc_type in 0..FC_NUMTYPES {
                let usr = &mut self.usrconf;
                usr.init_fc_hdr_cr[fc_vc][fc_type] = if fc_type == FC_POST {
                    c::FC_DEFAULT_PHDR_CREDITS
                } else if fc_type == FC_NONPOST {
                    c::FC_DEFAULT_NPHDR_CREDITS
                } else {
                    c::FC_DEFAULT_CPLHDR_CREDITS
                } as u32;
                usr.init_fc_data_cr[fc_vc][fc_type] = if fc_type == FC_POST {
                    c::FC_DEFAULT_PDATA_CREDITS
                } else if fc_type == FC_NONPOST {
                    c::FC_DEFAULT_NPDATA_CREDITS
                } else {
                    c::FC_DEFAULT_CPLDATA_CREDITS
                } as u32;
                let (ih, id) = (usr.init_fc_hdr_cr[fc_vc][fc_type], usr.init_fc_data_cr[fc_vc][fc_type]);

                let flw = &mut self.flwcntl;
                flw.flow_cntl_hdr_credits[fc_vc][fc_type] = 0;
                flw.flow_cntl_data_credits[fc_vc][fc_type] = 0;
                flw.tx_hdr_credits[fc_vc][fc_type] = 0;
                flw.tx_data_credits[fc_vc][fc_type] = 0;

                flw.consumed_hdr_credits[fc_vc][fc_type] = ih;
                flw.consumed_data_credits[fc_vc][fc_type] = id;
                flw.advertised_hdr_credits[fc_vc][fc_type] = ih;
                flw.advertised_data_credits[fc_vc][fc_type] = id;
                flw.consumed_hdr_updated[fc_vc][fc_type] = 0;
                flw.consumed_data_updated[fc_vc][fc_type] = 0;
                flw.rx_hdr_credits[fc_vc][fc_type] = 0;
                flw.rx_data_credits[fc_vc][fc_type] = 0;
                flw.last_sent_fc_time[fc_vc][fc_type] = 0;
            }
            self.flwcntl.fc_init_count[fc_vc] = 0;
            self.flwcntl.fc_state[fc_vc] = c::INITFC_IDLE as u32;
            self.flwcntl.rx_fc_state[fc_vc] = c::INITFC_IDLE as u32;
        }

        let le = &mut self.linkevent;
        for i in 0..MAX_LINK_WIDTH {
            le.idle_count[i] = 0;
            le.skip_count[i] = 0;
            le.fts_count[i] = 0;
            le.eie_count[i] = 0;
            le.ts1_count[i] = 0;
            le.ts2_count[i] = 0;
            le.os_state[i] = 0;
            le.os_count[i] = 0;
            le.flagged_idle[i] = 0;
        }

        // Retimer presence latch starts clear: the Link Status 2 Retimer Presence Detected / Two Retimers Presence Detected
        // bits both have a spec default of 0b (p.1006).
        ts_retimer_latch_reset(&mut le.retimer_latch);

        let usr = &mut self.usrconf;
        usr.hdr_consumption_rate = c::DEFAULT_HFC_CONSUMPTION_RATE as u32;
        usr.data_consumption_rate = c::DEFAULT_DFC_CONSUMPTION_RATE as u32;
        usr.completion_rate = c::DEFAULT_COMPLETION_RATE as i32;
        usr.completion_spread = c::DEFAULT_COMPLETION_SPREAD as i32;
        usr.disable_mem = 0;
        usr.disable_ack = 0;
        usr.disable_fc = 0;
        usr.disable_skips = 0;
        usr.disable_ur_cpl = 0;
        usr.disable_scrambling = 0;
        usr.disable_8b10b = 0;
        usr.disable_ecrc_cmpl = 0;
        usr.disable_crc_chk = 0;
        usr.err_sig_enable = 0; // autonomous ERR_* signaling: DEFAULT OFF

        // Retimer presence awareness: DEFAULT OFF (Link Status 2 bits 6/7 stay 0b, TS2 Symbol 5 bits 5:4 clear).
        usr.link_caps2 = 0;
        usr.ts2_retimer_present = 0;
        usr.ts2_two_retimers = 0;
        usr.skip_interval = c::DEFAULT_SKIP_INTERVAL as i32;

        // Per-rate SKP scheduling: DEFAULT OFF; SRIS likewise defaults off (common clock / SRNS).
        usr.skp_per_rate_sched = 0;

        // Spec-true Modified TS alternate-protocol negotiation: DEFAULT OFF.
        usr.mod_ts_alt_proto = 0;
        usr.mod_ts_vendor_id = 0;
        usr.mod_ts_ap_details = 0;

        usr.sris_mode = 0;
        // FLIT_PROGRAM.md P3/P4 flit TL stream: opt-in, default OFF.
        usr.flit_stream_enable = 0;
        usr.ack_rate = c::DEFAULT_ACK_RATE as i32;
        usr.cpl_timeout_cycles = c::DEFAULT_CPL_TIMEOUT as i32; // spec 2.8; 0 would disable
        usr.crs_window_cycles = 0; // spec 2.3.1 RRS self-init window: DEFAULT OFF
        usr.rrs_sw_visibility = 0; // spec 2.3.2 RRS Software Visibility: DEFAULT OFF
        usr.cpl_status_check = 0; // Unexpected Completion detection: DEFAULT OFF
        usr.cont_disp_idx = 0;
        usr.active_cont_disp = 0;
        usr.back_node_num = node ^ 1; // Assumes connected devices are one node apart
        usr.data_rate = c::TS_DATA_RATE_GEN1 as i32; // Default to Gen1 wire encoding
        usr.precoding_enable = 0;
        usr.use_128b130b = 0; // Keeps Gen1/2 behaviour unchanged

        self.cont_disp();

        self.rand_num = node as u32;

        self.completion_event = 0;
        self.vuser_cb = None;
        self.cpl_id = 0;

        self.vuser_os_cb = None;

        self.outstanding_completions = 0;

        self.last_tx_skip_time = 0;
        self.skip_scheduled = 0;
        self.skip_os_index = 0;
        self.skip_os_kind_due = SkpOsKind::Skp8b10b as i32;

        // FLIT_PROGRAM.md P3/P4 flit TL stream state, zeroed unconditionally.
        self.vuser_flit_cb = None;
        self.usrconf.flit_drop_one = 0;
        self.usrconf.flit_dup_nak = 0;
        self.next_tx_flit_seq = 1; // seq 0 is reserved for IDLE (Table 4-16)
        self.rx_last_flit_seq = -1;
        self.ackd_flit_seq = -1;
        self.nak_ignore_seq = -1;
        self.nak_win_last_good = -1;
        self.rx_ack_pend = -1;
        self.rx_nak_pend = -1;
        self.rx_nak_one = 0;
        self.replay_valid = [-1; FLIT_REPLAY_DEPTH];
        flit_stream_tx_init(&mut self.flit_tx);
        flit_stream_rx_init(&mut self.flit_rx);

        self.rx_active = false;
        self.rx_data_idx = 0;
        self.rx_next_seq = -1; // unsynced until first good TLP
        self.usrconf.tx_precode_on = 0; // per-direction precode: off until committed at Recovery.Equalization
        self.usrconf.rx_deprecode_on = 0;
        self.ackd_seq = -1; // spec initial: nothing acknowledged
        self.replay_timer_start = 0;
        self.replay_num = 0;
        self.crs_window_end = 0;
        self.rrs_seen = 0;
        self.outstanding_tags = [0; 256];
        self.pending_err_cor_msgs = 0;
        self.rx_nak_scheduled = 0;
        self.usrconf.tx_tc = 0;
        self.usrconf.tx_prefix = 0;
        self.usrconf.tx_prefix_bad_order = 0;
        self.completion_tc = 0;

        self.draining_queue = false;
        self.tx_disabled = false;

        // Initialise this node's physical layer coder/decoder state
        init_codec(&mut self.codec);
    }

    // C: pcie_utils.c:AddPktToQueue
    /// Add a TLP to the end of the retry queue. `head_p` is the oldest unacknowledged packet (None if the queue is empty),
    /// `end_p` the youngest, `send_p` the next packet to send over the link (first transmission or retry; None when nothing is
    /// left to send).
    pub fn add_pkt_to_queue(&mut self, packet: PktId) {
        // Remove any previous linkage
        self.pkts[packet].next = None;

        if self.head_p.is_none() {
            // Queue is empty, so all pointers set to the end packet
            self.end_p = Some(packet);
            self.send_p = Some(packet);
            self.head_p = Some(packet);
        } else {
            // All packets sent, so set send_p to this packet
            if self.send_p.is_none() {
                self.send_p = Some(packet);
            }

            if self.pkts[ACK_HOLDER].next.is_none() {
                self.pkts[ACK_HOLDER].next = Some(packet);
            }
            if self.pkts[NAK_HOLDER].next.is_none() {
                self.pkts[NAK_HOLDER].next = Some(packet);
            }

            // Point current end of queue NextPkt pointer to the new packet, and then update end_p to the added packet.
            let end = self.end_p.expect("AddPktToQueue: a non-empty queue has an end");
            self.pkts[end].next = Some(packet);
            self.end_p = Some(packet);
        }
    }

    // C: pcie_utils.c:AddPktToQueueDelay
    /// Add a completion to the delay queue with a processing timestamp (creation time plus the configured delay and spread);
    /// the queue is kept ordered by timestamp.
    pub fn add_pkt_to_queue_delay(&mut self, packet: PktId) {
        self.pkts[packet].delay_order = self.delay_order_ctr;
        self.delay_order_ctr = self.delay_order_ctr.wrapping_add(1);

        // If a completion delay programmed, add this value to the time stamp
        if self.usrconf.completion_rate != 0 {
            let p = &mut self.pkts[packet];
            p.time_stamp = p.time_stamp.wrapping_add(self.usrconf.completion_rate as u32);
        }

        // If a spread of delay programmed, munge in a random element to the TimeStamp
        if self.usrconf.completion_spread != 0 {
            let spread = self.usrconf.completion_spread;
            let num = (self.pcie_rand() % spread as u32) as i32 - spread / 2;
            let p = &mut self.pkts[packet];
            p.time_stamp = num.wrapping_add(p.time_stamp as i32) as u32;
        }

        match self.cpl_head_p {
            None => {
                self.cpl_head_p = Some(packet);
                self.cpl_end_p = Some(packet);
            }
            Some(_) => {
                let end = self.cpl_end_p.expect("AddPktToQueueDelay: a non-empty delay queue has an end");
                self.pkts[end].next = Some(packet);
                self.cpl_head_p = self.pcie_sort_queue(self.cpl_head_p);
            }
        }
    }

    // C: pcie_utils.c:ExtractPhyInput
    /// Called once per symbol time with the raw lane inputs: decodes each lane, tracks ordered sets and training sequences
    /// (passed to `process_os`), assembles DLLPs and TLPs across the lanes (each complete one goes to `process_input`), then
    /// advances time, the continuous display, the completion delay queue, flow control consumption and the SKP schedule.
    pub fn extract_phy_input(&mut self, rawlinkin: &[u32]) {
        let mut linkin = [0 as PktData; MAX_LINK_WIDTH];

        for idx in 0..self.link_width.max(0) as usize {
            // SI substrate (gated, off by default): pass the raw on-wire symbol through the per-lane RX sampled-waveform
            // sublayer before decoding.
            let si_in = if self.usrconf.si_mode_enable != 0 {
                si_process_symbol_rx(&mut self.si, rawlinkin[idx], idx)
            } else {
                rawlinkin[idx]
            };

            linkin[idx] = decode(
                si_in as i32,
                self.usrconf.disable_scrambling,
                self.usrconf.disable_8b10b,
                idx as i32,
                self.link_width,
                &mut self.codec,
                self.usrconf.use_128b130b,
                self.rx_active as i32, // descramble only inside an active TLP/DLLP
                self.usrconf.rx_deprecode_on,
            ) as PktData;
            let li = i32::from(linkin[idx]);

            // ----- Extracting Ordered Sets/Training Sequences for each lane -----

            let os_state = self.linkevent.os_state[idx];
            if li == COM {
                // Seen Comma for this lane. (An active OS with a bad boundary count is only reported by a debug print.)
                let le = &mut self.linkevent;
                le.os_state[idx] = COM;
                le.os_count[idx] = 0;
                le.flagged_idle[idx] = 0;
            } else if os_state != 0 {
                // If active OS from last cycle, check for this cycle...
                // If last state was a Comma and incoming is an OS symbol, or last state is an OS symbol....
                if (os_state == COM && (li == IDL || li == SKP || li == FTS || li == EIE))
                    || os_state == IDL
                    || os_state == SKP
                    || os_state == FTS
                    || os_state == EIE
                {
                    // ... and if Comma or current input is same as previous symbol then we are continuing an OS
                    if os_state == COM || li == os_state {
                        let le = &mut self.linkevent;
                        // Increment count of OS symbols, update current state to input symbol
                        le.os_count[idx] = le.os_count[idx].wrapping_add(1);
                        le.os_state[idx] = li;

                        // If we've seen 3 OS symbols, or just 1 for skips
                        if le.os_count[idx] == 3 || (le.os_state[idx] == SKP && le.os_count[idx] == 1) {
                            let st = le.os_state[idx];
                            self.process_os(idx as i32, st, None);
                            self.linkevent.os_state[idx] = 0;
                            self.linkevent.os_count[idx] = 0;
                        }
                    } else {
                        // (Skip OSs can be any length from 1 to 6; others only draw a debug print)
                        self.linkevent.os_state[idx] = 0;
                        self.linkevent.os_count[idx] = 0;
                    }
                } else {
                    // If active state (but not an OS symbol, caught above) assume we're processing a training sequence
                    let le = &mut self.linkevent;
                    le.os_count[idx] = le.os_count[idx].wrapping_add(1);
                    le.os_state[idx] = TS1_ID;
                    let cnt = le.os_count[idx];

                    // RAW capture, verbatim, before any field decomposition (ModTsDecode(), spec 4.2.5.2, needs symbols 8-14
                    // as sent). Indexed by SYMBOL NUMBER: OsCount N carries symbol N; symbol 0 is the COM.
                    le.tseq[idx].rawsym[0] = COM;
                    if cnt >= 1 && (cnt as usize) < TS_LENGTH {
                        le.tseq[idx].rawsym[cnt as usize] = li;
                    }

                    // Symbol selections for training sequence
                    match cnt {
                        1 => le.tseq[idx].linknum = li,
                        2 => le.tseq[idx].lanenum = li,
                        3 => le.tseq[idx].n_fts = li,
                        4 => le.tseq[idx].datarate = li,
                        5 => le.tseq[idx].control = li,
                        6 => le.tseq[idx].id = li,
                        7..=15 => {
                            // For a Gen3+ TS, symbols 7..13 carry the Recovery.Equalization payload rather than repeating the
                            // identifier. For Gen1/2 datarate this branch is never taken.
                            if is_gen3_plus(le.tseq[idx].datarate) && (TS_EQ_SYM_FIRST..=TS_EQ_SYM_LAST).contains(&cnt) {
                                let ts = &mut le.tseq[idx];
                                match cnt {
                                    TS_EQ_SYM_PRESET => ts.preset = li & TS_EQ_PRESET_MASK,
                                    TS_EQ_SYM_CM1 => ts.coeff_cm1 = li & TS_EQ_COEFF_MASK,
                                    TS_EQ_SYM_C0 => ts.coeff_c0 = li & TS_EQ_COEFF_MASK,
                                    TS_EQ_SYM_CP1 => ts.coeff_cp1 = li & TS_EQ_COEFF_MASK,
                                    TS_EQ_SYM_FS => ts.fs = li & TS_EQ_COEFF_MASK,
                                    TS_EQ_SYM_LF => ts.lf = li & TS_EQ_COEFF_MASK,
                                    TS_EQ_SYM_PHASE => {
                                        ts.eq_phase = li & TS_EQ_PHASE_MASK;
                                        ts.precode = if li & TS_EQ_PRECODE_BIT != 0 { 1 } else { 0 };
                                    }
                                    _ => {}
                                }
                            }
                            // MODIFIED TS (spec 4.2.5.2, Table 4-27 pp.421-423): Symbols 8-14 carry Usage / Vendor ID /
                            // Information and Symbol 15 parity, so the identifier-repeat test below would reject it. The
                            // discriminator is Symbol 5 bits 7:6 = 11b; Symbols 6 and 7 still carry the identifier.
                            else if cnt >= 8
                                && (le.tseq[idx].control & MODTS_CTL_MARKER) == MODTS_CTL_MARKER
                                && (le.tseq[idx].id == TS1_ID || le.tseq[idx].id == TS2_ID)
                            {
                                // Payload/parity symbol of a Modified TS: already captured verbatim into rawsym[] above.
                                if cnt == 15 {
                                    let ts = le.tseq[idx];
                                    self.process_os(idx as i32, ts.id, Some(ts));
                                    self.linkevent.os_state[idx] = 0;
                                    self.linkevent.os_count[idx] = 0;
                                }
                            } else if le.tseq[idx].id != li || (li != TS1_ID && li != TS2_ID) {
                                // invalid training sequence
                                le.os_state[idx] = 0;
                                le.os_count[idx] = 0;
                            } else if cnt == 15 {
                                let ts = le.tseq[idx];
                                self.process_os(idx as i32, li, Some(ts));
                                self.linkevent.os_state[idx] = 0;
                                self.linkevent.os_count[idx] = 0;
                            }
                        }
                        _ => {}
                    }
                }
            } else {
                // If not processing an OS/TS, flag to ProcessOS() an 'idle' status in case it is checking for consecutive
                // ordered sets
                self.process_os(idx as i32, 0, None);
            }

            // ----- Extracting DLLP/TLPs across lanes -----

            if li == STP || li == SDP {
                // Gen3 128b/130b: re-seed all RX scrambler banks at the framing token (mirror of the TX reset in SendPacket),
                // before the next lane is decoded.
                if self.usrconf.use_128b130b != 0 {
                    gen3_reset_rx_banks(&mut self.codec);
                }

                // SI substrate: reset this lane's RX waveform state at the framing token. Gated.
                if self.usrconf.si_mode_enable != 0 {
                    si_reset_lane_signal(&mut self.si, idx, SI_DIR_RX);
                }

                if self.rx_active {
                    vprint!(
                        "ExtractPhyInput: {}***Error --- New STP/SDP (lane {}) whilst packet active at node {}{}\n",
                        self.fmterrstr(),
                        idx,
                        self.thisnode,
                        self.fmtnormstr()
                    );
                    self.port.stop(PVH_FATAL);
                    return;
                }
                self.rx_active = true;
                self.rx_data_idx = 0;
                // Allocate some space for a new packet data
                self.p_rx_pkt_data = Some(Pkt { data: vec![0; MAX_RX_PKT_SIZE], ..Default::default() });
            }

            // If a TLP or Dllp is arriving...
            if self.rx_active {
                let rxp = self.p_rx_pkt_data.as_mut().expect("an active RX packet has a buffer");
                // Copy byte to indata buffer
                if (self.rx_data_idx as usize) < MAX_RX_PKT_SIZE - 1 {
                    rxp.data[self.rx_data_idx as usize] = linkin[idx];
                    self.rx_data_idx += 1;
                } else {
                    vprint!(
                        "ExtractPhyInput: {}***Error --- packet overflow at node {}{}\n",
                        self.fmterrstr(),
                        self.thisnode,
                        self.fmtnormstr()
                    );
                    self.port.stop(PVH_FATAL);
                    return;
                }

                // If we've reached the end of a packet...
                if li == END || li == EDB {
                    // Mark buffer with terminations, then shrink to the actual size
                    let mut p = self.p_rx_pkt_data.take().expect("an active RX packet has a buffer");
                    p.data[self.rx_data_idx as usize] = PKT_TERM;
                    self.rx_data_idx += 1;
                    p.data.truncate(self.rx_data_idx as usize);

                    let d = &p.data;
                    p.next = None;
                    p.seq = if i32::from(d[0]) == SDP {
                        DLLP_SEQ_ID
                    } else {
                        ((((i32::from(at(d, 1))) & 0xff) << 8) | ((i32::from(at(d, 2))) & 0xff)) & 0xfff
                    };
                    p.retry = 0;
                    // Length[9:8] live in data[5] bits 1:0; only TLPs WITH data have a meaningful payload length (on a
                    // dataless TLP Length=0 means NO data).
                    p.byte_count = if i32::from(d[0]) == SDP {
                        8
                    } else if u32::from(at(d, TLP_TYPE_BYTE_OFFSET)) & TL_TYPE_WRITE != 0 {
                        4 * get_tlp_length(d)
                    } else {
                        0
                    };
                    p.time_stamp = self.get_cycle_count();

                    self.rx_active = false;

                    let id = self.pkts.alloc(p);
                    self.process_input(id, (li == EDB) as i32);
                    if self.port.stopped() {
                        return;
                    }
                }
            }
        }

        self.disp_raw(&linkin, 1);

        // Keep track of time
        self.ticks_since_reset = self.ticks_since_reset.wrapping_add(1);

        // Check ContDisp
        self.check_cont_disp();
        if self.port.stopped() {
            return;
        }

        // Check completion delay queue
        self.check_delay_queue();

        // Update Rx consumption counts
        if self.usrconf.disable_fc == 0 {
            self.update_consumed_fc();
        }

        // Check Skip requirements
        self.check_skips();
    }

    // C: pcie_utils.c:TxFcInitInt
    /// Transmit the flow control initialisation DLLPs (InitFC1 until FI1, then InitFC2 until FI2 and at least
    /// `FC_INIT_SENT_MIN` sets), with `INITFC_DELAY` idle ticks between sets.
    pub async fn tx_fc_init_int(&mut self) {
        let hdr = |s: &Self, t: usize| s.usrconf.init_fc_hdr_cr[0][t] as i32;
        let dat = |s: &Self, t: usize| s.usrconf.init_fc_data_cr[0][t] as i32;

        while self.flwcntl.fc_state[0] == c::INITFC_IDLE as u32 {
            self.send_fc(c::DL_INITFC1_P as i32, 0, hdr(self, FC_POST), dat(self, FC_POST), true).await;
            self.send_fc(c::DL_INITFC1_NP as i32, 0, hdr(self, FC_NONPOST), dat(self, FC_NONPOST), true).await;
            self.send_fc(c::DL_INITFC1_CPL as i32, 0, hdr(self, FC_CMPL), dat(self, FC_CMPL), false).await;
            if c::INITFC_DELAY != 0 {
                self.send_idle(c::INITFC_DELAY as i32).await;
            }
            self.flwcntl.fc_init_count[0] = self.flwcntl.fc_init_count[0].wrapping_add(1);
        }

        while self.flwcntl.fc_state[0] == c::INITFC_FI1 as u32 || self.flwcntl.fc_state[0] == c::INITFC_FI2 as u32 {
            self.send_fc(c::DL_INITFC2_P as i32, 0, hdr(self, FC_POST), dat(self, FC_POST), true).await;
            self.send_fc(c::DL_INITFC2_NP as i32, 0, hdr(self, FC_NONPOST), dat(self, FC_NONPOST), true).await;
            self.send_fc(c::DL_INITFC2_CPL as i32, 0, hdr(self, FC_CMPL), dat(self, FC_CMPL), false).await;
            if c::INITFC_DELAY != 0 {
                self.send_idle(c::INITFC_DELAY as i32).await;
            }
            self.flwcntl.fc_init_count[0] = self.flwcntl.fc_init_count[0].wrapping_add(1);

            // Ensure that at least one InitFC2 set is transmitted, even if at INITFC_FI2 already
            if self.flwcntl.fc_state[0] == c::INITFC_FI2 as u32 && self.flwcntl.fc_init_count[0] >= c::FC_INIT_SENT_MIN as u32 {
                break;
            }
        }
    }

    // C: pcie_utils.c:RxFcInit
    /// Record a received InitFC1/InitFC2 DLLP and advance the flow control initialisation state (spec 3.4.1).
    pub fn rx_fc_init(&mut self, type_: i32, hdrval: i32, dataval: i32) {
        let t = i64::from(type_);
        let flw = &mut self.flwcntl;
        let idle = c::INITFC_IDLE as u32;

        if t == c::DL_INITFC1_P || t == c::DL_INITFC2_P {
            flw.rx_fc_state[0] |= c::RCVD_P as u32;
            // Only update flow control credits when no FI flag set
            if flw.fc_state[0] == idle {
                flw.flow_cntl_hdr_credits[0][FC_POST] = hdrval as u32;
                flw.flow_cntl_data_credits[0][FC_POST] = dataval as u32;
            }
        }

        if t == c::DL_INITFC1_NP || t == c::DL_INITFC2_NP {
            flw.rx_fc_state[0] |= c::RCVD_NP as u32;
            if flw.fc_state[0] == idle {
                flw.flow_cntl_hdr_credits[0][FC_NONPOST] = hdrval as u32;
                flw.flow_cntl_data_credits[0][FC_NONPOST] = dataval as u32;
            }
        }

        if t == c::DL_INITFC1_CPL || t == c::DL_INITFC2_CPL {
            flw.rx_fc_state[0] |= c::RCVD_CPL as u32;
            if flw.fc_state[0] == idle {
                flw.flow_cntl_hdr_credits[0][FC_CMPL] = hdrval as u32;
                flw.flow_cntl_data_credits[0][FC_CMPL] = dataval as u32;
            }
        }

        // FI1 (spec 3.4.1): set once one of EACH InitFC1 type has been recorded.
        if flw.rx_fc_state[0] == c::RCVD_ALL as u32 && flw.fc_state[0] == idle {
            flw.fc_state[0] = c::INITFC_FI1 as u32;
            flw.fc_init_count[0] = 0;
            flw.rx_fc_state[0] = 0;
        }

        // FI2 (spec 3.4.1): set on receipt of ANY SINGLE InitFC2. (Receipt of any UpdateFC or TLP while in FI1 also sets FI2
        // per spec; those hooks share fc_init_note_fi2_trigger.)
        if flw.fc_state[0] == c::INITFC_FI1 as u32 && (t == c::DL_INITFC2_P || t == c::DL_INITFC2_NP || t == c::DL_INITFC2_CPL) {
            flw.fc_state[0] = c::INITFC_FI2 as u32;
            flw.fc_init_count[0] = 0;
            flw.rx_fc_state[0] = 0;
        }
    }

    // C: pcie_utils.c:FcInitNoteFi2Trigger
    /// Spec 3.4.1: receipt of any UpdateFC or any TLP while in FC_INIT2 (our FI1) completes flow-control initialisation.
    pub(crate) fn fc_init_note_fi2_trigger(&mut self) {
        let flw = &mut self.flwcntl;
        if flw.fc_state[0] == c::INITFC_FI1 as u32 {
            flw.fc_state[0] = c::INITFC_FI2 as u32;
            flw.fc_init_count[0] = 0;
            flw.rx_fc_state[0] = 0;
        }
    }
}

// displink.c's display format strings (C globals `fmterrstr`, `fmtnormstr`, set by `ConfigDispFormat`): per-node state of
// `displink::DispState` (PORTING.md section 6).
impl Engine {
    /// C `fmterrstr`.
    pub(crate) fn fmterrstr(&self) -> &str {
        &self.displink_x.fmterrstr
    }
    /// C `fmtnormstr`.
    pub(crate) fn fmtnormstr(&self) -> &str {
        &self.displink_x.fmtnormstr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Params;
    use crate::exec::{Port, Runner};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// An engine on a wrapper whose program does nothing (the port is captured while the runner builds it).
    fn engine() -> (Runner, Engine) {
        let slot: Rc<RefCell<Option<Port>>> = Rc::new(RefCell::new(None));
        let s2 = slot.clone();
        let r = Runner::new(Params { node: 0, link_width: 1, ..Default::default() }, move |port: Port| {
            *s2.borrow_mut() = Some(port);
            async {}
        });
        let port = slot.borrow_mut().take().unwrap();
        (r, Engine::new(port))
    }

    // Expected values below were produced by the oracle C (the functions of pcie_utils.c and codec.c's PciCrc/Bitrev8
    // compiled from the oracle source), never by this port.

    #[test]
    fn calc_new_rand_matches_c() {
        let (_r, mut e) = engine();
        assert_eq!(e.calc_new_rand(1), 0x04c11db7);
        assert_eq!(e.calc_new_rand(0), 0);
        assert_eq!(e.calc_new_rand(0xdeadbeef), 0x46dec763);
        assert_eq!(e.calc_new_rand(12345), 0xc60930aa);
    }

    #[test]
    fn byte_parity_table_matches_parity_array_init() {
        // first two rows of PARITY_ARRAY_INIT
        let row0 = [0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 1, 1, 0];
        let row1 = [1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1];
        assert_eq!(BYTE_PARITY[..16], row0);
        assert_eq!(BYTE_PARITY[16..32], row1);
    }

    #[test]
    fn calc_be_matches_c() {
        let (_r, mut e) = engine();
        let v = [
            ((0, 4), 0x0f),
            ((1, 1), 0x02),
            ((2, 2), 0x0c),
            ((3, 1), 0x08),
            ((0, 1), 0x01),
            ((1, 8), 0x1e),
            ((0, 8), 0xff),
            ((3, 2), 0x18),
            ((2, 7), 0x1c),
            ((0, 0), 0x00),
            ((1, 0), 0x00),
            ((0, 4096), 0xff),
            ((3, 4093), 0xf8),
        ];
        for ((a, l), want) in v {
            assert_eq!(e.calc_be(a, l), want, "CalcBe({a}, {l})");
        }
    }

    #[test]
    fn calc_lo_addr_matches_c() {
        let (_r, mut e) = engine();
        let want = [0, 0, 1, 0, 2, 0, 1, 0, 3, 0, 1, 0, 2, 0, 1, 0];
        for (f, w) in want.iter().enumerate() {
            assert_eq!(e.calc_lo_addr(f as i32), *w, "CalcLoAddr({f})");
        }
    }

    #[test]
    fn calc_byte_count_matches_c() {
        let (_r, mut e) = engine();
        let v = [
            ((1, 0xf, 0), 4),
            ((1, 0x9, 0), 4),
            ((1, 0x5, 0), 3),
            ((1, 0xa, 0), 3),
            ((1, 0x6, 0), 2),
            ((1, 0x3, 0), 2),
            ((1, 0xc, 0), 2),
            ((1, 0x1, 0), 1),
            ((1, 0x2, 0), 1),
            ((1, 0x0, 0), 1),
            ((2, 0xf, 0xf), 8),
            ((2, 0xe, 0x7), 6),
            ((4, 0xc, 0x3), 12),
            ((4, 0x8, 0x1), 10),
            ((3, 0xf, 0x1), 9),
            ((0, 0xf, 0x0), 4),
            ((1024, 0xf, 0xf), 4096),
        ];
        for ((l, f, b), want) in v {
            assert_eq!(e.calc_byte_count(l, f, b), want, "CalcByteCount({l}, {f:x}, {b:x})");
        }
    }

    #[test]
    fn check_credits_matches_c() {
        let (_r, mut e) = engine();
        assert_eq!(e.check_credits(0, 3, 32, 100, 31, 99, 4), 1);
        assert_eq!(e.check_credits(0, 3, 32, 100, 32, 99, 4), 0);
        assert_eq!(e.check_credits(0, 3, 0, 0, 5, 5, 4096), 1);
        assert_eq!(e.check_credits(0, 1, 32, 100, 0, 0, 4), 0);
        assert_eq!(e.check_credits(1, 0, 0, 0, 0, 0, 0), 1);
        assert_eq!(e.check_credits(0, 3, 32, 100, 0, 99, 5), 0);
        assert_eq!(e.check_credits(0, 3, 32, 100, 0, 98, 5), 1);
    }

    #[test]
    fn dllp_template_and_crc_match_c() {
        let (_r, mut e) = engine();
        let mut ps = 0;
        let id = e.create_dllp_template(c::DL_ACK as i32, &mut ps).unwrap();
        assert_eq!(ps, 2);
        let mut d = e.pkts[id].data.clone();
        d[3] = 0x01;
        d[4] = 0x23;
        e.calc_dllp_crc(&mut d);
        assert_eq!(d, vec![0x15c, 0x0, 0x0, 0x1, 0x23, 0xe2, 0x85, 0x1fd, 0xffff]);

        let id = e.create_dllp_template(0x41, &mut ps).unwrap();
        let mut d = e.pkts[id].data.clone();
        d[2] = 0x08;
        d[3] = 0x02;
        d[4] = 0x80;
        e.calc_dllp_crc(&mut d);
        assert_eq!(d, vec![0x15c, 0x41, 0x8, 0x2, 0x80, 0xf7, 0xfd, 0x1fd, 0xffff]);
    }

    #[test]
    fn mwr32_template_and_lcrc_match_c() {
        let (_r, mut e) = engine();
        let mut ps = 0;
        // TL_MWR64 with a 32-bit address is demoted to TL_MWR32
        let id = e.create_tlp_template(c::TL_MWR64 as i32, 0x1000, 8, 0, &mut ps).unwrap();
        assert_eq!(ps, 15);
        let mut d = e.pkts[id].data.clone();
        for k in 0..8 {
            d[ps + k] = 0x10 + k as PktData;
        }
        d[1] = 0;
        d[2] = 7;
        e.calc_lcrc(&mut d);
        assert_eq!(
            d,
            vec![
                0x1fb, 0x0, 0x7, 0x40, 0x0, 0x0, 0x2, 0x0, 0x0, 0x0, 0xff, 0x0, 0x0, 0x10, 0x0, 0x10, 0x11, 0x12, 0x13, 0x14,
                0x15, 0x16, 0x17, 0xf7, 0x73, 0xdb, 0xb4, 0x1fd, 0xffff
            ]
        );
        // a frame with a valid LCRC is recognised as such
        assert_eq!(e.flit_lcrc_ok(&mut d.clone()), 1);
        let mut bad = d.clone();
        bad[20] ^= 1;
        assert_eq!(e.flit_lcrc_ok(&mut bad), 0);
        // and is never stripped
        let mut s = d.clone();
        assert_eq!(e.strip_flit_fec(&mut s), 0);
        assert_eq!(s, d);
    }

    #[test]
    fn mwr64_digest_template_ecrc_and_lcrc_match_c() {
        let (_r, mut e) = engine();
        let mut ps = 0;
        let id = e.create_tlp_template(c::TL_MWR64 as i32, 0x12_3456_789a, 5, 1, &mut ps).unwrap();
        assert_eq!(ps, 21);
        let mut d = e.pkts[id].data.clone();
        for k in 0..5 {
            d[ps + k] = 0xa0 + k as PktData;
        }
        e.calc_ecrc(&mut d);
        e.calc_lcrc(&mut d);
        assert_eq!(
            d,
            vec![
                0x1fb, 0x0, 0x0, 0x60, 0x0, 0x80, 0x2, 0x0, 0x0, 0x0, 0x7c, 0x0, 0x0, 0x0, 0x12, 0x34, 0x56, 0x78, 0x98, 0x0,
                0x0, 0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0x0, 0xca, 0xae, 0xe5, 0xf, 0x7e, 0xc, 0x5f, 0x64, 0x1fd, 0xffff
            ]
        );
    }

    #[test]
    fn cpl_cfg_msg_and_zero_length_templates_match_c() {
        let (_r, mut e) = engine();
        let mut ps = 0;
        let id = e.create_tlp_template(c::TL_CPLD as i32, 0x13, 6, 0, &mut ps).unwrap();
        assert_eq!(ps, 18);
        let mut want = vec![0x1fb, 0x0, 0x0, 0x4a, 0x0, 0x0, 0x3, 0x0, 0x0, 0x0, 0x6, 0x0, 0x0, 0x0, 0x13];
        want.extend([0; 16]);
        want.extend([0x1fd, 0xffff]);
        assert_eq!(e.pkts[id].data, want);

        let id = e.create_tlp_template(c::TL_CFGWR0 as i32, 0x1234c, 4, 0, &mut ps).unwrap();
        assert_eq!(ps, 15);
        assert_eq!(
            e.pkts[id].data,
            vec![
                0x1fb, 0x0, 0x0, 0x44, 0x0, 0x0, 0x1, 0x0, 0x0, 0x0, 0xf, 0x0, 0x0, 0x123, 0x4c, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0,
                0x0, 0x0, 0x1fd, 0xffff
            ]
        );

        let id = e.create_tlp_template(0x34, 0, 0, 0, &mut ps).unwrap();
        assert_eq!(ps, 19);
        let mut want = vec![0x1fb, 0x0, 0x0, 0x34];
        want.extend([0; 19]);
        want.extend([0x1fd, 0xffff]);
        assert_eq!(e.pkts[id].data, want);

        let id = e.create_tlp_template(c::TL_MRD64 as i32, 0x2001, 0, 0, &mut ps).unwrap();
        assert_eq!(ps, 16);
        assert_eq!(
            e.pkts[id].data,
            vec![0x1fb, 0x0, 0x0, 0x0, 0x0, 0x0, 0x1, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x20, 0x0, 0x0, 0x0, 0x0, 0x0, 0x1fd, 0xffff]
        );
    }

    #[test]
    fn calc_new_rx_credits_wraps_to_an_absolute_count() {
        let (_r, mut e) = engine();
        // 12-bit data credits: current 0xffe, peer advertises 0x003 -> one wrap
        assert_eq!(e.calc_new_rx_credits(0x003, 0xffe, 0xfff, 0), 0x1003);
        // no wrap
        assert_eq!(e.calc_new_rx_credits(0x010, 0x008, 0xfff, 0), 0x010);
        // 8-bit header credits: current 0x1f0, advertised 0x05 -> 0x205 (exactly 21 outstanding)
        assert_eq!(e.calc_new_rx_credits(0x05, 0x1f0, 0xff, 1), 0x205);
        // exactly 127 outstanding is legal
        assert_eq!(e.calc_new_rx_credits(0x7f, 0x00, 0xff, 1), 0x7f);
        assert!(!e.port.stopped());
    }

    #[test]
    fn ack_nak_field_validity_and_superseding() {
        let (_r, mut e) = engine();
        e.curr_ack = NULLACK;
        e.curr_nak = NULLACK;
        e.seq = 10; // last transmitted = 9
        e.ackd_seq = -1;
        assert_eq!(e.ack_nak_field_valid(9), 1);
        assert_eq!(e.ack_nak_field_valid(0), 1);
        e.ackd_seq = 3;
        assert_eq!(e.ack_nak_field_valid(3), 1);
        assert_eq!(e.ack_nak_field_valid(4), 1);
        assert_eq!(e.ack_nak_field_valid(9), 1);
        assert_eq!(e.ack_nak_field_valid(2), 0);
        assert_eq!(e.ack_nak_field_valid(10), 0);
        // sequence wrap: seq 2 (last tx 1), ackd 0xffe
        e.seq = 2;
        e.ackd_seq = 0xffe;
        assert_eq!(e.ack_nak_field_valid(0xfff), 1);
        assert_eq!(e.ack_nak_field_valid(1), 1);
        assert_eq!(e.ack_nak_field_valid(2), 0);

        e.seq = 10;
        e.ackd_seq = 3;
        e.nak_pkt(6);
        assert_eq!(e.curr_nak, 6);
        e.nak_pkt(8); // later than the outstanding Nak: kept at 6
        assert_eq!(e.curr_nak, 6);
        e.ack_pkt(5); // earlier than the Nak: recorded
        assert_eq!((e.curr_ack, e.curr_nak), (5, 6));
        e.ack_pkt(6); // equal to the Nak: does not supersede it
        assert_eq!((e.curr_ack, e.curr_nak), (5, 6));
        e.ack_pkt(7); // strictly later: supersedes
        assert_eq!((e.curr_ack, e.curr_nak), (7, NULLACK));
    }

    #[test]
    fn fc_init_states_follow_spec_3_4_1() {
        let (_r, mut e) = engine();
        e.rx_fc_init(c::DL_INITFC1_P as i32, 32, 1008);
        e.rx_fc_init(c::DL_INITFC1_NP as i32, 32, 1);
        assert_eq!(e.flwcntl.fc_state[0], c::INITFC_IDLE as u32);
        assert_eq!(e.flwcntl.rx_fc_state[0], 3);
        e.rx_fc_init(c::DL_INITFC1_CPL as i32, 0, 0);
        assert_eq!(e.flwcntl.fc_state[0], c::INITFC_FI1 as u32);
        assert_eq!(e.flwcntl.rx_fc_state[0], 0);
        assert_eq!(e.flwcntl.flow_cntl_hdr_credits[0], [32, 32, 0]);
        assert_eq!(e.flwcntl.flow_cntl_data_credits[0], [1008, 1, 0]);
        // credits are not updated once FI1 is set
        e.rx_fc_init(c::DL_INITFC1_P as i32, 7, 7);
        assert_eq!(e.flwcntl.flow_cntl_hdr_credits[0][FC_POST], 32);
        // any single InitFC2 sets FI2
        e.flwcntl.fc_init_count[0] = 5;
        e.rx_fc_init(c::DL_INITFC2_NP as i32, 0, 0);
        assert_eq!(e.flwcntl.fc_state[0], c::INITFC_FI2 as u32);
        assert_eq!(e.flwcntl.fc_init_count[0], 0);

        // an UpdateFC or TLP while FI1 also sets FI2
        e.flwcntl.fc_state[0] = c::INITFC_FI1 as u32;
        e.fc_init_note_fi2_trigger();
        assert_eq!(e.flwcntl.fc_state[0], c::INITFC_FI2 as u32);
        e.flwcntl.fc_state[0] = c::INITFC_IDLE as u32;
        e.fc_init_note_fi2_trigger();
        assert_eq!(e.flwcntl.fc_state[0], c::INITFC_IDLE as u32);
    }

    #[test]
    fn rx_flow_control_counts_credits_per_type() {
        let (_r, mut e) = engine();
        e.flwcntl.consumed_hdr_credits[0] = [32, 32, 0];
        e.flwcntl.consumed_data_credits[0] = [1008, 1, 0];
        e.process_rx_flow_control(c::TL_MWR32 as i32, 9); // 1 hdr, 3 data credits (DW)
        e.process_rx_flow_control(0x73, 4); // MsgD with routing bits: 1 hdr, 1 data
        e.process_rx_flow_control(c::TL_MRD64 as i32, 64); // non-posted header only
        e.process_rx_flow_control(c::TL_CPLD as i32, 16); // infinite completion credits: not counted
        assert_eq!(e.flwcntl.rx_hdr_credits[0], [2, 1, 0]);
        assert_eq!(e.flwcntl.rx_data_credits[0], [4, 0, 0]);
        e.process_rx_flow_control(c::TL_IOWR as i32, 4); // default: NP header + data
        assert_eq!(e.flwcntl.rx_hdr_credits[0], [2, 2, 0]);
        assert_eq!(e.flwcntl.rx_data_credits[0], [4, 1, 0]);
        assert!(!e.port.stopped());
    }

    #[test]
    fn transmit_queue_links_and_holders() {
        let (_r, mut e) = engine();
        let a = e.pkts.alloc(Pkt::default());
        let b = e.pkts.alloc(Pkt::default());
        let cc = e.pkts.alloc(Pkt::default());
        e.add_pkt_to_queue(a);
        assert_eq!((e.head_p, e.send_p, e.end_p), (Some(a), Some(a), Some(a)));
        assert_eq!(e.pkts[ACK_HOLDER].next, None);
        e.send_p = None; // all sent
        e.add_pkt_to_queue(b);
        assert_eq!((e.head_p, e.send_p, e.end_p), (Some(a), Some(b), Some(b)));
        assert_eq!(e.pkts[a].next, Some(b));
        assert_eq!(e.pkts[ACK_HOLDER].next, Some(b));
        assert_eq!(e.pkts[NAK_HOLDER].next, Some(b));
        e.add_pkt_to_queue(cc);
        assert_eq!((e.head_p, e.send_p, e.end_p), (Some(a), Some(b), Some(cc)));
        assert_eq!(e.pkts[b].next, Some(cc));
        assert_eq!(e.pkts[ACK_HOLDER].next, Some(b));
    }

    #[test]
    fn delay_queue_sorts_by_time_then_order_and_releases_due_packets() {
        let (_r, mut e) = engine();
        let mk = |e: &mut Engine, ts: u32| e.pkts.alloc(Pkt { time_stamp: ts, seq: 5, ..Default::default() });
        let p30 = mk(&mut e, 30);
        let p10 = mk(&mut e, 10);
        let p20a = mk(&mut e, 20);
        let p20b = mk(&mut e, 20);
        for p in [p30, p10, p20a, p20b] {
            e.add_pkt_to_queue_delay(p);
        }
        let mut order = Vec::new();
        let mut q = e.cpl_head_p;
        while let Some(p) = q {
            order.push(p);
            q = e.pkts[p].next;
        }
        assert_eq!(order, vec![p10, p20a, p20b, p30]);
        assert_eq!(e.cpl_end_p, Some(p30));
        assert_eq!(e.pcie_compare(p20a, p20b), -1);
        assert_eq!(e.pcie_compare(p30, p10), 1);
        assert_eq!(e.pcie_compare(p10, p10), 0);

        e.ticks_since_reset = 20;
        e.check_delay_queue();
        assert_eq!(e.cpl_head_p, Some(p30));
        assert_eq!((e.head_p, e.end_p), (Some(p10), Some(p20b)));
        assert_eq!(e.pkts[p10].next, Some(p20a));
    }

    #[test]
    fn delay_queue_restamps_unsequenced_completions() {
        let (_r, mut e) = engine();
        let mut ps = 0;
        let id = e.create_tlp_template(c::TL_MWR64 as i32, 0x1000, 8, 0, &mut ps).unwrap();
        e.pkts[id].seq = -2;
        e.seq = 0x107;
        e.add_pkt_to_queue_delay(id);
        e.check_delay_queue();
        let p = &e.pkts[id];
        assert_eq!(p.seq, 0x107);
        assert_eq!(e.seq, 0x108);
        assert_eq!(&p.data[..3], &[0x1fb, 0x1, 0x07]);
        let mut d = p.data.clone();
        assert_eq!(e.flit_lcrc_ok(&mut d), 1);
    }

    #[test]
    fn strip_flit_fec_rolls_back_a_frame_that_is_not_flit_framed() {
        let (_r, mut e) = engine();
        let mut ps = 0;
        let id = e.create_tlp_template(c::TL_MWR64 as i32, 0x1000, 8, 0, &mut ps).unwrap();
        let mut d = e.pkts[id].data.clone();
        e.calc_lcrc(&mut d);
        d[ps] ^= 0x40; // corrupt: LCRC no longer validates, but the frame was never striped
        let before = d.clone();
        assert_eq!(e.strip_flit_fec(&mut d), 0);
        assert_eq!(d, before);
    }

    #[test]
    fn check_skips_schedules_after_the_interval() {
        let (_r, mut e) = engine();
        e.usrconf.skip_interval = 1180;
        e.ticks_since_reset = 1180;
        e.check_skips();
        assert_eq!(e.skip_scheduled, 0);
        e.ticks_since_reset = 1181;
        e.check_skips();
        assert_eq!((e.skip_scheduled, e.last_tx_skip_time), (1, 1181));
        assert_eq!(e.skip_os_index, 0);
    }

    #[test]
    fn process_os_counts_events_without_a_callback_and_defers_to_one() {
        let (_r, mut e) = engine();
        e.process_os(2, 0, None);
        e.process_os(2, 0, None);
        assert_eq!(e.linkevent.flagged_idle[2], 2);

        let seen = Rc::new(RefCell::new(Vec::new()));
        let s2 = seen.clone();
        e.vuser_os_cb = Some(Box::new(move |t, l, ts| s2.borrow_mut().push((t, l, ts.map(|t| t.linknum)))));
        let ts = Ts { linknum: 7, ..Default::default() };
        e.process_os(1, TS1_ID, Some(ts));
        e.process_os(3, 0, None);
        assert_eq!(*seen.borrow(), vec![(TS1_ID, 1, Some(7)), (0, 3, None)]);
        assert!(e.vuser_os_cb.is_some());
        assert_eq!(e.linkevent.ts1_count[1], 0);
    }

    #[test]
    fn helpers_follow_the_pcie_h_macros() {
        assert!(seq_le(0xffe, 1));
        assert!(!seq_le(1, 0xffe));
        assert!(!seq_lt(5, 5));
        assert!(seq_lt(0xfff, 0));
        assert!(is_gen3_plus(c::TS_DATA_RATE_GEN3 as i32 | 0x80));
        assert!(!is_gen3_plus(c::TS_DATA_RATE_GEN2 as i32));
        let d: Vec<PktData> = vec![0x15c, 0x40, 0x08, 0x42, 0x80];
        assert_eq!(get_hdr_fc(&d), 0x21);
        assert_eq!(get_data_fc(&d), 0x280);
        assert_eq!(MAX_RX_PKT_SIZE, 4125 + 17 * 12);
        let t: Vec<PktData> = vec![0x1fb, 0, 0, 0x40, 0, 0x80, 0x00, 0, 0];
        assert_eq!(get_tlp_length(&t), 1024);
        assert_eq!(tlp_has_digest(&t), 1);
    }
}
