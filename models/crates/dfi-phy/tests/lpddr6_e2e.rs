// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPDDR6 behind DFI 6.0.1 at the two frequency ratio combinations of s2.1 (command / data 1:1 / 1:2 and 1:2 / 1:4): a DFI controller (this file) drives
//! `Lpddr6Phy`, which drives the JESD209-6 device model at the pins. Both checkers run: the generic DFI checker on the DFI bundle and the device checker at the
//! pins. The controller forms the 12 DQ x 24 beat packet (`lpddr6::packet`), DFI carries it as beats (docs/design/dfi.md). A fault run counts only when its own
//! DFI rule is reported.

use dfi::Checker;
use dfi_phy::lpddr6::{INIT_CYCLES, Lpddr6Phy, pack};
use dfi_phy::{DfiIn, DfiOut, DfiPhyModel};
use lpddr6::Cmd;
use lpddr6::packet::{self, Side};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fault {
    None,
    /// write data enable one DFI clock late (DFI6-WR-1)
    WrLate,
    /// the read data enable one clock short (DFI6-RD-3)
    RdShort,
    /// wrdata_cs selects another rank (DFI6-WR-4)
    WrCs,
    /// `dfi_cs` dropped in the second clock of a command (DFI6-CA-1, the LPDDR6 form)
    CsDropped,
    /// a write transfer without `dfi_wck_en` (DFI6-WCK-3)
    NoWck,
    /// no `dfi_wck_en` in the first / the last data clock of a write transfer at the pins; the same for the first clock of a read (DFI6-WCK-3)
    NoWckWrFirst,
    NoWckWrLast,
    NoWckRdFirst,
    /// `dfi_wck_en` while the controller update is acknowledged (DFI6-WCK-2)
    WckInUpdate,
    /// ctrlupd_req one clock too short (DFI6-UPD-3)
    CtrlUpdShort,
    /// a command inside the low power control request (DFI6-LPC-8)
    CmdInLp,
}

struct Mc {
    c: Vec<DfiIn>,
    rc: usize,
    rd: usize,
}

impl Mc {
    fn at(&mut self, n: usize) -> &mut DfiIn {
        if self.c.len() <= n {
            self.c.resize(n + 1, DfiIn::default());
        }
        &mut self.c[n]
    }
    /// A command at CK cycle `k` (even): word 1 at clock `k` and word 2 at clock `k + 1`, `dfi_cs` in both (s4.3.5.2).
    fn cmd(&mut self, k: usize, c: Cmd, drop_cs2: bool) {
        let (rc, w) = (self.rc, pack(&c));
        for (i, x) in w.iter().enumerate() {
            let ph = &mut self.at((k + i) / rc).mc.cmd[(k + i) % rc];
            ph.cs = if i == 1 && drop_cs2 { 0 } else { 1 };
            ph.cmdaddr = *x;
        }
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
    fn wck(&mut self, a: usize, b: usize, on: bool) {
        let rd = self.rd;
        for k in a..b {
            let d = &mut self.at(k / rd).mc.data[k % rd];
            d.wck_en = on;
            d.wck_toggle = 3;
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

fn payload(seed: u32) -> [u8; 32] {
    let mut p = [0u8; 32];
    for (i, b) in p.iter_mut().enumerate() {
        *b = (seed.wrapping_mul(31).wrapping_add(i as u32 * 7) & 0xff) as u8;
    }
    p
}

/// The two beats of data clock `j` of a packet.
fn words(beats: &[u16; 24]) -> [[u16; 2]; 12] {
    std::array::from_fn(|j| [beats[2 * j], beats[2 * j + 1]])
}

fn collect(beats: &mut Vec<[u16; 2]>, ptr: &mut usize, rd: usize, o: &DfiOut) {
    let n = o.phy.rddata_valid[..rd].iter().filter(|&&v| v).count();
    for i in 0..n {
        beats.push(o.rddata[(*ptr + i) % rd]);
    }
    *ptr = (*ptr + n) % rd;
}

fn run(rc: usize, rd: usize, fault: Fault) -> Report {
    let mut phy = Lpddr6Phy::new(rc, rd);
    let link = phy.link();
    let (wl, rl) = (phy.wl() as usize, phy.rl() as usize);
    let (trcd, tras, trppb, trpab, twtr, trfc) = phy.timings();
    let (trcd, tras, trppb, trpab, twtr, trfc) = (trcd as usize, tras as usize, trppb as usize, trpab as usize, twtr as usize, trfc as usize);
    let t = link.timing.clone();
    let mut mc = Mc { c: Vec::new(), rc, rd };
    for n in 0..(INIT_CYCLES as usize + 2) {
        mc.at(n).mc.init_start = n < INIT_CYCLES as usize + 1;
    }
    // CK cycle k counts from the first DFI clock; commands start on even cycles
    let mut k = (rc * (INIT_CYCLES as usize + 6) + 1) & !1;
    let mut expect: Vec<[u8; 32]> = Vec::new();
    let mut wck_win: Vec<(usize, usize)> = Vec::new();
    let mut no_wck: Vec<(usize, usize)> = Vec::new();
    for i in 0..12usize {
        let bank = (i % 16) as u8;
        let row = 0x100 + i as u32;
        let col = (i % 4) as u8;
        mc.cmd(k, Cmd::Act1 { row_hi: (row >> 11) as u8, bank, sc: 0 }, false);
        mc.cmd(k + 2, Cmd::Act2 { row_lo: (row & 0x7ff) as u16 }, false);
        let a = k;
        // write at an even cycle after tRCD
        let w = (a + 2 + trcd + 4 + 1) & !1;
        let p = payload(i as u32 + 3);
        let words = words(&packet::pack(&p, Side::default()));
        mc.cmd(w, Cmd::Wr { long: false, ws: true, ap: false, col, bank, sc: 0, target: true }, fault == Fault::CsDropped && i == 2);
        let mut e = (w + 1) * 2 + t.tphy_wrlat as usize;
        if fault == Fault::WrLate && i == 3 {
            e += rd;
        }
        let cs = if fault == Fault::WrCs && i == 4 { 2 } else { 1 };
        mc.en(true, e, 12, cs);
        for (j, wd) in words.iter().enumerate() {
            mc.at((e + j) / rd).wrdata[(e + j) % rd] = *wd;
        }
        let d = w + 1 + wl;
        wck_win.push((2 * (d - 2), 2 * (d + 8)));
        if fault == Fault::NoWck && i == 5 {
            no_wck.push((e + t.wck_wr_lead as usize, e + t.wck_wr_lead as usize + 12));
        }
        if fault == Fault::NoWckWrFirst && i == 5 {
            no_wck.push((e + t.wck_wr_lead as usize, e + t.wck_wr_lead as usize + 1));
        }
        if fault == Fault::NoWckWrLast && i == 5 {
            no_wck.push((e + t.wck_wr_lead as usize + 11, e + t.wck_wr_lead as usize + 12));
        }
        // read back
        let r = (w + 1 + (wl + 6 + twtr) + 4 + 1) & !1;
        mc.cmd(r, Cmd::Rd { long: false, ws: true, ap: false, col, bank, sc: 0 }, false);
        let e = (r + 1) * 2 + t.trddata_en as usize;
        mc.en(false, e, if fault == Fault::RdShort && i == 6 { 11 } else { 12 }, 1);
        if fault == Fault::NoWckRdFirst && i == 5 {
            no_wck.push((e + t.wck_rd_lead as usize, e + t.wck_rd_lead as usize + 1));
        }
        let d = r + 1 + rl;
        wck_win.push((2 * (d - 2), 2 * (d + 8)));
        expect.push(p);
        let pre = (r + 1 + rl + 14 + 1) & !1;
        let pre = pre.max(a + tras + 2);
        mc.cmd(pre, Cmd::Pre { ab: false, bank, sc: 0 }, false);
        k = (pre + trppb.max(trpab) + 6 + 1) & !1;
        if i % 4 == 3 {
            mc.cmd(k, Cmd::Ref { ab: true, rfm: false, bank: 0, other: 0, sc: 0 }, false);
            k = (k + trfc + 12 + 1) & !1;
        }
    }
    let wck_end = k * 2;
    let _ = wck_end;
    for (a, b) in &wck_win {
        mc.wck(*a, *b, true);
    }
    for (a, b) in no_wck {
        mc.wck(a, b, false);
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
        // an even cycle inside the request
        let kk = (rc * (n + 6)).next_multiple_of(2);
        mc.cmd(kk, Cmd::Pre { ab: false, bank: 0, sc: 0 }, false);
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
        mc.wck((n + 3) * rd, (n + 5) * rd, true);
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
        let o = phy.step(&DfiIn::default());
        collect(&mut beats, &mut ptr, rd, &o);
    }
    let mut mismatches = 0;
    let reads = beats.len() / 12;
    for (r, exp) in expect.iter().enumerate() {
        if r >= reads {
            mismatches += 1;
            continue;
        }
        let mut b = [0u16; 24];
        for j in 0..12 {
            b[2 * j] = beats[r * 12 + j][0];
            b[2 * j + 1] = beats[r * 12 + j][1];
        }
        if packet::unpack(&b).0 != *exp {
            mismatches += 1;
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
    Report { dfi, dev: dv.len(), reads, mismatches, counts: chk.counts() }
}

const RATIOS: [(usize, usize); 2] = [(1, 2), (2, 4)];

#[test]
fn lpddr6_clean_run_has_no_dfi_and_no_device_violations_and_data_matches() {
    for (rc, rd) in RATIOS {
        let r = run(rc, rd, Fault::None);
        assert_eq!(r.dfi, Vec::<&str>::new(), "DFI violations at {rc}:{rd}");
        assert_eq!(r.dev, 0, "device violations at {rc}:{rd}");
        assert_eq!((r.reads, r.mismatches), (12, 0), "{rc}:{rd}");
        assert!(r.counts.1 == 12 && r.counts.2 == 12, "{:?}", r.counts);
    }
}

#[test]
fn lpddr6_one_step_dfi_faults_are_caught_by_exactly_their_rule() {
    for (rc, rd) in RATIOS {
        for (f, rules) in [
            (Fault::WrLate, vec!["DFI6-WR-1", "DFI6-WR-2"]),
            (Fault::RdShort, vec!["DFI6-RD-3", "DFI6-RD-5"]),
            (Fault::WrCs, vec!["DFI6-WR-4"]),
            (Fault::CsDropped, vec!["DFI6-CA-1"]),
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
