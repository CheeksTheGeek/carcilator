// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! IEEE 1588 messages and timestamp correctness: the message codec, every `PtpRule` with a negative that reports exactly that rule, the timestamp tolerance to the picosecond,
//! the follow-up and response windows to the picosecond, the timestamp point at the XGMII, and the offset and delay arithmetic of 11.3.
use eth::frame::Frame;
use eth::mac::WireFrame;
use eth::ptp::*;
use eth::rules::PtpRule;
use eth::xgmii::{self, Col, XgmiiCfg, XgmiiChecker};

const SA_M: [u8; 6] = [2, 0, 0, 0, 0, 0x0A];
const SA_S: [u8; 6] = [2, 0, 0, 0, 0, 0x0B];
const MASTER: PortId = PortId { clock: [0, 0x1B, 0x19, 0xFF, 0xFE, 0, 0, 1], port: 1 };
const SLAVE: PortId = PortId { clock: [0, 0x1B, 0x19, 0xFF, 0xFE, 0, 0, 2], port: 1 };

/// A frame on the wire whose timestamp point is at `t_ts` (octet time 800 ps, so the frame starts 8 octets earlier).
fn at(f: &Frame, t_ts: u64) -> WireFrame {
    WireFrame::from_frame(f, t_ts - 8 * 800, 800)
}

fn one_step(seq: u16, t_ts: u64, shift_ps: i64) -> WireFrame {
    let v = (t_ts as i64 + shift_ps) as u64;
    let mut m = Msg::sync(MASTER, seq, Some(Timestamp::from_ps(v)));
    m.h.correction = frac_correction(v);
    at(&m.frame(SA_M), t_ts)
}

fn two_step_sync(seq: u16, t_ts: u64) -> WireFrame {
    at(&Msg::sync(MASTER, seq, None).frame(SA_M), t_ts)
}

fn follow_up(seq: u16, t_sync: u64, shift_ps: i64, at_t: u64) -> WireFrame {
    let v = (t_sync as i64 + shift_ps) as u64;
    let mut m = Msg::follow_up(MASTER, seq, Timestamp::from_ps(v));
    m.h.correction = frac_correction(v);
    at(&m.frame(SA_M), at_t)
}

fn delay_req(seq: u16, t_ts: u64) -> WireFrame {
    at(&Msg::delay_req(SLAVE, seq).frame(SA_S), t_ts)
}

fn delay_resp(seq: u16, t_rx: u64, shift_ps: i64, at_t: u64) -> WireFrame {
    let v = (t_rx as i64 + shift_ps) as u64;
    let mut m = Msg::delay_resp(MASTER, seq, Timestamp::from_ps(v), SLAVE);
    m.h.correction = frac_correction(v);
    at(&m.frame(SA_M), at_t)
}

fn check(frames: &[WireFrame], cfg: PtpCfg) -> PtpChecker {
    let mut c = PtpChecker::new(cfg);
    for f in frames {
        c.frame(f);
    }
    c.finish(u64::MAX / 2);
    c
}

fn ids(c: &PtpChecker) -> Vec<&'static str> {
    c.log.ids()
}

const T0: u64 = 123_456_789_012; // 123.456789012 ms: sub-nanosecond digits matter

#[test]
fn codec_round_trips_every_message_with_the_offsets_of_the_tables() {
    let ts = Timestamp { sec: 0x1234_5678_9ABC, ns: 999_999_999 };
    for m in [Msg::sync(MASTER, 7, Some(ts)), Msg::sync(MASTER, 8, None), Msg::delay_req(SLAVE, 9), Msg::follow_up(MASTER, 8, ts), Msg::delay_resp(MASTER, 9, ts, SLAVE)] {
        let o = m.octets();
        assert_eq!(Msg::parse(&o), Some(m));
        assert_eq!(usize::from(m.h.len), o.len(), "messageLength counts the whole message");
        // Table 35: majorSdoId | messageType, minorVersionPTP | versionPTP, messageLength, domainNumber, flagField, correctionField, sourcePortIdentity, sequenceId
        assert_eq!(o[0] & 0xF, m.h.msg_type);
        assert_eq!(o[1], 0x12);
        assert_eq!(u16::from_be_bytes([o[2], o[3]]), m.h.len);
        assert_eq!(&o[20..30], &m.h.src.octets());
        assert_eq!(u16::from_be_bytes([o[30], o[31]]), m.h.seq);
    }
    let s = Msg::sync(MASTER, 1, None).octets();
    assert_eq!(s.len(), 44);
    assert_eq!(s[6] & 2, 2, "twoStepFlag is bit 1 of flagField octet 0");
    assert_eq!(Msg::delay_resp(MASTER, 1, ts, SLAVE).octets().len(), 54);
    assert_eq!(Msg::delay_req(SLAVE, 1).h.log_interval, 0x7F);
    // the Timestamp type: 6 octets of seconds, 4 of nanoseconds (5.3.3), and 2.5 ns is 0x28000 in the correctionField (13.3.2.9)
    assert_eq!(&ts.octets(), &[0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0x3B, 0x9A, 0xC9, 0xFF]);
    assert_eq!(frac_correction(2500), 500 * 65536 / 1000);
    assert_eq!(correction_ps(0x2_8000), 2500);
    // a time of 3 s + 2.000000001 ns, to the picosecond through the pair (Timestamp, correctionField)
    for ps in [0u64, 1, 999, 1000, 1001, T0, 3_000_000_000_001, 999_999_999_999] {
        let t = Timestamp::from_ps(ps);
        let back = t.to_ps() as i128 + correction_ps(frac_correction(ps));
        assert!((back - i128::from(ps)).abs() <= 1, "{ps}: {back}");
    }
}

#[test]
fn clean_one_step_two_step_and_delay_exchange_checks_clean() {
    let frames = [
        one_step(1, T0, 0),
        two_step_sync(2, T0 + 1_000_000),
        follow_up(2, T0 + 1_000_000, 0, T0 + 2_000_000),
        delay_req(5, T0 + 3_000_000),
        delay_resp(5, T0 + 3_000_000, 0, T0 + 4_000_000),
    ];
    let c = check(&frames, PtpCfg::default());
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert_eq!(c.counts, [2, 1, 1, 1, 1]);
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_it() {
    for &rule in PtpRule::ALL {
        let f: Vec<WireFrame> = match rule {
            PtpRule::Transport => {
                let mut m = one_step(1, T0, 0);
                let mut fr = frame_of(&m);
                fr.da = [1, 0x80, 0xC2, 0, 0, 0x0E];
                m = at(&fr, T0);
                vec![m]
            }
            PtpRule::Version => vec![patched(one_step(1, T0, 0), |o| o[1] = 0x13)],
            PtpRule::Length => vec![patched(one_step(1, T0, 0), |o| o[3] = 45)],
            PtpRule::Fields => vec![patched(one_step(1, T0, 0), |o| o[32] = 1)],
            PtpRule::TimestampRange => vec![patched(delay_req(1, T0), |o| {
                o[40] = 0x3B;
                o[41] = 0x9A;
                o[42] = 0xCA;
                o[43] = 0x00; // 10^9 ns
            })],
            PtpRule::OriginTimestamp => vec![one_step(1, T0, 5000)],
            PtpRule::TwoStep => vec![two_step_sync(2, T0)],
            PtpRule::DelayResp => vec![delay_req(5, T0), delay_resp(5, T0, 7000, T0 + 100)],
        };
        let c = check(&f, PtpCfg::default());
        assert_eq!(ids(&c), [rule.id()], "{rule:?}: {:?}", c.log.v);
    }
}

fn frame_of(w: &WireFrame) -> Frame {
    let p = eth::frame::parse(&w.body).unwrap();
    Frame { da: p.da, sa: p.sa, tags: p.tags, ltype: p.ltype, payload: p.data[..44.min(p.data.len())].to_vec() }
}

/// Rebuild a frame with a patched PTP payload (FCS recomputed).
fn patched(w: WireFrame, f: impl Fn(&mut Vec<u8>)) -> WireFrame {
    let mut fr = frame_of(&w);
    f(&mut fr.payload);
    at(&fr, w.t_ts)
}

#[test]
fn timestamp_tolerance_is_exact_to_the_picosecond() {
    // one-step: 1 ps off passes (the correctionField rounds), 2 ps does not; the mirror image on the other side
    for (shift, bad) in [(0i64, false), (1, false), (-1, false), (2, true), (-2, true)] {
        let c = check(&[one_step(1, T0, shift)], PtpCfg::default());
        assert_eq!(!c.log.is_empty(), bad, "one-step shift {shift}: {:?}", c.log.v);
    }
    // a looser tolerance moves the boundary
    let cfg = PtpCfg { tol_ps: 100, ..PtpCfg::default() };
    assert!(check(&[one_step(1, T0, 100)], cfg.clone()).log.is_empty());
    assert_eq!(ids(&check(&[one_step(1, T0, 101)], cfg.clone())), ["ETH-T6"]);
    // two-step precise origin, and the Delay_Resp receive timestamp
    for (shift, bad) in [(1i64, false), (2, true)] {
        let c = check(&[two_step_sync(2, T0), follow_up(2, T0, shift, T0 + 1000)], PtpCfg::default());
        assert_eq!(ids(&c), if bad { vec!["ETH-T7"] } else { vec![] }, "follow-up shift {shift}");
        let c = check(&[delay_req(5, T0), delay_resp(5, T0, shift, T0 + 1000)], PtpCfg::default());
        assert_eq!(ids(&c), if bad { vec!["ETH-T8"] } else { vec![] }, "response shift {shift}");
    }
    // the path delay between the planes: the responder's timestamp point is delay_ps later
    let cfg = PtpCfg { delay_ps: 4_000, ..PtpCfg::default() };
    assert!(check(&[delay_req(5, T0), delay_resp(5, T0 + 4_000, 0, T0 + 20_000)], cfg.clone()).log.is_empty());
    assert_eq!(ids(&check(&[delay_req(5, T0), delay_resp(5, T0, 0, T0 + 20_000)], cfg)), ["ETH-T8"]);
}

#[test]
fn follow_up_and_response_windows_are_exact() {
    let cfg = PtpCfg { follow_up_window_ps: 500_000, resp_window_ps: 700_000, ..PtpCfg::default() };
    // the Follow_Up window is counted from the Sync's timestamp point to the Follow_Up's
    for (gap, bad) in [(500_000u64, false), (500_001, true)] {
        let c = check(&[two_step_sync(2, T0), follow_up(2, T0, 0, T0 + gap)], cfg.clone());
        assert_eq!(ids(&c), if bad { vec!["ETH-T7"] } else { vec![] }, "gap {gap}");
    }
    // the Delay_Resp window is counted from the Delay_Req's timestamp point to the Delay_Resp's
    for (gap, bad) in [(700_000u64, false), (700_001, true)] {
        let c = check(&[delay_req(5, T0), delay_resp(5, T0, 0, T0 + gap)], cfg.clone());
        assert_eq!(ids(&c), if bad { vec!["ETH-T8"] } else { vec![] }, "gap {gap}");
    }
}

#[test]
fn two_step_and_response_pairing() {
    // a Follow_Up of another sequenceId, a second Follow_Up, a Follow_Up for a one-step Sync
    assert_eq!(ids(&check(&[two_step_sync(2, T0), follow_up(3, T0, 0, T0 + 1000)], PtpCfg::default())), ["ETH-T7"]);
    assert_eq!(ids(&check(&[two_step_sync(2, T0), follow_up(2, T0, 0, T0 + 1000), follow_up(2, T0, 0, T0 + 20_000)], PtpCfg::default())), ["ETH-T7"]);
    assert_eq!(ids(&check(&[one_step(2, T0, 0), follow_up(2, T0, 0, T0 + 1000)], PtpCfg::default())), ["ETH-T7"]);
    // sequence ids are matched with the source port: another master's Sync does not take the Follow_Up
    let mut other = Msg::sync(PortId { port: 9, ..MASTER }, 2, None);
    other.h.src.port = 9;
    let c = check(&[at(&other.frame(SA_M), T0), two_step_sync(2, T0 + 10_000), follow_up(2, T0 + 10_000, 0, T0 + 20_000)], PtpCfg::default());
    assert_eq!(ids(&c), ["ETH-T7"], "the first Sync is still waiting for its Follow_Up");
    // a Delay_Resp for another requester, a duplicate response, a response with the wrong sequenceId
    assert_eq!(ids(&check(&[delay_req(5, T0), delay_resp(6, T0, 0, T0 + 1000)], PtpCfg::default())), ["ETH-T8"]);
    assert_eq!(ids(&check(&[delay_req(5, T0), delay_resp(5, T0, 0, T0 + 1000), delay_resp(5, T0, 0, T0 + 2000)], PtpCfg::default())), ["ETH-T8"]);
}

#[test]
fn header_field_rules_one_by_one() {
    let base = || one_step(1, T0, 0);
    // Table 37: twoStepFlag is only for Sync, so a Delay_Req with it is wrong; reserved bits (octet 0 bits 3, 4, 7) and the Announce flags (octet 1) are zero
    let bad = |f: &dyn Fn(&mut Vec<u8>)| ids(&check(&[patched(base(), |o| f(o))], PtpCfg::default()));
    assert!(bad(&|o| o[6] |= 0x08).contains(&"ETH-T4"));
    assert!(bad(&|o| o[6] |= 0x10).contains(&"ETH-T4"));
    assert!(bad(&|o| o[6] |= 0x80).contains(&"ETH-T4"));
    assert!(bad(&|o| o[7] |= 0x01).contains(&"ETH-T4"));
    assert!(bad(&|o| o[16] = 1).contains(&"ETH-T4"));
    // the profile specific bits 5 and 6 and the unicast flag are not constrained here
    assert!(bad(&|o| o[6] |= 0x60).is_empty());
    let m = patched(delay_req(1, T0), |o| o[33] = 0);
    assert_eq!(ids(&check(&[m], PtpCfg::default())), ["ETH-T4"], "Delay_Req logMessageInterval must be 0x7F");
    let m = patched(delay_req(1, T0), |o| o[6] |= 2);
    assert_eq!(ids(&check(&[m], PtpCfg::default())), ["ETH-T4"], "twoStepFlag in a Delay_Req");
    // version: 2.0 and 2.1 are fine, 1 and 3 are not
    for (b, ok) in [(0x02u8, true), (0x12, true), (0x22, false), (0x01, false), (0x03, false)] {
        let c = check(&[patched(base(), |o| o[1] = b)], PtpCfg::default());
        assert_eq!(c.log.is_empty(), ok, "version octet {b:02x}");
    }
    // messageLength: exactly the fixed length, never beyond the data; a frame that is not PTP at all is ignored
    for (len, ok) in [(44u8, true), (43, false), (45, false)] {
        assert_eq!(check(&[patched(base(), |o| o[3] = len)], PtpCfg::default()).log.is_empty(), ok);
    }
    let plain = Frame::new([2, 0, 0, 0, 0, 1], SA_M, 0x0800, vec![0; 60]);
    assert!(check(&[at(&plain, T0)], PtpCfg::default()).log.is_empty());
}

#[test]
fn timestamp_point_and_indications_at_the_xgmii() {
    // the first symbol after the SFD is octet 8 of the frame: the third XGMII transfer when Start is on lane 0, the fourth... on lane 4
    for lane in [0usize, 4] {
        let f = Msg::delay_req(SLAVE, 3).frame(SA_S);
        let mut cols = xgmii::encode(&f.wire(), lane);
        cols.push(Col::IDLE);
        let mut x = XgmiiChecker::new(XgmiiCfg::default());
        for (i, c) in cols.iter().enumerate() {
            x.step(10_000 + i as u64 * 6400, *c);
        }
        let w = &x.frames[0];
        assert_eq!(timestamp_point(w, 0), 10_000 + (lane as u64 + 8) * 800);
        assert_eq!(timestamp_point(w, -150), 10_000 + (lane as u64 + 8) * 800 - 150, "the reference plane offset");
        assert_eq!(ts_indications(std::slice::from_ref(w)), [w.t_sfd]);
    }
    // a frame with a corrupted SFD gets no indication (90.5.1: generated only when the SFD is detected)
    let mut w = delay_req(1, T0);
    w.sfd = 0xD4;
    assert!(ts_indications(&[w]).is_empty());
}

#[test]
fn offset_and_mean_path_delay() {
    // an ideal link with 40 ns each way and a slave clock 1 us ahead of the master
    let (t1, t2, t3, t4) = (1_000_000i128, 1_000_000 + 40_000 + 1_000_000, 2_000_000 + 1_000_000, 2_000_000 + 40_000);
    let (off, mpd) = offset_and_delay(t1, t2, t3, t4, 0, 0);
    assert_eq!((off, mpd), (1_000_000, 40_000));
    // the corrections of the messages (residence times of transparent clocks) are taken off
    let (off, mpd) = offset_and_delay(t1, t2 + 10_000, t3, t4 + 6_000, 10_000, 6_000);
    assert_eq!((off, mpd), (1_000_000, 40_000));
}
