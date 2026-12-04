// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The limits of the SDIO rules exactly at and one picosecond (one bit, one edge) beyond: synthetic decoded events with exact timestamps.

use sdx::cis;
use sdx::dec::{Dir, Ev};
use sdx::sdio_chk::SdioChecker;
use sdx::wire::{Ps, RespKind};

const MS: Ps = 1_000_000_000;
const S: Ps = 1_000 * MS;

struct B {
    ck: SdioChecker,
    t: Ps,
}

impl B {
    fn new() -> B {
        B { ck: SdioChecker::new(), t: 1_000_000 }
    }
    fn cmd(&mut self, idx: u8, arg: u32) {
        self.t += 200_000;
        self.ck.on(Ev::Cmd { t: self.t, idx, arg, app: false, tx_ok: true, end_ok: true, crc_ok: true });
    }
    fn resp(&mut self, kind: RespKind, arg: u32) -> (Ps, Ps) {
        let (t0, t1) = (self.t + 80_000, self.t + 1_960_000);
        self.t = t1;
        self.ck.on(Ev::Resp { t0, t1, kind, idx: 0, arg, r2: 0, tx_ok: true, end_ok: true, crc_ok: true, gap: 2 });
        (t0, t1)
    }
    /// CMD52 with the R5 flags / data given.
    fn c52(&mut self, write: bool, f: u8, addr: u32, data: u8, resp_data: u8) -> (Ps, Ps) {
        self.cmd(52, u32::from(write) << 31 | u32::from(f) << 28 | addr << 9 | u32::from(if write { data } else { 0 }));
        self.resp(RespKind::R5, 0x1000 | u32::from(resp_data))
    }
    fn rd(&mut self, addr: u32, v: u8) -> (Ps, Ps) {
        self.c52(false, 0, addr, 0, v)
    }
}

fn ids(b: &B) -> Vec<&'static str> {
    b.ck.ids()
}

/// Feed the function 1 CIS (pointer 1100h) so that the checker knows TPLFE_ENABLE_TIMEOUT_VAL = `timeout`.
fn learn_timeout(b: &mut B, timeout: u16) {
    for (i, v) in [0x00u8, 0x11, 0x00].into_iter().enumerate() {
        b.rd(0x109 + i as u32, v);
    }
    for (i, v) in cis::func_cis(1, 512, timeout).into_iter().enumerate() {
        b.rd(0x1100 + i as u32, v);
    }
    assert!(ids(b).is_empty(), "{:?}", b.ck.v);
}

#[test]
fn ior_is_set_within_the_enable_timeout() {
    for (extra, bad) in [(0, false), (1, true)] {
        let mut b = B::new();
        learn_timeout(&mut b, 100);
        let (_, tw) = b.c52(true, 0, 0x02, 0x02, 0x02);
        // the read of IOR whose response starts `1 s + extra` after the end of the write response
        b.cmd(52, 0x03 << 9);
        b.t = tw + S + extra - 80_000;
        let (t0, _) = b.resp(RespKind::R5, 0x1000);
        assert_eq!(t0, tw + S + extra);
        assert_eq!(ids(&b) == vec!["SDX-S4"], bad, "extra={extra}: {:?}", ids(&b));
    }
}

#[test]
fn register_access_time_is_one_second() {
    for (extra, bad) in [(0, false), (1, true)] {
        // read: from the end of the command to the start of the data
        let mut b = B::new();
        b.cmd(53, 0x1000 << 9 | 4);
        let tc = b.t;
        b.resp(RespKind::R5, 0x1000);
        b.ck.on(Ev::Block { t0: tc + S + extra, t1: tc + S + extra + 10_000_000, dir: Dir::Rd, data: vec![0; 4], crc_ok: true, se_ok: true, gap: 2 });
        assert_eq!(ids(&b) == vec!["SDX-S8"], bad, "read extra={extra}: {:?}", ids(&b));
        // write: the busy period
        let mut b = B::new();
        b.cmd(53, 1 << 31 | 0x1000 << 9 | 4);
        b.resp(RespKind::R5, 0x1000);
        b.ck.on(Ev::BusyStart { t: 50_000_000 });
        b.ck.on(Ev::Busy { t0: 50_000_000, t1: 50_000_000 + S + extra });
        assert_eq!(ids(&b) == vec!["SDX-S8"], bad, "write extra={extra}: {:?}", ids(&b));
    }
}

#[test]
fn interrupt_clear_is_16_edges() {
    for (extra, bad) in [(0u64, false), (1, true)] {
        let mut b = B::new();
        b.c52(true, 0, 0x04, 0x03, 0x03);
        b.ck.on(Ev::Irq { t: b.t + 1000, low: true });
        b.rd(0x05, 0x00);
        let e = b.ck.dec.edges;
        b.ck.dec.edges = e + 16 + extra;
        b.ck.tick(b.t + 5000);
        assert_eq!(ids(&b) == vec!["SDX-S7"], bad, "extra={extra}: {:?}", ids(&b));
    }
}

#[test]
fn interrupt_enable_and_hold() {
    // signalled with IENM and IEN1 set: fine; with only IENM: S5
    for (ien, bad) in [(0x03u8, false), (0x01, true), (0x02, true), (0x00, true)] {
        let mut b = B::new();
        b.c52(true, 0, 0x04, ien, ien);
        b.ck.on(Ev::Irq { t: b.t + 1000, low: true });
        assert_eq!(ids(&b) == vec!["SDX-S5"], bad, "ien={ien:#x}: {:?}", ids(&b));
    }
    // released with a function access in between: fine; without: S6
    for (access, bad) in [(true, false), (false, true)] {
        let mut b = B::new();
        b.c52(true, 0, 0x04, 0x03, 0x03);
        b.ck.on(Ev::Irq { t: b.t + 1000, low: true });
        if access {
            b.c52(true, 1, 0x01, 1, 1);
        }
        b.ck.on(Ev::Irq { t: b.t + 5000, low: false });
        assert_eq!(ids(&b) == vec!["SDX-S6"], bad, "access={access}: {:?}", ids(&b));
    }
}

#[test]
fn argument_and_response_field_limits() {
    type Case = (&'static str, Box<dyn Fn(&mut B)>, bool);
    let mut cases: Vec<Case> = Vec::new();
    // CMD5: stuff bits 31:25; the S18R bit 24 is not stuff
    cases.push(("SDX-S13", Box::new(|b| b.cmd(5, 1 << 24 | 0xff8000)), false));
    cases.push(("SDX-S13", Box::new(|b| b.cmd(5, 1 << 25 | 0xff8000)), true));
    // CMD52: bit 26, bit 8, write data of a read
    cases.push(("SDX-S14", Box::new(|b| b.cmd(52, 1 << 27 | 1 << 31 | 0x55)), false));
    cases.push(("SDX-S14", Box::new(|b| b.cmd(52, 1 << 26)), true));
    cases.push(("SDX-S14", Box::new(|b| b.cmd(52, 1 << 8)), true));
    cases.push(("SDX-S14", Box::new(|b| b.cmd(52, 1)), true));
    // R5: stuff bits 31:16, RFU flag bit 2, CMD53 data
    cases.push(("SDX-S9", Box::new(|b| { b.cmd(52, 0); b.resp(RespKind::R5, 0x1000); }), false));
    cases.push(("SDX-S9", Box::new(|b| { b.cmd(52, 0); b.resp(RespKind::R5, 0x0400); }), true));
    cases.push(("SDX-S9", Box::new(|b| { b.cmd(52, 0); b.resp(RespKind::R5, 0x10000); }), true));
    cases.push(("SDX-S9", Box::new(|b| { b.cmd(53, 0); b.resp(RespKind::R5, 0x0001); }), true));
    // R4: stuff bits 26:25 and reserved OCR bits 7:0; C may not drop
    cases.push(("SDX-S12", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 1 << 31 | 2 << 28 | 0xff8000); }), false));
    cases.push(("SDX-S12", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 1 << 31 | 1 << 25); }), true));
    cases.push(("SDX-S12", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 1 << 31 | 1); }), true));
    cases.push(("SDX-S12", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 1 << 31); b.cmd(5, 0); b.resp(RespKind::R4, 0); }), true));
    // CMD52 write with RAW = 0: the data comes back
    cases.push(("SDX-S10", Box::new(|b| { b.c52(true, 1, 0x1000, 0xa5, 0xa5); }), false));
    cases.push(("SDX-S10", Box::new(|b| { b.c52(true, 1, 0x1000, 0xa5, 0xa4); }), true));
    // a function number beyond the three the R4 announced
    cases.push(("SDX-S11", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 3 << 28); b.cmd(52, 4 << 28); b.resp(RespKind::R5, 0x1000); }), true));
    cases.push(("SDX-S11", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 3 << 28); b.cmd(52, 3 << 28); b.resp(RespKind::R5, 0x1000); }), false));
    cases.push(("SDX-S11", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 3 << 28); b.cmd(52, 4 << 28); b.resp(RespKind::R5, 0x1200); }), false));
    // CMD53 block mode: needs SMB and a block size
    cases.push(("SDX-S15", Box::new(|b| { b.rd(0x08, 0x02); b.c52(true, 0, 0x110, 64, 64); b.cmd(53, 1 << 27 | 1 << 28 | 1); }), false));
    cases.push(("SDX-S15", Box::new(|b| { b.rd(0x08, 0x02); b.cmd(53, 1 << 27 | 1 << 28 | 1); }), true));
    cases.push(("SDX-S15", Box::new(|b| { b.rd(0x08, 0x00); b.c52(true, 0, 0x110, 64, 64); b.cmd(53, 1 << 27 | 1 << 28 | 1); }), true));
    // CCCR versions
    cases.push(("SDX-S1", Box::new(|b| { b.rd(0x00, 0x43); }), false));
    cases.push(("SDX-S1", Box::new(|b| { b.rd(0x00, 0x53); }), true));
    cases.push(("SDX-S1", Box::new(|b| { b.rd(0x00, 0x44); }), true));
    cases.push(("SDX-S1", Box::new(|b| { b.rd(0x01, 0x03); }), false));
    cases.push(("SDX-S1", Box::new(|b| { b.rd(0x01, 0x04); }), true));
    cases.push(("SDX-S1", Box::new(|b| { b.rd(0x01, 0x13); }), true));
    // RFU bits of the CCCR
    cases.push(("SDX-S2", Box::new(|b| { b.rd(0x02, 0x02); }), false));
    cases.push(("SDX-S2", Box::new(|b| { b.rd(0x02, 0x01); }), true));
    cases.push(("SDX-S2", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 2 << 28); b.rd(0x03, 0x08); }), true));
    cases.push(("SDX-S2", Box::new(|b| { b.cmd(5, 0); b.resp(RespKind::R4, 2 << 28); b.rd(0x03, 0x04); }), false));
    cases.push(("SDX-S2", Box::new(|b| { b.rd(0x17, 0x01); }), true));
    cases.push(("SDX-S2", Box::new(|b| { b.rd(0x07, 0x08); }), true));
    cases.push(("SDX-S2", Box::new(|b| { b.rd(0x07, 0x82); }), false));
    for (rule, f, bad) in cases {
        let mut b = B::new();
        f(&mut b);
        assert_eq!(ids(&b).contains(&rule), bad, "{rule} bad={bad}: {:?}", b.ck.v);
    }
}

#[test]
fn reset_clears_the_enable_registers() {
    for (v, bad) in [(0u8, false), (2, true)] {
        let mut b = B::new();
        b.c52(true, 0, 0x06, 0x08, 0x00);
        b.rd(0x02, v);
        assert_eq!(ids(&b).contains(&"SDX-S3"), bad, "v={v}");
    }
}

#[test]
fn abort_and_suspend_halt_the_data() {
    // a block that starts at or before the end of the abort response is allowed, one picosecond later is not
    for (extra, bad) in [(0, false), (1, true)] {
        let mut b = B::new();
        b.c52(true, 0, 0x110, 64, 64);
        b.cmd(53, 1 << 28 | 1 << 27 | 0x1000 << 9);
        b.resp(RespKind::R5, 0x2000);
        let (_, t1) = b.c52(true, 0, 0x06, 0x01, 0x01);
        b.ck.on(Ev::Block { t0: t1 + extra, t1: t1 + extra + 1_000, dir: Dir::Rd, data: vec![0; 64], crc_ok: true, se_ok: true, gap: 2 });
        assert_eq!(ids(&b) == vec!["SDX-S20"], bad, "abort extra={extra}: {:?}", ids(&b));
        let mut b = B::new();
        b.c52(true, 0, 0x110, 64, 64);
        b.cmd(53, 1 << 28 | 1 << 27 | 0x1000 << 9);
        b.resp(RespKind::R5, 0x2000);
        b.c52(true, 0, 0x0D, 0x01, 0x01);
        b.c52(true, 0, 0x0C, 0x02, 0x02);
        let (_, t1) = b.rd(0x0C, 0x00);
        b.ck.on(Ev::Block { t0: t1 + extra, t1: t1 + extra + 1_000, dir: Dir::Rd, data: vec![0; 64], crc_ok: true, se_ok: true, gap: 2 });
        assert_eq!(ids(&b) == vec!["SDX-S18"], bad, "suspend extra={extra}: {:?}", ids(&b));
    }
    // function 0: BS must stay set
    for (bs, bad) in [(1u8, false), (0, true)] {
        let mut b = B::new();
        b.c52(true, 0, 0x10, 32, 32);
        b.cmd(53, 1 << 27 | 0x1000 << 9);
        b.resp(RespKind::R5, 0x2000);
        b.c52(true, 0, 0x0D, 0x00, 0x00);
        b.c52(true, 0, 0x0C, 0x02, 0x02);
        b.rd(0x0C, bs);
        assert_eq!(ids(&b) == vec!["SDX-S19"], bad, "bs={bs}: {:?}", ids(&b));
    }
}

#[test]
fn cis_rules_through_the_observed_bytes() {
    // a function CIS read byte by byte: the intact one passes, a link past the end of the space is S16, a missing FUNCID is S17
    for (mutate, rule) in [(0u8, ""), (1, "SDX-S17"), (2, "SDX-S16")] {
        let mut b = B::new();
        // mutate 2: the function pointer points outside the CIS space (0010h)
        let ptr: [u8; 3] = if mutate == 2 { [0x10, 0x00, 0x00] } else { [0x00, 0x11, 0x00] };
        for (i, v) in ptr.into_iter().enumerate() {
            b.rd(0x109 + i as u32, v);
        }
        let mut c = cis::func_cis(1, 512, 100);
        if mutate == 1 {
            c[0] = 0x80;
        }
        for (i, v) in c.into_iter().enumerate() {
            b.rd(0x1100 + i as u32, v);
        }
        let want: Vec<&str> = if rule.is_empty() { vec![] } else { vec![rule] };
        assert_eq!(ids(&b), want, "mutate={mutate}");
    }
}
