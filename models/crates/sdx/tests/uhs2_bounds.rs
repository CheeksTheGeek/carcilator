// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The limits of the UHS-II link rules exactly at and one picosecond (one symbol slot, one bit) beyond.

use periph::Ps;
use sdx::uhs2::*;
use sdx::uhs2_chk::UhsChecker;

const POWER_UP_EIDL: Ps = 100_000_000_000 + 200_000_000;
const EIDL: Ps = 200_000_000;

fn host_lane(ck: &mut UhsChecker, t: Ps, s: Sym) {
    ck.slot(t, s, Sym::EIDL);
}

#[test]
fn eidl_length_before_the_wakeup() {
    // power up: EIDL from time 0 for at least 100 ms + 200 us
    for (extra, bad) in [(0, false), (-1i64, true)] {
        let mut ck = UhsChecker::new();
        host_lane(&mut ck, 0, Sym::EIDL);
        host_lane(&mut ck, (POWER_UP_EIDL as i64 + extra) as Ps, Sym::STBL);
        assert_eq!(ck.ids() == vec!["SDX-L12"], bad, "power up extra={extra}: {:?}", ck.ids());
    }
    // later wakeups: 200 us
    for (extra, bad) in [(0, false), (-1i64, true)] {
        let mut ck = UhsChecker::new();
        host_lane(&mut ck, 0, Sym::EIDL);
        host_lane(&mut ck, POWER_UP_EIDL, Sym::STBL);
        host_lane(&mut ck, POWER_UP_EIDL + SYM_PS, Sym::LIDL);
        let t = POWER_UP_EIDL + 1_000_000_000;
        host_lane(&mut ck, t, Sym::EIDL);
        host_lane(&mut ck, (t as i64 + EIDL as i64 + extra) as Ps, Sym::STBL);
        assert_eq!(ck.ids() == vec!["SDX-L12"], bad, "wake extra={extra}: {:?}", ck.ids());
    }
}

fn send(ck: &mut UhsChecker, t: &mut Ps, v: &[Sym]) {
    for &s in v {
        ck.slot(*t, Sym::EIDL, s);
        *t += SYM_PS;
    }
}

#[test]
fn msg_duplicate_follows_without_a_gap() {
    for (gap, bad) in [(0u32, false), (1, true)] {
        let mut ck = UhsChecker::new();
        let m = frame(&msg(0, 15, 0, IDX_STAT, 0), false);
        let mut t = 0;
        send(&mut ck, &mut t, &m);
        for _ in 0..gap {
            send(&mut ck, &mut t, &[Sym::LIDL]);
        }
        send(&mut ck, &mut t, &m);
        send(&mut ck, &mut t, &[Sym::LIDL, Sym::LIDL]);
        assert_eq!(ck.ids().contains(&"SDX-L4"), bad, "gap={gap}: {:?}", ck.ids());
    }
}

#[test]
fn packet_field_limits() {
    type Case = (&'static str, Vec<u8>, bool);
    let cases: Vec<Case> = vec![
        // CCMD: PLEN 2 with 8 bytes of payload is right, 7 or 9 is not; a read has no payload; the reserved bit
        ("SDX-L5", ccmd(1, 0, true, 2, 0x008, &[0; 8]), false),
        ("SDX-L5", ccmd(1, 0, true, 2, 0x008, &[0; 7]), true),
        ("SDX-L5", ccmd(1, 0, true, 2, 0x008, &[0; 9]), true),
        ("SDX-L5", ccmd(1, 0, true, 3, 0x008, &[0; 16]), false),
        ("SDX-L5", ccmd(1, 0, false, 2, 0x000, &[]), false),
        ("SDX-L5", ccmd(1, 0, false, 2, 0x000, &[0; 4]), true),
        ("SDX-L5", {
            let mut v = ccmd(1, 0, false, 0, 0x000, &[]);
            v[2] |= 0x40;
            v
        }, true),
        // MSG: CTG, IDX, reserved bits of the index byte and the code byte
        ("SDX-L3", msg(1, 0, 0, IDX_FCRDY, 0), false),
        ("SDX-L3", msg(1, 0, 0, 3, 0), true),
        ("SDX-L3", msg(1, 0, 1, IDX_FCRDY, 0), true),
        ("SDX-L3", msg(1, 0, 0, IDX_FCRDY, 0x80), false),
        ("SDX-L3", msg(1, 0, 0, IDX_FCRDY, 0x01), true),
        ("SDX-L3", msg(1, 0, 0, IDX_STAT, 0x81), false),
        ("SDX-L3", msg(1, 0, 0, IDX_STAT, 0x02), true),
        ("SDX-L3", {
            let mut v = msg(1, 0, 0, IDX_STAT, 0);
            v[2] |= 0x10;
            v
        }, true),
        // header: reserved bit, packet types
        ("SDX-L1", ccmd(1, 0, false, 0, 0, &[]), false),
        ("SDX-L1", {
            let mut v = ccmd(1, 0, false, 0, 0, &[]);
            v[1] |= 8;
            v
        }, true),
        ("SDX-L1", {
            let mut v = ccmd(1, 0, false, 0, 0, &[]);
            v[0] = (v[0] & !0x70) | 7 << 4;
            v
        }, false),
        ("SDX-L1", {
            let mut v = ccmd(1, 0, false, 0, 0, &[]);
            v[0] = (v[0] & !0x70) | 5 << 4;
            v
        }, true),
    ];
    for (rule, bytes, bad) in cases {
        let mut ck = UhsChecker::new();
        let mut t = 0;
        send(&mut ck, &mut t, &frame(&bytes, false));
        // a MSG alone also trips the duplicate rule, a type 7 CCMD the MSG format: look only at the rule under test
        assert_eq!(ck.ids().contains(&rule), bad, "{rule} {bytes:02x?}: {:?}", ck.v);
    }
}

#[test]
fn nack_and_res_limits() {
    for (ecode, bad) in [(0u8, true), (1, false), (2, false), (3, false), (4, true)] {
        let mut ck = UhsChecker::new();
        let mut t = 0;
        send(&mut ck, &mut t, &frame(&nack(0, 15, ecode), false));
        assert_eq!(ck.ids().contains(&"SDX-L7"), bad, "ecode={ecode}");
    }
    // a RES to a read CCMD with the right payload length, the wrong one
    for (n, bad) in [(8usize, false), (4, true), (0, true)] {
        let mut ck = UhsChecker::new();
        let mut t = 0;
        let c = ccmd(1, 0, false, 2, 0, &[]);
        ck.slot(0, Sym::SOP, Sym::EIDL);
        for (i, b) in c.iter().chain(crc16(&c).to_be_bytes().iter()).enumerate() {
            ck.slot(SYM_PS * (i as u64 + 1), Sym::data(*b), Sym::EIDL);
        }
        let e = SYM_PS * (c.len() as u64 + 3);
        ck.slot(e, Sym::EOP, Sym::EIDL);
        t += e + SYM_PS;
        let mut ckd = ck;
        let r = res(0, 15, &c, &vec![0; n]);
        for (i, s) in frame(&r, false).into_iter().enumerate() {
            ckd.slot(t + SYM_PS * i as u64, Sym::EIDL, s);
        }
        assert_eq!(ckd.ids().contains(&"SDX-L6"), bad, "payload {n}: {:?}", ckd.v);
    }
}
