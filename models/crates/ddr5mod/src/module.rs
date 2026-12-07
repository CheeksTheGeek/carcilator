// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Module integration: an RDIMM (RCD + DRAM components of `crates/ddr5` + SPD5118 hub + PMIC5100 + TS5111 on the sideband bus) and a
//! CUDIMM (CKD clock path, host-driven CA) driven the way a host would bring a module up: SPD read -> PMIC enable (PWR_GOOD) -> RCD
//! programming -> DRAM initialization -> traffic with the data checked.
//!
//! Link model (documented): the RCD's zero-delay outputs change on launching DCK edges and QCK is the DCK delayed by the same tPDM, so the
//! RCD -> DRAM link is slot aligned: DRAM cycle j sees the RCD outputs as they were just before host rising edge j. The DRAM side is a
//! `ddr5::bench::Bench` per rank (the controller reference of crates/ddr5, whose DRAM-side init this module reuses for the multi-cycle-CS
//! MPCs that the RCD forwards only in CA pass-through mode), fed cycle by cycle with the RCD's A copy (rank 0) and the B copy
//! un-inverted (rank 1). The picosecond-level output delay is judged by the RCD monitor (RCD-O11), not re-applied here.

use crate::ckd::{Ckd, CkdIn};
use crate::pmic::{MS, Pmic, PmicKind};
use crate::rcd::bench::RcdBench;
use crate::rcd::host::Host;
use crate::rcd::model::RcdOut;
use crate::rcd::{Gen, RcdCfg, cw};
use crate::sb::{SbBus, SbDev};
use crate::spd5::{self, ModType, Spd5};
use crate::spd5118::Hub;
use crate::ts5111::Ts5111;
use ddr5::bench::Bench;
use ddr5::command::{self as c, BankAddr, First, decode_first, mpc};
use ddr5::{Bits, Config, Options, Width};
use periph::Ps;
use std::cell::RefCell;
use std::rc::Rc;

/// A device shared between the sideband bus and the test.
pub struct Shared<D: SbDev>(pub Rc<RefCell<D>>);

impl<D: SbDev> SbDev for Shared<D> {
    fn name(&self) -> &'static str {
        self.0.borrow().name()
    }
    fn addr7(&self) -> Option<u8> {
        self.0.borrow().addr7()
    }
    fn select(&mut self, t: Ps, read: bool) -> bool {
        self.0.borrow_mut().select(t, read)
    }
    fn wr(&mut self, t: Ps, b: u8) -> bool {
        self.0.borrow_mut().wr(t, b)
    }
    fn rd(&mut self, t: Ps) -> u8 {
        self.0.borrow_mut().rd(t)
    }
    fn stop(&mut self, t: Ps) {
        self.0.borrow_mut().stop(t)
    }
    fn ccc(&mut self, t: Ps, code: u8, payload: &[u8]) -> Vec<u8> {
        self.0.borrow_mut().ccc(t, code, payload)
    }
    fn i3c(&self) -> bool {
        self.0.borrow().i3c()
    }
    fn set_temp_c(&mut self, c: f64) {
        self.0.borrow_mut().set_temp_c(c)
    }
}

#[derive(Default, Debug)]
pub struct ModReport {
    pub spd_rules: Vec<String>,
    pub spd_type: u8,
    pub spd_tck_ps: i64,
    pub pwr_good: bool,
    pub pmic_status: u8,
    pub ts_c: f64,
    pub rcd_findings: Vec<String>,
    pub dram_violations: Vec<String>,
    pub writes: usize,
    pub reads_checked: usize,
    pub data_errors: Vec<String>,
    pub ckd_locked: bool,
    pub rcd_cycles: i64,
}

fn lcg(s: &mut u64) -> u16 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*s >> 40) as u16 & 0xff
}

/// The sideband phase: SPD read through the hub's pages, PMIC power-on, thermal sensor.
fn sideband_phase(mt: ModType, seed: u64, r: &mut ModReport) -> (SbBus, Rc<RefCell<Pmic>>) {
    let img = Spd5::reference(mt).0;
    let mut hub = Hub::new(0).with_nvm(&img);
    hub.wp = 0x1ff;
    let pmic = Rc::new(RefCell::new(Pmic::new(PmicKind::P5100, 7)));
    let ts = Rc::new(RefCell::new(Ts5111::new(false)));
    let mut bus = SbBus::new();
    bus.add(Box::new(hub));
    bus.add(Box::new(Shared(pmic.clone())));
    bus.add(Box::new(Shared(ts.clone())));
    pmic.borrow_mut().vin_stable(0);
    ts.borrow_mut().powered_at = 0;
    bus.advance(10 * MS);
    // SPD
    let mut got = Vec::new();
    for page in 0..8u8 {
        bus.i2c_write(0x50, &[0x0B, page], true);
        got.extend(bus.i2c_write_read(0x50, &[0x80], 128).data);
    }
    bus.i2c_write(0x50, &[0x0B, 0], true);
    let img2: [u8; 1024] = got.try_into().unwrap_or([0; 1024]);
    r.spd_rules = spd5::check(&img2).iter().map(|x| x.id().to_string()).collect();
    r.spd_type = img2[3] & 0xf;
    r.spd_tck_ps = i64::from(img2[20]) | i64::from(img2[21]) << 8;
    // PMIC: select the regulators, VR Enable, wait for PWR_GOOD
    bus.i2c_write(0x4F, &[0x40, 0x58], true);
    bus.advance(MS);
    bus.i2c_write(0x4F, &[0x32, 0x80], true);
    bus.advance(30 * MS);
    r.pwr_good = pmic.borrow().pwr_good(bus.t);
    r.pmic_status = bus.i2c_write_read(0x4F, &[0x08], 1).data.first().copied().unwrap_or(0);
    // thermal sensor: 41.25 C -> registers -> back
    let temp = 38.0 + f64::from((seed % 8) as u8) * 0.25;
    ts.borrow_mut().set_temp_c(temp);
    bus.advance(10 * MS);
    let v = bus.i2c_write_read(0x17, &[0x31], 2).data;
    if v.len() == 2 {
        let q = i16::from(v[0] >> 2) | (i16::from(v[1] & 0x1f) << 6);
        r.ts_c = f64::from((q << 5) >> 5) / 4.0;
    }
    (bus, pmic)
}

fn dram_cfg(tck: i64) -> Config {
    let grade = (2_000_000 / tck) as u32;
    let grade = [3200u32, 3600, 4000, 4400, 4800, 5200, 5600, 6000, 6400].iter().rev().find(|&&g| g <= grade + 40).copied().unwrap_or(4800);
    Config::new(Width::X8, 16, grade, 'B').expect("config")
}

/// The core output state at time `t` (the last change at or before it).
fn state_at(log: &[(i64, RcdOut)], t: i64) -> Option<&RcdOut> {
    let i = log.partition_point(|e| e.0 <= t);
    if i == 0 { None } else { Some(&log[i - 1].1) }
}

#[derive(Clone, Copy)]
enum Mark {
    Mpc(u8),
}

struct Traffic {
    ch: usize,
    rank: usize,
    data: Vec<u16>,
}

/// RDIMM end to end.
pub fn run_rdimm(rev: Gen, seed: u64) -> ModReport {
    run_rdimm_fault(rev, seed, None)
}

/// RDIMM end to end with a device defect injected into the RCD: the defect must show at the RCD monitor and in the DRAM-side result.
pub fn run_rdimm_fault(rev: Gen, seed: u64, fault: Option<crate::rcd::RcdFault>) -> ModReport {
    let mut rep = ModReport::default();
    let (_bus, _pmic) = sideband_phase(ModType::Rdimm, seed, &mut rep);
    let tck = if rep.spd_tck_ps > 0 { rep.spd_tck_ps } else { 416 };
    let cfg = dram_cfg(tck);
    let proto = Bench::new(cfg);
    let cl = cfg.bin_cl() as u8;
    let wr = proto.dev.nck("tWR");
    let rtp = proto.dev.nck("tRTP");
    let wrc = ddr5::mr::WR_CODES.iter().position(|&x| x >= wr).unwrap() as u8;
    let rtc = ddr5::mr::RTP_CODES.iter().position(|&x| x >= rtp).unwrap() as u8;
    let c13 = ddr5::mr::MR13_TABLE.iter().position(|&(l, _, _)| l >= proto.dev.nck("tCCD_L")).unwrap() as u8;
    let (tzqcal, tzqlat) = (proto.dev.nck("tZQCAL") + 8, proto.dev.nck("tZQLAT") + 8);
    let (trcd, tcl) = (proto.dev.nck("tRCD") + 4, i64::from(cl));
    let rate_tck = 2_000_000 / (2_000_000 / tck); // quantized to the grade's period handled by the RCD config below
    let _ = rate_tck;

    // ---- host script for the RCD
    let mut h = Host::new(tck);
    h.reset_release(40);
    h.sb_write(0, cw::RW05, 0x04);
    h.sb_write(0, cw::RW01, 0x02);
    h.idle(4);
    for op in [cw::cmd::A_DRAM_RESET_CLR, cw::cmd::A_QCS_HIGH, cw::cmd::B_DRAM_RESET_CLR, cw::cmd::B_QCS_HIGH] {
        h.sb_write(0, cw::RW04, op); // RW04 is a global word: channel A access, the command number names the channel
        h.idle(2);
    }
    let j_start = h.cyc; // QRST_n released and QCS released: the DRAM side (power_up) stands for the reset exit up to here
    h.wait_ps(25_000_000 + 8 * tck); // tSTAB02 after the clock-timing word RW05
    let mut marks: Vec<(i64, i64, Mark)> = Vec::new();
    for (op, span) in [(mpc::DLL_RESET, 90), (mpc::ZQ_START, tzqcal), (mpc::ZQ_LATCH, tzqlat)] {
        marks.push((h.cyc, span, Mark::Mpc(op)));
        h.idle(span);
    }
    // SDR (2N) phase: the mode registers of both channels, both ranks
    for chn in 0..2usize {
        for (ma, op) in [(0u8, ((cl - 22) / 2) << 2), (6, wrc | (rtc << 4)), (13, c13), (2, 0x10)] {
            let (f0, f1) = c::enc_mrw(ma, op, false);
            h.command(chn, 3, &[f0, f1], &[]);
            h.idle(60);
        }
        h.frame(chn, 3, c::enc_mpc(mpc::SET_1N), 0);
        h.idle(60);
    }
    // DDR host mode (sideband), parity checking on
    h.sb_write(0, cw::RW00, 0x01);
    h.idle(2);
    h.wait_ps(25_000_000 + 8 * tck);
    h.ddr = true;
    h.write_cw_sp(0, cw::RW01, 0x03, 0x02);
    h.idle(10); // the DRAM sees the forwarded MRW (CW = 1) and counts its own tMRD (34 nCK) from it
    // traffic: every channel and rank, ACT / WR / RD / PRE with random data
    let mut s = seed ^ 0x9e37_79b9;
    let mut traffic: Vec<Traffic> = Vec::new();
    for chn in 0..2usize {
        for rank in 0..2usize {
            let bank = BankAddr { bg: (chn * 2 + rank) as u8, ba: 1 };
            let row = 0x100 + (lcg(&mut s) as u32) * 3;
            let (a0, a1) = c::enc_act(bank, row);
            let cs = 1u8 << rank;
            h.command(chn, cs, &[a0, a1], &[]);
            h.idle(trcd);
            let data: Vec<u16> = (0..16).map(|_| lcg(&mut s)).collect();
            let (w0, w1) = c::enc_wr(bank, 0x40, false, false, false);
            h.command(chn, cs, &[w0, w1], &[]);
            h.idle(tcl + 80);
            let (r0, r1) = c::enc_rd(bank, 0x40, false, false);
            h.command(chn, cs, &[r0, r1], &[]);
            h.idle(tcl + 60);
            h.frame(chn, cs, c::enc_prepb(bank), 0);
            h.idle(60);
            traffic.push(Traffic { ch: chn, rank, data });
        }
    }
    h.idle(100);
    rep.rcd_cycles = h.cyc;
    let mut rcfg = RcdCfg::new(rev, tck);
    rcfg.fault = fault;
    let mut rb = RcdBench::new(rcfg);
    rb.run_host(&h);
    rep.rcd_findings = rb.dut_findings.iter().map(|f| f.0.id().to_string()).chain(rb.mon_findings.iter().map(|f| f.0.id().to_string())).collect();

    // ---- DRAM side: one Bench per (channel, rank) fed from the RCD outputs
    let opts = Options { init_div: 1000, ..Options::default() };
    for chn in 0..2usize {
        for rank in 0..2usize {
            let mut b = Bench::with_options(cfg, opts);
            b.power_up();
            let mut wr_q: Vec<&Traffic> = traffic.iter().filter(|t| t.ch == chn && t.rank == rank).collect();
            wr_q.reverse();
            let mut expect: Vec<(i64, Vec<u16>)> = Vec::new();
            let mut last_data: Vec<u16> = Vec::new();
            let mut second = false;
            let mut copy_err = 0u32;
            let mut j = j_start;
            let mut mi = 0usize;
            while j < h.cyc {
                if mi < marks.len() && marks[mi].0 == j {
                    let Mark::Mpc(op) = marks[mi].2;
                    b.mpc(op);
                    b.idle(marks[mi].1);
                    j += marks[mi].1;
                    mi += 1;
                    continue;
                }
                let t = h.rise_of(j) - 1;
                let st = state_at(&rb.core_log, t);
                let (cs_low, frame) = match st {
                    Some(o) if !o.ch[chn].hiz || true => {
                        let o = &o.ch[chn];
                        let q = o.qcs[0];
                        let low = q.unk & (1 << rank) == 0 && q.val & (1 << rank) == 0 && o.qrst_n;
                        let active = o.qca[0].val != 0x3fff || o.qca[0].unk != 0;
                        let f = if rank == 0 { o.qca[0] } else if active { Bits { val: !o.qca[1].val & 0x3fff, unk: o.qca[1].unk } } else { o.qca[1] };
                        if f != o.qca[0] { copy_err += 1; }
                        (low, f.val as u16)
                    }
                    _ => (false, 0x3fff),
                };
                let tcmd = b.rise(b.cyc);
                b.cycle(cs_low, Some(frame));
                if cs_low && !second {
                    match decode_first(frame) {
                        First::Wr { .. } => {
                            if let Some(tr) = wr_q.last() {
                                let uis: Vec<u16> = tr.data.clone();
                                b.drive_write(tcmd, &uis, None, 0);
                                last_data = uis;
                                rep.writes += 1;
                            }
                            second = true;
                        }
                        First::Rd { .. } => {
                            expect.push((tcmd, last_data.clone()));
                            second = true;
                        }
                        f => second = f.two_cycle(),
                    }
                } else {
                    second = false;
                }
                j += 1;
            }
            b.idle(200);
            for (tcmd, data) in &expect {
                let start = tcmd + b.dev.rl() * b.tck;
                let ui = b.tck / 2;
                for (k, want) in data.iter().enumerate() {
                    let tt = start + (k as i64 / 2) * b.tck + (k as i64 % 2) * ui;
                    let got = b.log.iter().find(|(x, _)| (*x - tt).abs() <= 1).map(|(_, o)| (o.dq.val & 0xff, o.dq.unk, o.dq_oe));
                    if got != Some((u32::from(*want), 0, 0xff)) {
                        rep.data_errors.push(format!("ch{chn} rank{rank} UI{k}: read {got:?}, wrote {want:#x}"));
                        break;
                    }
                }
                rep.reads_checked += 1;
            }
            if copy_err != 0 {
                rep.data_errors.push(format!("ch{chn} rank{rank}: the B copy un-inverted differs from the A copy in {copy_err} cycles"));
            }
            for v in b.dev.take_violations() {
                rep.dram_violations.push(format!("ch{chn} rank{rank}: {v}"));
            }
        }
    }
    rep
}

/// CUDIMM end to end: SPD / PMIC / TS as above; the CKD supplies the DRAM clock (single PLL mode, locked after tSTAB), the host drives the
/// DRAM command / address directly (a UDIMM has no RCD) through the DRAM-side controller reference.
pub fn run_cudimm(seed: u64) -> ModReport {
    let mut rep = ModReport::default();
    let (_bus, _pmic) = sideband_phase(ModType::Cudimm, seed, &mut rep);
    let tck = if rep.spd_tck_ps > 0 { rep.spd_tck_ps } else { 416 };
    let cfg = dram_cfg(tck);
    // CKD: PLL mode before the clock, then the clock; the output must be unknown during tSTAB and follow afterwards
    let mut ck = Ckd::new(tck);
    ck.sb_write(0, 0, 0x01);
    let hi = |a: bool| CkdIn { dck: [Bits::bit(a); 4], drst_n: Bits::bit(true) };
    let o0 = ck.eval(1000, &hi(true));
    let o1 = ck.eval(1000 + tck / 2, &hi(false));
    let late = 1000 + Ckd::tstab_ps() + 10;
    let o2 = ck.eval(late, &hi(true));
    rep.ckd_locked = o0[0].unk != 0 && o1[0].unk != 0 && o2.iter().all(|b| b.unk == 0 && b.val & 1 == 1);
    rep.rcd_findings = ck.take_findings().iter().map(|f| f.rule.id().to_string()).collect();
    // DRAM: the controller reference initializes and runs traffic with the data checked
    let mut b = Bench::with_options(cfg, Options { init_div: 1000, ..Options::default() });
    b.power_up();
    b.mpc(mpc::DLL_RESET);
    b.idle(80);
    b.mpc(mpc::ZQ_START);
    let n = b.dev.nck("tZQCAL") + 8;
    b.idle(n);
    b.mpc(mpc::ZQ_LATCH);
    let n = b.dev.nck("tZQLAT") + 8;
    b.idle(n);
    let cl = cfg.bin_cl() as u8;
    b.mrw(0, ((cl - 22) / 2) << 2);
    b.idle(60);
    let wr = b.dev.nck("tWR");
    let rtp = b.dev.nck("tRTP");
    let wrc = ddr5::mr::WR_CODES.iter().position(|&x| x >= wr).unwrap() as u8;
    let rtc = ddr5::mr::RTP_CODES.iter().position(|&x| x >= rtp).unwrap() as u8;
    b.mrw(6, wrc | (rtc << 4));
    b.idle(60);
    let c13 = ddr5::mr::MR13_TABLE.iter().position(|&(l, _, _)| l >= b.dev.nck("tCCD_L")).unwrap() as u8;
    b.mrw(13, c13);
    b.idle(60);
    b.mrw(2, 0x10);
    b.idle(60);
    b.mpc(mpc::SET_1N);
    b.idle(60);
    let mut s = seed ^ 0x51ed;
    for i in 0..4u8 {
        let bank = BankAddr { bg: i, ba: 1 };
        b.act(bank, 0x40 + u32::from(i));
        let trcd = b.dev.nck("tRCD") + 4;
        b.idle(trcd);
        let data: Vec<u16> = (0..16).map(|_| lcg(&mut s)).collect();
        b.wr(bank, 0x40, false, false, false, &data, None);
        rep.writes += 1;
        b.idle(cl as i64 + 80);
        let t = b.rd(bank, 0x40, false, false);
        b.idle(cl as i64 + 80);
        let start = t + b.dev.rl() * b.tck;
        for (k, want) in data.iter().enumerate() {
            let tt = start + (k as i64 / 2) * b.tck + (k as i64 % 2) * (b.tck / 2);
            let got = b.log.iter().find(|(x, _)| (*x - tt).abs() <= 1).map(|(_, o)| (o.dq.val & 0xff, o.dq.unk, o.dq_oe));
            if got != Some((u32::from(*want), 0, 0xff)) {
                rep.data_errors.push(format!("bank {i} UI{k}: read {got:?}, wrote {want:#x}"));
                break;
            }
        }
        rep.reads_checked += 1;
        b.pre(bank);
        b.idle(60);
    }
    for v in b.dev.take_violations() {
        rep.dram_violations.push(v.to_string());
    }
    rep
}
