// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit and picosecond-exact tests: for every numeric limit of the checkers the value on the limit passes and the value one picosecond
//! (or one unit) beyond it is reported. Limits that come from the specification cite it in `rules.rs`; the others are "defined here".
mod common;
use common::*;
use ufs::chk::{ChkCfg, LinkChk, Rail, INIT_MAX_PS, NOP_MAX_PS, PS_MS, PS_US, VCCQ2_MAX_PS, VCCQ_MAX_PS, VCC_MAX_PS};
use ufs::desc::*;
use ufs::dev::{DevCfg, DevFault, Device, ResetKind};
use ufs::drv::{Drv, DrvFault, HostEnv};
use ufs::hci::{HciFault, reg};
use ufs::rules::Rule;
use ufs::scen::session;
use ufs::sys::Sys;
use ufs::upiu::{qf, qop, Upiu};

fn rules_of(c: &LinkChk) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn pulse(c: &mut LinkChk, t0: u64, low: u64) {
    c.rst(t0, false);
    c.rst(t0 + low, true);
}

// ---- RST_n: Table 7.1 (tRSTW 1 us, tRSTH 1 us, tRSTF 100 ns)
#[test]
fn rst_pulse_widths_around_the_limits() {
    for (low, want) in [(1_000_000u64, vec![]), (999_999, vec!["UFS-T3"]), (100_001, vec!["UFS-T3"]), (100_000, vec![]), (50_000, vec![])] {
        let mut c = LinkChk::new(ChkCfg::default());
        pulse(&mut c, 10_000_000, low);
        assert_eq!(rules_of(&c), want, "RST_n low for {low} ps");
    }
}

#[test]
fn rst_high_period_around_the_limit() {
    for (high, want) in [(1_000_000u64, vec![]), (999_999, vec!["UFS-T4"])] {
        let mut c = LinkChk::new(ChkCfg::default());
        pulse(&mut c, 10_000_000, 2_000_000);
        pulse(&mut c, 12_000_000 + high, 2_000_000);
        assert_eq!(rules_of(&c), want, "RST_n high for {high} ps");
    }
}

#[test]
fn device_detects_exactly_the_pulses_the_table_names() {
    for (low, resets) in [(1_000_000u64, true), (999_999, false), (100_001, false), (100_000, false), (2_000_000, true)] {
        let mut d = Device::new(DevCfg::default());
        d.rst_pin(0, false);
        assert_eq!(d.rst_pin(low, true), resets, "RST_n low for {low} ps");
    }
    let mut d = Device::new(DevCfg::default());
    d.fault = DevFault::RstGlitch;
    d.rst_pin(0, false);
    assert!(d.rst_pin(100_000, true), "the defect resets on a 100 ns pulse");
    d.reset(5, ResetKind::PowerOn);
}

// ---- supply ramps: Table 6.5 (tPRUH 35 ms, tPRUL 25 ms, tPRUV 20 ms)
#[test]
fn supply_ramps_around_the_limits() {
    for (rail, max, id) in [(Rail::Vcc, VCC_MAX_PS, "UFS-T5"), (Rail::Vccq2, VCCQ2_MAX_PS, "UFS-T6"), (Rail::Vccq, VCCQ_MAX_PS, "UFS-T7")] {
        for (d, want) in [(0i64, vec![]), (1, vec![id]), (-1, vec![])] {
            let mut c = LinkChk::new(ChkCfg::default());
            c.rail(1_000, rail, true);
            c.rail((1_000 + max + d) as u64, rail, false);
            assert_eq!(rules_of(&c), want, "{rail:?} ramp {max}{d:+} ps");
        }
    }
    assert_eq!((VCC_MAX_PS, VCCQ2_MAX_PS, VCCQ_MAX_PS), (35 * PS_MS as i64, 25 * PS_MS as i64, 20 * PS_MS as i64));
}

// ---- NOP IN response time (defined here: 50 us), picosecond exact through the whole system
#[test]
fn nop_response_time_is_exact_to_the_picosecond() {
    // request arrives at the device when its last word has been sent; the NOP IN (8 words) arrives 8 word times after the latency
    let word = 10_000;
    for (extra, want) in [(0i64, vec![]), (1, vec![Rule::NopResponse]), (-1, vec![])] {
        let mut cfg = DevCfg::default();
        cfg.lat.nop = (NOP_MAX_PS - 8 * word + extra) as u64;
        let mut s = Sys::new(cfg);
        s.advance(1_000_000);
        // enable the controller far enough to send a NOP OUT
        let mut d = Drv::new(s, 1);
        d.init_hc().unwrap();
        d.link_startup().unwrap();
        d.setup_lists();
        let r = d.nop().unwrap();
        assert_eq!(r.ocs, 0);
        assert_eq!(d.e.chk.rules(), want, "latency {extra:+} ps over the limit");
    }
}

// ---- fDeviceInit: the device clears it within 5 ms (defined here)
fn feed(c: &mut LinkChk, t: u64, req: &Upiu, resp: &Upiu) {
    c.upiu(t, true, &req.to_bytes());
    c.upiu(t + 1_000, false, &resp.to_bytes());
}

#[test]
fn device_init_time_is_exact_to_the_picosecond() {
    for (extra, want) in [(0i64, vec![]), (1, vec![Rule::InitFlagClears])] {
        let mut c = LinkChk::new(ChkCfg::default());
        let set = Upiu::query_req(1, qf::WRITE, qop::SET_FLAG, 1, 0, 0);
        let mut sr = Upiu::query_resp(&set, 0);
        sr.tsf[11] = 0;
        feed(&mut c, 1_000_000, &set, &sr);
        let t_set_resp = 1_000_000 + 1_000;
        let rd = Upiu::query_req(2, qf::READ, qop::READ_FLAG, 1, 0, 0);
        let mut rr = Upiu::query_resp(&rd, 0);
        rr.tsf[11] = 1;
        c.upiu(t_set_resp + INIT_MAX_PS as u64 + extra as u64 - 1_000, true, &rd.to_bytes());
        c.upiu(t_set_resp + INIT_MAX_PS as u64 + extra as u64, false, &rr.to_bytes());
        assert_eq!(c.rules(), want, "fDeviceInit read {extra:+} ps after the limit");
    }
}

// ---- answers a device must give (REJECT, TASK MANAGEMENT RESPONSE): 50 us, defined here
#[test]
fn reject_deadline_is_exact_to_the_picosecond() {
    for (extra, want) in [(0u64, vec![]), (1, vec![Rule::RejectInvalid])] {
        let mut c = LinkChk::new(ChkCfg::default());
        let mut bad = Upiu::nop_out(1);
        bad.b0 = 0x07;
        c.negative(true);
        c.upiu(1_000_000, true, &bad.to_bytes());
        c.tick(1_000_000 + NOP_MAX_PS as u64 + extra);
        assert_eq!(c.rules(), want, "no REJECT {extra} ps after the limit");
    }
}

// ---- controller: HCE within 1 ms (defined here) and the 40 us unit of the interrupt aggregation timer (5.3.11)
#[test]
fn hce_time_is_exact_to_the_picosecond() {
    for (lat, want) in [(PS_MS, vec![]), (PS_MS + 1, vec![Rule::HceReady]), (PS_MS - 1, vec![])] {
        let mut s = Sys::new(DevCfg::default());
        s.hci.lat.hce = lat;
        s.w32(reg::HCE, 1);
        s.advance(5 * PS_MS);
        assert_eq!(s.hchk.rules(), want, "HCE latency {lat} ps");
    }
}

#[test]
fn aggregation_timer_fires_exactly_iatoval_times_40_us_after_the_first_response() {
    for val in [1u32, 2, 0x10, 0xff] {
        let mut s = Sys::new(DevCfg::default());
        let mut d = Drv::new(s_take(&mut s), 1);
        d.init_hc().unwrap();
        d.link_startup().unwrap();
        d.setup_lists();
        // consume the unit attention with an interrupt command first
        let _ = d.tur(0).unwrap();
        d.w(reg::IS, ufs::hci::isb::UTRCS);
        d.regular = true;
        d.set_ia(31, val);
        let r = d.tur(0).unwrap();
        assert!(r.good());
        let t_done = d.e.hci.last_complete_at;
        d.wait_irq(20 * PS_MS);
        let t_irq = *d.e.irq_rises.last().unwrap();
        assert_eq!(t_irq - t_done, u64::from(val) * 40 * PS_US, "IATOVAL {val}");
        assert_eq!(d.e.hchk.rules(), vec![]);
        assert_eq!(d.e.chk.rules(), vec![]);
    }
}

fn s_take(s: &mut Sys) -> Sys {
    std::mem::replace(s, Sys::new(DevCfg::default()))
}

#[test]
fn aggregation_threshold_register_fields_hold_their_largest_values() {
    let s = Sys::new(DevCfg::default());
    let mut d = Drv::new(s, 1);
    d.init_hc().unwrap();
    d.link_startup().unwrap();
    d.setup_lists();
    d.set_ia(31, 0xff);
    let v = d.r(reg::UTRIACR);
    assert_eq!(v >> 8 & 0x1f, 31);
    assert_eq!(v & 0xff, 0xff);
    assert_eq!(v >> 31, 1);
    assert_eq!(d.e.hchk.rules(), vec![]);
}

// ---- attributes: values on the limit are accepted, one above is Invalid VALUE
#[test]
fn attribute_value_limits() {
    let s = Sys::new(DevCfg::default());
    let mut d = Drv::new(s, 1);
    d.init_hc().unwrap();
    d.link_startup().unwrap();
    d.setup_lists();
    assert_eq!(d.q_write_attr(ATTR_ICC_LEVEL, 0x0f).unwrap(), 0);
    assert_eq!(d.q_write_attr(ATTR_ICC_LEVEL, 0x10).unwrap(), 0xfa);
    for v in 1..=u64::from(RTT_CAP) {
        assert_eq!(d.q_write_attr(ATTR_MAX_NUM_RTT, v).unwrap(), 0, "bMaxNumOfRTT {v}");
    }
    assert_eq!(d.q_write_attr(ATTR_MAX_NUM_RTT, u64::from(RTT_CAP) + 1).unwrap(), 0xfa);
    let (c, v) = d.q_read_attr(ATTR_MAX_NUM_RTT).unwrap();
    assert_eq!((c, v), (0, u64::from(RTT_CAP)));
    assert_eq!(d.e.chk.rules(), vec![]);
}

#[test]
fn writes_with_every_legal_number_of_outstanding_rtts_raise_nothing() {
    for rtt in 1..=u64::from(RTT_CAP) {
        let s = Sys::new(DevCfg::default());
        let mut d = Drv::new(s, 1);
        d.full_init().unwrap();
        d.q_write_attr(ATTR_MAX_NUM_RTT, rtt).unwrap();
        let _ = d.tur(0).unwrap();
        for n in [1u32, 4, 5, 16] {
            let data = vec![0x5a; (n * BLOCK) as usize];
            let r = d.write_blocks(0, 3, &data).unwrap();
            assert!(r.good(), "{rtt} RTTs, {n} blocks");
            let r = d.read_blocks(0, 3, n as u16).unwrap();
            assert_eq!(r.data, data);
        }
        assert_eq!(d.e.chk.rules(), vec![], "bMaxNumOfRTT {rtt}");
        assert_eq!(d.e.hchk.rules(), vec![], "bMaxNumOfRTT {rtt}");
    }
}

// ---- descriptors: LENGTH below, at and above bLength
#[test]
fn read_descriptor_length_around_blength() {
    let s = Sys::new(DevCfg::default());
    let mut d = Drv::new(s, 1);
    d.full_init().unwrap();
    for (len, got) in [(0x58u16, 0x58usize), (0x59, 0x59), (0x5a, 0x59), (0xffff, 0x59), (1, 1)] {
        let (c, data) = d.q_read_desc(didn::DEVICE, 0, len).unwrap();
        assert_eq!((c, data.len()), (0, got), "LENGTH {len:#x}");
    }
    let (c, _) = d.q_read_desc(didn::DEVICE, 0, 0).unwrap();
    assert_eq!(c, 0xf9, "LENGTH 0");
    assert_eq!(d.e.chk.rules(), vec![]);
}

// ---- UPIU size: Total EHS Length 3 is the largest legal value, 4 is not
#[test]
fn ehs_length_limit() {
    for (n, want) in [(0u8, vec![]), (3, vec![]), (4, vec![Rule::EhsRules])] {
        let mut c = LinkChk::new(ChkCfg::default());
        let mut u = Upiu::command(1, 0, false, false, 0, &[0, 0, 0, 0, 0, 0]);
        u.ehs_len = n;
        u.ehs = vec![0; 32 * n as usize];
        c.upiu(1_000_000, true, &u.to_bytes());
        assert_eq!(c.rules(), want, "Total EHS Length {n}");
    }
}

// ---- revisions: the same session on UFS 3.1 and 4.0; a device of one revision is reported by a checker of the other
#[test]
fn both_revisions_run_the_session_clean() {
    for rev in [Rev::V31, Rev::V40] {
        let r = run_cfg(rev_cfg(rev), DrvFault::None, DevFault::None, HciFault::None, &opts(1));
        assert!(r.res.is_ok() && r.rules.is_empty(), "{rev:?}: {}", dump(&r));
    }
}

#[test]
fn a_device_of_the_other_revision_is_reported() {
    let cfg = rev_cfg(Rev::V31);
    let mut sys = Sys::new(cfg);
    sys.chk = LinkChk::new(ChkCfg { rev: Rev::V40, lus: DevCfg::default().lus, rpmb_adv: false });
    let mut d = Drv::new(sys, 1);
    let res = session(&mut d, &opts(1));
    let _ = res;
    let rules = d.e.chk.rules();
    assert!(rules.contains(&Rule::SpecVersion), "{rules:?}");
    assert!(rules.contains(&Rule::ResetDefaults), "{rules:?}");
}

#[test]
fn extra_header_segments_exist_in_4_0_only() {
    for (rev, n, want) in [(Rev::V31, 0u8, vec![]), (Rev::V31, 1, vec![Rule::EhsRules]), (Rev::V40, 1, vec![]), (Rev::V40, 3, vec![]), (Rev::V40, 4, vec![Rule::EhsRules])] {
        let mut c = LinkChk::new(ChkCfg { rev, ..ChkCfg::default() });
        let mut u = Upiu::command(1, 0, false, false, 0, &[0, 0, 0, 0, 0, 0]);
        u.ehs_len = n;
        u.ehs = vec![0; 32 * n as usize];
        c.upiu(1_000_000, true, &u.to_bytes());
        assert_eq!(c.rules(), want, "{rev:?}: Total EHS Length {n}");
    }
}

#[test]
fn ext_iid_is_reserved_in_3_1_and_defined_in_4_0() {
    for (rev, want) in [(Rev::V31, vec![Rule::ReservedZero]), (Rev::V40, vec![])] {
        let mut c = LinkChk::new(ChkCfg { rev, ..ChkCfg::default() });
        let mut u = Upiu::command(1, 0, false, false, 0, &[0, 0, 0, 0, 0, 0]);
        u.set_iid(0, 3);
        c.upiu(1_000_000, true, &u.to_bytes());
        assert_eq!(c.rules(), want, "{rev:?}: EXT_IID in byte 7");
    }
}

#[test]
fn bextiiden_exists_in_4_0_only() {
    for (rev, want) in [(Rev::V31, 0xfdu8), (Rev::V40, 0x00)] {
        let mut d = Drv::new(Sys::new(rev_cfg(rev)), 1);
        d.full_init().unwrap();
        assert_eq!(d.q_write_attr(ATTR_EXT_IID_EN, 0).unwrap(), want, "{rev:?}");
        assert_eq!(d.e.chk.rules(), vec![], "{rev:?}");
    }
}
