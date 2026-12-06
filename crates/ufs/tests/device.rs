// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device model answer by answer: what every command, query, task management function and power condition returns, as matrices pinned in
//! `tests/golden/device.txt` (`UFS_WRITE_GOLDEN=1` regenerates it). Each row names the clause that defines the answer: INQUIRY / READ CAPACITY /
//! REPORT LUNS / MODE SENSE / REQUEST SENSE data (JESD220 11.3), unit attention (10.8.9, Table 10.67), well known logical units (10.8.4, Table 10.64),
//! START STOP UNIT power conditions (7.4.1, Tables 7.4 - 7.6), task management (10.7.6.1, Tables 10.28, 10.32), query (10.7.8, Tables 10.34 - 10.48,
//! 14.1 - 14.28). A row of the matrix reads: the request, then the status / sense key / ASC / flags of the RESPONSE UPIU, then the data.
use ufs::desc::*;
use ufs::dev::{DevCfg, WLUN_BOOT, WLUN_DEVICE, WLUN_REPORT, WLUN_RPMB};
use ufs::drv::{CmdResult, Drv, HostEnv};
use ufs::scsi::{self, op};
use ufs::sys::Sys;
use ufs::upiu::{qf, qop, tmf, Upiu};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn fresh() -> Drv<Sys> {
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    d.full_init().unwrap();
    d
}

/// status / sense key / ASC / Flags.O Flags.U / residual / data
fn row(r: &CmdResult) -> String {
    let resp = r.resp.as_ref();
    let (st, key, asc) = match resp {
        Some(x) => {
            let s = x.sense().map(|(_, s)| (s[2] & 0xf, s[12], s[13]));
            (x.status(), s.map_or("-".to_string(), |s| format!("{:x}/{:02x}{:02x}", s.0, s.1, s.2)), 0)
        }
        None => (0xee, "-".to_string(), 0),
    };
    let _ = asc;
    let (o, u, res) = resp.map_or((false, false, 0), |x| (x.flag_o(), x.flag_u(), x.residual()));
    let data = if r.data.len() <= 24 { hex(&r.data) } else { format!("{}.. len {} sha {}", hex(&r.data[..24]), r.data.len(), hex(&ufs::sha::sha256(&r.data)[..4])) };
    format!("ocs {} status {st:02x} sense {key} O{} U{} resid {res} data {data}", r.ocs, u8::from(o), u8::from(u))
}

fn cmds() -> Vec<(String, u8, Vec<u8>, u32)> {
    let mut v: Vec<(String, u8, Vec<u8>, u32)> = Vec::new();
    for lun in [0u8, 1, WLUN_REPORT, WLUN_DEVICE, WLUN_BOOT, WLUN_RPMB, 0x33] {
        for alloc in [0u8, 5, 36, 255] {
            v.push((format!("INQUIRY lun {lun:02x} alloc {alloc}"), lun, scsi::inquiry(alloc).to_vec(), u32::from(alloc)));
        }
        v.push((format!("TEST UNIT READY lun {lun:02x}"), lun, scsi::tur().to_vec(), 0));
        v.push((format!("REQUEST SENSE lun {lun:02x} alloc 18"), lun, scsi::request_sense(18).to_vec(), 18));
        v.push((format!("REQUEST SENSE lun {lun:02x} alloc 8"), lun, scsi::request_sense(8).to_vec(), 8));
        for sel in 0..4u8 {
            v.push((format!("REPORT LUNS lun {lun:02x} select {sel} alloc 256"), lun, scsi::report_luns(sel, 256).to_vec(), 256));
        }
        v.push((format!("REPORT LUNS lun {lun:02x} select 2 alloc 12"), lun, scsi::report_luns(2, 12).to_vec(), 12));
        v.push((format!("READ CAPACITY (10) lun {lun:02x}"), lun, scsi::read_capacity10().to_vec(), 8));
        let mut rc16 = [0u8; 16];
        rc16[0] = op::READ_CAPACITY16;
        rc16[1] = 0x10;
        rc16[10..14].copy_from_slice(&32u32.to_be_bytes());
        v.push((format!("READ CAPACITY (16) lun {lun:02x}"), lun, rc16.to_vec(), 32));
        rc16[10..14].copy_from_slice(&12u32.to_be_bytes());
        v.push((format!("READ CAPACITY (16) lun {lun:02x} alloc 12"), lun, rc16.to_vec(), 12));
        v.push((format!("MODE SENSE (10) lun {lun:02x}"), lun, vec![op::MODE_SENSE10, 0, 0x3f, 0, 0, 0, 0, 0, 8, 0], 8));
        for o in [op::SEND_DIAGNOSTIC, op::VERIFY10, op::PREFETCH10, op::SYNC_CACHE10, op::FORMAT_UNIT, op::WRITE_BUFFER, op::UNMAP, op::MODE_SELECT10] {
            let mut c = vec![0u8; ufs::scsi::cdb_len(o)];
            c[0] = o;
            v.push((format!("opcode {o:02x} lun {lun:02x}"), lun, c, 0));
        }
        let mut c = vec![0u8; 10];
        c[0] = op::READ_BUFFER;
        c[8] = 4;
        v.push((format!("READ BUFFER lun {lun:02x}"), lun, c, 4));
        v.push((format!("READ (10) lun {lun:02x} lba 0 x1"), lun, scsi::read10(0, 1).to_vec(), 4096));
        v.push((format!("unsupported opcode e0 lun {lun:02x}"), lun, vec![0xe0, 0, 0, 0, 0, 0], 0));
    }
    // READ / WRITE decode and range (LU 0 has 256 blocks, LU 1 has 64)
    for (lun, cap) in [(0u8, 256u32), (1, 64)] {
        for (name, lba, n) in [("start", 0u32, 1u16), ("last", cap - 1, 1), ("end+1", cap, 1), ("across", cap - 1, 2), ("zero", 5, 0)] {
            v.push((format!("READ (10) lun {lun} {name}"), lun, scsi::read10(lba, n).to_vec(), u32::from(n) * 4096));
        }
        for g in [0u8, 0x0f, 0x10, 0x1f, 0x20] {
            let mut c = scsi::read10(3, 1);
            c[6] = g;
            v.push((format!("READ (10) lun {lun} group {g:02x}"), lun, c.to_vec(), 4096));
        }
        v.push((format!("READ (16) lun {lun} last"), lun, scsi::read16(u64::from(cap - 1), 1).to_vec(), 4096));
        v.push((format!("READ (16) lun {lun} end+1"), lun, scsi::read16(u64::from(cap), 1).to_vec(), 4096));
        v.push((format!("READ (16) lun {lun} huge"), lun, scsi::read16(0, 0x1_0000).to_vec(), 4096));
        let mut c6 = [op::READ6, 0x1f, 0, 3, 2, 0];
        v.push((format!("READ (6) lun {lun} lba 3 x2"), lun, c6.to_vec(), 8192));
        c6[3] = 0;
        c6[4] = 0;
        v.push((format!("READ (6) lun {lun} lba 0 x0 (256)"), lun, c6.to_vec(), 4096));
        // EDTL against the data: underflow / overflow
        v.push((format!("READ (10) lun {lun} edtl 8192 for 1 block"), lun, scsi::read10(2, 1).to_vec(), 8192));
        v.push((format!("READ (10) lun {lun} edtl 4096 for 2 blocks"), lun, scsi::read10(2, 2).to_vec(), 4096));
    }
    v
}

/// The answer of every command to a device whose unit attentions were consumed (`ua`) or are still pending (`!ua`).
#[test]
fn command_matrix() {
    let mut s = String::new();
    for ua in [true, false] {
        for (name, lun, cdb, alloc) in cmds() {
            let mut d = fresh();
            if ua {
                for l in [0u8, 1, WLUN_REPORT, WLUN_DEVICE, WLUN_BOOT, WLUN_RPMB] {
                    let _ = d.tur(l);
                    d.e.negative(false);
                }
            }
            let r = d.scsi(lun, &cdb, None, alloc).unwrap();
            // a READ with Flags.R only when data comes back; the residual rules are judged by the checker as well
            s.push_str(&format!("[{}] {name}: {}\n", if ua { "ua consumed" } else { "ua pending" }, row(&r)));
        }
    }
    check("command", &s);
}

/// REQUEST SENSE twice, TEST UNIT READY twice: the first command after a reset meets the unit attention, once.
#[test]
fn unit_attention_is_reported_once_per_unit() {
    let mut s = String::new();
    let mut d = fresh();
    for lun in [0u8, 1, WLUN_REPORT, WLUN_DEVICE, WLUN_BOOT, WLUN_RPMB] {
        for _ in 0..3 {
            s.push_str(&format!("TUR lun {lun:02x}: {}\n", row(&d.tur(lun).unwrap())));
        }
        s.push_str(&format!("REQUEST SENSE lun {lun:02x}: {}\n", row(&d.scsi(lun, &scsi::request_sense(18), None, 18).unwrap())));
    }
    let mut d = fresh();
    for lun in [0u8, WLUN_DEVICE, WLUN_RPMB] {
        s.push_str(&format!("REQUEST SENSE first lun {lun:02x}: {}\n", row(&d.scsi(lun, &scsi::request_sense(18), None, 18).unwrap())));
        s.push_str(&format!("REQUEST SENSE again lun {lun:02x}: {}\n", row(&d.scsi(lun, &scsi::request_sense(18), None, 18).unwrap())));
        s.push_str(&format!("TUR after lun {lun:02x}: {}\n", row(&d.tur(lun).unwrap())));
    }
    check("unit attention", &s);
}

/// START STOP UNIT to the Device W-LUN from every power mode with every power condition, with and without IMMED (7.4.1 Tables 7.4 - 7.6), then what the
/// other logical units and the attribute say.
#[test]
fn power_condition_matrix() {
    let mut s = String::new();
    let prep = |d: &mut Drv<Sys>, mode: u8| {
        for l in [0u8, 1, WLUN_DEVICE] {
            let _ = d.tur(l);
        }
        match mode {
            1 => assert!(d.scsi(WLUN_DEVICE, &scsi::start_stop(2, false, false), None, 0).unwrap().good()),
            2 => assert!(d.scsi(WLUN_DEVICE, &scsi::start_stop(3, false, false), None, 0).unwrap().good()),
            _ => {}
        }
    };
    for mode in 0..3u8 {
        for pc in 0..8u8 {
            for immed in [false, true] {
                let mut d = fresh();
                prep(&mut d, mode);
                let before = d.q_read_attr(ATTR_CURRENT_POWER_MODE).unwrap().1;
                let r = d.scsi(WLUN_DEVICE, &scsi::start_stop(pc, true, immed), None, 0).unwrap();
                let during = d.q_read_attr(ATTR_CURRENT_POWER_MODE).ok();
                d.e.idle(500_000_000);
                let after = d.q_read_attr(ATTR_CURRENT_POWER_MODE).ok();
                s.push_str(&format!("mode {before:02x} pc {pc} immed {}: {} during {during:x?} after {after:x?}\n", u8::from(immed), row(&r)));
                // the other units: commands fail in Sleep / PowerDown (Table 7.4) except REQUEST SENSE; in DeepSleep nothing answers
                let a = d.scsi(0, &scsi::tur(), None, 0).map(|x| row(&x)).unwrap_or("no answer".into());
                let b = d.scsi(0, &scsi::request_sense(18), None, 18).map(|x| row(&x)).unwrap_or("no answer".into());
                let c = d.scsi(WLUN_DEVICE, &scsi::tur(), None, 0).map(|x| row(&x)).unwrap_or("no answer".into());
                s.push_str(&format!("   then TUR lu0 {a} | REQUEST SENSE lu0 {b} | TUR d0 {c}\n"));
            }
        }
    }
    // START STOP UNIT to the other units is a start / stop of the unit
    let mut d = fresh();
    for lun in [0u8, 1, WLUN_REPORT, WLUN_BOOT, WLUN_RPMB] {
        let _ = d.tur(lun);
        s.push_str(&format!("SSU pc 3 lun {lun:02x}: {}\n", row(&d.scsi(lun, &scsi::start_stop(3, true, false), None, 0).unwrap())));
    }
    check("power", &s);
}

/// Task management: every function against every kind of logical unit (Table 10.28 functions, Table 10.32 service responses).
#[test]
fn task_management_matrix() {
    let mut s = String::new();
    for f in [0x01u8, 0x02, 0x03, 0x04, 0x08, 0x10, 0x80, 0x81, 0xff] {
        for lun in [0u8, 1, 2, WLUN_REPORT, WLUN_DEVICE, WLUN_BOOT, WLUN_RPMB, 0x33] {
            let mut d = fresh();
            for l in [0u8, 1] {
                let _ = d.tur(l);
            }
            d.e.negative(true);
            let (oc, r) = d.tm(lun, f, 0x55).unwrap();
            d.e.negative(false);
            let after = d.tur(lun).map(|x| row(&x)).unwrap_or_default();
            s.push_str(&format!("function {f:02x} lun {lun:02x}: ocs {oc} service {:?} | then TUR {after}\n", r.map(|x| x.tm_service())));
        }
    }
    check("task management", &s);
}

/// Query: flags, attributes and descriptors, every operation against every IDN, index and selector value of interest (Tables 14.25 - 14.28, 14.1 - 14.18).
#[test]
fn query_matrix() {
    let mut s = String::new();
    for idn in (0u8..=0x14).chain([0x2a, 0x2b, 0xff]) {
        for (name, opc) in [("read", qop::READ_FLAG), ("set", qop::SET_FLAG), ("clear", qop::CLEAR_FLAG), ("toggle", qop::TOGGLE_FLAG)] {
            for (idx, sel) in [(0u8, 0u8), (1, 0), (0, 1)] {
                let mut d = fresh();
                let f = if opc == qop::READ_FLAG { qf::READ } else { qf::WRITE };
                let r = d.query_upiu(Upiu::query_req(0, f, opc, idn, idx, sel)).unwrap();
                let x = r.resp.unwrap();
                let again = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_FLAG, idn, 0, 0)).unwrap().resp.unwrap();
                let twice = d.query_upiu(Upiu::query_req(0, f, opc, idn, idx, sel)).unwrap().resp.unwrap();
                s.push_str(&format!("flag {idn:02x} {name} idx {idx} sel {sel}: {:02x} value {} | read {:02x} {} | again {:02x}\n", x.q_resp(), x.tsf[11], again.q_resp(), again.tsf[11], twice.q_resp()));
            }
        }
    }
    for idn in (0u8..=0x14).chain([0x2a, 0x2b, 0xff]) {
        for v in [0u64, 1, 2, 3, 4, 5, 0x0f, 0x10, 0x20, 0x21, 0xff] {
            let mut d = fresh();
            let (c0, v0) = d.q_read_attr(idn).unwrap();
            let w = d.q_write_attr(idn, v).unwrap();
            let (c1, v1) = d.q_read_attr(idn).unwrap();
            let w2 = d.q_write_attr(idn, v ^ 1).unwrap();
            s.push_str(&format!("attr {idn:02x} write {v:#x}: read {c0:02x} {v0:#x} | write {w:02x} | read {c1:02x} {v1:#x} | rewrite {w2:02x}\n"));
        }
        for (idx, sel) in [(1u8, 0u8), (0, 1)] {
            let mut d = fresh();
            let r = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_ATTR, idn, idx, sel)).unwrap().resp.unwrap();
            s.push_str(&format!("attr {idn:02x} read idx {idx} sel {sel}: {:02x}\n", r.q_resp()));
        }
    }
    for idn in (0u8..=0x0c).chain([0x3c, 0xf0, 0xff]) {
        for idx in [0u8, 1, 2, 3, 4, 5, 77, 0xc4] {
            for len in [0u16, 1, 2, 4, 0x2d, 0x57, 0x58, 0x59, 0x62, 0xe6, 0xe7, 0xff, 0xffff] {
                let mut d = fresh();
                let (c, data) = d.q_read_desc(idn, idx, len).unwrap();
                s.push_str(&format!("descriptor {idn:02x} idx {idx} len {len:#x}: {c:02x} {} {}\n", data.len(), if data.is_empty() { String::new() } else { hex(&data[..data.len().min(0x59)]) }));
            }
        }
        // write descriptor
        for (idx, sel, len) in [(0u8, 0u8, 0usize), (0, 0, 0xe6), (3, 0, 0xe6), (4, 0, 0xe6), (0, 1, 0xe6), (0, 0, 0xe5)] {
            let mut d = fresh();
            let mut u = Upiu::query_req(0, qf::WRITE, qop::WRITE_DESC, idn, idx, sel);
            u.set_q_length(len as u16);
            u.dsl = len as u16;
            u.data = vec![0x5a; len];
            let r = d.query_upiu(u).unwrap().resp.unwrap();
            let (c2, back) = d.q_read_desc(idn, idx, 0xe6).unwrap();
            s.push_str(&format!("write descriptor {idn:02x} idx {idx} sel {sel} len {len:#x}: {:02x} | read back {c2:02x} {}\n", r.q_resp(), hex(&back[..back.len().min(4)])));
        }
    }
    // the configuration lock: bConfigDescrLock = 1 refuses the write (Table 14.28), a second lock is refused
    let mut d = fresh();
    let mut u = Upiu::query_req(0, qf::WRITE, qop::WRITE_DESC, didn::CONFIG, 0, 0);
    u.set_q_length(0xe6);
    u.dsl = 0xe6;
    u.data = vec![0x33; 0xe6];
    s.push_str(&format!("config write {:02x}\n", d.query_upiu(u.clone()).unwrap().resp.unwrap().q_resp()));
    s.push_str(&format!("lock {:02x}\n", d.q_write_attr(ATTR_CONFIG_LOCK, 1).unwrap()));
    s.push_str(&format!("config write locked {:02x}\n", d.query_upiu(u).unwrap().resp.unwrap().q_resp()));
    s.push_str(&format!("lock again {:02x}\n", d.q_write_attr(ATTR_CONFIG_LOCK, 1).unwrap()));
    s.push_str(&format!("rtt with a write pending {:02x}\n", d.q_write_attr(ATTR_MAX_NUM_RTT, 1).unwrap()));
    check("query", &s);
}

fn check(name: &str, s: &str) {
    let path = format!("{}/tests/golden/device-{}.txt", env!("CARGO_MANIFEST_DIR"), name.replace(' ', "-"));
    if std::env::var_os("UFS_WRITE_GOLDEN").is_some() {
        std::fs::write(&path, s).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (UFS_WRITE_GOLDEN=1 regenerates it)"));
    if want != s {
        let (a, b): (Vec<&str>, Vec<&str>) = (want.lines().collect(), s.lines().collect());
        let at = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        panic!("{name}: first difference at line {}:\nwant {:?}\ngot  {:?}", at + 1, a.get(at), b.get(at));
    }
}

// ---- bit flip fuzz of the link monitor: every UPIU of a correct transcript, every bit of its first 64 bytes flipped in turn; the monitor must report
// something unless the bit is a field the specification leaves free (a Task Tag can be any value, data is data). The bits that are not reported are
// pinned per command in `tests/golden/device-flips.txt`.
use ufs::chk::{ChkCfg, LinkChk};
use ufs::dev::Device;

/// The UPIUs of one command on a device whose unit attentions are consumed (`ua`): (to device, time, bytes).
fn transcript(lun: u8, cdb: &[u8], alloc: u32, ua: bool, write: bool) -> Vec<(bool, u64, Vec<u8>)> {
    let mut dev = Device::new(DevCfg::default());
    let mut tr: Vec<(bool, u64, Vec<u8>)> = Vec::new();
    let mut t = 10_000_000_000u64;
    let mut tag = 1u8;
    let mut send = |dev: &mut Device, tr: &mut Vec<(bool, u64, Vec<u8>)>, t: &mut u64, u: Upiu, keep: bool| {
        let b = u.to_bytes();
        if keep {
            tr.push((true, *t, b.clone()));
        }
        dev.rx(*t, &b);
        let mut got = Vec::new();
        for _ in 0..2000 {
            *t += 1_000_000;
            for (rt, ob) in dev.poll(*t) {
                if keep {
                    tr.push((false, rt, ob.clone()));
                }
                got.push(ob);
            }
            if got.iter().any(|b| matches!(b[0] & 0x3f, 0x21 | 0x36 | 0x24 | 0x3f)) {
                break;
            }
        }
        got
    };
    if ua {
        for l in [0u8, 1, WLUN_REPORT, WLUN_DEVICE, WLUN_BOOT, WLUN_RPMB] {
            let _ = send(&mut dev, &mut tr, &mut t, Upiu::command(tag, l, false, false, 0, &scsi::tur()), false);
            tag += 1;
        }
    }
    let wr = write && (cdb[0] == op::WRITE10 || cdb[0] == op::WRITE16 || cdb[0] == op::WRITE6);
    let cmd = Upiu::command(tag, lun, !wr && alloc > 0, wr, alloc, cdb);
    let got = send(&mut dev, &mut tr, &mut t, cmd.clone(), true);
    if wr {
        if let Some(rtt) = got.iter().find(|b| b[0] & 0x3f == 0x31) {
            let r = Upiu::parse(rtt).unwrap();
            let d = Upiu::data_out(tag, lun, r.buf_offset(), &vec![0x5a; r.xfer_count() as usize]);
            let _ = send(&mut dev, &mut tr, &mut t, d, true);
        }
    }
    tr
}

#[test]
fn bit_flips_of_a_correct_transcript() {
    let mut s = String::new();
    let mut undetected_total = 0usize;
    for (name, lun, cdb, alloc) in cmds() {
        for ua in [true, false] {
            let tr = transcript(lun, &cdb, alloc, ua, false);
            if tr.is_empty() {
                continue;
            }
            for (k, (to_dev, t, b)) in tr.iter().enumerate() {
                let mut mask = vec![0u8; b.len().min(64)];
                for byte in 0..mask.len() {
                    for bit in 0..8 {
                        let mut c = LinkChk::new(ChkCfg::default());
                        for (j, (td, tt, bb)) in tr.iter().enumerate() {
                            if j == k {
                                let mut f = bb.clone();
                                f[byte] ^= 1 << bit;
                                c.upiu(*tt, *td, &f);
                            } else {
                                c.upiu(*tt, *td, bb);
                            }
                        }
                        c.tick(tr.last().unwrap().1 + 200_000_000);
                        if c.rules().is_empty() {
                            mask[byte] |= 1 << bit;
                            undetected_total += 1;
                        }
                    }
                }
                let _ = (t, to_dev);
                s.push_str(&format!("{name} [{}] upiu {k} {}: {}\n", if ua { "ua consumed" } else { "ua pending" }, if *to_dev { "to device" } else { "to host" }, hex(&mask)));
            }
        }
    }
    let _ = undetected_total;
    check("flips", &s);
}
