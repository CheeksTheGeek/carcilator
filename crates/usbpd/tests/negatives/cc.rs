// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Type-C (`UPD-C*`) and physical layer (`UPD-P*`) rules: the negative of every rule and both sides of every numeric limit (the last good value reports nothing, the first bad
//! value reports exactly that rule).
use super::common::*;


use std::collections::BTreeSet;
use usbpd::bmc::{Defect, Sop};
use usbpd::cc::{MS, PinDrive, Ps, Term, US};
use usbpd::chk::Class;
use usbpd::ev::Side;
use usbpd::msg::{Hdr, Msg, ctl};
use usbpd::rules::Rule;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

/// A Source DUT: Rp on both pins, the Sink's Rd on the connected pin from `rd_at`, VBUS and VCONN as given.
#[derive(Clone, Copy)]
struct Src {
    rd_at: Ps,
    vbus_at: Option<Ps>,
    vbus_mv: u32,
    vconn_at: Option<Ps>,
    vconn_pin: usize,
    rd_gone: Option<Ps>,
    vbus_off: Option<Ps>,
    vconn_off: Option<Ps>,
    t_end: Ps,
}

impl Src {
    fn ok() -> Src {
        Src { rd_at: 10 * MS, vbus_at: Some(160 * MS), vbus_mv: 5000, vconn_at: Some(161 * MS), vconn_pin: 1, rd_gone: None, vbus_off: None, vconn_off: None, t_end: 1000 * MS }
    }
    fn trace(self) -> Trace {
        let mut s = syn_attach(Class::Source, self.rd_at, self.t_end);
        if let Some(t) = self.vbus_at {
            s.vbus(t, Side::Dut, self.vbus_mv);
        }
        if let Some(t) = self.vconn_at {
            s.vconn(t, Side::Dut, self.vconn_pin, true);
        }
        if let Some(t) = self.rd_gone {
            s.pin(t, Side::Lp, 1, OPEN);
        }
        if let Some(t) = self.vbus_off {
            s.vbus(t, Side::Dut, 0);
        }
        if let Some(t) = self.vconn_off {
            s.vconn(t, Side::Dut, self.vconn_pin, false);
        }
        s.done()
    }
}

fn src_gone() -> Src {
    Src { rd_gone: Some(500 * MS), vbus_off: Some(520 * MS), vconn_off: Some(530 * MS), t_end: 2000 * MS, ..Src::ok() }
}

#[test]
fn the_synthetic_bases_are_clean() {
    assert!(Src::ok().trace().rules().is_empty());
    assert!(src_gone().trace().rules().is_empty());
}

pub fn neg_pin_defined() -> BTreeSet<Rule> {
    let mut t = Src::ok().trace();
    t.push_event(usbpd::ev::Event::Pin { t: 20 * MS, side: Side::Dut, pin: 1, d: PinDrive { x: true, ..PinDrive::of(A30) } });
    t.rules()
}

pub fn neg_pin_conflict() -> BTreeSet<Rule> {
    let mut s = Syn::new(Class::Drp, 100 * MS);
    s.pins(0, Side::Dut, A30);
    s.raw(20 * MS, Side::Dut, 1, PinDrive { rp: 3, rd: true, ..Default::default() });
    s.done().rules()
}

pub fn neg_sink_only_rd() -> BTreeSet<Rule> {
    let mut s = Syn::new(Class::Sink, 500 * MS);
    s.pins(0, Side::Dut, RD);
    s.pin(300 * MS, Side::Dut, 0, A15);
    s.done().rules()
}

pub fn neg_source_only_rp() -> BTreeSet<Rule> {
    let mut t = Src::ok().trace();
    t.push_event(usbpd::ev::Event::Pin { t: 300 * MS, side: Side::Dut, pin: 1, d: PinDrive::of(Term::Ra) });
    t.rules()
}

/// A DRP alone on the wire: `src` ms advertising Rp, `snk` ms Rd, `gap` us of nothing in between, `n` periods.
fn drp(src: Ps, snk: Ps, gap: Ps, n: usize) -> Trace {
    let mut s = Syn::new(Class::Drp, 0);
    let mut t = 0;
    for _ in 0..n {
        s.pins(t, Side::Dut, A30);
        t += src;
        s.pins(t, Side::Dut, OPEN);
        t += gap;
        s.pins(t, Side::Dut, RD);
        t += snk;
        s.pins(t, Side::Dut, OPEN);
        t += gap;
    }
    s.pins(t, Side::Dut, A30);
    s.t.t_end = t + MS;
    s.done()
}

pub fn neg_drp_period() -> BTreeSet<Rule> {
    drp(60 * MS, 60 * MS, 100 * US, 4).rules()
}

pub fn neg_drp_duty() -> BTreeSet<Rule> {
    drp(75 * MS, 5 * MS, 100 * US, 4).rules()
}

pub fn neg_role_gap() -> BTreeSet<Rule> {
    drp(35 * MS, 35 * MS, 5 * MS, 4).rules()
}

#[test]
fn drp_limits() {
    // period tDRP = src + snk + 2 gaps: 50 .. 100 ms, duty src / period 30 .. 70 %
    let ok = |s: Ps, k: Ps| drp(s, k, 0, 4).rules();
    assert!(ok(25 * MS, 25 * MS).is_empty(), "50 ms is the shortest period");
    assert_eq!(ok(25 * MS, 25 * MS - 1), set(&[Rule::DrpPeriod]), "49.999999999 ms");
    assert!(ok(50 * MS, 50 * MS).is_empty(), "100 ms is the longest period");
    assert_eq!(ok(50 * MS, 50 * MS + 1), set(&[Rule::DrpPeriod]));
    assert!(ok(30 * MS, 70 * MS).is_empty(), "30 % duty");
    assert_eq!(ok(30 * MS - 1, 70 * MS + 1), set(&[Rule::DrpDuty]));
    assert!(ok(70 * MS, 30 * MS).is_empty(), "70 % duty");
    assert_eq!(ok(70 * MS + 1, 30 * MS - 1), set(&[Rule::DrpDuty]));
    // tDRPTransition 1 ms
    assert!(drp(37 * MS, 37 * MS, MS, 4).rules().is_empty());
    assert_eq!(drp(37 * MS, 37 * MS, MS + 1, 4).rules(), set(&[Rule::RoleGap]));
    // tErrorRecovery 25 ms: a gap of at least that is an error recovery
    assert!(drp(37 * MS, 37 * MS, 25 * MS, 2).rules().is_empty() || drp(37 * MS, 37 * MS, 25 * MS, 2).rules().iter().all(|r| *r == Rule::DrpPeriod));
    assert!(drp(37 * MS, 37 * MS, 25 * MS - 1, 2).rules().contains(&Rule::RoleGap));
}

#[test]
fn error_recovery_gap_after_vconn() {
    // an Attached.SRC that supplied VCONN stays in ErrorRecovery for 240 ms
    let build = |gap: Ps| {
        let mut s = syn_attach(Class::Source, 10 * MS, 2000 * MS);
        s.vbus(160 * MS, Side::Dut, 5000).vconn(161 * MS, Side::Dut, 1, true);
        s.pins(500 * MS, Side::Dut, OPEN);
        s.pins(500 * MS + gap, Side::Dut, A30);
        s.pin(500 * MS, Side::Lp, 1, OPEN);
        s.vbus(520 * MS, Side::Dut, 0).vconn(530 * MS, Side::Dut, 1, false);
        s.done().rules()
    };
    assert!(build(240 * MS).is_empty());
    assert_eq!(build(240 * MS - 1), set(&[Rule::RoleGap]));
}

pub fn neg_attach_debounce() -> BTreeSet<Rule> {
    Src { vbus_at: Some(10 * MS + 100 * MS - 1), vconn_at: Some(10 * MS + 100 * MS + MS), ..Src::ok() }.trace().rules()
}

#[test]
fn attach_debounce_limit() {
    let at = |d: Ps| Src { vbus_at: Some(10 * MS + d), vconn_at: Some(10 * MS + d + MS), ..Src::ok() }.trace().rules();
    assert!(at(100 * MS).is_empty());
    assert_eq!(at(100 * MS - 1), set(&[Rule::AttachDebounce]));
}

pub fn neg_vbus_on() -> BTreeSet<Rule> {
    Src { vbus_at: None, vconn_at: None, ..Src::ok() }.trace().rules()
}

#[test]
fn vbus_on_limit() {
    // tCCDebounce 200 ms + tVBUSON 275 ms after the Rd
    let at = |d: Ps| Src { vbus_at: Some(10 * MS + d), vconn_at: Some(10 * MS + d + MS), ..Src::ok() }.trace().rules();
    assert!(at(475 * MS).is_empty());
    assert_eq!(at(475 * MS + 1), set(&[Rule::VbusOn]));
}

pub fn neg_vbus_off() -> BTreeSet<Rule> {
    Src { vbus_off: None, ..src_gone() }.trace().rules()
}

#[test]
fn vbus_off_limit() {
    // tSRCDisconnect 20 ms + tVBUSOFF 650 ms after the Sink's Rd is gone
    let at = |d: Ps| Src { vbus_off: Some(500 * MS + d), ..src_gone() }.trace().rules();
    assert!(at(670 * MS).is_empty());
    assert_eq!(at(670 * MS + 1), set(&[Rule::VbusOff]));
}

pub fn neg_vconn_on() -> BTreeSet<Rule> {
    Src { vconn_at: Some(160 * MS + 2 * MS + 1), ..Src::ok() }.trace().rules()
}

#[test]
fn vconn_on_limit() {
    let at = |d: Ps| Src { vconn_at: Some(160 * MS + d), ..Src::ok() }.trace().rules();
    assert!(at(2 * MS).is_empty());
    assert!(at(0).is_empty(), "VCONN may be applied before VBUS is vSafe5V");
    assert_eq!(at(2 * MS + 1), set(&[Rule::VconnOn]));
}

pub fn neg_vconn_pin() -> BTreeSet<Rule> {
    Src { vconn_pin: 0, ..Src::ok() }.trace().rules()
}

pub fn neg_vconn_off() -> BTreeSet<Rule> {
    Src { vconn_off: None, ..src_gone() }.trace().rules()
}

#[test]
fn vconn_off_limit() {
    // tSRCDisconnect 20 ms + tVCONNOFF 35 ms
    let at = |d: Ps| Src { vconn_off: Some(500 * MS + d), ..src_gone() }.trace().rules();
    assert!(at(55 * MS).is_empty());
    assert_eq!(at(55 * MS + 1), set(&[Rule::VconnOff]));
}

pub fn neg_no_vbus_unattached() -> BTreeSet<Rule> {
    let mut s = Syn::new(Class::Source, 1000 * MS);
    s.pins(0, Side::Dut, A30);
    s.pins(0, Side::Lp, OPEN);
    s.vbus(100 * MS, Side::Dut, 5000);
    s.vconn(101 * MS, Side::Dut, 1, true);
    s.done().rules()
}

pub fn neg_ra_ra() -> BTreeSet<Rule> {
    let mut s = Syn::new(Class::Source, 1000 * MS);
    s.pins(0, Side::Dut, A30);
    s.pin(0, Side::Lp, 0, OPEN);
    s.pin(0, Side::Lp, 1, Term::Ra);
    s.vbus(300 * MS, Side::Dut, 5000);
    s.vconn(301 * MS, Side::Dut, 1, true);
    s.done().rules()
}

/// USB PD only in the Attached states (TC Table 4-18): a Sink DUT (Rd on both pins) whose Source presents Rp on the connected pin from 10 ms and supplies VBUS from `vbus_at`; the
/// DUT sends a GoodCRC at `gc_at`, the Source sends a message at `lp_at` (a message that is not acknowledged is not an error of the DUT while it cannot be attached).
fn pd_snk(vbus_at: Ps, lp_at: Option<Ps>, gc_at: Option<Ps>) -> Trace {
    let mut s = Syn::new(Class::Sink, 1000 * MS);
    s.pins(0, Side::Dut, RD);
    s.pin(0, Side::Lp, 0, OPEN);
    s.pin(10 * MS, Side::Lp, 1, A30);
    s.vbus(vbus_at, Side::Lp, 5000);
    s.t.cfg.pd = true;
    let h = Hdr { mtype: ctl::GET_SINK_CAP, rev: 2, ..Default::default() };
    if let Some(t) = lp_at {
        s.t.items.push(Item::F(frame_of(Side::Lp, &Msg::control(Sop::Sop, h), t)));
    }
    if let Some(t) = gc_at {
        let g = Hdr { mtype: ctl::GOOD_CRC, rev: 2, ..Default::default() };
        s.t.items.push(Item::F(frame_of(Side::Dut, &Msg::control(Sop::Sop, g), t)));
    }
    s.done()
}

/// The same for a Source DUT (Rp on both pins, the Sink's Rd on the connected pin from 10 ms, VBUS of the DUT from 150 ms); `rd_gone`: the Sink's Rd goes away.
fn pd_src(lp_at: Option<Ps>, gc_at: Option<Ps>, rd_gone: Option<(Ps, Ps)>) -> Trace {
    // no VBUS: the DUT is attached from the termination pair alone (the Sink's VBUS detection is the Sink's condition), and no VBUS keeps the rules of the Source's start out of the way
    let mut s = Syn::new(Class::Source, 480 * MS);
    s.pins(0, Side::Dut, A30);
    s.pin(0, Side::Lp, 0, OPEN);
    s.pin(10 * MS, Side::Lp, 1, RD);
    if let Some((off, on)) = rd_gone {
        s.pin(off, Side::Lp, 1, OPEN);
        s.pin(on, Side::Lp, 1, RD);
    }
    s.t.cfg.pd = true;
    let h = Hdr { mtype: ctl::GET_SINK_CAP, rev: 2, ..Default::default() };
    if let Some(t) = lp_at {
        s.t.items.push(Item::F(frame_of(Side::Lp, &Msg::control(Sop::Sop, h), t)));
    }
    if let Some(t) = gc_at {
        let g = Hdr { mtype: ctl::GOOD_CRC, rev: 2, ..Default::default() };
        s.t.items.push(Item::F(frame_of(Side::Dut, &Msg::control(Sop::Sop, g), t)));
    }
    s.done()
}

pub fn neg_pd_unattached() -> BTreeSet<Rule> {
    // the Source sends a message 50 ms after its Rp appeared, the Sink (not attached before tCCDebounce and VBUS) acknowledges it
    pd_snk(150 * MS, Some(50 * MS), Some(51 * MS)).rules()
}

#[test]
fn pd_unattached_limits() {
    // a Sink: attached at the later of (Rp + tCCDebounce = 110 ms) and the VBUS detection
    assert!(pd_snk(150 * MS, None, Some(150 * MS)).rules().is_empty(), "VBUS at 150 ms: a frame from 150 ms on is clean");
    assert_eq!(pd_snk(150 * MS, None, Some(150 * MS - 1)).rules(), set(&[Rule::PdUnattached]), "one picosecond before VBUS");
    assert!(pd_snk(105 * MS, None, Some(110 * MS)).rules().is_empty(), "VBUS before the debounce: 10 ms + tCCDebounce is the limit");
    assert_eq!(pd_snk(105 * MS, None, Some(110 * MS - 1)).rules(), set(&[Rule::PdUnattached]), "one picosecond before tCCDebounce");
    // a message of the Source that arrives before the Sink can be attached needs no GoodCRC and is not judged
    assert!(pd_snk(150 * MS, Some(50 * MS), None).rules().is_empty());
    // a Source: attached tCCDebounce after the Sink's Rd (10 ms)
    assert!(pd_src(None, Some(110 * MS), None).rules().is_empty());
    assert_eq!(pd_src(None, Some(110 * MS - 1), None).rules(), set(&[Rule::PdUnattached]));
    // the Sink's Rd gone for tErrorRecovery (25 ms): not attached any more; a gap of exactly 25 ms keeps the attachment
    let off = 200 * MS;
    assert!(pd_src(None, Some(off + 25 * MS), Some((off, off + 25 * MS))).rules().is_empty());
    assert!(pd_src(None, Some(off + 25 * MS + 1), Some((off, off + 25 * MS))).rules().is_empty(), "the gap ended 25 ms after it began: the attachment is kept");
    assert_eq!(pd_src(None, Some(off + 25 * MS + 1), Some((off, off + 25 * MS + 1))).rules(), set(&[Rule::PdUnattached]), "gone one picosecond longer than 25 ms");
    assert_eq!(pd_src(None, Some(off + 25 * MS + 1), Some((off, off + 40 * MS))).rules(), set(&[Rule::PdUnattached]), "gone longer than 25 ms");
    assert_eq!(pd_src(None, Some(off + 40 * MS + 1), Some((off, off + 40 * MS))).rules(), set(&[Rule::PdUnattached]), "and the debounce starts over after it returns");
    assert!(pd_src(None, Some(off + 40 * MS + 100 * MS), Some((off, off + 40 * MS))).rules().is_empty());
}

/// The partner sends a message (and its two retries) before the golden DUT can be attached: the DUT does not answer, the run is clean and the contract is negotiated afterwards.
#[test]
fn a_message_before_attach_gets_no_answer() {
    for (name, mut s) in [("sink DUT", Setup::snk(vec![], vec![], 1500)), ("source DUT", Setup::src(vec![], 1500))] {
        s.lp_faults = vec![usbpd::node::Fault::PreAttachMsg];
        let t = s.trace();
        let frames: Vec<&usbpd::chk::Frame> = t.items.iter().filter_map(|i| if let Item::F(f) = i { Some(f) } else { None }).collect();
        let early_lp = frames.iter().filter(|f| f.side == Side::Lp && f.start < 100 * MS).count();
        let early_dut = frames.iter().filter(|f| f.side == Side::Dut && f.start < 100 * MS).count();
        assert_eq!((early_lp, early_dut), (3, 0), "{name}: the partner's frames before 100 ms and the DUT's");
        assert!(frames.iter().any(|f| f.side == Side::Dut), "{name}: the DUT talks once it is attached");
    }
}

// ---- PHY -------------------------------------------------------------------------------------------------------------------------------------------

fn phy_base() -> Trace {
    let mut t = Src::ok().trace();
    t.t_end = 2000 * MS;
    t.cfg.pd = false;
    t
}

/// An unsolicited GoodCRC of the DUT at `start` (it acknowledges nothing, the protocol layer ignores it): the vehicle for coding and timing defects.
fn vehicle(start: Ps) -> usbpd::chk::Frame {
    let h = Hdr { mtype: ctl::GOOD_CRC, rev: 2, ..Default::default() };
    frame_of(Side::Dut, &Msg::control(Sop::Sop, h), start)
}

fn with_defect(d: Defect) -> BTreeSet<Rule> {
    let mut t = phy_base();
    let mut f = vehicle(1000 * MS);
    f.defects = vec![d];
    t.push_frame(f);
    t.rules()
}

pub fn neg_ui_range() -> BTreeSet<Rule> {
    with_defect(Defect::UiRange)
}
pub fn neg_bit_rate() -> BTreeSet<Rule> {
    with_defect(Defect::BitRate)
}
pub fn neg_preamble() -> BTreeSet<Rule> {
    with_defect(Defect::Preamble)
}
pub fn neg_bmc_coding() -> BTreeSet<Rule> {
    with_defect(Defect::Coding)
}
pub fn neg_symbol() -> BTreeSet<Rule> {
    with_defect(Defect::Symbol)
}
pub fn neg_ordered_set() -> BTreeSet<Rule> {
    with_defect(Defect::OrderedSet)
}
pub fn neg_crc() -> BTreeSet<Rule> {
    with_defect(Defect::Crc)
}
pub fn neg_eop() -> BTreeSet<Rule> {
    with_defect(Defect::Eop)
}
pub fn neg_reset_payload() -> BTreeSet<Rule> {
    with_defect(Defect::ResetPayload)
}

fn timing(f: impl FnOnce(&mut usbpd::chk::Frame)) -> BTreeSet<Rule> {
    let mut t = phy_base();
    let mut v = vehicle(1000 * MS);
    f(&mut v);
    t.push_frame(v);
    t.rules()
}

pub fn neg_end_drive() -> BTreeSet<Rule> {
    timing(|f| f.release = f.end + 23 * US + 1)
}

pub fn neg_hold_low() -> BTreeSet<Rule> {
    timing(|f| f.last_edge = f.release - US + 1)
}

#[test]
fn phy_timing_limits() {
    assert!(timing(|f| f.release = f.end + 23 * US).is_empty(), "tEndDriveBMC 23 us");
    assert_eq!(timing(|f| f.release = f.end + 23 * US + 1), set(&[Rule::EndDrive]));
    assert!(timing(|f| f.last_edge = f.release - US).is_empty(), "tHoldLowBMC 1 us");
    assert_eq!(timing(|f| f.last_edge = f.release - US + 1), set(&[Rule::HoldLow]));
    // a transmission that ends high has no hold time
    assert!(timing(|f| {
        f.last_level = true;
        f.last_edge = f.release;
    })
    .is_empty());
}

fn two_frames(gap: i64) -> BTreeSet<Rule> {
    let mut t = phy_base();
    let a = vehicle(1000 * MS);
    let mut b = vehicle(1000 * MS);
    let s = (a.end as i64 + gap) as Ps;
    let d = b.release - b.start;
    let e = b.end - b.start;
    let l = b.last_edge - b.start;
    b.start = s;
    b.end = s + e;
    b.release = s + d;
    b.last_edge = s + l;
    t.push_frame(a);
    t.push_frame(b);
    t.rules()
}

pub fn neg_inter_frame_gap() -> BTreeSet<Rule> {
    two_frames(25 * US as i64 - 1)
}

pub fn neg_collision() -> BTreeSet<Rule> {
    // the second frame starts 2 us before the first one let go of the line
    two_frames(3 * US as i64)
}

#[test]
fn inter_frame_gap_limit() {
    // the frame ends 5 us before its release: a start 25 us after the end of the last bit is the limit
    assert!(two_frames(25 * US as i64).is_empty());
    assert_eq!(two_frames(25 * US as i64 - 1), set(&[Rule::InterFrameGap]));
    assert!(!two_frames(5 * US as i64).is_empty());
}

#[test]
fn gate_cc_and_phy() {
    let cases: Vec<(Rule, BTreeSet<Rule>)> = vec![
        (Rule::PinDefined, neg_pin_defined()),
        (Rule::PinDefined, neg_pin_conflict()),
        (Rule::SinkOnlyRd, neg_sink_only_rd()),
        (Rule::SourceOnlyRp, neg_source_only_rp()),
        (Rule::DrpPeriod, neg_drp_period()),
        (Rule::DrpDuty, neg_drp_duty()),
        (Rule::RoleGap, neg_role_gap()),
        (Rule::AttachDebounce, neg_attach_debounce()),
        (Rule::VbusOn, neg_vbus_on()),
        (Rule::VbusOff, neg_vbus_off()),
        (Rule::VconnOn, neg_vconn_on()),
        (Rule::VconnPin, neg_vconn_pin()),
        (Rule::VconnOff, neg_vconn_off()),
        (Rule::NoVbusUnattached, neg_no_vbus_unattached()),
        (Rule::RaRaNoAttach, neg_ra_ra()),
        (Rule::PdUnattached, neg_pd_unattached()),
        (Rule::UiRange, neg_ui_range()),
        (Rule::BitRateDrift, neg_bit_rate()),
        (Rule::Preamble, neg_preamble()),
        (Rule::BmcCoding, neg_bmc_coding()),
        (Rule::SymbolCode, neg_symbol()),
        (Rule::OrderedSet, neg_ordered_set()),
        (Rule::Crc32, neg_crc()),
        (Rule::Eop, neg_eop()),
        (Rule::ResetSignalling, neg_reset_payload()),
        (Rule::EndDrive, neg_end_drive()),
        (Rule::HoldLow, neg_hold_low()),
        (Rule::InterFrameGap, neg_inter_frame_gap()),
        (Rule::Collision, neg_collision()),
    ];
    for (r, got) in cases {
        assert_eq!(got, set(&[r]), "negative of {}", r.id());
    }
}
