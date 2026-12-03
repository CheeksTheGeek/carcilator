// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHI flit packing (`chi_pin.rs`) against the field layouts of IHI0050 E.b Tables 13-6 .. 13-9 (`NodeID_Width` 7, `Req_Addr_Width` 48, 256-bit data): every field
//! is read back from its documented bit offset, the other bits are zero, the widths are the minimum totals of the tables, unpack inverts pack, and an
//! over-wide value is cut to its field.

use amba::chi::{Ch, Flit};
use amba::chi_pin::*;

fn get(w: &[u64], off: usize, width: usize) -> u64 {
    let mut v = 0u64;
    for i in 0..width {
        let p = off + i;
        if w.get(p / 64).copied().unwrap_or(0) >> (p % 64) & 1 != 0 {
            v |= 1 << i;
        }
    }
    v
}

fn ones(w: &[u64]) -> u32 {
    w.iter().map(|x| x.count_ones()).sum()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn mask(v: u64, bits: u32) -> u64 {
    v & ((1u64 << bits) - 1)
}

/// A flit of `ch` with every field random but within its documented width.
fn random_flit(r: &mut Rng, ch: Ch) -> Flit {
    let bits = |r: &mut Rng, n: u32| mask(r.next(), n);
    let mut f = Flit { ch, ..Default::default() };
    match ch {
        Ch::Req => {
            f.tgt = bits(r, 7) as u16;
            f.src = bits(r, 7) as u16;
            f.txn = bits(r, 12) as u16;
            f.ret_nid = bits(r, 7) as u16;
            f.ret_txn = bits(r, 12) as u16;
            f.opcode = bits(r, 7) as u8;
            f.size = bits(r, 3) as u8;
            f.addr = bits(r, 48);
            f.allow_retry = r.next() & 1 != 0;
            f.order = bits(r, 2) as u8;
            f.pcrd = bits(r, 4) as u8;
            f.mem_attr = bits(r, 4) as u8;
            f.snp_attr = r.next() & 1 != 0;
            f.excl = r.next() & 1 != 0;
            f.exp_ack = r.next() & 1 != 0;
        }
        Ch::Rsp => {
            f.tgt = bits(r, 7) as u16;
            f.src = bits(r, 7) as u16;
            f.txn = bits(r, 12) as u16;
            f.opcode = bits(r, 5) as u8;
            f.resp_err = bits(r, 2) as u8;
            f.resp = bits(r, 3) as u8;
            f.fwd_state = bits(r, 3) as u8;
            f.dbid = bits(r, 12) as u16;
            f.pcrd = bits(r, 4) as u8;
        }
        Ch::Snp => {
            f.src = bits(r, 7) as u16;
            f.txn = bits(r, 12) as u16;
            f.fwd_nid = bits(r, 7) as u16;
            f.fwd_txn = bits(r, 12) as u16;
            f.opcode = bits(r, 5) as u8;
            f.addr = bits(r, 45) << 3;
            f.dngsd = r.next() & 1 != 0;
            f.ret_to_src = r.next() & 1 != 0;
        }
        Ch::Dat => {
            f.tgt = bits(r, 7) as u16;
            f.src = bits(r, 7) as u16;
            f.txn = bits(r, 12) as u16;
            f.home_nid = bits(r, 7) as u16;
            f.opcode = bits(r, 4) as u8;
            f.resp_err = bits(r, 2) as u8;
            f.resp = bits(r, 3) as u8;
            f.fwd_state = bits(r, 4) as u8;
            f.dbid = bits(r, 12) as u16;
            f.data_id = bits(r, 2) as u8;
            f.be = bits(r, 32);
            for w in f.data.iter_mut() {
                *w = r.next();
            }
        }
    }
    f
}

#[test]
fn flit_widths_are_the_minimum_totals_of_tables_13_6_to_13_9() {
    assert_eq!((REQ_W, RSP_W, SNP_W, DAT_W, ADDR_BITS), (135, 65, 96, 370, 48));
    assert_eq!((flit_width(Ch::Req), flit_width(Ch::Rsp), flit_width(Ch::Snp), flit_width(Ch::Dat)), (135, 65, 96, 370));
    for ch in Ch::ALL {
        let w = pack(&Flit { ch, ..Default::default() });
        assert_eq!(w.len(), flit_width(ch).div_ceil(64), "{ch:?}");
        assert!(w.iter().all(|x| *x == 0), "{ch:?}: an all-zero flit packs to zero");
    }
}

#[test]
fn every_field_sits_at_its_documented_offset() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..4000 {
        // REQ: QoS 4, TgtID 7, SrcID 7, TxnID 12, ReturnNID 7, StashNIDValid 1, ReturnTxnID 12, Opcode 7, Size 3, Addr 48, NS 1, LikelyShared 1, AllowRetry 1,
        //      Order 2, PCrdType 4, MemAttr 4, SnpAttr 1, DoDWT/LPID 8, Excl 1, ExpCompAck 1, TagOp 2, TraceTag 1
        let f = random_flit(&mut r, Ch::Req);
        let w = pack(&f);
        let fields: [(usize, usize, u64); 15] = [
            (4, 7, f.tgt.into()),
            (11, 7, f.src.into()),
            (18, 12, f.txn.into()),
            (30, 7, f.ret_nid.into()),
            (38, 12, f.ret_txn.into()),
            (50, 7, f.opcode.into()),
            (57, 3, f.size.into()),
            (60, 48, f.addr),
            (110, 1, f.allow_retry.into()),
            (111, 2, f.order.into()),
            (113, 4, f.pcrd.into()),
            (117, 4, f.mem_attr.into()),
            (121, 1, f.snp_attr.into()),
            (130, 1, f.excl.into()),
            (131, 1, f.exp_ack.into()),
        ];
        let mut total = 0;
        for (off, width, v) in fields {
            assert_eq!(get(&w, off, width), v, "REQ offset {off}");
            total += v.count_ones();
        }
        assert_eq!(ones(&w), total, "REQ: no other bit is set");
        // RSP: QoS 4, TgtID 7, SrcID 7, TxnID 12, Opcode 5, RespErr 2, Resp 3, FwdState 3, CBusy 3, DBID 12, PCrdType 4, TagOp 2, TraceTag 1
        let f = random_flit(&mut r, Ch::Rsp);
        let w = pack(&f);
        let fields: [(usize, usize, u64); 9] = [(4, 7, f.tgt.into()), (11, 7, f.src.into()), (18, 12, f.txn.into()), (30, 5, f.opcode.into()), (35, 2, f.resp_err.into()), (37, 3, f.resp.into()), (40, 3, f.fwd_state.into()), (46, 12, f.dbid.into()), (58, 4, f.pcrd.into())];
        let mut total = 0;
        for (off, width, v) in fields {
            assert_eq!(get(&w, off, width), v, "RSP offset {off}");
            total += v.count_ones();
        }
        assert_eq!(ones(&w), total, "RSP: no other bit is set");
        // SNP: QoS 4, SrcID 7, TxnID 12, FwdNID 7, FwdTxnID 12, Opcode 5, Addr[47:3] 45, NS 1, DoNotGoToSD 1, RetToSrc 1, TraceTag 1
        let f = random_flit(&mut r, Ch::Snp);
        let w = pack(&f);
        let fields: [(usize, usize, u64); 7] = [(4, 7, f.src.into()), (11, 12, f.txn.into()), (23, 7, f.fwd_nid.into()), (30, 12, f.fwd_txn.into()), (42, 5, f.opcode.into()), (47, 45, f.addr >> 3), (93, 1, f.dngsd.into())];
        let mut total = 0;
        for (off, width, v) in fields {
            assert_eq!(get(&w, off, width), v, "SNP offset {off}");
            total += v.count_ones();
        }
        assert_eq!(get(&w, 94, 1), u64::from(f.ret_to_src), "SNP RetToSrc");
        total += u32::from(f.ret_to_src);
        assert_eq!(ones(&w), total, "SNP: no other bit is set");
        // DAT: QoS 4, TgtID 7, SrcID 7, TxnID 12, HomeNID 7, Opcode 4, RespErr 2, Resp 3, FwdState 4, CBusy 3, DBID 12, CCID 2, DataID 2, TagOp 2, Tag 8, TU 2, TraceTag 1, BE 32, Data 256
        let f = random_flit(&mut r, Ch::Dat);
        let w = pack(&f);
        let mut fields: Vec<(usize, usize, u64)> = vec![(4, 7, f.tgt.into()), (11, 7, f.src.into()), (18, 12, f.txn.into()), (30, 7, f.home_nid.into()), (37, 4, f.opcode.into()), (41, 2, f.resp_err.into()), (43, 3, f.resp.into()), (46, 4, f.fwd_state.into()), (53, 12, f.dbid.into()), (67, 2, f.data_id.into()), (82, 32, f.be)];
        for (i, d) in f.data.iter().enumerate() {
            fields.push((114 + 64 * i, 64, *d));
        }
        let mut total = 0;
        for (off, width, v) in fields {
            assert_eq!(get(&w, off, width), v, "DAT offset {off}");
            total += v.count_ones();
        }
        assert_eq!(ones(&w), total, "DAT: no other bit is set");
    }
}

#[test]
fn unpack_inverts_pack_and_a_wide_value_is_cut_to_its_field() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    for ch in Ch::ALL {
        for _ in 0..3000 {
            let f = random_flit(&mut r, ch);
            assert_eq!(unpack(ch, &pack(&f)), f, "{ch:?}");
        }
    }
    // values wider than the field are cut: TxnID 12 bits, Opcode 7, Addr 48
    let f = Flit { ch: Ch::Req, txn: 0xffff, opcode: 0xff, addr: u64::MAX, size: 7, src: 0xff, tgt: 0xff, ..Default::default() };
    let u = unpack(Ch::Req, &pack(&f));
    assert_eq!((u.txn, u.opcode, u.addr, u.size, u.src, u.tgt), (0xfff, 0x7f, (1 << 48) - 1, 7, 0x7f, 0x7f));
    // the snoop address drops bits 2:0
    let s = Flit { ch: Ch::Snp, addr: 0x1234_5678_9abf, ..Default::default() };
    assert_eq!(unpack(Ch::Snp, &pack(&s)).addr, 0x1234_5678_9ab8);
    // fields a channel does not carry are not packed: a RSP flit has no address
    let rsp = Flit { ch: Ch::Rsp, addr: 0xdead_beef, be: 5, data: [1; 4], ..Default::default() };
    assert_eq!(unpack(Ch::Rsp, &pack(&rsp)), Flit { ch: Ch::Rsp, ..Default::default() });
    // a short vector reads as zero above its end
    assert_eq!(unpack(Ch::Rsp, &[]), Flit { ch: Ch::Rsp, ..Default::default() });
}
