// SPDX-License-Identifier: GPL-3.0-or-later
//! C: flit_dlp.h (the 6 DLP bytes of every Gen6 flit; header-only in C). Port: group A2 (PORTING.md).
//!
//! PCIe 6.0 4.2.3.4.2 pp.359-360, Table 4-16 "Flit Types", Table 4-17 "DLP Bytes in the Flit" p.361, Figure 4-30.
//!
//! DLP0: bits 7:6 Flit Usage (00b IDLE/NOP, 01b Payload), bit 5 Prior Flit was Payload, bit 4 Type of DLLP Payload (0 = DLLP
//! in DLP2..5, 1 = Optimized_Update_FC), bits 3:2 Replay Command, bits 1:0 Flit Sequence Number [9:8]. DLP1 = Flit Sequence
//! Number [7:0] (10 bits total, mod 1024). DLP2..DLP5 are the full 32-bit DLLP payload. Table 4-16: an IDLE flit is all
//! zero; a NOP flit has usage 00b, replay 00b and sequence NEXT_TX_FLIT_SEQ_NUM - 1 (it consumes no sequence number); a
//! payload flit has usage 01b and sequence != 0 when the replay command is 00b.

/// DLP0 Flit Usage shift.
pub const DLP_USAGE_SHIFT: i32 = 6;
/// DLP0 Flit Usage mask.
pub const DLP_USAGE_MASK: i32 = 0xC0;
/// DLP0 bit 5: prior flit was payload.
pub const DLP_PRIOR_PAYLOAD_BIT: i32 = 0x20;
/// DLP0 bit 4: DLLP payload type.
pub const DLP_DLLP_TYPE_BIT: i32 = 0x10;
/// DLP0 Replay Command shift.
pub const DLP_REPLAY_SHIFT: i32 = 2;
/// DLP0 Replay Command mask.
pub const DLP_REPLAY_MASK: i32 = 0x0C;

/// Flit Usage 00b: IDLE or NOP flit.
pub const DLP_USAGE_IDLE_NOP: i32 = 0x0;
/// Flit Usage 01b: payload flit.
pub const DLP_USAGE_PAYLOAD: i32 = 0x1;

/// Replay Command 00b: explicit sequence number of the transmitted flit.
pub const DLP_REPLAY_EXPLICIT: i32 = 0x0;
/// Replay Command 01b: Ack, sequence = last valid flit received.
pub const DLP_REPLAY_ACK: i32 = 0x1;
/// Replay Command 10b: Nak, replay all unacknowledged.
pub const DLP_REPLAY_NAK_ALL: i32 = 0x2;
/// Replay Command 11b: Nak, replay a single flit (sequence + 1).
pub const DLP_REPLAY_NAK_ONE: i32 = 0x3;

/// Flit Sequence Number width in bits.
pub const DLP_SEQ_BITS: i32 = 10;
/// Flit Sequence Number mask.
pub const DLP_SEQ_MASK: u32 = 0x3FF;
/// Flit Sequence Number modulus.
pub const DLP_SEQ_MOD: u32 = 1024;

/// Decoded view of the 6 DLP bytes (C `FlitDlp_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlitDlp {
    /// `DLP_USAGE_*`.
    pub usage: i32,
    /// 0/1.
    pub prior_payload: i32,
    /// 0 = DLLP in DLP2..5, 1 = Optimized_Update_FC.
    pub dllp_is_optfc: i32,
    /// `DLP_REPLAY_*`.
    pub replay_cmd: i32,
    /// 10-bit Flit Sequence Number.
    pub seq: u32,
    /// 32-bit DLLP payload (DLP2..DLP5).
    pub dllp: u32,
}

// C: flit_dlp.h:FlitDlpEncode
/// Render a `FlitDlp` into the 6 DLP bytes (seq[9:8] -> DLP0[1:0], seq[7:0] -> DLP1, the 32-bit DLLP payload -> DLP2 (MSB)
/// .. DLP5 (LSB)).
pub fn flit_dlp_encode(d: &FlitDlp, dlp: &mut [u8; 6]) {
    let seq = d.seq & DLP_SEQ_MASK;
    let dllp = d.dllp;

    dlp[0] = (((d.usage << DLP_USAGE_SHIFT) & DLP_USAGE_MASK) as u32
        | if d.prior_payload != 0 { DLP_PRIOR_PAYLOAD_BIT as u32 } else { 0 }
        | if d.dllp_is_optfc != 0 { DLP_DLLP_TYPE_BIT as u32 } else { 0 }
        | ((d.replay_cmd << DLP_REPLAY_SHIFT) & DLP_REPLAY_MASK) as u32
        | ((seq >> 8) & 0x3)) as u8;
    dlp[1] = (seq & 0xFF) as u8;
    dlp[2] = ((dllp >> 24) & 0xFF) as u8;
    dlp[3] = ((dllp >> 16) & 0xFF) as u8;
    dlp[4] = ((dllp >> 8) & 0xFF) as u8;
    dlp[5] = (dllp & 0xFF) as u8;
}

// C: flit_dlp.h:FlitDlpDecode
/// Parse the 6 DLP bytes back into a `FlitDlp`.
pub fn flit_dlp_decode(dlp: &[u8; 6], d: &mut FlitDlp) {
    d.usage = (dlp[0] as i32 & DLP_USAGE_MASK) >> DLP_USAGE_SHIFT;
    d.prior_payload = if dlp[0] as i32 & DLP_PRIOR_PAYLOAD_BIT != 0 { 1 } else { 0 };
    d.dllp_is_optfc = if dlp[0] as i32 & DLP_DLLP_TYPE_BIT != 0 { 1 } else { 0 };
    d.replay_cmd = (dlp[0] as i32 & DLP_REPLAY_MASK) >> DLP_REPLAY_SHIFT;

    d.seq = ((((dlp[0] as u32) & 0x3) << 8) | dlp[1] as u32) & DLP_SEQ_MASK;

    d.dllp = ((dlp[2] as u32) << 24) | ((dlp[3] as u32) << 16) | ((dlp[4] as u32) << 8) | dlp[5] as u32;
}

// C: flit_dlp.h:FlitDlpIdle
/// IDLE flit: all zero (usage 00b, sequence 0, replay 00b).
pub fn flit_dlp_idle(dlp: &mut [u8; 6]) {
    *dlp = [0; 6];
}

// C: flit_dlp.h:FlitDlpNop
/// NOP flit: usage 00b, replay 00b, sequence = `next_tx_seq - 1` (mod 1024); a NOP flit consumes no sequence number
/// (footnote 56).
pub fn flit_dlp_nop(next_tx_seq: u32, dlp: &mut [u8; 6]) {
    let d = FlitDlp {
        usage: DLP_USAGE_IDLE_NOP,
        replay_cmd: DLP_REPLAY_EXPLICIT,
        seq: next_tx_seq.wrapping_add(DLP_SEQ_MOD - 1) & DLP_SEQ_MASK,
        ..FlitDlp::default()
    };
    flit_dlp_encode(&d, dlp);
}

// C: flit_dlp.h:FlitDlpPayload
/// Payload flit with an explicit sequence number (replay 00b). Table 4-16: sequence != 0 with replay 00b (sequence 0 is IDLE).
pub fn flit_dlp_payload(seq: u32, dlp: &mut [u8; 6]) {
    let d = FlitDlp {
        usage: DLP_USAGE_PAYLOAD,
        prior_payload: 1,
        replay_cmd: DLP_REPLAY_EXPLICIT,
        seq: seq & DLP_SEQ_MASK,
        ..FlitDlp::default()
    };
    flit_dlp_encode(&d, dlp);
}

// C: flit_dlp.h:FlitDlpAckNak
/// Ack / Nak DLP carrying the last-valid-received Flit Sequence Number (rides an IDLE/NOP flit).
pub fn flit_dlp_ack_nak(replay_cmd: i32, last_seq: u32, dlp: &mut [u8; 6]) {
    let d = FlitDlp {
        usage: DLP_USAGE_IDLE_NOP,
        replay_cmd,
        seq: last_seq & DLP_SEQ_MASK,
        ..FlitDlp::default()
    };
    flit_dlp_encode(&d, dlp);
}

/// Flit_Status 00b: none.
pub const FLIT_STATUS_NONE: u32 = 0x0;
/// Flit_Status 01b: last TLP nullified (replaces the EDB mechanism in flit mode).
pub const FLIT_STATUS_NULLIFIED: u32 = 0x1;
/// Flit_Status 10b: last TLP poisoned.
pub const FLIT_STATUS_POISONED: u32 = 0x2;

/// Optimized_Update_FC fields (Table 4-18, p.361): bit 31 indicator (must be 0), bits 30:28 VC, 27:20 shared non-posted
/// HdrFC, 19:12 shared posted HdrFC, 11:0 shared posted DataFC (C `FlitOptFc_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlitOptFc {
    /// 3 bits.
    pub vc: u32,
    /// 8 bits, Shared Non-Posted HdrFC.
    pub nprh: u32,
    /// 8 bits, Shared Posted HdrFC.
    pub prh: u32,
    /// 12 bits, Shared Posted DataFC.
    pub prd: u32,
}

// C: flit_dlp.h:FlitOptFcEncode
/// Encode an Optimized_Update_FC DLLP payload (indicator bit 31 = 0).
pub fn flit_opt_fc_encode(f: &FlitOptFc) -> u32 {
    ((f.vc & 0x7) << 28) | ((f.nprh & 0xFF) << 20) | ((f.prh & 0xFF) << 12) | (f.prd & 0xFFF)
}

// C: flit_dlp.h:FlitOptFcDecode
/// Returns 1 if `payload` is an Optimized_Update_FC (bit 31 == 0), filling `out`; 0 otherwise (it is a Flit_Marker).
pub fn flit_opt_fc_decode(payload: u32, out: &mut FlitOptFc) -> i32 {
    if payload & 0x8000_0000 != 0 {
        return 0;
    }
    out.vc = (payload >> 28) & 0x7;
    out.nprh = (payload >> 20) & 0xFF;
    out.prh = (payload >> 12) & 0xFF;
    out.prd = payload & 0xFFF;
    1
}

/// Flit_Marker fields (Table 4-19, p.362): bit 31 indicator (must be 1), bits 30:29 Flit_Status, bit 28 PTM message
/// (C `FlitMarker_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlitMarker {
    /// `FLIT_STATUS_*`.
    pub flit_status: u32,
    /// PTM message contained.
    pub ptm: i32,
}

// C: flit_dlp.h:FlitMarkerEncode
/// Encode a Flit_Marker DLLP payload (indicator bit 31 = 1).
pub fn flit_marker_encode(m: &FlitMarker) -> u32 {
    (1u32 << 31) | ((m.flit_status & 0x3) << 29) | ((if m.ptm != 0 { 1u32 } else { 0u32 }) << 28)
}

// C: flit_dlp.h:FlitMarkerDecode
/// Returns 1 if `payload` is a Flit_Marker (bit 31 == 1), filling `out`; 0 otherwise (it is an Optimized_Update_FC).
pub fn flit_marker_decode(payload: u32, out: &mut FlitMarker) -> i32 {
    if payload & 0x8000_0000 == 0 {
        return 0;
    }
    out.flit_status = (payload >> 29) & 0x3;
    out.ptm = ((payload >> 28) & 0x1) as i32;
    1
}
