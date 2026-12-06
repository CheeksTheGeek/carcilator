// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The multi-circular queue register block against JESD223G 5.9.4 / 5.9.5: offsets of the per queue configuration registers (A + 40h * y + 00h, 04h, 08h,
//! 0Ch, 10h, 20h, 24h, 28h, 2Ch, 30h with A = MCQCAP.QCFGPTR * 200h), the field positions (SQATTR: SQEN 31, SQPL 30:28, CQID 23:16, SIZE 15:0; SQLBA 31:10 with
//! bits 9:0 read only zero; CQATTR: CQEN 31, SIZE 15:0), the base addresses of 64 bits, the answer DEADBEEFh of a queue the controller does not implement
//! (5.9.4: "Other addresses will remain reserved and will return value DEADBEEFh when read"), MCQConfig (MAC 16:8, ARB 1:0) and the run-time registers (head and
//! tail doorbells, run time command, status, interrupt status / enable; their addresses are implementation specific: "defined here").
use ufs::dev::DevCfg;
use ufs::drv::{Drv, HostEnv};
use ufs::hci::reg;
use ufs::mcq::{cqdao, cqisao, q, sqdao, sqisao, MCQCFG, QCFG};
use ufs::sys::Sys;

fn up() -> Drv<Sys> {
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    d.init_hc().unwrap();
    d.link_startup().unwrap();
    d.setup_lists();
    d.w(reg::CONFIG, 1);
    assert_eq!(d.r(reg::CONFIG) & 1, 1, "Config.QT");
    d
}

#[test]
fn offsets_of_the_queue_configuration_registers() {
    assert_eq!(QCFG, 8 * 0x200, "A = MCQCAP.QCFGPTR x 200h with QCFGPTR = 8");
    assert_eq!([q::SQATTR, q::SQLBA, q::SQUBA, q::SQDAO, q::SQISAO], [0x00, 0x04, 0x08, 0x0c, 0x10], "5.9.4.1 - 5.9.4.5");
    assert_eq!([q::CQATTR, q::CQLBA, q::CQUBA, q::CQDAO, q::CQISAO], [0x20, 0x24, 0x28, 0x2c, 0x30], "5.9.5.1 - 5.9.5.5");
    assert_eq!([sqdao(0), sqdao(1), sqisao(0), sqisao(1)], [0x2000, 0x2080, 0x2040, 0x20c0], "defined here");
    assert_eq!([cqdao(0), cqdao(1), cqisao(0), cqisao(1)], [0x3000, 0x3080, 0x3040, 0x30c0], "defined here");
}

#[test]
fn queue_registers_hold_what_5_9_describes() {
    let mut d = up();
    for y in 0..2u32 {
        let b = QCFG + 0x40 * y;
        // the doorbell and interrupt status address offsets are read only and point at the run-time registers
        assert_eq!(d.r(b + q::SQDAO), sqdao(y as usize), "SQDAO{y}");
        assert_eq!(d.r(b + q::SQISAO), sqisao(y as usize), "SQISAO{y}");
        assert_eq!(d.r(b + q::CQDAO), cqdao(y as usize), "CQDAO{y}");
        assert_eq!(d.r(b + q::CQISAO), cqisao(y as usize), "CQISAO{y}");
        // base addresses: 31:10 of the lower word (1 KB aligned), the upper word whole
        for (lo, hi) in [(q::SQLBA, q::SQUBA), (q::CQLBA, q::CQUBA)] {
            d.w(b + lo, 0xffff_ffff);
            d.w(b + hi, 0x1234_5678);
            assert_eq!(d.r(b + lo), 0xffff_fc00, "lower base {lo:02x} of queue {y}: bits 9:0 are read only zero");
            assert_eq!(d.r(b + hi), 0x1234_5678, "upper base {hi:02x} of queue {y}");
            d.w(b + hi, 0);
            d.w(b + lo, 0x0000_0400);
            assert_eq!((d.r(b + lo), d.r(b + hi)), (0x400, 0), "queue {y}");
            d.w(b + lo, 0);
        }
        // attributes with the queue disabled: priority, completion queue id, size
        d.w(b + q::SQATTR, 5 << 28 | 1 << 16 | 0x1234);
        assert_eq!(d.r(b + q::SQATTR), 5 << 28 | 1 << 16 | 0x1234, "SQATTR{y}: SQPL 30:28, CQID 23:16, SIZE 15:0");
        d.w(b + q::SQATTR, 0x7 << 28 | 0xffff);
        assert_eq!(d.r(b + q::SQATTR), 0x7 << 28 | 0xffff, "SQATTR{y}: SQPL = 7, SIZE = 65535");
        d.w(b + q::SQATTR, 0);
        d.w(b + q::CQATTR, 0x1234);
        assert_eq!(d.r(b + q::CQATTR), 0x1234, "CQATTR{y}: SIZE 15:0");
        d.w(b + q::CQATTR, 0xffff);
        assert_eq!(d.r(b + q::CQATTR), 0xffff, "CQATTR{y}: SIZE 15:0");
        d.w(b + q::CQATTR, 0);
        // reserved words of the block read zero
        for o in [0x14u32, 0x18, 0x1c, 0x34, 0x38, 0x3c] {
            assert_eq!(d.r(b + o), 0, "reserved word {o:02x} of queue {y}");
        }
    }
    // the enable bits stick (CQ first, then SQ: 4.4.5)
    let b = QCFG;
    d.w(b + q::CQATTR, 1 << 31 | 63);
    assert_eq!(d.r(b + q::CQATTR), 1 << 31 | 63, "CQEN");
    d.w(b + q::SQATTR, 1 << 31 | 3 << 28 | 63);
    assert_eq!(d.r(b + q::SQATTR), 1 << 31 | 3 << 28 | 63, "SQEN");
}

#[test]
fn queues_the_controller_does_not_implement_read_deadbeef() {
    let mut d = up();
    for y in 2..32u32 {
        for o in [0x00u32, 0x04, 0x08, 0x0c, 0x10, 0x20, 0x24, 0x28, 0x2c, 0x30, 0x3c] {
            assert_eq!(d.r(QCFG + 0x40 * y + o), 0xdead_beef, "queue {y} word {o:02x}");
        }
        d.w(QCFG + 0x40 * y, 0xffff_ffff); // ignored
        assert_eq!(d.r(QCFG + 0x40 * y), 0xdead_beef);
    }
}

#[test]
fn mcq_config_fields() {
    let mut d = up();
    d.w(MCQCFG, 0xffff_ffff);
    assert_eq!(d.r(MCQCFG), 0x1ff << 8 | 3, "MAC 16:8, ARB 1:0");
    d.w(MCQCFG, 5 << 8 | 1);
    assert_eq!(d.r(MCQCFG), 5 << 8 | 1);
}

#[test]
fn run_time_registers() {
    let mut d = up();
    let b = QCFG;
    d.w(b + q::CQATTR, 1 << 31 | 63);
    d.w(b + q::SQATTR, 1 << 31 | 63);
    for y in 0..2usize {
        // pointers read back as written (a tail pointer of a queue that is not enabled is ignored)
        assert_eq!(d.r(sqdao(y)), 0, "SQHP{y}");
        assert_eq!(d.r(sqdao(y) + 4), 0, "SQTP{y}");
        assert_eq!(d.r(sqdao(y) + 8), 0, "SQRTC{y}");
        assert_eq!(d.r(sqdao(y) + 0x10), 0, "SQRTS{y}");
        assert_eq!((d.r(sqisao(y)), d.r(sqisao(y) + 4)), (0, 0), "SQIS / SQIE {y}");
        assert_eq!((d.r(cqdao(y)), d.r(cqdao(y) + 4)), (0, 0), "CQHP / CQTP {y}");
        assert_eq!((d.r(cqisao(y)), d.r(cqisao(y) + 4)), (0, 0), "CQIS / CQIE {y}");
        // interrupt enables: SQIE has four bits (defined here), CQIE one
        d.w(sqisao(y) + 4, 0xffff_ffff);
        assert_eq!(d.r(sqisao(y) + 4), 0xf, "SQIE{y}");
        d.w(cqisao(y) + 4, 0xffff_ffff);
        assert_eq!(d.r(cqisao(y) + 4), 1, "CQIE{y}");
        // run / stop bit of SQRTC (bit 0): SQRTS follows it
        d.w(sqdao(y) + 8, 0xffff_fffe);
        assert_eq!((d.r(sqdao(y) + 8), d.r(sqdao(y) + 0x10)), (0, 0), "SQRTC{y} bit 0 clear");
        d.w(sqdao(y) + 8, 1);
        assert_eq!((d.r(sqdao(y) + 8), d.r(sqdao(y) + 0x10)), (1, 1), "SQRTC{y} bit 0 set");
        d.w(sqdao(y) + 8, 0);
        // the completion queue head doorbell holds 18 bits of byte offset
        d.w(cqdao(y), 0xffff_ffff);
        assert_eq!(d.r(cqdao(y)), 0x3ffff, "CQHP{y}");
        d.w(cqdao(y), 0);
    }
    // IS bits derived from the queue interrupt registers stay clear while nothing is pending
    assert_eq!(d.r(reg::IS) & (ufs::mcq::IS_CQES | ufs::mcq::IS_SQES), 0);
}
