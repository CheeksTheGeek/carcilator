// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The W25Q128JV features beyond the basic instruction set (rev F): erase / program suspend and resume, the security registers,
//! individual block locks, /WP with SRP, SRL, the non-volatile and volatile status bits with a persistence image, and /HOLD.

use periph::spi::controller::{Controller, ControllerCfg, Phase, Xfer};
use periph::spi::flash::{Flash, FlashTiming};
use periph::spi::target::{Target, TargetCfg};
use periph::spi::checker::Rule;
use periph::spi::{Checker, CheckerCfg, Mode, Pins, Rig, Width};
use periph::{MS, NS, Ps, US};

fn timing() -> FlashTiming {
    // short erase / program times that still leave room for a suspend (tSUS = 20 us)
    FlashTiming { tw: 300 * US, tpp: 200 * US, tse: 2 * MS, tbe32: 3 * MS, tbe64: 4 * MS, tce: 20 * MS, tsus: 20 * US }
}

fn rig_with(fl: Flash, wp_n: bool) -> Rig<Flash> {
    let mode = Mode::M0;
    let mut cc = ControllerCfg::new(mode, 10 * NS);
    cc.cs_idle = 100 * NS;
    cc.wp_n = wp_n;
    let mut ck = CheckerCfg::w25q(mode);
    ck.min_period = 0;
    let mut tc = TargetCfg::new(mode, false);
    tc.tco = 3 * NS;
    Rig::new(Controller::new(cc), Target::new(tc, fl), Checker::new(ck))
}

fn flash() -> Flash {
    let mut f = Flash::with_size(1 << 20);
    f.timing = timing();
    f
}

/// Move the flash out of a rig (leaving a minimal one behind) to put it into another with different pin levels.
fn take_flash(r: &mut Rig<Flash>) -> Flash {
    std::mem::replace(&mut r.tgt.slave, Flash::with_size(64 * 1024))
}

fn rig() -> Rig<Flash> {
    rig_with(flash(), true)
}

fn run(r: &mut Rig<Flash>, x: Xfer) -> Vec<u8> {
    let n = r.ctrl.results.len();
    r.ctrl.push(x);
    r.run(r.t + 500 * MS);
    assert_eq!(r.ctrl.results.len(), n + 1);
    r.ctrl.results[n].rx.clone()
}

fn cmd(r: &mut Rig<Flash>, c: u8) {
    run(r, Xfer::out(&[c]));
}

fn sr(r: &mut Rig<Flash>, op: u8) -> u8 {
    run(r, Xfer::out_in(&[op], 1))[0]
}

fn sr1(r: &mut Rig<Flash>) -> u8 {
    sr(r, 0x05)
}

fn sr2(r: &mut Rig<Flash>) -> u8 {
    sr(r, 0x35)
}

fn wait_idle(r: &mut Rig<Flash>) {
    let mut polls = 0;
    while sr1(r) & 1 != 0 {
        polls += 1;
        r.advance(20 * US);
        assert!(polls < 200_000, "never idle");
    }
}

fn a3(a: u32) -> [u8; 3] {
    [(a >> 16) as u8, (a >> 8) as u8, a as u8]
}

fn with_addr(op: u8, a: u32) -> Vec<u8> {
    let mut v = vec![op];
    v.extend(a3(a));
    v
}

fn read(r: &mut Rig<Flash>, a: u32, n: usize) -> Vec<u8> {
    run(r, Xfer::out_in(&with_addr(0x03, a), n))
}

fn wren(r: &mut Rig<Flash>) {
    cmd(r, 0x06);
}

fn program(r: &mut Rig<Flash>, a: u32, data: &[u8]) {
    wren(r);
    let mut v = with_addr(0x02, a);
    v.extend(data);
    run(r, Xfer::out(&v));
    wait_idle(r);
}

fn erase(r: &mut Rig<Flash>, op: u8, a: u32) {
    wren(r);
    run(r, Xfer::out(&with_addr(op, a)));
    wait_idle(r);
}

/// Non-volatile write of SR1 / SR2 / SR3 (06h, then 01h / 31h / 11h).
fn write_sr(r: &mut Rig<Flash>, op: u8, v: u8) {
    wren(r);
    run(r, Xfer::out(&[op, v]));
    wait_idle(r);
}

fn clean(r: &mut Rig<Flash>) {
    let v = r.chk.take_violations();
    assert!(v.is_empty(), "checker: {v:?}");
}

// ------------------------------------------------------------------------------------------------------------- suspend / resume

#[test]
fn erase_suspend_allows_reads_and_programs_elsewhere_then_resume_completes_it() {
    let mut r = rig();
    program(&mut r, 0x1000, &[0x11, 0x22]); // inside the sector that is erased below
    program(&mut r, 0x3000, &[0x33]);
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x20, 0x1000)));
    assert_eq!(sr1(&mut r) & 1, 1, "BUSY during the erase");
    assert_eq!(sr2(&mut r) & 0x80, 0, "SUS clear");
    cmd(&mut r, 0x75);
    assert_eq!(sr2(&mut r) & 0x80, 0x80, "SUS set at once after the Suspend instruction");
    // within tSUS the device is still busy and ignores everything else
    assert_eq!(read(&mut r, 0x3000, 1), vec![0]);
    r.advance(25 * US);
    assert_eq!(sr1(&mut r) & 1, 0, "BUSY cleared within tSUS");
    assert!(r.tgt.slave.suspended());
    // reads of other sectors, and (defined here) of the suspended region, which still holds its old content
    assert_eq!(read(&mut r, 0x3000, 1), vec![0x33]);
    assert_eq!(read(&mut r, 0x1000, 2), vec![0x11, 0x22]);
    // a program of another sector is allowed during an erase suspend
    program(&mut r, 0x5000, &[0x55]);
    assert_eq!(read(&mut r, 0x5000, 1), vec![0x55]);
    assert_eq!(sr2(&mut r) & 0x80, 0x80, "still suspended");
    // not allowed during an erase suspend: another erase, Write Status Register, chip erase, a second Suspend, a program of the region
    let ign = r.tgt.slave.ignored;
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x20, 0x3000)));
    run(&mut r, Xfer::out(&[0x01, 0x1C]));
    cmd(&mut r, 0xC7);
    cmd(&mut r, 0x75);
    let mut v = with_addr(0x02, 0x1010);
    v.push(0x00);
    run(&mut r, Xfer::out(&v));
    assert!(r.tgt.slave.ignored >= ign + 5, "five forbidden instructions ignored");
    assert_eq!(sr1(&mut r) & 1, 0);
    assert_eq!(read(&mut r, 0x3000, 1), vec![0x33], "the second erase did not happen");
    assert_eq!(sr1(&mut r) & 0x1C, 0, "Write Status Register ignored");
    cmd(&mut r, 0x04);
    // Resume: BUSY again, SUS clear, the erase completes
    cmd(&mut r, 0x7A);
    assert_eq!(sr2(&mut r) & 0x80, 0);
    assert_eq!(sr1(&mut r) & 1, 1);
    wait_idle(&mut r);
    assert_eq!(read(&mut r, 0x1000, 2), vec![0xFF, 0xFF], "the suspended erase completed");
    assert_eq!(read(&mut r, 0x3000, 1), vec![0x33]);
    assert_eq!(read(&mut r, 0x5000, 1), vec![0x55]);
    assert_eq!((r.tgt.slave.suspends, r.tgt.slave.resumes), (1, 1));
    clean(&mut r);
}

#[test]
fn program_suspend_allows_an_erase_elsewhere() {
    let mut r = rig();
    program(&mut r, 0x2000, &[0x0F]);
    wren(&mut r);
    let mut v = with_addr(0x02, 0x4000);
    v.extend([0xA5, 0x5A]);
    run(&mut r, Xfer::out(&v));
    cmd(&mut r, 0x75);
    r.advance(25 * US);
    assert_eq!(sr2(&mut r) & 0x80, 0x80);
    assert_eq!(sr1(&mut r) & 1, 0);
    assert_eq!(read(&mut r, 0x4000, 2), vec![0xFF, 0xFF], "the suspended program has not happened yet");
    // erase of another sector is allowed during a program suspend; program is not
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x20, 0x2000)));
    wait_idle(&mut r);
    assert_eq!(read(&mut r, 0x2000, 1), vec![0xFF]);
    let ign = r.tgt.slave.ignored;
    wren(&mut r);
    let mut p = with_addr(0x02, 0x6000);
    p.push(0x00);
    run(&mut r, Xfer::out(&p));
    assert!(r.tgt.slave.ignored > ign, "a program during a program suspend is ignored");
    cmd(&mut r, 0x7A);
    wait_idle(&mut r);
    assert_eq!(read(&mut r, 0x4000, 2), vec![0xA5, 0x5A]);
    assert_eq!(read(&mut r, 0x6000, 1), vec![0xFF]);
    clean(&mut r);
}

#[test]
fn suspend_is_accepted_only_for_sector_block_erase_and_page_program() {
    let mut r = rig();
    // chip erase is not suspendable (8.2.19)
    wren(&mut r);
    cmd(&mut r, 0xC7);
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0x75);
    assert!(r.tgt.slave.ignored > ign);
    assert_eq!(sr2(&mut r) & 0x80, 0);
    wait_idle(&mut r);
    // no cycle running: ignored
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0x75);
    assert!(r.tgt.slave.ignored > ign);
    // a Resume without a suspend is ignored too
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0x7A);
    assert!(r.tgt.slave.ignored > ign);
    // a Write Status Register cycle is not suspendable
    wren(&mut r);
    run(&mut r, Xfer::out(&[0x01, 0x00]));
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0x75);
    assert!(r.tgt.slave.ignored > ign);
    wait_idle(&mut r);
    // a Suspend within tSUS of a Resume is ignored (8.2.20), a later one is accepted
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x20, 0x1000)));
    cmd(&mut r, 0x75);
    r.advance(25 * US);
    cmd(&mut r, 0x7A);
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0x75);
    assert!(r.tgt.slave.ignored > ign, "Suspend right after Resume");
    r.advance(30 * US);
    cmd(&mut r, 0x75);
    assert_eq!(sr2(&mut r) & 0x80, 0x80);
    cmd(&mut r, 0x7A);
    wait_idle(&mut r);
    assert_eq!(r.tgt.slave.suspends, 2);
    clean(&mut r);
}

// ------------------------------------------------------------------------------------------------------------- security registers

#[test]
fn security_registers_program_read_erase_and_lock() {
    let mut r = rig();
    let reg = |n: u32| 0x1000 * n; // A15-12 = 1, 2, 3
    for n in 1..=3 {
        assert_eq!(run(&mut r, Xfer { phases: vec![Phase::Out(with_addr(0x48, reg(n)), Width::Single), Phase::Dummy(8, Width::Single), Phase::In(3, Width::Single)] }), vec![0xFF; 3]);
    }
    // program register 2: needs WEL, ANDs into the erased bytes, wraps inside the 256-byte register
    wren(&mut r);
    let mut v = with_addr(0x42, reg(2) + 0xFE);
    v.extend([0x12, 0x34, 0x56]);
    run(&mut r, Xfer::out(&v));
    assert_eq!(sr1(&mut r) & 1, 1, "BUSY during the cycle");
    wait_idle(&mut r);
    let rd = |r: &mut Rig<Flash>, a: u32, n: usize| run(r, Xfer { phases: vec![Phase::Out(with_addr(0x48, a), Width::Single), Phase::Dummy(8, Width::Single), Phase::In(n, Width::Single)] });
    assert_eq!(rd(&mut r, reg(2) + 0xFE, 4), vec![0x12, 0x34, 0x56, 0xFF], "FE FF, then the address wraps to 00");
    assert_eq!(rd(&mut r, reg(2), 1), vec![0x56]);
    assert_eq!(rd(&mut r, reg(1), 1), vec![0xFF], "the other registers are untouched");
    // the main array is untouched
    assert_eq!(read(&mut r, 0, 1), vec![0xFF]);
    // programming again only clears bits
    wren(&mut r);
    let mut v = with_addr(0x42, reg(2) + 0xFE);
    v.extend([0x0F]);
    run(&mut r, Xfer::out(&v));
    wait_idle(&mut r);
    assert_eq!(rd(&mut r, reg(2) + 0xFE, 1), vec![0x02]);
    // erase 44h returns it to FFh
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x44, reg(2))));
    wait_idle(&mut r);
    assert_eq!(rd(&mut r, reg(2) + 0xFE, 2), vec![0xFF, 0xFF]);
    // an address outside 1000h / 2000h / 3000h (A15-12), or with A11-8 != 0, is ignored
    for bad in [0x0000u32, 0x4000, 0x1100, 0x01_1000] {
        let ign = r.tgt.slave.ignored;
        wren(&mut r);
        let mut v = with_addr(0x42, bad);
        v.push(0x00);
        run(&mut r, Xfer::out(&v));
        assert!(r.tgt.slave.ignored > ign, "address {bad:#x}");
        cmd(&mut r, 0x04);
    }
    // LB2 (SR2 bit 4) locks register 2 for good: erase and program are ignored, and the bit cannot be cleared again
    program_sec(&mut r, reg(2), 0x77);
    write_sr(&mut r, 0x31, 0x10);
    assert_eq!(sr2(&mut r) & 0x38, 0x10);
    let ign = r.tgt.slave.ignored;
    program_sec(&mut r, reg(2) + 1, 0x00);
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x44, reg(2))));
    assert!(r.tgt.slave.ignored >= ign + 2);
    assert_eq!(rd(&mut r, reg(2), 2), vec![0x77, 0xFF]);
    write_sr(&mut r, 0x31, 0x00);
    assert_eq!(sr2(&mut r) & 0x38, 0x10, "LB2 is one-time programmable");
    // register 3 is still free
    program_sec(&mut r, reg(3), 0x99);
    assert_eq!(rd(&mut r, reg(3), 1), vec![0x99]);
    clean(&mut r);
}

fn program_sec(r: &mut Rig<Flash>, a: u32, b: u8) {
    wren(r);
    let mut v = with_addr(0x42, a);
    v.push(b);
    run(r, Xfer::out(&v));
    wait_idle(r);
}

// ------------------------------------------------------------------------------------------------------------- individual block locks

#[test]
fn individual_locks_with_wps_protect_blocks_and_top_bottom_sectors() {
    let mut r = rig(); // 1 MiB: blocks 0 and 15 are split into 4 KB sectors, blocks 1..=14 are 64 KB
    // WPS = 0: the lock instructions are ignored (defined here), BP bits protect
    let ign = r.tgt.slave.ignored;
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x39, 0x20000)));
    assert!(r.tgt.slave.ignored > ign);
    program(&mut r, 0x20000, &[0x01]);
    assert_eq!(read(&mut r, 0x20000, 1), vec![0x01], "WPS = 0: no individual lock in force");
    // WPS = 1 (SR3 bit 2): every block and sector is locked (power-up default)
    write_sr(&mut r, 0x11, 0x04);
    assert_eq!(sr(&mut r, 0x15) & 0x04, 0x04);
    let lock = |r: &mut Rig<Flash>, a: u32| run(r, Xfer::out_in(&with_addr(0x3D, a), 2));
    assert_eq!(lock(&mut r, 0x20000), vec![1, 1], "locked, repeating");
    let ign = r.tgt.slave.ignored;
    wren(&mut r);
    let mut v = with_addr(0x02, 0x20010);
    v.push(0x00);
    run(&mut r, Xfer::out(&v));
    assert!(r.tgt.slave.ignored > ign, "program of a locked block ignored");
    // unlock the 64 KB block 2 (0x20000..0x2FFFF): a program anywhere in it works, block 3 stays locked
    cmd(&mut r, 0x06);
    run(&mut r, Xfer::out(&with_addr(0x39, 0x2ABCD)));
    assert_eq!(sr1(&mut r) & 2, 2, "the lock instructions leave WEL set (defined here)");
    assert_eq!(lock(&mut r, 0x20000), vec![0, 0]);
    assert_eq!(lock(&mut r, 0x2FFFF), vec![0, 0]);
    assert_eq!(lock(&mut r, 0x30000), vec![1, 1]);
    cmd(&mut r, 0x04);
    program(&mut r, 0x2F000, &[0x42]);
    assert_eq!(read(&mut r, 0x2F000, 1), vec![0x42]);
    // a 64 KB erase of block 3 and a sector erase inside it are ignored, a sector erase in block 2 works
    let ign = r.tgt.slave.ignored;
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0xD8, 0x30000)));
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x20, 0x31000)));
    assert!(r.tgt.slave.ignored >= ign + 2);
    erase(&mut r, 0x20, 0x2F000);
    assert_eq!(read(&mut r, 0x2F000, 1), vec![0xFF]);
    // a 64 KB erase touching a locked part is refused: lock sector 1 of block 0, unlock only sector 0 -> D8 of block 0 ignored
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x39, 0x0000)));
    let ign = r.tgt.slave.ignored;
    run(&mut r, Xfer::out(&with_addr(0xD8, 0x0000)));
    assert!(r.tgt.slave.ignored > ign, "sector 1..15 of block 0 are still locked");
    erase(&mut r, 0x20, 0x0000);
    assert_eq!(lock(&mut r, 0x0000), vec![0, 0]);
    assert_eq!(lock(&mut r, 0x1000), vec![1, 1], "the first block has individual 4 KB sector locks");
    assert_eq!(lock(&mut r, 0xF1000), vec![1, 1], "so has the last");
    // global unlock 98h, global lock 7Eh
    wren(&mut r);
    cmd(&mut r, 0x98);
    assert_eq!(lock(&mut r, 0x30000), vec![0, 0]);
    assert_eq!(lock(&mut r, 0xFF000), vec![0, 0]);
    cmd(&mut r, 0x7E);
    assert_eq!(lock(&mut r, 0x30000), vec![1, 1]);
    // chip erase is refused unless every lock is clear
    cmd(&mut r, 0x98);
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x39, 0x30000)));
    cmd(&mut r, 0x7E);
    cmd(&mut r, 0x98);
    wren(&mut r);
    run(&mut r, Xfer::out(&with_addr(0x36, 0x80000)));
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0xC7);
    assert!(r.tgt.slave.ignored > ign, "chip erase with a locked block");
    // a reset (99h) sets every lock bit again (7.1.5: the default after reset)
    cmd(&mut r, 0x66);
    cmd(&mut r, 0x99);
    assert_eq!(lock(&mut r, 0x20000), vec![1, 1]);
    clean(&mut r);
}

// ------------------------------------------------------------------------------------------------------------- /WP, SRP, SRL

#[test]
fn srp_with_wp_pin_and_srl_lock_down() {
    // /WP LOW and SRP = 1: the status registers cannot be written (4.3, 7.1.1: hardware protected)
    let mut r = rig_with(flash(), true);
    write_sr(&mut r, 0x01, 0x80 | 0x1C); // SRP = 1, BP = 7 (non-volatile)
    assert_eq!(sr1(&mut r), 0x9C);
    let mut r2 = rig_with(take_flash(&mut r), false);
    let ign = r2.tgt.slave.ignored;
    wren(&mut r2);
    run(&mut r2, Xfer::out(&[0x01, 0x00]));
    assert!(r2.tgt.slave.ignored > ign, "/WP low with SRP = 1");
    assert_eq!(sr1(&mut r2) & 0x9C, 0x9C, "unchanged");
    // /WP HIGH: writable again
    let mut r3 = rig_with(take_flash(&mut r2), true);
    write_sr(&mut r3, 0x01, 0x00);
    assert_eq!(sr1(&mut r3) & 0xFC, 0);
    // SRP = 0: /WP has no control
    let mut r4 = rig_with(take_flash(&mut r3), false);
    write_sr(&mut r4, 0x01, 0x04);
    assert_eq!(sr1(&mut r4) & 0xFC, 0x04);
    // with QE = 1 the /WP pin is IO2: SRP = 1 does not lock
    write_sr(&mut r4, 0x31, 0x02);
    write_sr(&mut r4, 0x01, 0x80);
    assert_eq!(sr1(&mut r4) & 0x80, 0x80, "QE = 1: IO2 is not a protect input");
    write_sr(&mut r4, 0x01, 0x00);
    assert_eq!(sr1(&mut r4) & 0x80, 0);
    // SRL = 1 (SR2 bit 0): locked until a power cycle, whatever /WP does
    write_sr(&mut r4, 0x31, 0x03);
    assert_eq!(sr2(&mut r4) & 0x03, 0x03);
    let ign = r4.tgt.slave.ignored;
    wren(&mut r4);
    run(&mut r4, Xfer::out(&[0x01, 0x1C]));
    assert!(r4.tgt.slave.ignored > ign, "SRL = 1: Write Status Register ignored");
    wren(&mut r4);
    run(&mut r4, Xfer::out(&[0x50]));
    run(&mut r4, Xfer::out(&[0x01, 0x1C]));
    assert_eq!(sr1(&mut r4) & 0x1C, 0, "the volatile write is locked too");
    r4.tgt.slave.power_cycle();
    assert_eq!(sr2(&mut r4) & 0x01, 0, "a power cycle clears SRL");
    write_sr(&mut r4, 0x01, 0x1C);
    assert_eq!(sr1(&mut r4) & 0x1C, 0x1C);
    clean(&mut r4);
}

// ------------------------------------------------------------------------------------------------------------- non-volatile status bits

#[test]
fn volatile_write_is_lost_at_reset_nonvolatile_write_survives_a_power_cycle() {
    let mut r = rig();
    // 50h + 01h: a volatile write, no BUSY, WEL stays 0
    cmd(&mut r, 0x50);
    run(&mut r, Xfer::out(&[0x01, 0x14]));
    assert_eq!(sr1(&mut r), 0x14, "refreshed at once: BUSY 0, WEL 0");
    // a software reset restores the non-volatile values (8.2.5)
    cmd(&mut r, 0x66);
    cmd(&mut r, 0x99);
    assert_eq!(sr1(&mut r), 0x00);
    // 06h + 01h: non-volatile, BUSY for tW
    wren(&mut r);
    run(&mut r, Xfer::out(&[0x01, 0x14]));
    assert_eq!(sr1(&mut r) & 3, 1, "BUSY, WEL cleared");
    wait_idle(&mut r);
    assert_eq!(sr1(&mut r), 0x14);
    cmd(&mut r, 0x50);
    run(&mut r, Xfer::out(&[0x01, 0x00])); // volatile override
    assert_eq!(sr1(&mut r), 0x00);
    r.tgt.slave.power_cycle();
    assert_eq!(sr1(&mut r), 0x14, "the non-volatile bits are restored");
    // a two-byte 01h writes SR1 and SR2 (QE, CMP); 31h only SR2
    wren(&mut r);
    run(&mut r, Xfer::out(&[0x01, 0x00, 0x42]));
    wait_idle(&mut r);
    assert_eq!((sr1(&mut r), sr2(&mut r)), (0x00, 0x42));
    // SR3: WPS and the driver strength are writable, the reserved bits are not
    write_sr(&mut r, 0x11, 0xFF);
    assert_eq!(sr(&mut r, 0x15), 0x64);
    // BUSY ignores everything else
    wren(&mut r);
    run(&mut r, Xfer::out(&[0x01, 0x14]));
    let ign = r.tgt.slave.ignored;
    cmd(&mut r, 0x06);
    assert!(r.tgt.slave.ignored > ign);
    wait_idle(&mut r);
    clean(&mut r);
}

#[test]
fn persistence_image_keeps_array_security_registers_and_nonvolatile_status() {
    let mut r = rig();
    program(&mut r, 0x1234, &[0xDE, 0xAD]);
    program_sec(&mut r, 0x2000, 0x5A);
    write_sr(&mut r, 0x01, 0x28);
    write_sr(&mut r, 0x31, 0x09); // SRL and LB1
    cmd(&mut r, 0x50);
    run(&mut r, Xfer::out(&[0x11, 0x00])); // refused: SRL = 1; nothing volatile survives anyway
    let img = r.tgt.slave.image();
    let mut f = Flash::from_image(&img).expect("image");
    f.timing = timing();
    let mut r2 = rig_with(f, true);
    assert_eq!(read(&mut r2, 0x1234, 2), vec![0xDE, 0xAD]);
    assert_eq!(sr1(&mut r2), 0x28);
    assert_eq!(sr2(&mut r2), 0x08, "LB1 is kept, SRL (power supply lock-down) is not");
    let sec = run(&mut r2, Xfer { phases: vec![Phase::Out(with_addr(0x48, 0x2000), Width::Single), Phase::Dummy(8, Width::Single), Phase::In(1, Width::Single)] });
    assert_eq!(sec, vec![0x5A]);
    let mut want = img.clone();
    want[17] &= !1; // SR2 byte of the image: SRL does not survive a power cycle
    assert_eq!(r2.tgt.slave.image(), want, "an image of the restored device is the image without SRL");
    assert!(Flash::from_image(&img[..20]).is_err());
    let mut bad = img.clone();
    bad[0] = b'X';
    assert!(Flash::from_image(&bad).is_err());
    // an image taken during a cycle completes the cycle first
    let mut r3 = rig();
    wren(&mut r3);
    let mut v = with_addr(0x02, 0x100);
    v.push(0x3C);
    run(&mut r3, Xfer::out(&v));
    assert_eq!(sr1(&mut r3) & 1, 1);
    let mut f3 = Flash::from_image(&r3.tgt.slave.image()).expect("image");
    assert_eq!(f3.mem[0x100], 0x3C);
    assert_eq!(f3.image().len(), img.len());
    clean(&mut r);
}

// ------------------------------------------------------------------------------------------------------------- /HOLD

/// Drive a target by hand: SCLK / CS / IO values, mode 0 (sample on the rising edge, shift on the falling edge).
struct Hand {
    t: Ps,
    p: Pins,
}

impl Hand {
    fn new() -> Hand {
        Hand { t: 1_000 * NS, p: Pins { sclk: false, cs_n: true, io: 0b1100 } }
    }
    fn set(&mut self, t: &mut Target<Flash>, f: impl FnOnce(&mut Pins)) -> u8 {
        self.t += 10 * NS;
        f(&mut self.p);
        let l = t.eval(self.t, &self.p);
        l.val & l.oe
    }
    /// One clock pulse with IO0 = `d`; the lanes the target drives after the trailing edge (and its clock-to-output delay).
    fn clk(&mut self, t: &mut Target<Flash>, d: bool) -> u8 {
        self.set(t, |p| p.io = (p.io & !1) | u8::from(d));
        self.set(t, |p| p.sclk = true);
        self.set(t, |p| p.sclk = false);
        self.set(t, |_| {})
    }
    fn byte(&mut self, t: &mut Target<Flash>, v: u8) -> u8 {
        let mut last = 0;
        for i in (0..8).rev() {
            last = self.clk(t, (v >> i) & 1 == 1);
        }
        last
    }
    /// Read `n` bytes after the last address pulse `first` (the first output bit appears after that pulse's trailing edge):
    /// pull /HOLD LOW before output bit `hold_at.0` for `hold_at.1` junk pulses.
    fn read_bytes(&mut self, t: &mut Target<Flash>, first: u8, n: usize, hold_at: Option<(usize, usize)>) -> Vec<u8> {
        let mut bits = vec![(first >> 1) & 1];
        for j in 1..8 * n {
            if let Some((at, junk)) = hold_at
                && at == j
            {
                let prev = *bits.last().expect("a bit");
                assert_eq!(self.set(t, |p| p.io &= !8), 0, "the lanes are released while /HOLD is LOW");
                for k in 0..junk {
                    assert_eq!(self.clk(t, k % 2 == 0), 0, "SCLK pulses are ignored while /HOLD is LOW");
                }
                let back = self.set(t, |p| p.io |= 8);
                assert_eq!((back >> 1) & 1, prev, "the output resumes with the bit it was holding");
            }
            let l = self.clk(t, false);
            bits.push((l >> 1) & 1);
        }
        bits.chunks(8).map(|c| c.iter().fold(0u8, |a, b| (a << 1) | b)).collect()
    }
}

#[test]
fn hold_pauses_the_transfer_and_releases_the_lanes() {
    let mut fl = flash();
    fl.mem[..3].copy_from_slice(&[0xA5, 0x3C, 0x81]);
    let mut tc = TargetCfg::new(Mode::M0, false);
    tc.tco = 3 * NS;
    let mut t = Target::new(tc, fl);
    let mut h = Hand::new();
    h.set(&mut t, |p| p.cs_n = false);
    for b in [0x03, 0, 0] {
        h.byte(&mut t, b);
    }
    let first = h.byte(&mut t, 0);
    // /HOLD LOW before output bit 11 (inside byte 1) for 5 junk pulses: they must not move the output
    let got = h.read_bytes(&mut t, first, 3, Some((11, 5)));
    assert_eq!(got, vec![0xA5, 0x3C, 0x81]);
    h.set(&mut t, |p| p.cs_n = true);
    // the same without /HOLD gives the same bytes
    let mut f2 = flash();
    f2.mem[..3].copy_from_slice(&[0xA5, 0x3C, 0x81]);
    let mut t2 = Target::new(tc, f2);
    let mut h2 = Hand::new();
    h2.set(&mut t2, |p| p.cs_n = false);
    for b in [0x03, 0, 0] {
        h2.byte(&mut t2, b);
    }
    let first = h2.byte(&mut t2, 0);
    assert_eq!(h2.read_bytes(&mut t2, first, 3, None), got);
}

#[test]
fn hold_is_not_a_pin_with_qe_set() {
    // QE = 1: IO3 is data, LOW on it does not hold anything
    let mut fl = flash();
    fl.sr[1] |= 0x02;
    fl.mem[0] = 0xF0;
    let mut tc = TargetCfg::new(Mode::M0, false);
    tc.tco = 3 * NS;
    let mut t = Target::new(tc, fl);
    let mut h = Hand::new();
    h.set(&mut t, |p| p.cs_n = false);
    for b in [0x03, 0, 0] {
        h.byte(&mut t, b);
    }
    let first = h.byte(&mut t, 0);
    h.set(&mut t, |p| p.io &= !8);
    assert_eq!(h.read_bytes(&mut t, first, 1, None), vec![0xF0]);
}

// ------------------------------------------------------------------------------------------------------------- the controller's /HOLD and /WP

/// A read whose output is paused by /HOLD pulses driven by the controller, and a program whose data is interrupted the same way, give the bytes of
/// the uninterrupted transfers.
#[test]
fn controller_hold_phases_are_ignored_by_the_flash() {
    // 20 ns half period: /HOLD returns HIGH 10 ns after the falling edge, later than tCLQV, so the checker must time the resumed output from /HOLD
    let mut cc = ControllerCfg::new(Mode::M0, 20 * NS);
    cc.cs_idle = 100 * NS;
    let mut ck = CheckerCfg::w25q(Mode::M0);
    ck.min_period = 0;
    let mut tc = TargetCfg::new(Mode::M0, false);
    tc.tco = 3 * NS;
    let mut r = Rig::new(Controller::new(cc), Target::new(tc, flash()), Checker::new(ck));
    let data: Vec<u8> = (0..24u8).map(|i| i.wrapping_mul(37).wrapping_add(5)).collect();
    wren(&mut r);
    let mut prog = vec![0x02, 0x00, 0x10, 0x00];
    prog.extend_from_slice(&data[..10]);
    run(&mut r, Xfer { phases: vec![Phase::Out(prog, Width::Single), Phase::Hold(7), Phase::Out(data[10..].to_vec(), Width::Single)] });
    wait_idle(&mut r);
    let got = run(
        &mut r,
        Xfer { phases: vec![Phase::Out(vec![0x03, 0x00, 0x10, 0x00], Width::Single), Phase::In(5, Width::Single), Phase::Hold(9), Phase::In(11, Width::Single), Phase::Hold(2), Phase::In(8, Width::Single)] },
    );
    assert_eq!(got, data);
    assert!(r.chk.violations.is_empty(), "{:?}", r.chk.violations);
}

/// A /WP change after a Write Status Register instruction and one before it, with the guard times of the datasheet: no violation with SRP = 1, and
/// the same changes made closer than tSHWL / tWHSL are caught.
#[test]
fn controller_wp_changes_are_checked_against_chip_select() {
    for (after, setup, rule) in [(120 * NS, 40 * NS, None), (20 * NS, 40 * NS, Some(Rule::Tshwl)), (120 * NS, 5 * NS, Some(Rule::Twhsl))] {
        let mode = Mode::M0;
        let mut cc = ControllerCfg::new(mode, 10 * NS);
        cc.cs_idle = 100 * NS;
        cc.wp_idle = true;
        let mut ck = CheckerCfg::w25q(mode);
        ck.min_period = 0;
        ck.srp = true;
        let mut tc = TargetCfg::new(mode, false);
        tc.tco = 3 * NS;
        let mut r = Rig::new(Controller::new(cc), Target::new(tc, flash()), Checker::new(ck));
        // SRP = 1 with /WP HIGH, then /WP LOW straight after the write (a), then the write that is refused with /WP LOW (b: /WP raised between the WREN and it)
        wren(&mut r);
        run(&mut r, Xfer::out(&[0x01, 0x9C]));
        r.ctrl.set_wp(r.t, false, after, setup);
        r.run(r.t + MS);
        wait_idle(&mut r);
        assert_eq!(sr1(&mut r) & 0x9C, 0x9C);
        wren(&mut r);
        r.ctrl.set_wp(r.t, true, after, setup);
        run(&mut r, Xfer::out(&[0x01, 0x00]));
        wait_idle(&mut r);
        assert_eq!(sr1(&mut r) & 0x9C, 0, "/WP HIGH: the write went through");
        let got: Vec<Rule> = r.chk.violations.iter().map(|v| v.rule).collect();
        match rule {
            None => assert!(got.is_empty(), "{:?}", r.chk.violations),
            Some(rule) => assert!(got.contains(&rule), "{rule:?} not reported: {:?}", r.chk.violations),
        }
    }
}
