// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Specification tables as literals (a constant that is shared by the device, the host and the checkers can be wrong in all of them at once and
//! no scenario notices): the values below are the ones the clause or table named prints; `tests/golden/table.txt` holds the byte image of every
//! encoder output, reviewed field by field against the tables named in `golden_items`. `UFS_WRITE_GOLDEN=1` regenerates the file.
use ufs::desc::*;
use ufs::dev::{DevCfg, Device};
use ufs::hci::{hcsb, isb, ocs, reg, uic};
use ufs::rev::{changes, since};
use ufs::rules::Rule;
use ufs::scsi::{self, asc, op, sk};
use ufs::upiu::{qf, qop, qr, tc, tmf, Upiu};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// JESD220 Table 10.1 (UPIU transaction codes), 10.28 / 10.32 (task management), 10.34 / 10.47 (query), 10.17 (status), 10.20 (sense keys).
#[test]
fn upiu_code_tables() {
    assert_eq!([tc::NOP_OUT, tc::COMMAND, tc::DATA_OUT, tc::TM_REQ, tc::QUERY_REQ], [0x00, 0x01, 0x02, 0x04, 0x16], "Table 10.1 initiator to target");
    assert_eq!([tc::NOP_IN, tc::RESPONSE, tc::DATA_IN, tc::TM_RESP, tc::RTT, tc::QUERY_RESP, tc::REJECT], [0x20, 0x21, 0x22, 0x24, 0x31, 0x36, 0x3f], "Table 10.1 target to initiator");
    assert_eq!(tc::ALL.len(), 12);
    for c in [0x00u8, 0x01, 0x02, 0x04, 0x16, 0x20, 0x21, 0x22, 0x24, 0x31, 0x36, 0x3f] {
        assert!(tc::ALL.contains(&c), "{c:02x}");
    }
    assert_eq!([tmf::ABORT_TASK, tmf::ABORT_TASK_SET, tmf::CLEAR_TASK_SET, tmf::LU_RESET, tmf::QUERY_TASK, tmf::QUERY_TASK_SET], [0x01, 0x02, 0x04, 0x08, 0x80, 0x81], "Table 10.28");
    assert_eq!([tmf::SR_COMPLETE, tmf::SR_NOT_SUPPORTED, tmf::SR_FAILED, tmf::SR_SUCCEEDED, tmf::SR_INCORRECT_LUN], [0x00, 0x04, 0x05, 0x08, 0x09], "Table 10.32");
    assert_eq!([qf::READ, qf::WRITE], [0x01, 0x81], "Table 10.34 Query Function");
    assert_eq!([qop::NOP, qop::READ_DESC, qop::WRITE_DESC, qop::READ_ATTR, qop::WRITE_ATTR, qop::READ_FLAG, qop::SET_FLAG, qop::CLEAR_FLAG, qop::TOGGLE_FLAG], [0, 1, 2, 3, 4, 5, 6, 7, 8], "Table 10.34 opcodes");
    assert_eq!(
        [qr::SUCCESS, qr::NOT_READABLE, qr::NOT_WRITEABLE, qr::ALREADY_WRITTEN, qr::INVALID_LENGTH, qr::INVALID_VALUE, qr::INVALID_SELECTOR, qr::INVALID_INDEX, qr::INVALID_IDN, qr::INVALID_OPCODE, qr::GENERAL_FAILURE],
        [0x00, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xfb, 0xfc, 0xfd, 0xfe, 0xff],
        "Table 10.47"
    );
    assert!(qr::defined(0x00) && qr::defined(0xf6) && qr::defined(0xff) && !qr::defined(0x01) && !qr::defined(0xf5));
    assert_eq!([ufs::upiu::ST_GOOD, ufs::upiu::ST_CHECK, ufs::upiu::ST_BUSY, ufs::upiu::ST_RESERVATION_CONFLICT, ufs::upiu::ST_TASK_SET_FULL], [0x00, 0x02, 0x08, 0x18, 0x28], "Table 10.17");
    assert_eq!([ufs::upiu::RESP_SUCCESS, ufs::upiu::RESP_FAILURE], [0x00, 0x01], "Table 10.8");
    assert_eq!([sk::NO_SENSE, sk::NOT_READY, sk::MEDIUM_ERROR, sk::HARDWARE_ERROR, sk::ILLEGAL_REQUEST, sk::UNIT_ATTENTION, sk::DATA_PROTECT, sk::ABORTED_COMMAND], [0, 2, 3, 4, 5, 6, 7, 0xb], "Table 10.20");
    assert_eq!(upiu_hdr(), 32, "Table 10.3: the basic header is 32 bytes");
}

fn upiu_hdr() -> usize {
    ufs::upiu::HDR
}

/// JESD220 Table 11.1 (UFS SCSI command set): the opcodes (mandatory except 88h, 8Ah, 90h, 91h), CDB sizes by group (SPC).
#[test]
fn scsi_opcode_table() {
    let want: [(u8, bool); 27] = [
        (0x00, true), (0x03, true), (0x04, true), (0x08, true), (0x0a, true), (0x12, true), (0x1b, true), (0x1d, true), (0x25, true), (0x28, true), (0x2a, true), (0x2f, true),
        (0x34, true), (0x35, true), (0x3b, true), (0x3c, true), (0x42, true), (0x55, true), (0x5a, true), (0x88, false), (0x8a, false), (0x90, false), (0x91, false), (0x9e, true),
        (0xa0, true), (0xa2, true), (0xb5, true),
    ];
    for (o, _) in want {
        assert!(scsi::is_known(o), "opcode {o:02x}");
    }
    assert_eq!(op::TABLE.len(), 27);
    for o in 0..=255u8 {
        assert_eq!(scsi::is_known(o), want.iter().any(|w| w.0 == o), "opcode {o:02x}");
    }
    for (o, m) in want {
        assert_eq!(op::TABLE.iter().find(|x| x.0 == o).map(|x| x.1), Some(m), "mandatory mark of {o:02x}");
    }
    assert_eq!(
        [op::TEST_UNIT_READY, op::REQUEST_SENSE, op::FORMAT_UNIT, op::READ6, op::WRITE6, op::INQUIRY, op::START_STOP_UNIT, op::SEND_DIAGNOSTIC, op::READ_CAPACITY10, op::READ10, op::WRITE10, op::VERIFY10],
        [0x00, 0x03, 0x04, 0x08, 0x0a, 0x12, 0x1b, 0x1d, 0x25, 0x28, 0x2a, 0x2f]
    );
    assert_eq!(
        [op::PREFETCH10, op::SYNC_CACHE10, op::WRITE_BUFFER, op::READ_BUFFER, op::UNMAP, op::MODE_SELECT10, op::MODE_SENSE10, op::READ16, op::WRITE16, op::PREFETCH16, op::SYNC_CACHE16, op::READ_CAPACITY16, op::REPORT_LUNS, op::SECURITY_IN, op::SECURITY_OUT],
        [0x34, 0x35, 0x3b, 0x3c, 0x42, 0x55, 0x5a, 0x88, 0x8a, 0x90, 0x91, 0x9e, 0xa0, 0xa2, 0xb5]
    );
    // SPC operation code groups: 0 -> 6 bytes, 1 and 2 -> 10, 4 -> 16, 5 -> 12
    for (o, n) in [(0x00u8, 6usize), (0x1f, 6), (0x20, 10), (0x5f, 10), (0x80, 16), (0x9f, 16), (0xa0, 12), (0xbf, 12)] {
        assert_eq!(scsi::cdb_len(o), n, "CDB length of {o:02x}");
    }
    assert!(scsi::is_read(0x08) && scsi::is_read(0x28) && scsi::is_read(0x88) && !scsi::is_read(0x0a) && !scsi::is_read(0x2a));
    assert!(scsi::is_write(0x0a) && scsi::is_write(0x2a) && scsi::is_write(0x8a) && !scsi::is_write(0x08) && !scsi::is_write(0x28));
    // READ / WRITE (6), (10), (16) decode
    let mut c = [0u8; 16];
    c[0] = 0x08;
    c[1] = 0x1f;
    c[2] = 0xab;
    c[3] = 0xcd;
    c[4] = 0;
    assert_eq!(scsi::rw_params(&c), Some((0x1f_abcd, 256)), "READ (6): 21 bit LBA, 0 means 256");
    c[1] = 0xff;
    c[4] = 7;
    assert_eq!(scsi::rw_params(&c), Some((0x1f_abcd, 7)), "READ (6): the top three bits of byte 1 are not LBA");
    let mut c = [0u8; 16];
    c[0] = 0x28;
    c[2..6].copy_from_slice(&[1, 2, 3, 4]);
    c[7..9].copy_from_slice(&[5, 6]);
    assert_eq!(scsi::rw_params(&c), Some((0x0102_0304, 0x0506)));
    let mut c = [0u8; 16];
    c[0] = 0x88;
    c[2..10].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    c[10..14].copy_from_slice(&[9, 10, 11, 12]);
    assert_eq!(scsi::rw_params(&c), Some((0x0102_0304_0506_0708, 0x090a_0b0c)));
    assert_eq!(scsi::rw_params(&[0u8; 16]), None, "TEST UNIT READY carries no range");
}

/// JESD223G Table 5.1 (register offsets), 5.3.1 (IS bits), 5.3.4 (HCS bits), 5.6.1 (UIC command opcodes), 6.1.1 (OCS values).
#[test]
fn hci_register_tables() {
    let want = [
        (reg::CAP, 0x00), (reg::MCQCAP, 0x04), (reg::VER, 0x08), (reg::EXT_CAP, 0x0c), (reg::HCPID, 0x10), (reg::HCMID, 0x14), (reg::AHIT, 0x18), (reg::IS, 0x20), (reg::IE, 0x24), (reg::HCSEXT, 0x2c),
        (reg::HCS, 0x30), (reg::HCE, 0x34), (reg::UECPA, 0x38), (reg::UECDL, 0x3c), (reg::UECN, 0x40), (reg::UECT, 0x44), (reg::UECDME, 0x48), (reg::UTRIACR, 0x4c), (reg::UTRLBA, 0x50),
        (reg::UTRLBAU, 0x54), (reg::UTRLDBR, 0x58), (reg::UTRLCLR, 0x5c), (reg::UTRLRSR, 0x60), (reg::UTRLCNR, 0x64), (reg::UTMRLBA, 0x70), (reg::UTMRLBAU, 0x74), (reg::UTMRLDBR, 0x78),
        (reg::UTMRLCLR, 0x7c), (reg::UTMRLRSR, 0x80), (reg::UICCMD, 0x90), (reg::UCMDARG1, 0x94), (reg::UCMDARG2, 0x98), (reg::UCMDARG3, 0x9c), (reg::CONFIG, 0x300),
    ];
    for (r, v) in want {
        assert_eq!(r, v);
    }
    assert_eq!(reg::ALL.len(), 33);
    assert_eq!(ufs::mcq::QCFG, 0x1000, "QCFGPTR 8 x 200h");
    assert_eq!(ufs::mcq::MCQCFG, 0x380, "5.9.2");
    assert_eq!([isb::UTRCS, isb::UDEPRI, isb::UE, isb::UTMS, isb::UPMS, isb::UHXS, isb::UHES, isb::ULLS, isb::ULSS, isb::UTMRCS, isb::UCCS, isb::DFES, isb::UTPES, isb::HCFES, isb::SBFES],
        [1, 2, 4, 8, 0x10, 0x20, 0x40, 0x80, 0x100, 0x200, 0x400, 0x800, 0x1000, 0x1_0000, 0x2_0000], "5.3.1");
    assert_eq!([ufs::mcq::IS_CQES, ufs::mcq::IS_SQES], [1 << 20, 1 << 19], "5.3.1 CQES, SQES");
    assert_eq!([hcsb::DP, hcsb::UTRLRDY, hcsb::UTMRLRDY, hcsb::UCRDY], [1, 2, 4, 8], "5.3.4");
    assert_eq!([uic::DME_GET, uic::DME_SET, uic::DME_PEER_GET, uic::DME_PEER_SET, uic::DME_ENABLE, uic::DME_RESET, uic::DME_ENDPOINTRESET, uic::DME_LINKSTARTUP, uic::DME_HIBERNATE_ENTER, uic::DME_HIBERNATE_EXIT],
        [0x01, 0x02, 0x03, 0x04, 0x12, 0x14, 0x15, 0x16, 0x17, 0x18], "5.6.1");
    assert_eq!(uic::MANDATORY, [0x01, 0x02, 0x03, 0x04, 0x12, 0x14, 0x15, 0x16, 0x17]);
    assert_eq!([ocs::SUCCESS, ocs::INVALID_COMMAND_TABLE, ocs::INVALID_PRDT, ocs::MISMATCH_DATA_BUFFER, ocs::MISMATCH_RESPONSE_SIZE, ocs::COMM_FAILURE, ocs::ABORTED, ocs::INVALID], [0, 1, 2, 3, 4, 5, 6, 0xf], "6.1.1");
    assert_eq!([ufs::hci::NUTRS, ufs::hci::NUTMRS], [32, 8], "5.2.1 NUTRS / NUTMRS");
    assert_eq!([ufs::hci::UTRD_BYTES, ufs::hci::UTMRD_BYTES], [32, 80], "6.1, 6.3");
    assert_eq!(ufs::hci::AH8_SCALE_PS, [1_000_000, 10_000_000, 100_000_000, 1_000_000_000, 10_000_000_000, 100_000_000_000], "AHIT.TS: 1 us, 10 us, 100 us, 1 ms, 10 ms, 100 ms");
    assert_eq!(ufs::mcq::ENTRY, 32, "6.2: an SQ / CQ entry is 8 Dwords");
    assert_eq!(ufs::mcq::bytes(63), 256, "SIZE = slots x 8 - 1 Dwords (5.9.4.1)");
    assert_eq!([ufs::mcq::sqdao(0), ufs::mcq::sqdao(1), ufs::mcq::cqdao(0), ufs::mcq::cqdao(1)], [0x2000, 0x2080, 0x3000, 0x3080], "defined here");
}

/// JESD220 Table 14.1 (descriptor IDNs), 14.26 (flags), 14.28 (attributes), 7.10 (power modes), 12.4 (RPMB message frame and codes).
#[test]
fn descriptor_flag_attribute_tables() {
    assert_eq!([didn::DEVICE, didn::CONFIG, didn::UNIT, didn::INTERCONNECT, didn::STRING, didn::GEOMETRY, didn::POWER, didn::HEALTH], [0, 1, 2, 4, 5, 7, 8, 9], "Table 14.1");
    for i in 0..=255u8 {
        assert_eq!(desc_reserved(i), matches!(i, 3 | 6 | 0x0b..=0xef), "descriptor IDN {i:02x}");
        assert_eq!(flag_reserved(i), matches!(i, 0 | 0x0a | 0x0c | 0x0d | 0x11 | 0x12), "flag IDN {i:02x}");
        for rev in [Rev::V31, Rev::V40] {
            assert_eq!(attr_reserved(rev, i), matches!(i, 1 | 0x11 | 0x12 | 0x13) || (rev == Rev::V31 && i == 0x2a), "attribute IDN {i:02x}");
        }
    }
    // flags: IDN, access, reset value
    let flags = [
        (0x01u8, FAcc::SetOnly, false), (0x02, FAcc::WriteOnce, false), (0x03, FAcc::PowerOnReset, false), (0x04, FAcc::Volatile, true), (0x05, FAcc::Volatile, false), (0x06, FAcc::WriteOnlyVolatile, false),
        (0x07, FAcc::WriteOnlyVolatile, false), (0x08, FAcc::SetOnlyPersistent, false), (0x09, FAcc::ReadOnly, false), (0x0b, FAcc::WriteOnce, false),
    ];
    assert_eq!(FLAGS.len(), flags.len());
    for (idn, acc, def) in flags {
        let f = flag_def(idn).unwrap_or_else(|| panic!("flag {idn:02x}"));
        assert_eq!((f.acc, f.default), (acc, def), "flag {idn:02x}");
    }
    assert!(flag_def(0x0a).is_none() && flag_def(0x00).is_none());
    let attrs = [
        (0x00u8, 1u8, AAcc::Persistent, 0u64, 2u64), (0x02, 1, AAcc::ReadOnly, 0x11, 0xff), (0x03, 1, AAcc::Volatile, 0, 0x0f), (0x04, 1, AAcc::WriteOnce, 0, 3), (0x05, 1, AAcc::ReadOnly, 0, 0xff),
        (0x06, 1, AAcc::ReadOnly, 0, 0xff), (0x07, 1, AAcc::Persistent, 0x20, 0x20), (0x08, 1, AAcc::Persistent, 0x20, 0x20), (0x0a, 1, AAcc::Persistent, 3, 3), (0x0b, 1, AAcc::WriteOnce, 0, 1),
        (0x0c, 1, AAcc::Persistent, 2, 4), (0x0d, 2, AAcc::Volatile, 0, 0xffff), (0x0e, 2, AAcc::ReadOnly, 0, 0xffff), (0x0f, 4, AAcc::WriteOnly, 0, 0xffff_ffff), (0x2a, 1, AAcc::WriteOnce, 0, 1),
    ];
    assert_eq!(ATTRS.len(), attrs.len());
    for (idn, size, acc, def, max) in attrs {
        let a = attr_def(idn).unwrap_or_else(|| panic!("attribute {idn:02x}"));
        assert_eq!((a.size, a.acc, a.default, a.max), (size, acc, def, max), "attribute {idn:02x}");
    }
    assert!(attr_def_rev(Rev::V31, 0x2a).is_none() && attr_def_rev(Rev::V40, 0x2a).is_some());
    assert_eq!([ATTR_CURRENT_POWER_MODE, ATTR_MAX_NUM_RTT, ATTR_MAX_DATA_IN, ATTR_MAX_DATA_OUT, ATTR_OUT_OF_ORDER, ATTR_CONFIG_LOCK, ATTR_ICC_LEVEL, ATTR_REF_CLK, ATTR_EXT_IID_EN], [2, 0x0c, 7, 8, 4, 0x0b, 3, 0x0a, 0x2a]);
    assert_eq!([pm::IDLE, pm::PRE_ACTIVE, pm::ACTIVE, pm::PRE_SLEEP, pm::SLEEP, pm::PRE_POWERDOWN, pm::POWERDOWN], [0x00, 0x10, 0x11, 0x20, 0x22, 0x30, 0x33], "Table 7.10");
    for v in 0..=255u8 {
        assert_eq!(pm::defined(v), matches!(v, 0x00 | 0x10 | 0x11 | 0x20 | 0x22 | 0x30 | 0x33), "power mode {v:02x}");
    }
    assert_eq!([BLOCK_SHIFT, BUF_UNITS, RTT_CAP], [12, 0x20, 4]);
    assert_eq!(BLOCK, 4096);
    assert_eq!(Rev::V31.spec_version(), 0x0310);
    assert_eq!(Rev::V40.spec_version(), 0x0400);
    // desc_len: the sizes of the descriptors the model returns (Table 14.2 and the clauses of 14.1.4)
    for (idn, n) in [(didn::DEVICE, 0x59usize), (didn::UNIT, 0x2d), (didn::INTERCONNECT, 6), (didn::GEOMETRY, 0x57), (didn::POWER, 0x62), (didn::HEALTH, 0x2d)] {
        assert_eq!(desc_len(idn), Some(n), "descriptor {idn:02x}");
    }
    use ufs::rpmb::{self, req, res};
    assert_eq!([rpmb::OFF_MAC, rpmb::OFF_DATA, rpmb::OFF_NONCE, rpmb::OFF_COUNTER, rpmb::OFF_ADDR, rpmb::OFF_COUNT, rpmb::OFF_RESULT, rpmb::OFF_TYPE], [196, 228, 484, 500, 504, 506, 508, 510], "Table 12.12");
    assert_eq!([rpmb::FRAME, rpmb::BLOCKS as usize, rpmb::ADV_BLOCK], [512, 16, 4096]);
    assert_eq!([req::KEY, req::COUNTER, req::WRITE, req::READ, req::RESULT, req::SWP_WRITE, req::SWP_READ, req::PURGE, req::PURGE_STATUS], [1, 2, 3, 4, 5, 6, 7, 8, 9], "Table 12.8");
    assert_eq!([res::OK, res::GENERAL, res::AUTH, res::COUNTER, res::ADDRESS, res::NO_KEY, res::SWP_PARAM, res::UNSUPPORTED, res::PURGING], [0, 1, 2, 3, 4, 7, 9, 0x0b, 0x0c], "Table 12.11");
    assert_eq!([rpmb::wpt::NV, rpmb::wpt::P, rpmb::wpt::NV_AWP], [0, 1, 2], "Table 12.4");
    assert_eq!(rpmb::PURGE_PS, 2_000_000_000);
    let e = rpmb::SwpEntry { wpt: 2, wpf: true, lba: 0x0102_0304_0506_0708, n: 0x0a0b_0c0d };
    assert_eq!(hex(&e.to_bytes()), "0500000001020304050607080a0b0c0d", "Table 12.3 entry: WPT bits 2:1, WPF bit 0, LBA bytes 4..11, blocks bytes 12..15");
    assert_eq!(rpmb::SwpEntry::from_bytes(&e.to_bytes()), e);
    let b = rpmb::swp_block(3, &[e], 256);
    assert_eq!((b[0], b[1], b.len()), (3, 16, 256), "Tables 12.1, 12.2: LUN, DATA LENGTH");
    let ehs = rpmb::adv_ehs(&rpmb::Msg::new(0x0002));
    assert_eq!((ehs[0], ehs[1], ehs.len(), ehs[4], ehs[5]), (2, 1, 64, 0, 2), "Figure 12.2 / Table 12.13");
}

/// The byte image of every encoder output (`tests/golden/table.txt`).
fn golden_items() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let mut add = |n: &str, b: &[u8]| v.push((n.to_string(), hex(b)));
    // JESD220 clause 10 (Tables 10.3 - 10.16 for the header and COMMAND / RESPONSE, 10.19 - 10.31 for the others, 10.33 - 10.58 for query / reject)
    let cmd = Upiu::command(0x23, 1, true, false, 8192, &scsi::read10(7, 2));
    add("command read10", &cmd.to_bytes());
    let mut w = Upiu::command(0x24, 0xd0, false, true, 4096, &scsi::write10(1, 1));
    w.set_iid(0xa, 0x5);
    add("command write10 iid", &w.to_bytes());
    let sn = scsi::sense(sk::ILLEGAL_REQUEST, asc::LBA_RANGE);
    add("response cc", &Upiu::response(&cmd, 2, true, false, 12, Some(&sn)).to_bytes());
    add("response good underflow", &Upiu::response(&cmd, 0, false, true, 4096, None).to_bytes());
    add("data in", &Upiu::data_in(&cmd, 4096, &[1, 2, 3, 4, 5, 6, 7, 8]).to_bytes());
    add("data out", &Upiu::data_out(0x24, 0, 8, &[9, 8, 7, 6]).to_bytes());
    add("rtt", &Upiu::rtt(&w, 4096, 8192).to_bytes());
    add("nop out", &Upiu::nop_out(5).to_bytes());
    add("nop in", &Upiu::nop_in(&Upiu::nop_out(5)).to_bytes());
    let tm = Upiu::tm_req(9, 1, tmf::QUERY_TASK, 1, 0x23, 0);
    add("tm req", &tm.to_bytes());
    add("tm resp", &Upiu::tm_resp(&tm, tmf::SR_SUCCEEDED).to_bytes());
    let q = Upiu::query_req(7, qf::READ, qop::READ_DESC, 2, 1, 0);
    add("query req", &q.to_bytes());
    add("query resp", &Upiu::query_resp(&q, qr::INVALID_INDEX).to_bytes());
    add("reject", &Upiu::reject(&Upiu::nop_out(3), 1).to_bytes());
    // JESD220 clause 11: CDBs
    add("cdb read10", &scsi::read10(0x0102_0304, 0x0506));
    add("cdb write10", &scsi::write10(0x0102_0304, 0x0506));
    add("cdb read16", &scsi::read16(0x0102_0304_0506_0708, 0x090a_0b0c));
    add("cdb write16", &scsi::write16(0x0102_0304_0506_0708, 0x090a_0b0c));
    add("cdb inquiry", &scsi::inquiry(36));
    add("cdb tur", &scsi::tur());
    add("cdb read capacity10", &scsi::read_capacity10());
    add("cdb request sense", &scsi::request_sense(18));
    add("cdb report luns", &scsi::report_luns(2, 0x0102_0304));
    add("cdb security in", &scsi::security(op::SECURITY_IN, 512));
    add("cdb sync cache", &scsi::sync_cache10());
    add("cdb start stop", &scsi::start_stop(4, true, true));
    add("sense ua", &scsi::sense(sk::UNIT_ATTENTION, asc::POWER_ON_RESET));
    add("sense lba", &scsi::sense(sk::ILLEGAL_REQUEST, asc::LBA_RANGE));
    add("sense field", &scsi::sense(sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB));
    add("sense opcode", &scsi::sense(sk::ILLEGAL_REQUEST, asc::INVALID_OPCODE));
    add("sense protect", &scsi::sense(sk::DATA_PROTECT, asc::WRITE_PROTECTED));
    // JESD220 clause 14: descriptors
    add("device desc 4.0", &device_desc(Rev::V40, 2));
    add("device desc 3.1", &device_desc(Rev::V31, 2));
    add("unit desc 0", &unit_desc(0, &LuCfg { enabled: true, blocks: 256 }));
    add("unit desc 1", &unit_desc(1, &LuCfg { enabled: true, blocks: 64 }));
    add("unit desc off", &unit_desc(2, &LuCfg { enabled: false, blocks: 0 }));
    add("interconnect 4.0", &interconnect_desc(Rev::V40));
    add("interconnect 3.1", &interconnect_desc(Rev::V31));
    add("geometry", &geometry_desc(320));
    add("power", &power_desc());
    add("health", &health_desc());
    add("string", &string_desc("UFS"));
    // device behaviour through the encoders
    let d = Device::new(DevCfg::default());
    add("device flags", &FLAGS.iter().map(|f| u8::from(d.flag(f.idn))).collect::<Vec<_>>());
    add("device attrs", &ATTRS.iter().filter(|a| a.size == 1).map(|a| d.attr(a.idn) as u8).collect::<Vec<_>>());
    v
}

#[test]
fn golden_byte_images() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/table.txt");
    let want: String = golden_items().iter().map(|(n, h)| format!("{n}: {h}\n")).collect();
    if std::env::var_os("UFS_WRITE_GOLDEN").is_some() {
        std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden")).unwrap();
        std::fs::write(path, &want).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tests/golden/table.txt (UFS_WRITE_GOLDEN=1 regenerates it)"), want);
}

/// The version table of `rev.rs`: which revision first states each rule and which have a note of revision differences.
#[test]
fn version_table() {
    let mut s = String::new();
    for r in Rule::ALL {
        s.push_str(&format!("{} {} {}\n", r.id(), since(*r), u8::from(changes(*r).is_some())));
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/versions.txt");
    if std::env::var_os("UFS_WRITE_GOLDEN").is_some() {
        std::fs::write(path, &s).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tests/golden/versions.txt (UFS_WRITE_GOLDEN=1 regenerates it)"), s);
    for r in Rule::ALL {
        let h = r.id().starts_with("HCI-");
        let rev = since(*r);
        assert!(rev == "UFS 3.1" || rev == "UFS 4.0" || rev == "UFSHCI 2.1" || rev == "UFSHCI 4.0", "{} {rev}", r.id());
        assert_eq!(rev.starts_with("UFSHCI"), h, "{}: HCI rules cite UFSHCI revisions, UFS rules UFS revisions", r.id());
    }
}

/// The numbers the specification gives (Table 6.5 supply ramps, 7.1 reset, 5.3.11 aggregation unit) and the ones "defined here" (latencies of the
/// models, limits of the monitors): pinned so that a change is a decision.
#[test]
fn spec_and_defined_here_numbers() {
    use ufs::chk::{INIT_MAX_PS, NOP_MAX_PS, PS_MS, PS_US, RST_F_MAX, RST_H_MIN, RST_W_MIN, VCCQ2_MAX_PS, VCCQ_MAX_PS, VCC_MAX_PS};
    assert_eq!((PS_US, PS_MS), (1_000_000, 1_000_000_000));
    assert_eq!((RST_W_MIN, RST_F_MAX, RST_H_MIN), (1_000_000, 100_000, 1_000_000), "Table 7.1: tRSTW 1 us, tRSTF 100 ns, tRSTH 1 us");
    assert_eq!((VCC_MAX_PS, VCCQ2_MAX_PS, VCCQ_MAX_PS), (35_000_000_000, 25_000_000_000, 20_000_000_000), "Table 6.5: tPRUH 35 ms, tPRUL 25 ms, tPRUV 20 ms");
    assert_eq!((NOP_MAX_PS, INIT_MAX_PS), (50_000_000, 5_000_000_000), "defined here: answers within 50 us, fDeviceInit within 5 ms");
    assert_eq!((ufs::hchk::HCE_MAX_PS, ufs::hchk::IA_UNIT_PS), (1_000_000_000, 40_000_000), "defined here: HCE within 1 ms; 5.3.11: 40 us unit");
    assert_eq!((ufs::hchk::AH8_LATE_PS, ufs::hchk::AH8_WAKE_PS, ufs::hci::AH8_EXIT_PS), (1_000_000, 100_000_000, 10_000_000), "defined here");
    let l = ufs::dev::Lat::default();
    assert_eq!((l.nop, l.query, l.cmd, l.read_block, l.write_block, l.ssu, l.init, l.tm), (2_000_000, 10_000_000, 5_000_000, 2_000_000, 20_000_000, 100_000_000, 1_000_000_000, 5_000_000), "defined here");
    let h = ufs::hci::HciLat::default();
    assert_eq!((h.mmio, h.hce, h.uic, h.link_startup, h.fetch, h.ah8_exit, h.ah8_delay), (100_000, 2_000_000, 5_000_000, 100_000_000, 500_000, 10_000_000, 0), "defined here");
    assert_eq!([ufs::dev::WLUN_REPORT, ufs::dev::WLUN_DEVICE, ufs::dev::WLUN_BOOT, ufs::dev::WLUN_RPMB], [0x81, 0xd0, 0xb0, 0xc4], "Table 10.64");
    assert_eq!(ufs::dev::WLUNS, [0x81, 0xd0, 0xb0, 0xc4]);
    let c = DevCfg::default();
    assert_eq!((c.rev, c.lus.len(), c.lus[0].blocks, c.lus[1].blocks, c.rpmb_adv), (Rev::V40, 2, 256, 64, false));
    assert_eq!(ufs::hci::Hci::new().ver, 0x0400, "VER: UFSHCI 4.0");
}
