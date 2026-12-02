// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PCIe Precision Time Measurement over USB4 (USB4 11.2.4): the TMU_to_PTM Parameters (11.2.4.3), their calculation from two samples with the quantization error compensation, the
//! PTM Master Time reconstruction, the PTM ResponseD Tunneled Packet of a Parameter Generator / Parameter Consumer (Figure 11-8), the PTM Request message and the conditions under
//! which a Router must not answer (11.2.4.1, 11.2.4.2).
//!
//! The TLP header bytes follow the Figure 11-8 example: B0 of the TLP header is 74h (message with data), B3 = 01h (one DW of data), header bytes 4..7 hold the Requester ID, the tag
//! and the message code 53h (ResponseD); header bytes 8..15 hold TMU_to_PTM_B (most significant byte first) and the data DW holds TMU_to_PTM_A (least significant byte first).
//! The PTM Request is the PCIe message with code 52h and no data (`defined here`: the specification text gives only the ResponseD example).

use crate::pcie;
use crate::tlp::Tlp;

/// The message codes of the PTM messages (Figure 11-8 header byte 7 for the ResponseD).
pub const MSG_REQUEST: u8 = 0x52;
pub const MSG_RESPONSE_D: u8 = 0x53;
/// TLP header byte 0 of a message with data (Figure 11-8) and of one without.
pub const FMT_TYPE_MSG_D: u8 = 0x74;
pub const FMT_TYPE_MSG: u8 = 0x34;
/// Payload length of a PTM ResponseD Tunneled Packet (Figure 11-8: Length = 1Ch).
pub const RESPONSE_D_LEN: usize = 28;

/// The TMU_to_PTM Parameters (11.2.4.3): `a` is a 32 bit fixed-point value with the binary point between bit 31 and bit 30 (value `a / 2^31`, 0 < value < 2: 0.5 is 4000_0000h, 1.5 is
/// C000_0000h), `b` the PTM Master Time
/// intercept in nanoseconds, two's complement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Params {
    pub a: u32,
    pub b: i64,
}

impl Params {
    /// The slope as a real number.
    pub fn slope(&self) -> f64 {
        self.a as f64 / (1u64 << 31) as f64
    }

    /// 11.2.4.3: A is valid when it lies in (0, 1) (bit 31 clear, not 0) or in [1, 2) (bit 31 set).
    pub fn valid(&self) -> bool {
        self.a != 0
    }
}

/// `(a * tmu) >> 31` with the 64 bit result of the multiplication kept whole (the product of a 32 bit and a 64 bit value needs 96 bits).
fn mul_a(a: u32, tmu: u64) -> i128 {
    (a as i128 * tmu as i128) >> 31
}

/// 11.2.4.3.1: the TMU_to_PTM Parameters from two samples `(tmu0, ptm0)`, `(tmu1, ptm1)` of the Nanosecond field of the TMU Host Router Time and the PTM Master Time:
/// A_ideal[63:0] = (ptm1 - ptm0) / (tmu1 - tmu0) with the binary point between bit 63 and bit 62 (value / 2^63), B_ideal = ptm1 - A_ideal * tmu1, ptm_error = ptm1 - (A_ideal[63:32] * tmu1 + B_ideal),
/// TMU_to_PTM_A = A_ideal[63:32], TMU_to_PTM_B = B_ideal + ptm_error. `None` when the samples have the same TMU time or PTM time runs backwards.
pub fn params(tmu0: u64, ptm0: u64, tmu1: u64, ptm1: u64) -> Option<Params> {
    if tmu1 <= tmu0 || ptm1 <= ptm0 {
        return None;
    }
    let a_ideal: u128 = (((ptm1 - ptm0) as u128) << 63) / (tmu1 - tmu0) as u128;
    if a_ideal >> 64 != 0 {
        return None;
    }
    let a32 = (a_ideal >> 32) as u32;
    let b_ideal: i128 = ptm1 as i128 - ((a_ideal as i128 * tmu1 as i128) >> 63);
    let ptm_error: i128 = ptm1 as i128 - (mul_a(a32, tmu1) + b_ideal);
    Some(Params { a: a32, b: (b_ideal + ptm_error) as i64 })
}

/// 11.2.4.3.2: PTM_Master_Time(t) = TMU_to_PTM_A * TMU_time(t) + TMU_to_PTM_B.
pub fn reconstruct(p: &Params, tmu_ns: u64) -> i128 {
    mul_a(p.a, tmu_ns) + p.b as i128
}

/// The five DWs of the TLP of a PTM ResponseD as they sit in the Tunneled Packet payload after the Pre-Header (first byte in bits 31:24): header DW0, DW1 (Requester ID, tag, message
/// code), TMU_to_PTM_B[63:32], TMU_to_PTM_B[31:0], and TMU_to_PTM_A as the data DW (A[7:0] is the first byte).
pub fn response_d_dws(req_id: u16, tag: u8, p: &Params) -> [u32; 5] {
    [
        u32::from_be_bytes([FMT_TYPE_MSG_D, 0, 0, 1]),
        u32::from_be_bytes([(req_id >> 8) as u8, req_id as u8, tag, MSG_RESPONSE_D]),
        (p.b as u64 >> 32) as u32,
        p.b as u64 as u32,
        u32::from_be_bytes(p.a.to_le_bytes()),
    ]
}

/// The PTM ResponseD Tunneled Packet (PDF 3) of HopID `hop` with TLP Sequence Number `seq`.
pub fn response_d(hop: u8, seq: u16, req_id: u16, tag: u8, p: &Params) -> Tlp {
    Tlp::tunneled(pcie::PDF_TLP_DLLP, hop, &pcie::tlp_bytes(&response_d_dws(req_id, tag, p), seq))
}

/// The PTM Request message (four DWs of header, no data) as a Tunneled Packet.
pub fn request(hop: u8, seq: u16, req_id: u16, tag: u8) -> Tlp {
    let dws = [u32::from_be_bytes([FMT_TYPE_MSG, 0, 0, 0]), u32::from_be_bytes([(req_id >> 8) as u8, req_id as u8, tag, MSG_REQUEST]), 0, 0];
    Tlp::tunneled(pcie::PDF_TLP_DLLP, hop, &pcie::tlp_bytes(&dws, seq))
}

/// What a PTM message packet is, from the TLP of a PDF 3 packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Request { req_id: u16 },
    ResponseD { req_id: u16, params: Params },
}

/// Why a TLP that carries a PTM message is not a valid PTM ResponseD / Request (Figure 11-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// The Tunneled Packet payload is not 28 bytes (ResponseD).
    Length,
    /// TLP header byte 0 or byte 3 is not the one of the message (74h / 01h for the ResponseD).
    Header,
    /// The LCRC of the TLP is wrong.
    Lcrc,
    /// TMU_to_PTM_A is 0.
    ParamA,
}

/// Classify the payload of a PDF 3 packet that holds exactly one TLP: `None` when it is not a PTM message (header byte 7 is neither 52h nor 53h with a message TYPE); `Some(Err)`
/// when it is one and violates Figure 11-8.
pub fn classify(payload: &[u8]) -> Option<Result<Msg, Bad>> {
    if payload.len() < 4 + 8 || payload[0] >> 4 != 0xf {
        return None;
    }
    let msg = payload[4 + 7];
    if msg != MSG_REQUEST && msg != MSG_RESPONSE_D {
        return None;
    }
    let req_id = u16::from_be_bytes([payload[4 + 4], payload[4 + 5]]);
    if msg == MSG_REQUEST {
        return Some(if payload[4] == FMT_TYPE_MSG { Ok(Msg::Request { req_id }) } else { Err(Bad::Header) });
    }
    if payload.len() != RESPONSE_D_LEN {
        return Some(Err(Bad::Length));
    }
    if payload[4] != FMT_TYPE_MSG_D || payload[4 + 3] != 1 {
        return Some(Err(Bad::Header));
    }
    let seq = (((payload[2] & 0xf) as u16) << 8) | payload[3] as u16;
    let mut crc_in = (seq & 0xfff).to_be_bytes().to_vec();
    crc_in.extend_from_slice(&payload[4..24]);
    let l = pcie::lcrc(&crc_in);
    if payload[24..28] != l.to_le_bytes() {
        return Some(Err(Bad::Lcrc));
    }
    let b = u64::from_be_bytes([payload[12], payload[13], payload[14], payload[15], payload[16], payload[17], payload[18], payload[19]]) as i64;
    let a = u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]);
    let params = Params { a, b };
    Some(if params.valid() { Ok(Msg::ResponseD { req_id, params }) } else { Err(Bad::ParamA) })
}

/// 11.2.4.1: a Parameter Generator does not answer a PTM Request while the Time Disruption bit is 1.
pub fn generator_may_answer(time_disruption: bool) -> bool {
    !time_disruption
}

/// 11.2.4.2: a Parameter Consumer does not answer while the Time Disruption bit is 1 or before it received TMU_to_PTM Parameters after the Time Disruption bit was cleared (the third
/// condition, a rule of the PCIe Specification, is the Internal PCIe Port's).
pub fn consumer_may_answer(time_disruption: bool, params_received_since_clear: bool) -> bool {
    !time_disruption && params_received_since_clear
}
