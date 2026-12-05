// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The session both the in-process tests and the Carcilator runs execute: power up, controller bring-up, NOP, queries, unit attention,
//! data-checked reads and writes (scatter / gather, several READ / WRITE forms, batches), deliberately invalid commands with their
//! statuses, task management, power modes, hardware reset and a RST_n glitch, interrupt aggregation. The driver checks the results it can
//! see (data read back, status, sense key); everything else is the checkers' job.

use crate::desc::*;
use crate::drv::{Drv, HostEnv, Inject};
use crate::scsi::{self, sk};
use crate::upiu::{qf, qop, qr, tmf, Upiu};

#[derive(Clone, Debug)]
pub struct Opts {
    pub seed: u64,
    pub irq: bool,
    /// the reduced scenario for the SV reference device (NOP, queries, TUR / INQUIRY / READ CAPACITY / READ / WRITE)
    pub min: bool,
    pub ia: bool,
    pub resets: bool,
    pub tm: bool,
    pub power: bool,
    /// the device is in Advanced RPMB mode (the Normal mode RPMB steps are replaced by the Advanced ones)
    pub rpmb_adv: bool,
    /// the RPMB steps of round 2: Secure Write Protect, RPMB Purge and the wrong mode request (the SV reference device implements the Normal mode ones)
    pub rpmb_ext: bool,
    /// the auto-hibernate steps (UFSHCI 5.2.7)
    pub ah8: bool,
    /// the multi-circular queue steps (UFSHCI 4.4, 5.9)
    pub mcq: bool,
    /// the session of the SystemVerilog reference device (`+UFS_SV`): the steps its implementation covers
    pub sv: bool,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts { seed: 1, irq: true, min: false, ia: true, resets: true, tm: true, power: true, rpmb_adv: false, rpmb_ext: true, ah8: true, mcq: true, sv: false }
    }
}

fn pattern(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn want(c: bool, m: &str) -> Result<(), String> {
    if c { Ok(()) } else { Err(m.to_string()) }
}

fn first_command<E: HostEnv>(d: &mut Drv<E>, lun: u8) -> Result<(), String> {
    let r = d.tur(lun)?;
    want(r.status() == Some(2) && r.sense_key() == Some(sk::UNIT_ATTENTION), &format!("TUR LUN {lun:02x}: first command should fail with UNIT ATTENTION"))?;
    let r = d.tur(lun)?;
    want(r.good(), &format!("TUR LUN {lun:02x} after the unit attention: {:?}", r.status()))
}

pub fn session<E: HostEnv>(d: &mut Drv<E>, o: &Opts) -> Result<(), String> {
    d.power_up();
    d.full_init()?;
    d.irq_mode = o.irq;
    // ---- NOP, queries
    let r = d.nop()?;
    want(r.ocs == 0 && r.resp.as_ref().is_some_and(|x| x.code() == crate::upiu::tc::NOP_IN), "NOP OUT / NOP IN")?;
    let (c, dd) = d.q_read_desc(didn::DEVICE, 0, 0x59)?;
    want(c == qr::SUCCESS && dd.len() == 0x59 && dd[1] == 0, "Device Descriptor")?;
    let v40 = u16::from_be_bytes([dd[0x10], dd[0x11]]) >= 0x0400;
    if !o.min {
        let (c, ic) = d.q_read_desc(didn::INTERCONNECT, 0, 6)?;
        want(c == qr::SUCCESS && ic.len() == 6, "Interconnect Descriptor")?;
        let (c, _) = d.q_read_desc(didn::GEOMETRY, 0, 0x57)?;
        want(c == qr::SUCCESS, "Geometry Descriptor")?;
    }
    let (c, ud) = d.q_read_desc(didn::UNIT, 0, 0x2d)?;
    want(c == qr::SUCCESS && ud.len() == 0x2d, "Unit Descriptor")?;
    let (c, _) = d.q_read_desc(didn::DEVICE, 0, 0xff)?;
    want(c == qr::SUCCESS, "Device Descriptor with LENGTH above its size")?;
    let (c, v) = d.q_read_attr(ATTR_MAX_NUM_RTT)?;
    want(c == 0 && v == 2, "bMaxNumOfRTT default")?;
    want(d.q_write_attr(ATTR_MAX_NUM_RTT, 3)? == 0, "write bMaxNumOfRTT")?;
    let (c, v) = d.q_read_attr(ATTR_MAX_NUM_RTT)?;
    want(c == 0 && v == 3, "bMaxNumOfRTT readback")?;
    want(d.q_write_attr(ATTR_ICC_LEVEL, 5)? == 0, "write bActiveICCLevel")?;
    let (c, v) = d.q_read_attr(ATTR_ICC_LEVEL)?;
    want(c == 0 && v == 5, "bActiveICCLevel readback")?;
    let (c, v) = d.q_read_attr(ATTR_CURRENT_POWER_MODE)?;
    want(c == 0 && v == u64::from(pm::ACTIVE), "bCurrentPowerMode")?;
    let (c, _) = d.q_read_attr(ATTR_REF_CLK)?;
    want(c == 0, "bRefClkFreq")?;
    let (c, f) = d.q_read_flag(0x04)?.ok_or("no response")?;
    want(c == 0 && f, "fBackgroundOpsEn default")?;
    want(d.q_flag_op(qop::SET_FLAG, 0x05)? == 0, "set fDeviceLifeSpanModeEn")?;
    let (c, f) = d.q_read_flag(0x05)?.ok_or("no response")?;
    want(c == 0 && f, "fDeviceLifeSpanModeEn after Set Flag")?;
    want(d.q_flag_op(qop::TOGGLE_FLAG, 0x05)? == 0, "toggle fDeviceLifeSpanModeEn")?;
    let (c, f) = d.q_read_flag(0x05)?.ok_or("no response")?;
    want(c == 0 && !f, "fDeviceLifeSpanModeEn after Toggle Flag")?;
    // device initialization
    want(d.q_flag_op(qop::SET_FLAG, 0x01)? == 0, "set fDeviceInit")?;
    let mut n = 0;
    loop {
        let (c, f) = d.q_read_flag(0x01)?.ok_or("no response")?;
        want(c == 0, "read fDeviceInit")?;
        if !f {
            break;
        }
        n += 1;
        want(n < 80, "fDeviceInit never cleared")?;
        d.e.wait(100_000_000);
    }
    want(d.q_flag_op(qop::SET_FLAG, 0x0b)? == 0, "set fPermanentlyDisableFwUpdate")?;
    want(d.q_flag_op(qop::SET_FLAG, 0x0b)? == qr::ALREADY_WRITTEN, "second Set Flag of the write once fPermanentlyDisableFwUpdate")?;
    // ---- query negatives (the answers are checked against the access properties of 14.2 / 14.3)
    want(d.q_flag_op(qop::SET_FLAG, 0x09)? == qr::NOT_WRITEABLE, "set the read only fBusyRTC")?;
    want(d.q_read_flag(0x06)?.is_some_and(|x| x.0 == qr::NOT_READABLE), "read the write only fPurgeEnable")?;
    want(d.q_read_flag(0x00)?.is_some_and(|x| x.0 == qr::INVALID_IDN), "reserved flag IDN 00h")?;
    want(d.q_read_flag(0x0a)?.is_some_and(|x| x.0 == qr::INVALID_IDN), "reserved flag IDN 0Ah")?;
    want(d.q_write_attr(0x02, 0x22)? == qr::NOT_WRITEABLE, "write the read only bCurrentPowerMode")?;
    want(d.q_write_attr(ATTR_MAX_NUM_RTT, 5)? == qr::INVALID_VALUE, "bMaxNumOfRTT above bDeviceRTTCap")?;
    want(d.q_write_attr(ATTR_ICC_LEVEL, 0x10)? == qr::INVALID_VALUE, "bActiveICCLevel above 0Fh")?;
    let r = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_FLAG, 0x04, 1, 0))?;
    want(r.resp.is_some_and(|x| x.q_resp() == qr::INVALID_INDEX), "flag INDEX 1")?;
    let r = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_FLAG, 0x04, 0, 1))?;
    want(r.resp.is_some_and(|x| x.q_resp() == qr::INVALID_SELECTOR), "flag SELECTOR 1")?;
    let r = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_ATTR, 0x0c, 0, 1))?;
    want(r.resp.is_some_and(|x| x.q_resp() == qr::INVALID_SELECTOR), "attribute SELECTOR 1")?;
    if v40 {
        want(d.q_write_attr(ATTR_EXT_IID_EN, 0)? == 0, "write bEXTIIDEn")?;
        want(d.q_write_attr(ATTR_EXT_IID_EN, 0)? == qr::ALREADY_WRITTEN, "second write of the write once bEXTIIDEn")?;
    } else {
        // UFS 3.1 has no bEXTIIDEn
        want(d.q_write_attr(ATTR_EXT_IID_EN, 0)? == qr::INVALID_IDN, "bEXTIIDEn does not exist in UFS 3.1")?;
    }
    let (c, _) = d.q_read_desc(0x3c, 0, 8)?;
    want(c == qr::INVALID_IDN, "undefined descriptor IDN")?;
    let (c, _) = d.q_read_desc(didn::UNIT, 77, 0x2d)?;
    want(c == qr::INVALID_INDEX, "Unit Descriptor of an undefined index")?;
    d.e.negative(true);
    let r = d.query_upiu(Upiu::query_req(0, qf::READ, qop::SET_FLAG, 0x05, 0, 0))?;
    d.e.negative(false);
    want(r.resp.is_some_and(|x| x.q_resp() == qr::INVALID_OPCODE || x.q_resp() == qr::GENERAL_FAILURE), "opcode / function mismatch")?;
    if !o.min {
        // a UPIU with an invalid Transaction Type is answered with a REJECT UPIU (10.7.10)
        d.e.negative(true);
        let r = d.bad_upiu(0x07)?;
        d.e.negative(false);
        want(r.resp.as_ref().is_some_and(|x| x.code() == crate::upiu::tc::REJECT), "REJECT UPIU for an invalid Transaction Type")?;
        // a COMMAND UPIU with an incorrect Command Set Type is answered with a RESPONSE UPIU without a data segment
        d.cst = 2;
        d.e.negative(true);
        let r = d.tur(0)?;
        d.e.negative(false);
        d.cst = 0;
        want(r.resp.as_ref().is_some_and(|x| x.code() == crate::upiu::tc::RESPONSE && x.dsl == 0), "RESPONSE UPIU for an incorrect Command Set Type")?;
    }
    // ---- unit attention, SCSI basics
    first_command(d, 0)?;
    first_command(d, 1)?;
    let r = d.inquiry(0)?;
    want(r.good() && r.data.len() == 36 && r.data[0] == 0, "INQUIRY LU0")?;
    let r = d.scsi(0, &scsi::inquiry(255), None, 255)?;
    want(r.good() && r.data.len() == 36, "INQUIRY with a larger allocation (underflow)")?;
    let r = d.scsi(0, &scsi::read_capacity10(), None, 8)?;
    want(r.good() && r.data.len() == 8, "READ CAPACITY (10)")?;
    let cap = u32::from_be_bytes([r.data[0], r.data[1], r.data[2], r.data[3]]) + 1;
    if !o.min {
        let mut rl = [0u8; 12];
        rl.copy_from_slice(&scsi::report_luns(2, 256));
        let r = d.scsi(crate::dev::WLUN_REPORT, &rl, None, 256)?;
        want(r.good() && r.data.len() == 8 + 8 * 6, "REPORT LUNS, SELECT REPORT 02h")?;
        rl.copy_from_slice(&scsi::report_luns(0, 256));
        let r = d.scsi(crate::dev::WLUN_REPORT, &rl, None, 256)?;
        want(r.good() && r.data.len() == 8 + 8 * 2, "REPORT LUNS, SELECT REPORT 00h")?;
        rl.copy_from_slice(&scsi::report_luns(1, 256));
        let r = d.scsi(crate::dev::WLUN_REPORT, &rl, None, 256)?;
        want(r.good() && r.data.len() == 8 + 8 * 4, "REPORT LUNS, SELECT REPORT 01h")?;
        let r = d.scsi(crate::dev::WLUN_REPORT, &scsi::request_sense(18), None, 18)?;
        want(r.good() && r.data.len() == 18 && r.data[2] & 0xf == sk::UNIT_ATTENTION, "REQUEST SENSE W-LUN 81 with UAC")?;
        // UAC on a well known logical unit (REQUEST SENSE returns it and clears it)
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::request_sense(18), None, 18)?;
        want(r.good() && r.data.len() == 18 && r.data[2] & 0xf == sk::UNIT_ATTENTION, "REQUEST SENSE W-LUN D0 with UAC")?;
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::tur(), None, 0)?;
        want(r.good(), "TUR on the Device W-LUN")?;
    }
    // ---- data
    let mut rng = o.seed;
    let mut blocks_done = 0u32;
    let sizes: &[u16] = if o.min { &[1, 2, 3] } else { &[1, 2, 3, 4, 5, 8, 1, 6, 16] };
    for (i, &n) in sizes.iter().enumerate() {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let lun = (rng >> 33) as u8 & 1;
        let max = if lun == 0 { 256 } else { 64 } - u32::from(n);
        let lba = ((rng >> 20) as u32) % max;
        let data = pattern(rng ^ i as u64, n as usize * BLOCK as usize);
        let r = d.write_blocks(lun, lba, &data)?;
        want(r.good(), &format!("WRITE LUN {lun} LBA {lba} x{n}: status {:?} ocs {}", r.status(), r.ocs))?;
        let r = d.read_blocks(lun, lba, n)?;
        want(r.good() && r.data == data, &format!("READ LUN {lun} LBA {lba} x{n} returned other data"))?;
        blocks_done += u32::from(n);
    }
    if !o.min {
        // READ / WRITE (6) and (16)
        let data = pattern(o.seed ^ 77, 2 * BLOCK as usize);
        let mut cdb = [0u8; 6];
        cdb[0] = scsi::op::WRITE6;
        cdb[3] = 10;
        cdb[4] = 2;
        let r = d.scsi(0, &cdb, Some(&data), 0)?;
        want(r.good(), "WRITE (6)")?;
        cdb[0] = scsi::op::READ6;
        let r = d.scsi(0, &cdb, None, 2 * BLOCK)?;
        want(r.good() && r.data == data, "READ (6)")?;
        let r = d.scsi(1, &scsi::write16(5, 2), Some(&data), 0)?;
        want(r.good(), "WRITE (16)")?;
        let r = d.scsi(1, &scsi::read16(5, 2), None, 2 * BLOCK)?;
        want(r.good() && r.data == data, "READ (16)")?;
        let r = d.scsi(0, &scsi::sync_cache10(), None, 0)?;
        want(r.good(), "SYNCHRONIZE CACHE")?;
        // a batch of reads rung with one doorbell
        let res = d.read_batch(0, &[10, 12, 14, 16], 1)?;
        want(res.iter().all(|r| r.good()), "batch of reads")?;
        // ---- deliberately invalid commands
        let r = d.read_blocks(0, cap - 1, 2)?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "READ beyond the capacity")?;
        let r = d.write_blocks(1, 63, &pattern(3, 2 * BLOCK as usize))?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "WRITE beyond the capacity")?;
        let mut c10 = scsi::read10(3, 1);
        c10[6] = 0x10;
        let r = d.scsi(0, &c10, None, BLOCK)?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "reserved GROUP NUMBER")?;
        let r = d.scsi(0, &[0xe0, 0, 0, 0, 0, 0], None, 0)?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "unsupported opcode")?;
        let r = d.scsi(crate::dev::WLUN_REPORT, &scsi::read10(0, 1), None, BLOCK)?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "READ (10) on the REPORT LUNS W-LUN")?;
        // a DATA OUT that does not match its READY TO TRANSFER UPIU: Flags.D (10.7.13 rule 1)
        d.e.negative(true);
        d.e.inject(Inject::DataOutMismatch);
        let r = d.write_blocks(0, 40, &pattern(9, BLOCK as usize))?;
        d.e.negative(false);
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ABORTED_COMMAND) && r.resp.as_ref().is_some_and(|x| x.flag_d()), "DATA OUT mismatch")?;
        // ---- task management
        if o.tm {
            let (oc, r) = d.tm(0, tmf::QUERY_TASK, 99)?;
            want(oc == 0 && r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_COMPLETE), "QUERY TASK of an unknown task")?;
            let (oc, r) = d.tm(0, tmf::QUERY_TASK_SET, 0)?;
            want(oc == 0 && r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_COMPLETE), "QUERY TASK SET of an idle LU")?;
            let (oc, r) = d.tm(0x33, tmf::QUERY_TASK_SET, 0)?;
            want(oc == 0 && r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_INCORRECT_LUN), "task management on an unknown LUN")?;
            d.e.negative(true);
            let (oc, r) = d.tm(0, 0x03, 0)?;
            d.e.negative(false);
            want(oc == 0 && r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_FAILED), "undefined task management function")?;
            // a write held at its DATA OUT stage: QUERY TASK, ABORT TASK, QUERY TASK
            d.e.inject(Inject::HoldDataOut(true));
            let (slot, tag) = d.write_start(0, 50, &pattern(5, BLOCK as usize))?;
            d.e.wait(60_000_000);
            let (_, r) = d.tm(0, tmf::QUERY_TASK, tag)?;
            want(r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_SUCCEEDED), "QUERY TASK of a pending write")?;
            let (_, r) = d.tm(0, tmf::ABORT_TASK, tag)?;
            want(r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_COMPLETE), "ABORT TASK")?;
            d.clear_slot(slot);
            d.e.inject(Inject::HoldDataOut(false));
            d.e.wait(60_000_000);
            let (_, r) = d.tm(0, tmf::QUERY_TASK, tag)?;
            want(r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_COMPLETE), "QUERY TASK after ABORT TASK")?;
            // LU reset: unit attention on that LU only
            let (_, r) = d.tm(1, tmf::LU_RESET, 0)?;
            want(r.as_ref().is_some_and(|x| x.tm_service() == tmf::SR_COMPLETE), "LOGICAL UNIT RESET")?;
            first_command(d, 1)?;
            let r = d.tur(0)?;
            want(r.good(), "TUR on LU0 after the reset of LU1")?;
        }
    }
    // ---- RPMB (clause 12.4): key programming, counter, authenticated write / read and the failure results
    if !o.min && !o.rpmb_adv {
        use crate::rpmb::{self, req, res};
        let r = d.scsi(crate::dev::WLUN_RPMB, &scsi::request_sense(18), None, 18)?;
        want(r.good() && r.data.len() == 18 && r.data[2] & 0xf == sk::UNIT_ATTENTION, "REQUEST SENSE W-LUN C4 with UAC")?;
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = (o.seed as u8).wrapping_mul(7).wrapping_add(i as u8 * 3 + 1);
        }
        let mk = |typ: u16, nonce: u8| {
            let mut f = rpmb::frame();
            rpmb::set16(&mut f, rpmb::OFF_TYPE, typ);
            for (i, b) in f[rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16].iter_mut().enumerate() {
                *b = nonce.wrapping_add(i as u8);
            }
            f
        };
        let result = |f: &rpmb::Frame| rpmb::get16(f, rpmb::OFF_RESULT) & 0x7f;
        // before the key is programmed every result is 0007h
        let rsp = d.rpmb_call(&[mk(req::COUNTER, 1)], 1)?;
        want(result(&rsp[0]) == res::NO_KEY, "RPMB counter read before the key is programmed")?;
        let mut kf = mk(req::KEY, 2);
        kf[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].copy_from_slice(&key);
        let rsp = d.rpmb_call(&[kf], 1)?;
        want(rpmb::get16(&rsp[0], rpmb::OFF_TYPE) == 0x0100 && result(&rsp[0]) == res::OK, "RPMB key programming")?;
        let rsp = d.rpmb_call(&[mk(req::COUNTER, 3)], 1)?;
        want(result(&rsp[0]) == res::OK && rpmb::get32(&rsp[0], rpmb::OFF_COUNTER) == 0, "RPMB write counter read")?;
        let write = |addr: u16, counter: u32, fill: u8, good_mac: bool| {
            let mut f = mk(req::WRITE, 0);
            rpmb::set16(&mut f, rpmb::OFF_ADDR, addr);
            rpmb::set16(&mut f, rpmb::OFF_COUNT, 1);
            rpmb::set32(&mut f, rpmb::OFF_COUNTER, counter);
            f[rpmb::OFF_DATA..rpmb::OFF_DATA + 256].fill(fill);
            let mut m = rpmb::mac(&key, &[f]);
            if !good_mac {
                m[5] ^= 0x10;
            }
            f[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].copy_from_slice(&m);
            f
        };
        let fill = (o.seed as u8) | 0x11;
        let rsp = d.rpmb_call(&[write(3, 0, fill, true)], 1)?;
        want(result(&rsp[0]) == res::OK && rpmb::get32(&rsp[0], rpmb::OFF_COUNTER) == 1, "RPMB authenticated write")?;
        let mut rq = mk(req::READ, 9);
        rpmb::set16(&mut rq, rpmb::OFF_ADDR, 3);
        rpmb::set16(&mut rq, rpmb::OFF_COUNT, 1);
        let rsp = d.rpmb_call(&[rq], 1)?;
        want(result(&rsp[0]) == res::OK && rsp[0][rpmb::OFF_DATA..rpmb::OFF_DATA + 256].iter().all(|&b| b == fill), "RPMB authenticated read")?;
        let rsp = d.rpmb_call(&[write(4, 1, 0x77, false)], 1)?;
        want(result(&rsp[0]) == res::AUTH, "RPMB write with a wrong MAC")?;
        let rsp = d.rpmb_call(&[write(4, 0, 0x77, true)], 1)?;
        want(result(&rsp[0]) == res::COUNTER, "RPMB write with a stale write counter")?;
        let rsp = d.rpmb_call(&[write(16, 1, 0x77, true)], 1)?;
        want(result(&rsp[0]) == res::ADDRESS, "RPMB write beyond the region")?;
        let mut kf = mk(req::KEY, 2);
        kf[rpmb::OFF_MAC..rpmb::OFF_MAC + 32].copy_from_slice(&[9u8; 32]);
        let rsp = d.rpmb_call(&[kf], 1)?;
        want(result(&rsp[0]) == res::GENERAL, "second RPMB key programming")?;
        let rsp = d.rpmb_call(&[mk(req::COUNTER, 5)], 1)?;
        want(result(&rsp[0]) == res::OK && rpmb::get32(&rsp[0], rpmb::OFF_COUNTER) == 1, "RPMB write counter after the failed requests")?;
    }
    if !o.min && (o.rpmb_ext || o.rpmb_adv) {
        rpmb_ext(d, o, v40)?;
    }
    // ---- power modes
    if o.power && !o.min {
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(2, false, false), None, 0)?;
        want(r.good(), "START STOP UNIT to UFS-Sleep")?;
        let (c, v) = d.q_read_attr(ATTR_CURRENT_POWER_MODE)?;
        want(c == 0 && v == u64::from(pm::SLEEP), "bCurrentPowerMode in UFS-Sleep")?;
        if d.fault == crate::drv::DrvFault::CmdInSleep {
            let _ = d.read_blocks(0, 0, 1)?;
        }
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(5, false, false), None, 0)?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "START STOP UNIT with power condition 5")?;
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(1, true, false), None, 0)?;
        want(r.good(), "START STOP UNIT to Active")?;
        let (c, v) = d.q_read_attr(ATTR_CURRENT_POWER_MODE)?;
        want(c == 0 && v == u64::from(pm::ACTIVE), "bCurrentPowerMode in Active")?;
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(3, false, false), None, 0)?;
        want(r.good(), "START STOP UNIT to UFS-PowerDown")?;
        let (_, v) = d.q_read_attr(ATTR_CURRENT_POWER_MODE)?;
        want(v == u64::from(pm::POWERDOWN), "bCurrentPowerMode in UFS-PowerDown")?;
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(1, true, false), None, 0)?;
        want(r.good(), "START STOP UNIT back to Active")?;
    }
    // ---- interrupt aggregation: a threshold, then a timer
    if o.ia && o.irq {
        d.regular = true;
        d.set_ia(3, 0);
        for _ in 0..3 {
            let r = d.tur(0)?;
            want(r.good(), "TUR under interrupt aggregation (threshold)")?;
        }
        d.ia_service(1_000_000_000)?;
        d.set_ia(1, 0);
        d.regular_nop = true;
        let r = d.nop()?;
        want(r.ocs == 0, "NOP OUT as a Regular Command")?;
        d.e.wait(100_000_000);
        want(!d.e.irq(), "a NOP IN does not count towards interrupt aggregation")?;
        d.set_ia(8, 2);
        let r = d.tur(0)?;
        want(r.good(), "TUR under interrupt aggregation (timer)")?;
        d.ia_service(1_000_000_000)?;
        let r = d.tur(1)?;
        want(r.good(), "TUR under interrupt aggregation (timer 2)")?;
        d.ia_service(1_000_000_000)?;
        d.regular = false;
        d.w(crate::hci::reg::UTRIACR, 1 << 24);
    }
    // ---- auto-hibernate (UFSHCI 5.2.7): the idle timer, the wake up by a request and by a UIC command, register polling keeps the link up
    if o.ah8 && !o.min {
        d.set_ah8(200, 0);
        d.e.wait(400_000_000);
        let r = d.tur(0)?;
        want(r.good(), "TUR after the link went into auto-hibernate (200 us)")?;
        d.set_ah8(3, 3);
        d.e.wait(5_000_000_000);
        let (_, _) = d.uic_cmd(crate::hci::uic::DME_GET, 0x1500 << 16, 0, 0)?;
        for _ in 0..30 {
            // reading a register every 100 us keeps the idle timer from running out
            let _ = d.r(crate::hci::reg::HCS);
            d.e.wait(100_000_000);
        }
        let r = d.nop()?;
        want(r.ocs == 0, "NOP OUT with the idle timer of 3 ms")?;
        d.e.wait(4_000_000_000);
        let r = d.tur(1)?;
        want(r.good(), "TUR after the second auto-hibernate")?;
        d.set_ah8(0, 0);
        d.e.wait(5_000_000_000);
        let r = d.tur(0)?;
        want(r.good(), "TUR with auto-hibernate disabled")?;
    }
    // ---- multi-circular queue mode (UFSHCI 4.4, 5.9): two queue pairs, strict priority then round robin, MaxActiveCommand, a nullified UTRD, data
    if o.mcq && !o.min {
        mcq_steps(d, o)?;
    }
    // ---- resets
    if o.resets && !o.min {
        want(d.q_flag_op(qop::CLEAR_FLAG, 0x04)? == 0, "clear fBackgroundOpsEn")?;
        d.hw_reset(80_000);
        let r = d.tur(0)?;
        want(r.good(), "TUR after a RST_n glitch of 80 ns (no reset)")?;
        d.hw_reset(2_000_000);
        d.link_startup()?;
        first_command(d, 0)?;
        let r = d.nop()?;
        want(r.ocs == 0, "NOP after the reset")?;
        let (c, f) = d.q_read_flag(0x04)?.ok_or("no response")?;
        want(c == 0 && f, "fBackgroundOpsEn after the reset")?;
        let (c, v) = d.q_read_attr(ATTR_MAX_NUM_RTT)?;
        want(c == 0 && v == 3, "bMaxNumOfRTT is kept over a hardware reset")?;
        let r = d.inquiry(1)?;
        want(r.good(), "INQUIRY with a pending unit attention")?;
        first_command(d, 1)?;
        // the last step: UFS-DeepSleep, left by a hardware reset (the Device W-LUN has a unit attention after the reset)
        first_command(d, crate::dev::WLUN_DEVICE)?;
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(4, false, true), None, 0)?;
        want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "START STOP UNIT to UFS-DeepSleep with IMMED = 1")?;
        let r = d.scsi(crate::dev::WLUN_DEVICE, &scsi::start_stop(4, false, false), None, 0)?;
        want(r.good(), "START STOP UNIT to UFS-DeepSleep")?;
        d.hw_reset(2_000_000);
        d.link_startup()?;
        first_command(d, 0)?;
        let r = d.nop()?;
        want(r.ocs == 0, "NOP after leaving UFS-DeepSleep")?;
    }
    let _ = blocks_done;
    Ok(())
}

/// RPMB steps that run in both modes (as messages): Secure Write Protect Configuration Block (12.4.7.3.5 / 12.4.7.3.6 and the Advanced forms),
/// its effect on writes (12.4.3.1 e), the reset behaviour of the entry types (Table 12.4), RPMB Purge (12.4.7.3.7 / 12.4.7.3.8) and a request of the
/// other RPMB mode (12.4.1). In Advanced mode it also programs the key and does the authenticated data write / read.
fn rpmb_ext<E: HostEnv>(d: &mut Drv<E>, o: &Opts, v40: bool) -> Result<(), String> {
    use crate::rpmb::{self, req, res, wpt, Msg, SwpEntry};
    let adv = o.rpmb_adv;
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = (o.seed as u8).wrapping_mul(7).wrapping_add(i as u8 * 3 + 1);
    }
    let bs = if adv { rpmb::ADV_BLOCK } else { 256 };
    let nonce = |n: u8| -> [u8; 16] { std::array::from_fn(|i| n.wrapping_add(i as u8)) };
    let mk = |typ: u16, n: u8, counter: u32| {
        let mut m = Msg::new(typ);
        m.nonce = nonce(n);
        m.counter = counter;
        m
    };
    let r7 = |m: &Msg| m.result & 0x7f;
    if adv {
        // the first RPMB command of the Advanced device meets the unit attention of the W-LUN
        let r = d.scsi(crate::dev::WLUN_RPMB, &scsi::request_sense(18), None, 18)?;
        want(r.good(), "REQUEST SENSE W-LUN C4")?;
        let rsp = d.rpmb_msg(true, &key, &mk(req::COUNTER, 1, 0))?;
        want(r7(&rsp) == res::NO_KEY && rsp.typ == 0x0200, "Advanced RPMB counter read before the key is programmed")?;
        let mut k = mk(req::KEY, 2, 0);
        k.mac = key;
        let rsp = d.rpmb_msg(true, &key, &k)?;
        want(rsp.typ == 0x0100 && r7(&rsp) == res::OK, "Advanced RPMB key programming")?;
        let rsp = d.rpmb_msg(true, &key, &k)?;
        want(r7(&rsp) == res::GENERAL, "second Advanced RPMB key programming")?;
    }
    let rsp = d.rpmb_msg(adv, &key, &mk(req::COUNTER, 3, 0))?;
    want(r7(&rsp) == res::OK && rsp.nonce == nonce(3), "RPMB counter read")?;
    let mut counter = rsp.counter;
    let write = |addr: u16, counter: u32, fill: u8, bad_mac: bool| {
        let mut m = mk(req::WRITE, 4, counter);
        m.addr = addr;
        m.count = 1;
        m.data = vec![fill; bs];
        if bad_mac {
            m.mac[0] = 1;
        }
        m
    };
    if adv {
        let rsp = d.rpmb_msg(true, &key, &write(1, counter, 0x6d, false))?;
        want(r7(&rsp) == res::OK && rsp.counter == counter + 1 && rsp.nonce == nonce(4), "Advanced RPMB authenticated data write")?;
        counter += 1;
        let mut rq = mk(req::READ, 5, 0);
        rq.addr = 1;
        rq.count = 1;
        let rsp = d.rpmb_msg(true, &key, &rq)?;
        want(r7(&rsp) == res::OK && rsp.data.len() == rpmb::ADV_BLOCK && rsp.data.iter().all(|&b| b == 0x6d), "Advanced RPMB authenticated data read")?;
        rq.count = 2;
        rq.addr = 6;
        let rsp = d.rpmb_msg(true, &key, &rq)?;
        want(r7(&rsp) == res::OK && rsp.data.len() == 2 * rpmb::ADV_BLOCK, "Advanced RPMB read of two blocks")?;
        let rsp = d.rpmb_msg(true, &key, &write(2, counter, 0x11, true))?;
        want(r7(&rsp) == res::AUTH, "Advanced RPMB write with a wrong MAC")?;
        let rsp = d.rpmb_msg(true, &key, &write(2, counter + 1, 0x11, false))?;
        want(r7(&rsp) == res::COUNTER, "Advanced RPMB write with a stale write counter")?;
        let rsp = d.rpmb_msg(true, &key, &write(rpmb::ADV_BLOCKS, counter, 0x11, false))?;
        want(r7(&rsp) == res::ADDRESS, "Advanced RPMB write beyond the region")?;
        let mut w2 = write(rpmb::ADV_BLOCKS - 1, counter, 0x11, false);
        w2.count = 2;
        w2.data = vec![0x11; 2 * rpmb::ADV_BLOCK];
        let rsp = d.rpmb_msg(true, &key, &w2)?;
        want(r7(&rsp) == res::ADDRESS, "Advanced RPMB write across the end of the region")?;
        let rsp = d.rpmb_msg(true, &key, &mk(req::COUNTER, 6, 0))?;
        want(rsp.counter == counter, "Advanced RPMB write counter after the failed requests")?;
    }
    // ---- Secure Write Protect Configuration Block
    let swp_w = |lun: u8, ents: &[SwpEntry], counter: u32, len: Option<u8>| {
        let mut m = mk(req::SWP_WRITE, 7, counter);
        m.count = 1;
        m.data = rpmb::swp_block(lun, ents, bs);
        if let Some(l) = len {
            m.data[1] = l;
        }
        m
    };
    let swp_r = |lun: u8| {
        let mut m = mk(req::SWP_READ, 8, 0);
        m.count = 1;
        if adv {
            m.addr = u16::from(lun);
        } else {
            m.data = vec![lun];
        }
        m
    };
    let e = |t: u8, wpf: bool, lba: u64, n: u32| SwpEntry { wpt: t, wpf, lba, n };
    let rsp = d.rpmb_msg(adv, &key, &swp_r(0))?;
    want(r7(&rsp) == res::OK && rsp.data == rpmb::swp_block(0, &[], bs), "Secure Write Protect Configuration Block read of an unconfigured unit")?;
    let rsp = d.rpmb_msg(adv, &key, &swp_r(9))?;
    want(r7(&rsp) == res::SWP_PARAM, "Secure Write Protect Configuration Block read of an invalid LUN")?;
    let ents = [e(wpt::NV, true, 8, 4), e(wpt::P, true, 16, 4), e(wpt::NV_AWP, false, 32, 4)];
    let rsp = d.rpmb_msg(adv, &key, &swp_w(0, &ents, counter, None))?;
    want(r7(&rsp) == res::OK && rsp.counter == counter + 1, "Secure Write Protect Configuration Block write")?;
    counter += 1;
    let rsp = d.rpmb_msg(adv, &key, &swp_r(0))?;
    want(r7(&rsp) == res::OK && rsp.data == rpmb::swp_block(0, &ents, bs), "Secure Write Protect Configuration Block read back")?;
    // invalid parameters change nothing and do not count
    let bad: Vec<(&str, Msg)> = vec![
        ("an invalid LUN", swp_w(9, &ents[..1], counter, None)),
        ("a DATA LENGTH of 17", swp_w(1, &ents[..1], counter, Some(17))),
        ("an LBA beyond the unit", swp_w(1, &[e(wpt::NV, true, 64, 1)], counter, None)),
        ("an area beyond the unit", swp_w(1, &[e(wpt::NV, true, 60, 5)], counter, None)),
        ("overlapping entries", swp_w(1, &[e(wpt::NV, true, 4, 8), e(wpt::NV, false, 8, 8)], counter, None)),
        ("too many areas", swp_w(1, &[e(wpt::NV, true, 0, 2), e(wpt::NV, true, 4, 2)], counter, None)),
        ("a reserved write protect type", swp_w(1, &[e(3, true, 0, 2)], counter, None)),
    ];
    for (what, m) in bad {
        let rsp = d.rpmb_msg(adv, &key, &m)?;
        want(r7(&rsp) == res::SWP_PARAM && rsp.counter == counter, &format!("Secure Write Protect Configuration Block write with {what}"))?;
    }
    let rsp = d.rpmb_msg(adv, &key, &swp_w(1, &[e(wpt::NV, true, 0, 2)], counter + 1, None))?;
    want(r7(&rsp) == res::COUNTER, "Secure Write Protect Configuration Block write with a stale write counter")?;
    let mut sp = swp_w(1, &[e(wpt::NV, true, 0, 2)], counter, None);
    sp.mac[0] = 1;
    let rsp = d.rpmb_msg(adv, &key, &sp)?;
    want(r7(&rsp) == res::AUTH, "Secure Write Protect Configuration Block write with a wrong MAC")?;
    let rsp = d.rpmb_msg(adv, &key, &swp_r(1))?;
    want(r7(&rsp) == res::OK && rsp.data == rpmb::swp_block(1, &[], bs), "LU 1 is still unconfigured after the failed writes")?;
    // enforcement: a write inside a protected area (WPF = 1) fails with DATA PROTECT, one outside or inside a WPF = 0 area does not
    let blk = pattern(o.seed ^ 5, BLOCK as usize);
    let protect = |d: &mut Drv<E>, lun: u8, lba: u32| -> Result<bool, String> {
        let r = d.write_blocks(lun, lba, &blk)?;
        if r.good() {
            return Ok(false);
        }
        want(r.status() == Some(2) && r.sense_key() == Some(sk::DATA_PROTECT), &format!("WRITE LUN {lun} LBA {lba}: failed with something else than DATA PROTECT (status {:?}, key {:?}, ocs {})", r.status(), r.sense_key(), r.ocs))?;
        Ok(true)
    };
    want(protect(d, 0, 9)?, "WRITE inside a write protected area (NV, WPF 1)")?;
    want(!protect(d, 0, 6)? && !protect(d, 0, 12)?, "WRITE next to a write protected area")?;
    want(!protect(d, 0, 7)?, "WRITE just below a write protected area")?;
    want(protect(d, 0, 17)?, "WRITE inside a write protected area (P-type, WPF 1)")?;
    want(!protect(d, 0, 33)?, "WRITE inside an area with WPF 0 (NV-AWP)")?;
    want(!protect(d, 1, 9)?, "WRITE to another logical unit")?;
    let r = d.write_blocks(0, 6, &pattern(1, 3 * BLOCK as usize))?;
    want(r.status() == Some(2) && r.sense_key() == Some(sk::DATA_PROTECT), "WRITE of three blocks that reach into a protected area")?;
    let r = d.read_blocks(0, 9, 1)?;
    want(r.good(), "READ of a write protected area")?;
    // a hardware reset: P-type loses WPF, NV-AWP gains it, NV keeps it (Table 12.4)
    d.hw_reset(2_000_000);
    d.link_startup()?;
    first_command(d, 0)?;
    first_command(d, 1)?;
    first_command(d, crate::dev::WLUN_DEVICE)?;
    let r = d.scsi(crate::dev::WLUN_RPMB, &scsi::request_sense(18), None, 18)?;
    want(r.good(), "REQUEST SENSE W-LUN C4 after the reset")?;
    let rsp = d.rpmb_msg(adv, &key, &swp_r(0))?;
    let after = [e(wpt::NV, true, 8, 4), e(wpt::P, false, 16, 4), e(wpt::NV_AWP, true, 32, 4)];
    want(r7(&rsp) == res::OK && rsp.data == rpmb::swp_block(0, &after, bs), "Secure Write Protect Configuration Block after the hardware reset")?;
    want(protect(d, 0, 9)?, "NV entry keeps WPF over the reset")?;
    want(!protect(d, 0, 17)?, "P-type entry has WPF 0 after the reset")?;
    want(protect(d, 0, 33)?, "NV-AWP entry has WPF 1 after the reset")?;
    // remove the entries again (DATA LENGTH 0), then the unit is writable
    let rsp = d.rpmb_msg(adv, &key, &swp_w(0, &[], counter, None))?;
    want(r7(&rsp) == res::OK && rsp.counter == counter + 1, "Secure Write Protect Configuration Block write without entries")?;
    counter += 1;
    want(!protect(d, 0, 9)? && !protect(d, 0, 33)?, "WRITE after the entries were removed")?;
    // an entry covering a whole unit (NUMBER OF LOGICAL BLOCKS 0)
    let rsp = d.rpmb_msg(adv, &key, &swp_w(1, &[e(wpt::NV, true, 0, 0)], counter, None))?;
    want(r7(&rsp) == res::OK, "Secure Write Protect Configuration Block write of a whole unit")?;
    counter += 1;
    want(protect(d, 1, 40)?, "WRITE to a unit protected as a whole")?;
    let rsp = d.rpmb_msg(adv, &key, &swp_w(1, &[], counter, None))?;
    want(r7(&rsp) == res::OK, "Secure Write Protect Configuration Block write removing the whole unit entry")?;
    counter += 1;
    if !v40 {
        // RPMB Purge and Advanced RPMB (the EHS) are new in UFS 4.0 (Annex E.1.1)
        return Ok(());
    }
    // ---- RPMB Purge
    let rsp = d.rpmb_msg(adv, &key, &mk(req::PURGE_STATUS, 10, 0))?;
    want(r7(&rsp) == res::OK && rsp.data[0] == 0 && rsp.data[1] <= 0x0b, "RPMB Purge Status Read before a purge")?;
    let mut pb = mk(req::PURGE, 11, counter + 1);
    pb.mac[0] = 0;
    let rsp = d.rpmb_msg(adv, &key, &pb)?;
    want(r7(&rsp) == res::COUNTER, "RPMB Purge Enable with a stale write counter")?;
    let mut pb = mk(req::PURGE, 11, counter);
    pb.mac[0] = 1;
    let rsp = d.rpmb_msg(adv, &key, &pb)?;
    want(r7(&rsp) == res::AUTH, "RPMB Purge Enable with a wrong MAC")?;
    let rsp = d.rpmb_msg(adv, &key, &mk(req::PURGE, 11, counter))?;
    want(r7(&rsp) == res::OK && rsp.typ == 0x0800 && rsp.counter == counter + 1, "RPMB Purge Enable")?;
    counter += 1;
    let rsp = d.rpmb_msg(adv, &key, &mk(req::PURGE_STATUS, 12, 0))?;
    want(r7(&rsp) == res::OK && rsp.data[0] == 1, "RPMB Purge Status Read: in progress")?;
    let rsp = d.rpmb_msg(adv, &key, &write(3, counter, 0x22, false))?;
    want(r7(&rsp) == res::PURGING && rsp.counter == counter, "authenticated data write while a purge is in progress")?;
    let mut rq = mk(req::READ, 13, 0);
    rq.addr = 1;
    rq.count = 1;
    let rsp = d.rpmb_msg(adv, &key, &rq)?;
    want(r7(&rsp) == res::PURGING, "authenticated data read while a purge is in progress")?;
    d.e.wait(rpmb::PURGE_PS + 500_000_000);
    let rsp = d.rpmb_msg(adv, &key, &mk(req::PURGE_STATUS, 14, 0))?;
    want(r7(&rsp) == res::OK && rsp.data[0] == 2, "RPMB Purge Status Read: completed")?;
    let rsp = d.rpmb_msg(adv, &key, &mk(req::PURGE_STATUS, 15, 0))?;
    want(r7(&rsp) == res::OK && rsp.data[0] == 0, "RPMB Purge Status Read: back to not initiated")?;
    let rsp = d.rpmb_msg(adv, &key, &write(3, counter, 0x22, false))?;
    want(r7(&rsp) == res::OK && rsp.counter == counter + 1, "authenticated data write after the purge")?;
    // ---- a request of the other mode: ILLEGAL REQUEST
    let r = if adv {
        d.rpmb_out(&[rpmb::frame()])?
    } else {
        let mut m = Msg::new(req::COUNTER);
        m.nonce = nonce(20);
        d.ehs = Some(rpmb::adv_ehs(&m));
        d.scsi(crate::dev::WLUN_RPMB, &scsi::security(scsi::op::SECURITY_IN, 0), None, 0)?
    };
    want(r.status() == Some(2) && r.sense_key() == Some(sk::ILLEGAL_REQUEST), "RPMB request of the other mode")?;
    Ok(())
}

fn mcq_steps<E: HostEnv>(d: &mut Drv<E>, o: &Opts) -> Result<(), String> {
    use crate::drv::SQ_BASE;
    let _ = o;
    let tur = |d: &mut Drv<E>, lun: u8| {
        let tag = d.next_tag();
        Upiu::command(tag, lun, false, false, 0, &scsi::tur())
    };
    let tag_of = |e: &[u32; 8]| (e[5] & 0xff) as u8;
    // strict priority: SQ 0 has priority 3, SQ 1 priority 0: SQ 1 is served first; each queue has its own completion queue
    d.w(crate::hci::reg::UTRLRSR, 0);
    d.mcq_setup(7, 1, [3, 0], [0, 1])?;
    let mut tags = [[0u8; 2]; 2];
    for (sq, lun) in [(0usize, 0u8), (1, 1)] {
        for k in 0..2 {
            let u = tur(d, lun);
            tags[sq][k] = u.tag;
            d.mcq_enqueue(sq, &u, 0, 0, None);
        }
    }
    d.mcq_ring(0);
    d.mcq_ring(1);
    let c0 = d.mcq_reap(0, 2)?;
    let c1 = d.mcq_reap(1, 2)?;
    for (k, e) in c0.iter().enumerate() {
        want(e[0] & 0x1f == 0 && e[4] & 0xff == 0 && tag_of(e) == tags[0][k], "completion queue entry of submission queue 0")?;
    }
    for (k, e) in c1.iter().enumerate() {
        want(e[0] & 0x1f == 1 && e[4] & 0xff == 0 && tag_of(e) == tags[1][k] && e[5] >> 8 & 0xff == 1, "completion queue entry of submission queue 1")?;
    }
    // round robin, both submission queues mapped onto completion queue 0 (N:1)
    d.mcq_teardown()?;
    d.mcq_setup(7, 0, [0, 0], [0, 0])?;
    let mut order = Vec::new();
    for (sq, lun) in [(0usize, 0u8), (1, 1)] {
        for _ in 0..2 {
            let u = tur(d, lun);
            order.push((sq, u.tag));
            d.mcq_enqueue(sq, &u, 0, 0, None);
        }
    }
    d.mcq_ring(0);
    d.mcq_ring(1);
    let all = d.mcq_reap(0, 4)?;
    want(all.iter().all(|e| e[4] & 0xff == 0), "round robin: every command completed with OCS 0")?;
    let mut got: Vec<u32> = all.iter().map(|e| e[0] & 0x1f).collect();
    got.sort_unstable();
    want(got == [0, 0, 1, 1], "round robin: two entries from each submission queue in the shared completion queue")?;
    // MaxActiveCommand 0 (one command at a time), a nullified UTRD, and a write / read with data through the queues
    d.mcq_teardown()?;
    d.mcq_setup(0, 0, [0, 0], [0, 1])?;
    let n = 7usize;
    for k in 0..n {
        let u = tur(d, (k % 2) as u8);
        d.mcq_enqueue(0, &u, 0, 0, None);
    }
    d.mcq_ring(0);
    let e = d.mcq_reap(0, n)?;
    want(e.iter().all(|x| x[4] & 0xff == 0), "seven commands through a queue of eight slots with MaxActiveCommand 0")?;
    let u = tur(d, 0);
    let slot = d.mcq_enqueue(1, &u, 0, 0, None);
    let w0 = d.e.mr32(SQ_BASE + 0x1000 + u64::from(d.mq_tail[1]).wrapping_sub(32) % 256);
    d.e.mw(SQ_BASE + 0x1000 + (u64::from(d.mq_tail[1]) + 256 - 32) % 256, &(w0 & 0x0fff_ffff | 0xf000_0000).to_le_bytes());
    let _ = slot;
    d.mcq_ring(1);
    let e = d.mcq_reap(1, 1)?;
    want(e[0][4] & 0xff == u32::from(crate::hci::ocs::ABORTED) && e[0][0] & 0x1f == 1, "a nullified UTRD completes with OCS ABORTED")?;
    let data = pattern(o.seed ^ 91, 2 * BLOCK as usize);
    let tag = d.next_tag();
    let wr = Upiu::command(tag, 0, false, true, 2 * BLOCK, &scsi::write10(3, 2));
    let wslot = d.mcq_enqueue(0, &wr, 1, 2 * BLOCK, Some(&data));
    d.mcq_ring(0);
    let e = d.mcq_reap(0, 1)?;
    let (resp, _) = d.mcq_result(wslot, 0);
    want(e[0][4] & 0xff == 0 && resp.as_ref().is_some_and(|r| r.status() == 0), "WRITE (10) through a submission queue")?;
    let tag = d.next_tag();
    let rd = Upiu::command(tag, 0, true, false, 2 * BLOCK, &scsi::read10(3, 2));
    let rslot = d.mcq_enqueue(0, &rd, 2, 2 * BLOCK, None);
    d.mcq_ring(0);
    let e = d.mcq_reap(0, 1)?;
    let (resp, got) = d.mcq_result(rslot, 2 * BLOCK as usize);
    want(e[0][4] & 0xff == 0 && resp.as_ref().is_some_and(|r| r.status() == 0) && got == data, "READ (10) through a submission queue returns the data written")?;
    d.mcq_teardown()?;
    // back to the legacy mode
    d.setup_lists();
    let r = d.tur(0)?;
    want(r.good(), "TUR in legacy single doorbell mode after the queues")?;
    if d.fault == crate::drv::DrvFault::McqQtBusy {
        d.regular = false;
        let slot = d.free_slot().ok_or("no free slot")?;
        let tag = d.next_tag();
        d.build(slot, &Upiu::nop_out(tag), 0, 0, true);
        d.w(crate::hci::reg::UTRLDBR, 1 << slot);
        d.w(crate::hci::reg::CONFIG, 1);
        d.e.wait(1_000_000_000);
        d.w(crate::hci::reg::CONFIG, 0);
    }
    Ok(())
}
