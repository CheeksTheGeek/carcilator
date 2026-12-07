// SPDX-License-Identifier: GPL-3.0-or-later
//! C: flit.c/.h (the 256-byte Gen6 flit container on the spec byte map). Port: group A2 (PORTING.md).
//!
//! Layout (PCIe 6.0 4.2.3.3 p.351 / Table 4-10 p.352): TL payload 0..235 (236 bytes), DLP0..DLP5 at 236, flit CRC at 242..249
//! (over bytes 0..241), ECC at 250..255 (over bytes 0..249). The container API carries one bounded payload per flit and
//! recovers its length from a 2-byte big-endian header at TL bytes 0..1 (container bookkeeping, NOT spec content), so the
//! payload maximum is 234. Decode order is ECC-correct FIRST, then CRC-check (spec p.352).

use crate::flit6_codec::{flit6_crc_calc, flit6_ecc_decode, flit6_ecc_encode, FLIT6_CRC_LEN};

/// Flit size in bytes.
pub const FLIT_SIZE: usize = 256;
/// Offset of the TL region.
pub const FLIT_OFF_TL: usize = 0;
/// TL region size in bytes.
pub const FLIT_TL_BYTES: usize = 236;
/// Offset of DLP0.
pub const FLIT_OFF_DLP: usize = 236;
/// DLP bytes.
pub const FLIT_DLP_BYTES: usize = 6;
/// Offset of CRC0 (CRC over bytes 0..241).
pub const FLIT_OFF_CRC: usize = 242;
/// CRC bytes.
pub const FLIT_CRC_BYTES: usize = 8;
/// Offset of the ECC bytes (covering bytes 0..249).
pub const FLIT_OFF_ECC: usize = 250;
/// ECC bytes.
pub const FLIT_ECC_BYTES: usize = 6;
/// Container-API length header bytes inside the TL area.
pub const FLIT_LEN_BYTES: usize = 2;
/// Offset of the payload inside the flit.
pub const FLIT_OFF_PAYLOAD: usize = FLIT_OFF_TL + FLIT_LEN_BYTES;
/// Largest payload `flit_pack` accepts.
pub const FLIT_PAYLOAD_MAX: usize = FLIT_TL_BYTES - FLIT_LEN_BYTES;

// C: flit.c:FlitPack
/// Pack a payload (<= 234 bytes, zero-padded) into a 256-byte flit: length header + payload into the TL area, DLP bytes
/// zeroed, 8B CRC over bytes 0..241, then the 6B ECC over bytes 0..249. A `None` payload (C NULL) leaves the payload area
/// zero. Returns 0 on success, 1 if `payload_len` is out of range.
pub fn flit_pack(tlp_dllp_payload: Option<&[u8]>, payload_len: i32, flit: &mut [u8]) -> i32 {
    if payload_len < 0 || payload_len > FLIT_PAYLOAD_MAX as i32 {
        return 1;
    }

    flit[..FLIT_SIZE].fill(0);

    flit[FLIT_OFF_TL] = (payload_len >> 8) as u8;
    flit[FLIT_OFF_TL + 1] = (payload_len & 0xFF) as u8;

    if let (true, Some(p)) = (payload_len > 0, tlp_dllp_payload) {
        flit[FLIT_OFF_PAYLOAD..FLIT_OFF_PAYLOAD + payload_len as usize].copy_from_slice(&p[..payload_len as usize]);
    }

    // 8B flit CRC over bytes [0..241], written to bytes [242..249]
    let mut crc = [0u8; FLIT6_CRC_LEN];
    flit6_crc_calc(flit, &mut crc);
    flit[FLIT_OFF_CRC..FLIT_OFF_CRC + FLIT_CRC_BYTES].copy_from_slice(&crc);

    // 6B ECC over bytes [0..249], written to bytes [250..255]
    flit6_ecc_encode(flit);

    0
}

// C: flit.c:FlitUnpack
/// Unpack a (possibly corrupted) 256-byte flit: ECC-decode in place, verify the 8B CRC, extract the payload. The optional
/// outputs (C: may be NULL) are the payload bytes (buffer >= 234), its length, the ECC-corrected byte count and the CRC
/// verdict (1 = matched after ECC). Returns 0 if the flit is good (including ECC-corrected), non-zero if the ECC flagged an
/// uncorrectable interleave or the CRC failed.
pub fn flit_unpack(
    flit: &mut [u8],
    payload_out: Option<&mut [u8]>,
    payload_len: Option<&mut i32>,
    fec_corrected: Option<&mut i32>,
    crc_ok: Option<&mut i32>,
) -> i32 {
    // 1. ECC-correct FIRST (spec p.352 decode order) ...
    let mut corrected = 0;
    let ecc_rc = flit6_ecc_decode(flit, Some(&mut corrected));

    if let Some(f) = fec_corrected {
        *f = corrected;
    }

    // 2. ... THEN the CRC check, always computed regardless of the ECC outcome.
    let mut crc_calc = [0u8; FLIT6_CRC_LEN];
    flit6_crc_calc(flit, &mut crc_calc);
    let ok = if crc_calc[..] == flit[FLIT_OFF_CRC..FLIT_OFF_CRC + FLIT_CRC_BYTES] { 1 } else { 0 };
    if let Some(c) = crc_ok {
        *c = ok;
    }

    // 3. Extract the payload (clamp length defensively).
    let mut len = ((flit[FLIT_OFF_TL] as i32) << 8) | flit[FLIT_OFF_TL + 1] as i32;
    if len > FLIT_PAYLOAD_MAX as i32 {
        len = FLIT_PAYLOAD_MAX as i32;
    }
    if let Some(l) = payload_len {
        *l = len;
    }
    if let (Some(out), true) = (payload_out, len > 0) {
        out[..len as usize].copy_from_slice(&flit[FLIT_OFF_PAYLOAD..FLIT_OFF_PAYLOAD + len as usize]);
    }

    if ecc_rc != 0 || ok == 0 {
        return 1;
    }
    0
}
