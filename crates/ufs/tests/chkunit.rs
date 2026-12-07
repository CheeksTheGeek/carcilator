// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Range and at-limit tests of the link checker's UPIU rules, written from the tables (the value on the limit passes, one beyond it is reported):
//! Table 10.34 (Query Function ranges), 10.36 (opcode ranges), 10.11 (Command Set Type), 10.8 (UTP Response), 10.29 (task management input parameters),
//! 10.7.13 (data transfer rules), 10.20 / 11.3 (READ / WRITE (6) transfer length 0 = 256 blocks).
use ufs::chk::{ChkCfg, LinkChk};
use ufs::desc::BLOCK;
use ufs::dev::{WLUN_DEVICE, WLUN_REPORT};
use ufs::rules::Rule;
use ufs::scsi;
use ufs::upiu::{qf, qop, tc, tmf, Upiu};

struct L {
    c: LinkChk,
    t: u64,
}

impl L {
    fn new() -> L {
        L { c: LinkChk::new(ChkCfg::default()), t: 1_000_000_000 }
    }
    fn host(&mut self, u: &Upiu) {
        self.t += 1_000_000;
        self.c.upiu(self.t, true, &u.to_bytes());
    }
    fn dev(&mut self, u: &Upiu) {
        self.t += 1_000_000;
        self.c.upiu(self.t, false, &u.to_bytes());
    }
    fn has(&self, r: Rule) -> bool {
        self.c.rules().contains(&r)
    }
}

fn host_flags(u: &Upiu, r: Rule) -> bool {
    let mut l = L::new();
    l.host(u);
    l.has(r)
}

#[test]
fn query_function_ranges_of_table_10_34() {
    for f in 0..=255u8 {
        let valid = matches!(f, 0x01 | 0x81 | 0x40..=0x7f | 0xc0..=0xff);
        let u = Upiu::query_req(1, f, qop::NOP, 0, 0, 0);
        assert_eq!(host_flags(&u, Rule::QueryFunction), !valid, "Query Function {f:02x}");
    }
}

#[test]
fn query_opcode_ranges_of_table_10_36() {
    for o in 0..=255u8 {
        // the opcode must belong to the function: reads with STANDARD READ (01h), writes with STANDARD WRITE (81h); NOP with any; vendor opcodes (F0h - FFh) any
        let defined = o <= qop::TOGGLE_FLAG;
        let vendor = o >= 0xf0;
        for f in [qf::READ, qf::WRITE] {
            let is_read = matches!(o, qop::READ_DESC | qop::READ_ATTR | qop::READ_FLAG);
            let is_write = matches!(o, qop::WRITE_DESC | qop::WRITE_ATTR | qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG);
            let bad = (!defined && !vendor) || (f == qf::READ && is_write) || (f == qf::WRITE && is_read);
            let u = Upiu::query_req(1, f, o, 0, 0, 0);
            assert_eq!(host_flags(&u, Rule::QueryOpcode), bad, "opcode {o:02x} function {f:02x}");
        }
    }
}

#[test]
fn command_set_type_ranges_of_table_10_11() {
    for cst in 0..16u8 {
        let mut u = Upiu::command(1, 0, false, false, 0, &scsi::tur());
        u.b4 = cst;
        assert_eq!(host_flags(&u, Rule::CmdSetType), (1..=7).contains(&cst), "Command Set Type {cst}");
    }
}

#[test]
fn task_management_input_parameters_of_table_10_29() {
    // Input Parameter 1 = the LUN in its LSB and nothing above, Input Parameter 3 = EXT_IID << 4 | IID in its LSB (NOTE 1, NOTE 2 of Table 10.29)
    let ok = |lun: u8, p1: u32, p3: u32, iid: u8, ext: u8| {
        let mut u = Upiu::tm_req(1, lun, tmf::LU_RESET, p1, 0, p3);
        u.set_iid(iid, ext);
        !host_flags(&u, Rule::TmParams)
    };
    assert!(ok(3, 3, 0, 0, 0));
    assert!(!ok(3, 2, 0, 0, 0), "LUN differs");
    // the other bytes of the Input Parameters are Reserved: UFS-U5 reports them, not UFS-M2
    for (p1, p2, p3) in [(0x100u32, 0u32, 0u32), (1 << 31, 0, 0), (0, 0x100, 0), (0, 1 << 24, 0), (0, 0, 0x100), (0, 0, 1 << 31)] {
        let mut u = Upiu::tm_req(1, 0, tmf::LU_RESET, p1, p2, p3);
        u.set_iid(0, 0);
        let mut l = L::new();
        l.host(&u);
        assert_eq!(l.c.rules(), vec![Rule::ReservedZero], "Input Parameters {p1:x} {p2:x} {p3:x}");
    }
    assert!(ok(0xd0, 0xd0, 0x5a, 0xa, 5));
    assert!(!ok(0xd0, 0xd0, 0x5b, 0xa, 5), "IID differs");
    assert!(!ok(0xd0, 0xd0, 0x4a, 0xa, 5), "EXT_IID differs");
}

#[test]
fn read_write_6_transfer_length_zero_means_256_blocks() {
    // READ (6) / WRITE (6) with TRANSFER LENGTH 0 transfer 256 blocks (SBC): the Expected Data Transfer Length is 256 blocks
    for (opc, w) in [(scsi::op::READ6, false), (scsi::op::WRITE6, true)] {
        let cdb = [opc, 0, 0, 0, 0, 0];
        for blocks in [255u32, 256, 257] {
            let u = Upiu::command(1, 0, !w, w, blocks * BLOCK, &cdb);
            assert_eq!(host_flags(&u, Rule::EdtlBlocks), blocks != 256, "{opc:02x} with {blocks} blocks");
        }
        let cdb = [opc, 0, 0, 0, 7, 0];
        let u = Upiu::command(1, 0, !w, w, 7 * BLOCK, &cdb);
        assert!(!host_flags(&u, Rule::EdtlBlocks));
    }
}

#[test]
fn direction_flag_of_a_data_command() {
    // 10.7.1.1 b: a READ sets Flags.R, a WRITE sets Flags.W (a transfer length of zero needs neither)
    let r = Upiu::command(1, 0, false, false, BLOCK, &scsi::read10(0, 1));
    assert!(host_flags(&r, Rule::DirectionFlag));
    let w = Upiu::command(1, 0, false, false, BLOCK, &scsi::write10(0, 1));
    assert!(host_flags(&w, Rule::DirectionFlag));
    let z = Upiu::command(1, 0, false, false, 0, &scsi::read10(0, 0));
    assert!(!host_flags(&z, Rule::DirectionFlag));
}

#[test]
fn commands_in_a_low_power_mode_are_limited_to_the_device_well_known_lu() {
    // Table 7.x: in UFS-Sleep and UFS-PowerDown only START STOP UNIT and REQUEST SENSE to the UFS Device W-LUN are accepted (rule UFS-P?, NoCmdInSleep)
    use ufs::dev::{Device, ResetKind};
    let _ = (Device::new, ResetKind::PowerOn);
    for (lun, opc, bad) in [(WLUN_DEVICE, scsi::op::START_STOP_UNIT, false), (WLUN_DEVICE, scsi::op::REQUEST_SENSE, false), (WLUN_DEVICE, scsi::op::TEST_UNIT_READY, true), (0, scsi::op::START_STOP_UNIT, true), (WLUN_REPORT, scsi::op::REQUEST_SENSE, true)] {
        let mut l = L::new();
        // enter UFS-Sleep through START STOP UNIT with power condition 2 and let the device answer
        // the first command to the logical unit meets the power-on unit attention
        let tur = Upiu::command(9, WLUN_DEVICE, false, false, 0, &scsi::tur());
        l.host(&tur);
        l.dev(&Upiu::response(&tur, ufs::upiu::ST_CHECK, false, false, 0, Some(&scsi::sense(6, scsi::asc::POWER_ON_RESET))));
        let ssu = Upiu::command(1, WLUN_DEVICE, false, false, 0, &scsi::start_stop(2, true, false));
        l.host(&ssu);
        l.dev(&Upiu::response(&ssu, 0, false, false, 0, None));
        assert!(l.c.rules().is_empty(), "{:?}", l.c.rules());
        l.t += 20_000_000_000;
        let mut cdb = [0u8; 16];
        cdb[0] = opc;
        let u = Upiu::command(2, lun, false, false, 0, &cdb);
        l.host(&u);
        assert_eq!(l.has(Rule::NoCmdInSleep), bad, "lun {lun:02x} opcode {opc:02x}");
    }
}

#[test]
fn utp_response_values_of_table_10_8() {
    // 00h success, 01h failure, 02h - 7Fh reserved, 80h - FFh vendor specific
    for r in [0u8, 1, 2, 0x7f, 0x80, 0xff] {
        let mut l = L::new();
        let nop = Upiu::nop_out(1);
        l.host(&nop);
        let mut resp = Upiu::nop_in(&nop);
        resp.b6 = r;
        l.dev(&resp);
        assert_eq!(l.has(Rule::UtpResponseValue), (2..=0x7f).contains(&r), "Response {r:02x}");
    }
}

#[test]
fn nop_out_and_query_are_exclusive() {
    // 10.7.8: one QUERY REQUEST / NOP OUT at a time
    let mut l = L::new();
    l.host(&Upiu::nop_out(1));
    assert!(!l.has(Rule::QueryOne));
    l.host(&Upiu::nop_out(2));
    assert!(l.has(Rule::QueryOne));
    let mut l = L::new();
    l.host(&Upiu::query_req(1, qf::READ, qop::READ_FLAG, 4, 0, 0));
    l.host(&Upiu::nop_out(2));
    assert!(l.has(Rule::QueryOne));
    let mut l = L::new();
    l.host(&Upiu::query_req(1, qf::READ, qop::READ_FLAG, 4, 0, 0));
    l.host(&Upiu::query_req(2, qf::READ, qop::READ_FLAG, 4, 0, 0));
    assert!(l.has(Rule::QueryOne));
    let _ = tc::NOP_OUT;
}
