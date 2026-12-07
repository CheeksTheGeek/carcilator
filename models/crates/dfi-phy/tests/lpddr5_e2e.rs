// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR5 behind DFI 6.0.1 at the three frequency ratio combinations of the specification (1:1 / 1:2, 1:1 / 1:4, 1:2 / 1:4): a DFI controller (this file)
//! drives `Lpddr5Phy`, which drives the JESD209-5C device model at the pins. Both checkers run: the generic DFI checker on the DFI bundle and the device
//! checker at the pins. A fault run counts only when its own DFI rule is reported.

use dfi::{Checker, McCycle};
use dfi_phy::lpddr5::{INIT_CYCLES, Lpddr5Phy, cas, pack};
use dfi_phy::{DfiIn, DfiOut, DfiPhyModel};
use lpddr5::command::Cmd;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fault {
    None,
    /// write data enable one data clock late (DFI6-WR-1)
    WrLate,
    /// the read data enable one clock short (DFI6-RD-3)
    RdShort,
    /// wrdata_cs selects another rank (DFI6-WR-4)
    WrCs,
    /// a write transfer without `dfi_wck_en` (DFI6-WCK-3)
    NoWck,
    /// no `dfi_wck_en` in the first / the last data clock of a write transfer at the pins; the same for the first / last clock of a read (DFI6-WCK-3)
    NoWckWrFirst,
    NoWckWrLast,
    NoWckRdFirst,
    /// `dfi_wck_en` while the controller update is acknowledged (DFI6-WCK-2)
    WckInUpdate,
    /// ctrlupd_req one clock too short (DFI6-UPD-3)
    CtrlUpdShort,
    /// a command inside the low power control request (DFI6-LPC-8)
    CmdInLp,
    /// the DFI 5.x encoding of the WCK toggle ('b10 = TOGGLE) on this 6.0.1 PHY at 2:1 WCK:CK: not a DFI rule, the device sees a half-rate WCK
    Toggle5x,
}

struct Mc {
    c: Vec<DfiIn>,
    rc: usize,
    rd: usize,
    org: lpddr5::Org,
}

impl Mc {
    fn at(&mut self, n: usize) -> &mut DfiIn {
        if self.c.len() <= n {
            self.c.resize(n + 1, DfiIn::default());
        }
        &mut self.c[n]
    }
    /// A command at command clock `k` (the CK cycle, one command per clock).
    fn cmd(&mut self, k: usize, c: Cmd) {
        let (rc, w) = (self.rc, pack(&c, self.org));
        let ph = &mut self.at(k / rc).mc.cmd[k % rc];
        ph.cs = 1;
        ph.cmdaddr = w;
    }
    fn en(&mut self, write: bool, e: usize, n: usize, cs: u32) {
        let rd = self.rd;
        for k in e..e + n {
            let d = &mut self.at(k / rd).mc.data[k % rd];
            if write {
                d.wrdata_en = true;
                d.wrdata_cs = cs;
            } else {
                d.rddata_en = true;
                d.rddata_cs = cs;
            }
        }
    }
    fn wck(&mut self, a: usize, b: usize, toggle: u8) {
        let rd = self.rd;
        for k in a..b {
            let d = &mut self.at(k / rd).mc.data[k % rd];
            d.wck_en = true;
            d.wck_toggle = toggle;
        }
    }
    fn no_wck(&mut self, a: usize, b: usize) {
        let rd = self.rd;
        for k in a..b {
            self.at(k / rd).mc.data[k % rd].wck_en = false;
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

fn run(rc: usize, rd: usize, fault: Fault) -> Report {
    let mut phy = Lpddr5Phy::new(rc, rd);
    let link = phy.link();
    let (wl, rl, ckr) = (phy.wl() as usize, phy.rl() as usize, phy.ckr() as usize);
    let t = link.timing.clone();
    let nck = |n: &str| phy.nck(n) as usize;
    let (trcd, trp, trfc) = (nck("tRCD").max(nck("tRCD_WR")), nck("tRPpb").max(nck("tRPab")), nck("tRFCab"));
    let twtr = nck("tWTR_L").max(nck("tWTR"));
    let mut mc = Mc { c: Vec::new(), rc, rd, org: phy.org() };
    let toggle = if fault == Fault::Toggle5x { 2 } else { 3 };
    // initialization: dfi_init_start from cycle 0 until dfi_init_complete has been seen together with it
    for n in 0..(INIT_CYCLES as usize + 2) {
        mc.at(n).mc.init_start = n < INIT_CYCLES as usize + 1;
    }
    let mut k = rc * (INIT_CYCLES as usize + 6);
    let wck_from = k * ckr;
    let mut no_wck: Vec<(usize, usize)> = Vec::new();
    let mut expect: Vec<[u16; 16]> = Vec::new();
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for i in 0..12usize {
        let bank = (i % 16) as u8;  // flat bank number: BG * 4 + BA in the bank group architecture
        let row = 0x100 + i as u32;
        let col = (i % 4) as u8;
        mc.cmd(k, Cmd::Act1 { bank, row_hi: (row >> 11) as u8 });
        mc.cmd(k + 1, Cmd::Act2 { row_lo: (row & 0x7ff) as u16 });
        k += trcd + 2;
        // write: CAS(WS_WR) at k, WR at k + 1; the enable starts tphy_wrlat data clocks after the WR clock
        let mut data = [0u16; 16];
        for d in data.iter_mut() {
            *d = (rnd() & 0xffff) as u16;
        }
        mc.cmd(k, cas(true, false));
        let wr = k + 1;
        mc.cmd(wr, Cmd::Wr { bank, c: col, ap: false, bl32: false });
        let mut e = wr * ckr + t.tphy_wrlat as usize;
        if fault == Fault::WrLate && i == 3 {
            e += 1;
        }
        let cs = if fault == Fault::WrCs && i == 4 { 2 } else { 1 };
        mc.en(true, e, 8, cs);
        if fault == Fault::NoWck && i == 5 {
            // the WCK is needed where the data is at the pins: the PHY's lead after the enable
            no_wck.push((e + t.wck_wr_lead as usize, e + t.wck_wr_lead as usize + 8));
        }
        if fault == Fault::NoWckWrFirst && i == 5 {
            no_wck.push((e + t.wck_wr_lead as usize, e + t.wck_wr_lead as usize + 1));
        }
        if fault == Fault::NoWckWrLast && i == 5 {
            no_wck.push((e + t.wck_wr_lead as usize + 7, e + t.wck_wr_lead as usize + 8));
        }
        for j in 0..8 {
            mc.at((e + j) / rd).wrdata[(e + j) % rd] = [data[2 * j], data[2 * j + 1]];
        }
        k = wr + wl + 12 + twtr + 4;
        // read back: CAS(WS_RD) at k, RD at k + 1
        mc.cmd(k, cas(false, true));
        let rdk = k + 1;
        mc.cmd(rdk, Cmd::Rd { bank, c: col, ap: false, bl32: false, b4: false });
        let e = rdk * ckr + t.trddata_en as usize;
        mc.en(false, e, if fault == Fault::RdShort && i == 6 { 7 } else { 8 }, 1);
        if fault == Fault::NoWckRdFirst && i == 5 {
            no_wck.push((e + t.wck_rd_lead as usize, e + t.wck_rd_lead as usize + 1));
        }
        expect.push(data);
        k = rdk + rl + 12;
        mc.cmd(k, Cmd::Pre { bank: Some(bank) });
        k += trp + 4;
        if i % 4 == 3 {
            mc.cmd(k, Cmd::Ref { bank: None });
            k += trfc + 8;
        }
    }
    // WCK: free running from before the first command to the end of the traffic (s4.6), disabled for the update handshakes
    let wck_to = k * ckr;
    mc.wck(wck_from, wck_to, toggle);
    for (a, b) in no_wck {
        mc.no_wck(a, b);
    }
    // tail: low power control, low power data, controller update, PHY update (DFI clocks)
    let mut n = k.div_ceil(rc) + 8;
    mc.at(n + 80);
    for j in n..n + 14 {
        let d = mc.at(j);
        d.mc.lp_ctrl_req = true;
        d.mc.lp_ctrl_wakeup = 1;
    }
    if fault == Fault::CmdInLp {
        mc.cmd(rc * (n + 6), Cmd::Pre { bank: Some(0) });
    }
    n += 20;
    for j in n..n + 14 {
        let d = mc.at(j);
        d.mc.lp_data_req = true;
        d.mc.lp_data_wakeup = 1;
    }
    n += 20;
    let len = if fault == Fault::CtrlUpdShort { t.tctrlupd_min as usize - 1 } else { 8 };
    for j in n..n + len {
        mc.at(j).mc.ctrlupd_req = true;
    }
    if fault == Fault::WckInUpdate {
        mc.wck((n + 3) * rd, (n + 5) * rd, 3);
    }
    n += 16;
    let phyupd_at = n;
    for j in n + 2..n + 5 {
        mc.at(j).mc.phyupd_ack = true;
    }
    let total = n + 40;
    mc.at(total);
    for d in mc.c.iter_mut() {
        d.mc.cmd_freq_ratio = link.cmd_ratio.code();
        d.mc.data_freq_ratio = link.data_ratio.code();
    }
    // run
    let mut chk = Checker::new(link, phy.classifier()).unwrap();
    let mut beats: Vec<[u16; 2]> = Vec::new();
    let mut ptr = 0;
    for (j, d) in mc.c.iter().enumerate() {
        if j == phyupd_at {
            phy.request_phyupd();
        }
        let o: DfiOut = phy.step(d);
        chk.step(&d.mc, &o.phy);
        collect(&mut beats, &mut ptr, rd, &o);
    }
    for _ in 0..40 {
        let d = DfiIn::default();
        let o = phy.step(&d);
        collect(&mut beats, &mut ptr, rd, &o);
    }
    let mut mismatches = 0;
    let reads = beats.len() / 8;
    for (r, exp) in expect.iter().enumerate() {
        if r >= reads {
            mismatches += 1;
            continue;
        }
        for j in 0..8 {
            if beats[r * 8 + j] != [exp[2 * j], exp[2 * j + 1]] {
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
    let dv = DfiPhyModel::device_violations(&phy);
    for v in dv.iter().take(4) {
        eprintln!("DEVICE VIOLATION {}", v.1);
    }
    let _ = McCycle::default();
    Report { dfi, dev: dv.len(), reads, mismatches, counts: chk.counts() }
}

/// The read data words of one DFI clock in the rolling order of s4.8.4: the valid words are a cyclic run that starts at the word pointer.
fn collect(beats: &mut Vec<[u16; 2]>, ptr: &mut usize, rd: usize, o: &DfiOut) {
    let n = o.phy.rddata_valid[..rd].iter().filter(|&&v| v).count();
    for i in 0..n {
        beats.push(o.rddata[(*ptr + i) % rd]);
    }
    *ptr = (*ptr + n) % rd;
}

const RATIOS: [(usize, usize); 3] = [(1, 2), (1, 4), (2, 4)];

#[test]
fn lpddr5_clean_run_has_no_dfi_and_no_device_violations_and_data_matches() {
    for (rc, rd) in RATIOS {
        let r = run(rc, rd, Fault::None);
        assert_eq!(r.dfi, Vec::<&str>::new(), "DFI violations at {rc}:{rd}");
        assert_eq!(r.dev, 0, "device violations at {rc}:{rd}");
        assert_eq!((r.reads, r.mismatches), (12, 0), "{rc}:{rd}");
        assert!(r.counts.1 == 12 && r.counts.2 == 12, "{:?}", r.counts);
    }
}

#[test]
fn lpddr5_one_step_dfi_faults_are_caught_by_exactly_their_rule() {
    for (rc, rd) in RATIOS {
        for (f, rules) in [
            (Fault::WrLate, vec!["DFI6-WR-1", "DFI6-WR-2"]),
            (Fault::RdShort, vec!["DFI6-RD-3", "DFI6-RD-5"]),
            (Fault::WrCs, vec!["DFI6-WR-4"]),
            (Fault::NoWck, vec!["DFI6-WCK-3"]),
            (Fault::NoWckWrFirst, vec!["DFI6-WCK-3"]),
            (Fault::NoWckWrLast, vec!["DFI6-WCK-3"]),
            (Fault::NoWckRdFirst, vec!["DFI6-WCK-3"]),
            (Fault::WckInUpdate, vec!["DFI6-WCK-2"]),
            (Fault::CtrlUpdShort, vec!["DFI6-UPD-3"]),
            (Fault::CmdInLp, vec!["DFI6-LPC-8"]),
        ] {
            let r = run(rc, rd, f);
            assert_eq!(r.dfi, rules, "{f:?} at {rc}:{rd}");
            println!("FAULT {f:?} {rc}:{rd}: DFI {:?}, device violations {}, data mismatches {}", r.dfi, r.dev, r.mismatches);
        }
    }
}

/// The 5.x toggle encoding at 2:1 WCK:CK: no DFI rule is broken (the signals are legal in both versions), but a 6.0.1 PHY reads 'b10 as HALF_TOGGLE and
/// drives the WCK at half the rate: the device does not see the WCK it needs.
#[test]
fn lpddr5_dfi_5x_toggle_encoding_on_a_6_0_1_phy_is_visible_at_the_device() {
    let r = run(1, 2, Fault::Toggle5x);
    assert_eq!(r.dfi, Vec::<&str>::new());
    println!("5.x toggle encoding at 2:1: device violations {}, data mismatches {}", r.dev, r.mismatches);
    assert!(r.dev > 0 || r.mismatches > 0, "the half-rate WCK went unnoticed");
}
