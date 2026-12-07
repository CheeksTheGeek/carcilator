// SPDX-License-Identifier: GPL-3.0-or-later
//! C: flit_stream.c/.h (Gen6 flit-mode TL byte stream: TX assembler P3, RX deframer P4). Port: group A2 (PORTING.md).
//!
//! There is no per-flit length on the wire: the 236 TL bytes of every flit are a continuous stream of TLPs, and the receiver
//! recovers boundaries by decoding each TLP's own length from its header (PCIe 6.0 4.2.3.4.1 p.357, 2.2.1.2 p.122).
//! NOP TLPs (1DW, Type 0) pad whenever the queue is dry and, once started, run to the next 4DW-aligned boundary or the flit
//! boundary (p.357); no more than 8 non-NOP TLPs (including partial ones) per flit half (first 32DW / last 27DW).
//!
//! Documented divergences kept from the C: end-to-end suffixes are not consumed (Types 128-143 are always leading 1DW
//! prefixes); Flit_Status propagation and the DLP bytes belong to Phase P5 (the DLP bytes stay zero here).

use crate::flit::{FLIT_CRC_BYTES, FLIT_OFF_CRC, FLIT_OFF_TL, FLIT_SIZE, FLIT_TL_BYTES};
use crate::flit6_codec::{flit6_crc_calc, flit6_ecc_decode, flit6_ecc_encode, FLIT6_CRC_LEN};

/// TL region geometry in DW (236 / 4 = 59).
pub const FLIT_TL_DW: usize = FLIT_TL_BYTES / 4;
/// DW in the first flit half (bytes 0..127).
pub const FLIT_HALF0_DW: usize = 32;
/// DW in the second flit half (bytes 128..235).
pub const FLIT_HALF1_DW: usize = FLIT_TL_DW - FLIT_HALF0_DW;
/// Maximum non-NOP TLPs per flit half (p.357).
pub const FLIT_MAX_TLP_PER_HALF: i32 = 8;
/// Type[7:0] of a NOP TLP.
pub const FLIT_TLP_TYPE_NOP: u8 = 0x00;
/// Largest legal single TLP in DW: 7DW header + 7DW OHC + 1024DW payload + 5DW trailer.
pub const FLIT_TLP_MAX_DW: i32 = 1043;
/// Bound on a leading 1DW prefix run.
pub const FLIT_TLP_MAX_PREFIX_DW: i32 = 8;
/// Largest legal TLP in bytes including prefixes.
pub const FLIT_TLP_MAX_BYTES: usize = ((FLIT_TLP_MAX_DW + FLIT_TLP_MAX_PREFIX_DW) * 4) as usize;
/// TX queue depth (TLPs).
pub const FLIT_TX_QDEPTH: usize = 64;
/// TX byte buffer size.
pub const FLIT_TX_BUFBYTES: usize = FLIT_TLP_MAX_BYTES * 4;
/// RX reassembly buffer size.
pub const FLIT_RX_BUFBYTES: usize = FLIT_TLP_MAX_BYTES + FLIT_TL_BYTES + 8;

// Table 2-5 "Flit Mode TLP Header Type Encodings", pp.123-130. One byte per Type[7:0]: bits[3:0] = Header Base Size (DW),
// bit 4 = "Data Payload?" is "Length" (else "n").
#[rustfmt::skip]
const FLIT6_TYPE_TBL: [u8; 256] = [
    0x01, 0x03, 0x03, 0x03, 0x03, 0x03, 0x14, 0x14,   //   0-  7
    0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03,   //   8- 15
    0x15, 0x15, 0x15, 0x15, 0x15, 0x15, 0x17, 0x17,   //  16- 23
    0x07, 0x07, 0x17, 0x17, 0x03, 0x03, 0x06, 0x06,   //  24- 31
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,   //  32- 39
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x05, 0x05,   //  40- 47
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,   //  48- 55
    0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x05, 0x05,   //  56- 63
    0x13, 0x16, 0x13, 0x16, 0x13, 0x13, 0x13, 0x13,   //  64- 71
    0x13, 0x13, 0x13, 0x13, 0x13, 0x13, 0x13, 0x04,   //  72- 79
    0x16, 0x16, 0x16, 0x16, 0x16, 0x16, 0x17, 0x17,   //  80- 87
    0x13, 0x13, 0x14, 0x13, 0x14, 0x14, 0x15, 0x15,   //  88- 95
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,   //  96-103
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,   // 104-111
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,   // 112-119
    0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14, 0x14,   // 120-127
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,   // 128-135
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,   // 136-143
    0x04, 0x04, 0x04, 0x04, 0x05, 0x05, 0x05, 0x05,   // 144-151
    0x06, 0x06, 0x06, 0x06, 0x07, 0x07, 0x07, 0x07,   // 152-159
    0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x05,   // 160-167
    0x06, 0x06, 0x07, 0x07, 0x05, 0x05, 0x06, 0x06,   // 168-175
    0x15, 0x15, 0x15, 0x15, 0x15, 0x15, 0x15, 0x15,   // 176-183
    0x15, 0x15, 0x15, 0x15, 0x15, 0x15, 0x15, 0x15,   // 184-191
    0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06,   // 192-199
    0x07, 0x07, 0x15, 0x15, 0x16, 0x16, 0x17, 0x17,   // 200-207
    0x16, 0x16, 0x16, 0x16, 0x16, 0x16, 0x16, 0x16,   // 208-215
    0x16, 0x16, 0x16, 0x16, 0x16, 0x16, 0x16, 0x16,   // 216-223
    0x04, 0x04, 0x06, 0x06, 0x14, 0x14, 0x16, 0x16,   // 224-231
    0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07,   // 232-239
    0x14, 0x14, 0x15, 0x15, 0x16, 0x16, 0x17, 0x17,   // 240-247
    0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17, 0x17,   // 248-255
];

// C: flit_stream.c:Flit6TypeHdrDw
/// Header Base size in DW for a Type[7:0] value (Table 2-5, pp.123-130).
pub fn flit6_type_hdr_dw(ty: u8) -> i32 {
    (FLIT6_TYPE_TBL[ty as usize] & 0x0F) as i32
}

// C: flit_stream.c:Flit6TypeHasPayload
/// 1 if the Type's "Data Payload?" column is "Length", 0 if "n".
pub fn flit6_type_has_payload(ty: u8) -> i32 {
    ((FLIT6_TYPE_TBL[ty as usize] >> 4) & 1) as i32
}

// C: flit_stream.c:Flit6OhcDw
/// OHC[4:0] -> DW (p.131): bit0 OHC-A (1DW), bit1 OHC-B (1DW), bit2 OHC-C (1DW), bits[4:3] = 00b none / 01b E1 (1DW) /
/// 10b E2 (2DW) / 11b E4 (4DW).
pub fn flit6_ohc_dw(ohc: u8) -> i32 {
    const E_DW: [i32; 4] = [0, 1, 2, 4];
    let mut dw = 0;
    let ohc = ohc & 0x1F;

    if ohc & 0x01 != 0 {
        dw += 1; // OHC-A
    }
    if ohc & 0x02 != 0 {
        dw += 1; // OHC-B
    }
    if ohc & 0x04 != 0 {
        dw += 1; // OHC-C
    }
    dw += E_DW[((ohc >> 3) & 0x03) as usize]; // OHC-E1/E2/E4

    dw
}

// C: flit_stream.c:Flit6TrailerDw
/// TS[2:0] -> trailer DW (pp.130-131).
pub fn flit6_trailer_dw(ts: u8) -> i32 {
    const TS_DW: [i32; 8] = [0, 1, 1, 2, 2, 3, 4, 5];
    TS_DW[(ts & 0x07) as usize]
}

// C: flit_stream.c:Flit6TlpLenDw
/// Decode the length in DW of the flit-mode TLP starting at `p[0]`, given `avail` readable bytes (`p` must hold at least
/// `avail` bytes). Returns 0 with `*len_dw` set, 1 if more bytes are needed, 2 if malformed (too long, or an unbounded
/// leading-prefix run).
pub fn flit6_tlp_len_dw(p: &[u8], avail: i32, mut len_dw: Option<&mut i32>) -> i32 {
    let mut total = 0;
    let mut pfx = 0;
    let mut p = p;
    let mut avail = avail;

    // "zero or more 1DW Local Vendor-Defined TLP prefixes" (p.122). NOP is NOT a prefix: it is a complete 1DW TLP.
    loop {
        if avail < 4 {
            return 1; // need at least a whole DW
        }

        let ty = p[0];

        if ty == FLIT_TLP_TYPE_NOP {
            // All header fields other than Type are Reserved for NOP TLPs (p.122): a NOP is exactly 1DW.
            if let Some(l) = len_dw.as_deref_mut() {
                *l = total + 1;
            }
            return 0;
        }

        if flit6_type_hdr_dw(ty) != 1 {
            break; // a real Header Base starts here
        }

        // 1DW Local prefix: consume and look at the next DW.
        total += 1;
        p = &p[4..];
        avail -= 4;

        pfx += 1;
        if pfx > FLIT_TLP_MAX_PREFIX_DW {
            return 2; // unbounded prefix run: desync
        }
    }

    {
        let ty = p[0];
        let hdr_dw = flit6_type_hdr_dw(ty);
        let ohc_dw = flit6_ohc_dw(p[1] & 0x1F); // Figure 2-6
        let ts_dw = flit6_trailer_dw(p[2] >> 5); // Figure 2-6
        let mut data_dw = 0;

        if flit6_type_has_payload(ty) != 0 {
            // Length[9:8] = byte+2 bits[1:0], Length[7:0] = byte+3; 0 encodes 1024 DW (Table 2-4).
            let len10 = (((p[2] as i32) & 0x03) << 8) | p[3] as i32;
            data_dw = if len10 == 0 { 1024 } else { len10 };
        }

        total += hdr_dw + ohc_dw + data_dw + ts_dw;
    }

    if !(1..=FLIT_TLP_MAX_DW + FLIT_TLP_MAX_PREFIX_DW).contains(&total) {
        return 2;
    }

    if let Some(l) = len_dw {
        *l = total;
    }
    0
}

//=============================================================
// Phase P3 -- TX assembler
//=============================================================

/// TX flit stream assembler state (C `FlitTxStream_t`).
#[derive(Clone, Debug)]
pub struct FlitTxStream {
    /// Queued TLP bytes.
    pub buf: [u8; FLIT_TX_BUFBYTES],
    /// Write cursor (bytes valid in `buf`).
    pub wr: i32,
    /// Read cursor.
    pub rd: i32,
    /// Ring of queued TLP lengths (bytes).
    pub qlen: [i32; FLIT_TX_QDEPTH],
    /// Ring head.
    pub qhead: i32,
    /// Ring occupancy.
    pub qcount: i32,
    /// Bytes remaining of the TLP being emitted.
    pub cur_rem: i32,
    /// Inside a NOP run that must reach 4DW alignment.
    pub nop_run: i32,
}

impl Default for FlitTxStream {
    fn default() -> Self {
        FlitTxStream {
            buf: [0; FLIT_TX_BUFBYTES],
            wr: 0,
            rd: 0,
            qlen: [0; FLIT_TX_QDEPTH],
            qhead: 0,
            qcount: 0,
            cur_rem: 0,
            nop_run: 0,
        }
    }
}

// C: flit_stream.c:FlitStreamTxInit
/// Reset an assembler to the idle state.
pub fn flit_stream_tx_init(tx: &mut FlitTxStream) {
    *tx = FlitTxStream::default();
}

// C: flit_stream.c:FlitStreamTxPush
/// Queue one complete TLP (`len` must be a positive multiple of 4). Returns 0 on success, 1 if the queue or byte buffer is
/// full, 2 if `len` is not a positive multiple of 4.
pub fn flit_stream_tx_push(tx: &mut FlitTxStream, tlp: &[u8], len: i32) -> i32 {
    if len <= 0 || (len & 3) != 0 {
        return 2; // TLPs are a whole number of DW
    }

    if tx.qcount >= FLIT_TX_QDEPTH as i32 {
        return 1;
    }

    // Compact away the already-consumed prefix if the tail would not fit.
    if tx.wr + len > FLIT_TX_BUFBYTES as i32 {
        if tx.rd > 0 {
            tx.buf.copy_within(tx.rd as usize..tx.wr as usize, 0);
            tx.wr -= tx.rd;
            tx.rd = 0;
        }
        if tx.wr + len > FLIT_TX_BUFBYTES as i32 {
            return 1;
        }
    }

    let (wr, l) = (tx.wr as usize, len as usize);
    tx.buf[wr..wr + l].copy_from_slice(&tlp[..l]);
    tx.wr += len;

    tx.qlen[((tx.qhead + tx.qcount) % FLIT_TX_QDEPTH as i32) as usize] = len;
    tx.qcount += 1;

    0
}

// C: flit_stream.c:flit_tx_nop_dw
/// Emit one 1DW NOP TLP (Type 0; all other header fields Reserved, so zero).
fn flit_tx_nop_dw(dst: &mut [u8]) {
    dst[0] = FLIT_TLP_TYPE_NOP;
    dst[1] = 0;
    dst[2] = 0;
    dst[3] = 0;
}

// C: flit_stream.c:FlitStreamTxBuildTl
/// Build the next flit's 236 TL bytes. Always fills all 236 bytes (NOP TLPs pad when the queue is dry, p.357); a TLP larger
/// than the space left spans into the following flit. `tlp_starts` (C: may be NULL) receives the number of non-NOP TLPs that
/// started in this flit. Returns the number of non-NOP TLPs (including partial ones) present in the flit.
pub fn flit_stream_tx_build_tl(tx: &mut FlitTxStream, tl: &mut [u8], tlp_starts: Option<&mut i32>) -> i32 {
    let mut starts = 0;
    let mut half_count = [0i32; 2];
    let mut in_flit = 0; // non-NOP TLPs present (incl. partial) in this flit

    // A TLP already in progress from the previous flit counts as a partial TLP in the first half.
    if tx.cur_rem > 0 {
        half_count[0] = 1;
        in_flit = 1;
    }

    // The NOP run does not survive the flit boundary (p.357).
    tx.nop_run = 0;

    for dw in 0..FLIT_TL_DW {
        let dst = &mut tl[dw * 4..dw * 4 + 4];
        let half = if dw < FLIT_HALF0_DW { 0 } else { 1 };

        // Once a NOP TLP is scheduled, NOPs continue until the next 4DW aligned boundary.
        if tx.nop_run != 0 && (dw % 4) != 0 {
            flit_tx_nop_dw(dst);
            continue;
        }
        tx.nop_run = 0;

        if tx.cur_rem == 0 {
            // Start the next queued TLP, subject to the per-half cap.
            if tx.qcount == 0 || half_count[half] >= FLIT_MAX_TLP_PER_HALF {
                tx.nop_run = 1;
                flit_tx_nop_dw(dst);
                continue;
            }

            tx.cur_rem = tx.qlen[tx.qhead as usize];
            tx.qhead = (tx.qhead + 1) % FLIT_TX_QDEPTH as i32;
            tx.qcount -= 1;

            half_count[half] += 1;
            starts += 1;
            in_flit += 1;
        }

        let n = if tx.cur_rem < 4 { tx.cur_rem } else { 4 }; // TLPs are DW-aligned: n == 4
        let (rd, nu) = (tx.rd as usize, n as usize);
        dst[..nu].copy_from_slice(&tx.buf[rd..rd + nu]);
        tx.rd += n;
        tx.cur_rem -= n;

        // A TLP that runs on into the next half is a partial TLP there too.
        if tx.cur_rem > 0 && dw == FLIT_HALF0_DW - 1 {
            half_count[1] += 1;
        }
    }

    // Reclaim buffer space once nothing is mid-flight.
    if tx.cur_rem == 0 && tx.qcount == 0 {
        tx.rd = 0;
        tx.wr = 0;
    }

    if let Some(s) = tlp_starts {
        *s = starts;
    }
    in_flit
}

// C: flit_stream.c:FlitStreamTxBuildFlit
/// Build a complete 256-byte flit: TL stream from `tx`, DLP bytes zeroed (Phase P5 fills them), then the spec CRC and ECC.
/// Returns the number of non-NOP TLPs present in the flit.
pub fn flit_stream_tx_build_flit(tx: &mut FlitTxStream, flit: &mut [u8]) -> i32 {
    flit[..FLIT_SIZE].fill(0);

    let n = flit_stream_tx_build_tl(tx, &mut flit[FLIT_OFF_TL..FLIT_OFF_TL + FLIT_TL_BYTES], None);

    // DLP0..DLP5 stay zero -- Phase P5 (4.2.3.4.2, p.359).

    let mut crc = [0u8; FLIT6_CRC_LEN];
    flit6_crc_calc(flit, &mut crc); // 8B CRC over bytes [0..241]
    flit[FLIT_OFF_CRC..FLIT_OFF_CRC + FLIT_CRC_BYTES].copy_from_slice(&crc);
    flit6_ecc_encode(flit); // 6B ECC over bytes [0..249]

    n
}

//=============================================================
// Phase P4 -- RX deframer
//=============================================================

/// RX flit stream deframer state (C `FlitRxStream_t`).
#[derive(Clone, Debug)]
pub struct FlitRxStream {
    /// Reassembly buffer.
    pub buf: [u8; FLIT_RX_BUFBYTES],
    /// Valid bytes in `buf`.
    pub len: i32,
    /// Running count of NOP DWs discarded.
    pub nop_dw: i32,
    /// Non-NOP TLPs seen in each half of the last flit.
    pub half_tlps: [i32; 2],
    /// Set if a flit half exceeded 8 non-NOP TLPs.
    pub dl_proto_err: i32,
}

impl Default for FlitRxStream {
    fn default() -> Self {
        FlitRxStream { buf: [0; FLIT_RX_BUFBYTES], len: 0, nop_dw: 0, half_tlps: [0; 2], dl_proto_err: 0 }
    }
}

// C: flit_stream.c:FlitStreamRxInit
/// Reset a deframer to the idle state.
pub fn flit_stream_rx_init(rx: &mut FlitRxStream) {
    *rx = FlitRxStream::default();
}

// C: flit_stream.c:FlitStreamRxPushTl
/// Feed the 236 TL bytes of one received flit into the reassembly stream. Returns 0 on success, 1 if the buffer would
/// overflow (stream desync).
pub fn flit_stream_rx_push_tl(rx: &mut FlitRxStream, tl: &[u8]) -> i32 {
    if rx.len + FLIT_TL_BYTES as i32 > FLIT_RX_BUFBYTES as i32 {
        return 1; // desync -- caller resets
    }

    let l = rx.len as usize;
    rx.buf[l..l + FLIT_TL_BYTES].copy_from_slice(&tl[..FLIT_TL_BYTES]);
    rx.len += FLIT_TL_BYTES as i32;

    0
}

// C: flit_stream.c:FlitStreamRxPushFlit
/// ECC-correct then CRC-check a received 256-byte flit (spec p.352 order) and, if valid, feed its TL bytes in. The optional
/// outputs (C: may be NULL) are the ECC-corrected byte count and the CRC verdict. Returns 0 if the flit was valid and
/// consumed, non-zero if it was dropped.
pub fn flit_stream_rx_push_flit(
    rx: &mut FlitRxStream,
    flit: &mut [u8],
    fec_corrected: Option<&mut i32>,
    crc_ok: Option<&mut i32>,
) -> i32 {
    let mut corrected = 0;
    let ecc_rc = flit6_ecc_decode(flit, Some(&mut corrected));
    let mut crc_calc = [0u8; FLIT6_CRC_LEN];

    if let Some(f) = fec_corrected {
        *f = corrected;
    }

    flit6_crc_calc(flit, &mut crc_calc);
    let ok = if crc_calc[..] == flit[FLIT_OFF_CRC..FLIT_OFF_CRC + FLIT_CRC_BYTES] { 1 } else { 0 };
    if let Some(c) = crc_ok {
        *c = ok;
    }

    if ecc_rc != 0 || ok == 0 {
        return 1; // drop; replay is Phase P5
    }

    flit_stream_rx_push_tl(rx, &flit[FLIT_OFF_TL..FLIT_OFF_TL + FLIT_TL_BYTES])
}

// C: flit_stream.c:flit_rx_consume
/// Drop `n` consumed bytes off the front of the reassembly buffer.
fn flit_rx_consume(rx: &mut FlitRxStream, n: i32) {
    if n >= rx.len {
        rx.len = 0;
        return;
    }
    rx.buf.copy_within(n as usize..rx.len as usize, 0);
    rx.len -= n;
}

// C: flit_stream.c:FlitStreamRxPop
/// Pop the next fully-reassembled non-NOP TLP (NOP TLPs are discarded without effect, p.122) into `tlp_out`/`len_out`.
/// Returns 0 if a TLP was written, 1 if no complete TLP is available yet, 2 if the stream is malformed (desync).
pub fn flit_stream_rx_pop(rx: &mut FlitRxStream, mut tlp_out: Option<&mut [u8]>, mut len_out: Option<&mut i32>) -> i32 {
    loop {
        let mut len_dw = 0;
        let rc = flit6_tlp_len_dw(&rx.buf, rx.len, Some(&mut len_dw));

        if rc == 1 {
            return 1; // need more flits
        }
        if rc == 2 {
            return 2; // desync
        }

        let nbytes = len_dw * 4;

        // "NOP TLPs must be discarded without effect by the Receiver" (p.122).
        if rx.buf[0] == FLIT_TLP_TYPE_NOP {
            flit_rx_consume(rx, 4);
            rx.nop_dw += 1;
            continue;
        }

        if nbytes > rx.len {
            return 1; // TLP spans into a later flit
        }

        if let Some(t) = tlp_out.as_deref_mut() {
            t[..nbytes as usize].copy_from_slice(&rx.buf[..nbytes as usize]);
        }
        if let Some(l) = len_out.as_deref_mut() {
            *l = nbytes;
        }

        flit_rx_consume(rx, nbytes);
        return 0;
    }
}
