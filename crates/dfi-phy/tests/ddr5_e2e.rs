// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 behind DFI 6.0.1: a DFI controller (this file) drives `Ddr5Phy`, which drives the JESD79-5 device model at the pins. Both checkers run: the
//! generic DFI checker on the DFI bundle and the device checker at the pins. A fault run counts only when its own DFI rule is reported.

use ddr5::command::{BankAddr, First, decode_first, enc_act, enc_prepb, enc_rd, enc_refab, enc_wr};
use ddr5::{Config, Width};
use dfi::Checker;
use dfi_phy::ddr5::{Ddr5Phy, INIT_CYCLES, classify};
use dfi_phy::{DfiIn, DfiOut};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fault {
    None,
    /// write data enable one data clock late (DFI6-WR-1)
    WrLate,
    /// the read data enable one clock short (DFI6-RD-3)
    RdShort,
    /// wrdata_cs selects another rank (DFI6-WR-4)
    WrCs,
    /// dfi_cs asserted in the second clock of a command (DFI6-CA-1)
    CsTwice,
    /// ctrlupd_req one clock too short (DFI6-UPD-3)
    CtrlUpdShort,
    /// a command inside the low power control request (DFI6-LPC-8)
    CmdInLp,
}

struct Mc {
    c: Vec<DfiIn>,
}

impl Mc {
    fn at(&mut self, n: usize) -> &mut DfiIn {
        if self.c.len() <= n {
            self.c.resize(n + 1, DfiIn::default());
        }
        &mut self.c[n]
    }
    /// Command words at memory clock `m` (CMD1 with chip select, CMD2 without).
    fn cmd(&mut self, m: usize, w: (u16, u16), cs2: bool) {
        let a = self.at(m / 2);
        a.mc.cmd[m % 2].cs = 1;
        a.mc.cmd[m % 2].cmdaddr = w.0 as u32;
        let k = m + 1;
        let d = self.at(k / 2);
        d.mc.cmd[k % 2].cmdaddr = w.1 as u32;
        d.mc.cmd[k % 2].cs = cs2 as u32;
    }
    fn cmd1(&mut self, m: usize, w: u16) {
        self.cmd(m, (w, w), false);
    }
    fn en(&mut self, write: bool, e: usize, n: usize, cs: u32) {
        for k in e..e + n {
            let d = &mut self.at(k / 2).mc.data[k % 2];
            if write {
                d.wrdata_en = true;
                d.wrdata_cs = cs;
            } else {
                d.rddata_en = true;
                d.rddata_cs = cs;
            }
        }
    }
}

struct Report {
    dfi: Vec<&'static str>,
    dev: usize,
    reads: usize,
    mismatches: usize,
    counts: (u64, u64, u64),
}

fn run(fault: Fault) -> Report {
    let cfg = Config::new(Width::X8, 16, 4800, 'B').unwrap();
    let mut phy = Ddr5Phy::new(cfg);
    let link = phy.link();
    let (wl, rl) = (phy.wl() as usize, phy.rl() as usize);
    let t = link.timing.clone();
    let nck = |n: &str| phy.bench.dev.nck(n) as usize;
    let (trcd, trp, twr, trfc) = (nck("tRCD"), nck("tRP"), nck("tWR"), nck("tRFC1"));
    let mut mc = Mc { c: Vec::new() };
    // initialization: dfi_init_start from cycle 0 until dfi_init_complete has been seen together with it, ratio codes driven
    for n in 0..(INIT_CYCLES as usize + 2) {
        mc.at(n).mc.init_start = n < INIT_CYCLES as usize + 1;
    }
    let mut m = 2 * (INIT_CYCLES as usize + 6);
    let mut expect: Vec<[u16; 16]> = Vec::new();
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for i in 0..12usize {
        let bank = BankAddr { bg: (i % 8) as u8, ba: (i % 4) as u8 };
        let row = 100 + i as u32;
        let col = 16 * (i as u32 % 4);
        mc.cmd(m, enc_act(bank, row), false);
        m += trcd + 3;
        // write: command at m, enable at (m + 1) + tphy_wrlat for 8 data clocks, two beats each
        let mut data = [0u16; 16];
        for d in data.iter_mut() {
            *d = (rnd() & 0xff) as u16;
        }
        let (cmd2_cs, e) = (fault == Fault::CsTwice && i == 5, m + 1 + t.tphy_wrlat as usize);
        mc.cmd(m, enc_wr(bank, col, false, false, false), cmd2_cs);
        let e = if fault == Fault::WrLate && i == 3 { e + 1 } else { e };
        let cs = if fault == Fault::WrCs && i == 4 { 2 } else { 1 };
        mc.en(true, e, 8, cs);
        for k in 0..8 {
            let d = &mut mc.at((e + k) / 2);
            d.wrdata[(e + k) % 2] = [data[2 * k], data[2 * k + 1]];
        }
        m += wl + 8 + twr + 12;
        // read back
        let e = m + 1 + t.trddata_en as usize;
        mc.cmd(m, enc_rd(bank, col, false, false), false);
        mc.en(false, e, if fault == Fault::RdShort && i == 6 { 7 } else { 8 }, 1);
        expect.push(data);
        m += rl + 8 + 30;
        mc.cmd1(m, enc_prepb(bank));
        m += trp + 6;
        if i % 4 == 3 {
            // REFab is CA9 = H (rm = true); rm = false is RFMab, which a device without MR58 OP[0] merely treats as a REF
            let w = enc_refab(false, true);
            assert!(matches!(decode_first(w), First::RefAb { .. }), "the refresh command word decodes as {:?}, not as a REFab", decode_first(w));
            mc.cmd1(m, w);
            m += trfc + 8;
        }
    }
    // tail: low power control, low power data, controller update, PHY update (DFI clocks)
    let mut n = m / 2 + 8;
    mc.at(n + 80);
    for k in n..n + 14 {
        let d = mc.at(k);
        d.mc.lp_ctrl_req = true;
        d.mc.lp_ctrl_wakeup = 1;
    }
    if fault == Fault::CmdInLp {
        mc.cmd1(2 * (n + 6), enc_prepb(BankAddr { bg: 0, ba: 0 }));
    }
    n += 20;
    for k in n..n + 14 {
        let d = mc.at(k);
        d.mc.lp_data_req = true;
        d.mc.lp_data_wakeup = 1;
    }
    n += 20;
    let len = if fault == Fault::CtrlUpdShort { t.tctrlupd_min as usize - 1 } else { 8 };
    for k in n..n + len {
        mc.at(k).mc.ctrlupd_req = true;
    }
    n += 16;
    phy.phyupd_at = Some(n as u64);
    for k in n + 2..n + 5 {
        mc.at(k).mc.phyupd_ack = true;
    }
    let total = n + 40;
    mc.at(total);
    for d in mc.c.iter_mut() {
        d.mc.cmd_freq_ratio = link.cmd_ratio.code();
        d.mc.data_freq_ratio = link.data_ratio.code();
    }
    // run
    let mut chk = Checker::new(link, Box::new(classify)).unwrap();
    let mut beats: Vec<[u16; 2]> = Vec::new();
    for d in mc.c.iter() {
        let o: DfiOut = phy.step(d);
        chk.step(&d.mc, &o.phy);
        for q in 0..2 {
            if o.phy.rddata_valid[q] {
                beats.push(o.rddata[q]);
            }
        }
    }
    // let the in-flight reads and the tail drain
    for _ in 0..40 {
        let d = DfiIn::default();
        let o = phy.step(&d);
        for q in 0..2 {
            if o.phy.rddata_valid[q] {
                beats.push(o.rddata[q]);
            }
        }
    }
    let mut mismatches = 0;
    let reads = beats.len() / 8;
    for (r, exp) in expect.iter().enumerate() {
        if r >= reads {
            mismatches += 1;
            continue;
        }
        for k in 0..8 {
            let got = beats[r * 8 + k];
            if got != [exp[2 * k], exp[2 * k + 1]] {
                mismatches += 1;
                break;
            }
        }
    }
    let mut dfi: Vec<&'static str> = chk.violations().iter().map(|v| v.rule).collect();
    dfi.sort();
    dfi.dedup();
    for v in chk.violations().iter().take(3) {
        eprintln!("DFI VIOLATION {v}");
    }
    for v in phy.device_violations().iter().take(4) {
        eprintln!("DEVICE VIOLATION {v}");
    }
    Report { dfi, dev: phy.device_violations().len(), reads, mismatches, counts: chk.counts() }
}

#[test]
fn ddr5_clean_run_has_no_dfi_and_no_device_violations_and_data_matches() {
    let r = run(Fault::None);
    assert_eq!(r.dfi, Vec::<&str>::new(), "DFI violations");
    assert_eq!(r.dev, 0, "device violations");
    assert_eq!((r.reads, r.mismatches), (12, 0));
    assert!(r.counts.1 == 12 && r.counts.2 == 12, "{:?}", r.counts);
}

#[test]
fn ddr5_one_step_dfi_faults_are_caught_by_exactly_their_rule() {
    // the second rule of the first two rows is the same fault seen a clock later by the pairing rule (an enable that is late is also an enable with no
    // command behind it; a short read enable leaves one valid with no enable)
    for (f, rules) in [
        (Fault::WrLate, vec!["DFI6-WR-1", "DFI6-WR-2"]),
        (Fault::RdShort, vec!["DFI6-RD-3", "DFI6-RD-5"]),
        (Fault::WrCs, vec!["DFI6-WR-4"]),
        (Fault::CsTwice, vec!["DFI6-CA-1"]),
        (Fault::CtrlUpdShort, vec!["DFI6-UPD-3"]),
        (Fault::CmdInLp, vec!["DFI6-LPC-8"]),
    ] {
        let r = run(f);
        assert_eq!(r.dfi, rules, "{f:?}");
        println!("FAULT {f:?}: DFI {:?}, device violations {}, data mismatches {}", r.dfi, r.dev, r.mismatches);
    }
}

#[test]
fn the_refresh_word_of_the_run_is_a_refab_and_the_rfm_word_is_not() {
    // `enc_refab(rir, rm)`: CA9 = H (rm = true) is REFab; rm = false encodes RFMab. The run above must send the former.
    assert!(matches!(decode_first(enc_refab(false, true)), First::RefAb { .. }));
    assert_eq!(decode_first(enc_refab(false, false)), First::RfmAb);
}
