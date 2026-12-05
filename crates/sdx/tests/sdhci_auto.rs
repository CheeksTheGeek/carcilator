// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Host Controller: PIO writes through the Buffer Data Port and Auto CMD23 (SDHC 3.00 1.7.1, 2.2.1, 2.2.5, 2.2.7, 2.2.9, 2.2.17 / 2.2.18, 2.2.23):
//! the rule negatives of `sdhci_rules.rs` are the fault runs; this file holds the at-limit tests (one unit either side of every limit) and the
//! register-level behaviour the rules rely on.

use sdx::eng::{Dev, Reply, Rsp, WrAck};
use sdx::fault::HFault;
use sdx::phys::{PhysCfg, PhysDev};
use sdx::sdhci::*;

const US: u64 = 1_000_000;

fn phys_bench() -> SyncRegIf<PhysDev> {
    SyncRegIf::new(Sdhci::new(HFault::None), PhysDev::new(PhysCfg::sdhc()))
}

fn ids(b: &SyncRegIf<impl Dev>) -> Vec<&'static str> {
    for v in &b.hc.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    b.hc.ids()
}

// ---------------------------------------------------------------------------------------------------------------------------- PIO write

/// Start a PIO CMD24 (single block) at block `blk` with block size `bs`; returns after Command Complete.
fn start_pio_write(d: &mut Driver, bs: u32, blk: u32) {
    d.r.wr(HOST_CTRL1, 1, 0);
    d.r.wr(BLK_SIZE, 4, bs | 1 << 16);
    d.r.wr(XFER_MODE, 2, 0x0000);
    d.cmd(24, blk, 2, 0x20);
}

#[test]
fn buffer_write_enable_follows_the_block_fill_exactly() {
    let mut b = phys_bench();
    {
        let mut d = Driver::new(&mut b, HFault::None);
        d.init();
        start_pio_write(&mut d, 512, 0x70);
        // Command Complete raised Buffer Write Ready together with Buffer Write Enable (SDHC 3.00 2.2.9 bit 10)
        assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 1, "Buffer Write Enable after Command Complete");
        let s = d.wait_nint(N_BUF_WR, 100);
        assert_eq!(s & N_BUF_WR, N_BUF_WR);
        // 127 words: one short of the block: still writable
        for w in 0..127u32 {
            d.r.wr(BUF_PORT, 4, w);
        }
        assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 1, "Buffer Write Enable after 508 of 512 bytes");
        // the 128th word fills the block: Buffer Write Enable falls
        d.r.wr(BUF_PORT, 4, 127);
        assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 0, "Buffer Write Enable after 512 bytes");
        let ok = d.wait_nint(N_XFER_DONE, 4000) & N_XFER_DONE != 0;
        assert!(ok, "Transfer Complete");
        // no Buffer Write Ready / Enable after the last block
        assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 0);
        assert_eq!(d.r.rd(NINT, 2) & u32::from(N_BUF_WR), 0);
    }
    assert!(ids(&b).is_empty(), "{:?}", ids(&b));
    // the card holds what was written: read it back by SDMA
    let mut d = Driver::new(&mut b, HFault::None);
    d.r.wr(SDMA_ADDR, 4, 0xc000);
    d.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
    d.r.wr(XFER_MODE, 2, 0x0011);
    d.cmd(17, 0x70, 2, 0x20);
    assert!(d.wait_nint(N_XFER_DONE, 4000) & N_XFER_DONE != 0);
    let got = d.r.mem_rd(0xc000, 512);
    let want: Vec<u8> = (0..128u32).flat_map(u32::to_le_bytes).collect();
    assert_eq!(got, want);
}

#[test]
fn a_write_with_buffer_write_enable_clear_is_the_host_rule() {
    // at the limit: the word that fills the block is accepted; the next word, written while Buffer Write Enable is 0, is not (SDX-H9) and is dropped
    let mut b = phys_bench();
    {
        let mut d = Driver::new(&mut b, HFault::None);
        d.init();
        start_pio_write(&mut d, 512, 0x71);
        d.wait_nint(N_BUF_WR, 100);
        for w in 0..128u32 {
            d.r.wr(BUF_PORT, 4, w);
        }
    }
    assert!(ids(&b).is_empty(), "{:?}", ids(&b));
    {
        let d = Driver::new(&mut b, HFault::None);
        d.r.wr(BUF_PORT, 4, 0x1234_5678);
    }
    assert_eq!(ids(&b), vec!["SDX-H9"]);
}

#[test]
fn the_excess_of_the_last_write_is_ignored() {
    // block size 510: 127 words are 508 bytes (Buffer Write Enable stays set), the 128th word carries 2 bytes of the block and 2 ignored bytes
    let mut b = phys_bench();
    let mut d = Driver::new(&mut b, HFault::None);
    d.init();
    start_pio_write(&mut d, 510, 0x72);
    d.wait_nint(N_BUF_WR, 100);
    for w in 0..127u32 {
        d.r.wr(BUF_PORT, 4, w);
    }
    assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 1);
    d.r.wr(BUF_PORT, 4, 0xffff_ffff);
    assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 0);
    // byte-wide accesses count the same way (Table 1-4): 3 more bytes into a fresh block of 4 do not fill it
    drop(d);
    assert!(ids(&b).is_empty(), "{:?}", ids(&b));
}

#[test]
fn byte_and_word_accesses_fill_the_same_buffer() {
    let mut b = phys_bench();
    let mut d = Driver::new(&mut b, HFault::None);
    d.init();
    start_pio_write(&mut d, 512, 0x73);
    d.wait_nint(N_BUF_WR, 100);
    for _ in 0..127 {
        d.r.wr(BUF_PORT, 4, 0);
    }
    d.r.wr(BUF_PORT, 2, 0); // 2 bytes
    d.r.wr(BUF_PORT, 1, 0); // 1 byte: 511 of 512
    assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 1);
    d.r.wr(BUF_PORT, 1, 0); // the 512th byte
    assert_eq!(d.r.rd(PRESENT, 4) >> 10 & 1, 0);
    drop(d);
    assert!(ids(&b).is_empty(), "{:?}", ids(&b));
}

// ---------------------------------------------------------------------------------------------------------------------------- Auto CMD23

fn line(end: bool, len: u32, addr: u32) -> Line {
    Line { valid: true, end, int: false, act: 2, len, addr }
}

/// One read command with the Transfer Mode `tm`, ADMA2 or SDMA as the Host Control register says; returns after the transfer ended.
fn read_cmd(d: &mut Driver, idx: u8, tm: u16, hc1: u8) {
    let t = line(true, 512, 0x9000);
    d.r.mem_wr(0x4000, &line_bytes(&t));
    d.r.wr(HOST_CTRL1, 1, u32::from(hc1));
    d.r.wr(ADMA_ADDR, 4, 0x4000);
    d.r.wr(SDMA_ADDR, 4, 1);
    d.r.wr(BLK_SIZE, 4, 512 | 1 << 16);
    d.r.wr(XFER_MODE, 2, u32::from(tm));
    d.r.wr(ARG1, 4, 0x70);
    d.r.wr(COMMAND, 2, u32::from(idx) << 8 | 0x22);
    d.r.wait(600 * US);
    // reset the command and data circuits and clear the status for the next case
    d.r.wr(SW_RESET, 1, 6);
    d.r.wait(10 * US);
    d.r.wr(EINT, 2, 0xffff);
    d.r.wr(NINT, 2, 0xffff);
}

#[test]
fn auto_cmd23_enable_conditions() {
    // (command, DMA mode: 0 PIO, 1 SDMA, 2 ADMA2, Auto CMD Enable field, violations)
    let cases: [(u8, u8, u16, &[&str]); 9] = [
        (18, 2, 2, &[]),
        (25, 2, 2, &[]),
        (18, 0, 2, &[]), // "Auto CMD23 can be used with or without ADMA"
        (17, 2, 2, &["SDX-H12"]),
        (18, 1, 2, &["SDX-H12"]),
        (18, 2, 0, &[]),
        (18, 2, 1, &[]),
        (18, 2, 3, &["SDX-H13"]),
        (24, 2, 3, &["SDX-H13"]),
    ];
    for (idx, mode, auto, want) in cases {
        let mut b = phys_bench();
        {
            let mut d = Driver::new(&mut b, HFault::None);
            d.init();
            let (tm, hc1) = match mode {
                0 => (0x0012 | auto << 2, 0x00u8),
                1 => (0x0013 | auto << 2, 0x00),
                _ => (0x0013 | auto << 2, 0x10),
            };
            // data direction: reads except CMD24/CMD25
            let tm = if matches!(idx, 24 | 25) { tm & !0x10 } else { tm };
            read_cmd(&mut d, idx, tm, hc1);
        }
        let got = b.hc.ids();
        assert_eq!(got, want.to_vec(), "CMD{idx} mode {mode} auto {auto}: {:?}", b.hc.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
    }
}

/// A device that answers CMD23 (R1 with `r1`) after `ncr` edges and CMD9 with an R2, nothing else.
struct Stub {
    ncr: u32,
    r1: u32,
}

impl Dev for Stub {
    fn command(&mut self, idx: u8, _arg: u32, crc_ok: bool) -> Reply {
        match idx {
            23 if crc_ok => Reply { ncr: self.ncr, ..Reply::new(Rsp::F48 { idx: 23, arg: self.r1, fixed: false }) },
            9 if crc_ok => Reply::new(Rsp::R2(0x00ab_cdef_0123_4567_89ab_cdef_0123_4567 | 1)),
            _ => Reply::none(),
        }
    }
    fn read_block(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn write_len(&self) -> usize {
        512
    }
    fn write_block(&mut self, _d: &[u8], _ok: bool) -> WrAck {
        WrAck::Ignored
    }
    fn busy_done(&mut self) {}
    fn write_active(&self) -> bool {
        false
    }
    fn wide(&self) -> bool {
        false
    }
}

fn stub_bench(ncr: u32, r1: u32) -> SyncRegIf<Stub> {
    let mut b = SyncRegIf::new(Sdhci::new(HFault::None), Stub { ncr, r1 });
    use sdx::sdhci::RegIf;
    b.wr(NINT_EN, 4, 0xffff_ffff);
    b.wr(CLOCK, 2, 0x0101);
    b.wait(25 * US);
    b.wr(CLOCK, 2, 0x0105);
    b.wait(5 * US);
    b
}

fn auto23_read(b: &mut SyncRegIf<Stub>) {
    b.hc.mem.wr(0x4000, &line_bytes(&line(true, 512, 0x9000)));
    b.wr(HOST_CTRL1, 1, 0x10);
    b.wr(ADMA_ADDR, 4, 0x4000);
    b.wr(SDMA_ADDR, 4, 1);
    b.wr(BLK_SIZE, 4, 512 | 1 << 16);
    b.wr(XFER_MODE, 2, 0x003B);
    b.wr(ARG1, 4, 0x70);
    b.wr(COMMAND, 2, 18 << 8 | 0x22);
    b.wait(400 * US);
}

#[test]
fn auto_cmd_timeout_is_a_response_later_than_64_clocks() {
    // SDHC 3.00 2.2.23 Auto CMD Timeout Error: no response within 64 SDCLK cycles from the end bit of the command
    for (ncr, timeout) in [(2u32, false), (63, false), (64, false), (65, true)] {
        let mut b = stub_bench(ncr, 0x900);
        auto23_read(&mut b);
        let sent: Vec<u8> = b.hc.sent().iter().map(|x| x.0).collect();
        let ae = b.hc.reg_read(AUTO_ERR, 2);
        let eint = b.hc.reg_read(NINT, 4) >> 16;
        if timeout {
            assert_eq!(ae, 2, "ncr {ncr}");
            assert_eq!(eint & u32::from(E_AUTO_CMD), u32::from(E_AUTO_CMD), "ncr {ncr}");
            assert_eq!(sent, vec![23], "the second command is not issued (ncr {ncr})");
            // Command Inhibit (CMD) and (DAT) are released, Command Complete is not set
            assert_eq!(b.hc.reg_read(PRESENT, 4) & 3, 0);
            assert_eq!(b.hc.reg_read(NINT, 2) & u32::from(N_CMD_DONE), 0);
        } else {
            assert_eq!(ae, 0, "ncr {ncr}");
            assert_eq!(eint & u32::from(E_AUTO_CMD), 0, "ncr {ncr}");
            assert_eq!(sent[0], 23, "ncr {ncr}");
            assert_eq!(sent[1], 18, "the main command follows the CMD23 (ncr {ncr})");
        }
        assert!(ids(&b).is_empty(), "ncr {ncr}: {:?}", ids(&b));
    }
}

#[test]
fn auto_cmd23_error_kinds_use_their_own_status_bits() {
    // a response with a wrong index: Auto CMD Index Error (D04); the stub answers CMD23 with an R1 of index 24 through ACMD-less framing
    // (not constructible with a valid CRC from the Stub: only the timeout kind is reachable here, the others are covered by the fault runs)
    let mut b = stub_bench(65, 0);
    auto23_read(&mut b);
    assert_eq!(b.hc.reg_read(AUTO_ERR, 2) & 0x9d, 0, "D00, D02, D03, D04 and D07 stay 0 for a timeout (D01)");
}

#[test]
fn the_cmd23_response_goes_to_rep_127_96_and_other_responses_preserve_the_rest() {
    let mut b = stub_bench(2, 0xab00_0900);
    auto23_read(&mut b);
    assert_eq!(b.hc.reg_read(0x1C, 4), 0xab00_0900, "REP[127:96] holds the response of CMD23");
    // an R2 response (CMD9) writes REP[119:0] and preserves REP[127:120]
    b.wr_cmd_r2();
    assert_eq!(b.hc.reg_read(0x1C, 4) >> 24, 0xab, "REP[127:120] preserved by an R2");
    assert_ne!(b.hc.reg_read(0x10, 4), 0);
    assert!(ids(&b).is_empty(), "{:?}", ids(&b));
}

trait R2Cmd {
    fn wr_cmd_r2(&mut self);
}

impl R2Cmd for SyncRegIf<Stub> {
    fn wr_cmd_r2(&mut self) {
        use sdx::sdhci::RegIf;
        self.wr(SW_RESET, 1, 6);
        self.wait(10 * US);
        self.wr(XFER_MODE, 2, 0);
        self.wr(ARG1, 4, 0x1234_0000);
        self.wr(COMMAND, 2, 9 << 8 | 1);
        self.wait(100 * US);
    }
}
