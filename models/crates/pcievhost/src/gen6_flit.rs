// SPDX-License-Identifier: GPL-3.0-or-later
//! C: gen6_flit.c/.h (Gen6 flit-mode link layer: typed flits P/T, L0p byte striping S). Port: group A2 (PORTING.md).
//!
//! Phase P packs a TLP/DLLP byte stream into fixed flits (TLPs may span flits) and reassembles it; phase T gives each flit a
//! type (protocol / IDLE / NOP) and variant (standard 236B vs latency-optimised) in the first payload byte; phase S
//! byte-stripes a flit round-robin across the active lane subset (L0p) and reassembles it.
//!
//! The C enums can hold any int through casts (`(Gen6FlitType_t)(payload[0] & 0x0f)`), so the types here are newtypes over
//! `i32` with the named values as associated constants.

use crate::flit::{flit_pack, flit_unpack, FLIT_PAYLOAD_MAX, FLIT_SIZE};

/// Flit type carried in header byte bits[3:0] (C `Gen6FlitType_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Gen6FlitType(pub i32);

impl Gen6FlitType {
    /// Carries TLP/DLLP payload.
    pub const PROTOCOL: Gen6FlitType = Gen6FlitType(0x01);
    /// Logical idle (no payload).
    pub const IDLE: Gen6FlitType = Gen6FlitType(0x02);
    /// Keep-alive / latency filler.
    pub const NOP: Gen6FlitType = Gen6FlitType(0x03);
}

/// Flit variant carried in header byte bit 4 (C `Gen6FlitVariant_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Gen6FlitVariant(pub i32);

impl Gen6FlitVariant {
    /// Standard flit: full content capacity.
    pub const STD: Gen6FlitVariant = Gen6FlitVariant(0);
    /// Latency-optimised: reduced content, lower latency.
    pub const LOPT: Gen6FlitVariant = Gen6FlitVariant(1);
}

/// Header bytes (type/variant) inside the payload.
pub const GEN6_FLIT_HDR: i32 = 1;
/// Content capacity of a standard flit.
pub const GEN6_CONTENT_STD: i32 = FLIT_PAYLOAD_MAX as i32 - GEN6_FLIT_HDR; // 233
/// Content capacity of a latency-optimised flit.
pub const GEN6_CONTENT_LOPT: i32 = 128;

// C: gen6_flit.c:Gen6FlitContentCap
/// Content capacity in bytes for a variant.
pub fn gen6_flit_content_cap(v: Gen6FlitVariant) -> i32 {
    if v == Gen6FlitVariant::LOPT {
        GEN6_CONTENT_LOPT
    } else {
        GEN6_CONTENT_STD
    }
}

// C: gen6_flit.c:hdr_byte
/// Header byte: bits[3:0] = type, bit[4] = variant.
fn hdr_byte(t: Gen6FlitType, v: Gen6FlitVariant) -> u8 {
    ((t.0 & 0x0f) | ((v.0 & 1) << 4)) as u8
}

// C: gen6_flit.c:Gen6FlitBuild
/// Build one typed flit from `content` (clamped to the variant's capacity) via `flit_pack` (CRC + ECC applied) into `flit`.
/// Returns the content bytes consumed.
pub fn gen6_flit_build(
    ty: Gen6FlitType,
    variant: Gen6FlitVariant,
    content: Option<&[u8]>,
    content_len: i32,
    flit: &mut [u8],
) -> i32 {
    let cap = gen6_flit_content_cap(variant);
    let mut content_len = content_len;
    if content_len > cap {
        content_len = cap;
    }
    if content_len < 0 {
        content_len = 0;
    }

    // C-BUG: with a NULL `content` the C leaves `payload[1..]` uninitialised and packs the stack garbage into the flit; the port
    // packs zeros (the only deterministic reading).
    let mut payload = [0u8; FLIT_PAYLOAD_MAX];
    payload[0] = hdr_byte(ty, variant);
    if let (true, Some(c)) = (content_len > 0, content) {
        payload[1..1 + content_len as usize].copy_from_slice(&c[..content_len as usize]);
    }

    flit_pack(Some(&payload), GEN6_FLIT_HDR + content_len, flit);
    content_len
}

// C: gen6_flit.c:Gen6FlitParse
/// Parse one flit: `flit_unpack` (ECC-correct + CRC-check), then read type/variant + content. Outputs (C: may be NULL) are
/// untouched on failure. Returns 0 if good (including corrected), non-zero if bad (replay).
pub fn gen6_flit_parse(
    flit: &mut [u8],
    ty: Option<&mut Gen6FlitType>,
    variant: Option<&mut Gen6FlitVariant>,
    content: Option<&mut [u8]>,
    content_len: Option<&mut i32>,
) -> i32 {
    let mut payload = [0u8; FLIT_PAYLOAD_MAX];
    let mut plen = 0;
    let mut corrected = 0;
    let mut crc_ok = 0;
    let rc = flit_unpack(flit, Some(&mut payload), Some(&mut plen), Some(&mut corrected), Some(&mut crc_ok));
    if rc != 0 || crc_ok == 0 {
        return if rc != 0 { rc } else { -1 }; // uncorrectable => replay
    }

    if plen < GEN6_FLIT_HDR {
        plen = GEN6_FLIT_HDR;
    }
    if let Some(t) = ty {
        *t = Gen6FlitType((payload[0] & 0x0f) as i32);
    }
    if let Some(v) = variant {
        *v = Gen6FlitVariant(((payload[0] >> 4) & 1) as i32);
    }
    let clen = plen - GEN6_FLIT_HDR;
    if let (Some(c), true) = (content, clen > 0) {
        c[..clen as usize].copy_from_slice(&payload[1..1 + clen as usize]);
    }
    if let Some(l) = content_len {
        *l = clen;
    }
    0
}

/// TLP/DLLP byte-stream to flit-sequence transmitter state (C `Gen6FlitTx_t`).
#[derive(Clone, Debug)]
pub struct Gen6FlitTx {
    /// Buffered content.
    pub buf: [u8; FLIT_PAYLOAD_MAX],
    /// Bytes buffered.
    pub fill: i32,
    /// Flit variant.
    pub variant: Gen6FlitVariant,
}

impl Default for Gen6FlitTx {
    fn default() -> Self {
        Gen6FlitTx { buf: [0; FLIT_PAYLOAD_MAX], fill: 0, variant: Gen6FlitVariant::STD }
    }
}

/// Callback receiving each emitted flit (C `void (*emit)(const uint8_t flit[256], void *u)`; the user pointer is a closure
/// capture here).
pub type Gen6FlitEmit<'a> = Option<&'a mut dyn FnMut(&[u8; FLIT_SIZE])>;

// C: gen6_flit.c:Gen6FlitTxInit
/// Reset the transmitter for `variant`.
pub fn gen6_flit_tx_init(tx: &mut Gen6FlitTx, variant: Gen6FlitVariant) {
    tx.fill = 0;
    tx.variant = variant;
}

// C: gen6_flit.c:Gen6FlitTxPush
/// Append TLP/DLLP bytes; whenever a flit's content fills, emit it via `emit`. Returns the number of flits emitted.
pub fn gen6_flit_tx_push(tx: &mut Gen6FlitTx, data: &[u8], len: i32, mut emit: Gen6FlitEmit<'_>) -> i32 {
    let cap = gen6_flit_content_cap(tx.variant);
    let mut emitted = 0;
    let mut i = 0;
    while i < len {
        let mut take = cap - tx.fill;
        if take > len - i {
            take = len - i;
        }
        let (f, iu, t) = (tx.fill as usize, i as usize, take as usize);
        tx.buf[f..f + t].copy_from_slice(&data[iu..iu + t]);
        tx.fill += take;
        i += take;
        if tx.fill == cap {
            let mut flit = [0u8; FLIT_SIZE];
            let buf = tx.buf;
            gen6_flit_build(Gen6FlitType::PROTOCOL, tx.variant, Some(&buf), tx.fill, &mut flit);
            if let Some(e) = emit.as_deref_mut() {
                e(&flit);
            }
            emitted += 1;
            tx.fill = 0;
        }
    }
    emitted
}

// C: gen6_flit.c:Gen6FlitTxFlush
/// Emit any buffered remainder as a final (padded) protocol flit. Returns 1 if a flit was emitted, else 0.
pub fn gen6_flit_tx_flush(tx: &mut Gen6FlitTx, emit: Gen6FlitEmit<'_>) -> i32 {
    if tx.fill == 0 {
        return 0;
    }
    let mut flit = [0u8; FLIT_SIZE];
    let buf = tx.buf;
    gen6_flit_build(Gen6FlitType::PROTOCOL, tx.variant, Some(&buf), tx.fill, &mut flit);
    if let Some(e) = emit {
        e(&flit);
    }
    tx.fill = 0;
    1
}

// C: gen6_flit.c:Gen6FlitRx
/// Receive one flit; recovered content of protocol flits is written to `out` (IDLE/NOP contribute nothing) and its length
/// to `appended`. Returns 0 if delivered, non-zero if uncorrectable (replay).
pub fn gen6_flit_rx(flit: &mut [u8], out: Option<&mut [u8]>, mut appended: Option<&mut i32>) -> i32 {
    let mut ty = Gen6FlitType::default();
    let mut var = Gen6FlitVariant::default();
    let mut content = [0u8; FLIT_PAYLOAD_MAX];
    let mut clen = 0;
    let rc = gen6_flit_parse(flit, Some(&mut ty), Some(&mut var), Some(&mut content), Some(&mut clen));
    if let Some(a) = appended.as_deref_mut() {
        *a = 0;
    }
    if rc != 0 {
        return rc; // uncorrectable => replay
    }
    if ty == Gen6FlitType::PROTOCOL && clen > 0 {
        if let Some(o) = out {
            o[..clen as usize].copy_from_slice(&content[..clen as usize]);
        }
        if let Some(a) = appended {
            *a = clen;
        }
    }
    0
}

// C: gen6_flit.c:Gen6FlitStripe
/// Stripe `flit` round-robin across `n_active` lanes into `lanebuf[lane][..]`; `counts[lane]` receives each lane's byte
/// count. `n_active < 1` is treated as 1.
pub fn gen6_flit_stripe(flit: &[u8], n_active: i32, lanebuf: &mut [[u8; FLIT_SIZE]], counts: &mut [i32]) {
    let n_active = if n_active < 1 { 1 } else { n_active };
    counts[..n_active as usize].fill(0);
    for (i, &b) in flit.iter().enumerate().take(FLIT_SIZE) {
        let l = i % n_active as usize;
        lanebuf[l][counts[l] as usize] = b;
        counts[l] += 1;
    }
}

// C: gen6_flit.c:Gen6FlitDestripe
/// Inverse of `gen6_flit_stripe`: reassemble `flit` from the per-lane buffers. `n_active < 1` is treated as 1.
pub fn gen6_flit_destripe(flit: &mut [u8], n_active: i32, lanebuf: &[[u8; FLIT_SIZE]]) {
    let n_active = if n_active < 1 { 1 } else { n_active };
    let mut pos = [0usize; 64];
    for (i, f) in flit.iter_mut().enumerate().take(FLIT_SIZE) {
        let l = i % n_active as usize;
        *f = lanebuf[l][pos[l]];
        pos[l] += 1;
    }
}
