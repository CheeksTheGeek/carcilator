// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit tests of the literals that no numeric hook covers: the 1 KB alignment of the list base addresses (JESD223 5.3.7 / 5.3.9 / 5.9),
//! the 128 byte alignment of UCDBA (6.1.1 DW4), the 256 KB bound of a PRDT entry (6.1.2 DW3), and bMaxDataInSize / bMaxDataOutSize in
//! units of 512 bytes (JESD220 14.3 Table 14.4 attributes, 10.7.13 / 10.7.14). For each: the value on the limit passes, the lowest and the
//! highest bit beyond it are reported by exactly their rule.
mod common;
use ufs::chk::{ChkCfg, LinkChk};
use ufs::desc::*;
use ufs::dev::DevCfg;
use ufs::drv::{Drv, DrvFault, HostEnv, UCD, UCD_SZ, UTRL};
use ufs::hci::reg;
use ufs::rules::Rule;
use ufs::sys::Sys;
use ufs::upiu::Upiu;

fn up() -> Drv<Sys> {
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    d.init_hc().unwrap();
    d.link_startup().unwrap();
    d
}

// ---- UTRLBA / UTMRLBA: 1 KB aligned (JESD223 5.3.8 / 5.3.10: bits 9:0 are reserved and read as zero)
#[test]
fn list_base_alignment_is_1_kb() {
    for r in [reg::UTRLBA, reg::UTMRLBA] {
        for (v, bad) in [(0x1_0000u32, false), (0x1_0400, false), (0x1_0800, false), (0x1_0001, true), (0x1_0002, true), (0x1_0004, true), (0x1_0100, true), (0x1_0200, true), (0x1_0201, true), (0x1_03ff, true)] {
            let mut d = up();
            d.w(r, v);
            let want: Vec<Rule> = if bad { vec![Rule::ListBaseAlign] } else { vec![] };
            assert_eq!(d.e.hchk.rules(), want, "reg {r:#x} written {v:#x}");
            // the controller keeps bits 31:10 only (read as zero below 1 KB)
            assert_eq!(d.r(r), v & !0x3ff, "reg {r:#x} written {v:#x}");
        }
    }
}

/// Build a NOP request in `slot` (the driver's own UTRD) and return the UCD base of the slot.
fn nop_in_slot(d: &mut Drv<Sys>, slot: u32) -> u64 {
    d.setup_lists();
    let tag = d.next_tag();
    d.build(slot, &Upiu::nop_out(tag), 0, 0, true);
    UCD + UCD_SZ * u64::from(slot)
}

fn ring(d: &mut Drv<Sys>, slot: u32) -> bool {
    d.w(reg::UTRLDBR, 1 << slot);
    for _ in 0..200 {
        d.e.idle(1_000_000);
        if d.r(reg::UTRLDBR) >> slot & 1 == 0 {
            return true;
        }
    }
    false
}

// ---- UCDBA: 128 byte aligned (JESD223 6.1.1 DW4 bits 6:0 reserved); bit 7 is an address bit
#[test]
fn ucdba_alignment_is_128_bytes() {
    for bit in 0..7u32 {
        let mut d = up();
        let ucd = nop_in_slot(&mut d, 0);
        let dw4 = UTRL + 16;
        d.e.mw(dw4, &((ucd as u32) | 1 << bit).to_le_bytes());
        assert!(ring(&mut d, 0), "bit {bit}: no completion");
        assert_eq!(d.e.hchk.rules(), vec![Rule::UcdbaAlign], "UCDBA bit {bit} set");
    }
    // bit 7 set: a legal address 128 bytes up; the descriptor is found there and nothing is reported
    let mut d = up();
    let ucd = nop_in_slot(&mut d, 0);
    let img = d.e.mr(ucd, UCD_SZ as usize);
    d.e.mw(ucd + 0x80, &img);
    d.e.mw(UTRL + 16, &((ucd as u32) + 0x80).to_le_bytes());
    assert!(ring(&mut d, 0));
    assert_eq!(d.e.hchk.rules(), vec![]);
    assert_eq!(d.e.chk.rules(), vec![]);
    // the response was stored at the shifted descriptor (RUO is relative to UCDBA)
    let resp = d.e.mr(ucd + 0x80 + u64::from(ufs::drv::RUO) * 4, 12);
    assert_eq!(resp[0] & 0x3f, 0x20, "NOP IN stored at UCDBA + RUO");
    // aligned plain
    let mut d = up();
    let _ = nop_in_slot(&mut d, 0);
    assert!(ring(&mut d, 0));
    assert_eq!(d.e.hchk.rules(), vec![]);
}

// ---- PRDT entry: DBC is 18 bits (a transfer of at most 256 KB), bits 1:0 = 11b; bits 31:18 reserved (JESD223 6.1.2 DW3)
#[test]
fn prdt_entry_bound_is_256_kb() {
    // a 256 KB READ in one PRDT entry: DBC = 0x3ffff
    let mut d = up();
    d.full_init().unwrap();
    let _ = d.tur(0).unwrap();
    let blocks = (256 * 1024 / BLOCK) as u16;
    let w = d.write_blocks(0, 0, &vec![0xa5; (blocks as u32 * BLOCK) as usize]).unwrap();
    assert!(w.good());
    let r = d.read_blocks(0, 0, blocks).unwrap();
    assert!(r.good() && r.data.len() == 256 * 1024 && r.data.iter().all(|&b| b == 0xa5));
    assert_eq!(d.e.hchk.rules(), vec![]);
    assert_eq!(d.e.chk.rules(), vec![]);
    // every reserved bit of DBC above bit 17 is reported (lowest bit 18 and highest bit 31)
    for bit in [18u32, 19, 24, 31] {
        let mut d = up();
        d.full_init().unwrap();
        let _ = d.tur(0).unwrap();
        let slot = 0;
        let tag = d.next_tag();
        let cmd = Upiu::command(tag, 0, true, false, BLOCK, &ufs::scsi::read10(0, 1));
        d.build(slot, &cmd, 2, BLOCK, false);
        let e = UCD + UCD_SZ * u64::from(slot) + u64::from(ufs::drv::PRDTO) * 4 + 12;
        let v = u32::from_le_bytes(d.e.mr(e, 4).try_into().unwrap()) | 1 << bit;
        d.e.mw(e, &v.to_le_bytes());
        d.e.advance(d.e.t + 1_000);
        let _ = d.e.mr(e, 4);
        d.w(reg::UTRLDBR, 1 << slot);
        d.e.idle(2_000_000_000);
        assert!(d.e.hchk.rules().contains(&Rule::PrdtEntry), "DBC bit {bit}");
    }
    let _ = DrvFault::None;
}

// ---- bMaxDataInSize / bMaxDataOutSize are in units of 512 bytes (JESD220 Table 14.4); the monitor flags one Dword more
fn link_with_cmd(read: bool, op_: u8, edtl: u32) -> (LinkChk, Upiu) {
    let mut c = LinkChk::new(ChkCfg::default());
    let mut cdb = [0u8; 10];
    cdb[0] = op_;
    let cmd = Upiu::command(1, 0xc4 & 0x7f, read, !read, edtl, &cdb);
    c.upiu(1_000_000, true, &cmd.to_bytes());
    (c, cmd)
}

#[test]
fn data_in_size_limit_is_units_of_512_bytes() {
    let max = u32::from(BUF_UNITS) * 512;
    for (cnt, bad) in [(max, false), (max + 4, true), (max - 4, false), (2 * max, true)] {
        // READ BUFFER (3Ch) is neither a block read nor a write: only the size rules apply
        let (mut c, cmd) = link_with_cmd(true, 0x3c, 3 * max);
        let data = vec![0u8; cnt as usize];
        c.upiu(2_000_000, false, &Upiu::data_in(&cmd, 0, &data).to_bytes());
        assert_eq!(c.rules().contains(&Rule::DataInMax), bad, "DATA IN of {cnt} bytes, max {max}: {:?}", c.rules());
    }
}

#[test]
fn rtt_size_limit_is_units_of_512_bytes() {
    let max = u32::from(BUF_UNITS) * 512;
    for (cnt, bad) in [(max, false), (max + 4, true), (max - 4, false)] {
        // SECURITY PROTOCOL OUT (B5h) is not a block write
        let (mut c, cmd) = link_with_cmd(false, 0xb5, 3 * max);
        c.upiu(2_000_000, false, &Upiu::rtt(&cmd, 0, cnt).to_bytes());
        assert_eq!(c.rules().contains(&Rule::RttMax), bad, "READY TO TRANSFER of {cnt} bytes, max {max}: {:?}", c.rules());
    }
}
