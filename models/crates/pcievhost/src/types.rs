// SPDX-License-Identifier: GPL-3.0-or-later
//! Types shared by every module: packets (`sPkt_t`), the packet store that replaces the C linked lists, training sequences
//! (`TS_t`), and the user callbacks.
//!
//! The C model keeps transmit and completion queues as singly linked lists of `malloc`ed `sPkt_t` with pointers into them
//! (`head_p`, `send_p`, `end_p`, `ack_to_send_p`, ...), and two packets embedded in the state (`AckHolder`, `NakHolder`) that
//! those pointers may also name. Here every packet lives in a [`PktSlab`] and a pointer is a [`PktId`]; `NextPkt` is
//! [`Pkt::next`]. The two holders are the permanent slots [`ACK_HOLDER`] and [`NAK_HOLDER`]. Ported list code stays
//! line-for-line the C code with `p->NextPkt` as `slab[p].next`.

pub use crate::consts;

/// `PktData_t`: one symbol of a packet (data byte, or a K/control code in the upper bits).
pub type PktData = u16;

/// `PKT_TERMINATION`: the end of a packet's data.
pub const PKT_TERMINATION: PktData = 0xffff;

/// `DLLP_SEQ_ID`: the `seq` of a DLLP.
pub const DLLP_SEQ_ID: i32 = -1;

/// `MAX_LINK_WIDTH`.
pub const MAX_LINK_WIDTH: usize = 16;

/// `TS_LENGTH`.
pub const TS_LENGTH: usize = 16;

/// `sPkt_t`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pkt {
    /// `NextPkt`.
    pub next: Option<PktId>,
    /// `data`, ending with [`PKT_TERMINATION`]. C code that writes past the terminator (in-place growth, the buffers had
    /// headroom) uses [`Pkt::put`], which grows the vector.
    pub data: Vec<PktData>,
    pub seq: i32,
    pub retry: i32,
    pub time_stamp: u32,
    /// Monotonic enqueue order for the delay queue (the fork's fix for the unstable `qsort`).
    pub delay_order: u32,
    pub byte_count: u32,
}

impl Pkt {
    /// `data[i] = v`, growing the buffer with [`PKT_TERMINATION`] when `i` is past its end.
    pub fn put(&mut self, i: usize, v: PktData) {
        if i >= self.data.len() {
            self.data.resize(i + 1, PKT_TERMINATION);
        }
        self.data[i] = v;
    }

    /// `data[i]`, or [`PKT_TERMINATION`] past the end (reading past the end of a C buffer is a bug; this keeps a port total).
    pub fn at(&self, i: usize) -> PktData {
        self.data.get(i).copied().unwrap_or(PKT_TERMINATION)
    }
}

/// A packet pointer (`pPkt_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PktId(pub u32);

/// `&state->AckHolder`.
pub const ACK_HOLDER: PktId = PktId(0);
/// `&state->NakHolder`.
pub const NAK_HOLDER: PktId = PktId(1);

/// Every packet of a node (`malloc`/`free` of `sPkt_t`).
#[derive(Clone, Debug)]
pub struct PktSlab {
    slots: Vec<Option<Pkt>>,
    free: Vec<u32>,
}

impl Default for PktSlab {
    fn default() -> Self {
        PktSlab { slots: vec![Some(Pkt::default()), Some(Pkt::default())], free: Vec::new() }
    }
}

impl PktSlab {
    /// `malloc` + fill.
    pub fn alloc(&mut self, p: Pkt) -> PktId {
        if let Some(i) = self.free.pop() {
            self.slots[i as usize] = Some(p);
            PktId(i)
        } else {
            self.slots.push(Some(p));
            PktId(self.slots.len() as u32 - 1)
        }
    }

    /// `free` (`DISCARD_PACKET`): returns the packet. The holders are never freed.
    pub fn take(&mut self, id: PktId) -> Pkt {
        assert!(id != ACK_HOLDER && id != NAK_HOLDER, "free of an embedded holder packet");
        let p = self.slots[id.0 as usize].take().expect("use after free of a packet");
        self.free.push(id.0);
        p
    }

    /// Is `id` a live packet?
    pub fn live(&self, id: PktId) -> bool {
        self.slots.get(id.0 as usize).is_some_and(Option::is_some)
    }
}

impl std::ops::Index<PktId> for PktSlab {
    type Output = Pkt;
    fn index(&self, id: PktId) -> &Pkt {
        self.slots[id.0 as usize].as_ref().expect("use after free of a packet")
    }
}

impl std::ops::IndexMut<PktId> for PktSlab {
    fn index_mut(&mut self, id: PktId) -> &mut Pkt {
        self.slots[id.0 as usize].as_mut().expect("use after free of a packet")
    }
}

/// `TS_t`: a received or sent training sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ts {
    pub linknum: i32,
    pub lanenum: i32,
    pub n_fts: i32,
    pub datarate: i32,
    pub control: i32,
    pub id: i32,
    pub preset: i32,
    pub coeff_cm1: i32,
    pub coeff_c0: i32,
    pub coeff_cp1: i32,
    pub fs: i32,
    pub lf: i32,
    pub eq_phase: i32,
    pub precode: i32,
    /// Raw received symbols in wire order (symbol 0 = COM).
    pub rawsym: [i32; TS_LENGTH],
}

/// `callback_t`: a received packet and its status. The callee owns the packet (the C callee had to `DISCARD_PACKET`).
pub type PktCallback = Box<dyn FnMut(Pkt, i32)>;
/// `os_callback_t`: ordered-set type, lane, the training sequence if any.
pub type OsCallback = Box<dyn FnMut(i32, i32, Option<&Ts>)>;
/// `flit_callback_t`: one reassembled TLP of the flit stream.
pub type FlitCallback = Box<dyn FnMut(&[u8])>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slab_reuses_freed_slots_and_keeps_the_holders() {
        let mut s = PktSlab::default();
        let a = s.alloc(Pkt { seq: 7, ..Default::default() });
        assert_eq!(a, PktId(2));
        s[a].next = Some(ACK_HOLDER);
        assert_eq!(s.take(a).seq, 7);
        let b = s.alloc(Pkt::default());
        assert_eq!(b, a);
        assert!(s.live(NAK_HOLDER));
        let mut p = Pkt { data: vec![1, PKT_TERMINATION], ..Default::default() };
        p.put(4, PKT_TERMINATION);
        assert_eq!(p.data, vec![1, PKT_TERMINATION, PKT_TERMINATION, PKT_TERMINATION, PKT_TERMINATION]);
    }
}
