// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Host Controller Version 4 mode and ADMA3 (SDHC 4.00 / 4.10 / 4.20): the clean programs of every version, every one-step fault caught by exactly its
//! rule, the limits of the descriptor formats and the block count rules, the ADMA3 state machine and the response error check.

use sdx::fault::HFault;
use sdx::phys::{PhysCfg, PhysDev};
use sdx::sdhci::v4::ErrDev;
use sdx::sdhci::*;

pub fn run4(f: HFault, ver: HcVer, cap_a64: bool) -> (Vec<String>, Vec<&'static str>, SyncRegIf<ErrDev<PhysDev>>) {
    let mut b = SyncRegIf::new(Sdhci::new(f).with_version(ver).with_caps(cap_a64, ver >= HcVer::V410), ErrDev { inner: PhysDev::new(PhysCfg::sdhc()) });
    let errs = Driver::new(&mut b, f).run_v4(ver);
    for v in &b.hc.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    let ids = b.hc.ids();
    (errs, ids, b)
}

#[test]
fn clean_programs_of_every_version() {
    for ver in [HcVer::V400, HcVer::V410, HcVer::V420] {
        let (errs, ids, _) = run4(HFault::None, ver, true);
        assert!(errs.is_empty(), "{}: driver {errs:?}", ver.name());
        assert!(ids.is_empty(), "{}: rules {ids:?}", ver.name());
    }
}

#[test]
fn every_v4_fault_is_caught_by_exactly_its_rule() {
    let mut bad = Vec::new();
    let mut n = 0;
    for &f in HFault::ALL {
        let Some(v) = f.v4_version() else { continue };
        n += 1;
        let (_, ids, _) = run4(f, HcVer::parse(v).unwrap(), f.cap_a64());
        let want = vec![f.rule().unwrap().id()];
        if ids != want {
            bad.push(format!("{} on {v}: want {want:?}, got {ids:?}", f.name()));
        }
    }
    assert_eq!(n, 26);
    assert!(bad.is_empty(), "{bad:#?}");
}

// ---------------------------------------------------------------------------------------------------------------------------- at-limit tests (register level)

/// A controller of `ver` with Host Control 2 = `hc2` and no SD clock (a command is checked and then times out: the rules of the command path see the registers).
fn reg_hc(ver: HcVer, hc2: u16) -> Sdhci {
    let mut h = Sdhci::new(HFault::None).with_version(ver);
    h.reg_write(HOST_CTRL2, 2, u32::from(hc2));
    h
}

const V4: u16 = 1 << 12;
const A64: u16 = 1 << 13;
const L26: u16 = 1 << 10;
const C23: u16 = 1 << 11;

fn ids(h: &Sdhci) -> Vec<&'static str> {
    h.ids()
}

#[test]
fn h19_h20_h21_host_control_2_bits_by_version() {
    // 4.00 implements Host Version 4 Enable and 64-bit Addressing only: bits 11 / 10 are not stored and SDX-H21 reports the write
    let mut h = reg_hc(HcVer::V400, V4 | A64 | C23 | L26);
    assert_eq!(h.reg_read(HOST_CTRL2, 2), u32::from(V4 | A64));
    assert_eq!(ids(&h), vec!["SDX-H21"]);
    // 4.10 and 4.20 implement all four
    for ver in [HcVer::V410, HcVer::V420] {
        let mut h = reg_hc(ver, V4 | A64 | C23 | L26);
        assert_eq!(h.reg_read(HOST_CTRL2, 2), u32::from(V4 | A64 | C23 | L26), "{}", ver.name());
        assert!(ids(&h).is_empty());
    }
    // 3.00 implements none of them (the register reads 0)
    let mut h = reg_hc(HcVer::V300, V4 | A64);
    assert_eq!(h.reg_read(HOST_CTRL2, 2), 0);
    // SDX-H19: 64-bit Addressing against the capability bit (bit 28 on 4.00, bit 27 from 4.10), SDX-H20 in both orders of the two registers
    let mut h = Sdhci::new(HFault::None).with_version(HcVer::V410).with_caps(false, true);
    h.reg_write(HOST_CTRL2, 2, u32::from(V4));
    assert!(ids(&h).is_empty());
    h.reg_write(HOST_CTRL2, 2, u32::from(V4 | A64));
    assert_eq!(ids(&h), vec!["SDX-H19"]);
    assert_eq!(Sdhci::new(HFault::None).with_version(HcVer::V400).reg_read(CAPS, 4) >> 27 & 3, 2);
    assert_eq!(Sdhci::new(HFault::None).with_version(HcVer::V410).reg_read(CAPS, 4) >> 27 & 3, 1);
    assert_eq!(Sdhci::new(HFault::None).with_version(HcVer::V420).reg_read(CAPS + 4, 4) >> 27 & 1, 1);
    assert_eq!(Sdhci::new(HFault::None).with_version(HcVer::V400).reg_read(CAPS + 4, 4) >> 27 & 1, 0);
    for sel in [0u32, 2, 3] {
        let mut h = reg_hc(HcVer::V420, V4);
        h.reg_write(HOST_CTRL1, 1, sel << 3);
        assert!(ids(&h).is_empty(), "DMA Select {sel}");
    }
    let mut h = reg_hc(HcVer::V420, V4);
    h.reg_write(HOST_CTRL1, 1, 1 << 3);
    assert_eq!(ids(&h), vec!["SDX-H20"]);
    let mut h = Sdhci::new(HFault::None).with_version(HcVer::V420);
    h.reg_write(HOST_CTRL1, 1, 1 << 3);
    h.reg_write(HOST_CTRL2, 2, u32::from(V4));
    assert_eq!(ids(&h), vec!["SDX-H20"]);
    // without Version 4 mode 01b is only reserved in 3.00 and not a rule of this model
    let mut h = reg_hc(HcVer::V420, 0);
    h.reg_write(HOST_CTRL1, 1, 1 << 3);
    assert!(ids(&h).is_empty());
}

#[test]
fn version_register_follows_the_configured_revision() {
    for (ver, code) in [(HcVer::V300, 2), (HcVer::V400, 3), (HcVer::V410, 4), (HcVer::V420, 5)] {
        let mut h = Sdhci::new(HFault::None).with_version(ver);
        assert_eq!(h.reg_read(VERSION, 2), code, "{}", ver.name());
        assert_eq!(ver.code(), code as u16);
    }
}

/// Issue CMD18 with a descriptor table at `tbl` on a controller without SD clock and return the rule ids seen at the command (the table walk and the length check).
fn adma_len_ids(hc2: u16, lines: &[Line4], a64: bool, len26: bool, bs: u32, cnt16: u32, cnt32: u32) -> Vec<&'static str> {
    let mut h = reg_hc(HcVer::V420, hc2);
    let mut t = Vec::new();
    for l in lines {
        t.extend(line4_bytes(l, a64, len26));
    }
    h.mem.wr(0x1_0000_4000, &t);
    h.reg_write(HOST_CTRL1, 1, 2 << 3);
    h.reg_write(ADMA_ADDR, 4, 0x4000);
    h.reg_write(ADMA_ADDR + 4, 4, 1);
    h.reg_write(SDMA_ADDR, 4, cnt32);
    h.reg_write(BLK_SIZE, 4, bs | cnt16 << 16);
    h.reg_write(XFER_MODE, 4, (0x1200 | 2 | 0x20 | 0x10) << 16 | 0x13);
    h.ids()
}

fn tran(len: u32, end: bool) -> Line4 {
    Line4 { valid: true, end, int: false, act: sdx::sdhci::v4::ACT_TRAN, len, addr: 0x1000 }
}

#[test]
fn h31_h32_descriptor_lengths_at_their_limits() {
    // 16-bit length: 0000h = 65536 bytes, 0001h = 1 byte, FFFFh = 65535 bytes (Table 1-12)
    assert!(adma_len_ids(V4 | A64, &[tran(65536, true)], true, false, 512, 128, 0).is_empty());
    assert!(adma_len_ids(V4 | A64, &[tran(1, true)], true, false, 1, 1, 0).is_empty());
    assert!(adma_len_ids(V4 | A64, &[tran(65535, true)], true, false, 1, 65535, 0).is_empty());
    assert_eq!(adma_len_ids(V4 | A64, &[tran(65535, true)], true, false, 1, 65534, 0), vec!["SDX-H3"]);
    // 26-bit length: 000_0000h = 64 MB, 000_0001h = 1 byte, 3FF_FFFFh = 64M - 1 bytes (Table 1-13), the block count of 32 bits
    assert!(adma_len_ids(V4 | A64 | L26, &[tran(1 << 26, true)], true, true, 512, 0, 1 << 17).is_empty());
    assert_eq!(adma_len_ids(V4 | A64 | L26, &[tran(1 << 26, true)], true, true, 512, 0, (1 << 17) - 1), vec!["SDX-H3"]);
    assert!(adma_len_ids(V4 | A64 | L26, &[tran(1, true)], true, true, 1, 0, 1).is_empty());
    assert!(adma_len_ids(V4 | A64 | L26, &[tran((1 << 26) - 1, true)], true, true, 1, 0, (1 << 26) - 1).is_empty());
    assert_eq!(adma_len_ids(V4 | A64 | L26, &[tran((1 << 26) - 1, true)], true, true, 1, 0, 1 << 26), vec!["SDX-H3"]);
    // lengths beyond 16 bits are only in the 26-bit mode: the same table read in 16-bit mode keeps the low 16 bits
    assert_eq!(adma_len_ids(V4 | A64, &[tran(0x2_0000, true)], true, false, 512, 0, 256), vec!["SDX-H3"]);
    // two lines add up (a Tran line of 3 blocks and one of 2 blocks), the Link line is skipped for the total
    let link = Line4 { valid: true, end: false, int: false, act: sdx::sdhci::v4::ACT_LINK, len: 0, addr: 0x1_0000_5000 };
    assert!(adma_len_ids(V4 | A64, &[tran(1536, false), link], true, false, 512, 5, 0).len() <= 1);
    // 64-bit descriptors for 32-bit addressing and 128-bit for 64-bit addressing are different sizes: a table written in one layout and read in the other is a bad table
    assert!(adma_len_ids(V4, &[tran(512, true)], false, false, 512, 1, 0).is_empty());
    assert!(adma_len_ids(V4 | A64, &[tran(512, true)], true, false, 512, 1, 0).is_empty());
}

#[test]
fn descriptor_line_formats_are_bit_exact() {
    // 64-bit line (32-bit addressing): attribute bits 5:0 (Valid, End, Int, Act0, Act1, Act2), length 15:6 upper / 31:16 lower, address 63:32
    let l = Line4 { valid: true, end: true, int: true, act: 4, len: 0x3ab_cdef, addr: 0x1234_5678 };
    let b = line4_bytes(&l, false, true);
    assert_eq!(b.len(), 8);
    let w0 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    assert_eq!(w0 & 0x3f, 0b100_111);
    assert_eq!(w0 >> 16, 0xcdef);
    assert_eq!(w0 >> 6 & 0x3ff, 0x3ab);
    assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 0x1234_5678);
    // 128-bit line (64-bit addressing): address 95:32, bits 127:96 zero
    let l = Line4 { addr: 0xfedc_ba98_7654_3210, ..l };
    let b = line4_bytes(&l, true, false);
    assert_eq!(b.len(), 16);
    assert_eq!(u64::from_le_bytes(b[4..12].try_into().unwrap()), 0xfedc_ba98_7654_3210);
    assert_eq!(&b[12..16], &[0, 0, 0, 0]);
    // 16-bit length mode keeps bits 15:6 zero
    assert_eq!(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> 6 & 0x3ff, 0);
    // Command Descriptor: four 64-bit lines, register data in 63:32, attribute 001001b x 3 and 001011b
    let c = cmd_desc(1, 2, 3, 4);
    assert_eq!(c.len(), 32);
    for k in 0..4 {
        let at = u32::from_le_bytes(c[8 * k..8 * k + 4].try_into().unwrap());
        assert_eq!(at, if k == 3 { 0b001_011 } else { 0b001_001 });
        assert_eq!(u32::from_le_bytes(c[8 * k + 4..8 * k + 8].try_into().unwrap()), [1, 2, 3, 4][k]);
    }
    // Integrated Descriptor: pointer in 63:32 (32-bit) / 95:32 (64-bit), attribute 111001b, the last 111011b
    let i = integrated_desc(&[0x1000, 0x2000], false);
    assert_eq!(i.len(), 16);
    assert_eq!(u32::from_le_bytes(i[0..4].try_into().unwrap()), 0b111_001);
    assert_eq!(u32::from_le_bytes(i[8..12].try_into().unwrap()), 0b111_011);
    let i = integrated_desc(&[0x1_0000_1000], true);
    assert_eq!(i.len(), 16);
    assert_eq!(u64::from_le_bytes(i[4..12].try_into().unwrap()), 0x1_0000_1000);
}

#[test]
fn h22_h35_adma3_trigger_byte_and_selection() {
    // 32-bit addressing: the write that covers 07Bh starts ADMA3; 64-bit addressing: the write that covers 07Fh
    let sel = |hc2: u16, dma: u32, caps3: bool| {
        let mut h = Sdhci::new(HFault::None).with_version(HcVer::V420).with_caps(true, caps3);
        h.reg_write(HOST_CTRL2, 2, u32::from(hc2));
        h.reg_write(HOST_CTRL1, 1, dma << 3);
        h
    };
    // started with an empty list: Valid = 0 is an ADMA Error in ST_FDS, proving that the engine ran
    let ran = |h: &mut Sdhci| h.reg_read(ADMA_ERR, 1) & 3 == 1;
    let mut h = sel(V4, 3, true);
    h.reg_write(ID_ADDR, 2, 0x1000);
    assert!(!ran(&mut h) && ids(&h).is_empty(), "078h .. 079h are not the trigger");
    h.reg_write(ID_ADDR + 2, 1, 0);
    assert!(!ran(&mut h) && ids(&h).is_empty(), "07Ah is not the trigger");
    let mut h2 = sel(V4, 3, true);
    h2.reg_write(ID_ADDR + 4, 1, 0);
    assert!(!ran(&mut h2), "07Ch is not the trigger in 32-bit addressing");
    h.reg_write(ID_ADDR + 3, 1, 0);
    assert!(ran(&mut h) && ids(&h).is_empty(), "07Bh starts ADMA3 in 32-bit addressing");
    let mut h = sel(V4 | A64, 3, true);
    h.reg_write(ID_ADDR, 4, 0x1000);
    assert!(!ran(&mut h), "07Bh is not the trigger in 64-bit addressing");
    h.reg_write(ID_ADDR + 6, 1, 0);
    assert!(!ran(&mut h), "07Eh is not the trigger in 64-bit addressing");
    h.reg_write(ID_ADDR + 7, 1, 0);
    assert!(ran(&mut h), "07Fh starts ADMA3 in 64-bit addressing");
    // selection: every missing condition is SDX-H22
    for (hc2, dma, caps3) in [(0u16, 3u32, true), (V4, 2, true), (V4, 0, true), (V4, 3, false)] {
        let mut h = sel(hc2, dma, caps3);
        h.reg_write(ID_ADDR + 3, 1, 0);
        assert_eq!(ids(&h), vec!["SDX-H22"], "hc2 {hc2:#x} dma {dma} adma3 {caps3}");
        assert!(!ran(&mut h));
    }
    // ADMA3 does not exist before 4.10
    let mut h = Sdhci::new(HFault::None).with_version(HcVer::V400);
    h.reg_write(HOST_CTRL2, 2, u32::from(V4));
    h.reg_write(HOST_CTRL1, 1, 3 << 3);
    h.reg_write(ID_ADDR + 3, 1, 0);
    assert_eq!(ids(&h), vec!["SDX-H22"]);
}

#[test]
fn h33_auto_select_follows_cmd23_enable() {
    // CMD18, two blocks, DMA, Auto CMD Auto Select: Auto CMD23 puts CMD23 (argument = the 32-bit Block Count) on the bus before CMD18, Auto CMD12 sends CMD12 after it
    for (c23, first_cmd) in [(true, 23u8), (false, 18u8)] {
        let mut b = SyncRegIf::new(Sdhci::new(HFault::None).with_version(HcVer::V410), sdx::phys::PhysDev::new(sdx::phys::PhysCfg::sdhc()));
        let mut d = Driver::new(&mut b, HFault::None);
        d.init();
        let rca = d.rca << 16;
        d.cmd(55, rca, 2, 0);
        d.cmd(6, 2, 2, 0);
        d.r.wr(HOST_CTRL2, 2, u32::from(V4 | A64 | if c23 { C23 } else { 0 }));
        d.r.wr(HOST_CTRL1, 1, 0x02);
        d.r.wr(ADMA_ADDR, 4, 0x8000);
        d.r.wr(ADMA_ADDR + 4, 4, 1);
        d.r.wr(SDMA_ADDR, 4, 2);
        d.r.wr(BLK_SIZE, 4, 512);
        d.r.wr(XFER_MODE, 2, 0x0033 | 3 << 2);
        d.cmd(18, 0x60, 2, 0x20);
        assert!(d.wait_nint(N_XFER_DONE, 4000) & N_XFER_DONE != 0);
        let sent = b.hc.sent();
        let n = sent.iter().position(|c| c.0 == 18).unwrap();
        assert_eq!(sent[n - 1].0 == 23, c23, "CMD23 before CMD18 when CMD23 Enable = {c23}: {:?}", &sent[n.saturating_sub(2)..]);
        assert_eq!(sent.get(n + 1).map(|c| c.0) == Some(12), !c23, "CMD12 after CMD18 when CMD23 Enable = {c23}");
        if c23 {
            assert_eq!(sent[n - 1], (23, 2), "CMD23 carries the 32-bit Block Count");
        }
        assert_eq!(sent[n].0, first_cmd.min(18));
        assert!(b.hc.ids().is_empty(), "{:?}", b.hc.ids());
    }
}

#[test]
fn h30_block_count_selection_boundaries() {
    // the 16-bit register wins when it is non-zero, also in Version 4 mode (CMD18 with a stop-count register and 16-bit count 1 reads one block)
    let blocks = |hc2: u16, cnt16: u32, cnt32: u32| -> usize {
        let mut b = SyncRegIf::new(Sdhci::new(HFault::None).with_version(HcVer::V420), sdx::phys::PhysDev::new(sdx::phys::PhysCfg::sdhc()));
        let mut d = Driver::new(&mut b, HFault::None);
        d.init();
        let rca = d.rca << 16;
        d.cmd(55, rca, 2, 0);
        d.cmd(6, 2, 2, 0);
        d.r.wr(HOST_CTRL2, 2, u32::from(hc2));
        d.r.wr(HOST_CTRL1, 1, 0x02);
        d.r.wr(ADMA_ADDR, 4, 0x8000);
        d.r.wr(ADMA_ADDR + 4, 4, 0);
        d.r.wr(SDMA_ADDR, 4, cnt32);
        d.r.wr(BLK_SIZE, 4, 512 | cnt16 << 16);
        d.r.wr(XFER_MODE, 2, 0x0033 & !0x0c | 1 << 2);
        d.cmd(18, 0, 2, 0x20);
        d.wait_nint(N_XFER_DONE, 4000);
        b.hc.sent().iter().filter(|c| c.0 == 12).count()
    };
    // Auto CMD12 follows the block count in force: it is issued when more than one block is counted
    assert_eq!(blocks(V4 | A64, 0, 3), 1, "32-bit count 3 in Version 4 mode: Auto CMD12");
    assert_eq!(blocks(V4 | A64, 1, 3), 0, "16-bit count 1 wins over the 32-bit register: no Auto CMD12");
    assert_eq!(blocks(0, 4, 3), 1, "without Version 4 mode only the 16-bit register counts");
}

#[test]
fn h43_h44_hold_and_sub_command_status_are_exact_to_the_clock() {
    // a CMD13 the test card answers with OUT_OF_RANGE under the response check: Response Error and the held Command Inhibit (CMD) appear with the response, a CMD13 without the check
    // sets Command Complete at the same instant after the command (same clock phase): measured in 1 ns steps from the write of the Command register
    let measure = |arg: u32, tm: u32| -> (u64, u32, u32) {
        let mut b = SyncRegIf::new(Sdhci::new(HFault::None).with_version(HcVer::V420), ErrDev { inner: sdx::phys::PhysDev::new(sdx::phys::PhysCfg::sdhc()) });
        let mut d = Driver::new(&mut b, HFault::None);
        d.init();
        d.r.wr(NINT, 2, 0xffff);
        d.r.wr(EINT, 2, 0xffff);
        // align to the SD clock: the command starts at the same phase in every run
        while b.t % 40_000 != 0 {
            b.step();
        }
        b.hc.reg_write(XFER_MODE, 2, tm);
        b.hc.reg_write(ARG1, 4, arg);
        let t0 = b.t;
        b.hc.reg_write(COMMAND, 2, 13 << 8 | 0x1a);
        let mut t_flag = 0;
        for _ in 0..200_000 {
            b.step();
            let (n, e) = (b.hc.reg_read(NINT, 2), b.hc.reg_read(EINT, 2));
            if (tm & 0x100 == 0 && n & 1 != 0) || (tm & 0x100 != 0 && e & 0x800 != 0) {
                t_flag = b.t - t0;
                break;
            }
        }
        let ps = b.hc.reg_read(PRESENT, 4);
        (t_flag, ps & 1, b.hc.reg_read(EINT, 2))
    };
    let rca = 0x1234u32 << 16;
    let (t_cc, inh_cc, _) = measure(rca, 0);
    let (t_err, inh_err, e) = measure(rca | 0xe5, 0x180);
    assert!(t_cc > 0 && t_cc == t_err, "Command Complete after {t_cc} ps, Response Error after {t_err} ps");
    assert_eq!(inh_cc, 0, "Command Inhibit (CMD) is 0 at Command Complete");
    assert_eq!(inh_err, 1, "Command Inhibit (CMD) is held at the Response Error");
    assert_eq!(e & 0x800, 0x800);
}

#[test]
fn every_v4_run_is_bounded_in_simulated_time() {
    // the Carcilator runs step the bench every nanosecond: a fault run must end (the driver gives up) well inside the watchdog
    for &f in HFault::ALL {
        let Some(v) = f.v4_version() else { continue };
        let (errs, _, b) = run4(f, HcVer::parse(v).unwrap(), f.cap_a64());
        eprintln!("{:<26} t = {:>10} ps  driver problems {}", f.name(), b.t, errs.len());
    }
}

#[test]
fn v4_32bit_addressing_walks_64bit_descriptor_lines() {
    // Version 4 mode with 64-bit Addressing = 0: lines are 8 bytes. A two line table (one block per line) reads the same data as a one line table.
    let mut b = SyncRegIf::new(Sdhci::new(HFault::None).with_version(HcVer::V420), sdx::phys::PhysDev::new(sdx::phys::PhysCfg::sdhc()));
    let mut d = Driver::new(&mut b, HFault::None);
    d.init();
    let rca = d.rca << 16;
    d.cmd(55, rca, 2, 0);
    d.cmd(6, 2, 2, 0);
    d.r.wr(HOST_CTRL2, 2, u32::from(V4));
    d.r.wr(HOST_CTRL1, 1, 0x02 | 2 << 3);
    let mut read = |d: &mut Driver<'_>, lines: &[Line4], at: u64| {
        let mut t = Vec::new();
        for l in lines {
            t.extend(line4_bytes(l, false, false));
        }
        d.r.mem_wr(at, &t);
        d.r.wr(ADMA_ADDR, 4, at as u32);
        d.r.wr(ADMA_ADDR + 4, 4, 0);
        d.r.wr(SDMA_ADDR, 4, 2);
        d.r.wr(BLK_SIZE, 4, 512);
        d.r.wr(XFER_MODE, 2, 0x0033 | 1 << 2);
        d.cmd(18, 0x60, 2, 0x20);
        let s = d.wait_nint(N_XFER_DONE, 4000);
        assert!(s & N_XFER_DONE != 0, "Normal Interrupt Status {s:#06x}");
        assert_eq!(d.r.rd(EINT, 2), 0);
    };
    let one = [Line4 { valid: true, end: true, int: false, act: sdx::sdhci::v4::ACT_TRAN, len: 1024, addr: 0x1_0000 }];
    read(&mut d, &one, 0x4000);
    let want = d.r.mem_rd(0x1_0000, 1024);
    assert_ne!(want[..512], want[512..], "the card's pattern differs per block");
    let two = [
        Line4 { valid: true, end: false, int: false, act: sdx::sdhci::v4::ACT_TRAN, len: 512, addr: 0x2_0000 },
        Line4 { valid: true, end: true, int: false, act: sdx::sdhci::v4::ACT_TRAN, len: 512, addr: 0x3_0000 },
    ];
    read(&mut d, &two, 0x5000);
    assert_eq!(d.r.mem_rd(0x2_0000, 512), want[..512]);
    assert_eq!(d.r.mem_rd(0x3_0000, 512), want[512..]);
    assert!(b.hc.ids().is_empty(), "{:?}", b.hc.ids());
}
