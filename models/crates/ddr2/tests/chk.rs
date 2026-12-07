// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-DDR2: for every core rule a negative test one nCK (or one ps) inside the limit that reports exactly that rule (plus the rules that
//! necessarily fire with it, listed per case), and a positive test at the limit that reports nothing. `chk_covers_every_core_rule` is the
//! catalogue gate: every `Owner::Core` rule of the registry has a case.
mod common;
use common::*;
use ddr2::{Density, Owner, Rule, Width};
use std::collections::BTreeSet;

type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

const BIN: &str = "DDR2-800E";
const TCK: u32 = 2500;

fn d() -> MrSetup {
    MrSetup { cl: 6, wr: 6, ..MrSetup::default() }
}
fn ready(s: &MrSetup) -> Harness {
    Harness::ready(s, Width::X8, Density::Gb1, BIN, TCK)
}
fn nck(h: &Harness, n: &str) -> u64 {
    h.nck(n)
}
fn gap(from: u64, limit: u64, bad: bool) -> u64 {
    from + limit - bad as u64
}
fn act(h: &mut Harness, ba: u32) -> u64 {
    let c = h.next_cycle() + 1;
    h.at_cycle(c, Cmd::Act { ba, row: 3 })
}
fn rd(ba: u32) -> Cmd {
    Cmd::Rd { ba, col: 0, ap: false }
}
fn opts() -> WriteOpts {
    WriteOpts::new(TCK as i64)
}
fn data4() -> Vec<u32> {
    vec![0x10, 0x20, 0x30, 0x40]
}
fn tms(h: &Harness, n: &str) -> i64 {
    h.dev.timings().t(n).ps
}
fn set_cke_cmd(h: &mut Harness, cycle: u64, cke: bool, c: Cmd) {
    h.cmd_cke(cycle, cke, c);
}
/// Self refresh entry at `cycle` (CKE falls with a REF encoding).
fn sre(h: &mut Harness, cycle: u64) {
    set_cke_cmd(h, cycle, false, Cmd::Ref);
}
/// CKE high at `cycle` with a NOP (power down / self refresh exit).
fn cke_up(h: &mut Harness, cycle: u64) {
    set_cke_cmd(h, cycle, true, Cmd::Nop);
}
/// Power down entry at `cycle` (CKE falls with a NOP).
fn pde(h: &mut Harness, cycle: u64) {
    set_cke_cmd(h, cycle, false, Cmd::Nop);
}
fn odt_at(h: &mut Harness, cycle: u64, v: bool) {
    let t = h.rise_time(cycle) - h.tck / 2;
    h.set_odt(t, v);
}
fn refresh_n(h: &mut Harness, n: u32) {
    let nrfc = nck(h, "tRFC");
    for _ in 0..n {
        let c = h.next_cycle() + 1;
        h.at_cycle(c, Cmd::Ref);
        h.until(c + nrfc);
    }
}
fn rtt75() -> MrSetup {
    MrSetup { rtt: 75, ..d() }
}

fn wr_case(o: WriteOpts) -> Harness {
    let mut h = ready(&d());
    let a = act(&mut h, 0);
    let w = a + nck(&h, "tRCD");
    h.write(w, 0, 8, false, &data4(), &o);
    h.des(12);
    h
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // ------------------------------------------------------------ bank timing
    case!(Rule::tRCD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRCD");
        h.at_cycle(gap(a, t, bad), rd(0));
        h.des(40);
        h
    });
    case!(Rule::tRP, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let p = h.at_cycle(a + nck(&h, "tRAS") + 5, Cmd::Pre { ba: 0 });
        let t = nck(&h, "tRP");
        h.at_cycle(gap(p, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRPA, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let p = h.at_cycle(a + nck(&h, "tRAS") + 5, Cmd::PreAll);
        let t = h.dev.timings().nrpa() as u64;
        assert_eq!(t, nck(&h, "tRP") + 1, "8-bank device: tRPA = tRP + 1 tCK");
        h.at_cycle(gap(p, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRAS, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        h.at_cycle(gap(a, nck(&h, "tRAS"), bad), Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    // nRC = nRAS + nRP in every bin: tRC cannot be violated without tRP
    case!(Rule::tRC, &[Rule::tRP], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        h.at_cycle(a + nck(&h, "tRAS"), Cmd::Pre { ba: 0 });
        let t = nck(&h, "tRC");
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRAS_max, &[], |bad| {
        let mut h = ready(&d());
        refresh_n(&mut h, 1);
        let max = h.dev.timings().tmax("tRAS(max)").unwrap().nck as u64;
        let a = act(&mut h, 0);
        h.at_cycle(a + max + bad as u64, Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tRRD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRRD");
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 1, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tFAW, &[], |bad| {
        let mut h = ready(&d());
        let rrd = nck(&h, "tRRD");
        let a = act(&mut h, 0);
        for k in 1..4u64 {
            h.at_cycle(a + k * rrd, Cmd::Act { ba: k as u32, row: 1 });
        }
        let t = nck(&h, "tFAW");
        assert!(t > 4 * rrd);
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 4, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tCCD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
        h.at_cycle(gap(r, nck(&h, "tCCD"), bad), rd(0));
        h.des(30);
        h
    });
    case!(Rule::tWTR, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 0, false, &data4(), &opts());
        let g = (h.dev.latency().cl - 1) as u64 + 2 + nck(&h, "tWTR");
        h.at_cycle(gap(w, g, bad), rd(0));
        h.des(30);
        h
    });
    case!(Rule::tRTW, &[Rule::tWPRE], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
        let w = gap(r, 4, bad);
        h.write(w, 0, 0, false, &data4(), &opts());
        h.des(12);
        h
    });
    case!(Rule::tRTP, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRAS"), rd(0));
        let g = 2 + nck(&h, "tRTP").max(2) - 2;
        h.at_cycle(gap(r, g, bad), Cmd::Pre { ba: 0 });
        h.des(30);
        h
    });
    case!(Rule::tWR, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 0, false, &data4(), &opts());
        let end = w + h.dev.latency().wl() as u64 + 2;
        h.at_cycle(gap(end, nck(&h, "tWR"), bad), Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tDAL, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 0, true, &data4(), &opts());
        let lat = *h.dev.latency();
        let tdal = h.dev.timings().eval("tDAL", &lat).nck as u64;
        let g = lat.wl() as u64 + 2 + tdal;
        h.at_cycle(gap(w, g, bad), Cmd::Act { ba: 0, row: 4 });
        h.des(4);
        h
    });
    case!(Rule::rd_interrupt, &[], |bad| {
        let mut h = ready(&MrSetup { bl: 8, ..d() });
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
        h.at_cycle(r + 3 - !bad as u64, rd(0));
        h.des(30);
        h
    });
    case!(Rule::wr_interrupt, &[Rule::wr_strobe], |bad| {
        let mut h = ready(&MrSetup { bl: 8, ..d() });
        let a = act(&mut h, 0);
        h.at_cycle(a + 3, Cmd::Act { ba: 1, row: 3 });
        let w = a + 3 + nck(&h, "tRCD");
        h.at_cycle(w, Cmd::Wr { ba: 0, col: 0, ap: bad });
        h.at_cycle(w + 2, Cmd::Wr { ba: 1, col: 0, ap: false });
        let data: Vec<u32> = (1..=12).map(|x| x * 0x10).collect();
        h.write_data(w, &data, &opts());
        h.des(12);
        h
    });
    // ------------------------------------------------------------ mode registers
    case!(Rule::tMRD, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 3, op: 0 });
        h.at_cycle(gap(m, nck(&h, "tMRD"), bad), Cmd::Mrs { sel: 3, op: 0 });
        h.des(4);
        h
    });
    case!(Rule::tMOD, &[], |bad| {
        let s = rtt75();
        let mut h = ready(&s);
        let m = h.next_cycle() + 5;
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: MrSetup { rtt: 150, ..s }.emr1(0, false) });
        let tmod = h.dev.timings().tmax("tMOD").unwrap().nck as u64;
        odt_at(&mut h, gap(m, tmod, bad), true);
        h.des(tmod + 8);
        h
    });
    case!(Rule::odt_mrs, &[], |bad| {
        let s = rtt75();
        let mut h = ready(&s);
        let x = h.next_cycle() + 2;
        odt_at(&mut h, x, true);
        odt_at(&mut h, x + 10, false);
        let m = gap(x + 10, 3, bad);
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: MrSetup { rtt: 150, ..s }.emr1(0, false) });
        h.des(20);
        h
    });
    // ------------------------------------------------------------ refresh
    case!(Rule::tRFC, &[], |bad| {
        let mut h = ready(&d());
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        h.at_cycle(gap(r, nck(&h, "tRFC"), bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tREFI_postpone, &[], |bad| {
        let mut h = ready(&d());
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        let lim = (9 * h.dev.timings().trefi_ps / h.tck as i64) as u64;
        h.at_cycle(r + lim + bad as u64, Cmd::Ref);
        h.des(2);
        h
    });
    case!(Rule::srx_extra_ref, &[], |bad| {
        let mut h = ready(&d());
        let s = h.next_cycle() + 2;
        sre(&mut h, s);
        let x = s + 6;
        cke_up(&mut h, x);
        let xs = nck(&h, "tXSNR");
        if !bad {
            let r = x + xs;
            h.at_cycle(r, Cmd::Ref);
            {
                let n0 = nck(&h, "tRFC");
                sre(&mut h, r + n0);
            }
        } else {
            sre(&mut h, x + xs);
        }
        h.des(4);
        h
    });
    case!(Rule::tXSNR, &[], |bad| {
        let mut h = ready(&d());
        let s = h.next_cycle() + 2;
        sre(&mut h, s);
        let x = s + 6;
        cke_up(&mut h, x);
        h.at_cycle(gap(x, nck(&h, "tXSNR"), bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tXSRD, &[Rule::dll_lock], |bad| {
        let mut h = ready(&d());
        let s = h.next_cycle() + 2;
        sre(&mut h, s);
        let x = s + 6;
        cke_up(&mut h, x);
        h.at_cycle(x + nck(&h, "tXSNR"), Cmd::Act { ba: 0, row: 1 });
        h.at_cycle(gap(x, nck(&h, "tXSRD"), bad), rd(0));
        h.des(30);
        h
    });
    // ------------------------------------------------------------ power down
    case!(Rule::tCKE, &[], |bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 2;
        pde(&mut h, e);
        {
            let n0 = nck(&h, "tCKE");
            cke_up(&mut h, gap(e, n0, bad));
        }
        h.des(4);
        h
    });
    case!(Rule::tXP, &[], |bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 2;
        pde(&mut h, e);
        let p = e + 4;
        cke_up(&mut h, p);
        h.at_cycle(gap(p, nck(&h, "tXP"), bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tXARD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let e = a + 8;
        pde(&mut h, e);
        let p = e + 4;
        cke_up(&mut h, p);
        h.at_cycle(gap(p, nck(&h, "tXARD"), bad), rd(0));
        h.des(30);
        h
    });
    case!(Rule::tXARDS, &[], |bad| {
        let mut h = ready(&MrSetup { pd_slow: true, ..d() });
        let a = act(&mut h, 0);
        let e = a + 8;
        pde(&mut h, e);
        let p = e + 4;
        cke_up(&mut h, p);
        let lat = *h.dev.latency();
        let t = h.dev.timings().eval("tXARDS", &lat).nck as u64;
        assert_eq!(t, 8 - lat.al as u64);
        h.at_cycle(gap(p, t, bad), rd(0));
        h.des(30);
        h
    });
    case!(Rule::tPD_max, &[], |bad| {
        let mut h = ready(&d());
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        {
            let n0 = nck(&h, "tRFC");
            pde(&mut h, r + n0 + 2);
        }
        let lim = (9 * h.dev.timings().trefi_ps / h.tck as i64) as u64;
        cke_up(&mut h, r + lim + bad as u64);
        let c = h.cmd_cycle;
        h.until(c);
        h
    });
    case!(Rule::pd_busy, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
        let lat = *h.dev.latency();
        let end = lat.rl() as u64 + 2;
        pde(&mut h, gap(r, end, bad));
        h.des(4);
        h
    });
    case!(Rule::sr_idle, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        if bad {
            sre(&mut h, a + 10);
        } else {
            let p = h.at_cycle(a + nck(&h, "tRAS"), Cmd::Pre { ba: 0 });
            {
                let n0 = nck(&h, "tRP");
                sre(&mut h, p + n0);
            }
        }
        h.des(4);
        h
    });
    case!(Rule::tANPD, &[], |bad| {
        let mut h = ready(&rtt75());
        let o = h.next_cycle() + 2;
        odt_at(&mut h, o, true);
        {
            let n0 = nck(&h, "tANPD");
            pde(&mut h, gap(o, n0, bad));
        }
        h.des(4);
        h
    });
    case!(Rule::tAXPD, &[], |bad| {
        let mut h = ready(&rtt75());
        let e = h.next_cycle() + 2;
        pde(&mut h, e);
        let p = e + 4;
        cke_up(&mut h, p);
        {
            let n0 = nck(&h, "tAXPD");
            odt_at(&mut h, gap(p, n0, bad), true);
        }
        h.des(14);
        h
    });
    case!(Rule::odt_sr, &[], |bad| {
        let mut h = ready(&rtt75());
        let x = h.next_cycle() + 2;
        odt_at(&mut h, x, true);
        odt_at(&mut h, x + 10, false);
        sre(&mut h, gap(x + 10, 3, bad));
        h.des(4);
        h
    });
    case!(Rule::dll_lock, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 0, op: d().mr(true) });
        let a = h.at_cycle(m + 2, Cmd::Act { ba: 0, row: 1 });
        let _ = a;
        h.at_cycle(gap(m, nck(&h, "tDLLK"), bad), rd(0));
        h.des(30);
        h
    });
    // ------------------------------------------------------------ initialization
    case!(Rule::init_clock, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { cke_delta: -2 - bad as i64, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_pall, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { pall_delta: -1 - bad as i64, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_order, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { emrs_first: bad, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_refresh, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { refs: 2 - bad as u32, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_ocd, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { ocd_delta: if bad { -1 } else { 0 }, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_incomplete, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        let k = if bad { InitKnobs { stop: InitStop::BeforeOcd, ..InitKnobs::default() } } else { InitKnobs::default() };
        let c = h.init_with(&d(), &k);
        h.at_cycle(c + 3, Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::init_cke, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        let k = InitKnobs { cke_low_at: if bad { Some(0) } else { None }, ..InitKnobs::default() };
        h.init_with(&d(), &k);
        h.des(4);
        h
    });
    // ------------------------------------------------------------ OCD
    case!(Rule::ocd_usage, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: d().emr1(1, false) });
        let mut at = m + 2;
        if !bad {
            h.at_cycle(at, Cmd::Mrs { sel: 1, op: d().emr1(0, false) });
            at += 2;
        }
        h.at_cycle(at, Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::ocd_adjust, &[], |bad| {
        let s = MrSetup { bl: if bad { 8 } else { 4 }, ..d() };
        let mut h = ready(&s);
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: s.emr1(4, false) });
        h.at_cycle(m + 2, Cmd::Mrs { sel: 1, op: s.emr1(0, false) });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ state and protocol
    case!(Rule::state, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        if bad {
            h.at_cycle(a + 30, Cmd::Act { ba: 0, row: 2 });
        } else {
            let p = h.at_cycle(a + 18, Cmd::Pre { ba: 0 });
            h.at_cycle(p + 12, Cmd::Act { ba: 0, row: 2 });
        }
        h.des(4);
        h
    });
    case!(Rule::cmd_illegal, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 1;
        let cmd = if bad { Cmd::Raw { cs: false, ras: true, cas: true, we: false, x_addr: false } } else { Cmd::Nop };
        h.at_cycle(c, cmd);
        h.des(4);
        h
    });
    case!(Rule::x_cmd, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 1;
        if bad {
            h.at_cycle(c, Cmd::Raw { cs: false, ras: false, cas: true, we: true, x_addr: true });
        } else {
            h.at_cycle(c, Cmd::Act { ba: 0, row: 0 });
        }
        h.des(4);
        h
    });
    case!(Rule::x_clock, &[], |bad| {
        let mut h = ready(&d());
        let t = h.t + 100;
        if bad {
            h.at(t, |p| p.ck_c = ddr2::Bits::x(1));
        }
        h.des(4);
        h
    });
    case!(Rule::x_data, &[], |bad| {
        let mut o = opts();
        if bad {
            o.x_beat = Some(1);
        }
        wr_case(o)
    });
    case!(Rule::mr_reserved, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 3, op: bad as u32 });
        h.des(4);
        h
    });
    case!(Rule::mr_cl, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, if bad { 2999 } else { 3000 });
        h.init(&MrSetup { cl: 5, wr: 6, ..MrSetup::default() });
        h.des(4);
        h
    });
    case!(Rule::mr_wr, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init(&MrSetup { cl: 6, wr: if bad { 5 } else { 6 }, ..MrSetup::default() });
        h.des(4);
        h
    });
    case!(Rule::mr_al, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init(&MrSetup { al: if bad { 6 } else { 5 }, ..d() });
        h.des(4);
        h
    });
    case!(Rule::mr_combination, &[], |bad| {
        let w = if bad { Width::X16 } else { Width::X8 };
        let mut h = Harness::fast(w, Density::Gb1, BIN, TCK);
        h.init(&MrSetup { rdqs: true, ..d() });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ clock
    case!(Rule::tCK_abs, &[], |bad| {
        let cfg = ddr2::Config::new(Width::X8, Density::Gb1, "DDR2-400B", 5000).unwrap().with_options(fast_options());
        let mut h = Harness::new(cfg);
        let s = MrSetup { cl: 3, wr: 3, ..MrSetup::default() };
        let c = h.init(&s);
        h.until(c + 210);
        let e = h.next_cycle() + 4;
        if bad {
            h.shift_both.insert(e, -1);
        }
        h.des(12);
        h
    });
    case!(Rule::tCH_abs, &[Rule::tCL_abs], |bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 4;
        h.shift_fall.insert(e, 50 + bad as i64);
        h.des(12);
        h
    });
    case!(Rule::tCL_abs, &[Rule::tCH_abs], |bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 4;
        h.shift_fall.insert(e, -(50 + bad as i64));
        h.des(12);
        h
    });
    // ------------------------------------------------------------ command / address pins
    case!(Rule::tIS, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 2;
        let t = tms(&h, "tIS(base)") as u64;
        h.cmd_ps(c, Cmd::Act { ba: 0, row: 1 }, t - bad as u64, 1400);
        h.des(4);
        h
    });
    case!(Rule::tIH, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 2;
        let t = tms(&h, "tIH(base)") as u64;
        h.cmd_ps(c, Cmd::Act { ba: 0, row: 1 }, 1500, t - bad as u64);
        h.des(4);
        h
    });
    case!(Rule::tIPW, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 2;
        let w = h.dev.timings().frac("tIPW").0.unwrap() * TCK as i64 / 1_000_000;
        h.cmd_ps(c, Cmd::Act { ba: 0, row: 1 }, 1000, (w - 1000) as u64 - bad as u64);
        h.des(4);
        h
    });
    // ------------------------------------------------------------ write data / strobe
    case!(Rule::tDQSS, &[], |bad| {
        let mut o = opts();
        o.off = 625 + bad as i64;
        wr_case(o)
    });
    case!(Rule::tDSS, &[], |bad| {
        let mut o = opts();
        o.off = 625;
        o.fall_shift = 125 + bad as i64;
        wr_case(o)
    });
    case!(Rule::tDSH, &[], |bad| {
        let mut o = opts();
        o.off = -625;
        o.fall_shift = -125 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tDQSH, &[], |bad| {
        let mut o = opts();
        o.fall_shift = -375 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tDQSL, &[], |bad| {
        let mut o = opts();
        o.fall_shift = 375 + bad as i64;
        wr_case(o)
    });
    case!(Rule::tWPRE, &[], |bad| {
        let mut o = opts();
        o.pre = 875 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tWPST, &[], |bad| {
        let mut o = opts();
        o.post = 1000 - bad as i64;
        wr_case(o)
    });
    case!(Rule::wr_strobe, &[], |bad| {
        let mut o = opts();
        if bad {
            o.skip_edge = Some(2);
        }
        wr_case(o)
    });
    case!(Rule::tDS, &[], |bad| {
        let mut o = opts();
        o.dq_lead = 50 - bad as i64;
        o.dq_hold = 1250;
        wr_case(o)
    });
    case!(Rule::tDH, &[], |bad| {
        let mut o = opts();
        o.dq_lead = 1125 + bad as i64;
        o.dq_hold = 125 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tDIPW, &[], |bad| {
        let mut o = opts();
        o.dq_lead = 250 + bad as i64;
        o.glitch = Some((1, 125));
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 8, false, &[0x10, 0x20, 0x30, 0x40], &o);
        h.des(12);
        h
    });
    v
}

fn run_case(rule: Rule, shadow: &[Rule], f: &dyn Fn(bool) -> Harness) {
    let ok = f(false);
    assert!(ok.dev.violations().is_empty(), "{rule:?} at the limit must be clean, got:\n{}", ok.fmt_viol());
    let bad = f(true);
    let got: BTreeSet<Rule> = bad.rules();
    let mut want: BTreeSet<Rule> = shadow.iter().copied().collect();
    want.insert(rule);
    assert!(got.contains(&rule), "{rule:?} one step inside its limit not reported; got {got:?}\n{}", bad.fmt_viol());
    assert_eq!(got, want, "{rule:?}: rules reported one step inside the limit\n{}", bad.fmt_viol());
}

#[test]
fn chk_every_core_rule() {
    for (rule, shadow, f) in cases() {
        run_case(rule, shadow, &*f);
    }
}

/// Catalogue gate: every `Owner::Core` rule of the registry has a case (a rule without a case fails here, never silently).
#[test]
fn chk_covers_every_core_rule() {
    let covered: BTreeSet<Rule> = cases().iter().map(|c| c.0).collect();
    let missing: Vec<Rule> = Rule::ALL.iter().copied().filter(|r| r.owner() == Owner::Core && !covered.contains(r)).collect();
    assert!(missing.is_empty(), "core rules without a CHK case: {missing:?}");
    let dup = cases().iter().map(|c| c.0).collect::<Vec<_>>();
    let uniq: BTreeSet<Rule> = dup.iter().copied().collect();
    assert_eq!(dup.len(), uniq.len(), "a rule has two cases");
}

#[test]
fn every_timing_param_is_classified() {
    for r in ddr2::generated::TIMING_ROWS.iter() {
        assert!(ddr2::rules::classify_param(r.name).is_some(), "timing row {} has no classification", r.name);
    }
}
