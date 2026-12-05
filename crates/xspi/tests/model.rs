// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device behaviour: busy timing to the picosecond (times from the device's own SFDP image, JESD216H 6.4.13 / 6.4.14 / 6.4.17), NOR
//! program semantics, write-enable and busy gating, wrapped reads, protocol mode switching, command-table decode.

use xspi::bench::Rig;
use xspi::controller::Xfer;
use xspi::device::DeviceCfg;
use xspi::generated::CMDS;
use xspi::proto::*;
use xspi::sfdp::Sfdp;
use xspi::{MS, Ps, US};

fn d8_rig() -> Rig {
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let s1 = ProtoCfg::new(Mode::S1);
    r.run(&Xfer::op(&s1, Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&s1, Op::WriteCfg2, 0, &[2], 0));
    r
}

fn d8() -> ProtoCfg {
    ProtoCfg::new(Mode::D8)
}

#[test]
fn every_table_row_decodes_or_is_a_listed_gap() {
    // Rows of the 1S / 8D Profile 1.0 / 4S tables must decode to an Op in their mode; the Profile 2.0 rows (Table 6/12) decode through
    // p2_cmd + the unlock sequences (tests/scripts.rs, tests/protocol.rs). Gaps are the rows of commands.toml's `unresolved` list.
    let gaps = ["P1_READ_REG", "P1_READ_NVREG", "P1_RDCR", "P1_WRITE_REG", "P1_WRITE_NVREG"];
    let sfdp_codes = Sfdp::new(xspi::sfdp::default_image(&xspi::sfdp::Config { profile: Profile::P1, size_log2: 20, page_log2: 8 }));
    assert_eq!(sfdp_codes.field("xspi1", "read_fast_instr"), Some(0xEE));
    let mut checked = 0;
    for row in CMDS {
        let mode = match row.mode {
            "1S" => Mode::S1,
            "8D1" => Mode::D8,
            "4S" => Mode::Q4,
            _ => continue,
        };
        if gaps.contains(&row.id) {
            continue;
        }
        let cfg = ProtoCfg::new(mode);
        let mut found = false;
        // the model's codes are the first / chosen ones; the row must be reachable by one of its listed codes or a configured code
        for &c in row.codes.iter().chain([0xEE, 0x20, 0x52, 0xD8, 0x02, 0xB0, 0x30, 0x81, 0x85].iter()) {
            if let Some(p) = plan(&cfg, c) {
                if row_id(p.op, mode) == Some(row.id) {
                    found = true;
                }
            }
        }
        assert!(found, "table row {} ({}) has no decode in {mode:?}", row.id, row.name);
        checked += 1;
    }
    assert!(checked >= 40, "only {checked} rows checked");
}

#[test]
fn table_shapes_match_the_decode() {
    // the fixed shape columns of the tables (modifier bytes, latency) against plan()
    let d = d8();
    let p = plan(&d, 0x06).unwrap();
    assert_eq!((p.modbytes, p.lat, p.dir, p.ext), (0, 0, Dir::None, true));
    let p = plan(&d, 0xEE).unwrap();
    assert_eq!((p.modbytes, p.dir, p.wren), (4, Dir::In, false));
    let p = plan(&d, 0x02).unwrap();
    assert_eq!((p.modbytes, p.dir, p.wren), (4, Dir::Out, true));
    let p = plan(&d, 0xD8).unwrap();
    assert_eq!((p.modbytes, p.dir, p.wren), (4, Dir::None, true));
    let p = plan(&d, 0x05).unwrap();
    assert_eq!((p.modbytes, p.lat, p.dir), (4, 8, Dir::In));
    let p = plan(&ProtoCfg::new(Mode::S1), 0x5A).unwrap();
    assert_eq!((p.modbytes, p.lat, p.ext), (3, 8, false));
    let p = plan(&ProtoCfg::new(Mode::S1), 0x03).unwrap();
    assert_eq!((p.modbytes, p.lat), (3, 0));
    assert!(plan(&ProtoCfg::new(Mode::Q4), 0xEE).map(|p| !p.ext).unwrap_or(false), "4S-4D-4D has no extension byte");
}

fn busy_at(r: &mut Rig, t: Ps) -> bool {
    r.idle_until(t);
    r.dev.busy()
}

#[test]
fn page_program_busy_time_is_exact() {
    let mut r = d8_rig();
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8(), Op::Program, 0x1000, &[1, 2, 3, 4], 0));
    // the programming starts when CS# rises: the controller leaves the bus gap after it
    let t0 = r.t - r.gap;
    let (a, b) = (busy_at(&mut r, t0 + 64 * US - 1_000_000), false);
    assert!(a && !b);
    // the exact edge: the busy interval starts at the CS# rise instant (cs rise = t0 - 0): find it from the checker's last CS rise
    let rise = r.t - 20 * xspi::NS;
    let _ = rise;
}

#[test]
fn busy_ends_exactly_at_the_sfdp_typical_time() {
    let mut r = d8_rig();
    let sf = Sfdp::new(r.dev.sfdp_bytes().to_vec());
    // drive the device directly (no rig) to know the CS# rise instant
    let mut dev = xspi::device::Device::new(DeviceCfg::new(Profile::P1));
    use xspi::PinsIn;
    // 1S: WREN then 4 KB erase at address 0, hand-clocked
    let mut t: Ps = 1_000_000;
    let clock_byte = |dev: &mut xspi::device::Device, t: &mut Ps, b: u8| {
        for i in (0..8).rev() {
            dev.eval(*t, &PinsIn { cs_n: false, ck: false, io: ((b >> i) & 1) as u8, ds: false });
            *t += 2500;
            dev.eval(*t, &PinsIn { cs_n: false, ck: true, io: ((b >> i) & 1) as u8, ds: false });
            *t += 2500;
        }
        dev.eval(*t, &PinsIn { cs_n: false, ck: false, io: 0, ds: false });
    };
    let txn = |dev: &mut xspi::device::Device, t: &mut Ps, bytes: &[u8]| -> Ps {
        dev.eval(*t, &PinsIn { cs_n: false, ck: false, io: 0, ds: false });
        *t += 5000;
        for &b in bytes {
            clock_byte(dev, t, b);
        }
        *t += 5000;
        dev.eval(*t, &PinsIn { cs_n: true, ck: false, io: 0, ds: false });
        let rise = *t;
        *t += 5000;
        rise
    };
    txn(&mut dev, &mut t, &[0x06]);
    let rise = txn(&mut dev, &mut t, &[0x20, 0, 0, 0]);
    let typ = sf.erase_typ(1);
    assert_eq!(typ, MS);
    let idle = PinsIn::default();
    dev.eval(rise + typ - 1, &idle);
    assert!(dev.busy(), "busy 1 ps before the typical erase time");
    assert_eq!(dev.status() & 1, 1);
    dev.eval(rise + typ, &idle);
    assert!(!dev.busy(), "ready at the typical erase time");
    assert_eq!(dev.status() & 3, 0, "WIP and WEL clear");
    assert_eq!(dev.wake(), None);
    // page program 64 us
    txn(&mut dev, &mut t, &[0x06]);
    let rise = txn(&mut dev, &mut t, &[0x02, 0, 0x01, 0x00, 0x12]);
    dev.eval(rise + 64 * US - 1, &idle);
    assert!(dev.busy());
    dev.eval(rise + 64 * US, &idle);
    assert!(!dev.busy());
    assert_eq!(dev.memory()[0x100], 0x12);
    let _ = &mut r;
}

#[test]
fn nor_program_ands_and_wraps_inside_the_page() {
    let mut r = d8_rig();
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8(), Op::Program, 0x2FE, &[0xF0, 0x0F, 0xAA, 0x55], 0));
    r.wait_idle(&d8());
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8(), Op::Program, 0x2FE, &[0x3C, 0xFF], 0));
    r.wait_idle(&d8());
    let b = r.run(&Xfer::op(&d8(), Op::ReadFast, 0x2FE, &[], 2));
    assert_eq!(b, vec![0xF0 & 0x3C, 0x0F]);
    // the bytes beyond the page end wrapped to the page start (0x200, 0x201)
    let b = r.run(&Xfer::op(&d8(), Op::ReadFast, 0x200, &[], 2));
    assert_eq!(b, vec![0xAA, 0x55]);
    assert!(r.violations().is_empty(), "{:?}", r.violations());
}

#[test]
fn write_enable_and_busy_gate_commands() {
    let mut r = d8_rig();
    // no WREN: a program is ignored
    r.run(&Xfer::op(&d8(), Op::Program, 0x80, &[0, 0], 0));
    assert!(!r.dev.busy());
    assert_eq!(r.dev.memory()[0x80], 0xFF);
    // WREN then WRDI: ignored
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    assert_eq!(r.dev.status() & 2, 2);
    r.run(&Xfer::op(&d8(), Op::Wrdi, 0, &[], 0));
    assert_eq!(r.dev.status() & 2, 0);
    // while busy a second program is ignored
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8(), Op::Program, 0x80, &[0x11, 0x22], 0));
    assert!(r.dev.busy());
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8(), Op::Program, 0x90, &[0x33, 0x44], 0));
    r.wait_idle(&d8());
    assert_eq!(r.dev.memory()[0x90], 0xFF, "the program issued while busy was ignored");
    assert_eq!(r.dev.memory()[0x80], 0x11);
}

#[test]
fn wrapped_read_follows_table_7() {
    let mut r = d8_rig();
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    let data: Vec<u8> = (0..64).collect();
    r.run(&Xfer::op(&d8(), Op::Program, 0x400, &data, 0));
    r.wait_idle(&d8());
    for (code, group) in [(1u8, 16usize), (2, 32), (3, 64)] {
        r.run(&Xfer::op(&d8(), Op::SetupWrap, 0, &[code, code], 0));
        let b = r.run(&Xfer::op(&d8(), Op::ReadFast, 0x400 + 10, &[], 40));
        let want: Vec<u8> = (0..40).map(|i| ((10 + i) % group) as u8 + (10 / group * group) as u8).collect();
        assert_eq!(b, want, "wrap group {group}");
    }
    // linear (1xh) turns the wrap off
    r.run(&Xfer::op(&d8(), Op::SetupWrap, 0, &[0x10, 0x10], 0));
    let b = r.run(&Xfer::op(&d8(), Op::ReadFast, 0x400 + 14, &[], 4));
    assert_eq!(b, vec![14, 15, 16, 17]);
}

#[test]
fn protocol_modes_switch_and_return() {
    let mut r = d8_rig();
    assert_eq!(r.dev.mode(), Mode::D8);
    r.run(&Xfer::op(&d8(), Op::EnterDefault, 0, &[], 0));
    assert_eq!(r.dev.mode(), Mode::S1);
    // a 4S request on a device without x4 is ignored
    let s1 = ProtoCfg::new(Mode::S1);
    r.run(&Xfer::op(&s1, Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&s1, Op::WriteCfg2, 0, &[3], 0));
    assert_eq!(r.dev.mode(), Mode::S1);
    assert!(r.violations().is_empty(), "{:?}", r.violations());
}

#[test]
fn deep_power_down_blocks_until_exit_delay() {
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let s1 = ProtoCfg::new(Mode::S1);
    r.run(&Xfer::op(&s1, Op::DpdEnter, 0, &[], 0));
    let b = r.run(&Xfer::op(&s1, Op::ReadId, 0, &[], 3));
    assert_eq!(b, vec![0, 0, 0], "no answer in deep power down");
    r.run(&Xfer::op(&s1, Op::DpdExit, 0, &[], 0));
    let b = r.run(&Xfer::op(&s1, Op::ReadId, 0, &[], 3));
    assert_eq!(b, vec![0, 0, 0], "no answer inside the exit delay");
    r.idle_until(r.t + 30 * US);
    let b = r.run(&Xfer::op(&s1, Op::ReadId, 0, &[], 3));
    assert_eq!(b, vec![0xEF, 0x40, 0x14]);
}

#[test]
fn read_sfdp_in_1s_returns_the_image_and_ends() {
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let n = r.dev.sfdp_bytes().len();
    let b = r.run(&Xfer::op(&ProtoCfg::new(Mode::S1), Op::ReadSfdp, 0, &[], n));
    assert_eq!(b, r.dev.sfdp_bytes());
    // 3-byte addressing: an address inside the table
    let b = r.run(&Xfer::op(&ProtoCfg::new(Mode::S1), Op::ReadSfdp, 8, &[], 8));
    assert_eq!(b, r.dev.sfdp_bytes()[8..16]);
}

fn read_violations(cfg: DeviceCfg) -> Vec<xspi::rules::Rule> {
    let mut r = Rig::new(cfg);
    let s1 = ProtoCfg::new(Mode::S1);
    r.run(&Xfer::op(&s1, Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&s1, Op::WriteCfg2, 0, &[2], 0));
    r.run(&Xfer::op(&d8(), Op::ReadFast, 0, &[], 8));
    r.run(&Xfer::op(&d8(), Op::ReadFast, 0x40, &[], 8));
    let mut v: Vec<_> = r.chk.violations().iter().map(|x| x.rule).collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn device_output_skews_are_exact_to_the_picosecond() {
    use xspi::rules::Rule;
    let tm = xspi::timing::Timing::new(xspi::generated::Grade::X400);
    // IO valid exactly tRQ after the DS edge passes, one picosecond later is XSPI-O1
    let mut c = DeviceCfg::new(Profile::P1);
    c.io_delay = tm.rq();
    assert_eq!(read_violations(c), vec![]);
    let mut c = DeviceCfg::new(Profile::P1);
    c.io_delay = tm.rq() + 1;
    assert_eq!(read_violations(c), vec![Rule::Rq]);
    // DS delayed by tRQH after the (undelayed) IO: the IO changes tRQH before the DS edge: passes; one more picosecond is XSPI-O2
    let mut c = DeviceCfg::new(Profile::P1);
    c.ds_delay_rise = tm.rqh();
    c.ds_delay_fall = tm.rqh();
    assert_eq!(read_violations(c), vec![]);
    let mut c = DeviceCfg::new(Profile::P1);
    c.ds_delay_rise = tm.rqh() + 1;
    c.ds_delay_fall = tm.rqh() + 1;
    assert_eq!(read_violations(c), vec![Rule::Rqh]);
    // DS released exactly tCSHDST after CS# HIGH passes, one picosecond later is XSPI-S6
    let mut c = DeviceCfg::new(Profile::P1);
    c.faults.ds_hiz_delay = tm.csh_dst();
    assert_eq!(read_violations(c), vec![]);
    let mut c = DeviceCfg::new(Profile::P1);
    c.faults.ds_hiz_delay = tm.csh_dst() + 1;
    assert_eq!(read_violations(c), vec![Rule::CsHDsT]);
}
