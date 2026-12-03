// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bit-exact slot layouts (CXL 4.0 4.2.3 Figures 4-8 .. 4-36 for the 68B flit, 4.3.3 Figures 4-46 .. 4-68 for the 256B flit).
//!
//! The layouts are DATA: `docs/ref/cxl/slot_formats.def` transcribed from the figures, turned into `slots_data.rs` (and the SystemVerilog functions of
//! `rtl/cxl_ref/cxl_slots.svh`) by `tools/cxl/gen_slots.py`. A message is first packed in its contiguous field order (`msg::layout`) as a value per field; this module
//! scatters the fields over the slot bits and gathers them back. A slot is 16 bytes; for the header slot of the 68B flit bytes 0..3 are the flit header and for the
//! 256B flit bits 3:0 of byte 0 are the SlotFmt: neither is touched here.

use crate::msg::{F, Kind, Msg, Pack};
pub use crate::slots_data::{FORMATS, Fmt, Seg};

/// The 68B slot format `n` of a header slot (`hdr`) or a generic slot; `dn`: H2D / M2S direction. Format number 16 of a generic slot is the byte enable slot (G0 with BE).
pub fn fmt68(dn: bool, hdr: bool, n: u8) -> Option<&'static Fmt> {
    FORMATS.iter().find(|f| f.ver == 68 && f.dn == dn && f.hdr == hdr && f.n == n)
}

/// The 256B slot format `n` (the format number selects the direction).
pub fn fmt256(n: u8) -> Option<&'static Fmt> {
    FORMATS.iter().find(|f| f.ver == 256 && f.n == n)
}

fn set_bit(b: &mut [u8; 16], pos: usize, v: bool) {
    if v {
        b[pos / 8] |= 1 << (pos % 8);
    }
}

fn get_bit(b: &[u8; 16], pos: usize) -> bool {
    b[pos / 8] >> (pos % 8) & 1 != 0
}

/// Scatter the messages (one `Option` per message position of the format; `None`: not valid, its bits stay 0) into the slot bytes (OR-ed in).
pub fn pack(f: &Fmt, pack: Pack, msgs: &[Option<Msg>], slot: &mut [u8; 16]) {
    for s in f.segs {
        let Some(Some(m)) = msgs.get(s.msg as usize) else { continue };
        let v = m.get_field(s.field, pack) >> s.flo;
        for i in 0..s.w as usize {
            set_bit(slot, s.bit as usize + i, (v >> i) & 1 != 0);
        }
    }
}

/// Gather the messages of a slot; a message whose Val bit is clear is `None`.
pub fn unpack(f: &Fmt, pack: Pack, slot: &[u8; 16]) -> Vec<Option<Msg>> {
    let mut out = vec![];
    for (i, k) in f.kinds.iter().enumerate() {
        let segs = || f.segs.iter().filter(move |s| s.msg as usize == i);
        let val = segs().find(|s| s.field == F::Val).is_some_and(|s| get_bit(slot, s.bit as usize));
        if !val {
            out.push(None);
            continue;
        }
        let mut m = Msg::new(*k);
        let mut acc: Vec<(F, u64)> = vec![];
        for s in segs() {
            let mut v = 0u64;
            for b in 0..s.w as usize {
                v |= (get_bit(slot, s.bit as usize + b) as u64) << b;
            }
            v <<= s.flo;
            match acc.iter_mut().find(|a| a.0 == s.field) {
                Some(a) => a.1 |= v,
                None => acc.push((s.field, v)),
            }
        }
        for (fld, v) in acc {
            m.set_field(fld, pack, v);
        }
        out.push(Some(m));
    }
    out
}

/// The width in bits of each field of message `i` of the format as the figure carries it (the sum of its pieces).
pub fn carried_width(f: &Fmt, msg: usize, field: F) -> u32 {
    f.segs.iter().filter(|s| s.msg as usize == msg && s.field == field).map(|s| s.w as u32).sum()
}

/// Kind of message `i` of a format.
pub fn kind_of(f: &Fmt, i: usize) -> Kind {
    f.kinds[i]
}

/// The lowest slot bit in `low .. high` that is set although no message of the first `nmsg` messages of the format places a field there (a reserved bit: the RSVD
/// bits of the figures and every bit of a position the format does not have), or `None`.
pub fn reserved_bit_set(f: &Fmt, nmsg: usize, low: usize, high: usize, slot: &[u8; 16]) -> Option<usize> {
    let mut used = [false; 128];
    for s in f.segs.iter().filter(|s| (s.msg as usize) < nmsg) {
        for b in s.bit as usize..(s.bit + s.w) as usize {
            used[b] = true;
        }
    }
    (low..high.min(128)).find(|b| !used[*b] && get_bit(slot, *b))
}
