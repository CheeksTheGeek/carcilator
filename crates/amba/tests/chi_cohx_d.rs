// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Survivors of group D of `tools/mutate/logic.py` for the CHI monitor (`chi.rs`). Each test asserts the rule that a clause of IHI0050 E.b gives
//! (rule ids of `docs/ref/chi/rules.md`) or a value the code documents ("defined here"); none of them is a digest.

use amba::chi::op::*;
use amba::chi::*;

const RN: u16 = 1;
const HN: u16 = 10;
const RN2: u16 = 2;
const A: u64 = 0x1000;

struct Tb {
    ck: Checker,
    c: u64,
}

impl Tb {
    /// Three links in RUN: RN to HN (0), HN to SN (1), RN2 to HN (2, the DVM recipient); `db` = the data channel width in bytes.
    fn up(db: usize) -> Tb {
        let l = |sn| LinkCfg { req_dir: Dir::AtoB, sn_link: sn };
        let mut t = Tb { ck: Checker::new(ChiCfg::new(vec![l(false), l(true), l(false)], db)), c: 0 };
        for link in 0..3 {
            for d in [Dir::AtoB, Dir::BtoA] {
                t.ev(Ev::Active { link, dir: d, req: true, ack: false });
                t.ev(Ev::Active { link, dir: d, req: true, ack: true });
            }
        }
        t
    }
    fn ev(&mut self, e: Ev) {
        self.c += 1;
        self.ck.event(self.c, e);
    }
    fn on_link(&mut self, link: usize, dir: Dir, f: Flit) {
        self.ev(Ev::Lcrd { link, dir, ch: f.ch });
        self.ev(Ev::Flit { link, dir, flit: f });
    }
    fn put_hn(&mut self, f: Flit) {
        self.on_link(0, Dir::AtoB, f);
    }
    fn put_rn(&mut self, f: Flit) {
        self.on_link(0, Dir::BtoA, f);
    }
    fn count(&self, r: Rule) -> usize {
        self.ck.violations.iter().filter(|v| v.rule == r).count()
    }
    fn msgs(&self, r: Rule) -> Vec<String> {
        self.ck.violations.iter().filter(|v| v.rule == r).map(|v| v.msg.clone()).collect()
    }
}

fn req(opc: u8, txn: u16, addr: u64, size: u8) -> Flit {
    let nosnp = matches!(opc, READ_NO_SNP | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL);
    Flit { ch: Ch::Req, src: RN, tgt: HN, txn, opcode: opc, addr, size, allow_retry: true, mem_attr: 0b0101, snp_attr: !nosnp, ..Default::default() }
}

// ---- E.b Tables 4-41 .. 4-44: snoop_row_ok

#[test]
fn snoop_end_states_outside_the_tables_are_rejected() {
    // E.b Table 4-42 (SnpUnique and the invalidating snoops): every copy ends Invalid; Table 4-41 (SnpClean / SnpShared / SnpNotSharedDirty): a Unique copy ends Shared or Invalid;
    // Table 4-41 (SnpOnce): a UniqueClean copy may stay
    assert!(!snoop_row_ok(SNP_UNIQUE, St::UC, St::SC, false, false, false));
    assert!(!snoop_row_ok(SNP_UNIQUE, St::SC, St::SC, false, false, false));
    assert!(snoop_row_ok(SNP_UNIQUE, St::SC, St::I, false, false, false));
    assert!(!snoop_row_ok(SNP_SHARED, St::UC, St::UC, false, false, false));
    assert!(snoop_row_ok(SNP_SHARED, St::UC, St::SC, false, false, false));
    assert!(!snoop_row_ok(SNP_CLEAN_INVALID, St::SC, St::SC, false, false, false));
    assert!(!snoop_row_ok(SNP_ONCE, St::I, St::SC, false, false, false));
    assert!(snoop_row_ok(SNP_ONCE, St::UC, St::UC, false, false, false));
    assert!(!snoop_row_ok(SNP_ONCE, St::SC, St::UC, false, false, false));
    assert!(!snoop_row_ok(SNP_CLEAN_SHARED, St::SC, St::UC, false, false, false));
}

// ---- E.b 2.10.4 Table 2-15: DataID of a single-packet transfer, 128-bit data channel

#[test]
fn a_one_beat_transfer_on_a_128_bit_channel_carries_addr_5_4_as_dataid() {
    // 16-byte data channel: a 16-byte read at Addr[5:4] = 1 is one packet whose DataID is 1; DataID 0 is wrong
    for (data_id, bad) in [(1u8, 0usize), (0, 1), (2, 1)] {
        let mut t = Tb::up(16);
        t.put_hn(req(READ_NO_SNP, 5, A + 0x10, 4));
        t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0, dbid: 3, home_nid: HN, data_id, be: 0xFFFF, ..Default::default() });
        assert_eq!(t.count(Rule::DataBeats), bad, "DataID {data_id}: {:?}", t.msgs(Rule::DataBeats));
    }
    // and at Addr[5:4] = 3 the DataID is 3
    let mut t = Tb::up(16);
    t.put_hn(req(READ_NO_SNP, 5, A + 0x30, 4));
    t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0, dbid: 3, home_nid: HN, data_id: 3, be: 0xFFFF, ..Default::default() });
    assert_eq!(t.count(Rule::DataBeats), 0);
    // 256-bit channel: DataID is Addr[5:5] * 2 (bit 4 is cleared), 512-bit channel: 0
    for (db, addr, id) in [(32usize, A + 0x20, 2u8), (32, A + 0x10, 0), (64, A + 0x30, 0)] {
        let mut t = Tb::up(db);
        t.put_hn(req(READ_NO_SNP, 5, addr, 4));
        t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0, dbid: 3, home_nid: HN, data_id: id, be: 0xFFFF, ..Default::default() });
        assert_eq!(t.count(Rule::DataBeats), 0, "db {db} addr {addr:#x}");
    }
}

#[test]
fn a_large_dataid_is_a_data_beat_violation_not_a_panic() {
    for id in [4u8, 8, 16, 17, 100, 255] {
        let mut t = Tb::up(32);
        t.put_hn(req(READ_NO_SNP, 5, A, 6));
        t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0, dbid: 3, home_nid: HN, data_id: id, be: 0xFFFF_FFFF, ..Default::default() });
        assert_eq!(t.count(Rule::DataBeats), 1, "DataID {id}");
    }
}

// ---- byte enables of write data (E.b 2.10.3, 13.10)

fn write_with_data(db: usize, opc: u8, size: u8, dat_opc: u8, be: u64, exp_ack: bool) -> Tb {
    let mut t = Tb::up(db);
    let mut f = req(opc, 5, A, size);
    f.exp_ack = exp_ack;
    t.put_hn(f);
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: DBID_RESP, dbid: 7, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 7, opcode: dat_opc, data_id: 0, be, ..Default::default() });
    t
}

fn window_msgs(t: &Tb) -> usize {
    t.msgs(Rule::ByteEnables).iter().filter(|m| m.contains("outside the window")).count()
}

fn full_msgs(t: &Tb) -> usize {
    t.msgs(Rule::ByteEnables).iter().filter(|m| m.contains(" on 0x")).count()
}

#[test]
fn a_full_write_on_a_512_bit_channel_needs_every_byte_enable() {
    // RSP-13 (E.b 4.2.3, 4.5.2): a WriteUniqueFull transfers the whole line: with a 64-byte channel the single beat has all 64 byte enables set
    let t = write_with_data(64, WRITE_UNIQUE_FULL, 6, NON_COPY_BACK_WR_DATA, u64::MAX, false);
    assert_eq!(t.count(Rule::ByteEnables), 0, "{:?}", t.msgs(Rule::ByteEnables));
    for be in [0xFFu64, u64::MAX >> 1, 0, 1 << 63] {
        let t = write_with_data(64, WRITE_UNIQUE_FULL, 6, NON_COPY_BACK_WR_DATA, be, false);
        assert_eq!(full_msgs(&t), 1, "be {be:#x}: {:?}", t.msgs(Rule::ByteEnables));
    }
    // 32-byte channel: 32 byte enables per beat
    let t = write_with_data(32, WRITE_UNIQUE_FULL, 6, NON_COPY_BACK_WR_DATA, 0xFFFF_FFFF, false);
    assert_eq!(full_msgs(&t), 0);
    let t = write_with_data(32, WRITE_UNIQUE_FULL, 6, NON_COPY_BACK_WR_DATA, 0xFFFF_FFFE, false);
    assert_eq!(full_msgs(&t), 1);
}

#[test]
fn a_cancelled_write_has_no_byte_enables() {
    // RSP-13 (E.b 4.5.2): WriteDataCancel asserts no byte enable
    let t = write_with_data(32, WRITE_NO_SNP_PTL, 5, WRITE_DATA_CANCEL, 0, false);
    assert_eq!(t.count(Rule::ByteEnables), 0, "{:?}", t.msgs(Rule::ByteEnables));
    for be in [1u64, 0x8000_0000, 0xFFFF_FFFF] {
        let t = write_with_data(32, WRITE_NO_SNP_PTL, 5, WRITE_DATA_CANCEL, be, false);
        assert_eq!(full_msgs(&t), 1, "be {be:#x}: {:?}", t.msgs(Rule::ByteEnables));
    }
}

#[test]
fn byte_enables_outside_the_window_are_flagged_on_every_lane_of_the_channel() {
    // RSP-13 (E.b 2.10.3): a 32-byte write at offset 0 may only enable bytes 0..31. Lane 63 of a 512-bit channel is outside the window, lane 40 does not exist on a 256-bit channel
    let t = write_with_data(64, WRITE_NO_SNP_PTL, 5, NON_COPY_BACK_WR_DATA, 0xFFFF_FFFF, false);
    assert_eq!(window_msgs(&t), 0, "{:?}", t.msgs(Rule::ByteEnables));
    for lane in [32u32, 33, 62, 63] {
        let t = write_with_data(64, WRITE_NO_SNP_PTL, 5, NON_COPY_BACK_WR_DATA, 0xFFFF_FFFF | 1 << lane, false);
        assert_eq!(window_msgs(&t), 1, "lane {lane}: {:?}", t.msgs(Rule::ByteEnables));
    }
    // defined here: the byte enables of a flit are `data_bytes` bits wide, higher bits of `Flit::be` are not part of the channel and are not checked
    for lane in [32u32, 40, 63] {
        let t = write_with_data(32, WRITE_NO_SNP_PTL, 5, NON_COPY_BACK_WR_DATA, 0xFFFF_FFFF | 1 << lane, false);
        assert_eq!(window_msgs(&t), 0, "lane {lane} of a 32-byte channel: {:?}", t.msgs(Rule::ByteEnables));
    }
    let t = write_with_data(16, WRITE_NO_SNP_PTL, 4, NON_COPY_BACK_WR_DATA, 0xFFFF | 1 << 20, false);
    assert_eq!(window_msgs(&t), 0);
}

// ---- NCBWrDataCompAck completes a transaction with ExpCompAck

#[test]
fn ncb_wr_data_comp_ack_acknowledges_the_write() {
    // RSP-7 / REQ-6 (E.b 5.1, 2.5.2): with ExpCompAck set the write is complete after Comp, DBIDResp and NCBWrDataCompAck (which carries the acknowledgement); its TxnID is free afterwards
    let mut t = write_with_data(32, WRITE_NO_SNP_FULL, 6, NCB_WR_DATA_COMP_ACK, 0xFFFF_FFFF, true);
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 7, opcode: NCB_WR_DATA_COMP_ACK, data_id: 2, be: 0xFFFF_FFFF, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: COMP, dbid: 7, ..Default::default() });
    assert_eq!(t.count(Rule::CompAckUnexpected), 0);
    assert_eq!(t.count(Rule::WriteDataId), 0, "{:?}", t.msgs(Rule::WriteDataId));
    // the same TxnID is free again: a second write with it is no TxnID reuse
    t.put_hn(req(WRITE_NO_SNP_FULL, 5, A + 0x40, 6));
    assert_eq!(t.count(Rule::TxnIdBusy), 0, "{:?}", t.msgs(Rule::TxnIdBusy));
    // control: without the acknowledgement the TxnID is still busy
    let mut t = write_with_data(32, WRITE_NO_SNP_FULL, 6, NON_COPY_BACK_WR_DATA, 0xFFFF_FFFF, true);
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 7, opcode: NON_COPY_BACK_WR_DATA, data_id: 2, be: 0xFFFF_FFFF, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: COMP, dbid: 7, ..Default::default() });
    t.put_hn(req(WRITE_NO_SNP_FULL, 5, A + 0x40, 6));
    assert_eq!(t.count(Rule::TxnIdBusy), 1);
}

// ---- SnpDVMOp part 1 carries Addr[43:4] of the DVMOp (E.b 8.1.3, Table 8-8)

#[test]
fn snp_dvm_op_part_1_ignores_the_low_four_address_bits() {
    // DVM-2 (E.b 8.1.3 Table 8-8), defined here (`on_dvm_snoop`): part 1 carries the address bits above Addr[3:0] of the DVMOp, the low four bits of either flit address are not compared (bit 3 of the snoop is the part selector)
    for (rlow, low) in [(0u64, 0u64), (0, 1), (0, 2), (0, 4), (0, 7), (1, 0), (2, 0), (7, 0), (1, 7), (5, 2)] {
        let mut t = Tb::up(32);
        t.ck.set_dvm_links(0b100);
        let payload: u64 = 0x1234_5678_9AB0;
        let addr: u64 = 0x4_0000_0000 | (4 << 11) | (0x15 << 4);
        t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 0x400, opcode: DVM_OP, addr: addr | rlow, size: 3, allow_retry: true, snp_attr: true, ..Default::default() });
        t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0x400, opcode: DBID_RESP, dbid: 0x800, ..Default::default() });
        t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 0x800, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, data: [payload, 0, 0, 0], ..Default::default() });
        let p1 = Flit { ch: Ch::Snp, src: HN, txn: 40, opcode: SNP_DVM_OP, addr: (addr & !0xF) | low, ..Default::default() };
        let p2 = Flit { addr: (payload & 0xFFFF_FFFF_FFF0) | 8 | (low & 7), ..p1.clone() };
        t.on_link(2, Dir::BtoA, p1);
        t.on_link(2, Dir::BtoA, p2);
        assert_eq!(t.count(Rule::DvmSnoop), 0, "request low bits {rlow}, snoop low bits {low}: {:?}", t.msgs(Rule::DvmSnoop));
    }
    let _ = RN2;
}
