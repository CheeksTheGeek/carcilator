// SPDX-License-Identifier: GPL-3.0-or-later
//! C: codec_gen3.c/.h. Gen3 (8 GT/s) 128b/130b block coding and the 23-bit per-lane scrambler. Port: group A1 (PORTING.md).
//!
//! Key differences from the legacy Gen1/Gen2 8b/10b path ([`crate::codec`]):
//! * 130-bit block = 2-bit sync header + 128-bit (16-byte) payload.
//! * Sync header: THIS MODEL uses 10b = Data, 01b = Ordered-Set (see the constants below).
//! * No running disparity; a per-lane 23-bit additive LFSR scrambler (vs the shared 16-bit LFSR of Gen1/2).
//!
//! C keeps one global `Gen3Lfsr[node][lane]` / `Gen3PrecodeBit[node][lane]` array indexed by a "bank" number (the codec uses
//! bank `node` for transmit and `node + 32` for receive). Here one bank is one [`Gen3State`] and the C `node` argument is
//! that state; [`crate::codec::CodecState`] owns the transmit and the receive bank of its node. The `node` range check of
//! the C functions disappears with the index; the `lane` range check stays.

use std::sync::OnceLock;

/// `MAX_GEN3_LANES`.
pub const MAX_GEN3_LANES: usize = 16;
/// `GEN3_MAX_NODES`: size of the C bank index space (a transmit bank is `node`, the receive bank `node + 32`).
pub const GEN3_MAX_NODES: usize = 64;
/// `GEN3_BLOCK_PAYLOAD_BYTES`: payload of a 130-bit block, in bytes.
pub const GEN3_BLOCK_PAYLOAD_BYTES: usize = 16;
/// `GEN3_SYNC_DATA`: 10b (this model, and the spec 4.2.2.1).
pub const GEN3_SYNC_DATA: i32 = 2;
/// `GEN3_SYNC_OS`: 01b.
pub const GEN3_SYNC_OS: i32 = 1;
/// `GEN3_PACKED_BLOCK_BYTES`: size of the packed block of [`gen3_pack_block`].
pub const GEN3_PACKED_BLOCK_BYTES: usize = 17;

/// `GEN3_LFSR_MASK`: 23 bits.
pub const GEN3_LFSR_MASK: u32 = 0x7F_FFFF;
/// `GEN3_LFSR_OUT_BIT`: MSB of the 23-bit register.
pub const GEN3_LFSR_OUT_BIT: u32 = 22;
/// `GEN3_LFSR_FEEDBACK`: the taps x^21, x^16, x^8, x^5, x^2 and x^0 of G(x) = x^23 + x^21 + x^16 + x^8 + x^5 + x^2 + 1.
pub const GEN3_LFSR_FEEDBACK: u32 = (1 << 21) | (1 << 16) | (1 << 8) | (1 << 5) | (1 << 2) | 1;
/// `GEN3_SEED_BASE`: arbitrary fixed non-zero base of the per-lane seed scheme (self-consistency only, NOT the spec seeds).
pub const GEN3_SEED_BASE: u32 = 0x1D_BFBC;
/// `GEN3_SEED_STRIDE`: LFSR steps (of 8 bit-times) between adjacent lanes.
pub const GEN3_SEED_STRIDE: usize = 16;

/// `Block130_t`: a 130-bit physical block, a sync header and the 16 payload bytes (`data[0]` is first on the wire).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Block130 {
    /// `sync`: [`GEN3_SYNC_DATA`] or [`GEN3_SYNC_OS`].
    pub sync: i32,
    /// `data`.
    pub data: [u8; GEN3_BLOCK_PAYLOAD_BYTES],
}

/// `Gen3OsScramClass_t`: scrambling-domain class of an Ordered Set Block (PCIe Base Spec 6.0 4.2.2.4 pp.332-333).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gen3OsScramClass {
    /// `GEN3_OSCRAM_SKP`: all Symbols bypass scrambling and the LFSR is not advanced.
    Skp = 0,
    /// `GEN3_OSCRAM_TS`: Symbol 0 bypasses scrambling, Symbols 1-15 are scrambled, the LFSR advances for all 16.
    Ts = 1,
    /// `GEN3_OSCRAM_EIEOS`: all Symbols bypass, the LFSR advances and is re-initialised to the lane seed after the last.
    Eieos = 2,
    /// `GEN3_OSCRAM_OTHER`: FTS / SDS / EIOS: all bypass scrambling, the LFSR advances for all 16.
    Other = 3,
}

/// `Gen3Lfsr` and `Gen3PrecodeBit` of one bank (one scrambler direction of one node), all lanes. `Default` is the C static
/// initial value (all zero); [`gen3_codec_init`] seeds it.
#[derive(Clone, Debug, Default)]
pub struct Gen3State {
    /// `Gen3Lfsr[bank][lane]`: the 23-bit per-lane scrambler LFSR.
    pub lfsr: [u32; MAX_GEN3_LANES],
    /// `Gen3PrecodeBit[bank][lane]`: the 1-bit precoder / de-precoder state per lane.
    pub precode_bit: [u8; MAX_GEN3_LANES],
}

/// `Gen3LaneSeed[]` (built once: the C `Gen3SeedTableReady` lazy table).
static LANE_SEED: OnceLock<[u32; MAX_GEN3_LANES]> = OnceLock::new();

// C: codec_gen3.c:Lfsr23Advance8
/// Advance the 23-bit LFSR by 8 bit-times and return the new state; the 8 scrambling bits produced along the way go MSB-first
/// into `keystream` when given (bit 7 is the first bit produced), matching a byte-serial transmission.
fn lfsr23_advance8(lfsr: u32, keystream: Option<&mut u8>) -> u32 {
    let mut lfsr = lfsr;
    let mut ks: u8 = 0;
    for _ in 0..8 {
        let out_bit = (lfsr >> GEN3_LFSR_OUT_BIT) & 1;
        ks = (ks << 1) | out_bit as u8;
        lfsr = (lfsr << 1) & GEN3_LFSR_MASK;
        if out_bit != 0 {
            lfsr ^= GEN3_LFSR_FEEDBACK;
        }
    }
    if let Some(k) = keystream {
        *k = ks;
    }
    lfsr
}

// C: codec_gen3.c:Gen3SeedInit
/// The deterministic per-lane seed table: lane L's seed is the base constant advanced `16 * (L + 1)` steps (SELF-CONSISTENCY
/// ONLY, these are NOT the spec per-lane seeds). Built once.
fn gen3_seed_init() -> &'static [u32; MAX_GEN3_LANES] {
    LANE_SEED.get_or_init(|| {
        let mut seeds = [0u32; MAX_GEN3_LANES];
        let mut lfsr = GEN3_SEED_BASE & GEN3_LFSR_MASK;
        for seed in seeds.iter_mut() {
            // Advance GEN3_SEED_STRIDE bit-times before sampling this lane's seed.
            for _ in 0..GEN3_SEED_STRIDE {
                lfsr = lfsr23_advance8(lfsr, None);
            }
            *seed = if lfsr != 0 { lfsr } else { GEN3_SEED_BASE & GEN3_LFSR_MASK };
        }
        seeds
    })
}

/// `lane` as an index when it is in range (the `lane < 0 || lane >= MAX_GEN3_LANES` test of the C functions).
fn lane_idx(lane: i32) -> Option<usize> {
    if (0..MAX_GEN3_LANES as i32).contains(&lane) { Some(lane as usize) } else { None }
}

// C: codec_gen3.c:Gen3LaneSeedValue
/// The per-lane seed value (0 for an out-of-range lane).
pub fn gen3_lane_seed_value(lane: i32) -> u32 {
    let seeds = gen3_seed_init();
    match lane_idx(lane) {
        Some(l) => seeds[l],
        None => 0,
    }
}

// C: codec_gen3.c:Gen3GetScramblerLfsr
/// The current 23-bit transmit scrambler LFSR of a lane: what a Gen3 SKP Ordered Set carries as the descrambler reload value
/// (0 for an out-of-range lane).
pub fn gen3_get_scrambler_lfsr(lane: i32, st: &Gen3State) -> u32 {
    let _ = gen3_seed_init();
    match lane_idx(lane) {
        Some(l) => st.lfsr[l] & GEN3_LFSR_MASK,
        None => 0,
    }
}

// C: codec_gen3.c:Gen3CodecInit
/// Per-bank init: seed every lane's LFSR and clear its precoder bit.
pub fn gen3_codec_init(st: &mut Gen3State) {
    let seeds = gen3_seed_init();
    st.lfsr = *seeds;
    st.precode_bit = [0; MAX_GEN3_LANES]; // precoder/de-precoder state reset
}

// C: codec_gen3.c:Gen3ScramblerSyncReset
/// Reset all lane LFSRs of a bank back to their per-lane seeds (block-alignment / data-stream start); exactly bank init.
pub fn gen3_scrambler_sync_reset(st: &mut Gen3State) {
    gen3_codec_init(st);
}

// C: codec_gen3.c:Gen3ScramblerReseed
/// SKP-OS LFSR reload hook: force a lane's LFSR to `value` (the value carried in the Gen3 SKP Ordered Set).
pub fn gen3_scrambler_reseed(lane: i32, st: &mut Gen3State, value: u32) {
    let Some(l) = lane_idx(lane) else { return };
    st.lfsr[l] = value & GEN3_LFSR_MASK;
}

// C: codec_gen3.c:Gen3Scramble
/// Scramble one byte on a lane and advance the lane's LFSR by 8 bit-times. The scrambler is additive, so this is also the
/// descrambler. An out-of-range lane returns the byte untouched.
pub fn gen3_scramble(byte: u8, lane: i32, st: &mut Gen3State) -> u8 {
    let Some(l) = lane_idx(lane) else { return byte };
    let mut keystream = 0u8;
    let lfsr = st.lfsr[l];
    st.lfsr[l] = lfsr23_advance8(lfsr, Some(&mut keystream));
    byte ^ keystream
}

// C: codec_gen3.c:Gen3Descramble
/// Additive scrambler: descramble is the identical XOR/advance operation.
pub fn gen3_descramble(byte: u8, lane: i32, st: &mut Gen3State) -> u8 {
    gen3_scramble(byte, lane, st)
}

// C: codec_gen3.c:Gen3Precode
/// Gen4/Gen5 precoder, 1/(1+D) over GF(2): `y[n] = x[n] ^ y[n-1]`, bits MSB-first, one bit of per-lane state carried across
/// bytes. Reset to 0 by [`gen3_codec_init`]. An out-of-range lane returns the byte untouched.
pub fn gen3_precode(byte: u8, lane: i32, st: &mut Gen3State) -> u8 {
    let Some(l) = lane_idx(lane) else { return byte };
    let mut prev = st.precode_bit[l] & 1; // y[n-1]
    let mut out = 0u8;
    for b in (0..8).rev() {
        let x = (byte >> b) & 1;
        let y = x ^ prev; // y[n] = x[n] ^ y[n-1]
        out |= y << b;
        prev = y;
    }
    st.precode_bit[l] = prev;
    out
}

// C: codec_gen3.c:Gen3Deprecode
/// The exact (1+D) inverse of [`gen3_precode`]: `x[n] = y[n] ^ y[n-1]`, the state holds the previous received bit.
pub fn gen3_deprecode(byte: u8, lane: i32, st: &mut Gen3State) -> u8 {
    let Some(l) = lane_idx(lane) else { return byte };
    let mut prev = st.precode_bit[l] & 1; // y[n-1] (previous received bit)
    let mut out = 0u8;
    for b in (0..8).rev() {
        let y = (byte >> b) & 1;
        let x = y ^ prev; // x[n] = y[n] ^ y[n-1]
        out |= x << b;
        prev = y; // store received bit
    }
    st.precode_bit[l] = prev;
    out
}

// C: codec_gen3.c:Gen3EncodeBlock
/// Encode a block: the sync header is never scrambled; a Data block has its 16 payload bytes scrambled in lane order; an
/// Ordered-Set block passes through unscrambled with the LFSR held (a MODEL SIMPLIFICATION kept for legacy callers; the spec
/// 4.2.2.4 behaviour is [`gen3_encode_os_block`]).
pub fn gen3_encode_block(
    inp: &Block130,
    lane: i32,
    st: &mut Gen3State,
    out_payload: &mut [u8; GEN3_BLOCK_PAYLOAD_BYTES],
    out_sync: Option<&mut i32>,
) {
    if let Some(s) = out_sync {
        *s = inp.sync; // sync header is never scrambled
    }
    if inp.sync == GEN3_SYNC_DATA {
        for (o, &d) in out_payload.iter_mut().zip(inp.data.iter()) {
            *o = gen3_scramble(d, lane, st);
        }
    } else {
        *out_payload = inp.data;
    }
}

// C: codec_gen3.c:Gen3OsScramCore
// Spec-conformant (4.2.2.4 pp.332-333) Ordered-Set scrambling domain. "All Symbols of a SKP Ordered Set bypass scrambling.
// The LFSR is not advanced for any Symbols of a SKP Ordered Set." TS1/TS2: Symbol 0 bypasses scrambling, Symbols 1-13 are
// scrambled, 14-15 are scrambled unless DC balance requires bypass (not modelled, so scrambled). "All 16 Symbols of an EIEOS
// bypass scrambling. The scrambling LFSR is initialized after the last Symbol of an EIEOS is transmitted, and the descrambling
// LFSR is initialized after the last Symbol of an EIEOS is received." FTS/SDS/EIOS bypass scrambling. "Transmitters advance
// their LFSR for all Symbols of all Ordered Sets except for the SKP Ordered Set." The scrambler is additive, so the same
// transform serves encode and decode.
fn gen3_os_scram_core(
    inp: &[u8; GEN3_BLOCK_PAYLOAD_BYTES],
    cls: Gen3OsScramClass,
    lane: i32,
    st: &mut Gen3State,
    out: &mut [u8; GEN3_BLOCK_PAYLOAD_BYTES],
) {
    let seeds = gen3_seed_init();
    let Some(l) = lane_idx(lane) else {
        *out = *inp;
        return;
    };
    if cls == Gen3OsScramClass::Skp {
        // SKP OS: full bypass, LFSR held for all Symbols.
        *out = *inp;
        return;
    }
    for i in 0..GEN3_BLOCK_PAYLOAD_BYTES {
        let mut ks = 0u8;
        // Non-SKP OS: the LFSR advances for every Symbol...
        st.lfsr[l] = lfsr23_advance8(st.lfsr[l], Some(&mut ks));
        // ...but only TS Symbols 1-15 have the keystream applied.
        let scrambled = cls == Gen3OsScramClass::Ts && i >= 1;
        out[i] = if scrambled { inp[i] ^ ks } else { inp[i] };
    }
    if cls == Gen3OsScramClass::Eieos {
        // LFSR (re-)initialized after the last Symbol of an EIEOS.
        st.lfsr[l] = seeds[l];
    }
}

// C: codec_gen3.c:Gen3EncodeOsBlock
/// Spec-conformant Ordered-Set block encode (see [`gen3_os_scram_core`]); the sync header is [`GEN3_SYNC_OS`].
pub fn gen3_encode_os_block(
    inp: &Block130,
    cls: Gen3OsScramClass,
    lane: i32,
    st: &mut Gen3State,
    out_payload: &mut [u8; GEN3_BLOCK_PAYLOAD_BYTES],
    out_sync: Option<&mut i32>,
) {
    if let Some(s) = out_sync {
        *s = GEN3_SYNC_OS; // sync header is never scrambled
    }
    gen3_os_scram_core(&inp.data, cls, lane, st, out_payload);
}

// C: codec_gen3.c:Gen3DecodeOsBlock
/// Spec-conformant Ordered-Set block decode; the exact inverse of [`gen3_encode_os_block`] from an identically seeded bank.
pub fn gen3_decode_os_block(
    in_payload: &[u8; GEN3_BLOCK_PAYLOAD_BYTES],
    cls: Gen3OsScramClass,
    lane: i32,
    st: &mut Gen3State,
    out: &mut Block130,
) {
    out.sync = GEN3_SYNC_OS;
    gen3_os_scram_core(in_payload, cls, lane, st, &mut out.data);
}

// C: codec_gen3.c:Gen3DecodeBlock
/// Decode a block: a Data block is descrambled, anything else is copied (see [`gen3_encode_block`]).
pub fn gen3_decode_block(
    in_payload: &[u8; GEN3_BLOCK_PAYLOAD_BYTES],
    sync: i32,
    lane: i32,
    st: &mut Gen3State,
    out: &mut Block130,
) {
    out.sync = sync;
    if sync == GEN3_SYNC_DATA {
        for (o, &d) in out.data.iter_mut().zip(in_payload.iter()) {
            *o = gen3_descramble(d, lane, st);
        }
    } else {
        out.data = *in_payload;
    }
}

// C: codec_gen3.c:Gen3PackBlock
/// Pack a block into the 17-byte serializer form: byte 0 holds the 2-bit sync header (bit 0 transmitted first, upper 6 bits
/// zero), bytes 1..16 the payload (`out[1]` is the first payload byte on the wire). The on-wire 130-bit framing is the
/// serializer's job.
pub fn gen3_pack_block(
    sync: i32,
    payload: &[u8; GEN3_BLOCK_PAYLOAD_BYTES],
    out: &mut [u8; GEN3_PACKED_BLOCK_BYTES],
) {
    out[0] = (sync & 0x3) as u8;
    out[1..].copy_from_slice(payload);
}

// C: codec_gen3.c:Gen3UnpackBlock
/// The inverse of [`gen3_pack_block`].
pub fn gen3_unpack_block(
    inp: &[u8; GEN3_PACKED_BLOCK_BYTES],
    out_sync: Option<&mut i32>,
    out_payload: &mut [u8; GEN3_BLOCK_PAYLOAD_BYTES],
) {
    if let Some(s) = out_sync {
        *s = (inp[0] & 0x3) as i32;
    }
    out_payload.copy_from_slice(&inp[1..]);
}
