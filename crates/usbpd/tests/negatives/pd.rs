// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol layer (`UPD-L*`), policy engine (`UPD-E*`), VDM (`UPD-V*`) and BIST (`UPD-B*`) rules: each negative changes one thing in a clean run of the golden node pair and
//! has to be reported by exactly that rule; the numeric limits are tested on both sides (the last good value is clean, one picosecond more reports the rule).
use super::common::*;


use std::collections::BTreeSet;
use usbpd::bmc::Sop;
use usbpd::cc::{MS, PinDrive, Ps, US};
use usbpd::chk::Frame;
use usbpd::ev::{Event, Side};
use usbpd::msg::{self, ExtHdr, Msg, ctl, dat, ext};
use usbpd::rules::Rule;

pub fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

/// The first GoodCRC frame of the other side after frame `i`.
pub fn next_gc(t: &Trace, i: usize) -> usize {
    let side = match &t.items[i] {
        Item::F(f) => f.side,
        _ => panic!(),
    };
    for j in i + 1..t.items.len() {
        if let Item::F(f) = &t.items[j]
            && f.side != side && f.defects.is_empty()
                && let Some(m) = f.sop.and_then(|s| Msg::parse(s, &f.payload))
                    && m.hdr.is_control() && m.hdr.mtype == ctl::GOOD_CRC {
                        return j;
                    }
    }
    panic!("no GoodCRC after {i}");
}

pub fn first_vbus(t: &Trace, side: Side, pred: impl Fn(u32) -> bool, after: Ps) -> usize {
    t.find_event(after, |e| matches!(e, Event::Vbus { side: s, mv, .. } if *s == side && pred(*mv)))
}

pub fn dut(t: &Trace, n: usize, p: impl Fn(&Msg) -> bool) -> usize {
    t.find(Side::Dut, n, p)
}

pub fn lp(t: &Trace, n: usize, p: impl Fn(&Msg) -> bool) -> usize {
    t.find(Side::Lp, n, p)
}

// ---- L: protocol layer ------------------------------------------------------------------------------------------------------------------------

fn gc_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_nego();
    let req = lp(&t, 0, is_dat(dat::REQUEST));
    let gc = next_gc(&t, req);
    let cur = t.start(gc) as i64 - t.end(req) as i64;
    t.shift_from(gc, gap as i64 - cur);
    t.rules()
}

pub fn neg_good_crc_timing() -> BTreeSet<Rule> {
    gc_gap(195 * US + 1)
}

#[test]
fn good_crc_timing_limit() {
    assert!(gc_gap(195 * US).is_empty(), "tTransmit 195 us");
    assert_eq!(gc_gap(195 * US + 1), set(&[Rule::GoodCrcTiming]));
}

pub fn neg_good_crc_missing() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let req = lp(&t, 0, is_dat(dat::REQUEST));
    let gc = next_gc(&t, req);
    t.remove(gc);
    t.rules()
}

pub fn neg_good_crc_id() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let req = lp(&t, 0, is_dat(dat::REQUEST));
    let gc = next_gc(&t, req);
    t.hdr(gc, |h| h.id ^= 1);
    t.rules()
}

pub fn neg_good_crc_form() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let req = lp(&t, 0, is_dat(dat::REQUEST));
    let gc = next_gc(&t, req);
    t.hdr(req, |h| h.rev = 1);
    // a port that talks Revision 2.0 to the DUT is answered in Revision 2.0 from then on
    for i in gc + 1..t.items.len() {
        if matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop == Some(Sop::Sop)) {
            t.hdr(i, |h| h.rev = 1);
        }
    }
    t.rules()
}

pub fn neg_message_id() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let acc = dut(&t, 0, is_ctl(ctl::ACCEPT));
    t.hdr(acc, |h| h.id = (h.id + 3) & 7);
    t.rules()
}

/// The first DUT Source_Capabilities, its retry bookkeeping removed: the GoodCRC of the partner is gone and the retries are added by the caller.
fn unacked_caps() -> (Trace, usize) {
    let mut t = src_nego();
    let s = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    let gc = next_gc(&t, s);
    t.remove(gc);
    let s = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    // the partner never saw it: nothing of the rest of the run happened
    t.drop_frames_after(s);
    (t, s)
}

fn copy_at(t: &Trace, i: usize, start: Ps) -> Frame {
    let mut f = match &t.items[i] {
        Item::F(f) => f.clone(),
        _ => panic!(),
    };
    let d = f.release - f.start;
    let e = f.end - f.start;
    let l = f.last_edge - f.start;
    f.start = start;
    f.end = start + e;
    f.release = start + d;
    f.last_edge = start + l;
    f
}

fn retry_at(gap: Ps) -> BTreeSet<Rule> {
    let (mut t, s) = unacked_caps();
    let f = copy_at(&t, s, t.end(s) + gap);
    t.push_frame(f);
    t.t_end += 10 * MS;
    t.rules()
}

pub fn neg_retry_timing() -> BTreeSet<Rule> {
    retry_at(900 * US - 1)
}

#[test]
fn retry_timing_limits() {
    // CRCReceiveTimer tReceive 900 .. 1100 us, the retry starts within tRetry 195 us of its expiry
    assert!(retry_at(900 * US).is_empty());
    assert_eq!(retry_at(900 * US - 1), set(&[Rule::RetryTiming]));
    assert!(retry_at(1295 * US).is_empty());
    assert_eq!(retry_at(1295 * US + 1), set(&[Rule::RetryTiming]));
}

pub fn neg_retry_same_id() -> BTreeSet<Rule> {
    let (mut t, s) = unacked_caps();
    let mut f = copy_at(&t, s, t.end(s) + 1000 * US);
    let mut m = Msg::parse(Sop::Sop, &f.payload).unwrap();
    m.hdr.id = (m.hdr.id + 1) & 7;
    f.payload = m.payload();
    t.push_frame(f);
    t.t_end += 10 * MS;
    t.rules()
}

pub fn neg_retry_count() -> BTreeSet<Rule> {
    let (mut t, s) = unacked_caps();
    let mut at = t.end(s);
    for _ in 0..3 {
        at += 1000 * US;
        let f = copy_at(&t, s, at);
        at = f.end;
        t.push_frame(f);
    }
    t.t_end += 10 * MS;
    t.rules()
}

#[test]
fn retry_count_limit() {
    let (mut t, s) = unacked_caps();
    let mut at = t.end(s);
    for _ in 0..2 {
        at += 1000 * US;
        let f = copy_at(&t, s, at);
        at = f.end;
        t.push_frame(f);
    }
    t.t_end += 10 * MS;
    assert!(t.rules().is_empty(), "two retries are the limit");
}

pub fn neg_soft_reset_id() -> BTreeSet<Rule> {
    let mut t = Setup::snk(vec![], vec![at(100, usbpd::node::Act::SoftReset)], 1500).trace();
    let sr = dut(&t, 0, is_ctl(ctl::SOFT_RESET));
    t.hdr(sr, |h| h.id = 1);
    t.rules()
}

pub fn neg_soft_reset_accept_id() -> BTreeSet<Rule> {
    let mut t = src_misc();
    let a = dut(&t, 0, |m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT && m.hdr.id == 0);
    // the Accept answering the Soft_Reset is the one with MessageID 0 after the swap flows
    let sr = lp(&t, 0, is_ctl(ctl::SOFT_RESET));
    let acc = (0..t.items.len()).filter(|&i| i > sr).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap();
    let _ = a;
    t.hdr(acc, |h| h.id = 1);
    t.rules()
}

pub fn neg_reset_counters() -> BTreeSet<Rule> {
    let mut t = src_hr();
    let hr = t.items.iter().position(|it| matches!(it, Item::F(f) if f.sop == Some(Sop::HardReset))).unwrap();
    let caps = (hr..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop == Some(Sop::Sop) && Msg::parse(Sop::Sop, &f.payload).is_some_and(|m| m.hdr.is_data() && m.hdr.mtype == dat::SOURCE_CAP))).unwrap();
    t.hdr(caps, |h| h.id = 3);
    t.renumber_dut_after(caps, 3);
    t.rules()
}

pub fn neg_duplicate_dropped() -> BTreeSet<Rule> {
    let mut t = src_dup();
    let rq = lp(&t, 0, |m| m.hdr.is_control() && m.hdr.mtype == 28);
    let ns = (rq..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::NOT_SUPPORTED))).unwrap();
    let lgc = next_gc(&t, ns);
    let at0 = t.end(lgc) + 3 * MS;
    // the partner repeats the reserved message (it lost our GoodCRC), the DUT acknowledges it and answers it again
    let r2 = copy_at(&t, rq, at0);
    let gc = next_gc(&t, rq);
    let g2 = copy_at(&t, gc, r2.end + 40 * US);
    let mut ns2 = copy_at(&t, ns, g2.end + 3 * MS);
    let mut m = Msg::parse(Sop::Sop, &ns2.payload).unwrap();
    m.hdr.id = (m.hdr.id + 1) & 7;
    ns2.payload = m.payload();
    t.push_frame(r2);
    t.push_frame(g2);
    t.push_frame(ns2);
    t.rules()
}

pub fn neg_header_roles() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let c = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    t.hdr(c, |h| h.b8 = !h.b8);
    t.rules()
}

pub fn neg_revision() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let c = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    t.hdr(c, |h| h.rev = 3);
    t.rules()
}

pub fn neg_chunk_size() -> BTreeSet<Rule> {
    let mut t = src_epr();
    let c = dut(&t, 0, is_ext(ext::EPR_SOURCE_CAP));
    t.edit(c, |m| {
        m.bytes.truncate(22);
    });
    t.rules()
}

pub fn neg_chunk_sequence() -> BTreeSet<Rule> {
    let mut t = src_epr();
    let c = dut(&t, 1, is_ext(ext::EPR_SOURCE_CAP));
    t.hdr(c, |h| h.mtype = ext::SOURCE_CAP_EXT);
    t.rules()
}

fn chunk_req_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = snk_epr();
    let c0 = lp(&t, 0, is_ext(ext::EPR_SOURCE_CAP));
    let gc = next_gc(&t, c0);
    let rq = dut(&t, 0, |m| m.hdr.ext && m.hdr.mtype == ext::EPR_SOURCE_CAP && m.ext.is_some_and(|e| e.req_chunk));
    let cur = t.start(rq) as i64 - t.end(gc) as i64;
    t.shift_from(rq, gap as i64 - cur);
    t.rules()
}

pub fn neg_chunk_request_timing() -> BTreeSet<Rule> {
    chunk_req_gap(15 * MS + 1)
}

#[test]
fn chunk_request_limit() {
    assert!(chunk_req_gap(15 * MS).is_empty());
    assert_eq!(chunk_req_gap(15 * MS + 1), set(&[Rule::ChunkRequestTiming]));
}

fn chunk_resp_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_epr();
    let rq = lp(&t, 0, |m| m.hdr.ext && m.hdr.mtype == ext::EPR_SOURCE_CAP && m.ext.is_some_and(|e| e.req_chunk));
    let gc = next_gc(&t, rq);
    let rs = dut(&t, 1, is_ext(ext::EPR_SOURCE_CAP));
    let cur = t.start(rs) as i64 - t.end(gc) as i64;
    t.shift_from(rs, gap as i64 - cur);
    t.rules()
}

pub fn neg_chunk_response_timing() -> BTreeSet<Rule> {
    chunk_resp_gap(15 * MS + 1)
}

#[test]
fn chunk_response_limit() {
    assert!(chunk_resp_gap(15 * MS).is_empty());
    assert_eq!(chunk_resp_gap(15 * MS + 1), set(&[Rule::ChunkResponseTiming]));
}

pub fn neg_unchunked_long() -> BTreeSet<Rule> {
    let mut t = src_epr();
    let c = dut(&t, 0, is_ext(ext::EPR_SOURCE_CAP));
    t.edit(c, |m| m.ext = Some(ExtHdr { chunked: false, chunk_no: 0, req_chunk: false, data_size: 36 }));
    t.rules()
}

fn ca_src(since: i64) -> BTreeSet<Rule> {
    let mut t = src_ca();
    let g = dut(&t, 0, is_ctl(ctl::GET_SINK_CAP));
    let ng = (0..g).rev().find(|&i| matches!(&t.items[i], Item::E(Event::Pin { side: Side::Dut, pin: 0, d, .. }) if d.rp == 2)).unwrap();
    let t_ng = t.start(ng);
    let new_start = (t_ng as i64 + since) as Ps;
    let cur = t.start(g);
    t.shift_from(g, new_start as i64 - cur as i64);
    t.rules()
}

pub fn neg_source_sink_tx() -> BTreeSet<Rule> {
    ca_src(16 * MS as i64 - 1)
}

#[test]
fn sink_tx_limit() {
    assert!(ca_src(16 * MS as i64).is_empty(), "tSinkTx 16 ms");
    assert_eq!(ca_src(16 * MS as i64 - 1), set(&[Rule::SourceSinkTx]));
}

fn ca_snk(ng_before: Ps) -> BTreeSet<Rule> {
    let mut t = snk_ca();
    let g = dut(&t, 1, is_ctl(ctl::GET_SOURCE_CAP));
    let at = t.start(g) - ng_before;
    t.push_event(Event::Pin { t: at, side: Side::Lp, pin: 1, d: PinDrive::of(A15) });
    t.rules()
}

pub fn neg_sink_ams_rp() -> BTreeSet<Rule> {
    ca_snk(5 * MS + 1)
}

#[test]
fn sink_delay_limit() {
    assert!(ca_snk(5 * MS).is_empty(), "tSinkDelay 5 ms");
    assert_eq!(ca_snk(5 * MS + 1), set(&[Rule::SinkAmsRp]));
}

// ---- E: policy engine ---------------------------------------------------------------------------------------------------------------------------

fn first_cap_at(dt: Ps) -> BTreeSet<Rule> {
    let mut t = src_nego();
    let v = first_vbus(&t, Side::Dut, |m| m >= 4750, 0);
    let t0 = t.start(v);
    let c = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    let cur = t.start(c);
    t.shift_from(c, (t0 + dt) as i64 - cur as i64);
    t.rules()
}

pub fn neg_first_source_cap() -> BTreeSet<Rule> {
    first_cap_at(250 * MS + 1)
}

#[test]
fn first_source_cap_limit() {
    assert!(first_cap_at(250 * MS).is_empty());
    assert_eq!(first_cap_at(250 * MS + 1), set(&[Rule::FirstSourceCap]));
}

pub fn neg_caps_content() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let c = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    t.edit(c, |m| m.objs[3] = m.objs[2]);
    t.rules()
}

fn avs_pdos(a15: u16, a20: u16, pps: bool, fixed15: bool) -> Vec<usbpd::msg::Pdo> {
    use usbpd::msg::Pdo;
    let mut v = vec![Pdo::fixed(5000, 3000), Pdo::fixed(9000, 3000)];
    if fixed15 {
        v.push(Pdo::fixed(15000, 3000));
    }
    v.push(Pdo::fixed(20000, 3250));
    v.push(Pdo::SprAvs { peak: 0, ma10_15v: a15, ma10_20v: a20 });
    if pps {
        v.push(Pdo::Pps { limited: false, max_mv100: 210, min_mv100: 33, ma50: 60 });
    }
    v
}

fn avs_case(p: Vec<usbpd::msg::Pdo>) -> BTreeSet<Rule> {
    Setup { src_pdos: Some(p), ..Setup::src(vec![], 1500) }.trace_raw().rules()
}

#[test]
fn caps_content_ecn_rules() {
    // the AVS APDO fields equal the fixed PDOs' currents; a PPS APDO needs the AVS APDO; the AVS APDO needs the 15 V PDO
    assert!(avs_case(avs_pdos(300, 325, true, true)).is_empty());
    assert_eq!(avs_case(avs_pdos(299, 325, true, true)), set(&[Rule::CapsContent]));
    assert_eq!(avs_case(avs_pdos(300, 0, true, true)), set(&[Rule::CapsContent]));
    assert_eq!(avs_case(avs_pdos(300, 325, true, false)), set(&[Rule::CapsContent, Rule::CapsContent]));
    let mut no_avs = avs_pdos(300, 325, true, true);
    no_avs.remove(4);
    assert_eq!(avs_case(no_avs), set(&[Rule::CapsContent]));
    // the deprecated SPR AVS Sink APDO in Sink_Capabilities
    let mut t = src_misc();
    let g = dut(&t, 0, is_dat(dat::SINK_CAP));
    t.edit(g, |m| {
        m.objs[2] = usbpd::msg::Pdo::SprAvs { peak: 0, ma10_15v: 300, ma10_20v: 300 }.to_u32();
    });
    assert_eq!(t.rules(), set(&[Rule::CapsContent]));
}

pub fn neg_caps_content_invalid_pdo() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let c = dut(&t, 0, is_dat(dat::SOURCE_CAP));
    t.edit(c, |m| m.objs[3] = usbpd::msg::Pdo::fixed(20000, 6000).to_u32());
    t.rules()
}

fn caps_repeat(gaps: &[Ps]) -> BTreeSet<Rule> {
    let (mut t, s) = unacked_caps();
    let mut at = t.start(s);
    let mut id = Msg::parse(Sop::Sop, &match &t.items[s] {
        Item::F(f) => f.payload.clone(),
        _ => unreachable!(),
    })
    .unwrap()
    .hdr
    .id;
    for g in gaps {
        at += g;
        let mut f = copy_at(&t, s, at);
        id = (id + 1) & 7;
        let mut m = Msg::parse(Sop::Sop, &f.payload).unwrap();
        m.hdr.id = id;
        f.payload = m.payload();
        t.push_frame(f);
    }
    t.t_end = at + 10 * MS;
    t.rules()
}

pub fn neg_caps_interval() -> BTreeSet<Rule> {
    caps_repeat(&[99 * MS])
}

#[test]
fn caps_interval_limits() {
    assert!(caps_repeat(&[100 * MS]).is_empty());
    assert_eq!(caps_repeat(&[100 * MS - 1]), set(&[Rule::CapsInterval]));
    assert!(caps_repeat(&[200 * MS]).is_empty());
    assert_eq!(caps_repeat(&[200 * MS + 1]), set(&[Rule::CapsInterval]));
    // nCapsCount 50: the first message and 49 repeats are the limit
    assert!(caps_repeat(&[150 * MS; 49]).is_empty());
    assert_eq!(caps_repeat(&[150 * MS; 50]), set(&[Rule::CapsInterval]));
}

fn accept_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_nego();
    let req = lp(&t, 0, is_dat(dat::REQUEST));
    let gc = next_gc(&t, req);
    let acc = dut(&t, 0, is_ctl(ctl::ACCEPT));
    let cur = t.start(acc) as i64 - t.end(gc) as i64;
    t.shift_from(acc, gap as i64 - cur);
    t.rules()
}

pub fn neg_request_response() -> BTreeSet<Rule> {
    accept_gap(15 * MS + 1)
}

#[test]
fn request_response_limit() {
    assert!(accept_gap(15 * MS).is_empty(), "tReceiverResponse 15 ms");
    assert_eq!(accept_gap(15 * MS + 1), set(&[Rule::RequestResponse]));
}

pub fn neg_request_valid() -> BTreeSet<Rule> {
    let mut t = snk_nego();
    let r = dut(&t, 0, is_dat(dat::REQUEST));
    t.edit(r, |m| m.objs[0] = (m.objs[0] & 0x0fff_ffff) | (9 << 28));
    t.rules()
}

#[test]
fn request_valid_variants() {
    // more current than the PDO offers, an unequal deprecated Maximum Operating Current
    let mut t = snk_nego();
    let r = dut(&t, 0, is_dat(dat::REQUEST));
    t.edit(r, |m| m.objs[0] = msg::Rdo::fixed(2, 400).to_u32_fixed());
    assert_eq!(t.rules(), set(&[Rule::RequestValid]));
    let mut t = snk_nego();
    let r = dut(&t, 0, is_dat(dat::REQUEST));
    t.edit(r, |m| m.objs[0] ^= 1);
    assert_eq!(t.rules(), set(&[Rule::RequestValid]));
}

pub fn neg_accept_invalid() -> BTreeSet<Rule> {
    let mut t = src_nego();
    let r = lp(&t, 0, is_dat(dat::REQUEST));
    t.edit(r, |m| m.objs[0] = (m.objs[0] & 0x0fff_ffff) | (9 << 28));
    t.rules()
}

fn ps_rdy_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_nego();
    let acc = dut(&t, 0, is_ctl(ctl::ACCEPT));
    let gc = next_gc(&t, acc);
    let ps = dut(&t, 0, is_ctl(ctl::PS_RDY));
    let vb = first_vbus(&t, Side::Dut, |m| m == 9000, t.start(gc));
    let cur = t.start(ps) as i64 - t.end(gc) as i64;
    t.shift_from(vb, gap as i64 - cur);
    t.rules()
}

pub fn neg_ps_rdy_timing() -> BTreeSet<Rule> {
    ps_rdy_gap(25 * MS - 1)
}

#[test]
fn ps_rdy_limits() {
    assert!(ps_rdy_gap(25 * MS).is_empty(), "tSrcTransition 25 ms");
    assert_eq!(ps_rdy_gap(25 * MS - 1), set(&[Rule::PsRdyTiming]));
    assert!(ps_rdy_gap(325 * MS).is_empty(), "tSrcTransReq 325 ms");
    assert_eq!(ps_rdy_gap(325 * MS + 1), set(&[Rule::PsRdyTiming]));
}

fn vbus_at_ps_rdy(mv: u32) -> BTreeSet<Rule> {
    let mut t = src_nego();
    let vb = first_vbus(&t, Side::Dut, |m| m == 9000, 0);
    if let Item::E(Event::Vbus { mv: m, .. }) = &mut t.items[vb] {
        *m = mv;
    }
    t.rules()
}

pub fn neg_voltage_at_ps_rdy() -> BTreeSet<Rule> {
    vbus_at_ps_rdy(8549)
}

#[test]
fn voltage_window() {
    assert!(vbus_at_ps_rdy(8550).is_empty());
    assert_eq!(vbus_at_ps_rdy(8549), set(&[Rule::VoltageAtPsRdy]));
    assert!(vbus_at_ps_rdy(9450).is_empty());
    assert_eq!(vbus_at_ps_rdy(9451), set(&[Rule::VoltageAtPsRdy]));
}

fn request_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = snk_nego();
    let caps = lp(&t, 0, is_dat(dat::SOURCE_CAP));
    let gc = next_gc(&t, caps);
    let rq = dut(&t, 0, is_dat(dat::REQUEST));
    let cur = t.start(rq) as i64 - t.end(gc) as i64;
    t.shift_from(rq, gap as i64 - cur);
    t.rules()
}

pub fn neg_request_timing() -> BTreeSet<Rule> {
    request_gap(27 * MS + 1)
}

#[test]
fn request_timing_limit() {
    assert!(request_gap(27 * MS).is_empty(), "tSenderResponse 27 ms");
    assert_eq!(request_gap(27 * MS + 1), set(&[Rule::RequestTiming]));
}

fn hr_frame(side: Side, start: Ps) -> Frame {
    let bits = usbpd::bmc::bits(Sop::HardReset, &[]).len() as u64;
    let end = start + bits * usbpd::bmc::UI_NOM;
    Frame { side, start, end, release: end + 5 * US, sop: Some(Sop::HardReset), payload: vec![], defects: vec![], nbits: bits as usize, last_level: false, last_edge: end - usbpd::bmc::UI_NOM / 2, carrier: false, frs: false }
}

fn ps_transition(hr_after: Option<Ps>) -> BTreeSet<Rule> {
    let mut t = snk_nego();
    let rq = dut(&t, 0, is_dat(dat::REQUEST));
    let acc = (rq..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Lp && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap();
    let gc = next_gc(&t, acc);
    let gc_end = t.end(gc);
    t.drop_frames_after(gc);
    if let Some(a) = hr_after {
        t.push_frame(hr_frame(Side::Dut, gc_end + a));
    }
    t.t_end = gc_end + 2000 * MS;
    t.rules()
}

pub fn neg_ps_transition_timeout() -> BTreeSet<Rule> {
    ps_transition(None)
}

#[test]
fn ps_transition_limits() {
    assert!(ps_transition(Some(450 * MS)).is_empty(), "tPSTransition 450 .. 550 ms");
    assert_eq!(ps_transition(Some(450 * MS - 1)), set(&[Rule::PsTransitionTimeout]));
    assert!(ps_transition(Some(565 * MS)).is_empty(), "+ tSendHardReset 15 ms");
    assert_eq!(ps_transition(Some(565 * MS + 1)), set(&[Rule::PsTransitionTimeout]));
}

fn hr_vbus_off(at: Option<Ps>) -> BTreeSet<Rule> {
    let mut t = src_hr();
    let hr = t.items.iter().position(|it| matches!(it, Item::F(f) if f.sop == Some(Sop::HardReset))).unwrap();
    let hr_end = t.end(hr);
    let off = first_vbus(&t, Side::Dut, |m| m == 0, hr_end);
    match at {
        None => t.remove(off),
        Some(d) => t.set_event_time(off, hr_end + d),
    }
    t.rules()
}

pub fn neg_hard_reset_vbus() -> BTreeSet<Rule> {
    hr_vbus_off(None)
}

#[test]
fn hard_reset_vbus_limits() {
    assert!(hr_vbus_off(Some(25 * MS)).is_empty(), "tPSHardReset 25 ms");
    assert_eq!(hr_vbus_off(Some(25 * MS - 1)), set(&[Rule::HardResetVbus]));
}

/// The VBUS removal reaches vSafe0V `d` after the Hard Reset (the rest of the run goes on from there).
fn hr_zero_at(d: Ps) -> BTreeSet<Rule> {
    let mut t = src_hr();
    let hr = t.items.iter().position(|it| matches!(it, Item::F(f) if f.sop == Some(Sop::HardReset))).unwrap();
    let hr_end = t.end(hr);
    let off = first_vbus(&t, Side::Dut, |m| m == 0, hr_end);
    let cur = t.start(off) as i64 - hr_end as i64;
    t.shift_from(off, d as i64 - cur);
    t.rules()
}

#[test]
fn hard_reset_safe0v_limit() {
    // tPSHardReset 35 ms + tSafe0V 650 ms
    assert!(hr_zero_at(685 * MS).is_empty());
    assert_eq!(hr_zero_at(685 * MS + 1), set(&[Rule::HardResetVbus]));
}

fn hr_recover(dt: i64) -> BTreeSet<Rule> {
    let mut t = src_hr();
    let hr = t.items.iter().position(|it| matches!(it, Item::F(f) if f.sop == Some(Sop::HardReset))).unwrap();
    let hr_end = t.end(hr);
    let off = first_vbus(&t, Side::Dut, |m| m == 0, hr_end);
    let z = t.start(off);
    let on = first_vbus(&t, Side::Dut, |m| m >= 4750, z);
    let cur = t.start(on) as i64 - z as i64;
    t.shift_from(on, dt - cur);
    t.rules()
}

pub fn neg_hard_reset_recover() -> BTreeSet<Rule> {
    hr_recover(660 * MS as i64 - 1)
}

#[test]
fn hard_reset_recover_limits() {
    assert!(hr_recover(660 * MS as i64).is_empty(), "tSrcRecover 660 ms");
    assert_eq!(hr_recover(660 * MS as i64 - 1), set(&[Rule::HardResetRecover]));
    assert!(hr_recover(1275 * MS as i64).is_empty(), "tSrcRecover 1 s + tSrcTurnOn 275 ms");
    assert_eq!(hr_recover(1275 * MS as i64 + 1), set(&[Rule::HardResetRecover]));
}

fn resp_gap(req: fn(&Trace) -> usize, resp: fn(&Trace) -> usize, gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_misc();
    let r = req(&t);
    let gc = next_gc(&t, r);
    let a = resp(&t);
    let cur = t.start(a) as i64 - t.end(gc) as i64;
    t.shift_from(a, gap as i64 - cur);
    t.rules()
}

fn soft_req(t: &Trace) -> usize {
    lp(t, 0, is_ctl(ctl::SOFT_RESET))
}

fn soft_acc(t: &Trace) -> usize {
    let sr = soft_req(t);
    (sr..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap()
}

pub fn neg_soft_reset_accept() -> BTreeSet<Rule> {
    resp_gap(soft_req, soft_acc, 15 * MS + 1)
}

#[test]
fn soft_reset_accept_limit() {
    assert!(resp_gap(soft_req, soft_acc, 15 * MS).is_empty());
    assert_eq!(resp_gap(soft_req, soft_acc, 15 * MS + 1), set(&[Rule::SoftResetAccept]));
}

fn dr_req(t: &Trace) -> usize {
    lp(t, 0, is_ctl(ctl::DR_SWAP))
}

fn dr_acc(t: &Trace) -> usize {
    let r = dr_req(t);
    (r..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap()
}

pub fn neg_swap_response() -> BTreeSet<Rule> {
    resp_gap(dr_req, dr_acc, 15 * MS + 1)
}

#[test]
fn swap_response_limit() {
    assert!(resp_gap(dr_req, dr_acc, 15 * MS).is_empty());
    assert_eq!(resp_gap(dr_req, dr_acc, 15 * MS + 1), set(&[Rule::SwapResponse]));
}

fn ns_req(t: &Trace) -> usize {
    lp(t, 0, |m| m.hdr.is_control() && m.hdr.mtype == 28)
}

fn ns_resp(t: &Trace) -> usize {
    let r = ns_req(t);
    (r..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::NOT_SUPPORTED))).unwrap()
}

pub fn neg_not_supported() -> BTreeSet<Rule> {
    let mut t = src_misc();
    let r = ns_resp(&t);
    t.hdr(r, |h| h.mtype = ctl::WAIT.max(ctl::ACCEPT));
    t.rules()
}

#[test]
fn not_supported_limit() {
    assert!(resp_gap(ns_req, ns_resp, 15 * MS).is_empty());
    assert_eq!(resp_gap(ns_req, ns_resp, 15 * MS + 1), set(&[Rule::NotSupported]));
}

// power role swap: the DUT as old Source
fn prs_old(f: impl FnOnce(&mut Trace) -> usize) -> BTreeSet<Rule> {
    let mut t = prs(true);
    let _ = f(&mut t);
    t.rules()
}

fn prs_old_ps_rdy_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = prs(true);
    let acc = dut(&t, 0, is_ctl(ctl::ACCEPT));
    // the Accept of the power role swap is the Accept after the PR_Swap
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let acc = (pr..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap_or(acc);
    let gc = next_gc(&t, acc);
    let ps = (acc..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY))).unwrap();
    let off = t.find_event(t.end(gc), |e| matches!(e, Event::Vbus { side: Side::Dut, mv: 0, .. }));
    let rd = t.find_event(t.end(gc), |e| matches!(e, Event::Pin { side: Side::Dut, pin: 0, d, .. } if d.rd));
    let cur = t.start(ps) as i64 - t.end(gc) as i64;
    t.shift_from(off.min(rd), gap as i64 - cur);
    // the discharge of VBUS (Swap Standby) is a limit of its own (UPD-E28): keep it inside
    let off = t.find_event(t.end(gc), |e| matches!(e, Event::Vbus { side: Side::Dut, mv: 0, .. }));
    let e = t.end(gc);
    t.set_event_time(off, e + gap.min(675 * MS));
    t.rules()
}

pub fn neg_prs_off_timing() -> BTreeSet<Rule> {
    prs_old_ps_rdy_gap(25 * MS - 1)
}

#[test]
fn prs_off_limits() {
    assert!(prs_old_ps_rdy_gap(25 * MS).is_empty());
    assert_eq!(prs_old_ps_rdy_gap(25 * MS - 1), set(&[Rule::PrSwapOffTiming]));
    assert!(prs_old_ps_rdy_gap(690 * MS).is_empty());
    assert_eq!(prs_old_ps_rdy_gap(690 * MS + 1), set(&[Rule::PrSwapOffTiming]));
}

pub fn neg_prs_vbus_off() -> BTreeSet<Rule> {
    let mut t = prs(true);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let off = t.find_event(t.end(pr), |e| matches!(e, Event::Vbus { side: Side::Dut, mv: 0, .. }));
    t.remove(off);
    t.rules()
}

pub fn neg_prs_vbus_on() -> BTreeSet<Rule> {
    let mut t = prs(false);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let on = t.find_event(t.end(pr), |e| matches!(e, Event::Vbus { side: Side::Dut, mv, .. } if *mv >= 4750));
    let ps = (pr..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Lp && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY))).unwrap();
    let e = t.end(ps);
    t.set_event_time(on, e - 1);
    t.rules()
}

fn prs_new_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = prs(false);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let old = (pr..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Lp && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY))).unwrap();
    let gc = next_gc(&t, old);
    let ps = (old..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY))).unwrap();
    let cur = t.start(ps) as i64 - t.end(gc) as i64;
    t.shift_from(ps, gap as i64 - cur);
    t.rules()
}

pub fn neg_prs_on_timing() -> BTreeSet<Rule> {
    prs_new_gap(280 * MS + 1)
}

#[test]
fn prs_on_limit() {
    assert!(prs_new_gap(280 * MS).is_empty(), "tSrcTransOn 280 ms");
    assert_eq!(prs_new_gap(280 * MS + 1), set(&[Rule::PrSwapOnTiming]));
}

fn swap_source_start(gap: Ps) -> BTreeSet<Rule> {
    let mut t = prs(false);
    let pr = lp(&t, 0, is_ctl(ctl::PR_SWAP));
    let ps = (pr..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY))).unwrap();
    let gc = next_gc(&t, ps);
    let caps = (ps..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_data() && m.hdr.mtype == dat::SOURCE_CAP))).unwrap();
    let cur = t.start(caps) as i64 - t.end(gc) as i64;
    t.shift_from(caps, gap as i64 - cur);
    t.rules()
}

pub fn neg_swap_source_start() -> BTreeSet<Rule> {
    swap_source_start(20 * MS - 1)
}

#[test]
fn swap_source_start_limit() {
    assert!(swap_source_start(20 * MS).is_empty(), "tSwapSourceStart 20 ms");
    assert_eq!(swap_source_start(20 * MS - 1), set(&[Rule::SwapSourceStart]));
}

pub fn neg_vconn_mbb() -> BTreeSet<Rule> {
    let mut t = src_vconn();
    let sw = lp(&t, 0, is_ctl(ctl::VCONN_SWAP));
    let on = t.find_event(t.end(sw), |e| matches!(e, Event::Vconn { side: Side::Lp, on: true, .. }));
    let off = (on..t.items.len()).find(|&i| matches!(&t.items[i], Item::E(Event::Vconn { side: Side::Dut, on: false, .. }))).unwrap();
    let ton = t.start(on);
    t.set_event_time(off, ton - US);
    t.rules()
}

fn vconn_off_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_vconn();
    let ps = lp(&t, 0, is_ctl(ctl::PS_RDY));
    let gc = next_gc(&t, ps);
    let off = (ps..t.items.len()).find(|&i| matches!(&t.items[i], Item::E(Event::Vconn { side: Side::Dut, on: false, .. }))).unwrap();
    let e = t.end(gc);
    t.set_event_time(off, e + gap);
    t.rules()
}

pub fn neg_vconn_timing() -> BTreeSet<Rule> {
    vconn_off_gap(25 * MS + 1)
}

#[test]
fn vconn_swap_limits() {
    assert!(vconn_off_gap(25 * MS).is_empty(), "tVconnSourceOff 25 ms");
    assert_eq!(vconn_off_gap(25 * MS + 1), set(&[Rule::VconnSwapTiming]));
    let on_gap = |gap: Ps| {
        let mut t = snk_vconn();
        let acc = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Lp && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap();
        let _ = acc;
        let vs = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::PS_RDY))).unwrap();
        let acc = (0..vs).rev().find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::ACCEPT))).unwrap();
        let gc = next_gc(&t, acc);
        let cur = t.start(vs) as i64 - t.end(gc) as i64;
        t.shift_from(vs, gap as i64 - cur);
        t.rules()
    };
    assert!(on_gap(50 * MS).is_empty(), "tVconnSourceOn 50 ms");
    assert_eq!(on_gap(50 * MS + 1), set(&[Rule::VconnSwapTiming]));
}

fn ams_repeat(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_repeat();
    let g2 = dut(&t, 1, is_ctl(ctl::GET_SOURCE_CAP));
    let rj = (0..g2).rev().find(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Lp && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_control() && m.hdr.mtype == ctl::REJECT))).unwrap();
    let from = t.first_at(t.start(g2) - 30 * MS);
    let cur = t.start(g2) as i64 - t.end(rj) as i64;
    t.shift_from(from, gap as i64 - cur);
    t.rules()
}

pub fn neg_ams_repeat() -> BTreeSet<Rule> {
    ams_repeat(100 * MS - 1)
}

#[test]
fn ams_repeat_limit() {
    assert!(ams_repeat(100 * MS).is_empty(), "tAMSRepeat 100 ms");
    assert_eq!(ams_repeat(100 * MS - 1), set(&[Rule::AmsRepeat]));
}

fn epr_gap(which: u8, gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_epr();
    let enter = lp(&t, 0, is_dat(dat::EPR_MODE));
    let egc = next_gc(&t, enter);
    let modes: Vec<usize> = (0..t.items.len()).filter(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_data() && m.hdr.mtype == dat::EPR_MODE))).collect();
    match which {
        0 => {
            let ack = modes[0];
            let cur = t.start(ack) as i64 - t.end(egc) as i64;
            t.shift_from(ack, gap as i64 - cur);
        }
        1 => {
            let ok = modes[1];
            let cur = t.start(ok) as i64 - t.end(egc) as i64;
            t.shift_from(ok, gap as i64 - cur);
        }
        _ => {
            let ok = modes[1];
            let gc = next_gc(&t, ok);
            let caps = dut(&t, 0, is_ext(ext::EPR_SOURCE_CAP));
            let cur = t.start(caps) as i64 - t.end(gc) as i64;
            t.shift_from(caps, gap as i64 - cur);
        }
    }
    t.rules()
}

pub fn neg_epr_enter_ack() -> BTreeSet<Rule> {
    let mut t = src_epr();
    let modes: Vec<usize> = (0..t.items.len()).filter(|&i| matches!(&t.items[i], Item::F(f) if f.side == Side::Dut && f.sop.and_then(|s| Msg::parse(s, &f.payload)).is_some_and(|m| m.hdr.is_data() && m.hdr.mtype == dat::EPR_MODE))).collect();
    let gc = next_gc(&t, modes[0]);
    t.remove(gc);
    t.remove(modes[0]);
    t.renumber_dut_after(modes[0] - 1, 7);
    t.rules()
}

#[test]
fn epr_limits() {
    assert!(epr_gap(0, 15 * MS).is_empty());
    assert_eq!(epr_gap(0, 15 * MS + 1), set(&[Rule::EprEnterAck]));
    assert!(epr_gap(1, 550 * MS).is_empty(), "tEnterEPR 550 ms");
    assert_eq!(epr_gap(1, 550 * MS + 1), set(&[Rule::EprEnterTiming]));
    assert!(epr_gap(2, 250 * MS).is_empty(), "tFirstSourceCap 250 ms");
    assert_eq!(epr_gap(2, 250 * MS + 1), set(&[Rule::EprCaps]));
}

pub fn neg_epr_enter_timing() -> BTreeSet<Rule> {
    epr_gap(1, 550 * MS + 1)
}

pub fn neg_epr_caps() -> BTreeSet<Rule> {
    epr_gap(2, 250 * MS + 1)
}

pub fn neg_epr_request() -> BTreeSet<Rule> {
    let mut t = snk_epr();
    let r = dut(&t, 0, is_dat(dat::EPR_REQUEST));
    t.edit(r, |m| {
        m.hdr.mtype = dat::REQUEST;
        m.objs.truncate(1);
        m.hdr.ndo = 1;
    });
    t.rules()
}

// ---- V ----------------------------------------------------------------------------------------------------------------------------------------------

fn di_resp(t: &Trace) -> usize {
    dut(t, 0, |m| m.hdr.is_data() && m.hdr.mtype == dat::VENDOR_DEFINED)
}

fn vdm_gap(gap: Ps) -> BTreeSet<Rule> {
    let mut t = src_misc();
    let rq = lp(&t, 0, is_dat(dat::VENDOR_DEFINED));
    let gc = next_gc(&t, rq);
    let rs = di_resp(&t);
    let cur = t.start(rs) as i64 - t.end(gc) as i64;
    t.shift_from(rs, gap as i64 - cur);
    t.rules()
}

pub fn neg_vdm_response_time() -> BTreeSet<Rule> {
    vdm_gap(15 * MS + 1)
}

#[test]
fn vdm_response_limit() {
    assert!(vdm_gap(15 * MS).is_empty());
    assert_eq!(vdm_gap(15 * MS + 1), set(&[Rule::VdmResponseTime]));
}

pub fn neg_vdm_header() -> BTreeSet<Rule> {
    let mut t = src_misc();
    let rs = di_resp(&t);
    t.edit(rs, |m| m.objs[0] &= !(3 << 13));
    t.rules()
}

pub fn neg_vdm_response_type() -> BTreeSet<Rule> {
    let mut t = src_misc();
    let rs = di_resp(&t);
    t.edit(rs, |m| {
        m.objs.truncate(2);
        m.hdr.ndo = 2;
    });
    t.rules()
}

pub fn neg_vdm_version() -> BTreeSet<Rule> {
    let mut t = src_misc();
    let rs = di_resp(&t);
    t.edit(rs, |m| m.objs[0] &= !(3 << 11));
    t.rules()
}

pub fn neg_vdm_initiator() -> BTreeSet<Rule> {
    Setup::snk(vec![], vec![at(100, usbpd::node::Act::DiscoverIdentity)], 1500).trace_raw().rules()
}

pub fn neg_cable_plug_vconn() -> BTreeSet<Rule> {
    let mut t = src_vconn();
    let end = t.t_end;
    let mut f = t.dut_msg(dat::VENDOR_DEFINED, vec![msg::svdm_hdr(msg::svdm::PD_SID, 1, 1, 0, 0, 1)], end + 5 * MS);
    let mut m = Msg::parse(Sop::Sop, &f.payload).unwrap();
    m.sop = Sop::SopP;
    m.hdr.b8 = false;
    f.sop = Some(Sop::SopP);
    f.payload = m.payload();
    t.push_frame(f);
    t.t_end = end + 20 * MS;
    t.rules()
}

// ---- B ----------------------------------------------------------------------------------------------------------------------------------------------

pub fn neg_bist_deprecated() -> BTreeSet<Rule> {
    let mut t = Setup { dut_script: vec![at(100, usbpd::node::Act::BistRaw(5 << 28))], ..Setup::src(vec![], 1500) }.trace();
    let b = dut(&t, 0, is_dat(dat::BIST));
    t.edit(b, |m| m.objs[0] = 9 << 28);
    t.rules()
}

pub fn neg_bist_invalid_ignored() -> BTreeSet<Rule> {
    let mut t = src_bist(9 << 28);
    let b = lp(&t, 0, is_dat(dat::BIST));
    let gc = next_gc(&t, b);
    let f = t.dut_ctl(ctl::NOT_SUPPORTED, t.end(gc) + 10 * MS);
    t.push_frame(f);
    t.rules()
}

fn carrier_start(dt: Option<Ps>) -> BTreeSet<Rule> {
    let mut t = src_bist(5 << 28);
    let b = lp(&t, 0, is_dat(dat::BIST));
    let gc = next_gc(&t, b);
    let c = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.carrier && f.side == Side::Dut)).unwrap();
    match dt {
        None => t.remove(c),
        Some(d) => {
            let e = t.end(gc);
            t.retime(c, e + d);
        }
    }
    t.rules()
}

pub fn neg_bist_carrier_entry() -> BTreeSet<Rule> {
    carrier_start(None)
}

#[test]
fn bist_carrier_limits() {
    assert!(carrier_start(Some(300 * MS)).is_empty(), "tBISTCarrierMode 300 ms");
    assert_eq!(carrier_start(Some(300 * MS + 1)), set(&[Rule::BistCarrierEntry]));
    let dur = |d: Ps| {
        let mut t = src_bist(5 << 28);
        let c = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.carrier && f.side == Side::Dut)).unwrap();
        let f = t.frame(c);
        f.release = f.start + d;
        t.rules()
    };
    assert!(dur(30 * MS).is_empty(), "tBISTContMode 30 .. 60 ms");
    assert_eq!(dur(30 * MS - 1), set(&[Rule::BistCarrierDuration]));
    assert!(dur(60 * MS).is_empty());
    assert_eq!(dur(60 * MS + 1), set(&[Rule::BistCarrierDuration]));
}

pub fn neg_bist_carrier_duration() -> BTreeSet<Rule> {
    let mut t = src_bist(5 << 28);
    let c = (0..t.items.len()).find(|&i| matches!(&t.items[i], Item::F(f) if f.carrier && f.side == Side::Dut)).unwrap();
    let f = t.frame(c);
    f.release = f.start + 61 * MS;
    t.rules()
}

pub fn neg_bist_test_data() -> BTreeSet<Rule> {
    let mut t = src_bist(8 << 28);
    let b = lp(&t, 0, is_dat(dat::BIST));
    let gc = next_gc(&t, b);
    let f = t.dut_ctl(ctl::NOT_SUPPORTED, t.end(gc) + 10 * MS);
    t.push_frame(f);
    t.rules()
}

#[test]
fn gate_pl_pe_vdm_bist() {
    let cases: Vec<(Rule, BTreeSet<Rule>)> = vec![
        (Rule::GoodCrcTiming, neg_good_crc_timing()),
        (Rule::GoodCrcMissing, neg_good_crc_missing()),
        (Rule::GoodCrcId, neg_good_crc_id()),
        (Rule::GoodCrcForm, neg_good_crc_form()),
        (Rule::MessageIdSequence, neg_message_id()),
        (Rule::RetrySameId, neg_retry_same_id()),
        (Rule::RetryTiming, neg_retry_timing()),
        (Rule::RetryCount, neg_retry_count()),
        (Rule::SoftResetId, neg_soft_reset_id()),
        (Rule::SoftResetId, neg_soft_reset_accept_id()),
        (Rule::ResetCounters, neg_reset_counters()),
        (Rule::DuplicateDropped, neg_duplicate_dropped()),
        (Rule::HeaderRoles, neg_header_roles()),
        (Rule::RevisionField, neg_revision()),
        (Rule::ChunkSize, neg_chunk_size()),
        (Rule::ChunkSequence, neg_chunk_sequence()),
        (Rule::ChunkRequestTiming, neg_chunk_request_timing()),
        (Rule::ChunkResponseTiming, neg_chunk_response_timing()),
        (Rule::UnchunkedLong, neg_unchunked_long()),
        (Rule::SourceSinkTx, neg_source_sink_tx()),
        (Rule::SinkAmsRp, neg_sink_ams_rp()),
        (Rule::FirstSourceCap, neg_first_source_cap()),
        (Rule::CapsContent, neg_caps_content()),
        (Rule::CapsContent, neg_caps_content_invalid_pdo()),
        (Rule::CapsInterval, neg_caps_interval()),
        (Rule::RequestResponse, neg_request_response()),
        (Rule::RequestValid, neg_request_valid()),
        (Rule::AcceptInvalid, neg_accept_invalid()),
        (Rule::PsRdyTiming, neg_ps_rdy_timing()),
        (Rule::VoltageAtPsRdy, neg_voltage_at_ps_rdy()),
        (Rule::RequestTiming, neg_request_timing()),
        (Rule::PsTransitionTimeout, neg_ps_transition_timeout()),
        (Rule::HardResetVbus, neg_hard_reset_vbus()),
        (Rule::HardResetRecover, neg_hard_reset_recover()),
        (Rule::SoftResetAccept, neg_soft_reset_accept()),
        (Rule::SwapResponse, neg_swap_response()),
        (Rule::NotSupported, neg_not_supported()),
        (Rule::PrSwapOffTiming, neg_prs_off_timing()),
        (Rule::PrSwapVbusOff, neg_prs_vbus_off()),
        (Rule::PrSwapVbusOn, neg_prs_vbus_on()),
        (Rule::PrSwapOnTiming, neg_prs_on_timing()),
        (Rule::SwapSourceStart, neg_swap_source_start()),
        (Rule::VconnSwapMbb, neg_vconn_mbb()),
        (Rule::VconnSwapTiming, neg_vconn_timing()),
        (Rule::AmsRepeat, neg_ams_repeat()),
        (Rule::EprEnterAck, neg_epr_enter_ack()),
        (Rule::EprEnterTiming, neg_epr_enter_timing()),
        (Rule::EprCaps, neg_epr_caps()),
        (Rule::EprRequest, neg_epr_request()),
        (Rule::VdmResponseTime, neg_vdm_response_time()),
        (Rule::VdmHeader, neg_vdm_header()),
        (Rule::VdmResponseType, neg_vdm_response_type()),
        (Rule::VdmVersion, neg_vdm_version()),
        (Rule::VdmInitiator, neg_vdm_initiator()),
        (Rule::CablePlugVconn, neg_cable_plug_vconn()),
        (Rule::BistDeprecated, neg_bist_deprecated()),
        (Rule::BistInvalidIgnored, neg_bist_invalid_ignored()),
        (Rule::BistCarrierEntry, neg_bist_carrier_entry()),
        (Rule::BistCarrierDuration, neg_bist_carrier_duration()),
        (Rule::BistTestData, neg_bist_test_data()),
    ];
    let mut bad = vec![];
    for (r, got) in cases {
        if got != set(&[r]) {
            bad.push(format!("{}: {:?}", r.id(), got.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "negatives that did not report exactly their rule:\n{}", bad.join("\n"));
}

#[allow(dead_code)]
fn _unused() {
    let _ = prs_old(|_| 0);
}
