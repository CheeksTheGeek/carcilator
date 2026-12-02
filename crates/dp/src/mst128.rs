// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MST over 128b/132b (rules `DP-T16` .. `DP-T19`; DP2 2.7.2, 2.7.3, 2.7.6, 5.7.5, Tables 2-147 .. 2-150).
//!
//! In the 128b/132b Link Layer an MTP is 64 link symbol cycles (time slots 0 .. 63; unlike 8b/10b there is no MTP header, so slot 0 carries payload) and a Link Layer frame is an LLCP
//! and 1024 MTPs. The VC payload ID table is the same DPCD table (001C0h .. 001C2h writes, 002C0h / 002C1h .. 002FFh readback, Table 2-149 with time slot 0); the allocation trigger
//! is not a control sequence in an MTP header but bit 0 (ACT) of LLCP data link symbol 0 (Table 2-148): "If an ACT is transmitted in the LLCP in Link Layer Frame N, the new allocation takes
//! effect in MTP0 of Link Layer Frame N" (2.7.3). Unallocated time slots carry zero data link symbols (Table 2-147, V2); in an allocated time slot with no stream data the DPTX sends the
//! VC Payload Fill control link symbol VCPF (Table 3-21: 1001b; 2.6.3.2.1 for the 8b/10b equivalent, **defined here** for 128b/132b: the DP2 text of 2.7 does not name the fill of an
//! idle allocated slot). A DPTX "shall issue a Time Slot Allocation AUX write transaction, irrespective of transmitting a single stream or multiple streams" and sets the ACT bit
//! (5.7.5): `Mst128::single_stream` says a link has no table writes at all (the single stream models of `v128.rs`).
//!
//! The per-slot PBN values of Table 2-150 give the slot count of a payload: `pbn_slots`.

use crate::mutation::limu;
use crate::rules::Rule;
use crate::v128::{self, C, MTP_LEN, ctl};

/// VCPF, the VC Payload Fill control link symbol (Table 3-21).
pub const VCPF: u8 = 9;

/// PBN of one time slot in hundredths (Table 2-150: UHBR10 / 13.5 / 20 at 4 / 2 / 1 lanes).
pub fn pbn_per_slot_x100(rate: u8, lanes: u32) -> Option<u64> {
    // rate: the LINK_BW_SET value of 128b/132b: 1 UHBR10, 4 UHBR13.5, 2 UHBR20
    Some(match (rate, lanes) {
        (2, 4) => 17909,
        (2, 2) => 8955,
        (2, 1) => 4477,
        (4, 4) => 12089,
        (4, 2) => 6044,
        (4, 1) => 3022,
        (1, 4) => 8955,
        (1, 2) => 4477,
        (1, 1) => 2239,
        _ => return None,
    })
}

/// Time slots of a VC payload of `pbn` (CEIL(PBN / PBN per slot)).
pub fn pbn_slots(pbn: u32, rate: u8, lanes: u32) -> Option<u32> {
    let per = pbn_per_slot_x100(rate, lanes)?;
    Some((u64::from(pbn) * 100).div_ceil(per) as u32)
}

/// One payload of the VC payload ID table.
pub type Alloc = (u8, u8, u8);

/// The table as 64 slot owners (0 unallocated).
pub fn table_of(a: &[Alloc]) -> [u8; 64] {
    let mut t = [0u8; 64];
    for &(id, start, count) in a {
        for s in start..start.saturating_add(count) {
            if s < 64 {
                t[usize::from(s)] = id;
            }
        }
    }
    t
}

/// The cycles of one Link Layer frame of several streams: stream `id` shows the test pattern shifted by `8 (id - 1)` pixels, owns the slots of the table, fills what it does not use
/// with VCPF; unallocated slots are zero; `act` sets the ACT bit.
pub fn link_frame(table: &[u8; 64], act: bool, cfgs: &[v128::Cfg]) -> Vec<C> {
    let mut out = vec![C::Ctl(ctl::LLCP_MARKER), C::Data([u32::from(act); 4]), C::Data([0; 4]), C::Data([0; 4])];
    let streams: Vec<(u8, Vec<C>)> = {
        let mut ids: Vec<u8> = table.iter().copied().filter(|&i| i != 0).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().map(|id| (id, v128::frame_cycles(&v128::Cfg { shift: 8 * (usize::from(id) - 1), ..cfgs.get(usize::from(id) - 1).copied().unwrap_or_default() }))).collect()
    };
    let mut pos: std::collections::BTreeMap<u8, usize> = Default::default();
    for _ in 0..v128::MTPS_PER_FRAME {
        for &id in table.iter() {
            if id == 0 {
                out.push(C::Data([0; 4]));
            } else {
                let p = pos.entry(id).or_insert(0);
                let st = &streams.iter().find(|s| s.0 == id).expect("stream").1;
                out.push(st.get(*p).copied().unwrap_or(C::Ctl(VCPF)));
                *p += 1;
            }
        }
    }
    out
}

/// The VC payload ID table and ACT discipline of a 128b/132b link, and the judge of its Link Layer frames.
pub struct Mst128 {
    pub viol: Vec<(Rule, String)>,
    staged: Vec<Alloc>,
    active: [u8; 64],
    pending: bool,
    /// The link has had table writes (a multi-stream link); without any, one stream owns the first slots (the model of `v128.rs`).
    pub used: bool,
    pub acts: u64,
    pub frames: u64,
    /// Frames of each stream that were judged.
    pub stream_frames: std::collections::BTreeMap<u8, u64>,
    /// The LINK_BW_SET (1, 2, 4) and lane count for the PBN rule.
    pub rate: u8,
    pub lanes: u32,
}

impl Default for Mst128 {
    fn default() -> Mst128 {
        Mst128::new()
    }
}

impl Mst128 {
    pub fn new() -> Mst128 {
        Mst128 { viol: vec![], staged: vec![], active: [0; 64], pending: false, used: false, acts: 0, frames: 0, stream_frames: Default::default(), rate: 1, lanes: 4 }
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        if !crate::mutation::off(r.id()) {
            self.viol.push((r, m.into()));
        }
    }

    pub fn active(&self) -> [u8; 64] {
        self.active
    }

    pub fn active_allocs(&self) -> Vec<Alloc> {
        let mut out: Vec<Alloc> = vec![];
        for (s, &id) in self.active.iter().enumerate() {
            if id == 0 {
                continue;
            }
            match out.last_mut() {
                Some(l) if l.0 == id && usize::from(l.1) + usize::from(l.2) == s => l.2 += 1,
                _ => out.push((id, s as u8, 1)),
            }
        }
        out
    }

    /// A write of one (id, start slot, count) triplet to 001C0h .. 001C2h.
    pub fn table_write(&mut self, id: u8, start: u8, count: u8) {
        self.used = true;
        if id == 0 && start == 0 && count == 0x3f {
            self.staged.clear();
        } else {
            self.staged.retain(|a| a.0 != id);
            if count != 0 {
                let end = u64::from(start) + u64::from(count);
                if end > limu("T128_slots", 64) {
                    self.v(Rule::AllocTable128, format!("VC payload {id}: slots {start} .. {} (64 time slots 0 .. 63 at most)", end - 1));
                }
                if id > 63 {
                    self.v(Rule::AllocTable128, format!("VC payload ID {id}: the table has 63 payload identifiers (1 .. 63)"));
                }
                let other = self.staged.iter().find(|a| u64::from(a.1) < end && u64::from(start) < u64::from(a.1) + u64::from(a.2)).copied();
                if let Some(o) = other {
                    self.v(Rule::AllocTable128, format!("VC payload {id} (slots {start} .. {}) overlaps VC payload {} (slots {} .. {})", end - 1, o.0, o.1, u32::from(o.1) + u32::from(o.2) - 1));
                }
                self.staged.push((id, start, count));
            }
        }
        self.pending = true;
    }

    /// A Payload Bandwidth Number `pbn` was allocated `slots` time slots (the table write of the payload).
    pub fn alloc_pbn(&mut self, pbn: u32, slots: u32) {
        if let Some(want) = pbn_slots(pbn, self.rate, self.lanes)
            && want != slots
        {
            self.v(Rule::PbnSlots128, format!("PBN {pbn} needs {want} time slots (Table 2-150), {slots} allocated"));
        }
    }

    /// The staged table; the harness reads it for the expected frame.
    pub fn staged(&self) -> Vec<Alloc> {
        self.staged.clone()
    }

    /// Judge one Link Layer frame (all its cycles): the LLCP ACT bit and the allocation that applies from MTP0 of this frame, the slots against it and every stream.
    pub fn frame(&mut self, c: &[C], pixel_rate_hz: u64, audio_fs_hz: u64) {
        self.frames += 1;
        let act = matches!(c.get(1), Some(C::Data(d)) if d[0] & 1 != 0);
        if act {
            self.acts += 1;
            if !self.pending {
                self.v(Rule::ActLlcp128, "the ACT bit of the LLCP is set but no VC payload ID table update is pending".to_string());
            }
            self.active = table_of(&self.staged);
            self.pending = false;
        } else if !self.used && self.active == [0; 64] {
            return;
        }
        let body = c.get(4..).unwrap_or(&[]);
        let mut streams: std::collections::BTreeMap<u8, Vec<C>> = Default::default();
        for (i, s) in body.iter().enumerate() {
            let id = self.active[i % MTP_LEN];
            if id == 0 {
                if *s != C::Data([0; 4]) {
                    self.v(Rule::UnallocatedZero128, format!("MTP {} slot {}: {s:08x?} in a time slot no VC payload owns", i / MTP_LEN, i % MTP_LEN));
                    break;
                }
            } else {
                streams.entry(id).or_default().push(*s);
            }
        }
        for (id, st) in streams {
            *self.stream_frames.entry(id).or_default() += 1;
            let shift = 8 * (usize::from(id) - 1);
            for (r, m) in v128::check_stream(&st, shift, VCPF, pixel_rate_hz, audio_fs_hz) {
                self.v(r, format!("VC payload {id}: {m}"));
            }
            // behind the stream's frame the allocated slots carry VCPF
            let n = v128::frame_cycles(&v128::Cfg { shift, ..Default::default() }).len();
            if let Some(i) = st.iter().skip(n).position(|c| *c != C::Ctl(VCPF)) {
                self.v(Rule::VcpfFill128, format!("VC payload {id}: cycle {} of the payload after the stream's frame is {:08x?}, not VCPF", n + i, st[n + i]));
            }
        }
    }
}
