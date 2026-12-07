// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rules E1 - E9 (encoding, frame shape) and L1 - L10 (Link layer handshakes): negative, at-limit and ps-exact tests on hand-made traces.

mod common;
use common::*;
use sata::checker::*;
use sata::code::*;
use sata::fis::*;
use sata::oob::Speed;
use sata::phy::Tx;
use sata::rules::Rule;

fn reg_cmd() -> Vec<u32> {
    fis(Fis::RegH2D(cmd(0xEA)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// E1, E2: characters
// ---------------------------------------------------------------------------------------------------------------------------------

/// A 10-bit pattern with five ones that no table of 9.2.3.6 contains for either disparity.
fn invalid_neutral_code() -> u16 {
    for v in 0..1024u16 {
        if v.count_ones() == 5 {
            let a = Dec { rd: false }.char(v);
            let b = Dec { rd: true }.char(v);
            if a == Err(DecErr::InvalidCode) && b == Err(DecErr::InvalidCode) {
                return v;
            }
        }
    }
    panic!("no such code")
}

#[test]
fn e1_code_valid() {
    // an invalid code in byte 1 of a SYNCP, on a fresh link (the first Dword takes the running disparity from the data)
    let code = invalid_neutral_code();
    let mut e = Enc { rd: false };
    let mut chars = e.dword(Prim::Sync.dword());
    chars[1] = code;
    let mut c = Checker::new(CheckCfg::default());
    c.tx(Dir::H2D, 0, Tx::Link(Speed::G3));
    c.sym(Dir::H2D, 100, chars);
    assert_eq!(c.ids(), vec!["SATA-E1"], "{:#?}", c.violations);
    assert_eq!(c.violations[0].t, 100);
}

#[test]
fn e1_every_valid_dword_of_both_disparities_is_accepted_and_each_flip_is_not() {
    // at the limit: every primitive in both starting disparities, in a long stream, is clean
    let mut c = Checker::new(CheckCfg::default());
    c.tx(Dir::H2D, 0, Tx::Link(Speed::G3));
    let mut e = Enc { rd: false };
    let mut t = 100;
    for k in 0..40 {
        for p in Prim::ALL {
            if p == Prim::Align {
                continue;
            }
            let _ = k;
            c.sym(Dir::H2D, t, e.dword(p.dword()));
            t += 6667;
        }
    }
    assert!(c.violations.iter().all(|v| v.rule != Rule::CodeValid), "{:#?}", c.violations.iter().take(3).collect::<Vec<_>>());
    // a disparity error: the code of the other running disparity in the second Dword
    let mut c = Checker::new(CheckCfg::default());
    c.tx(Dir::H2D, 0, Tx::Link(Speed::G3));
    let mut e = Enc { rd: false };
    c.sym(Dir::H2D, 100, e.dword(Prim::Sync.dword()));
    let mut wrong = Enc { rd: !e.rd };
    let bad = wrong.dword(Prim::XRdy.dword());
    let mut good = e;
    let ok = good.dword(Prim::XRdy.dword());
    assert_ne!(bad, ok, "the two disparities encode X_RDYP differently");
    c.sym(Dir::H2D, 200, bad);
    assert_eq!(c.violations[0].rule, Rule::CodeValid);
    assert_eq!(c.violations[0].t, 200);
}

#[test]
fn e2_control_placement() {
    for (w, bad) in [
        (Dword { v: 0x0000_7C7C, k: 0b0011 }, true),
        (Dword { v: 0x7C00_007C, k: 0b1001 }, true),
        (Dword { v: 0x7C7C_7C7C, k: 0b1111 }, true),
        (Dword { v: 0x7C, k: 1 }, true),
        (Dword { v: 0x1234_567C, k: 1 }, true),
        (Prim::Sync.dword(), false),
        (Dword { v: 0x1234_5678, k: 0 }, false),
    ] {
        let mut c = Checker::new(CheckCfg::default());
        c.tx(Dir::H2D, 0, Tx::Link(Speed::G3));
        // a K28.3 in byte 1 needs the control table: encode it with the plain encoder (byte 1 = 7Ch is K28.3 only when k says so)
        c.dword(Dir::H2D, 100, w);
        let ids = c.ids();
        if bad {
            assert!(ids.contains(&"SATA-E2"), "{w:?}: {:#?}", c.violations);
            assert_eq!(c.violations[0].t, 100);
        } else {
            assert!(!ids.contains(&"SATA-E2"), "{w:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// E3, E4, E5, E6: CRC, frame length, ALIGNP
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn e3_frame_crc() {
    for x in [1u32, 0x8000_0000, 0xFFFF_FFFF] {
        let mut t = Tr::new();
        let start = t.now();
        send(&mut t, Dir::H2D, &reg_cmd(), &Fo { crc_xor: x, ..Default::default() });
        let (s, _) = frame(&reg_cmd(), &Fo::default());
        // the CRC Dword is the one before EOFP
        let slot = s.iter().position(|d| classify(*d) == Rx::Prim(Prim::Eof)).unwrap();
        assert_eq!(t.only(Rule::FrameCrc), start + slot as u64 * DW, "xor {x:08X}");
    }
    // a good frame is clean, the known frame of Table A.1 included
    let mut t = Tr::new();
    send(&mut t, Dir::H2D, &[0x0030_8027, 0xE123_4567, 0, 2, 0], &Fo::default());
    t.clean();
}

#[test]
fn e3_wrong_scrambling_breaks_the_crc() {
    // a sender that scrambles with a wrong seed: the receiver's CRC check sees different data
    let mut t = Tr::new();
    let (mut s, r) = frame(&reg_cmd(), &Fo::default());
    for w in s.iter_mut() {
        if let Rx::Data(v) = classify(*w) {
            *w = Dword::data(v ^ 0x0000_0100);
        }
    }
    let _ = r;
    t.h.extend(s);
    t.d.extend(frame(&reg_cmd(), &Fo { status: Some(Prim::RErr), ..Default::default() }).1);
    assert_eq!(t.ids(), vec!["SATA-E3"]);
}

fn vendor_fis(n: usize) -> Vec<u32> {
    let mut v = vec![0xC7u32];
    v.extend((1..n as u32).map(|i| i * 0x0101_0101));
    v
}

#[test]
fn e4_frame_length() {
    // 2 064 Dwords between SOFP and EOFP including the type Dword and the CRC
    for (n, bad) in [(2062usize, false), (2063, false), (2064, true), (2065, true)] {
        let mut t = Tr::new();
        send(&mut t, Dir::H2D, &vendor_fis(n), &Fo::default());
        if bad {
            let (s, _) = frame(&vendor_fis(n), &Fo::default());
            let eof = s.iter().position(|d| classify(*d) == Rx::Prim(Prim::Eof)).unwrap();
            let want = t.time_of(eof);
            assert_eq!(t.only(Rule::FrameLength), want, "{n}");
        } else {
            t.clean();
        }
    }
}

#[test]
fn e5_align_pairs() {
    for run in 1..=6usize {
        let mut t = Tr::new();
        t.auto_align = false;
        t.pad(3);
        let start = t.at(3);
        for _ in 0..run {
            t.h.push(p(Prim::Align));
            t.d.push(p(Prim::Align));
        }
        t.pad(3);
        if run % 2 == 1 {
            // the Dword after the run is where the run is judged
            assert_eq!(t.only(Rule::AlignPair), start + run as u64 * DW, "run {run}");
        } else {
            t.clean();
        }
    }
}

#[test]
fn e6_align_interval() {
    // 254 Dwords between pairs is the limit (256 including the pair), one more is not
    for (n, bad) in [(100usize, false), (253, false), (254, false), (255, true), (300, true)] {
        let mut c = Checker::new(CheckCfg::default());
        c.tx(Dir::H2D, 0, Tx::Link(Speed::G3));
        let mut t = 1000;
        for _ in 0..2 {
            c.dword(Dir::H2D, t, Prim::Align.dword());
            t += DW;
        }
        let first = t;
        for _ in 0..n {
            c.dword(Dir::H2D, t, Prim::Sync.dword());
            t += DW;
        }
        for _ in 0..2 {
            c.dword(Dir::H2D, t, Prim::Align.dword());
            t += DW;
        }
        for _ in 0..3 {
            c.dword(Dir::H2D, t, Prim::Sync.dword());
            t += DW;
        }
        if bad {
            assert_eq!(c.ids(), vec!["SATA-E6"], "n {n}: {:#?}", c.violations);
            assert_eq!(c.violations[0].t, first + 254 * DW, "n {n}");
        } else {
            assert!(c.violations.is_empty(), "n {n}: {:#?}", c.violations);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// E7, E8, E9: CONTP
// ---------------------------------------------------------------------------------------------------------------------------------

fn cont_after(prim: Prim, copies: usize) -> Tr {
    let mut t = Tr::new();
    let mut cs = Scrambler::default();
    for _ in 0..copies {
        t.h.push(p(prim));
        t.d.push(sync());
    }
    t.h.push(p(Prim::Cont));
    t.d.push(sync());
    t.h.extend([Dword::data(cs.next_dword()), Dword::data(cs.next_dword())]);
    t.d.extend([sync(); 2]);
    t.h.push(sync());
    t.d.push(sync());
    t
}

#[test]
fn e7_cont_needs_two_copies() {
    for (n, bad) in [(1usize, true), (2, false), (3, false)] {
        let mut t = cont_after(Prim::XRdy, n);
        if bad {
            let want = t.at(n);
            assert_eq!(t.only(Rule::ContRepeat), want, "{n}");
        } else {
            t.clean();
        }
    }
}

#[test]
fn e8_cont_follows_listed_primitives_only() {
    // the eleven primitives of 9.4.7.1: no E8 (other rules may speak about a stray R_IPP and the like)
    for q in [Prim::Hold, Prim::HoldA, Prim::PmReqP, Prim::PmReqS, Prim::RErr, Prim::RIp, Prim::ROk, Prim::RRdy, Prim::Sync, Prim::Wtrm, Prim::XRdy] {
        let mut t = cont_after(q, 3);
        t.flush();
        assert!(t.c.ids().iter().all(|i| *i != "SATA-E8" && *i != "SATA-E7" && *i != "SATA-E9"), "{q:?}: {:#?}", t.c.violations);
    }
    // all others: E8, once, and not E7 / E9 for the same CONTP
    for q in [Prim::Sof, Prim::Eof, Prim::Dmat, Prim::PmAck, Prim::PmNak] {
        let mut t = cont_after(q, 3);
        t.flush();
        let n = t.c.violations.iter().filter(|v| v.rule == Rule::ContPrimitive).count();
        assert_eq!(n, 1, "{q:?}: {:#?}", t.c.violations);
        assert!(t.c.violations.iter().all(|v| v.rule != Rule::ContRepeat && v.rule != Rule::ContStartup), "{q:?}");
    }
    // CONTP after data
    let mut t = Tr::new();
    t.h.push(Dword::data(0x1234_5678));
    t.d.push(sync());
    t.h.push(p(Prim::Cont));
    t.d.push(sync());
    t.flush();
    assert!(t.c.violations.iter().any(|v| v.rule == Rule::ContPrimitive));
}

#[test]
fn e9_cont_startup() {
    // a link that has just come up: CONTP is not allowed until 10 non-ALIGNP primitives went by
    for (n, bad) in [(3usize, true), (8, true), (9, true), (10, false), (11, false)] {
        let mut c = Checker::new(CheckCfg::default());
        c.tx(Dir::H2D, 0, Tx::Link(Speed::G3));
        let mut t = 100;
        for _ in 0..n {
            c.dword(Dir::H2D, t, Prim::Sync.dword());
            t += DW;
        }
        c.dword(Dir::H2D, t, Prim::Cont.dword());
        let ids = c.ids();
        if bad {
            assert_eq!(ids, vec!["SATA-E9"], "{n}: {:#?}", c.violations);
            assert_eq!(c.violations[0].t, t);
        } else {
            assert!(ids.is_empty(), "{n}: {:#?}", c.violations);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// L1 - L10
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn l1_sof_needs_rrdy() {
    let mut t = Tr::new();
    let start = t.now();
    send(&mut t, Dir::H2D, &reg_cmd(), &Fo { rrdy: false, ..Default::default() });
    assert_eq!(t.only(Rule::SofAfterRdy), start + 3 * DW);
    // at the limit: R_RDYP arrives in the very slot before SOFP
    let mut t = Tr::new();
    let (mut s, mut r) = frame(&reg_cmd(), &Fo { rrdy: false, ..Default::default() });
    r[2] = p(Prim::RRdy);
    t.h.append(&mut s);
    t.d.append(&mut r);
    t.clean();
}

#[test]
fn l2_xrdy_first() {
    let mut t = Tr::new();
    let start = t.now();
    send(&mut t, Dir::H2D, &reg_cmd(), &Fo { xrdy: false, ..Default::default() });
    assert_eq!(t.only(Rule::XrdyFirst), start + 3 * DW);
}

#[test]
fn l3_data_in_frame() {
    // a data Dword in idle
    let mut t = Tr::new();
    t.pad(2);
    let at = t.at(2);
    t.h.push(Dword::data(0xDEAD_BEEF));
    t.d.push(sync());
    t.pad(2);
    assert_eq!(t.only(Rule::DataInFrame), at);
    // one more Dword after the frame's EOFP
    let mut t = Tr::new();
    let start = t.now();
    let (mut s, mut r) = frame(&reg_cmd(), &Fo::default());
    let eof = s.iter().position(|d| classify(*d) == Rx::Prim(Prim::Eof)).unwrap();
    s.insert(eof + 1, Dword::data(0x1111_1111));
    r.insert(eof + 1, p(Prim::RIp));
    t.h.extend(s);
    t.d.extend(r);
    let v = t.finish();
    assert!(v.iter().any(|x| *x == ("SATA-L3", start + (eof as u64 + 1) * DW)), "{v:?}");
}

/// Insert a HOLDP burst from the receiver at slot `a` and the sender's HOLDAP `delay` slots later (the streams grow by `n` slots there).
fn hold_exchange(at_data: usize, n: usize, delay: usize) -> (Vec<Dword>, Vec<Dword>) {
    let (mut s, mut r) = frame(&vendor_fis(40), &Fo::default());
    let a = 4 + at_data; // first data slot is 4
    assert_eq!(n, 1);
    r[a] = p(Prim::Hold);
    for k in 0..n {
        s.insert(a + delay + k, p(Prim::HoldA));
        r.insert(a + delay + k, p(Prim::RIp));
    }
    (s, r)
}

#[test]
fn l4_holda_latency() {
    for (speed, lat) in [(Speed::G3, 24usize), (Speed::G2, 20), (Speed::G1, 20)] {
        for (delay, bad) in [(1usize, false), (lat - 1, false), (lat, false), (lat + 1, true)] {
            let mut t = Tr::at_speed(CheckCfg::default(), speed);
            let (s, r) = hold_exchange(10, 1, delay);
            let hold_slot = 4 + 10;
            let at = t.at(hold_slot);
            t.h.extend(s);
            t.d.extend(r);
            // the receiver is D2H: the frame goes H2D; the receiver's HOLDP is on the D2H stream
            let v = t.finish();
            let l4: Vec<_> = v.iter().filter(|x| x.0 == "SATA-L4").collect();
            if bad {
                assert_eq!(l4.len(), 1, "{speed:?} delay {delay}: {:#?}", t.c.violations);
                assert_eq!(l4[0].1, at, "reported at the HOLDP");
            } else {
                assert!(l4.is_empty(), "{speed:?} delay {delay}: {:#?}", t.c.violations);
            }
            // the HOLDP does not break anything else
            assert!(v.iter().all(|x| x.0 == "SATA-L4"), "{v:?}");
        }
    }
}

#[test]
fn l5_frame_shape() {
    // a frame needs the FIS type and the CRC
    let mut t = Tr::new();
    let start = t.now();
    send(&mut t, Dir::H2D, &[], &Fo { no_crc: true, ..Default::default() });
    let v = t.finish();
    assert!(v.contains(&("SATA-L5", start + 4 * DW)), "{v:?}");
    let mut t = Tr::new();
    send(&mut t, Dir::H2D, &[0x39], &Fo { no_crc: true, ..Default::default() });
    assert!(t.ids().contains(&"SATA-L5"));
    // the shortest legal frame: a DMA Activate FIS and its CRC
    let mut t = Tr::new();
    send(&mut t, Dir::D2H, &fis(Fis::DmaActivate { pm: 0 }), &Fo::default());
    assert!(!t.ids().contains(&"SATA-L5"));
    // EOFP outside a frame
    let mut t = Tr::new();
    t.h.push(p(Prim::Eof));
    t.d.push(sync());
    assert!(t.ids().contains(&"SATA-L5"));
}

#[test]
fn l6_wtrm_after_eof() {
    // WTRMP in idle
    let mut t = Tr::new();
    t.pad(2);
    let at = t.at(2);
    t.h.push(p(Prim::Wtrm));
    t.d.push(sync());
    t.pad(2);
    assert_eq!(t.only(Rule::WtrmAfterEof), at);
    // SYNCP right after EOFP although no status arrived and the receiver did not escape
    let mut t = Tr::new();
    let (mut s, r) = frame(&reg_cmd(), &Fo::default());
    let eof = s.iter().position(|d| classify(*d) == Rx::Prim(Prim::Eof)).unwrap();
    s.truncate(eof + 1);
    s.push(sync());
    let start = t.now();
    t.h.extend(s);
    t.d.extend(r);
    t.d.truncate(eof + 3);
    t.level();
    let v = t.finish();
    assert!(v.contains(&("SATA-L6", start + (eof as u64 + 1) * DW)), "{v:?}");
}

#[test]
fn l7_status_matches_crc() {
    for (st, crc_xor, bad) in [(Prim::ROk, 0u32, false), (Prim::RErr, 0, false), (Prim::RErr, 1, false), (Prim::ROk, 1, true)] {
        let mut t = Tr::with(CheckCfg { inject_crc: true, ..Default::default() });
        let start = t.now();
        send(&mut t, Dir::H2D, &reg_cmd(), &Fo { crc_xor, status: Some(st), ..Default::default() });
        if bad {
            let (_, r) = frame(&reg_cmd(), &Fo { crc_xor, status: Some(st), ..Default::default() });
            let k = r.iter().position(|d| classify(*d) == Rx::Prim(Prim::ROk)).unwrap();
            assert_eq!(t.only(Rule::StatusMatchesCrc), start + k as u64 * DW);
        } else {
            t.clean();
        }
    }
}

#[test]
fn l8_sync_after_status() {
    // the sender keeps WTRMP after R_OKP for more than the grace
    for (post, bad) in [(0usize, false), (4, false), (7, false), (9, true), (14, true)] {
        let mut t = Tr::new();
        send(&mut t, Dir::H2D, &reg_cmd(), &Fo { post: Some((Prim::Wtrm, post)), ..Default::default() });
        let ids = t.ids();
        assert_eq!(ids.contains(&"SATA-L8"), bad, "post {post}: {:#?}", t.c.violations);
        assert!(ids.iter().all(|i| *i == "SATA-L8"), "post {post}: {ids:?}");
    }
}

#[test]
fn l9_sync_escape() {
    // the receiver sends SYNCP in the middle of the frame: the sender ends the frame with SYNCP within the grace (defined here: 8 Dwords)
    for (late, bad) in [(1usize, false), (6, false), (12, true)] {
        let mut t = Tr::new();
        let (mut s, mut r) = frame(&vendor_fis(60), &Fo::default());
        // the receiver's SYNCP at slot 20; the sender goes on with data for `late` more slots and then sends SYNCP
        let a = 20;
        for x in r.iter_mut().skip(a) {
            *x = sync();
        }
        let end = a + late;
        s.truncate(end);
        s.push(sync());
        s.resize(r.len(), sync());
        t.h.extend(s);
        t.d.extend(r);
        let ids = t.ids();
        assert_eq!(ids.contains(&"SATA-L9"), bad, "late {late}: {:#?}", t.c.violations);
    }
}

#[test]
fn l10_receiver_primitives_need_a_frame() {
    for q in [Prim::RIp, Prim::ROk, Prim::RErr, Prim::HoldA] {
        let mut t = Tr::new();
        t.pad(12);
        let at = t.at(12);
        t.h.push(sync());
        t.d.push(p(q));
        t.pad(4);
        assert_eq!(t.only(Rule::IdleSync), at, "{q:?}");
    }
    // R_RDYP and SYNCP are fine in idle, R_IPP is fine in the frame of the other end
    let mut t = Tr::new();
    send(&mut t, Dir::D2H, &fis(Fis::DmaActivate { pm: 0 }), &Fo::default());
    t.clean();
}

#[test]
fn l4_holda_latency_is_ps_exact() {
    // the HOLDP of the receiver at t0, the HOLDAP of the sender `d` ps later: 24 Dword times at Gen3 (24 x 6 667 ps = 160 008 ps) is fine, one ps more is not
    for (speed, lat) in [(Speed::G3, 24u64), (Speed::G2, 20), (Speed::G1, 20)] {
        let limit = lat * speed.dword_ps();
        for (d, bad) in [(limit - 1, false), (limit, false), (limit + 1, true)] {
            let mut c = Checker::new(CheckCfg::default());
            c.tx(Dir::H2D, 0, Tx::Link(speed));
            c.tx(Dir::D2H, 0, Tx::Link(speed));
            let dw = speed.dword_ps();
            let mut t = 1000;
            for _ in 0..20 {
                c.dword(Dir::H2D, t, Prim::Sync.dword());
                c.dword(Dir::D2H, t, Prim::Sync.dword());
                t += dw;
            }
            // X_RDYP, R_RDYP, SOFP, data
            c.dword(Dir::H2D, t, Prim::XRdy.dword());
            c.dword(Dir::D2H, t, Prim::Sync.dword());
            t += dw;
            c.dword(Dir::H2D, t, Prim::XRdy.dword());
            c.dword(Dir::D2H, t, Prim::RRdy.dword());
            t += dw;
            c.dword(Dir::H2D, t, Prim::Sof.dword());
            c.dword(Dir::D2H, t, Prim::RRdy.dword());
            t += dw;
            let t0 = t;
            c.dword(Dir::H2D, t, Dword::data(1));
            c.dword(Dir::D2H, t, Prim::Hold.dword());
            // data every Dword time, the HOLDAP at t0 + d
            let mut k = 1;
            loop {
                let tk = t0 + k * dw;
                if tk > t0 + d {
                    break;
                }
                if tk == t0 + d {
                    break;
                }
                c.dword(Dir::H2D, tk, Dword::data(1));
                c.dword(Dir::D2H, tk, Prim::RIp.dword());
                k += 1;
            }
            c.dword(Dir::H2D, t0 + d, Prim::HoldA.dword());
            c.dword(Dir::D2H, t0 + d, Prim::RIp.dword());
            let ids: Vec<_> = c.ids().into_iter().filter(|i| *i == "SATA-L4").collect();
            assert_eq!(!ids.is_empty(), bad, "{speed:?} d {d}: {:#?}", c.violations);
            if bad {
                assert_eq!(c.violations.iter().find(|v| v.rule == Rule::HoldaLatency).unwrap().t, t0);
            }
        }
    }
}

/// Regression (sata3, item 8): the `no_holda` defect of the Link layer ("HOLDP is never answered", SATA-L4 only) must not substitute SYNCP for the missing
/// HOLDAP. A SYNCP in the middle of a frame is the escape of 9.6.3 LT4:5 that ends the frame, so the sender's data after the release of the HOLDP was a
/// second defect (SATA-L3 at sweep seed 5 of the HoldNotAnswered fault). The sender that ignores the HOLDP goes on with the frame's data; the receiver that
/// ignores one goes on with R_IPP.
#[test]
fn the_unanswered_holdp_defect_never_leaves_the_frame() {
    use sata::link::{Link, LinkCfg};
    let mut host_cfg = LinkCfg::new(true);
    host_cfg.rx_stall = 90;
    let mut dev_cfg = LinkCfg::new(false);
    dev_cfg.f.no_holda = true;
    let (mut h, mut d) = (Link::new(host_cfg), Link::new(dev_cfg));
    let (mut hw, mut dw) = (Prim::Align.dword(), Prim::Align.dword());
    fn step(h: &mut Link, d: &mut Link, hw: &mut Dword, dw: &mut Dword) -> Dword {
        let (nh, nd) = (h.step(*dw, true), d.step(*hw, true));
        (*hw, *dw) = (nh, nd);
        nd
    }
    for _ in 0..200 {
        step(&mut h, &mut d, &mut hw, &mut dw);
    }
    assert!(d.send_frame((0..300u32).map(|i| i.wrapping_mul(0x9E37_79B1)).collect()));
    let (mut in_frame, mut data_in_frame, mut holds_seen, mut sync_in_frame, mut sofs) = (false, 0, 0, 0, 0);
    for _ in 0..2000 {
        let o = step(&mut h, &mut d, &mut hw, &mut dw);
        // the HOLDP of the receiver (host) is the Dword the host drives
        if classify(hw) == Rx::Prim(Prim::Hold) {
            holds_seen += 1;
        }
        match classify(o) {
            Rx::Prim(Prim::Sof) => {
                in_frame = true;
                sofs += 1;
            }
            Rx::Prim(Prim::Eof) => in_frame = false,
            Rx::Prim(Prim::Sync) if in_frame => sync_in_frame += 1,
            Rx::Data(_) if in_frame => data_in_frame += 1,
            Rx::Data(_) => panic!("data outside the frame"),
            _ => {}
        }
    }
    assert_eq!(sofs, 1, "one frame");
    assert!(holds_seen > 5, "the receiver holds ({holds_seen})");
    assert_eq!(sync_in_frame, 0, "the sender that ignores HOLDP must not escape with SYNCP");
    assert!(data_in_frame >= 300, "the whole frame is sent ({data_in_frame})");
}
