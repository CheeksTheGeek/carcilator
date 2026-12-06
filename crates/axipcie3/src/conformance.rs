// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The conformance suite of the bridge model: probes of the pure model functions (register file, translation, responses, ordering,
//! interrupt handshakes, planning) against constants written here from the guide's tables, and pin traces driven through
//! [`chk::Monitor`]. `run()` reports the rules the model currently breaks; with no fault selected (`fault::current()`) it reports
//! nothing, with `Fault::X` selected it reports exactly `X.rule()` at `expected_t_ps(X)`.

use crate::chk::{MonCfg, Monitor, Snap, Violation};
use crate::fault::{self, Fault};
use crate::master;
use crate::msi::{IntxMsi, Mode};
use crate::order;
use crate::regs::{Cause, LinkInfo, Regs};
use crate::resp::{self, CplStatus, SlvCpl};
use crate::rules::Rule;
use crate::shell;
use crate::xlate::{self, AxiBar};

pub const PERIOD_PS: u64 = 4000;
/// Time of the first edge of every pin trace, and of every probe.
pub const T0: u64 = 100_000;

struct Ctx {
    out: Vec<Violation>,
}

impl Ctx {
    fn flag(&mut self, rule: Rule, t: u64, msg: &str) {
        self.out.push(Violation { rule, t_ps: t, msg: msg.to_string() });
    }
    fn expect(&mut self, rule: Rule, t: u64, ok: bool, msg: &str) {
        if !ok {
            self.flag(rule, t, msg);
        }
    }
}

/// Time at which the rule is reported for its fault: a probe reports at `T0`, a pin trace at `T0 + PERIOD_PS * edge`.
pub fn expected_t_ps(f: Fault) -> u64 {
    if f == Fault::ClkPeriod {
        // the second edge, one fault period (2 x 2001 ps) after the first
        return T0 + PERIOD_PS + 2;
    }
    T0 + PERIOD_PS * (match f {
        Fault::RstCtlEarly => 2,
        Fault::RstAxiEarly => 1,
        Fault::StrobeHole => 2,
        Fault::GlobalDisableIgnored => 4,
        Fault::BurstFixedOkay => 3,
        Fault::MissOkay => 5,
        Fault::MstFixed | Fault::MstNarrow | Fault::Cross4k => 0,
        Fault::IntxEarlyReassert => 5,
        Fault::MsiBackToBack => 3,
        Fault::MsiVectorUnchecked => 2,
        Fault::MsiDoubleGrant => 6,
        Fault::MsixNoWait => 4,
        _ => 0u64,
    })
}

/// A pin trace: one snapshot per edge from `T0`.
struct Tr {
    snaps: Vec<Snap>,
    cur: Snap,
}

impl Tr {
    fn new() -> Tr {
        Tr { snaps: Vec::new(), cur: Snap { sys_rst_n: true, axi_aresetn: true, axi_ctl_aresetn: true, msi_vector_width: 2, ..Default::default() } }
    }
    fn edge(&mut self) -> usize {
        let mut s = self.cur.clone();
        s.t_ps = T0 + PERIOD_PS * self.snaps.len() as u64;
        self.snaps.push(s);
        self.snaps.len() - 1
    }
    fn run(&self, cfg: MonCfg) -> Vec<Violation> {
        let mut m = Monitor::new(cfg);
        for s in &self.snaps {
            m.step(s);
        }
        m.violations
    }
}

fn cfg() -> MonCfg {
    MonCfg { data_bytes: 16, period_ps: PERIOD_PS, apertures: vec![(0x4000_0000, 0x4000_ffff)] }
}

/// The rules the model breaks right now (empty without a fault).
pub fn run() -> Vec<Violation> {
    let mut c = Ctx { out: Vec::new() };
    regs_probes(&mut c);
    config_probes(&mut c);
    resp_probes(&mut c);
    order_probes(&mut c);
    master_scenarios(&mut c);
    slave_scenarios(&mut c);
    int_scenarios(&mut c);
    reset_scenarios(&mut c);
    c.out
}

fn link() -> LinkInfo {
    LinkInfo { up: true, speed: 3, width: 4, bus: 5, device: 0, ltssm: 0x10 }
}

fn regs_probes(c: &mut Ctx) {
    let t = T0;
    let hdr = |o: u32| if o == 0 { 0x9038_10ee } else { 0 };
    let fresh = || Regs::new(true, true, vec![0x1_2000_0000, 0x0000_0000_5671_0000]);
    let mut r = fresh();
    // Table 14: Gen2 and Gen3 capable, Endpoint: 0x9
    c.expect(Rule::RegInfo, t, r.read(0x130, link(), &hdr) == 0x9, "Bridge Info");
    // Table 15: only bit 8 writable
    r.write(0x134, 0xffff_ffff);
    c.expect(Rule::RegStatus, t, r.read(0x134, link(), &hdr) == 0x100, "Status/Control writable bits");
    r.write(0x134, 0);
    c.expect(Rule::RegStatus, t, r.read(0x134, link(), &hdr) == 0, "Status/Control clear");
    // Table 16: every defined bit sets and write-1-clears, reserved bits read 0
    for cause in [Cause::LinkDown, Cause::HotReset, Cause::SlvUr, Cause::SlvUc, Cause::SlvEp, Cause::SlvCa, Cause::SlvIb, Cause::MstDecerr, Cause::MstSlverr] {
        let mut q = fresh();
        let want = match cause {
            Cause::LinkDown => 1 << 0,
            Cause::HotReset => 1 << 3,
            Cause::SlvUr => 1 << 20,
            Cause::SlvUc => 1 << 21,
            Cause::SlvEp => 1 << 23,
            Cause::SlvCa => 1 << 24,
            Cause::SlvIb => 1 << 25,
            Cause::MstDecerr => 1 << 26,
            Cause::MstSlverr => 1 << 27,
        };
        q.raise(cause);
        c.expect(Rule::RegDecode, t, q.read(0x138, link(), &hdr) == want, "decode bit position");
        q.write(0x138, 0);
        c.expect(Rule::RegDecode, t, q.read(0x138, link(), &hdr) == want, "writing 0 clears a bit");
        q.write(0x138, want);
        c.expect(Rule::RegDecode, t, q.read(0x138, link(), &hdr) == 0, "write 1 clears");
    }
    let mut q = fresh();
    q.decode = u32::MAX;
    c.expect(Rule::RegDecode, t, q.read(0x138, link(), &hdr) == 0x0fb0_0009, "reserved decode bits read 0");
    // Table 17: reset 0, Endpoint-writable bits
    let mut q = fresh();
    c.expect(Rule::RegMask, t, q.read(0x13c, link(), &hdr) == 0, "mask reset");
    q.write(0x13c, 0xffff_ffff);
    c.expect(Rule::RegMask, t, q.read(0x13c, link(), &hdr) == 0x0fb0_0009, "mask writable bits");
    // Table 18
    let mut q = fresh();
    q.write(0x140, 0x00ff_00ff);
    let b = q.read(0x140, link(), &hdr);
    c.expect(Rule::RegBus, t, b >> 8 & 0xff == 5 && b & 7 == 0 && b >> 16 == 0, "Bus Location");
    // Table 19
    let p = q.read(0x144, link(), &hdr);
    c.expect(Rule::RegPhy, t, p == (2 << 1 | 0x10 << 3 | 1 << 11 | 1 << 12), "PHY Status/Control");
    let down = LinkInfo { up: false, speed: 1, width: 1, ..LinkInfo::default() };
    c.expect(Rule::RegPhy, t, q.read(0x144, down, &hdr) == 0, "PHY Status/Control, link down gen1 x1");
    // reserved addresses
    let mut q = fresh();
    for o in [0x180u32, 0x1fc, 0x238, 0xffc, 0x150, 0x16c] {
        q.write(o, 0xdead_beef);
        c.expect(Rule::RegReserved, t, q.read(o, link(), &hdr) == 0, "reserved reads 0");
    }
    q.write(0x000, 0);
    c.expect(Rule::RegReserved, t, q.read(0x000, link(), &hdr) == 0x9038_10ee, "configuration header is read-only");
    // Tables 33, 34
    c.expect(Rule::RegVsec, t, q.read(0x200, link(), &hdr) == 0x0001_000b && q.read(0x204, link(), &hdr) == 0x0380_0000, "VSEC");
    // Tables 35, 36: U at 0x208 + 8n, L at 0x20C + 8n, reset from the configuration
    let mut q = fresh();
    let ok = q.read(0x208, link(), &hdr) == 1 && q.read(0x20c, link(), &hdr) == 0x2000_0000 && q.read(0x210, link(), &hdr) == 0 && q.read(0x214, link(), &hdr) == 0x5671_0000;
    q.write(0x214, 0x1234_0000);
    q.write(0x210, 0x7);
    c.expect(Rule::RegXlat, t, ok && q.xlat[1] == 0x7_1234_0000 && q.read(0x238, link(), &hdr) == 0, "AXIBAR2PCIEBAR registers");
    // Table 32: pulse
    let mut q = fresh();
    q.write(0x168, 3);
    let on = q.read(0x168, link(), &hdr) == 3 && q.cfg_ctl_pulses() == (true, true);
    q.tick();
    c.expect(Rule::RegCfgCtl, t, on && q.read(0x168, link(), &hdr) == 0, "Configuration Control pulse");
    // interrupt_out
    let mut q = fresh();
    q.raise(Cause::MstSlverr);
    let mut ok = !q.interrupt_out();
    q.write(0x13c, 1 << 27);
    ok &= q.interrupt_out();
    q.write(0x134, 0x100);
    ok &= !q.interrupt_out() && q.read(0x138, link(), &hdr) == 1 << 27;
    q.write(0x134, 0);
    q.decode = 0;
    ok &= !q.interrupt_out();
    c.expect(Rule::IntOut, t, ok, "interrupt_out");
    // Link Down only after link-up was seen
    let mut q = fresh();
    q.note_link(false);
    let none = q.decode == 0;
    q.note_link(true);
    q.note_link(false);
    c.expect(Rule::RegDecode, t, none && q.decode == 1, "Link Down only after link up");
}

fn config_probes(c: &mut Ctx) {
    let t = T0;
    let w = |base: u64, high: u64, to: u64| AxiBar { base, high, to_pcie: to };
    let rules = |b: &AxiBar| xlate::check_window(b, 48);
    // legal: 64 KB aligned translation, exactly 4 KB
    c.expect(Rule::TrnAperture, t, rules(&w(0x1234_0000, 0x1234_ffff, 0x5671_0000)).is_empty(), "legal 64 KB window");
    c.expect(Rule::TrnAperture, t, rules(&w(0x5000_0000, 0x5000_0fff, 0x1_2000_0000)).is_empty(), "legal 4 KB window");
    c.expect(Rule::TrnAperture, t, rules(&w(0x1000_0000, 0x1000_17ff, 0)) == [Rule::TrnAperture], "6 KB window rejected");
    c.expect(Rule::TrnAperture, t, rules(&w(0x1000_0000, 0x1000_07ff, 0)) == [Rule::TrnAperture], "2 KB window rejected");
    c.expect(Rule::TrnAlign, t, rules(&w(0x1234_0000, 0x1234_ffff, 0x5671_0001)) == [Rule::TrnAlign], "translation bit 0");
    c.expect(Rule::TrnAlign, t, rules(&w(0x1234_0000, 0x1234_ffff, 0x5671_8000)) == [Rule::TrnAlign], "translation bit 15");
    c.expect(Rule::TrnAlign, t, rules(&w(0x1234_0000, 0x1234_ffff, 0x5672_0000)).is_empty(), "translation bit 16 is fine");
    c.expect(Rule::TrnWidth, t, xlate::check_window(&w(0, 0xfff, 0), 48).is_empty(), "48 address bits");
    c.expect(Rule::TrnWidth, t, xlate::check_window(&w(0, 0xfff, 0), 49) == [Rule::TrnWidth], "49 address bits");
    c.expect(Rule::TrnWidth, t, xlate::check_window(&w(1 << 48, (1 << 48) + 0xfff, 0), 48) == [Rule::TrnWidth], "window above 48 bits");
    // Example 1 of the guide: AXI 0x12340ABC -> PCIe 0x56710ABC, 0xABCDF123 in an 8 KB window at 0xABCDE000 -> 0xFEDC1123
    let bars = [w(0x1234_0000, 0x1234_ffff, 0x5671_0000), w(0xabcd_e000, 0xabcd_ffff, 0xfedc_0000)];
    let tr = [0x5671_0000u64, 0xfedc_0000];
    c.expect(Rule::TrnAxiPcie, t, xlate::axi_to_pcie(&bars, &tr, 0x1234_0abc) == Some(0x5671_0abc), "Example 1 BAR 0");
    c.expect(Rule::TrnAxiPcie, t, xlate::axi_to_pcie(&bars, &tr, 0xabcd_f123) == Some(0xfedc_1123), "Example 1 BAR 1");
    c.expect(Rule::TrnAxiPcie, t, xlate::axi_to_pcie(&bars, &tr, 0x1234_ffff) == Some(0x5671_ffff), "last byte of the window");
    c.expect(Rule::TrnMiss, t, xlate::axi_to_pcie(&bars, &tr, 0x1235_0000).is_none() && xlate::axi_to_pcie(&bars, &tr, 0x1233_ffff).is_none(), "outside the windows");
    let p2a = [0x1000_0000u64, 0, 0, 0, 0, 0];
    c.expect(Rule::TrnPcieAxi, t, xlate::pcie_to_axi(&p2a, 0, 0x234) == 0x1000_0234 && xlate::pcie_to_axi(&p2a, 1, 0x10) == 0x10, "PCIe to AXI");
}

fn resp_probes(c: &mut Ctx) {
    let t = T0;
    let cpl = |status, poisoned| SlvCpl::Cpl { status, poisoned };
    let o = resp::slave_read(cpl(CplStatus::Ur, false));
    c.expect(Rule::SlvUr, t, o.resp == Some(3) && o.cause == Some(Cause::SlvUr), "UR -> DECERR + SUR");
    let o = resp::slave_read(SlvCpl::Unexpected);
    c.expect(Rule::SlvUc, t, o.resp.is_none() && o.discard && o.cause == Some(Cause::SlvUc), "unexpected completion");
    let o = resp::slave_read(SlvCpl::Timeout);
    c.expect(Rule::SlvTimeout, t, o.resp == Some(2) && o.cause.is_none(), "completion timeout -> SLVERR");
    let o = resp::slave_read(cpl(CplStatus::Success, true));
    c.expect(Rule::SlvEp, t, o.resp == Some(2) && o.cause == Some(Cause::SlvEp) && o.discard, "poisoned completion");
    let o = resp::slave_read(cpl(CplStatus::Ca, false));
    c.expect(Rule::SlvCa, t, o.resp == Some(2) && o.cause == Some(Cause::SlvCa), "CA -> SLVERR + SCA");
    let o = resp::slave_read(cpl(CplStatus::Success, false));
    c.expect(Rule::SlvCa, t, o.resp == Some(0) && o.cause.is_none(), "Successful completion");
    // slave split: 8 KB write at 0xF00 with MPS 256: pieces never cross 4 KB and never exceed MPS
    let sp = resp::slave_split(0xf00, 8192, 256);
    c.expect(Rule::SlvSplit, t, sp.iter().all(|&(a, n)| n <= 256 && a / 4096 == (a + n as u64 - 1) / 4096) && sp.iter().map(|p| p.1).sum::<usize>() == 8192, "slave split");
    c.expect(Rule::SlvOutstanding, t, resp::max_outstanding_reads() == 8, "8 outstanding reads");
    // master: Table 56
    let (cs, st) = resp::master_response(3, true);
    c.expect(Rule::MstDecerr, t, cs == Some(Cause::MstDecerr) && st == Some(CplStatus::Ur) && resp::master_response(3, false) == (Some(Cause::MstDecerr), None), "DECERR");
    let (cs, st) = resp::master_response(2, true);
    c.expect(Rule::MstSlverr, t, cs == Some(Cause::MstSlverr) && st == Some(CplStatus::Ca) && resp::master_response(2, false) == (Some(Cause::MstSlverr), None), "SLVERR");
    c.expect(Rule::MstDecerr, t, resp::master_response(0, true) == (None, None), "OKAY raises nothing");
    c.expect(Rule::MstPoison, t, resp::master_discards_poisoned(), "poisoned request discarded");
    c.expect(Rule::MstZero, t, resp::zero_length(1, 0, 0) && !resp::zero_length(1, 1, 0) && !resp::zero_length(2, 0, 0), "zero length");
    // completions of a 1 KB read at 0x20 with MPS 256, RCB 64: first up to the 64 B boundary, then 64 B pieces
    let cs = resp::completion_split(0x20, 256, 256, 64);
    c.expect(Rule::MstSplit, t, cs.iter().sum::<usize>() == 256 && cs[0] == 8 && cs[1..cs.len() - 1].iter().all(|&n| n == 16) && cs.iter().all(|&n| n * 4 <= 256), "completion split");
    // link down
    c.expect(Rule::LdWrite, t, resp::link_down(true) == 2, "link down write");
    c.expect(Rule::LdRead, t, resp::link_down(false) == 2, "link down read");
    c.expect(Rule::LdMemWr, t, !resp::link_down_keeps_memwr(), "MemWr discarded on link down");
    // Table 57
    let w: Vec<u8> = [1u32, 2, 4, 8, 16, 32].iter().map(|&v| crate::msi::vector_width(v)).collect();
    c.expect(Rule::MsiWidth, t, w == [0, 1, 2, 3, 4, 5], "msi_vector_width");
}

fn order_probes(c: &mut Ctx) {
    let t = T0;
    c.expect(Rule::OrdBresp, t, !order::may_issue_bresp(false) && order::may_issue_bresp(true), "bresp after the MemWr");
    c.expect(Rule::OrdRead, t, !order::may_start_axi_read(1, false) && order::may_start_axi_read(1, true) && order::may_start_axi_read(0, false), "read vs writes");
    c.expect(Rule::OrdCpl, t, !order::may_present_completion(1) && order::may_present_completion(0), "completion after bresp");
}

/// Drive a burst list onto the master port, one handshake per edge.
fn drive_master(tr: &mut Tr, bursts: &[master::Burst]) {
    for b in bursts {
        if b.write {
            tr.cur.m.aw_valid = true;
            tr.cur.m.aw_ready = true;
            tr.cur.m.aw_addr = b.addr;
            tr.cur.m.aw_len = b.len;
            tr.cur.m.aw_size = b.size;
            tr.cur.m.aw_burst = b.burst;
            tr.edge();
            tr.cur.m.aw_valid = false;
            for (k, (_, strb)) in b.beats.iter().enumerate() {
                tr.cur.m.w_valid = true;
                tr.cur.m.w_ready = true;
                tr.cur.m.w_strb = *strb;
                tr.cur.m.w_last = k + 1 == b.beats.len();
                tr.edge();
            }
            tr.cur.m.w_valid = false;
        } else {
            tr.cur.m.ar_valid = true;
            tr.cur.m.ar_ready = true;
            tr.cur.m.ar_addr = b.addr;
            tr.cur.m.ar_len = b.len;
            tr.cur.m.ar_size = b.size;
            tr.cur.m.ar_burst = b.burst;
            tr.edge();
            tr.cur.m.ar_valid = false;
        }
    }
}

fn master_scenarios(c: &mut Ctx) {
    // a write across a 4 KB boundary (offset 0xFC0, 256 B), a write with four partial-edge beats (offset 4, 64 B), a 1 DW write and a read
    let mut tr = Tr::new();
    let payload: Vec<u32> = (0..64).collect();
    drive_master(&mut tr, &master::plan(0x0fc0, true, 64, 0xf, 0xf, &payload, 16));
    c.out.extend(tr.run(cfg()));
    let mut tr = Tr::new();
    let payload: Vec<u32> = (0..16).collect();
    // the AW of the burst is at edge 0, its beats at 1..: the second beat (edge 2) is a middle beat
    drive_master(&mut tr, &master::plan(0x1004, true, 16, 0xc, 0x3, &payload, 16));
    c.out.extend(tr.run(cfg()));
    let mut tr = Tr::new();
    drive_master(&mut tr, &master::plan(0x2008, true, 1, 0xf, 0, &[0xdead_beef], 16));
    drive_master(&mut tr, &master::plan(0x3000, false, 32, 0xf, 0xf, &[], 16));
    c.out.extend(tr.run(cfg()));
}

fn slave_scenarios(c: &mut Ctx) {
    // a write with a FIXED burst answered by the model, a write outside every aperture, a read outside, an ordinary write
    let mut tr = Tr::new();
    let resp_w = |burst: u8, addr: u64| -> u8 {
        let (r, _) = resp::slave_burst(burst);
        if r != 0 {
            return r;
        }
        let bars = [AxiBar { base: 0x4000_0000, high: 0x4000_ffff, to_pcie: 0 }];
        if xlate::axi_to_pcie(&bars, &[0], addr).is_some() { 0 } else { 2 }
    };
    for (burst, addr) in [(1u8, 0x4000_0000u64), (0, 0x4000_0100), (1, 0x6000_0000)] {
        tr.cur.s.aw_valid = true;
        tr.cur.s.aw_ready = true;
        tr.cur.s.aw_addr = addr;
        tr.cur.s.aw_burst = burst;
        tr.edge();
        tr.cur.s.aw_valid = false;
        tr.cur.s.b_valid = true;
        tr.cur.s.b_ready = true;
        tr.cur.s.b_resp = resp_w(burst, addr);
        tr.edge();
        tr.cur.s.b_valid = false;
    }
    c.out.extend(tr.run(cfg()));
    let _ = c;
}

fn int_scenarios(c: &mut Ctx) {
    let f = fault::current();
    // interrupt_out: mask 0 with a decode bit set, then Global Disable with an unmasked bit
    let mut tr = Tr::new();
    let mut r = Regs::new(true, true, vec![]);
    r.raise(Cause::LinkDown);
    tr.cur.interrupt_out = r.interrupt_out();
    tr.edge();
    tr.edge();
    r.write(0x13c, 1);
    r.write(0x134, 0x100);
    // mask write, then status write over the control port, observed by the monitor
    for (a, d) in [(0x13cu32, 1u32), (0x134, 0x100)] {
        tr.cur.ctl.aw_valid = true;
        tr.cur.ctl.aw_ready = true;
        tr.cur.ctl.aw_addr = a;
        tr.cur.ctl.w_valid = true;
        tr.cur.ctl.w_ready = true;
        tr.cur.ctl.w_data = d;
        tr.edge();
        tr.cur.ctl.aw_valid = false;
        tr.cur.ctl.w_valid = false;
    }
    tr.cur.interrupt_out = r.interrupt_out();
    tr.edge();
    c.out.extend(tr.run(cfg()));

    // legacy interrupt: request, first grant, request falls, second grant, request again
    let mut tr = Tr::new();
    let mut m = IntxMsi::new(2);
    tr.cur.msi_enable = false;
    let mut req = false;
    let mut phase = 0;
    let mut grants = 0;
    for _ in 0..16 {
        // user: raise at edge 1; drop after the first grant; reassert after the second grant (fault: right after dropping)
        let t = tr.snaps.len();
        match phase {
            0 if t == 1 => {
                req = true;
                phase = 1;
            }
            1 if grants >= 1 => {
                req = false;
                phase = 2;
            }
            2 if (grants >= 2 || f == Fault::IntxEarlyReassert) && !req && tr.snaps.len() > 4 => {
                req = true;
                phase = 3;
            }
            _ => {}
        }
        let g = m.tick(req, 0, Mode::Legacy);
        tr.cur.intx_msi_request = req;
        tr.cur.intx_msi_grant = g;
        if g {
            grants += 1;
        }
        tr.edge();
    }
    c.out.extend(tr.run(cfg()));

    // MSI: one request pulse with vector 3 of 4 (at the limit; the fault asks for vector 4)
    let mut tr = Tr::new();
    tr.cur.msi_enable = true;
    tr.edge();
    let mut m = IntxMsi::new(2);
    let vec = if f == Fault::MsiVectorUnchecked { 4 } else { 3 };
    let hold = if f == Fault::MsiBackToBack { 2 } else { 1 };
    for k in 0..8 {
        let req = (1..=hold).contains(&k);
        let g = m.tick(req, vec, Mode::Msi);
        tr.cur.intx_msi_request = req;
        tr.cur.msi_vector_num = vec;
        tr.cur.intx_msi_grant = g;
        tr.edge();
    }
    c.out.extend(tr.run(cfg()));

    // MSI-X: one interrupt, wait for sent, a second (the fault does not wait)
    let mut tr = Tr::new();
    tr.cur.msix_enable = true;
    tr.edge();
    tr.edge();
    tr.cur.msix_int = true;
    tr.edge();
    tr.cur.msix_int = false;
    tr.edge();
    if f == Fault::MsixNoWait {
        tr.cur.msix_int = true;
        tr.edge();
        tr.cur.msix_int = false;
        tr.edge();
    }
    tr.cur.msix_sent = true;
    tr.edge();
    tr.cur.msix_sent = false;
    tr.edge();
    tr.cur.msix_int = true;
    tr.edge();
    tr.cur.msix_int = false;
    tr.cur.msix_fail = true;
    tr.edge();
    c.out.extend(tr.run(cfg()));
}

fn reset_scenarios(c: &mut Ctx) {
    // clock: 250 MHz
    let h = shell::half_period_ps(250.0).unwrap_or(0);
    let mut tr = Tr::new();
    for k in 0..4u64 {
        let mut s = tr.cur.clone();
        s.t_ps = T0 + 2 * h * k;
        tr.snaps.push(s);
    }
    c.out.extend(tr.run(cfg()));
    // resets: sys_rst_n high from edge 0; ctl at the model's edge, axi after it
    let mut tr = Tr::new();
    tr.cur.axi_aresetn = false;
    tr.cur.axi_ctl_aresetn = false;
    let ctl = shell::ctl_reset_edge() as usize;
    for k in 0..8usize {
        tr.cur.axi_ctl_aresetn = k >= ctl;
        tr.cur.axi_aresetn = if shell::axi_reset_waits_for_ctl() { k >= ctl + 1 } else { k >= 1 };
        tr.edge();
    }
    c.out.extend(tr.run(cfg()));
}
