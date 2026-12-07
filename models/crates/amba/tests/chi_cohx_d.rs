// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Survivors of group D of `tools/mutate/logic.py` for the CHI monitor (`chi.rs`). Each test asserts the rule that a clause of IHI0050 E.b gives
//! (rule ids of `docs/ref/chi/rules.md`) or a value the code documents ("defined here"); none of them is a digest.

use amba::chi::op::*;
use amba::chi::*;

mod dvm_ref;

const RN: u16 = 1;
const HN: u16 = 10;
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


// ---- E.b 2.10.4 Table 2-15 and 2.10.3 on every data width: 128 bit (16 bytes), 256 bit (32), 512 bit (64)

/// DataIDs of the packets of one 64-byte line on a channel of `db` bytes (E.b Table 2-15): 128 bit 0..=3, 256 bit 0 and 2, 512 bit 0.
fn line_ids(db: usize) -> Vec<u8> {
    (0..4u8).step_by(db / 16).collect()
}

fn comp_data(id: u8) -> Flit {
    Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0, dbid: 3, home_nid: HN, data_id: id, be: 0xFFFF_FFFF, ..Default::default() }
}

/// Every violation of the trace is one of `rule` (the fault is caught by its own rule and by no other).
fn only(t: &Tb, rule: Rule) -> bool {
    t.ck.violations.iter().all(|v| v.rule == rule)
}

fn all_msgs(t: &Tb) -> Vec<String> {
    t.ck.violations.iter().map(|v| v.to_string()).collect()
}

#[test]
fn a_line_read_is_complete_after_the_packets_of_its_channel_width_in_any_order() {
    for db in [16usize, 32, 64] {
        let ids = line_ids(db);
        for order in [ids.clone(), ids.iter().rev().copied().collect::<Vec<u8>>()] {
            let mut t = Tb::up(db);
            t.put_hn(req(READ_NO_SNP, 5, A, 6));
            for &id in &order {
                t.put_rn(comp_data(id));
            }
            assert!(t.ck.violations.is_empty(), "db {db} order {order:?}: {:?}", all_msgs(&t));
            // complete: the TxnID is free again
            t.put_hn(req(READ_NO_SNP, 5, A + 0x40, 6));
            assert_eq!(t.count(Rule::TxnIdBusy), 0, "db {db}: the read of {} packets was complete", ids.len());
        }
        if ids.len() > 1 {
            // at the limit: one packet missing and the read is not complete (its TxnID is still busy)
            let mut t = Tb::up(db);
            t.put_hn(req(READ_NO_SNP, 5, A, 6));
            for &id in &ids[..ids.len() - 1] {
                t.put_rn(comp_data(id));
            }
            t.put_hn(req(READ_NO_SNP, 5, A + 0x40, 6));
            assert_eq!(t.count(Rule::TxnIdBusy), 1, "db {db}: {} of {} packets", ids.len() - 1, ids.len());
        }
    }
}

#[test]
fn a_dataid_the_channel_width_does_not_have_fires_exactly_the_data_beat_rule() {
    // Table 2-15: DataID 1 and 3 are reserved at 256 bit, 1..=3 at 512 bit; no width has a DataID above 3
    for (db, reserved) in [(16usize, vec![4u8, 5, 7, 8]), (32, vec![1, 3, 4, 5]), (64, vec![1, 2, 3, 4])] {
        for id in reserved {
            let mut t = Tb::up(db);
            t.put_hn(req(READ_NO_SNP, 5, A, 6));
            t.put_rn(comp_data(id));
            assert_eq!(t.count(Rule::DataBeats), 1, "db {db} DataID {id}");
            assert!(only(&t, Rule::DataBeats), "db {db} DataID {id}: {:?}", all_msgs(&t));
        }
        // a legal DataID twice: the second packet is the violation (a one-packet line is complete after the first)
        if db == 64 {
            continue;
        }
        let mut t = Tb::up(db);
        t.put_hn(req(READ_NO_SNP, 5, A, 6));
        let id = *line_ids(db).last().unwrap();
        t.put_rn(comp_data(id));
        t.put_rn(comp_data(id));
        assert_eq!(t.count(Rule::DataBeats), 1, "db {db}: DataID {id} twice");
    }
}

#[test]
fn a_half_line_transfer_uses_the_dataids_of_its_half_on_every_width() {
    // a 32-byte read: its container is the half line holding Addr (E.b 2.10.4: DataID is Addr[5:4] of the packet's lowest byte)
    for (db, addr_off, legal) in [(16usize, 0x00u64, vec![0u8, 1]), (16, 0x20, vec![2, 3]), (32, 0x00, vec![0]), (32, 0x20, vec![2]), (64, 0x00, vec![0]), (64, 0x20, vec![0])] {
        let mut t = Tb::up(db);
        t.put_hn(req(READ_NO_SNP, 5, A + addr_off, 5));
        for &id in &legal {
            t.put_rn(comp_data(id));
        }
        assert!(t.ck.violations.is_empty(), "db {db} +{addr_off:#x}: {:?}", all_msgs(&t));
        for id in line_ids(db).into_iter().filter(|i| !legal.contains(i)) {
            let mut t = Tb::up(db);
            t.put_hn(req(READ_NO_SNP, 5, A + addr_off, 5));
            t.put_rn(comp_data(id));
            assert_eq!(t.count(Rule::DataBeats), 1, "db {db} +{addr_off:#x}: DataID {id} is the other half");
            assert!(only(&t, Rule::DataBeats));
        }
    }
}

/// A write beat of `data_id` with byte enables `be` to a 32-byte WriteNoSnpPtl at line offset 0x20 (window: bytes 0x20..=0x3F).
fn window_beat(db: usize, data_id: u8, be: u64) -> Tb {
    let mut t = Tb::up(db);
    t.put_hn(req(WRITE_NO_SNP_PTL, 5, A + 0x20, 5));
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: DBID_RESP, dbid: 7, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 7, opcode: NON_COPY_BACK_WR_DATA, data_id, be, ..Default::default() });
    t
}

#[test]
fn the_byte_enable_window_follows_the_packet_position_of_every_channel_width() {
    // the packet of DataID `id` holds bytes 16 * id .. 16 * id + db; only its bytes in 0x20..=0x3F may be enabled (E.b 2.10.3)
    for db in [16usize, 32, 64] {
        for id in line_ids(db) {
            let start = 16 * usize::from(id);
            let all = if db == 64 { u64::MAX } else { (1u64 << db) - 1 };
            let inside = (0..db).fold(0u64, |m, k| if (0x20..0x40).contains(&(start + k)) { m | 1 << k } else { m });
            let t = window_beat(db, id, inside);
            assert_eq!(window_msgs(&t), 0, "db {db} DataID {id}: the enables are exactly the window bytes {inside:#x}");
            let t = window_beat(db, id, all);
            assert_eq!(window_msgs(&t), usize::from(inside != all), "db {db} DataID {id}: all {db} enables");
            // negative: one lane just outside the window on top of the legal ones
            if inside != all {
                let outside = (0..db).find(|k| !(0x20..0x40).contains(&(start + k))).unwrap();
                let t = window_beat(db, id, inside | 1 << outside);
                assert_eq!(window_msgs(&t), 1, "db {db} DataID {id}: lane {outside} is outside");
            }
        }
    }
}

/// An AtomicLoad (ADD, 8 bytes at line offset `off`) whose operand and CompData carry `(id, be)`.
fn atomic_at(db: usize, off: u64, wr: (u8, u64), rd: (u8, u64)) -> Tb {
    let mut t = Tb::up(db);
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 5, opcode: 0x30, addr: A + off, size: 3, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 5, opcode: DBID_RESP, dbid: 3, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 3, opcode: NON_COPY_BACK_WR_DATA, data_id: wr.0, be: wr.1, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Dat, src: HN, tgt: RN, txn: 5, opcode: COMP_DATA, resp: 0, dbid: 3, home_nid: HN, data_id: rd.0, be: rd.1, ..Default::default() });
    t
}

#[test]
fn atomic_data_sits_at_its_packet_and_lane_on_every_channel_width() {
    // E.b 2.10.4 / 2.10.5: the 8-byte operand is in the packet that holds its bytes, at its natural lane
    for db in [16usize, 32, 64] {
        for off in [0x00u64, 0x08, 0x18, 0x28, 0x38] {
            let id = ((off as usize / db) * (db / 16)) as u8;
            let be = 0xFFu64 << (off as usize % db);
            let t = atomic_at(db, off, (id, be), (id, be));
            assert!(t.ck.violations.is_empty(), "db {db} +{off:#x}: {:?}", all_msgs(&t));
            // negative: the enables one byte off, in the operand and in the data
            let t = atomic_at(db, off, (id, be << 1), (id, be));
            assert_eq!((t.count(Rule::AtomicData), t.count(Rule::AtomicResp)), (1, 0), "db {db} +{off:#x}");
            let t = atomic_at(db, off, (id, be), (id, be >> 1 | 1 << 40));
            assert_eq!((t.count(Rule::AtomicData), t.count(Rule::AtomicResp)), (0, 1), "db {db} +{off:#x}");
            // negative: another packet of the line with the same lanes
            if let Some(other) = line_ids(db).into_iter().find(|&o| o != id) {
                let t = atomic_at(db, off, (other, be), (id, be));
                assert_eq!((t.count(Rule::AtomicData), t.count(Rule::AtomicResp)), (1, 0), "db {db} +{off:#x}: operand in packet {other}");
                let t = atomic_at(db, off, (id, be), (other, be));
                assert_eq!((t.count(Rule::AtomicData), t.count(Rule::AtomicResp)), (0, 1), "db {db} +{off:#x}: data in packet {other}");
                assert!(only(&t, Rule::AtomicResp));
            }
        }
    }
}

// ---- SnpDVMOp payload packing: E.b 8.2.2 Table 8-8, Table 8-9, 13.10.43

#[test]
fn snp_dvm_parts_equal_the_golden_vectors_of_table_8_8() {
    for &(r, d, want) in dvm_ref::GOLDEN {
        assert_eq!(snp_dvm_parts(r, d, 48), want, "req {r:#x} data {d:#x}");
        assert_eq!(dvm_ref::parts(r, d, 48), want, "the in-tree reference disagrees with the golden vector for {r:#x} / {d:#x}");
    }
}

#[test]
fn every_bit_of_a_dvmop_reaches_its_snoop_bits_and_only_those() {
    // one bit at a time of Req.Addr[42:4] and Dat.Data[50:0], Dat.Data[63:56]: the SnpDVMOp parts equal the reference at 48 and at 52 address bits
    for bits in [48u32, 52] {
        for b in 4..43 {
            assert_eq!(snp_dvm_parts(1 << b, 0, bits), dvm_ref::parts(1 << b, 0, bits), "Req.Addr[{b}], {bits} address bits");
        }
        // the type of the request picks the PA / VA alternatives of Snp.Addr[41] / [42] of part 2 (Table 8-8, 8-26): every type, every Data bit
        for ty in 0..=7u64 {
            for b in (0..51).chain(56..64) {
                assert_eq!(snp_dvm_parts(ty << 11, 1 << b, bits), dvm_ref::parts(ty << 11, 1 << b, bits), "type {ty} Data[{b}], {bits} address bits");
            }
        }
    }
    // unused fields are dropped: Req.Addr[3:0] and [47:43], Data[55:51] reach no snoop bit
    for b in (0..4).chain(43..48) {
        assert_eq!(snp_dvm_parts(1 << b, 0, 52), snp_dvm_parts(0, 0, 52), "Req.Addr[{b}] is unused");
    }
    for b in 51..56 {
        assert_eq!(snp_dvm_parts(0, 1 << b, 52), snp_dvm_parts(0, 0, 52), "Data[{b}] is unused");
    }
    // a Physical Instruction Cache Invalidate (type 2) carries PA[46], PA[47] (Data[44], Data[45]) in Snp.Addr[41], [42] of part 2, the others VA[49], VA[51]
    // (Data[47], Data[49]); part 1 does not depend on the type
    let part2 = |ty: u64, b: u32| snp_dvm_parts(ty << 11, 1 << b, 52)[1].0 >> 3;
    for (b, at) in [(44u32, 41u32), (45, 42)] {
        assert_eq!(part2(2, b) >> at & 1, 1, "PICI: Data[{b}] is in Snp.Addr[{at}]");
        assert_eq!(part2(3, b) >> at & 1, 0, "VICI: Data[{b}] is not");
    }
    for (b, at) in [(47u32, 41u32), (49, 42)] {
        assert_eq!(part2(0, b) >> at & 1, 1, "TLBI: Data[{b}] is in Snp.Addr[{at}]");
        assert_eq!(part2(2, b) >> at & 1, 0, "PICI: Data[{b}] is not");
    }
    assert_eq!(snp_dvm_parts(2 << 11, 1 << 44, 52)[0].0 & !(7 << 11), snp_dvm_parts(0, 1 << 44, 52)[0].0 & !(7 << 11), "part 1 is type independent (the type itself is Snp.Addr[10:8])");
    // the part number is Snp.Addr[0] = flit bit 3 (0 in part 1, 1 in part 2) whatever the payload
    let p = snp_dvm_parts(0x7FF_FFFF_FFF0, u64::MAX, 48);
    assert_eq!((p[0].0 >> 3 & 1, p[1].0 >> 3 & 1), (0, 1));
    // random payloads against the reference
    let mut rng = 0x1234_5678_9ABC_DEF1u64;
    for _ in 0..4000 {
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let (r, d) = (next() & 0x7FF_FFFF_FFF0, next() & 0xFF07_FFFF_FFFF_FFFF);
        for bits in [48u32, 52] {
            assert_eq!(snp_dvm_parts(r, d, bits), dvm_ref::parts(r, d, bits), "req {r:#x} data {d:#x}");
        }
    }
}

/// A DVMOp (request address `r`, write data `d`) of RN and its two SnpDVMOp parts to RN2 (link 2), the parts as `f(part flits)` makes them.
fn dvm_round(r: u64, d: u64, f: impl Fn(&mut [Flit; 2])) -> Tb {
    let mut t = Tb::up(32);
    t.ck.set_dvm_links(0b100);
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 0x400, opcode: DVM_OP, addr: r, size: 3, allow_retry: true, snp_attr: true, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0x400, opcode: DBID_RESP, dbid: 0x800, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 0x800, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, data: [d, 0, 0, 0], ..Default::default() });
    let p = dvm_ref::parts(r, d, 48);
    let mk = |k: usize| Flit { ch: Ch::Snp, src: HN, txn: 40, opcode: SNP_DVM_OP, addr: p[k].0, fwd_nid: p[k].1, fwd_txn: p[k].2.into(), ..Default::default() };
    let mut parts = [mk(0), mk(1)];
    f(&mut parts);
    let [p1, p2] = parts;
    t.on_link(2, Dir::BtoA, p1);
    t.on_link(2, Dir::BtoA, p2);
    t
}

#[test]
fn the_monitor_accepts_the_table_8_8_parts_in_either_order_and_rejects_any_other_payload() {
    let reqs = [(0x4_0000_0000u64 | (4 << 11) | (0x15 << 4), 0x1234_5678_9800u64), ((0x7FF_FFFF_FFF0 & !(7 << 11) & !(3 << 41)) | (3 << 11), 0xFF07_FFFF_FFFF_FC00), (0x100_0000_0000 | (2 << 11), 0xAA00_0000_0000_0400), (0x1F0, 0x3FF)];
    for (r, d) in reqs {
        let t = dvm_round(r, d, |_| {});
        assert_eq!(t.count(Rule::DvmSnoop), 0, "req {r:#x} data {d:#x}: {:?}", t.msgs(Rule::DvmSnoop));
        let t = dvm_round(r, d, |p| p.swap(0, 1));
        assert_eq!(t.count(Rule::DvmSnoop), 0, "parts in the other order: {:?}", t.msgs(Rule::DvmSnoop));
        // negative: every bit of the Snoop Addr field the model carries, flipped in either part
        for part in 0..2 {
            for b in 4..48u32 {
                let t = dvm_round(r, d, |p| p[part].addr ^= 1 << b);
                assert!(t.count(Rule::DvmSnoop) >= 1, "req {r:#x}: part {} bit {b} flipped went unnoticed", part + 1);
                assert!(only(&t, Rule::DvmSnoop), "part {} bit {b}: {:?}", part + 1, all_msgs(&t));
            }
            // FwdNID (Range in part 1, Num[4:0] in part 2, Table 8-9): every bit, including the ones that must be zero
            for b in 0..7u32 {
                let t = dvm_round(r, d, |p| p[part].fwd_nid ^= 1 << b);
                assert!(t.count(Rule::DvmSnoop) >= 1, "part {} FwdNID bit {b}", part + 1);
            }
            // VMIDExt is FwdTxnID[7:0] (E.b 13.10.43); FwdTxnID[11:8] must be zero
            for b in 0..12u32 {
                let t = dvm_round(r, d, |p| p[part].fwd_txn ^= 1 << b);
                assert!(t.count(Rule::DvmSnoop) >= 1, "part {} FwdTxnID bit {b}", part + 1);
            }
        }
    }
}

#[test]
fn the_pre_fix_packing_is_a_dvm_2_violation_and_no_other() {
    // the old model: part 1 = the request address with the low four bits cleared, part 2 = Data[47:4] with Addr[0] set, FwdNID / VMIDExt zero
    let (r, d) = (0x4_0000_0000u64 | (4 << 11) | (0x15 << 4), 0x1234_5678_9800u64);
    let t = dvm_round(r, d, |p| {
        p[0] = Flit { addr: r & !0xF, fwd_nid: 0, fwd_txn: 0, ..p[0].clone() };
        p[1] = Flit { addr: (d & 0xFFFF_FFFF_FFF0) | 8, fwd_nid: 0, fwd_txn: 0, ..p[1].clone() };
    });
    assert!(t.count(Rule::DvmSnoop) >= 1);
    assert!(only(&t, Rule::DvmSnoop));
}

// ---- DVM-1: the fields of a DVMOp that its type does not use are zero (E.b 8.2.2 Table 8-8, Level Hint in TLBI Operations; Table 8-2: unused bits are zero)

/// A DVMOp of type `ty` with `req_extra` or-ed into its address and `data` as its 8-byte payload, up to the data packet.
fn dvm_payload(ty: u64, req_extra: u64, data: u64) -> Tb {
    let mut t = Tb::up(32);
    t.put_hn(Flit { ch: Ch::Req, src: RN, tgt: HN, txn: 0x400, opcode: DVM_OP, addr: 0x4_0000_0000 | (ty << 11) | 0x150 | req_extra, size: 3, allow_retry: true, snp_attr: true, ..Default::default() });
    t.put_rn(Flit { ch: Ch::Rsp, src: HN, tgt: RN, txn: 0x400, opcode: DBID_RESP, dbid: 0x800, ..Default::default() });
    t.put_hn(Flit { ch: Ch::Dat, src: RN, tgt: HN, txn: 0x800, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, data: [data, 0, 0, 0], ..Default::default() });
    t
}

#[test]
fn range_and_num_are_zero_unless_the_dvmop_is_a_tlbi() {
    for ty in 0..=4u64 {
        let tlbi = ty == 0;
        // every field that the type uses may be set, in the request and in the payload
        let ok = dvm_payload(ty, 0, 0xFF07_FFFF_FFFF_FFF0 | if tlbi { 0xF } else { 0 });
        assert_eq!(ok.count(Rule::DvmReq), 0, "type {ty}: {:?}", ok.msgs(Rule::DvmReq));
        let ok = dvm_payload(ty, if tlbi { 3 << 41 } else { 0 }, 0);
        assert_eq!(ok.count(Rule::DvmReq), 0, "type {ty}: Range / Num[4] of a TLBI: {:?}", ok.msgs(Rule::DvmReq));
        // Addr[41] = Range, Addr[42] = Num[4]
        for b in [41u32, 42] {
            let t = dvm_payload(ty, 1 << b, 0);
            assert_eq!(t.count(Rule::DvmReq), usize::from(!tlbi), "type {ty} Addr[{b}]");
        }
        // Data[3:0] = Num: nothing else uses these bits; Data[9:4] = Scale / TTL / TG of a range TLBI and address bits VA[6..11] / PA[6..11] of the other types
        for b in 0..4u32 {
            let t = dvm_payload(ty, 0, 1 << b);
            assert_eq!(t.count(Rule::DvmReq), usize::from(!tlbi), "type {ty} Data[{b}]");
        }
        for b in 4..10u32 {
            let t = dvm_payload(ty, 0, 1 << b);
            assert_eq!(t.count(Rule::DvmReq), 0, "type {ty} Data[{b}] can be an address bit: {:?}", t.msgs(Rule::DvmReq));
        }
        assert!(only(&dvm_payload(ty, 1 << 41, 1 << 3), Rule::DvmReq));
    }
}

#[test]
fn the_unused_payload_bits_are_zero_for_every_dvmop() {
    // Table 8-8: Data[55:51] carries nothing; Data[10:50] and Data[63:56] (VMID[15:8]) are fields
    for ty in 0..=4u64 {
        for b in 51..56u32 {
            let t = dvm_payload(ty, 0, 1 << b);
            assert_eq!(t.count(Rule::DvmReq), 1, "type {ty} Data[{b}]");
        }
        for b in (10..51).chain(56..64) {
            let t = dvm_payload(ty, 0, 1 << b);
            assert_eq!(t.count(Rule::DvmReq), 0, "type {ty} Data[{b}] is a field: {:?}", t.msgs(Rule::DvmReq));
        }
    }
}

/// E.b Table 2-15: DataID 1 and 3 are Reserved on a 256-bit channel and DataID 1, 2 and 3 on a 512-bit channel. The data of an atomic in such a packet is a violation
/// even when its byte enables are exactly the ones the packet would need to hold the window (the DataID, not the enables, is what is wrong).
#[test]
fn atomic_data_in_a_reserved_dataid_is_a_violation_even_with_matching_byte_enables() {
    for (db, reserved) in [(32usize, vec![1u8, 3]), (64, vec![1, 2, 3])] {
        for id in reserved {
            // the window 8 bytes into the packet that DataID `id` would name: the packet's own enables are 0xFF00
            let off = 16 * u64::from(id) + 8;
            let be = 0xFFu64 << 8;
            let right = ((off as usize / db) * (db / 16)) as u8;
            let right_be = 0xFFu64 << (off as usize % db);
            assert_ne!(right, id, "db {db}: the window belongs to another packet than the reserved one");
            let t = atomic_at(db, off, (id, be), (right, right_be));
            // the operand's packet is also a data-beat violation (RSP-14): the DataID is Reserved and the atomic's data is not in its packet
            assert_eq!((t.count(Rule::AtomicData), t.count(Rule::AtomicResp), t.count(Rule::DataBeats)), (1, 0, 1), "db {db} DataID {id}: operand");
            let t = atomic_at(db, off, (right, right_be), (id, be));
            assert_eq!((t.count(Rule::AtomicData), t.count(Rule::AtomicResp), t.count(Rule::DataBeats)), (0, 1, 0), "db {db} DataID {id}: data (the CompData of an atomic is checked by ATM-2 alone)");
        }
    }
}
