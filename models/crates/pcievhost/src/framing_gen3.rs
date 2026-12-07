// SPDX-License-Identifier: GPL-3.0-or-later
//! C: framing_gen3.c/.h. Gen3 (128b/130b) token-based, length-delimited framing and block-format ordered sets. Port: group A1
//! (PORTING.md). Stateless: every function is a pure function of its arguments.
//!
//! Unlike the Gen1/2 K-code framing (STP...END), Gen3 framing is token-based:
//! * STP: 4-symbol token carrying an 11-bit TLP length (in DW), a framing parity bit and a 4-bit framing CRC. The TLP end is
//!   computed from the length, there is NO END token.
//! * SDP: 2-symbol token introducing a fixed-length DLLP.
//! * EDB: 4-symbol token marking a nullified TLP.
//! * IDL: single 00h symbol = logical idle (runs are skipped).
//!
//! Ordered sets become block-format (SKP OS variable length terminated by SKP_END and carrying the descrambler LFSR +
//! data-parity; SDS; EIOS; FTS; EIEOS).
//!
//! Where a C function takes an optional out-pointer (`NULL` allowed) the port takes an `Option<&mut _>`; a pointer the C code
//! rejects when `NULL` (the `out`/`len` buffers of the builders) is a plain slice or `&mut` here, so its `NULL` check has no
//! counterpart. Buffers are slices with the length the C caller guarantees (`out[4]`, `out[2]`, ...) and may be longer.

use crate::consts::{
    GEN3_EDB_TOKEN, GEN3_EDB_TOKEN_BYTES, GEN3_EIEOS_SYM_HI, GEN3_EIEOS_SYM_LO, GEN3_EIOS_SYM, GEN3_FTS_SYM, GEN3_IDL_TOKEN,
    GEN3_OS_BLOCK_SYMS, GEN3_SDP_DLLP_BYTES, GEN3_SDP_TOKEN, GEN3_SDP_TOKEN1, GEN3_SDS_FILL, GEN3_SDS_SYM, GEN3_SKP_END_SYM,
    GEN3_SKP_SYM, GEN3_STP_LEN_BITS, GEN3_STP_LEN_MASK, GEN3_STP_TOKEN_BYTES, GEN3_STP_TOKEN_NIBBLE,
};

/// `GEN3_EDS_TOKEN0`: PCIe Base Spec 6.0 Figure 4-13 (p.323): STP format with TLP Length[3:0] = 0001b.
pub const GEN3_EDS_TOKEN0: u8 = 0x1F;
/// `GEN3_EDS_TOKEN1`: Frame Parity = 1, TLP Length[10:4] = 0.
pub const GEN3_EDS_TOKEN1: u8 = 0x80;
/// `GEN3_EDS_TOKEN2`: FCRC = 1001b, sequence-number bits = 0.
pub const GEN3_EDS_TOKEN2: u8 = 0x90;
/// `GEN3_EDS_TOKEN3`.
pub const GEN3_EDS_TOKEN3: u8 = 0x00;
/// `GEN3_EDS_TOKEN_BYTES`: the EDS is a 4-symbol token (Table 4-4 p.322).
pub const GEN3_EDS_TOKEN_BYTES: i32 = 4;
/// `GEN3_EDS_ERR_MISSING`: an OS follows without a terminating EDS.
pub const GEN3_EDS_ERR_MISSING: i32 = 1;
/// `GEN3_EDS_ERR_UNEXPECTED`: data follows an EDS.
pub const GEN3_EDS_ERR_UNEXPECTED: i32 = 2;
/// `GEN3_EDS_CHECK_MAX_TOKENS`.
pub const GEN3_EDS_CHECK_MAX_TOKENS: usize = 256;
/// `GEN3_SKP_RUN`: number of leading SKP symbols of a built SKP OS (a multiple of 4).
pub const GEN3_SKP_RUN: i32 = 4;

/// `Gen3TokenKind_t`: record kinds emitted by [`gen3_tokenize`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gen3TokenKind {
    /// `GEN3_TOK_IDL`: run of logical-idle (00h) symbols.
    #[default]
    Idl = 0,
    /// `GEN3_TOK_TLP`: STP token + length-delimited TLP body.
    Tlp,
    /// `GEN3_TOK_DLLP`: SDP token + fixed-length DLLP body.
    Dllp,
    /// `GEN3_TOK_EDB`: EDB token (nullified-TLP marker).
    Edb,
    /// `GEN3_TOK_EDS`: EDS token (end of Data Stream: the next block is an OS).
    Eds,
}

/// `Gen3Token_t`: one tokenizer record. `length_bytes` is the TOTAL span of the record, including its framing token (so the
/// next record begins at `byte_offset + length_bytes`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gen3Token {
    /// `kind`.
    pub kind: Gen3TokenKind,
    /// `byte_offset`.
    pub byte_offset: i32,
    /// `length_bytes`.
    pub length_bytes: i32,
}

/// `Gen3OsType_t`: ordered-set classification returned by [`gen3_classify_os`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen3OsType {
    /// `GEN3_OS_UNKNOWN`.
    Unknown = 0,
    /// `GEN3_OS_SKP`.
    Skp,
    /// `GEN3_OS_SDS`.
    Sds,
    /// `GEN3_OS_EIOS`.
    Eios,
    /// `GEN3_OS_EIEOS`.
    Eieos,
    /// `GEN3_OS_FTS`.
    Fts,
}

// STP token bit layout. The STP token is 4 symbols (32 bits). We treat it as a big-endian 32-bit word W, with out[0]
// transmitted first (out[0] = W[31:24]). The fields:
//
//   W[31:28]  STP signature nibble  = 1111b (GEN3_STP_TOKEN_NIBBLE)
//   W[27:17]  Length[10:0]          = TLP body length in DWords
//   W[16]     Framing Parity        = even parity (XOR) of the 11 length bits
//   W[15:12]  Framing CRC[3:0]      = 4-bit CRC of the 11 length bits
//   W[11:0]   Reserved              = 0 (validated on parse)
//
// The TLP body that follows the 4-byte token is Length*4 bytes long; the receiver therefore knows the TLP end position the
// moment it parses the STP token, with no END delimiter.
//
// FRAMING CRC: a 4-bit CRC of the 11-bit Length value using the standard CRC-4-ITU polynomial x^4 + x + 1 (0b1_0011), initial
// value 0, processing the length MSB-first (bit 10 down to bit 0). The exact spec equations are not reproduced in freely
// available secondary sources, so this is a documented, self-consistent encoding: build and parse here are exact inverses,
// and any single-bit corruption of the token is detected.

const STP_SIG_NIBBLE: u32 = GEN3_STP_TOKEN_NIBBLE as u32;
const STP_LEN_MASK: u32 = GEN3_STP_LEN_MASK as u32;

// C: framing_gen3.c:Gen3FramingCrc4
/// 4-bit CRC of the 11-bit length, polynomial x^4 + x + 1, init 0, MSB-first.
fn gen3_framing_crc4(len11: u32) -> u8 {
    let mut crc: u8 = 0;
    let mut bit = GEN3_STP_LEN_BITS as i32 - 1;
    while bit >= 0 {
        let input = ((len11 >> bit) & 1) as u8;
        let fb = ((crc >> 3) & 1) ^ input; // top CRC bit XOR data
        crc = (crc << 1) & 0xF;
        if fb != 0 {
            crc ^= 0x3; // taps for x^4 + x + 1 below the x^4 term: x^1 + x^0
        }
        bit -= 1;
    }
    crc & 0xF
}

// C: framing_gen3.c:Gen3FramingParity
/// Even parity (XOR of all set bits) of the 11-bit length.
fn gen3_framing_parity(len11: u32) -> i32 {
    let mut p = 0;
    for bit in 0..GEN3_STP_LEN_BITS as u32 {
        p ^= ((len11 >> bit) & 1) as i32;
    }
    p
}

// C: framing_gen3.c:Gen3BuildStpToken
/// Build a 4-symbol STP token for a TLP of `tlp_len_dw` DWords into `out[0..4]`. The TLP body that follows the token is
/// `tlp_len_dw * 4` bytes long.
pub fn gen3_build_stp_token(tlp_len_dw: u32, out: &mut [u8]) {
    let len = tlp_len_dw & STP_LEN_MASK;
    let crc = gen3_framing_crc4(len);
    let par = gen3_framing_parity(len) as u8;

    let mut w: u32 = 0;
    w |= (STP_SIG_NIBBLE & 0xF) << 28; // W[31:28]
    w |= (len & STP_LEN_MASK) << 17; // W[27:17]
    w |= ((par & 1) as u32) << 16; // W[16]
    w |= ((crc & 0xF) as u32) << 12; // W[15:12]
    // W[11:0] reserved = 0

    out[0] = ((w >> 24) & 0xFF) as u8;
    out[1] = ((w >> 16) & 0xFF) as u8;
    out[2] = ((w >> 8) & 0xFF) as u8;
    out[3] = (w & 0xFF) as u8;
}

// C: framing_gen3.c:Gen3ParseStpToken
/// Parse a 4-symbol STP token. On success returns 0 and writes the recovered TLP DWord length to `tlp_len_dw`. Returns
/// non-zero (and leaves `tlp_len_dw` untouched) if the STP signature (1), reserved field (2), framing parity (3) or framing
/// CRC (4) fail to validate, i.e. the token is corrupted.
pub fn gen3_parse_stp_token(inp: &[u8], tlp_len_dw: Option<&mut u32>) -> i32 {
    let w: u32 = ((inp[0] as u32) << 24) | ((inp[1] as u32) << 16) | ((inp[2] as u32) << 8) | (inp[3] as u32);

    let sig = ((w >> 28) & 0xF) as u8;
    let len = (w >> 17) & STP_LEN_MASK;
    let par = ((w >> 16) & 1) as u8;
    let crc = ((w >> 12) & 0xF) as u8;
    let rsv = w & 0xFFF;

    if sig as u32 != STP_SIG_NIBBLE {
        return 1; // bad signature
    }
    if rsv != 0 {
        return 2; // reserved must be 0
    }
    if par != gen3_framing_parity(len) as u8 {
        return 3; // parity mismatch
    }
    if crc != gen3_framing_crc4(len) {
        return 4; // CRC mismatch
    }

    if let Some(l) = tlp_len_dw {
        *l = len;
    }
    0
}

// C: framing_gen3.c:Gen3BuildSdpToken
/// Build the 2-symbol SDP token `{ GEN3_SDP_TOKEN, GEN3_SDP_TOKEN1 }`, a fixed pattern introducing a fixed-length
/// (`GEN3_SDP_DLLP_BYTES` total) DLLP.
pub fn gen3_build_sdp_token(out: &mut [u8]) {
    out[0] = GEN3_SDP_TOKEN as u8;
    out[1] = GEN3_SDP_TOKEN1 as u8;
}

// C: framing_gen3.c:Gen3ParseSdpToken
/// Parse the SDP token: 0 if it matches, 1 otherwise.
pub fn gen3_parse_sdp_token(inp: &[u8]) -> i32 {
    if inp[0] == GEN3_SDP_TOKEN as u8 && inp[1] == GEN3_SDP_TOKEN1 as u8 { 0 } else { 1 }
}

// C: framing_gen3.c:Gen3BuildEdsToken
// Byte-exact spec literal, Figure 4-13 p.323 (PCIe Base Spec 6.0): 1Fh 80h 90h 00h. This is the STP token format with TLP
// Length = 1 and the p.324 Frame Parity / Frame CRC equations evaluated at Length = 1 (P = 1, C[3:0] = 1001b). Semantics
// (Table 4-4 p.322): transmitted in the LAST DW of a Data Block, it announces that the next block is an Ordered Set Block; it
// is the only legal way to end a Data Stream or to insert a SKP OS within one (4.2.2.3.2 p.328).
/// Build the 4-symbol EDS token (End of Data Stream).
pub fn gen3_build_eds_token(out: &mut [u8]) {
    out[0] = GEN3_EDS_TOKEN0;
    out[1] = GEN3_EDS_TOKEN1;
    out[2] = GEN3_EDS_TOKEN2;
    out[3] = GEN3_EDS_TOKEN3;
}

// C: framing_gen3.c:Gen3ParseEdsToken
/// Parse the EDS token: 0 only on an exact 4-byte match, 1 otherwise.
pub fn gen3_parse_eds_token(inp: &[u8]) -> i32 {
    if inp[0] == GEN3_EDS_TOKEN0 && inp[1] == GEN3_EDS_TOKEN1 && inp[2] == GEN3_EDS_TOKEN2 && inp[3] == GEN3_EDS_TOKEN3 {
        0
    } else {
        1
    }
}

// C: framing_gen3.c:Gen3Tokenize
/// Walk a Gen3 data-block byte stream (`stream[..nbytes]`), emitting up to `max_out` records into `out`. TLP ends are
/// derived from the STP length field (no END token). Returns the number of records emitted (>= 0) on success, or a negative
/// value on error: -1 bad arguments, -2 record buffer overflow, -3/-4 truncated/malformed EDB, -5/-6 truncated DLLP/bad SDP,
/// -7/-8/-9 truncated STP / corrupt STP token / TLP body past the end, -10 unrecognised framing symbol, -11/-12/-13
/// truncated EDS / malformed EDS / symbols after the EDS.
pub fn gen3_tokenize(stream: &[u8], nbytes: i32, out: &mut [Gen3Token], max_out: i32) -> i32 {
    if max_out <= 0 || nbytes < 0 {
        return -1;
    }

    let mut pos: i32 = 0;
    let mut count: i32 = 0;

    while pos < nbytes {
        let b = stream[pos as usize];

        if count >= max_out {
            return -2; // record buffer overflow
        }

        // -------- IDL run (logical idle) --------
        if b == GEN3_IDL_TOKEN as u8 {
            let start = pos;
            while pos < nbytes && stream[pos as usize] == GEN3_IDL_TOKEN as u8 {
                pos += 1;
            }
            out[count as usize] = Gen3Token { kind: Gen3TokenKind::Idl, byte_offset: start, length_bytes: pos - start };
            count += 1;
            continue;
        }

        // -------- EDB token (nullified-TLP marker): 4 identical EDB syms --
        if b == GEN3_EDB_TOKEN as u8 {
            if pos + GEN3_EDB_TOKEN_BYTES as i32 > nbytes {
                return -3; // truncated EDB token
            }
            for i in 0..GEN3_EDB_TOKEN_BYTES as i32 {
                if stream[(pos + i) as usize] != GEN3_EDB_TOKEN as u8 {
                    return -4; // malformed EDB token
                }
            }
            out[count as usize] =
                Gen3Token { kind: Gen3TokenKind::Edb, byte_offset: pos, length_bytes: GEN3_EDB_TOKEN_BYTES as i32 };
            count += 1;
            pos += GEN3_EDB_TOKEN_BYTES as i32;
            continue;
        }

        // -------- EDS token (end of Data Stream) --------
        // First byte 1Fh is unique among token leaders: IDL = 00h, EDB = C0h, SDP = ACh, and a model STP always has F in the
        // top nibble of symbol 0. Per Table 4-4 p.322 the EDS occupies the last DW of the Data Block: nothing may follow it
        // in the data stream.
        if b == GEN3_EDS_TOKEN0 {
            if pos + GEN3_EDS_TOKEN_BYTES > nbytes {
                return -11; // truncated EDS token
            }
            if gen3_parse_eds_token(&stream[pos as usize..]) != 0 {
                return -12; // malformed EDS token
            }
            if pos + GEN3_EDS_TOKEN_BYTES != nbytes {
                // symbols after EDS: EDS must be the last DW of the Data Block (end of Data Stream)
                return -13;
            }
            out[count as usize] =
                Gen3Token { kind: Gen3TokenKind::Eds, byte_offset: pos, length_bytes: GEN3_EDS_TOKEN_BYTES };
            count += 1;
            pos += GEN3_EDS_TOKEN_BYTES;
            continue;
        }

        // -------- SDP token (fixed-length DLLP) --------
        if b == GEN3_SDP_TOKEN as u8 {
            if pos + GEN3_SDP_DLLP_BYTES as i32 > nbytes {
                return -5; // truncated DLLP
            }
            if gen3_parse_sdp_token(&stream[pos as usize..]) != 0 {
                return -6; // bad SDP token
            }
            out[count as usize] =
                Gen3Token { kind: Gen3TokenKind::Dllp, byte_offset: pos, length_bytes: GEN3_SDP_DLLP_BYTES as i32 };
            count += 1;
            pos += GEN3_SDP_DLLP_BYTES as i32;
            continue;
        }

        // -------- STP token (length-delimited TLP) --------
        if (b >> 4) as u32 == STP_SIG_NIBBLE {
            if pos + GEN3_STP_TOKEN_BYTES as i32 > nbytes {
                return -7; // truncated STP token
            }
            let mut len_dw: u32 = 0;
            if gen3_parse_stp_token(&stream[pos as usize..], Some(&mut len_dw)) != 0 {
                return -8; // corrupt STP token
            }
            let total = GEN3_STP_TOKEN_BYTES as i32 + (len_dw as i32) * 4;
            if pos + total > nbytes {
                return -9; // TLP body runs past end of stream
            }
            out[count as usize] = Gen3Token { kind: Gen3TokenKind::Tlp, byte_offset: pos, length_bytes: total };
            count += 1;
            pos += total;
            continue;
        }

        // Unrecognised framing symbol.
        return -10;
    }

    count
}

// C: framing_gen3.c:Gen3ValidateEdsBeforeOs
/// Data-Stream / Ordered-Set sequencing check (spec 4.2.2.3.2 p.328 TX rules, 4.2.2.3.3 p.330 RX rules): validates the byte
/// stream of the Data Block content that immediately precedes a block boundary. With `followed_by_os != 0` the stream MUST
/// terminate with an EDS token ("Receiving an Ordered Set Block on any Lane without receiving an EDS Token in the preceding
/// Block is a Framing Error", p.330); with `followed_by_os == 0` it must NOT ("Receiving a Data Block on any Lane when the
/// previous block contained an EDS Token is a Framing Error", p.330). Returns 0 if legal, [`GEN3_EDS_ERR_MISSING`],
/// [`GEN3_EDS_ERR_UNEXPECTED`], or a negative [`gen3_tokenize`] error code for a malformed stream.
pub fn gen3_validate_eds_before_os(stream: &[u8], nbytes: i32, followed_by_os: i32) -> i32 {
    let mut toks = [Gen3Token::default(); GEN3_EDS_CHECK_MAX_TOKENS];

    let n = gen3_tokenize(stream, nbytes, &mut toks, GEN3_EDS_CHECK_MAX_TOKENS as i32);
    if n < 0 {
        return n; // malformed stream: propagate tokenizer error
    }

    let ends_with_eds = n > 0 && toks[(n - 1) as usize].kind == Gen3TokenKind::Eds;

    if followed_by_os != 0 && !ends_with_eds {
        return GEN3_EDS_ERR_MISSING;
    }
    if followed_by_os == 0 && ends_with_eds {
        return GEN3_EDS_ERR_UNEXPECTED;
    }
    0
}

// C: framing_gen3.c:Gen3BuildSkpOs
// Layout: [0 .. K-1] K * GEN3_SKP_SYM (K = 4, a multiple of 4 SKP symbols); [K] GEN3_SKP_END_SYM; [K+1] lfsr_value[7:0];
// [K+2] lfsr_value[15:8]; [K+3] lfsr_value[22:16] in bits[6:0], data parity in bit[7]. Total length = K + 4 (= 8 with K = 4).
// The 23-bit LFSR value carried here is exactly the descrambler LFSR state a receiver loads via `gen3_scrambler_reseed`.
/// Build a SKP OS carrying `lfsr_value` (23 bits) and a data parity bit; writes it to `out` and its length to `out_len`.
/// Returns 0.
pub fn gen3_build_skp_os(lfsr_value: u32, parity: i32, out: &mut [u8], out_len: &mut i32) -> i32 {
    let lfsr = lfsr_value & 0x7F_FFFF; // 23 bits
    let p: i32 = if parity != 0 { 1 } else { 0 };
    let mut n: usize = 0;

    for _ in 0..GEN3_SKP_RUN {
        out[n] = GEN3_SKP_SYM as u8;
        n += 1;
    }
    out[n] = GEN3_SKP_END_SYM as u8;
    n += 1;
    out[n] = (lfsr & 0xFF) as u8;
    n += 1;
    out[n] = ((lfsr >> 8) & 0xFF) as u8;
    n += 1;
    out[n] = (((lfsr >> 16) & 0x7F) as i32 | (p << 7)) as u8;
    n += 1;

    *out_len = n as i32;
    0
}

// C: framing_gen3.c:Gen3ParseSkpOs
/// Parse a SKP OS of `len` symbols, recovering the LFSR value and parity. Returns 0 on a well-formed SKP OS; 1 too short, 2
/// missing / non-multiple-of-4 SKP run, 3 no SKP_END terminator, 4 missing LFSR/parity trailer.
pub fn gen3_parse_skp_os(inp: &[u8], len: i32, lfsr_value: Option<&mut u32>, parity: Option<&mut i32>) -> i32 {
    if len < GEN3_SKP_RUN + 4 {
        return 1;
    }

    // Leading SKP-symbol run, terminated by SKP_END. Must be a multiple of 4.
    let mut run: i32 = 0;
    while run < len && inp[run as usize] == GEN3_SKP_SYM as u8 {
        run += 1;
    }
    if run == 0 || (run % 4) != 0 {
        return 2; // missing / non-multiple-of-4 SKP run
    }
    if run >= len || inp[run as usize] != GEN3_SKP_END_SYM as u8 {
        return 3; // no SKP_END terminator
    }
    if run + 4 > len {
        return 4; // missing LFSR/parity trailer
    }

    let r = run as usize;
    let lfsr: u32 = (inp[r + 1] as u32) | ((inp[r + 2] as u32) << 8) | (((inp[r + 3] & 0x7F) as u32) << 16);
    let p = ((inp[r + 3] >> 7) & 1) as i32;

    if let Some(l) = lfsr_value {
        *l = lfsr & 0x7F_FFFF;
    }
    if let Some(pp) = parity {
        *pp = p;
    }
    0
}

// C: framing_gen3.c:Gen3BuildSds
/// Build the SDS ordered set (`GEN3_SDS_SYM` then fill) into `out`, its length into `len`. Returns 0.
pub fn gen3_build_sds(out: &mut [u8], len: &mut i32) -> i32 {
    out[0] = GEN3_SDS_SYM as u8;
    for slot in out.iter_mut().take(GEN3_OS_BLOCK_SYMS as usize).skip(1) {
        *slot = GEN3_SDS_FILL as u8;
    }
    *len = GEN3_OS_BLOCK_SYMS as i32;
    0
}

// C: framing_gen3.c:Gen3BuildEios
/// Build the EIOS ordered set into `out`, its length into `len`. Returns 0.
pub fn gen3_build_eios(out: &mut [u8], len: &mut i32) -> i32 {
    for slot in out.iter_mut().take(GEN3_OS_BLOCK_SYMS as usize) {
        *slot = GEN3_EIOS_SYM as u8;
    }
    *len = GEN3_OS_BLOCK_SYMS as i32;
    0
}

// C: framing_gen3.c:Gen3BuildFts
/// Build the FTS ordered set into `out`, its length into `len`. Returns 0.
pub fn gen3_build_fts(out: &mut [u8], len: &mut i32) -> i32 {
    for slot in out.iter_mut().take(GEN3_OS_BLOCK_SYMS as usize) {
        *slot = GEN3_FTS_SYM as u8;
    }
    *len = GEN3_OS_BLOCK_SYMS as i32;
    0
}

// C: framing_gen3.c:Gen3BuildEieos
/// Build the EIEOS ordered set (alternating low/high symbol pattern) into `out`, its length into `len`. Returns 0.
pub fn gen3_build_eieos(out: &mut [u8], len: &mut i32) -> i32 {
    for (i, slot) in out.iter_mut().take(GEN3_OS_BLOCK_SYMS as usize).enumerate() {
        *slot = if i & 1 != 0 { GEN3_EIEOS_SYM_HI as u8 } else { GEN3_EIEOS_SYM_LO as u8 };
    }
    *len = GEN3_OS_BLOCK_SYMS as i32;
    0
}

// C: framing_gen3.c:Gen3ClassifyOs
/// Classify a block-format ordered set of `len` symbols from its leading symbols. The builders make the first symbols
/// mutually distinct: SKP=AAh, SDS=E1h, EIOS=66h, FTS=55h, EIEOS=00h/FFh.
pub fn gen3_classify_os(inp: &[u8], len: i32) -> Gen3OsType {
    if len < 1 {
        return Gen3OsType::Unknown;
    }
    match inp[0] as i64 {
        GEN3_SKP_SYM => Gen3OsType::Skp,
        // == GEN3_SKP_END_SYM value, but a SKP OS begins with SKP syms
        GEN3_SDS_SYM => Gen3OsType::Sds,
        GEN3_EIOS_SYM => Gen3OsType::Eios,
        GEN3_FTS_SYM => Gen3OsType::Fts,
        GEN3_EIEOS_SYM_LO => {
            if len >= 2 && inp[1] as i64 == GEN3_EIEOS_SYM_HI { Gen3OsType::Eieos } else { Gen3OsType::Unknown }
        }
        _ => Gen3OsType::Unknown,
    }
}
