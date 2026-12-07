// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Byte positions of the UPIU header fields, taken from the tables and not from the model's own encoder (the golden byte images of
//! `tests/golden/table.txt` were once generated from an encoder that put the Query Function and the Task Management Function in byte 6): JESD220 Table 10.3
//! (byte 5 = EXT_IID / Query Function / Task Management Function, byte 6 = Response, byte 7 = EXT_IID / Status), Table 10.27 (TASK MANAGEMENT REQUEST),
//! Table 10.30 (TASK MANAGEMENT RESPONSE), Table 10.33 (QUERY REQUEST), Table 10.46 (QUERY RESPONSE), Table 10.61 / 10.62 (NOP), Tables 10.23 / 10.25
//! (DATA IN / READY TO TRANSFER: Device Information reserved, HintControl in byte 20).
use ufs::chk::{ChkCfg, LinkChk};
use ufs::desc::Rev;
use ufs::rules::Rule;
use ufs::upiu::{qf, qop, qr, tmf, Upiu};

#[test]
fn query_function_is_byte_5_and_the_query_response_code_byte_6() {
    // Table 10.33: byte 4 Reserved, byte 5 Query Function, byte 6 Reserved, byte 7 Reserved
    let q = Upiu::query_req(9, qf::WRITE, qop::SET_FLAG, 0x04, 0, 0).to_bytes();
    assert_eq!(&q[0..8], &[0x16, 0, 0, 9, 0, 0x81, 0, 0], "Table 10.33 / Table 10.34 (81h = STANDARD WRITE REQUEST)");
    assert_eq!(&q[12..16], &[0x06, 0x04, 0, 0], "Table 10.42: OPCODE, FLAG IDN, INDEX, SELECTOR in bytes 12 - 15");
    // Table 10.46: byte 4 Reserved, byte 5 Query Function (echo), byte 6 Query Response, byte 7 Reserved
    let req = Upiu::query_req(9, qf::READ, qop::READ_FLAG, 0x04, 0, 0);
    let r = Upiu::query_resp(&req, qr::INVALID_INDEX).to_bytes();
    assert_eq!(&r[0..8], &[0x36, 0, 0, 9, 0, 0x01, 0xfc, 0], "Table 10.46 / Table 10.47 (FCh = Invalid INDEX)");
}

#[test]
fn task_management_function_is_byte_5_and_the_response_byte_6() {
    // Table 10.27: byte 4 IID / Reserved, byte 5 Task Management Function, byte 6 Reserved, byte 7 EXT_IID / Reserved; Input Parameters 1 - 3 in bytes 12 - 23
    let t = Upiu::tm_req(3, 1, tmf::QUERY_TASK, 1, 0x23, 0).to_bytes();
    assert_eq!(&t[0..8], &[0x04, 0, 1, 3, 0, 0x80, 0, 0], "Table 10.27 / Table 10.28 (80h = Query Task)");
    assert_eq!(&t[12..24], &[0, 0, 0, 1, 0, 0, 0, 0x23, 0, 0, 0, 0], "Table 10.29: LSB of Input Parameter 1 = LUN, of Input Parameter 2 = Task Tag");
    // Table 10.30: byte 6 Response (00h), Output Parameter 1 LSB (byte 15) = Task Management Service Response (Table 10.31)
    let req = Upiu::tm_req(3, 1, tmf::LU_RESET, 1, 0, 0);
    let r = Upiu::tm_resp(&req, tmf::SR_SUCCEEDED).to_bytes();
    assert_eq!(&r[0..8], &[0x24, 0, 1, 3, 0, 0, 0, 0], "Table 10.30");
    assert_eq!(r[15], 0x08, "Table 10.31 / Table 10.32: Function Succeeded");
}

fn flagged(rev: Rev, to_dev: bool, u: &Upiu) -> bool {
    let mut c = LinkChk::new(ChkCfg { rev, ..ChkCfg::default() });
    c.upiu(1_000_000, to_dev, &u.to_bytes());
    c.rules().contains(&Rule::ReservedZero)
}

#[test]
fn reserved_fields_of_nop_data_in_and_ready_to_transfer() {
    let v40 = Rev::V40;
    // Tables 10.61 / 10.62: the LUN, byte 4, byte 5 and byte 7 are Reserved in both NOPs, the NOP IN carries Response 00h in byte 6 and Device Information 00h
    for (code, to_dev) in [(0x00u8, true), (0x20, false)] {
        assert!(!flagged(v40, to_dev, &Upiu::new(code, 0, 5)), "clean NOP {code:02x}");
        for (field, name) in [(0usize, "LUN"), (1, "byte 4"), (2, "byte 5"), (3, "byte 7"), (4, "Device Information")] {
            let mut u = Upiu::new(code, 0, 5);
            match field {
                0 => u.lun = 1,
                1 => u.b4 = 0x10,
                2 => u.b5 = 0x10,
                3 => u.b7 = 0x10,
                _ => u.dev_info = 1,
            }
            assert!(flagged(v40, to_dev, &u), "NOP {code:02x}: {name}");
        }
    }
    // Tables 10.23 / 10.25: byte 9 (Device Information) is Reserved; byte 20 holds HintControl in bit 0 and is Reserved in bits 7:1 (10.7.4.1 i)
    for code in [0x22u8, 0x31] {
        let mut u = Upiu::new(code, 0, 5);
        assert!(!flagged(v40, false, &u), "clean {code:02x}");
        u.dev_info = 1;
        assert!(flagged(v40, false, &u), "{code:02x}: byte 9");
        for bit in 0..8 {
            let mut u = Upiu::new(code, 0, 5);
            u.tsf[8] = 1 << bit;
            assert_eq!(flagged(v40, false, &u), bit != 0, "{code:02x}: byte 20 bit {bit} in UFS 4.0");
            assert!(flagged(Rev::V31, false, &u), "{code:02x}: byte 20 bit {bit} in UFS 3.1 (bytes 20 - 31 Reserved)");
        }
        let mut u = Upiu::new(code, 0, 5);
        u.tsf[11] = 1;
        assert!(!flagged(v40, false, &u), "{code:02x}: HintTaskTag byte 23 in 4.0");
        assert!(flagged(Rev::V31, false, &u), "{code:02x}: byte 23 in 3.1");
    }
    // Table 10.32: TASK MANAGEMENT RESPONSE byte 9 is Reserved
    let mut u = Upiu::new(0x24, 0, 5);
    u.dev_info = 1;
    assert!(flagged(v40, false, &u));
}

#[test]
fn an_undefined_task_management_function_is_answered_not_supported_or_failed() {
    // Table 10.32 lists Function Not Supported (04h) and Function Failed (05h); Table 10.28 defines no function 03h
    let mut results = Vec::new();
    for svc in [0x00u8, 0x04, 0x05, 0x08, 0x09] {
        let mut c = LinkChk::new(ChkCfg::default());
        let req = Upiu::tm_req(7, 0, 0x03, 0, 0, 0);
        c.upiu(1_000_000, true, &req.to_bytes());
        c.upiu(2_000_000, false, &Upiu::tm_resp(&req, svc).to_bytes());
        results.push((svc, c.rules().contains(&Rule::TmService)));
    }
    assert_eq!(results, [(0x00, true), (0x04, false), (0x05, false), (0x08, true), (0x09, true)]);
}

/// The reserved bit matrix of `tests/golden/reserved.txt` against masks written from the tables, not read back from the checker. Columns: Flags, LUN,
/// bytes 4, 5, 6, 7, 9 and bytes 12 - 31 (a set bit = reserved). Flags: Table 10.6; the other bytes: Table 10.13 (COMMAND), 10.15 (RESPONSE), 10.21
/// (DATA OUT), 10.23 (DATA IN), 10.25 (READY TO TRANSFER), 10.27 (TASK MANAGEMENT REQUEST), 10.30 (TASK MANAGEMENT RESPONSE), 10.33 (QUERY REQUEST),
/// 10.46 (QUERY RESPONSE), 10.61 (NOP OUT), 10.62 (NOP IN). Transaction specific bytes 24 - 31 of the QUERY UPIUs: Reserved in Tables 10.37 - 10.45 for
/// every defined opcode (defined here for the vendor specific opcodes F0h - FFh).
#[test]
fn reserved_matrix_equals_the_masks_of_the_tables() {
    fn line(name: &str, head: [u8; 7], used_then_reserved: &[(usize, u8)]) -> String {
        // `used_then_reserved`: runs of (length, mask) over the 20 transaction specific bytes
        let mut v = head.to_vec();
        for &(n, m) in used_then_reserved {
            v.extend(std::iter::repeat_n(m, n));
        }
        assert_eq!(v.len(), 27, "{name}");
        format!("{name}: {}\n", v.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "))
    }
    let want = [
        line("NOP OUT (00)", [0xff; 7], &[(20, 0xff)]),
        line("COMMAND (01)", [0x98, 0, 0, 0xff, 0xff, 0x0f, 0xff], &[(20, 0)]),
        line("DATA OUT (02)", [0xf7, 0, 0x0f, 0xff, 0xff, 0x0f, 0xff], &[(8, 0), (12, 0xff)]),
        line("TASK MANAGEMENT REQUEST (04)", [0xff, 0, 0x0f, 0, 0xff, 0x0f, 0xff], &[(3, 0xff), (1, 0), (3, 0xff), (1, 0), (3, 0xff), (1, 0), (8, 0xff)]),
        line("QUERY REQUEST (16)", [0xff, 0xff, 0xff, 0, 0xff, 0xff, 0xff], &[(12, 0), (8, 0xff)]),
        line("NOP IN (20)", [0xff, 0xff, 0xff, 0xff, 0, 0xff, 0xff], &[(20, 0xff)]),
        line("RESPONSE (21)", [0x8f, 0, 0, 0x0f, 0, 0, 0], &[(4, 0), (16, 0xff)]),
        line("DATA IN (22)", [0xf7, 0, 0x0f, 0x0f, 0xff, 0xff, 0xff], &[(8, 0), (1, 0xfe), (11, 0)]),
        line("TASK MANAGEMENT RESPONSE (24)", [0xff, 0, 0x0f, 0x0f, 0, 0xff, 0xff], &[(3, 0xff), (1, 0), (16, 0xff)]),
        line("READY TO TRANSFER (31)", [0xf7, 0, 0x0f, 0x0f, 0xff, 0xff, 0xff], &[(8, 0), (1, 0xfe), (11, 0)]),
        line("QUERY RESPONSE (36)", [0xff, 0xff, 0xff, 0, 0, 0xff, 0], &[(12, 0), (8, 0xff)]),
    ]
    .concat();
    let got = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/reserved.txt")).unwrap();
    assert_eq!(got, want);
}

use ufs::chk::NOP_MAX_PS;
use ufs::dev::DevCfg;

/// The answer deadline of a TASK MANAGEMENT REQUEST (defined here: the 50 us of the NOP OUT limit) is exact to the picosecond.
#[test]
fn task_management_answer_deadline_is_exact() {
    for (late, want) in [(0u64, false), (1, true)] {
        let mut c = LinkChk::new(ChkCfg::default());
        let req = Upiu::tm_req(7, 0, tmf::LU_RESET, 0, 0, 0);
        c.upiu(1_000_000, true, &req.to_bytes());
        c.tick(1_000_000 + NOP_MAX_PS as u64 + late);
        assert_eq!(c.rules().contains(&Rule::TmFunction), want, "{late} ps past the limit");
    }
}

/// The checker's default configuration is the default device's (the two literals must agree).
#[test]
fn checker_default_configuration_is_the_default_device() {
    let (c, d) = (ChkCfg::default(), DevCfg::default());
    assert_eq!(c.lus.len(), d.lus.len());
    for (a, b) in c.lus.iter().zip(&d.lus) {
        assert_eq!((a.enabled, a.blocks), (b.enabled, b.blocks));
    }
    assert_eq!((c.rev, c.rpmb_adv), (d.rev, d.rpmb_adv));
}

/// UFS-T9: a NOP OUT that no NOP IN answers within the response time (defined here: 50 us) is reported when the time runs out, exact to the picosecond, and
/// the NOP IN that comes later is not reported a second time.
#[test]
fn missing_nop_in_is_reported_at_the_deadline() {
    for (late, want) in [(0u64, false), (1, true)] {
        let mut c = LinkChk::new(ChkCfg::default());
        let nop = Upiu::nop_out(3);
        c.upiu(1_000_000, true, &nop.to_bytes());
        c.tick(1_000_000 + NOP_MAX_PS as u64 + late);
        assert_eq!(c.rules().contains(&Rule::NopResponse), want, "{late} ps past the limit");
    }
    let mut c = LinkChk::new(ChkCfg::default());
    let nop = Upiu::nop_out(3);
    c.upiu(1_000_000, true, &nop.to_bytes());
    c.tick(1_000_000 + NOP_MAX_PS as u64 + 1);
    c.upiu(1_000_000 + NOP_MAX_PS as u64 + 5, false, &Upiu::nop_in(&nop).to_bytes());
    assert_eq!(c.rules(), vec![Rule::NopResponse]);
    assert_eq!(c.rep.viol.len(), 1, "reported once");
}

/// Table 10.9: every UPIU of a task carries the Initiator ID of its request (a TASK MANAGEMENT RESPONSE of another Initiator ID is not part of it).
#[test]
fn tm_response_keeps_the_initiator_id() {
    let mut c = LinkChk::new(ChkCfg::default());
    let tm = Upiu::tm_req(9, 0, tmf::LU_RESET, 0, 0, 0);
    c.upiu(1_000_000, true, &tm.to_bytes());
    let mut r = Upiu::tm_resp(&tm, tmf::SR_COMPLETE);
    r.set_iid(1, 0);
    c.upiu(2_000_000, false, &r.to_bytes());
    assert!(c.rules().contains(&Rule::RespMatchesReq), "{:?}", c.rules());
}
