// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHI flit packing and unpacking at the pins, exactly as IHI0050 Issue E.b Tables 13-6 .. 13-9 lay the fields out from bit 0, for the
//! configuration `NodeID_Width` = 7, `Req_Addr_Width` = 48, 256-bit data, no MPAM / RSVDC / DataCheck / Poison:
//!
//! | flit | width | field order from bit 0 |
//! |------|-------|------------------------|
//! | REQ  | 135 | QoS 4, TgtID 7, SrcID 7, TxnID 12, ReturnNID/StashNID/SLCRepHint 7, StashNIDValid/Endian/Deep 1, ReturnTxnID/StashLPID 12, Opcode 7, Size 3, Addr 48, NS 1, LikelyShared 1, AllowRetry 1, Order 2, PCrdType 4, MemAttr 4, SnpAttr 1, DoDWT/LPID/PGroupID... 8, Excl/SnoopMe 1, ExpCompAck 1, TagOp 2, TraceTag 1 |
//! | RSP  | 65 | QoS 4, TgtID 7, SrcID 7, TxnID 12, Opcode 5, RespErr 2, Resp 3, FwdState/DataPull 3, CBusy 3, DBID 12, PCrdType 4, TagOp 2, TraceTag 1 |
//! | SNP  | 96 | QoS 4, SrcID 7, TxnID 12, FwdNID 7, FwdTxnID/StashLPID/VMIDExt 12, Opcode 5, Addr 45 (`addr[47:3]`), NS 1, DoNotGoToSD 1, RetToSrc 1, TraceTag 1 |
//! | DAT  | 370 | QoS 4, TgtID 7, SrcID 7, TxnID 12, HomeNID 7, Opcode 4, RespErr 2, Resp 3, FwdState/DataPull/DataSource 4, CBusy 3, DBID 12, CCID 2, DataID 2, TagOp 2, Tag 8, TU 2, TraceTag 1, BE 32, Data 256 |
//!
//! (the totals are the minimum totals of the tables for these widths: R = 87 + RAW, T = 65, S = 51 + SAW, D = 370).
//! [`crate::chi::Flit`] carries the fields the protocol models use; the others are packed as zero.

use crate::chi::{Ch, Flit};

pub const REQ_W: usize = 135;
pub const RSP_W: usize = 65;
pub const SNP_W: usize = 96;
pub const DAT_W: usize = 370;
pub const ADDR_BITS: u32 = 48;

pub fn flit_width(ch: Ch) -> usize {
    match ch {
        Ch::Req => REQ_W,
        Ch::Rsp => RSP_W,
        Ch::Snp => SNP_W,
        Ch::Dat => DAT_W,
    }
}

/// A little-endian bit vector in 64-bit words.
struct Bits {
    w: Vec<u64>,
    pos: usize,
}

impl Bits {
    fn new(width: usize) -> Bits {
        Bits { w: vec![0; width.div_ceil(64)], pos: 0 }
    }

    fn put(&mut self, width: usize, v: u64) {
        debug_assert!(width == 64 || v >> width == 0, "value {v:#x} does not fit {width} bits");
        for i in 0..width {
            if v >> i & 1 != 0 {
                let p = self.pos + i;
                self.w[p / 64] |= 1 << (p % 64);
            }
        }
        self.pos += width;
    }

    fn skip(&mut self, width: usize) {
        self.pos += width;
    }
}

struct Rd<'a> {
    w: &'a [u64],
    pos: usize,
}

impl Rd<'_> {
    fn get(&mut self, width: usize) -> u64 {
        let mut v = 0;
        for i in 0..width {
            let p = self.pos + i;
            if self.w.get(p / 64).copied().unwrap_or(0) >> (p % 64) & 1 != 0 {
                v |= 1 << i;
            }
        }
        self.pos += width;
        v
    }

    fn skip(&mut self, width: usize) {
        self.pos += width;
    }
}

/// Pack a flit as the pins carry it.
pub fn pack(f: &Flit) -> Vec<u64> {
    let mut b = Bits::new(flit_width(f.ch));
    match f.ch {
        Ch::Req => {
            b.skip(4); // QoS
            b.put(7, f.tgt.into());
            b.put(7, f.src.into());
            b.put(12, f.txn.into());
            b.put(7, f.ret_nid.into()); // ReturnNID
            b.skip(1); // StashNIDValid
            b.put(12, f.ret_txn.into()); // ReturnTxnID
            b.put(7, f.opcode.into());
            b.put(3, f.size.into());
            b.put(ADDR_BITS as usize, f.addr & ((1 << ADDR_BITS) - 1));
            b.skip(2); // NS, LikelyShared
            b.put(1, f.allow_retry.into());
            b.put(2, f.order.into());
            b.put(4, f.pcrd.into());
            b.put(4, f.mem_attr.into());
            b.put(1, f.snp_attr.into());
            b.skip(8); // DoDWT / LPID
            b.put(1, f.excl.into());
            b.put(1, f.exp_ack.into());
            b.skip(3); // TagOp, TraceTag
        }
        Ch::Rsp => {
            b.skip(4);
            b.put(7, f.tgt.into());
            b.put(7, f.src.into());
            b.put(12, f.txn.into());
            b.put(5, f.opcode.into());
            b.put(2, f.resp_err.into()); // RespErr
            b.put(3, f.resp.into());
            b.put(3, f.fwd_state.into()); // FwdState
            b.skip(3); // CBusy
            b.put(12, f.dbid.into());
            b.put(4, f.pcrd.into());
            b.skip(3); // TagOp, TraceTag
        }
        Ch::Snp => {
            b.skip(4);
            b.put(7, f.src.into());
            b.put(12, f.txn.into());
            b.put(7, f.fwd_nid.into()); // FwdNID
            b.put(12, f.fwd_txn.into()); // FwdTxnID
            b.put(5, f.opcode.into());
            b.put(45, (f.addr & ((1 << ADDR_BITS) - 1)) >> 3);
            b.skip(1); // NS
            b.put(1, f.dngsd.into());
            b.put(1, f.ret_to_src.into());
            b.skip(1); // TraceTag
        }
        Ch::Dat => {
            b.skip(4);
            b.put(7, f.tgt.into());
            b.put(7, f.src.into());
            b.put(12, f.txn.into());
            b.put(7, f.home_nid.into()); // HomeNID
            b.put(4, f.opcode.into());
            b.put(2, f.resp_err.into()); // RespErr
            b.put(3, f.resp.into());
            b.put(4, f.fwd_state.into()); // FwdState / DataPull / DataSource
            b.skip(3); // CBusy
            b.put(12, f.dbid.into());
            b.skip(2); // CCID
            b.put(2, f.data_id.into());
            b.skip(2 + 8 + 2 + 1); // TagOp, Tag, TU, TraceTag
            b.put(32, f.be & 0xFFFF_FFFF);
            for w in f.data {
                b.put(64, w);
            }
        }
    }
    assert_eq!(b.pos, flit_width(f.ch), "flit layout of {:?}", f.ch);
    b.w
}

/// Unpack the pins of a flit of channel `ch`.
pub fn unpack(ch: Ch, w: &[u64]) -> Flit {
    let mut r = Rd { w, pos: 0 };
    let mut f = Flit { ch, ..Flit::default() };
    match ch {
        Ch::Req => {
            r.skip(4);
            f.tgt = r.get(7) as u16;
            f.src = r.get(7) as u16;
            f.txn = r.get(12) as u16;
            f.ret_nid = r.get(7) as u16;
            r.skip(1);
            f.ret_txn = r.get(12) as u16;
            f.opcode = r.get(7) as u8;
            f.size = r.get(3) as u8;
            f.addr = r.get(ADDR_BITS as usize);
            r.skip(2);
            f.allow_retry = r.get(1) != 0;
            f.order = r.get(2) as u8;
            f.pcrd = r.get(4) as u8;
            f.mem_attr = r.get(4) as u8;
            f.snp_attr = r.get(1) != 0;
            r.skip(8);
            f.excl = r.get(1) != 0;
            f.exp_ack = r.get(1) != 0;
        }
        Ch::Rsp => {
            r.skip(4);
            f.tgt = r.get(7) as u16;
            f.src = r.get(7) as u16;
            f.txn = r.get(12) as u16;
            f.opcode = r.get(5) as u8;
            f.resp_err = r.get(2) as u8;
            f.resp = r.get(3) as u8;
            f.fwd_state = r.get(3) as u8;
            r.skip(3);
            f.dbid = r.get(12) as u16;
            f.pcrd = r.get(4) as u8;
        }
        Ch::Snp => {
            r.skip(4);
            f.src = r.get(7) as u16;
            f.txn = r.get(12) as u16;
            f.fwd_nid = r.get(7) as u16;
            f.fwd_txn = r.get(12) as u16;
            f.opcode = r.get(5) as u8;
            f.addr = r.get(45) << 3;
            r.skip(1);
            f.dngsd = r.get(1) != 0;
            f.ret_to_src = r.get(1) != 0;
        }
        Ch::Dat => {
            r.skip(4);
            f.tgt = r.get(7) as u16;
            f.src = r.get(7) as u16;
            f.txn = r.get(12) as u16;
            f.home_nid = r.get(7) as u16;
            f.opcode = r.get(4) as u8;
            f.resp_err = r.get(2) as u8;
            f.resp = r.get(3) as u8;
            f.fwd_state = r.get(4) as u8;
            r.skip(3);
            f.dbid = r.get(12) as u16;
            r.skip(2);
            f.data_id = r.get(2) as u8;
            r.skip(2 + 8 + 2 + 1);
            f.be = r.get(32);
            for w in f.data.iter_mut() {
                *w = r.get(64);
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chi::op;
    use crate::types::Rng;

    fn rnd_flit(r: &mut Rng, ch: Ch) -> Flit {
        let mut f = Flit { ch, src: r.below(128) as u16, txn: r.below(4096) as u16, ..Flit::default() };
        match ch {
            Ch::Req => {
                f.tgt = r.below(128) as u16;
                f.opcode = r.below(128) as u8;
                f.size = r.below(8) as u8;
                f.addr = r.next_u64() & ((1 << 48) - 1);
                f.allow_retry = r.pct(50);
                f.order = r.below(4) as u8;
                f.pcrd = r.below(16) as u8;
                f.mem_attr = r.below(16) as u8;
                f.snp_attr = r.pct(50);
                f.excl = r.pct(50);
                f.exp_ack = r.pct(50);
                f.ret_nid = r.below(128) as u16;
                f.ret_txn = r.below(4096) as u16;
            }
            Ch::Rsp => {
                f.tgt = r.below(128) as u16;
                f.opcode = r.below(32) as u8;
                f.resp = r.below(8) as u8;
                f.dbid = r.below(4096) as u16;
                f.pcrd = r.below(16) as u8;
                f.fwd_state = r.below(8) as u8;
                f.resp_err = r.below(4) as u8;
            }
            Ch::Snp => {
                f.opcode = r.below(32) as u8;
                f.addr = (r.next_u64() & ((1 << 48) - 1)) & !7;
                f.dngsd = r.pct(50);
                f.ret_to_src = r.pct(50);
                f.fwd_nid = r.below(128) as u16;
                f.fwd_txn = r.below(4096) as u16;
            }
            Ch::Dat => {
                f.tgt = r.below(128) as u16;
                f.opcode = r.below(16) as u8;
                f.resp = r.below(8) as u8;
                f.dbid = r.below(4096) as u16;
                f.data_id = r.below(4) as u8;
                f.be = r.next_u64() & 0xFFFF_FFFF;
                f.home_nid = r.below(128) as u16;
                f.fwd_state = r.below(16) as u8;
                f.resp_err = r.below(4) as u8;
                f.data = [r.next_u64(), r.next_u64(), r.next_u64(), r.next_u64()];
            }
        }
        f
    }

    #[test]
    fn widths_are_the_table_minimums() {
        assert_eq!([REQ_W, RSP_W, SNP_W, DAT_W], [87 + 48, 65, 51 + 45, 370]);
        for ch in Ch::ALL {
            assert_eq!(pack(&Flit { ch, ..Flit::default() }).len(), flit_width(ch).div_ceil(64));
        }
    }

    #[test]
    fn roundtrip_random() {
        let mut r = Rng::new(7);
        for _ in 0..2000 {
            for ch in Ch::ALL {
                let f = rnd_flit(&mut r, ch);
                assert_eq!(unpack(ch, &pack(&f)), f, "{ch:?}");
            }
        }
    }

    /// Known answers: the bit positions of Tables 13-6 .. 13-9 (counted by hand from the field order).
    #[test]
    fn field_positions() {
        let bit = |w: &[u64], p: usize, n: usize| (0..n).fold(0u64, |a, i| a | (w[(p + i) / 64] >> ((p + i) % 64) & 1) << i);
        let req = pack(&Flit { ch: Ch::Req, tgt: 0x55, src: 0x2a, txn: 0xabc, opcode: op::READ_SHARED, size: 6, addr: 0x4000_1040, allow_retry: true, order: 2, mem_attr: 0xd, exp_ack: true, ..Flit::default() });
        assert_eq!(bit(&req, 4, 7), 0x55); // TgtID
        assert_eq!(bit(&req, 11, 7), 0x2a); // SrcID
        assert_eq!(bit(&req, 18, 12), 0xabc); // TxnID
        let rr = pack(&Flit { ch: Ch::Req, ret_nid: 0x21, ret_txn: 0x5a5, opcode: op::READ_NO_SNP, ..Flit::default() });
        assert_eq!((bit(&rr, 30, 7), bit(&rr, 38, 12)), (0x21, 0x5a5)); // ReturnNID, ReturnTxnID
        assert_eq!(bit(&req, 50, 7), u64::from(op::READ_SHARED)); // Opcode after QoS 4 + 7 + 7 + 12 + ReturnNID 7 + 1 + ReturnTxnID 12
        assert_eq!(bit(&req, 57, 3), 6); // Size
        assert_eq!(bit(&req, 60, 48), 0x4000_1040); // Addr
        assert_eq!(bit(&req, 110, 1), 1); // AllowRetry after NS, LikelyShared
        assert_eq!(bit(&req, 111, 2), 2); // Order
        assert_eq!(bit(&req, 117, 4), 0xd); // MemAttr after PCrdType 4
        assert_eq!(bit(&req, 130, 1), 0); // Excl: after SnpAttr 1 and the 8-bit LPID field
        assert_eq!(bit(&req, 131, 1), 1); // ExpCompAck
        let rsp = pack(&Flit { ch: Ch::Rsp, tgt: 3, src: 4, txn: 5, opcode: op::COMP_DBID_RESP, resp: 6, dbid: 0x123, ..Flit::default() });
        assert_eq!(bit(&rsp, 30, 5), u64::from(op::COMP_DBID_RESP));
        assert_eq!(bit(&rsp, 37, 3), 6); // Resp after RespErr 2
        assert_eq!(bit(&pack(&Flit { ch: Ch::Rsp, resp_err: 1, ..Flit::default() }), 35, 2), 1); // RespErr after the 5-bit opcode
        assert_eq!(bit(&pack(&Flit { ch: Ch::Dat, resp_err: 1, ..Flit::default() }), 41, 2), 1); // RespErr after the 4-bit opcode
        assert_eq!(bit(&rsp, 46, 12), 0x123); // DBID after FwdState 3, CBusy 3
        assert_eq!(bit(&pack(&Flit { ch: Ch::Rsp, fwd_state: 6, ..Flit::default() }), 40, 3), 6); // FwdState after Resp
        let snp = pack(&Flit { ch: Ch::Snp, src: 9, txn: 0x777, opcode: op::SNP_UNIQUE, addr: 0x4000_0040, dngsd: true, ..Flit::default() });
        assert_eq!(bit(&snp, 42, 5), u64::from(op::SNP_UNIQUE));
        assert_eq!(bit(&snp, 47, 45), 0x4000_0040 >> 3);
        let sf = pack(&Flit { ch: Ch::Snp, fwd_nid: 0x33, fwd_txn: 0xabc, opcode: op::SNP_SHARED_FWD, ..Flit::default() });
        assert_eq!((bit(&sf, 23, 7), bit(&sf, 30, 12), bit(&sf, 42, 5)), (0x33, 0xabc, 0x11)); // FwdNID, FwdTxnID, Opcode
        assert_eq!(bit(&snp, 92, 1), 0); // NS
        assert_eq!(bit(&snp, 93, 1), 1); // DoNotGoToSD
        let d = pack(&Flit { ch: Ch::Dat, tgt: 1, src: 2, txn: 3, opcode: op::COMP_DATA, resp: 5, dbid: 0x44, data_id: 2, be: 0xFFFF_FFFF, data: [1, 2, 3, 4], ..Flit::default() });
        assert_eq!(bit(&d, 37, 4), u64::from(op::COMP_DATA));
        assert_eq!(bit(&d, 43, 3), 5);
        let hd = pack(&Flit { ch: Ch::Dat, home_nid: 0x6a, fwd_state: 0x7, ..Flit::default() });
        assert_eq!((bit(&hd, 30, 7), bit(&hd, 46, 4)), (0x6a, 7)); // HomeNID, FwdState
        assert_eq!(bit(&d, 53, 12), 0x44);
        assert_eq!(bit(&d, 67, 2), 2); // DataID after CCID 2
        assert_eq!(bit(&d, 82, 32), 0xFFFF_FFFF); // BE
        assert_eq!(bit(&d, 114, 64), 1); // Data
        assert_eq!(bit(&d, 306, 64), 4);
    }
}
