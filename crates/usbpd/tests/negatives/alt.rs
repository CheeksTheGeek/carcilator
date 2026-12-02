// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Alternate Mode rules (`UPD-A1 .. UPD-A6`): one negative per rule; the list sizes, the object positions and the BUSY wait are tested on both sides of their limits.
use super::common::*;
use super::pd::set;
use std::collections::BTreeSet;
use usbpd::cc::{MS, Ps};
use usbpd::ev::Side;
use usbpd::msg::{Msg, dat, svdm};
use usbpd::node::Act;
use usbpd::rules::Rule;

fn script() -> Vec<(u64, Act)> {
    vec![at(100, Act::DiscoverIdentity), at(400, Act::DiscoverSvids), at(700, Act::DiscoverModes), at(1000, Act::EnterModeDp), at(1300, Act::DpStatus), at(1600, Act::ExitModeDp)]
}

/// The DFP (the LP, a Source) runs the whole Alternate Mode sequence against the DUT (a Sink, the UFP).
fn alt_ufp() -> Trace {
    Setup::snk(script(), vec![], 2200).trace()
}

/// The DUT (a Source, the DFP) runs it against the LP; the LP answers the first Enter Mode with BUSY.
fn alt_dfp() -> Trace {
    Setup { dut_script: script(), lp_cfg: Some(|c| c.busy_enter = 1), ..Setup::src(vec![], 2600) }.trace()
}

fn vdm(m: &Msg) -> Option<usbpd::msg::Svdm> {
    (m.hdr.is_data() && m.hdr.mtype == dat::VENDOR_DEFINED).then(|| usbpd::msg::svdm_parse(m.objs[0]))
}

/// The `n`th VDM frame of `side` with command `cmd` and command type `ctype`.
fn vdm_idx(t: &Trace, side: Side, n: usize, cmd: u8, ctype: u8) -> usize {
    t.find(side, n, |m| vdm(m).is_some_and(|h| h.structured && h.cmd == cmd && h.ctype == ctype))
}

fn set_objs(t: &mut Trace, i: usize, objs: Vec<u32>) {
    t.edit(i, |m| {
        m.hdr.ndo = objs.len() as u8;
        m.objs = objs;
    });
}

// ---- A1 / A2: the lists ------------------------------------------------------------------------------------------------------------------------------

fn svid_list(vdos: Vec<u32>) -> BTreeSet<Rule> {
    let mut t = alt_ufp();
    let i = vdm_idx(&t, Side::Dut, 0, svdm::DISCOVER_SVIDS, svdm::ACK);
    let h = t.msg(i).objs[0];
    let mut o = vec![h];
    o.extend(vdos);
    set_objs(&mut t, i, o);
    t.rules()
}

pub fn neg_alt_svid_list() -> BTreeSet<Rule> {
    // two SVIDs and no terminator
    svid_list(vec![0xFF01_1234])
}

#[test]
fn alt_svid_list_cases() {
    // the ones that are lists: a terminator in the last part of the last VDO, a VDO of two 0000h, twelve SVIDs without terminator
    assert!(svid_list(vec![0xFF01_1234, 0x0000_0000]).is_empty());
    assert!(svid_list(vec![0xFF01_1234, 0x5678_0000]).is_empty());
    assert!(svid_list(vec![0xFF01_1234, 0x1111_2222, 0x3333_4444, 0x5555_6666, 0x7777_8888, 0x9999_AAAA]).is_empty(), "twelve SVIDs");
    assert!(svid_list(vec![0xFF01_1234, 0x1111_2222, 0x3333_4444, 0x5555_6666, 0x7777_8888, 0x9999_0000]).is_empty(), "eleven SVIDs and the terminator");
    // not lists: eleven SVIDs without terminator, an SVID after the 0000h, a list that is empty
    assert_eq!(svid_list(vec![0xFF01_1234, 0x1111_2222, 0x3333_4444, 0x5555_6666, 0x7777_8888]), set(&[Rule::AltSvidList]));
    assert_eq!(svid_list(vec![0xFF01_0000, 0x1234_0000]), set(&[Rule::AltSvidList]));
    assert_eq!(svid_list(vec![0x0000_0000]), set(&[Rule::AltSvidList]));
}

fn mode_list(n: usize) -> BTreeSet<Rule> {
    let mut t = alt_ufp();
    let i = vdm_idx(&t, Side::Dut, 0, svdm::DISCOVER_MODES, svdm::ACK);
    let h = t.msg(i).objs[0];
    let mut o = vec![h];
    o.extend((0..n).map(|k| 0x0000_0c05 + k as u32));
    set_objs(&mut t, i, o);
    t.rules()
}

pub fn neg_alt_mode_list() -> BTreeSet<Rule> {
    mode_list(0)
}

#[test]
fn alt_mode_list_limits() {
    assert!(mode_list(1).is_empty());
    assert!(mode_list(6).is_empty(), "six Mode VDOs");
    assert_eq!(mode_list(0), set(&[Rule::AltModeList]));
}

// ---- A3: the object position of Enter Mode ----------------------------------------------------------------------------------------------------------

fn enter_resp_pos(pos: u8) -> BTreeSet<Rule> {
    let mut t = alt_ufp();
    let i = vdm_idx(&t, Side::Dut, 0, svdm::ENTER_MODE, svdm::ACK);
    t.edit(i, |m| m.objs[0] = (m.objs[0] & !(7 << 8)) | (u32::from(pos) << 8));
    t.rules()
}

fn enter_req_pos(pos: u8) -> BTreeSet<Rule> {
    let mut t = alt_dfp();
    let i = vdm_idx(&t, Side::Dut, 0, svdm::ENTER_MODE, svdm::REQ);
    t.edit(i, |m| m.objs[0] = (m.objs[0] & !(7 << 8)) | (u32::from(pos) << 8));
    t.rules()
}

pub fn neg_alt_enter_pos() -> BTreeSet<Rule> {
    enter_resp_pos(2)
}

#[test]
fn alt_enter_pos_limits() {
    assert!(enter_resp_pos(1).is_empty());
    assert_eq!(enter_resp_pos(2), set(&[Rule::AltEnterPos]));
    assert!(enter_req_pos(1).is_empty());
    assert!(enter_req_pos(6).is_empty(), "object position 6");
    assert_eq!(enter_req_pos(7), set(&[Rule::AltEnterPos]));
}

// ---- A4: the wait after BUSY --------------------------------------------------------------------------------------------------------------------------

fn busy_wait(gap: Ps) -> BTreeSet<Rule> {
    let mut t = alt_dfp();
    let busy = vdm_idx(&t, Side::Lp, 0, svdm::ENTER_MODE, svdm::BUSY);
    let retry = vdm_idx(&t, Side::Dut, 1, svdm::ENTER_MODE, svdm::REQ);
    let from = t.end(busy);
    let cur = t.start(retry) as i64 - from as i64;
    // the SinkTxNG of the new AMS moves with the request
    let ng = t.find_event(from, |e| matches!(e, usbpd::ev::Event::Pin { side: Side::Dut, d, .. } if d.rp == 2));
    t.shift_from(retry.min(ng), gap as i64 - cur);
    t.rules()
}

pub fn neg_alt_busy_repeat() -> BTreeSet<Rule> {
    busy_wait(50 * MS - 1)
}

#[test]
fn alt_busy_limit() {
    assert!(busy_wait(50 * MS).is_empty(), "tVDMBusy 50 ms");
    assert_eq!(busy_wait(50 * MS - 1), set(&[Rule::AltBusyRepeat]));
}

// ---- A5 / A6: the responses --------------------------------------------------------------------------------------------------------------------------

fn resp_type(cmd: u8, ctype: u8) -> BTreeSet<Rule> {
    let mut t = alt_ufp();
    let i = vdm_idx(&t, Side::Dut, 0, cmd, svdm::ACK);
    t.edit(i, |m| m.objs[0] = (m.objs[0] & !(3 << 6)) | (u32::from(ctype) << 6));
    t.rules()
}

pub fn neg_alt_exit_response() -> BTreeSet<Rule> {
    resp_type(svdm::EXIT_MODE, svdm::BUSY)
}

pub fn neg_alt_svid_command() -> BTreeSet<Rule> {
    resp_type(16, svdm::NAK)
}

#[test]
fn alt_response_cases() {
    assert_eq!(resp_type(svdm::EXIT_MODE, svdm::BUSY), set(&[Rule::AltExitResponse]));
    assert_eq!(resp_type(svdm::EXIT_MODE, svdm::NAK), set(&[Rule::AltExitResponse]), "NAK of an active mode");
    assert_eq!(resp_type(16, svdm::NAK), set(&[Rule::AltSvidCommand]), "NAK of an SVID-specific command while the mode is active");
}

/// An SVID-specific command without an active mode (no Enter Mode before): the DUT has to NAK; an ACK is reported.
#[test]
fn alt_svid_command_without_mode() {
    let s = vec![at(100, Act::DiscoverIdentity), at(400, Act::DiscoverSvids), at(700, Act::DpStatus)];
    let mut t = Setup::snk(s, vec![], 1500).trace();
    let i = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| vdm(&m).is_some_and(|h| h.cmd == 16)))).expect("no response");
    assert!(t.rules().is_empty(), "NAK without an active mode is right");
    t.edit(i, |m| m.objs[0] = (m.objs[0] & !(3 << 6)) | (u32::from(svdm::ACK) << 6));
    assert_eq!(t.rules(), set(&[Rule::AltSvidCommand]));
}
