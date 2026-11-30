// SPDX-License-Identifier: GPL-3.0-or-later
//! C: codec.c, codec.h (8b/10b, scrambler, Encode/Decode dispatch). Port: group A1 (PORTING.md).
//!
//! `Encode`/`Decode` do the Gen1/Gen2 8b/10b + 16-bit scrambler path, and dispatch to [`crate::codec_gen3`] when the link has
//! committed a 128b/130b rate. The C file in the oracle tree has no signal-integrity branch (`codec_si` is not called from
//! `Encode`/`Decode`), so none is ported here.
//!
//! The C `CodecState[node]` pointer table becomes one [`CodecState`] per node; the node's two Gen3 scrambler banks (C bank
//! `node` for transmit, `node + 32` for receive: `GEN3_TX_BANK`/`GEN3_RX_BANK`) are owned by it as `gen3_tx`/`gen3_rx`.

use crate::codec_gen3::{
    Gen3State, gen3_codec_init, gen3_deprecode, gen3_descramble, gen3_precode, gen3_scramble,
};
use crate::consts::{COM, PAD, SKP, TS_LENGTH};

/// `BYTEWIDTH`.
pub const BYTEWIDTH: i32 = 8;
/// `SHIFTREGWIDTH`.
pub const SHIFTREGWIDTH: i32 = 16;
/// `DEFAULTLFSRVALUE`.
pub const DEFAULTLFSRVALUE: u32 = 0xffff;
/// `TLP_CRC_INITIAL_VALUE`.
pub const TLP_CRC_INITIAL_VALUE: u32 = 0xffff_ffff;
/// `DLLP_CRC_INITIAL_VALUE`.
pub const DLLP_CRC_INITIAL_VALUE: u32 = 0xffff;
/// `TLPPOLY`.
pub const TLPPOLY: u32 = 0x04c1_1db7;
/// `TLPCRCSIZE`.
pub const TLPCRCSIZE: u32 = 32;
/// `MAX_CRC_TOP_BIT`.
pub const MAX_CRC_TOP_BIT: u32 = 0x8000_0000;
/// `DLLPPOLY`.
pub const DLLPPOLY: u32 = 0x100b;
/// `DLLPCRCSIZE`.
pub const DLLPCRCSIZE: u32 = 16;
/// `MAXCRCSIZE`.
pub const MAXCRCSIZE: u32 = TLPCRCSIZE;

/// `MAX_LINK_WIDTH` as an array length.
const LANES: usize = crate::types::MAX_LINK_WIDTH;

/// `TblType`: an 8b/10b table entry (the code and the disparity it adds).
#[derive(Clone, Copy, Debug)]
pub struct TblType {
    /// `code`.
    pub code: i32,
    /// `disparity`.
    pub disparity: i32,
}

const fn t(code: i32, disparity: i32) -> TblType {
    TblType { code, disparity }
}

/// `CodecState_t`: the codec state of one node.
#[derive(Clone, Debug)]
pub struct CodecState {
    /// `rd`: encode running disparity for each lane.
    pub rd: [i32; LANES],
    /// `elfsr`: encoder shift register.
    pub elfsr: u32,
    /// `dlfsr`: decoder shift register.
    pub dlfsr: u32,
    /// `ts_active`.
    pub ts_active: bool,
    /// `ts_count`: symbols remaining in the active TS.
    pub ts_count: i32,
    /// `last_lane0_sym`.
    pub last_lane0_sym: i32,
    /// `CONFIG_TL_NEGOTIATE_WIDTH` (link_opts.rs): `last_lane0_sym` is the symbol of lane 0 only. The C updates it on every lane,
    /// so it holds the last lane's symbol, which equals lane 0's only while the partner drives every lane this end listens on;
    /// with a narrower partner the empty lanes would hide the COM that starts a training sequence.
    pub lane0_only_ts_track: bool,
    /// The node's transmit Gen3 scrambler bank (C `Gen3Lfsr`/`Gen3PrecodeBit` bank `GEN3_TX_BANK(node)`).
    pub gen3_tx: Gen3State,
    /// The node's receive Gen3 scrambler bank (C bank `GEN3_RX_BANK(node)`).
    pub gen3_rx: Gen3State,
    /// Spec-mode physical layer on (`specphy`): in 128b/130b the engine hands raw symbols to the shim, which scrambles and precodes.
    pub spec_raw: bool,
}

impl Default for CodecState {
    /// The values `InitCodec` sets (the Gen3 banks keep their C static initial value, zero, as `InitCodec` leaves them).
    fn default() -> Self {
        CodecState {
            rd: [1; LANES],
            elfsr: DEFAULTLFSRVALUE,
            dlfsr: DEFAULTLFSRVALUE,
            ts_active: false,
            ts_count: 0,
            last_lane0_sym: 0,
            lane0_only_ts_track: false,
            gen3_tx: Gen3State::default(),
            gen3_rx: Gen3State::default(),
            spec_raw: false,
        }
    }
}

// NegTable5 and PosTable5 have equal values when disparity is 0, other entries are inverse, except at index 7 where they are
// bit reversed

static NEG_TABLE5: [TblType; 32] = [
    t(0x39, 2), t(0x2e, 2), t(0x2d, 2), t(0x23, 0),
    t(0x2b, 2), t(0x25, 0), t(0x26, 0), t(0x07, 0),
    t(0x27, 2), t(0x29, 0), t(0x2a, 0), t(0x0b, 0),
    t(0x2c, 0), t(0x0d, 0), t(0x0e, 0), t(0x3a, 2),
    t(0x36, 2), t(0x31, 0), t(0x32, 0), t(0x13, 0),
    t(0x34, 0), t(0x15, 0), t(0x16, 0), t(0x17, 2),
    t(0x33, 2), t(0x19, 0), t(0x1a, 0), t(0x1b, 2),
    t(0x1c, 0), t(0x1d, 2), t(0x1e, 2), t(0x35, 2),
];

static POS_TABLE5: [TblType; 32] = [
    t(0x06, -2), t(0x11, -2), t(0x12, -2), t(0x23, 0),
    t(0x14, -2), t(0x25, 0), t(0x26, 0), t(0x38, 0),
    t(0x18, -2), t(0x29, 0), t(0x2a, 0), t(0x0b, 0),
    t(0x2c, 0), t(0x0d, 0), t(0x0e, 0), t(0x05, -2),
    t(0x09, -2), t(0x31, 0), t(0x32, 0), t(0x13, 0),
    t(0x34, 0), t(0x15, 0), t(0x16, 0), t(0x28, -2),
    t(0x0c, -2), t(0x19, 0), t(0x1a, 0), t(0x24, -2),
    t(0x1c, 0), t(0x22, -2), t(0x21, -2), t(0x0a, -2),
];

// NegTable3 and PosTable3 have equal values when disparity is 0, otherwise entries are inverse.

static NEG_TABLE3: [TblType; 8] = [
    t(0x2, -2), t(0x9, 0), t(0xa, 0), t(0xc, 0),
    t(0x4, -2), t(0x5, 0), t(0x6, 0), t(0x8, -2),
];

static POS_TABLE3: [TblType; 8] = [
    t(0xd, 2), t(0x9, 0), t(0xa, 0), t(0x3, 0),
    t(0xb, 2), t(0x5, 0), t(0x6, 0), t(0x7, 2),
];

// Tables for control codes
static K_NEG_TABLE5: [TblType; 12] = [
    t(0x3c, 2), t(0x3c, 2), t(0x3c, 2), t(0x3c, 2),
    t(0x3c, 2), t(0x3c, 2), t(0x3c, 2), t(0x3c, 2),
    t(0x17, 2), t(0x1b, 2), t(0x1d, 2), t(0x1e, 2),
];

static K_POS_TABLE5: [TblType; 12] = [
    t(0x03, -2), t(0x03, -2), t(0x03, -2), t(0x03, -2),
    t(0x03, -2), t(0x03, -2), t(0x03, -2), t(0x03, -2),
    t(0x28, -2), t(0x24, -2), t(0x22, -2), t(0x21, -2),
];

static K_NEG_TABLE3: [TblType; 12] = [
    t(0x2, -2), t(0x9, 0), t(0xa, 0), t(0xc, 0),
    t(0x4, -2), t(0x5, 0), t(0x6, 0), t(0x1, -2),
    t(0x1, -2), t(0x1, -2), t(0x1, -2), t(0x1, -2),
];

static K_POS_TABLE3: [TblType; 12] = [
    t(0xd, 2), t(0x6, 0), t(0x5, 0), t(0x3, 0),
    t(0xb, 2), t(0xa, 0), t(0x9, 0), t(0xe, 2),
    t(0xe, 2), t(0xe, 2), t(0xe, 2), t(0xe, 2),
];

static BITREV4: [u32; 16] = [0x0, 0x8, 0x4, 0xc, 0x2, 0xa, 0x6, 0xe, 0x1, 0x9, 0x5, 0xd, 0x3, 0xb, 0x7, 0xf];

static NUM_OF_ONES4: [u32; 16] = [0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4];

/// `Bitrev8`: the 8-bit bit-reversal table (also used by the engine for the CRC bytes).
pub static BITREV8: [u32; 256] = {
    let mut tbl = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        tbl[i] = (i as u8).reverse_bits() as u32;
        i += 1;
    }
    tbl
};

// C: codec.c:ScrambleAdvance
/// Advance the 16-bit scrambler by one, or reset it to [`DEFAULTLFSRVALUE`].
fn scramble_advance(reset: bool, lfsr: &mut u32) {
    if reset {
        *lfsr = DEFAULTLFSRVALUE;
        return;
    }
    let mut newlfsr = ((*lfsr & 0xff) << 8) | ((*lfsr & 0xff00) >> 8);
    newlfsr ^= (*lfsr & 0xff00) >> 5;
    newlfsr ^= (*lfsr & 0xff00) >> 4;
    newlfsr ^= (*lfsr & 0xff00) >> 3;
    *lfsr = newlfsr;
}

// C: codec.c:Encode
/// Do 8b/10b encoding of `data` on `lane` (`linkwidth` lanes), or the Gen3+ 128b/130b transmit path when `use128b130b`.
///
/// Gen3+ transmit: when the link has committed a Gen3+ rate the physical coding switches: no 8b/10b, no running disparity,
/// and the 16-bit shared scrambler is replaced by the per-lane 23-bit additive scrambler (codec_gen3). The per-lane LFSR is
/// advanced ONLY across the data bytes of an actual TLP/DLLP (`in_packet`), starting from the lane seed at each packet.
/// Framing K-codes (COM/STP/SDP/END, value > 0xff), training-sequence symbols (`no_scramble`) and logical-idle / ordered-set
/// bytes between packets (`in_packet == 0`) pass straight through and do NOT touch the LFSR. Both ends drive the same packet
/// stream, so the TX bank and the peer's RX bank advance over an identical byte sequence and stay bit-locked, remaining at
/// the lane seed through all idle/ordered-set time, so skew in when the two ends switch to 128b/130b cannot desynchronise
/// them. `st` is the node's [`CodecState`] (C `node`).
pub fn encode(
    data: i32,
    no_scramble: i32,
    no_8b10b: i32,
    lane: i32,
    linkwidth: i32,
    st: &mut CodecState,
    use128b130b: i32,
    in_packet: i32,
    precode: i32,
) -> u32 {
    if use128b130b != 0 {
        if in_packet != 0 && no_scramble == 0 && data <= 0xff && !st.spec_raw {
            // Scramble first, then (Gen4/Gen5) precode the scrambled byte. When precoding is not negotiated this is
            // bit-identical to the plain Gen3 path.
            let mut s = gen3_scramble(data as u8, lane, &mut st.gen3_tx);
            if precode != 0 {
                s = gen3_precode(s, lane, &mut st.gen3_tx);
            }
            return s as u32;
        }
        return data as u32;
    }

    let c: u32 = if no_scramble == 0 && data <= 0xff {
        (data as u32) ^ BITREV8[((st.elfsr & 0xff00) >> 8) as usize]
    } else {
        data as u32
    };

    if data != SKP as i32 && lane == linkwidth - 1 {
        scramble_advance(data == COM as i32, &mut st.elfsr);
    }

    let code: u32;
    if no_8b10b == 0 {
        let lane = lane as usize;
        let code3: u32;
        let code5: u32;
        // For data bytes
        if c < 256 {
            // Pick 5 bit table based on running disparity
            let tbl5: &[TblType; 32] = if st.rd[lane] == -1 { &NEG_TABLE5 } else { &POS_TABLE5 };

            // 3 bit table based in the disparity of the 5 bit table and current running disparity. If total Positive,
            // choose NegTable3 else PosTable3.
            let tbl3: &[TblType; 8] =
                if tbl5[(c & 0x1f) as usize].disparity == (if st.rd[lane] == 1 { 0 } else { 2 }) {
                    &NEG_TABLE3
                } else {
                    &POS_TABLE3
                };

            // Extract codes
            code5 = tbl5[(c & 0x1f) as usize].code as u32;
            let mut c3 = tbl3[(c >> 5) as usize].code as u32;

            // Bit reverse 3b/4b code to avoid a run of 5 bits
            if ((code5 & 0x30) == 0x30 && (c3 & 0x7) == 0x7) || ((code5 & 0x30) == 0x0 && (c3 & 0x7) == 0x0) {
                c3 = BITREV4[c3 as usize];
            }
            code3 = c3;

            // Calculate new running disparity
            st.rd[lane] += tbl5[(c & 0x1f) as usize].disparity + tbl3[(c >> 5) as usize].disparity;
        // For control codes
        } else {
            // K28.0 to K28.7
            let tblidx: usize = if (c & 0xf) == 0xc {
                ((c >> 5) & 0x7) as usize
            } else if c == 0x1f7 {
                8
            } else if c == 0x1fb {
                9
            } else if c == 0x1fd {
                10
            } else {
                11
            };

            let tbl5: &[TblType; 12] = if st.rd[lane] == -1 { &K_NEG_TABLE5 } else { &K_POS_TABLE5 };
            let tbl3: &[TblType; 12] = if tbl5[tblidx].disparity == (if st.rd[lane] == 1 { 0 } else { 2 }) {
                &K_NEG_TABLE3
            } else {
                &K_POS_TABLE3
            };

            code5 = tbl5[tblidx].code as u32;
            code3 = tbl3[tblidx].code as u32;

            // Calculate new running disparity
            st.rd[lane] += tbl5[tblidx].disparity + tbl3[tblidx].disparity;
        }

        // Construct 10 bit code
        code = (code3 << 6) | code5;
    } else {
        code = c;
    }

    code
}

// C: codec.c:Decode
/// Do 8b/10b decoding of `data` on `lane`, or the Gen3+ 128b/130b receive path when `use128b130b` (the mirror of [`encode`]:
/// no 8b/10b decode; a received value > 0xff is a framing K-code, a value <= 0xff a (scrambled) data byte; only the data
/// bytes inside an active TLP/DLLP (`in_packet`) are descrambled and advance this lane's RX LFSR bank, so the RX bank tracks
/// the peer's TX bank over an identical packet byte stream and stays bit-locked). `st` is the node's [`CodecState`].
pub fn decode(
    data: i32,
    no_scramble: i32,
    no_8b10b: i32,
    lane: i32,
    linkwidth: i32,
    st: &mut CodecState,
    use128b130b: i32,
    in_packet: i32,
    precode: i32,
) -> u32 {
    let mut raw: i32;
    let control: i32;

    if use128b130b != 0 {
        control = data & 0x100;
        raw = data;

        // Maintain the same training-sequence detection used below so that TS symbols (sent unscrambled) are not
        // descrambled. Track training-sequence activity with a symbol counter (see the Gen1/2 path below for the
        // rationale). Not strictly required here, the in_packet gate already excludes TS, which are never inside a
        // TLP/DLLP, but kept consistent so ts_active is always well defined.
        ts_track(st, lane, raw, control);
        if !st.lane0_only_ts_track || lane == 0 {
            st.last_lane0_sym = raw;
        }

        if in_packet != 0 && !st.ts_active && no_scramble == 0 && raw <= 0xff && !st.spec_raw {
            // De-precode (Gen4/Gen5) before descrambling, the exact mirror of the TX scramble-then-precode order.
            // Pass-through when not negotiated.
            let mut r = raw as u8;
            if precode != 0 {
                r = gen3_deprecode(r, lane, &mut st.gen3_rx);
            }
            raw = gen3_descramble(r, lane, &mut st.gen3_rx) as i32;
        }

        return raw as u32;
    }

    if no_8b10b == 0 {
        let d = data;
        let bit = |m: i32| (d & m) != 0;
        let data9 = bit(0x200);
        let data8 = bit(0x100);
        let data7 = bit(0x080);
        let data6 = bit(0x040);
        let data5 = bit(0x020);
        let data4 = bit(0x010);
        let data3 = bit(0x008);
        let data2 = bit(0x004);
        let data1 = bit(0x002);
        let data0 = bit(0x001);
        let _ = (data8, data7, data3, data1);
        let data5xnor4 = (d & 0x030) == 0x030 || (d & 0x030) == 0x000;
        let data5and4 = (d & 0x030) == 0x030;
        let data5nor4 = (d & 0x030) == 0x000;
        let data1and0 = (d & 0x003) == 0x003;
        let data1nor0 = (d & 0x003) == 0x000;
        let data2and1 = (d & 0x006) == 0x006;
        let data2nor1 = (d & 0x006) == 0x000;
        let data5to3and = (d & 0x038) == 0x038;
        let data5to2nor = (d & 0x03c) == 0x000;
        let data5to2and = (d & 0x03c) == 0x03c;
        let data7and6 = (d & 0x0c0) == 0x0c0;
        let data7nor6 = (d & 0x0c0) == 0x000;
        let data9and8 = (d & 0x300) == 0x300;
        let data9nor8 = (d & 0x300) == 0x000;
        let data9xor8 = (d & 0x300) == 0x200 || (d & 0x300) == 0x100;
        let data9to7nor = (d & 0x380) == 0x000;
        let data9to7and = (d & 0x380) == 0x380;
        let data8to6nor = (d & 0x1c0) == 0x000;

        // Run length flags of input first 4 bits
        let ones = NUM_OF_ONES4[(d & 0xf) as usize];
        let two_ones = ones == 2;
        let three_zeros = ones == 1;
        let three_ones = ones == 3;

        // Calculate bit inversion requirements for 6b/5b code
        let invert21 = two_ones && data2and1 && data5xnor4;
        let invert430 = two_ones && data2nor1 && data5xnor4;
        let invert4 = three_zeros && !data5;
        let invert3210 = three_ones && data5;
        let invert31 = two_ones && data0 && data2 && data5xnor4;
        let invert420 = two_ones && !data0 && !data2 && data5xnor4;
        let invert42 = data1nor0 && data5nor4;
        let invert310 = data1and0 && data5and4;
        let invert_all5 = (three_zeros && (data5to3and || !data4)) || data5to2nor;

        // Create an inversion mask for 6b/5b code
        let b = |v: bool| v as i32;
        let invert_mask5: i32 = (b(invert430 | invert4 | invert420 | invert42 | invert_all5) << 4)
            | (b(invert430 | invert3210 | invert31 | invert310 | invert_all5) << 3)
            | (b(invert21 | invert3210 | invert420 | invert42 | invert_all5) << 2)
            | (b(invert21 | invert3210 | invert31 | invert310 | invert_all5) << 1)
            | b(invert430 | invert3210 | invert420 | invert310 | invert_all5);

        // Low order 5 bits
        let low_bits: i32 = (d & 0x1f) ^ invert_mask5;

        // Flag condition where all 3 bits need inverting
        let invert_all3 = (data5to2nor && data9xor8) || (data7nor6 && data9and8) || (data7and6 && data9) || data8to6nor;

        // Create an inversion mask for 4b/3b code
        let invert_mask3: i32 = ((b((data9and8 && data6) || data9to7nor) << 2)
            | (b((data9nor8 && !data6) || data9to7nor) << 1)
            | b((data9and8 && data6) || data9to7and))
            | (if invert_all3 { 0x07 } else { 0 });

        // High order 3 bits
        let hibits: i32 = ((d >> 6) & 0x7) ^ invert_mask3;

        // Output is a control code, not a data byte
        let ctl = data5to2and
            || data5to2nor
            || (three_zeros && !data4 && data5 && data9to7and)
            || (three_ones && data4 && !data5 && data9to7nor);

        raw = (b(ctl) << 8) | (hibits << 5) | low_bits;
        control = b(ctl);
    } else {
        control = data & 0x100;
        raw = data;
    }

    // Scrambling

    // Decide if we're receiving a training sequence. A TS is exactly TS_LENGTH symbols (COM + 15). On the symbol after a COM
    // that is a data byte / PAD (the start of a TS, never of an ordered set whose symbols are K-codes), arm a countdown of
    // the remaining TS symbols and hold ts_active for the whole sequence; deactivate when the countdown expires.
    //
    // This is byte-identical to the legacy heuristic for Gen1/2 (where TS symbols 6..15 all repeat the identifier, so the
    // legacy code held ts_active for exactly symbols 1..15 and dropped it on symbol 16), but unlike that heuristic it also
    // spans the Gen3+ Recovery.Equalization payload symbols (positions 7..13, whose values differ from the identifier) so
    // the unscrambled EQ TS is not corrupted by re-enabled descrambling mid-sequence.
    ts_track(st, lane, raw, control);
    if !st.lane0_only_ts_track || lane == 0 {
        st.last_lane0_sym = raw;
    }

    if !st.ts_active && no_scramble == 0 && raw <= 0xff {
        raw = (raw as u32 ^ BITREV8[((st.dlfsr & 0xff00) >> 8) as usize]) as i32;
    }

    // Advance scrambler unless a SKIP, or reset if COMMA
    if raw != SKP as i32 && lane == linkwidth - 1 {
        scramble_advance(raw == COM as i32, &mut st.dlfsr);
    }

    raw as u32
}

/// The lane-0 training-sequence tracking shared by both receive paths of `Decode` (the C code repeats it inline).
fn ts_track(st: &mut CodecState, lane: i32, raw: i32, control: i32) {
    if lane == 0 {
        if st.last_lane0_sym == COM as i32 && (raw == PAD as i32 || control == 0) {
            st.ts_active = true;
            st.ts_count = TS_LENGTH as i32 - 1;
        } else if st.ts_active {
            st.ts_count -= 1;
            if st.ts_count <= 0 {
                st.ts_active = false;
            }
        }
    }
}

// C: codec.c:PciCrc
/// Calculate the CRC after the next `bits` bits of `data` (LSB first) are shifted into `crc_in`, for `poly` of `crcsize` bits.
pub fn pci_crc(data: u32, crc_in: u32, bits: u32, poly: u32, crcsize: u32) -> u32 {
    let mut crc = crc_in;
    let topbit = MAX_CRC_TOP_BIT >> MAXCRCSIZE.wrapping_sub(crcsize);
    // C: `int i; i < Bits` with `Bits` unsigned: `i` converts to unsigned for the compare
    let mut i: u32 = 0;
    while i < bits {
        let fb = (if crc & topbit != 0 { 1 } else { 0 }) ^ ((data.wrapping_shr(i)) & 1);
        crc = (crc << 1) ^ (if fb != 0 { poly } else { 0 });
        i = i.wrapping_add(1);
    }
    crc
}

// C: codec.c:InitCodec
/// Initialise the codec state for a node (the Gen3 banks are separate state in C and are left alone).
pub fn init_codec(st: &mut CodecState) {
    st.rd = [1; LANES];
    st.elfsr = DEFAULTLFSRVALUE;
    st.dlfsr = DEFAULTLFSRVALUE;
    st.ts_active = false;
    st.ts_count = 0;
    st.last_lane0_sym = 0;
}

// C: codec.c:InitCodecGen3Banks
/// Seed both Gen3 23-bit per-lane scrambler banks (TX and RX) of a node to their per-lane reset seeds. Called when a node
/// commits a Gen3+ rate (`usrconf.Use128b130b` transitions to set) so that, before any scrambled data byte flows, this
/// node's TX bank and the peer's matching RX bank both start from the identical per-lane seed. The first L0 data byte
/// therefore scrambles/descrambles in lockstep regardless of any small skew in when the two ends flip `Use128b130b` (only
/// unscrambled K-code idles/ordered sets flow in between, and those neither scramble nor advance the LFSR).
pub fn init_codec_gen3_banks(st: &mut CodecState) {
    gen3_codec_init(&mut st.gen3_tx);
    gen3_codec_init(&mut st.gen3_rx);
}

// C: codec.c:Gen3ResetTxBanks
/// Reset every lane of a node's Gen3 TX scrambler bank back to its per-lane seed. Called at each TLP/DLLP framing-token
/// boundary (STP/SDP) so that every packet's payload is scrambled starting from the same deterministic per-lane state on both
/// ends: the STP/SDP token is a K-code seen by the transmitter and receiver on the same lane at the same symbol tick, so
/// the two banks re-seed in lockstep, making each packet self-synchronising.
pub fn gen3_reset_tx_banks(st: &mut CodecState) {
    gen3_codec_init(&mut st.gen3_tx);
}

// C: codec.c:Gen3ResetRxBanks
/// Reset every lane of a node's Gen3 RX scrambler bank back to its per-lane seed (see [`gen3_reset_tx_banks`]).
pub fn gen3_reset_rx_banks(st: &mut CodecState) {
    gen3_codec_init(&mut st.gen3_rx);
}
