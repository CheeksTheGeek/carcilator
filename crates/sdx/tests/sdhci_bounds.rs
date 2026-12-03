// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The limits of the SD Host Controller rules at the register level: the Software Reset time exactly at 10 us and one picosecond beyond,
//! descriptor table totals and alignments one byte off, the inhibit and clock rules.

use sdx::fault::HFault;
use sdx::sdhci::*;
use sdx::wire::Bus;

fn line(valid: bool, end: bool, act: u8, len: u32, addr: u32) -> Line {
    Line { valid, end, int: false, act, len, addr }
}

fn setup(lines: &[Line], bs: u32, count: u32, tmode: u16) -> Sdhci {
    let mut h = Sdhci::new(HFault::None);
    let mut t = Vec::new();
    for l in lines {
        t.extend_from_slice(&line_bytes(l));
    }
    h.mem.wr(0x4000, &t);
    h.reg_write(HOST_CTRL1, 1, 0x10);
    h.reg_write(ADMA_ADDR, 4, 0x4000);
    h.reg_write(BLK_SIZE, 4, bs | count << 16);
    h.reg_write(XFER_MODE, 2, u32::from(tmode));
    h
}

fn issue(h: &mut Sdhci, idx: u32) {
    h.reg_write(COMMAND, 2, idx << 8 | 0x22);
}

#[test]
fn descriptor_total_is_block_size_times_count() {
    for (l2, bad) in [(512u32, false), (511, true), (513, true)] {
        let mut h = setup(&[line(true, false, 2, 512, 0x1000), line(true, true, 2, l2, 0x1200)], 512, 2, 0x0023);
        issue(&mut h, 25);
        assert_eq!(h.ids() == vec!["SDX-H3"], bad, "l2={l2}: {:?}", h.ids());
    }
    // without Block Count Enable the table alone decides: no rule
    let mut h = setup(&[line(true, true, 2, 700, 0x1000)], 512, 2, 0x0021);
    issue(&mut h, 25);
    assert!(h.ids().is_empty());
    // a Link line carries the table on: the total is the sum over both tables; Nop lines add nothing
    let mut h = setup(&[line(true, false, 0, 4, 0), line(true, false, 3, 0, 0x5000), line(true, true, 2, 1, 0)], 512, 1, 0x0023);
    h.mem.wr(0x5000, &line_bytes(&line(true, true, 2, 512, 0x1000)));
    issue(&mut h, 25);
    assert!(h.ids().is_empty(), "{:?}", h.ids());
}

#[test]
fn descriptor_addresses_are_on_32_bit_boundaries() {
    for (addr, bad) in [(0x1000u32, false), (0x1004, false), (0x1001, true), (0x1002, true), (0x1003, true)] {
        let mut h = setup(&[line(true, true, 2, 512, addr)], 512, 1, 0x0023);
        issue(&mut h, 25);
        assert_eq!(h.ids().contains(&"SDX-H4"), bad, "addr={addr:#x}");
    }
    // a Link line is checked the same way
    let mut h = setup(&[line(true, true, 3, 0, 0x5002)], 512, 1, 0x0023);
    issue(&mut h, 25);
    assert!(h.ids().contains(&"SDX-H4"));
}

#[test]
fn software_reset_bit_clears_within_ten_microseconds() {
    let b = Bus::default();
    for (dt, bad) in [(10_000_000u64, false), (10_000_001, true)] {
        let mut h = Sdhci::new(HFault::ResetStuck);
        h.eval(1_000_000, &b);
        h.reg_write(SW_RESET, 1, 1);
        h.eval(1_000_000 + dt, &b);
        assert_eq!(h.ids() == vec!["SDX-H6"], bad, "dt={dt}: {:?}", h.ids());
    }
    // the model clears the bit by itself
    let mut h = Sdhci::new(HFault::None);
    h.eval(1_000_000, &b);
    h.reg_write(SW_RESET, 1, 1);
    assert_eq!(h.reg_read(SW_RESET, 1) & 1, 1);
    h.eval(1_000_000 + 2_000_000, &b);
    assert_eq!(h.reg_read(SW_RESET, 1) & 1, 0);
    assert!(h.ids().is_empty());
}

#[test]
fn clock_enable_needs_internal_clock_stable() {
    let b = Bus::default();
    let mut h = Sdhci::new(HFault::None);
    h.eval(0, &b);
    h.reg_write(CLOCK, 2, 0x0101);
    h.eval(19_999_999, &b);
    assert_eq!(h.reg_read(CLOCK, 2) & 2, 0);
    h.eval(20_000_000, &b);
    assert_eq!(h.reg_read(CLOCK, 2) & 2, 2);
    h.reg_write(CLOCK, 2, 0x0105);
    assert!(h.ids().is_empty());
    let mut h = Sdhci::new(HFault::None);
    h.eval(0, &b);
    h.reg_write(CLOCK, 2, 0x0101);
    h.reg_write(CLOCK, 2, 0x0105);
    assert_eq!(h.ids(), vec!["SDX-H7"]);
}

#[test]
fn interrupt_status_is_write_one_to_clear() {
    let mut h = Sdhci::new(HFault::None);
    h.reg_write(NINT_EN, 4, 0xffff_ffff);
    assert_eq!(h.reg_read(NINT, 2), 0);
    // no SD clock: a command times out and sets the error bits
    h.reg_write(ARG1, 4, 0);
    h.reg_write(COMMAND, 2, 0x0000);
    assert_eq!(h.reg_read(EINT, 2) & 1, 1);
    h.reg_write(EINT, 2, 0);
    assert_eq!(h.reg_read(EINT, 2) & 1, 1, "a write of 0 leaves the bit");
    h.reg_write(EINT, 2, 1);
    assert_eq!(h.reg_read(EINT, 2), 0);
    assert!(h.ids().is_empty());
}
