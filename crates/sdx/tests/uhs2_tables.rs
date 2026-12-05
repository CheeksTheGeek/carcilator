// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rules built on the tables of the UHS-II Addendum (Table 6-1, 6-6, 6-20, Figure 5-15): PLEN and category of the native commands, RO register
//! writes, DEVICE_INIT per link state. Every limit one unit either side; the checker is fed frames on the two lanes directly.

use periph::Ps;
use sdx::uhs2::*;
use sdx::uhs2_chk::UhsChecker;
use sdx::uhs2_tab::{CMD_BASE, Dlsm};

struct Bench {
    ck: UhsChecker,
    t: Ps,
}

impl Bench {
    fn new() -> Bench {
        Bench { ck: UhsChecker::new(), t: 0 }
    }
    fn host(&mut self, v: &[Sym]) {
        for &s in v {
            self.ck.slot(self.t, s, Sym::EIDL);
            self.t += SYM_PS;
        }
    }
    fn dev(&mut self, v: &[Sym]) {
        for &s in v {
            self.ck.slot(self.t, Sym::EIDL, s);
            self.t += SYM_PS;
        }
    }
    fn host_frame(&mut self, b: &[u8]) {
        self.host(&frame(b, false));
        self.host(&[Sym::LIDL, Sym::LIDL]);
    }
    fn dev_frame(&mut self, b: &[u8]) {
        self.dev(&frame(b, false));
        self.dev(&[Sym::LIDL, Sym::LIDL]);
    }
    /// Wake the link: the host's STB.L, the device's LIDL: the checker's data link state machine leaves Dormant.
    fn wake(&mut self) {
        self.host(&[Sym::STBL]);
        self.dev(&[Sym::LIDL]);
    }
    fn ids(&self) -> Vec<&'static str> {
        self.ck.ids()
    }
    fn has(&self, id: &str) -> bool {
        self.ck.ids().contains(&id)
    }
}

#[test]
fn native_command_plen_follows_table_6_20() {
    // (IOADR offset, the right PLEN)
    for (off, plen) in [(0u16, 0u8), (1, 1), (2, 1), (3, 1), (4, 0)] {
        for p in 0..=3u8 {
            let mut b = Bench::new();
            let n = [0usize, 4, 8, 16][p as usize];
            // TRANS_ABORT is P2P, the others broadcast: keep the category rule quiet
            let did = if off == 4 { 1 } else { 0 };
            b.host_frame(&ccmd(did, 0, true, p, CMD_BASE + off, &vec![0; n]));
            assert_eq!(b.has("SDX-L14"), p != plen, "offset {off} PLEN {p}: {:?}", b.ck.v);
        }
    }
    // a read of a native command address is not a command (no rule), and an address outside Table 6-20 has no row
    let mut b = Bench::new();
    b.host_frame(&ccmd(1, 0, true, 2, CMD_BASE + 5, &[0; 8]));
    assert!(!b.has("SDX-L14"));
}

#[test]
fn native_command_category_follows_table_6_20() {
    // (offset, broadcast allowed, P2P allowed)
    for (off, bc, p2p) in [(0u16, true, true), (1, true, true), (2, true, false), (3, true, false), (4, false, true)] {
        for bcast in [true, false] {
            let mut b = Bench::new();
            let plen = [0u8, 1, 1, 1, 0][off as usize];
            let n = [0usize, 4][plen as usize];
            let (did, sid) = if bcast { (0, 0) } else { (1, 0) };
            b.host_frame(&ccmd(did, sid, true, plen, CMD_BASE + off, &vec![0; n]));
            let ok = if bcast { bc } else { p2p };
            assert_eq!(b.has("SDX-L15"), !ok, "offset {off} broadcast {bcast}: {:?}", b.ck.v);
        }
    }
}

#[test]
fn a_write_to_a_capabilities_register_is_acknowledged_and_changes_nothing() {
    for (nack, bad) in [(false, false), (true, true)] {
        let mut b = Bench::new();
        let c = ccmd(1, 0, true, 2, 0x000, &[0xff; 8]);
        b.host_frame(&c);
        b.dev_frame(&if nack { nack_frame(15) } else { res(0, 15, &c, &[]) });
        assert_eq!(b.has("SDX-L16"), bad, "nack {nack}: {:?}", b.ck.v);
    }
    // a read before and after the write: the same payload is clean, one differing byte is not
    for (second, bad) in [(CAPS.to_vec(), false), ({ let mut v = CAPS.to_vec(); v[7] ^= 1; v }, true)] {
        let mut b = Bench::new();
        let rd = ccmd(1, 0, false, 2, 0x000, &[]);
        for p in [CAPS.to_vec(), second] {
            b.host_frame(&rd);
            b.dev_frame(&res(0, 15, &rd, &p));
        }
        assert_eq!(b.has("SDX-L16"), bad, "{:?}", b.ck.v);
    }
}

fn nack_frame(sid: u8) -> Vec<u8> {
    nack(0, sid, 3)
}

#[test]
fn device_init_is_acknowledged_in_config_and_refused_in_active() {
    // state Config (after the wakeup): RES is right, a NACK is not
    for (nack_it, bad) in [(false, false), (true, true)] {
        let mut b = Bench::new();
        b.wake();
        assert_eq!(b.ck.dlsm, Dlsm::Config);
        let c = ccmd(0, 0, true, 1, CMD_DEVICE_INIT, &[0; 4]);
        b.host_frame(&c);
        b.dev_frame(&if nack_it { nack_frame(15) } else { res(0, 15, &c, &[]) });
        assert_eq!(b.has("SDX-L17"), bad, "Config, nack {nack_it}: {:?}", b.ck.v);
    }
    // Config Completion acknowledged: Active; now a RES is wrong and a NACK is right
    for (nack_it, bad) in [(true, false), (false, true)] {
        let mut b = Bench::new();
        b.wake();
        let cc = ccmd(1, 0, true, 2, 0x008, &[0, 0, 0, 0, 0x80, 0, 0, 0]);
        b.host_frame(&cc);
        b.dev_frame(&res(0, 15, &cc, &[]));
        assert_eq!(b.ck.dlsm, Dlsm::Active);
        let c = ccmd(0, 0, true, 1, CMD_DEVICE_INIT, &[0; 4]);
        b.host_frame(&c);
        b.dev_frame(&if nack_it { nack_frame(15) } else { res(0, 15, &c, &[]) });
        assert_eq!(b.has("SDX-L17"), bad, "Active, nack {nack_it}: {:?}", b.ck.v);
    }
    // bit 63 clear: the state stays Config
    let mut b = Bench::new();
    b.wake();
    let cc = ccmd(1, 0, true, 2, 0x008, &[0, 0, 0, 0, 0x7f, 0xff, 0xff, 0xff]);
    b.host_frame(&cc);
    b.dev_frame(&res(0, 15, &cc, &[]));
    assert_eq!(b.ck.dlsm, Dlsm::Config);
}

#[test]
fn go_dormant_returns_the_link_to_dormant() {
    let mut b = Bench::new();
    b.wake();
    let c = ccmd(1, 0, true, 1, CMD_BASE + 1, &[0; 4]);
    b.host_frame(&c);
    b.dev_frame(&res(0, 15, &c, &[]));
    assert_eq!(b.ck.dlsm, Dlsm::Dormant);
}
