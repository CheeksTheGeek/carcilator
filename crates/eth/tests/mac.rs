// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MAC rules: every rule has a negative, every numeric limit is tested one unit inside and one outside, the gap and PAUSE windows to the picosecond.
use eth::crc;
use eth::frame::{self, Frame, Tag};
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize, WireFrame};

const BIT: u64 = 100; // 10 Gb/s
const OCT: u64 = 800;
const DA: [u8; 6] = [2, 0, 0, 0, 0, 1];
const SA: [u8; 6] = [2, 0, 0, 0, 0, 2];

fn data(n: usize) -> Frame {
    Frame::new(DA, SA, 0x0800, (0..n).map(|i| i as u8).collect())
}

fn ids(c: &MacChecker) -> Vec<&'static str> {
    c.log.ids()
}

fn chk(max: MaxSize) -> MacChecker {
    let mut cfg = MacCfg::new(BIT);
    cfg.max = max;
    MacChecker::one(cfg)
}

/// Raw frame DA .. FCS with a correct FCS over `o` (no padding).
fn raw(o: &[u8], t0: u64) -> WireFrame {
    let mut body = o.to_vec();
    let f = crc::fcs_octets(&body);
    body.extend_from_slice(&f);
    let mut w = WireFrame::from_frame(&data(46), t0, OCT);
    w.t_end = t0 + (8 + body.len() as u64) * OCT;
    w.body = body;
    w
}

#[test]
fn crc32_known_answers() {
    assert_eq!(crc::fcs(b"123456789"), 0xCBF4_3926);
    let f = data(100).octets();
    assert!(crc::fcs_ok(&f));
    let mut g = f.clone();
    g[20] ^= 1;
    assert!(!crc::fcs_ok(&g));
}

#[test]
fn clean_frames_of_every_size_class_pass() {
    let mut c = chk(MaxSize::Envelope);
    let mut t = 0;
    for n in [0usize, 1, 45, 46, 47, 100, 1500] {
        let w = WireFrame::from_frame(&data(n), t, OCT);
        t = w.t_end + 96 * BIT;
        c.frame(&w, Dir::Tx);
    }
    let mut f = data(1500);
    f.tags = vec![Tag::s(0, 5), Tag::c(3, 7)];
    c.frame(&WireFrame::from_frame(&f, t, OCT), Dir::Tx);
    assert!(c.log.is_empty(), "{:?}", c.log.v);
}

#[test]
fn preamble_and_sfd() {
    let mut c = chk(MaxSize::Basic);
    let mut w = WireFrame::from_frame(&data(46), 0, OCT);
    w.pre.pop();
    c.frame(&w, Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M1"]);
    let mut c = chk(MaxSize::Basic);
    let mut w = WireFrame::from_frame(&data(46), 0, OCT);
    w.pre.push(0x55);
    c.frame(&w, Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M1"]);
    let mut c = chk(MaxSize::Basic);
    let mut w = WireFrame::from_frame(&data(46), 0, OCT);
    w.pre[3] = 0x54;
    c.frame(&w, Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M1"]);
    let mut c = chk(MaxSize::Basic);
    let mut w = WireFrame::from_frame(&data(46), 0, OCT);
    w.sfd = 0xD4;
    c.frame(&w, Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M2"]);
    // a receive side may see a shortened preamble (22.2.3.2.2), but never a wrong octet
    let mut rx = MacCfg::new(BIT);
    rx.exact_preamble = false;
    let mut c = MacChecker::new(MacCfg::new(BIT), rx);
    let mut w = WireFrame::from_frame(&data(46), 0, OCT);
    w.pre.truncate(2);
    c.frame(&w, Dir::Rx);
    assert!(c.log.is_empty());
    w.pre[1] = 0;
    w.t_first = 10_000_000;
    w.t_end += 10_000_000;
    c.frame(&w, Dir::Rx);
    assert_eq!(ids(&c), ["ETH-M1"]);
}

#[test]
fn size_limits_at_the_limit() {
    // minimum: 61 and 63 octets are runts, 64 passes
    for (n, bad) in [(43usize, true), (45, true), (46, false)] {
        let mut c = chk(MaxSize::Basic);
        c.frame(&raw(&[&DA[..], &SA[..], &[8, 0], &vec![0u8; n]].concat(), 0), Dir::Tx);
        assert_eq!(ids(&c), if bad { vec!["ETH-M3"] } else { vec![] }, "payload {n}");
    }
    // maximum, basic: 1518 passes, 1519 is too long
    for (n, bad) in [(1500usize, false), (1501, true)] {
        let mut c = chk(MaxSize::Basic);
        c.frame(&WireFrame::from_frame(&data(n), 0, OCT), Dir::Tx);
        assert_eq!(c.log.is_empty(), !bad, "basic {n}");
    }
    // Q-tagged: 1522 with a tag passes, 1523 does not; an untagged frame is still held to 1518
    for (n, bad) in [(1500usize, false), (1501, true)] {
        let mut c = chk(MaxSize::QTagged);
        let mut f = data(n);
        f.tags = vec![Tag::c(0, 5)];
        c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
        assert_eq!(c.log.is_empty(), !bad, "qtagged {n}");
    }
    let mut c = chk(MaxSize::QTagged);
    c.frame(&WireFrame::from_frame(&data(1501), 0, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M4"]);
    // QinQ (two tags, 1526 octets) needs the envelope
    let mut f = data(1500);
    f.tags = vec![Tag::s(0, 5), Tag::c(0, 6)];
    let mut c = chk(MaxSize::QTagged);
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M4"]);
    // envelope: 2000 octets (1982 octets of client data behind a 18-octet header) passes, 2001 does not
    for (n, bad) in [(1982usize, false), (1983, true)] {
        let mut c = chk(MaxSize::Envelope);
        c.frame(&WireFrame::from_frame(&data(n), 0, OCT), Dir::Tx);
        assert_eq!(c.log.is_empty(), !bad, "envelope {n}");
    }
}

#[test]
fn fcs_and_length_type() {
    let mut c = chk(MaxSize::Basic);
    let mut w = WireFrame::from_frame(&data(60), 0, OCT);
    let l = w.body.len();
    w.body[l - 1] ^= 0x80;
    c.frame(&w, Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M5"]);
    // an error-flagged frame is the PHY's report, not a violation of the sender
    let mut c = chk(MaxSize::Basic);
    w.err = true;
    c.frame(&w, Dir::Tx);
    assert!(c.log.is_empty());
    // the largest length, 1500 (a full basic frame of 1518 octets), is valid
    let mut c = chk(MaxSize::Basic);
    let mut f = data(1500);
    f.ltype = 1500;
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    // Length/Type 1500 and 1536 are valid, 1501 .. 1535 are reserved
    for (lt, bad) in [(1536u16, false), (1535, true), (1501, true)] {
        let mut c = chk(MaxSize::Envelope);
        let mut f = data(60);
        f.ltype = lt;
        c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
        assert_eq!(ids(&c), if bad { vec!["ETH-M6"] } else { vec![] }, "ltype {lt}");
    }
    // Length interpretation: length 46 in a padded frame is fine, length 47 needs more octets than there are, 40 with a frame longer than needed is over-padded
    let mut c = chk(MaxSize::Basic);
    let mut f = data(46);
    f.ltype = 46;
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert!(c.log.is_empty());
    let mut f = Frame::new(DA, SA, 47, vec![0u8; 46]);
    f.ltype = 47;
    c.frame(&WireFrame::from_frame(&f, 10_000_000, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M7"]);
    let mut c = chk(MaxSize::Basic);
    let mut f = data(80);
    f.ltype = 40;
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M8"]);
}

#[test]
fn gap_is_exact_to_the_picosecond() {
    for (gap, bad) in [(96 * BIT, false), (96 * BIT - 1, true), (96 * BIT + 1, false), (0, true)] {
        let mut c = chk(MaxSize::Basic);
        let a = WireFrame::from_frame(&data(46), 1000, OCT);
        let b = WireFrame::from_frame(&data(46), a.t_end + gap, OCT);
        c.frame(&a, Dir::Tx);
        c.frame(&b, Dir::Tx);
        assert_eq!(ids(&c), if bad { vec!["ETH-M9"] } else { vec![] }, "gap {gap}");
    }
    // a receive side parameterised to 64 bit times (1.4.362: the gap may shrink between transmitting and receiving MAC)
    let mut rx = MacCfg::new(BIT);
    rx.ipg_bits = Some(64);
    let mut c = MacChecker::new(MacCfg::new(BIT), rx);
    let a = WireFrame::from_frame(&data(46), 0, OCT);
    c.frame(&a, Dir::Rx);
    c.frame(&WireFrame::from_frame(&data(46), a.t_end + 64 * BIT, OCT), Dir::Rx);
    assert!(c.log.is_empty());
}

#[test]
fn vlan_rules() {
    let mut c = chk(MaxSize::Envelope);
    let mut f = data(60);
    f.tags = vec![Tag::c(0, 0xFFF)];
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M17"]);
    let mut c = chk(MaxSize::Envelope);
    let mut f = data(60);
    f.tags = vec![Tag::c(0, 1), Tag::s(0, 2)];
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M18"]);
    let mut c = chk(MaxSize::Envelope);
    let mut f = data(60);
    f.tags = vec![Tag::s(7, 4094), Tag::c(7, 0)];
    c.frame(&WireFrame::from_frame(&f, 0, OCT), Dir::Tx);
    assert!(c.log.is_empty());
}

#[test]
fn mac_control_formats() {
    let q = |c: &mut MacChecker, f: Frame, t: u64| c.frame(&WireFrame::from_frame(&f, t, OCT), Dir::Tx);
    // a good PAUSE and PFC
    let mut c = chk(MaxSize::Basic);
    q(&mut c, Frame::pause(SA, 100), 0);
    q(&mut c, Frame::pfc(SA, 0x81, [5, 0, 0, 0, 0, 0, 0, 9]), 100_000);
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    // wrong DA, multicast SA
    let mut c = chk(MaxSize::Basic);
    let mut f = Frame::pause(SA, 1);
    f.da = DA;
    q(&mut c, f, 0);
    assert_eq!(ids(&c), ["ETH-M13"]);
    let mut c = chk(MaxSize::Basic);
    q(&mut c, Frame::pause([1, 0, 0, 0, 0, 2], 1), 0);
    assert_eq!(ids(&c), ["ETH-M13"]);
    // nonzero reserved field: the frame is rebuilt with a nonzero pad
    let mut c = chk(MaxSize::Basic);
    let mut f = Frame::pause(SA, 1);
    f.payload.extend_from_slice(&[0u8; 41]);
    f.payload.push(1);
    q(&mut c, f, 0);
    assert_eq!(ids(&c), ["ETH-M11"]);
    // not exactly 64 octets: a PAUSE with extra payload
    let mut c = chk(MaxSize::Basic);
    let mut f = Frame::pause(SA, 1);
    f.payload.extend_from_slice(&[0u8; 50]);
    q(&mut c, f, 0);
    assert_eq!(ids(&c), ["ETH-M10"]);
    // unknown opcode
    let mut c = chk(MaxSize::Basic);
    let mut f = Frame::pause(SA, 1);
    f.payload[1] = 7;
    q(&mut c, f, 0);
    assert_eq!(ids(&c), ["ETH-M12"]);
    // PFC with the reserved enable octet set
    let mut c = chk(MaxSize::Basic);
    let mut f = Frame::pfc(SA, 1, [1; 8]);
    f.payload[2] = 1;
    q(&mut c, f, 0);
    assert_eq!(ids(&c), ["ETH-M14"]);
}

#[test]
fn pause_window_to_the_picosecond() {
    let quantum = 512 * BIT;
    let p = WireFrame::from_frame(&Frame::pause(DA, 10), 0, OCT);
    let end = p.t_end;
    // the reaction time is one quantum; the window ends at end + 10 quanta
    for (start, bad) in [(end + quantum - 1, false), (end + quantum, true), (end + 10 * quantum - 1, true), (end + 10 * quantum, false)] {
        let mut c = chk(MaxSize::Basic);
        c.frame(&p, Dir::Rx);
        c.frame(&WireFrame::from_frame(&data(100), start, OCT), Dir::Tx);
        assert_eq!(ids(&c), if bad { vec!["ETH-M15"] } else { vec![] }, "start {}", start - end);
    }
    // a PAUSE with time zero cancels, a MAC Control frame is never inhibited
    let mut c = chk(MaxSize::Basic);
    c.frame(&p, Dir::Rx);
    c.frame(&WireFrame::from_frame(&Frame::pause(DA, 0), end + 20_000, OCT), Dir::Rx);
    c.frame(&WireFrame::from_frame(&data(100), end + 100_000, OCT), Dir::Tx);
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    let mut c = chk(MaxSize::Basic);
    c.frame(&p, Dir::Rx);
    c.frame(&WireFrame::from_frame(&Frame::pause(SA, 1), end + 3 * quantum, OCT), Dir::Tx);
    assert!(c.log.is_empty());
    // PFC: priority 3 is held, priority 0 is not
    let pfc = WireFrame::from_frame(&Frame::pfc(DA, 0x08, [0, 0, 0, 20, 0, 0, 0, 0]), 0, OCT);
    let mut c = chk(MaxSize::Basic);
    c.frame(&pfc, Dir::Rx);
    let mut f3 = data(100);
    f3.tags = vec![Tag::c(3, 7)];
    c.frame(&WireFrame::from_frame(&f3, pfc.t_end + 5 * quantum, OCT), Dir::Tx);
    c.frame(&WireFrame::from_frame(&data(100), pfc.t_end + 10_000_000, OCT), Dir::Tx);
    assert_eq!(ids(&c), ["ETH-M16"]);
    assert_eq!(c.frames, [2, 1]);
}

#[test]
fn frame_builder_matches_the_spec_layout() {
    let f = data(10);
    let w = f.wire();
    assert_eq!(&w[..8], &[0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0xD5]);
    assert_eq!(w.len(), 8 + 64);
    let p = frame::parse(&f.octets()).unwrap();
    assert!(p.fcs_ok && p.ltype == 0x0800 && p.tags.is_empty() && p.data.len() == 46);
    let mut g = data(10);
    g.tags = vec![Tag { tpid: frame::TPID_S, pcp: 5, dei: true, vid: 0x123 }];
    let o = g.octets();
    assert_eq!(&o[12..16], &[0x88, 0xA8, 0xB1, 0x23]);
    assert_eq!(frame::parse(&o).unwrap().tags, g.tags);
}
