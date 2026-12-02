// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 rules: a negative per rule, ps-exact limits, the revisions (ECNs), the waveform generators. `EusbRule` is matched exhaustively in
//! `scenario`.

use usb::Ps;
use usb::eusb2::*;
use usb::rev::{Ecn, Rev};

fn ids(c: &EusbChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &EusbChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

/// A time cursor and the events of a scenario.
struct Sc {
    ev: Vec<EuEv>,
    t: Ps,
    wf: CmWf,
}

impl Sc {
    fn new() -> Sc {
        Sc { ev: Vec::new(), t: 10 * US, wf: CmWf::nominal() }
    }
    fn wf(mut self, wf: CmWf) -> Sc {
        self.wf = wf;
        self
    }
    /// a CM starting now; returns the end (last falling edge); the cursor moves 2 clock periods after it (the earliest next start)
    fn bits(&mut self, bits: &[bool]) -> Ps {
        let (e, end) = cm_wave(self.t, &self.wf, bits);
        self.ev.extend(e);
        self.t = end + 2 * self.wf.period;
        end
    }
    fn cm(&mut self, cm: u8, ack: bool) -> Ps {
        self.bits(&cm_bits(cm, None, ack))
    }
    fn line_error_cm(&mut self, cm: u8, parity: bool, ack: bool) -> Ps {
        self.ev.push(EuEv::Intent { t: self.t, what: Intent::LineError });
        self.bits(&cm_bits(cm, Some(parity), ack))
    }
    fn rap(&mut self, op: u8, addr: u8, data: u8, turn: usize) -> Ps {
        let mut b = cm_bits(15, None, true);
        b.extend(rap_bits(op, addr, data, turn));
        self.bits(&b)
    }
    fn idle(&mut self, d: Ps) {
        self.t += d;
    }
    fn xese1(&mut self, w: Ps) {
        self.ev.push(EuEv::Pin { t: self.t, dp: true, dm: true });
        self.ev.push(EuEv::Pin { t: self.t + w, dp: false, dm: false });
        self.t += w;
    }
    /// Port / Repeater Configuration on eD+: the acknowledge after `ack` ps, the initiator drops after `cmpl` ps, the responder after 100 ns
    fn config(&mut self, ack: Ps, cmpl: Ps) {
        let t = self.t;
        self.ev.push(EuEv::Intent { t, what: Intent::Config });
        self.ev.push(EuEv::Pin { t, dp: true, dm: false });
        self.ev.push(EuEv::Pin { t: t + ack, dp: true, dm: true });
        self.ev.push(EuEv::Pin { t: t + ack + cmpl, dp: false, dm: true });
        self.ev.push(EuEv::Pin { t: t + ack + cmpl + 100 * NS, dp: false, dm: false });
        self.t = t + ack + cmpl + 100 * NS;
    }
    fn strobe(&mut self, w: Ps) {
        self.ev.push(EuEv::Intent { t: self.t, what: Intent::Strobe });
        self.ev.push(EuEv::Pin { t: self.t, dp: true, dm: false });
        self.ev.push(EuEv::Pin { t: self.t + w, dp: false, dm: false });
        self.t += w;
    }
    /// SOResume: eSE1 of `w` then K for 10 us, then idle
    fn resume(&mut self, w: Ps) {
        self.ev.push(EuEv::Pin { t: self.t, dp: true, dm: true });
        self.ev.push(EuEv::Pin { t: self.t + w, dp: false, dm: true });
        self.ev.push(EuEv::Pin { t: self.t + w + 10 * US, dp: false, dm: false });
        self.t += w + 10 * US;
    }
    fn run(mut self, cfg: EuCfg) -> EusbChecker {
        let mut c = EusbChecker::new(cfg);
        self.ev.push(EuEv::Pin { t: self.t + MS, dp: false, dm: false });
        for e in &self.ev {
            c.ev(e);
        }
        c.finish(self.t + 2 * MS);
        c
    }
}

fn rep() -> EuCfg {
    EuCfg::repeater(Rev::LATEST)
}

fn one(f: impl FnOnce(&mut Sc)) -> EusbChecker {
    let mut s = Sc::new();
    f(&mut s);
    s.run(rep())
}

fn with_wf(wf: CmWf) -> EusbChecker {
    let mut s = Sc::new().wf(wf);
    s.cm(1, true);
    s.run(rep())
}

fn nominal_cm() -> EusbChecker {
    with_wf(CmWf::nominal())
}

fn hs(first: Sym, dur: Ps, sync_ui: u32, dribble: Vec<(Sym, Ps)>, rev: Rev) -> EusbChecker {
    let mut c = EusbChecker::new(EuCfg::repeater(rev));
    c.ev(&EuEv::HsPacket { t: 0, first, first_dur: dur, sync_ui, dribble });
    c
}

fn scenario(rule: EusbRule) -> (EusbChecker, EusbChecker) {
    use EusbRule::*;
    let w = CmWf::nominal();
    match rule {
        ScmWidth => (with_wf(CmWf { scm: fs_up(4), ..w }), with_wf(CmWf { scm: fs_up(4) - 1, ..w })),
        CmSe0Gap => (with_wf(CmWf { gap: fs_down(6), ..w }), with_wf(CmWf { gap: fs_down(6) + 1, ..w })),
        CmClock => (with_wf(CmWf { td: T_CM_TD, ..w }), with_wf(CmWf { td: T_CM_TD + 1, ..w })),
        CmParity => (
            one(|s| {
                s.cm(1, true);
            }),
            one(|s| {
                s.bits(&cm_bits(1, Some(true), false));
            }),
        ),
        CmEncoding => (
            {
                let mut s = Sc::new();
                let mut b = cm_bits(14, None, true);
                b.extend(rap_bits(0, 12, 0x12, 0));
                s.bits(&b);
                s.run(EuCfg::repeater(Rev::BASE.with(Ecn::Eusb2V2)))
            },
            {
                let mut s = Sc::new();
                s.cm(14, true);
                s.run(EuCfg::repeater(Rev::BASE))
            },
        ),
        CmAck => (
            one(|s| {
                s.line_error_cm(1, true, false);
            }),
            one(|s| {
                s.line_error_cm(1, true, true);
            }),
        ),
        CmB2B => {
            let mk = |gap: Ps| {
                let mut s = Sc::new();
                s.cm(1, true);
                let per = s.wf.period;
                s.t -= 2 * per;
                s.t += gap - 2 * per;
                s.t += 2 * per;
                // the cursor is 2 periods after the end already: undo and place the next CM exactly `gap` after the end
                s.run(rep())
            };
            let _ = mk;
            let mk2 = |extra: i64| {
                let mut s = Sc::new();
                let end = s.cm(1, true);
                s.t = (end as i64 + 2 * s.wf.period as i64 + extra) as Ps;
                s.cm(1, true);
                s.run(rep())
            };
            (mk2(0), mk2(-1))
        }
        CmRetry => {
            let mk = |gap: Ps| {
                let mut s = Sc::new();
                let end = s.line_error_cm(1, true, false);
                s.t = end + gap;
                s.cm(1, true);
                s.run(rep())
            };
            (mk(T_CMRETRY), mk(T_CMRETRY - 1))
        }
        XeSe1Width => (one(|s| s.xese1(T_XESE1_MIN)), one(|s| s.xese1(T_XESE1_MIN - 1))),
        XeSe1Source => (
            one(|s| {
                s.ev.push(EuEv::XeSource { t: s.t, role: Role::Host });
                s.xese1(3 * MS);
            }),
            one(|s| {
                s.ev.push(EuEv::XeSource { t: s.t, role: Role::PeriphRepeater });
                s.xese1(3 * MS);
            }),
        ),
        ConfigCmpl => (one(|s| s.config(200 * NS, ls_down(1))), one(|s| s.config(200 * NS, ls_down(1) + 1))),
        ConfigIdle => {
            let mk = |gap: Ps| {
                one(|s| {
                    s.xese1(3 * MS);
                    s.idle(gap);
                    s.config(200 * NS, 300 * NS);
                })
            };
            (mk(ls_up(1)), mk(ls_up(1) - 1))
        }
        Se0Drive => {
            let mk = |w: Ps, hs: bool| {
                let mut c = EusbChecker::new(rep());
                c.ev(&EuEv::Se0Drive { t: 1000, on: true, hs });
                c.ev(&EuEv::Se0Drive { t: 1000 + w, on: false, hs });
                c
            };
            (mk(T_ESE0_DR_LSFS_MAX, false), mk(T_ESE0_DR_LSFS_MAX + 1, false))
        }
        SoResume => (one(|s| s.resume(fs_up(4))), one(|s| s.resume(fs_up(4) - 1))),
        Strobe => (one(|s| s.strobe(T_STROBE_MAX)), one(|s| s.strobe(T_STROBE_MAX + 1))),
        AutoResume => {
            let mk = |d: Ps| {
                let mut c = EusbChecker::new(EuCfg::native(Rev::LATEST));
                c.ev(&EuEv::RemoteWake { t: 5 * MS });
                c.ev(&EuEv::ResumeStart { t: 5 * MS + d, response: true });
                c
            };
            (mk(T_URSM), mk(T_URSM + 1))
        }
        HsDisconnect => {
            let mk = |dly: Ps| {
                let mut c = EusbChecker::new(rep());
                c.ev(&EuEv::HsDisconnect { sof_end: 1_000_000, start: 1_000_000 + dly, end: 1_000_000 + dly + hs_up(50) });
                c
            };
            (mk(hs_up(32)), mk(hs_up(32) - 1))
        }
        HsEntry => {
            let mk = |d: Ps| {
                let mut c = EusbChecker::new(rep());
                c.ev(&EuEv::HsEntry { cm_fs_end: MS, strobe: Some(MS + d), cm_lx: Some(MS + d + 10 * US) });
                c
            };
            (mk(T_HOST_DISC), mk(T_HOST_DISC + 1))
        }
        NativeCm => (
            {
                let mut s = Sc::new();
                s.rap(0, 5, 0x12, 0);
                s.run(EuCfg::native(Rev::LATEST))
            },
            {
                let mut s = Sc::new();
                s.cm(0, true);
                s.run(EuCfg::native(Rev::LATEST))
            },
        ),
        RapFormat => (one(|s| {
            s.rap(1, 7, 0, 3);
        }), one(|s| {
            s.rap(1, 7, 0, 2);
        })),
        RapDefault => (
            one(|s| {
                s.rap(0, 5, 0x12, 0);
            }),
            one(|s| {
                s.config(200 * NS, 300 * NS);
                s.idle(ls_up(1));
                s.rap(0, 5, 0x12, 0);
            }),
        ),
        RapData => (
            one(|s| {
                s.rap(0, 12, 0x12, 0);
                s.rap(1, 12, 0x12, 4);
            }),
            one(|s| {
                s.rap(0, 12, 0x12, 0);
                s.rap(1, 12, 0x13, 4);
            }),
        ),
        RapRegValue => (
            one(|s| {
                s.rap(0, 4, 0x21, 0);
            }),
            one(|s| {
                s.rap(0, 4, 0x11, 0);
            }),
        ),
        HsSyncFwd => (
            hs(Sym::K, hs_up(1) / 3, 28, vec![], Rev::LATEST),
            hs(Sym::J, hs_up(1) - 1, 28, vec![], Rev::LATEST),
        ),
        EopDribble => (
            hs(Sym::K, hs_up(1), 31, vec![(Sym::J, hs_up(2)), (Sym::K, hs_down(2))], Rev::LATEST),
            hs(Sym::K, hs_up(1), 31, vec![(Sym::J, hs_up(2)), (Sym::K, hs_down(2) + 1)], Rev::LATEST),
        ),
        DoubleIsoIn => {
            let mk = |pids: Vec<u8>| {
                let n = pids.len();
                let mut sizes = vec![1024u16; n];
                if n > 0 {
                    sizes[n - 1] = 100;
                }
                let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
                c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0220, pids, sizes });
                c
            };
            (mk(vec![2, 1, 0, 2, 1, 0]), mk(vec![2, 1, 0, 1, 1, 0]))
        }
        HsxSync => {
            let mk = |bad: bool| {
                let mut syms = hsx_symbols(0xE1, &[1, 2, 3]);
                if bad {
                    syms[10] = Sym::J;
                }
                let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
                c.ev(&EuEv::HsxPacket { t: 0, syms, plain: vec![1, 2, 3] });
                c
            };
            (mk(false), mk(true))
        }
        HsxScramble => {
            let mk = |plain_claimed: Vec<u8>| {
                let syms = hsx_symbols(0xE1, &[1, 2, 3, 0xFF, 0xFF, 0xFF, 0xFF]);
                let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
                c.ev(&EuEv::HsxPacket { t: 0, syms, plain: plain_claimed });
                c
            };
            (mk(vec![1, 2, 3, 0xFF, 0xFF, 0xFF, 0xFF]), mk(vec![1, 2, 4, 0xFF, 0xFF, 0xFF, 0xFF]))
        }
        HsxIpd => {
            let mk = |bits: u32| {
                let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
                c.ev(&EuEv::Ipd { t: 0, same_dir: true, bits });
                c
            };
            (mk(32), mk(31))
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &r in EusbRule::ALL {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(&clean));
        assert_eq!(bad.rules(), vec![r], "{}: the defective twin raised {}", r.id(), fmt(&bad));
    }
}

#[test]
fn a_nominal_cm_is_clean() {
    let c = nominal_cm();
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    assert_eq!(c.cms, 1);
}

#[test]
fn control_message_limits_both_sides() {
    let w = CmWf::nominal();
    let ok = |wf: CmWf| {
        let c = with_wf(wf);
        assert!(c.violations().is_empty(), "{wf:?}: {}", fmt(&c));
    };
    let bad = |wf: CmWf, id: &str| {
        let c = with_wf(wf);
        assert_eq!(ids(&c), vec![id.to_string().leak() as &str], "{wf:?}: {}", fmt(&c));
    };
    ok(CmWf { scm: fs_down(6), ..w });
    bad(CmWf { scm: fs_down(6) + 1, ..w }, "EUSB-1");
    ok(CmWf { gap: fs_up(4), ..w });
    bad(CmWf { gap: fs_up(4) - 1, ..w }, "EUSB-2");
    // the clock: period 2 - 3 UI with 50 percent duty
    let p = |per: Ps| CmWf { period: per, high: per / 2, ..w };
    ok(p(fs_up(2)));
    bad(p(fs_up(2) - 1), "EUSB-3");
    ok(p(fs_down(3)));
    bad(p(fs_down(3) + 1), "EUSB-3");
    // duty 45 - 55 percent
    let d = |hi: Ps| CmWf { high: hi, ..w };
    ok(d(w.period * 45 / 100 + 1));
    bad(d(w.period * 40 / 100), "EUSB-3");
    bad(d(w.period * 60 / 100), "EUSB-3");
    ok(CmWf { td: 0, ..w });
}

#[test]
fn eight_x_start_of_control_message() {
    let w8 = CmWf { scm: fs_up(32), ..CmWf::nominal() };
    // CM.Test is always 8X
    let mut s = Sc::new().wf(w8);
    s.cm(7, true);
    let c = s.run(rep());
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let mut s = Sc::new();
    s.cm(7, true);
    assert_eq!(ids(&s.run(rep())), vec!["EUSB-1"]);
    // CM.Reset without CM.L2 is 1X: 8X is wrong
    let mut s = Sc::new().wf(w8);
    s.cm(2, true);
    assert_eq!(ids(&s.run(rep())), vec!["EUSB-1"]);
    // CM.Reset is 1X, and 8X after CM.L2 was sent
    let mut s = Sc::new();
    s.cm(2, true);
    let c = s.run(rep());
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let mut s = Sc::new();
    s.cm(1, true);
    s.wf = w8;
    s.cm(2, true);
    let c = s.run(rep());
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let mut s = Sc::new();
    s.cm(1, true);
    s.cm(2, true);
    assert_eq!(ids(&s.run(rep())), vec!["EUSB-1"]);
    // an eSE1 between the 8X maximum and XeSE1 is nothing defined
    let mut s = Sc::new();
    s.ev.push(EuEv::Pin { t: s.t, dp: true, dm: true });
    s.ev.push(EuEv::Pin { t: s.t + 100 * US, dp: false, dm: false });
    // (no clock follows: EUSB-2 as well)
    assert_eq!(ids(&s.run(rep())), vec!["EUSB-1", "EUSB-2"]);
}

#[test]
fn nack_retry_rules() {
    // a NACK, one retry after 10 us, a second NACK: another CM is not allowed, Port Reset follows
    let mut s = Sc::new();
    let e = s.line_error_cm(1, true, false);
    s.t = e + T_CMRETRY;
    let e = s.line_error_cm(1, true, false);
    s.t = e + T_CMRETRY;
    s.xese1(3 * MS);
    let c = s.run(rep());
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let mut s = Sc::new();
    let e = s.line_error_cm(1, true, false);
    s.t = e + T_CMRETRY;
    let e = s.line_error_cm(1, true, false);
    s.t = e + T_CMRETRY;
    s.cm(1, true);
    assert_eq!(ids(&s.run(rep())), vec!["EUSB-8"]);
    // eUSPr never retries
    let mut s = Sc::new();
    let e = s.line_error_cm(1, true, false);
    s.t = e + T_CMRETRY;
    s.cm(1, true);
    let mut cfg = rep();
    cfg.retry_allowed = false;
    assert_eq!(ids(&s.run(cfg)), vec!["EUSB-8"]);
    // a peripheral repeater always ACKs, even a wrong parity
    let mut s = Sc::new();
    s.line_error_cm(1, true, true);
    let mut cfg = rep();
    cfg.rx_always_acks = true;
    let c = s.run(cfg);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // CM.RAP is exempt from the retry rules
    let mut s = Sc::new();
    s.line_error_cm(15, false, false);
    s.cm(1, true);
    let c = s.run(rep());
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

#[test]
fn rap_register_operations() {
    let c = one(|s| {
        s.rap(0, 12, 0x0F, 0);
        s.rap(3, 12, 0xF0, 0);
        s.rap(1, 12, 0xFF, 5);
        s.rap(2, 12, 0x33, 0);
        s.rap(1, 12, 0xCC, 64);
    });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    assert_eq!(c.raps, 5);
    // set / clear results are checked
    let c = one(|s| {
        s.rap(0, 12, 0x0F, 0);
        s.rap(3, 12, 0xF0, 0);
        s.rap(1, 12, 0xFE, 5);
    });
    assert_eq!(ids(&c), vec!["EUSB-22"], "{}", fmt(&c));
    // the turnaround of 65 clocks
    let c = one(|s| {
        s.rap(1, 7, 0, 65);
    });
    assert_eq!(ids(&c), vec!["EUSB-20"], "{}", fmt(&c));
    // read-only registers 0 - 3 (V2.0): a write does not change them
    let c = one(|s| {
        s.rap(1, 2, 0x34, 3);
        s.rap(0, 2, 0x99, 0);
        s.rap(1, 2, 0x34, 3);
    });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let c = one(|s| {
        s.rap(1, 2, 0x34, 3);
        s.rap(0, 2, 0x99, 0);
        s.rap(1, 2, 0x99, 3);
    });
    assert_eq!(ids(&c), vec!["EUSB-22"], "{}", fmt(&c));
    // the registers 4, 7 - 10 survive a Port Reset (V2.0), the others do not
    let c = one(|s| {
        s.rap(0, 4, 0x21, 0);
        s.rap(0, 12, 0x55, 0);
        s.xese1(3 * MS);
        s.idle(ls_up(1));
        s.rap(1, 4, 0x21, 3);
    });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let c = one(|s| {
        s.rap(0, 4, 0x21, 0);
        s.xese1(3 * MS);
        s.idle(ls_up(1));
        s.rap(1, 4, 0x31, 3);
    });
    assert_eq!(ids(&c), vec!["EUSB-22"], "{}", fmt(&c));
    // the reserved values of the V2.0 registers
    for (a, d, bad) in [(4u8, 0x21u8, false), (4, 0x0A, true), (4, 0xB1, true), (4, 0xA1, false), (5, 0x03, true), (5, 0x30, true), (5, 0x28, false), (7, 0x06, true), (7, 0x05, false), (10, 0x09, true), (10, 0x78, true), (10, 0x68, false)] {
        let c = one(|s| {
            s.rap(0, a, d, 0);
        });
        assert_eq!(!c.violations().is_empty(), bad, "register {a} {d:#x}: {}", fmt(&c));
    }
    // without V2.0 the values are not judged
    let mut s = Sc::new();
    s.rap(0, 4, 0x11, 0);
    let c = s.run(EuCfg::repeater(Rev::BASE));
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

#[test]
fn configuration_and_port_reset_sequence() {
    // XeSE1, idle 1 LS UI, Configuration, idle, a RAP in Default is over: CM.L1 afterwards
    let c = one(|s| {
        s.xese1(3 * MS);
        s.idle(ls_up(1));
        s.rap(0, 5, 1, 0);
        s.config(200 * NS, 300 * NS);
        s.idle(ls_up(1));
        s.cm(0, true);
    });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    assert_eq!((c.xese1s, c.configs), (1, 1));
    // the CM right after Configuration, before 1 LS UI
    let c = one(|s| {
        s.config(200 * NS, 300 * NS);
        s.cm(0, true);
    });
    assert_eq!(ids(&c), vec!["EUSB-12"], "{}", fmt(&c));
    // the XeSE1 limits
    for (w, ok) in [(T_XESE1_MIN, true), (T_XESE1_MAX, true), (T_XESE1_MAX + 1, false), (T_XESE1_MIN - 1, false)] {
        let c = one(|s| s.xese1(w));
        assert_eq!(c.violations().is_empty(), ok, "{w}");
    }
    // device-side port transmits XeSE1 only after it was enabled
    let c = one(|s| {
        s.ev.push(EuEv::XeSource { t: s.t, role: Role::Device });
        s.xese1(3 * MS);
    });
    assert_eq!(ids(&c), vec!["EUSB-10"]);
    let c = one(|s| {
        s.config(200 * NS, 300 * NS);
        s.idle(ls_up(1));
        s.ev.push(EuEv::XeSource { t: s.t, role: Role::Device });
        s.xese1(3 * MS);
    });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

#[test]
fn drive_resume_wake_timing() {
    // eSE0 drive: LS / FS 20 - 70 ns, HS 1 - 4 UI
    for (w, h, ok) in [(T_ESE0_DR_LSFS_MIN, false, true), (T_ESE0_DR_LSFS_MIN - 1, false, false), (T_ESE0_DR_LSFS_MAX, false, true), (hs_up(1), true, true), (hs_up(1) - 1, true, false), (hs_down(4), true, true), (hs_down(4) + 1, true, false)] {
        let mut c = EusbChecker::new(rep());
        c.ev(&EuEv::Se0Drive { t: 5, on: true, hs: h });
        c.ev(&EuEv::Se0Drive { t: 5 + w, on: false, hs: h });
        assert_eq!(c.violations().is_empty(), ok, "{w} {h}");
    }
    // SOResume / SOWake: 1X 4 - 6 UI; 8X after CM.L2
    for (w, ok) in [(fs_up(4), true), (fs_down(6), true), (fs_down(6) + 1, false), (fs_up(4) - 1, false)] {
        assert_eq!(one(|s| s.resume(w)).violations().is_empty(), ok, "{w}");
    }
    for (w, ok) in [(fs_up(32), true), (fs_down(48), true), (fs_down(48) + 1, false), (fs_up(32) - 1, false), (fs_up(5), false)] {
        let c = one(|s| {
            s.cm(1, true);
            s.resume(w);
        });
        assert_eq!(c.violations().is_empty(), ok, "{w}: {}", fmt(&c));
    }
    // a strobe 0.5 - 1.5 us
    for (w, ok) in [(T_STROBE_MIN, true), (T_STROBE_MIN - 1, false), (T_STROBE_MAX, true)] {
        assert_eq!(one(|s| s.strobe(w)).violations().is_empty(), ok, "{w}");
    }
}

#[test]
fn auto_resume_ecn_is_versioned() {
    let run = |rev: Rev, d: Ps| {
        let mut c = EusbChecker::new(EuCfg::native(rev));
        c.ev(&EuEv::RemoteWake { t: 5 * MS });
        c.ev(&EuEv::ResumeStart { t: 5 * MS + d, response: true });
        c
    };
    assert!(run(Rev::BASE, 3 * MS).violations().is_empty());
    assert_eq!(ids(&run(Rev::BASE.with(Ecn::EusbAutoResume), 3 * MS)), vec!["EUSB-16"]);
    assert!(run(Rev::BASE.with(Ecn::EusbAutoResume), MS).violations().is_empty());
    // a Resume that is not a response to the wake is a Resume from L2
    let mut c = EusbChecker::new(EuCfg::native(Rev::LATEST));
    c.ev(&EuEv::RemoteWake { t: MS });
    c.ev(&EuEv::HostStaysL2 { t: 3 * MS });
    c.ev(&EuEv::ResumeStart { t: 50 * MS, response: false });
    assert!(c.violations().is_empty());
}

#[test]
fn hs_forwarding_ecns_are_versioned() {
    let part = hs_up(1) / 2;
    // a partial J as the first bit: tolerated before the ECN, an error with it
    assert!(hs(Sym::J, part, 28, vec![], Rev::BASE).violations().is_empty());
    assert_eq!(ids(&hs(Sym::J, part, 28, vec![], Rev::BASE.with(Ecn::EusbHsSync))), vec!["EUSB-24"]);
    assert!(hs(Sym::J, hs_up(1), 28, vec![], Rev::BASE.with(Ecn::EusbHsSync)).violations().is_empty());
    assert!(hs(Sym::K, 1, 28, vec![], Rev::BASE.with(Ecn::EusbHsSync)).violations().is_empty());
    // at most 4 SYNC bits are consumed (8 for a hybrid repeater)
    assert!(hs(Sym::K, hs_up(1), 27, vec![], Rev::LATEST).violations().is_empty());
    assert_eq!(ids(&hs(Sym::K, hs_up(1), 26, vec![], Rev::LATEST)), vec!["EUSB-24"]);
    assert!(hs(Sym::K, hs_up(1), 27, vec![], Rev::LATEST).violations().is_empty());
    let mut c = EusbChecker::new(EuCfg { hybrid: true, ..EuCfg::repeater(Rev::LATEST) });
    c.ev(&EuEv::HsPacket { t: 0, first: Sym::J, first_dur: 1, sync_ui: 24, dribble: vec![] });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    // EOP dribble: partial toggles only with the ECN
    let drib = vec![(Sym::K, hs_up(1) / 2), (Sym::J, hs_up(1))];
    assert_eq!(ids(&hs(Sym::K, hs_up(1), 31, drib.clone(), Rev::BASE)), vec!["EUSB-25"]);
    assert!(hs(Sym::K, hs_up(1), 31, drib, Rev::BASE.with(Ecn::EusbRepeater)).violations().is_empty());
    assert_eq!(ids(&hs(Sym::K, hs_up(1), 31, vec![(Sym::Se0, hs_up(1))], Rev::LATEST)), vec!["EUSB-25"]);
}

#[test]
fn double_iso_in_sequences() {
    let ok = |pids: &[u8]| {
        let n = pids.len();
        let mut sizes = vec![1024u16; n];
        sizes[n - 1] = 7;
        let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
        c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0220, pids: pids.to_vec(), sizes });
        c.violations().is_empty()
    };
    for p in [&[0u8][..], &[1, 0], &[2, 1, 0], &[2, 1, 0, 0], &[2, 1, 0, 1, 0], &[2, 1, 0, 2, 1, 0]] {
        assert!(ok(p), "{p:?}");
    }
    for p in [&[1u8][..], &[0, 1], &[2, 1, 0, 1], &[2, 1, 0, 2, 0, 1], &[2, 1, 0, 2, 1, 0, 0]] {
        assert!(!ok(p), "{p:?}");
    }
    // bcdUSB and the size of all but the last packet
    let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
    c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0200, pids: vec![1, 0], sizes: vec![1024, 5] });
    assert_eq!(ids(&c), vec!["EUSB-26"]);
    let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
    c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0220, pids: vec![1, 0], sizes: vec![1000, 5] });
    assert_eq!(ids(&c), vec!["EUSB-26"]);
    // without the ECN three transactions are the limit
    let mut c = EusbChecker::new(EuCfg::repeater(Rev::BASE));
    c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0200, pids: vec![2, 1, 0], sizes: vec![1024, 1024, 5] });
    assert!(c.violations().is_empty());
    let mut c = EusbChecker::new(EuCfg::repeater(Rev::BASE));
    c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0200, pids: vec![2, 1, 0, 0], sizes: vec![1024, 1024, 1024, 5] });
    assert_eq!(ids(&c), vec!["EUSB-26"]);
}

#[test]
fn hsx_scrambler_and_stuffing() {
    // the scrambler starts FF 17 C0 14 B2 E7 (the all-zero input), seed FFFFh, G(X) = X16 + X5 + X4 + X3 + 1
    assert_eq!(scramble(&[0; 6]), vec![0xFF, 0x17, 0xC0, 0x14, 0xB2, 0xE7]);
    // a payload whose scrambled bytes carry six 1s gets a stuffed 0
    for payload in [vec![0u8; 20], vec![0xFF; 20], (0..64u8).collect::<Vec<_>>()] {
        let syms = hsx_symbols(0x69, &payload);
        let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
        c.ev(&EuEv::HsxPacket { t: 0, syms: syms.clone(), plain: payload.clone() });
        assert!(c.violations().is_empty(), "{}", fmt(&c));
        // a flipped symbol anywhere in the payload is caught
        for flip in [60usize, 100, syms.len() - 1] {
            let mut bad = syms.clone();
            bad[flip] = if bad[flip] == Sym::K { Sym::J } else { Sym::K };
            let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
            c.ev(&EuEv::HsxPacket { t: 0, syms: bad, plain: payload.clone() });
            assert!(!c.violations().is_empty(), "flip {flip}");
        }
    }
    // the SYNC: 24 K, seven KJ, two K
    let syms = hsx_symbols(0x69, &[1]);
    assert_eq!(syms[..24].iter().filter(|s| **s == Sym::K).count(), 24);
    assert_eq!(&syms[24..28], &[Sym::K, Sym::J, Sym::K, Sym::J]);
    assert_eq!(&syms[36..40], &[Sym::K, Sym::J, Sym::K, Sym::K]);
    // HSx rules need V2.0
    let mut c = EusbChecker::new(EuCfg::repeater(Rev::BASE));
    c.ev(&EuEv::HsxPacket { t: 0, syms: vec![Sym::J; 40], plain: vec![] });
    assert!(c.violations().is_empty());
    // inter-packet delay and response time
    let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
    c.ev(&EuEv::Ipd { t: 0, same_dir: false, bits: 32 });
    c.ev(&EuEv::HsxResponse { t: 0, bits: 1920 });
    assert!(c.violations().is_empty());
    c.ev(&EuEv::HsxResponse { t: 0, bits: 1921 });
    assert_eq!(ids(&c), vec!["EUSB-29"]);
}

#[test]
fn hs_entry_and_disconnect() {
    let mut c = EusbChecker::new(rep());
    c.ev(&EuEv::HsEntry { cm_fs_end: MS, strobe: Some(MS + 100 * US), cm_lx: Some(MS + 200 * US) });
    c.ev(&EuEv::PrTimer { cm_fs_end: MS, expire: MS + T_PR_RESET_MIN });
    c.ev(&EuEv::PrTimer { cm_fs_end: MS, expire: MS + T_PR_RESET_MAX });
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    c.ev(&EuEv::PrTimer { cm_fs_end: MS, expire: MS + T_PR_RESET_MIN - 1 });
    c.ev(&EuEv::PrTimer { cm_fs_end: MS, expire: MS + T_PR_RESET_MAX + 1 });
    c.ev(&EuEv::HsEntry { cm_fs_end: MS, strobe: Some(MS + 100 * US), cm_lx: Some(MS + 50 * US) });
    assert_eq!(c.violations().len(), 3);
    let mut c = EusbChecker::new(rep());
    c.ev(&EuEv::HsDisconnect { sof_end: 0, start: hs_up(32), end: hs_up(32) + hs_up(50) });
    assert!(c.violations().is_empty());
    c.ev(&EuEv::HsDisconnect { sof_end: 0, start: hs_up(32), end: hs_up(32) + hs_up(50) - 1 });
    assert_eq!(ids(&c), vec!["EUSB-17"]);
}

// --------------------------------------------------------------------------------------------------------------------------
// the sub-checks of the rules, one by one (the mutation analysis: each statement must be reachable on its own)
// --------------------------------------------------------------------------------------------------------------------------

fn has(c: &EusbChecker, s: &str) -> bool {
    fmt(c).contains(s)
}

/// A control message with a clock period / high time per cycle (`per[k]`, `high[k]`), the data change `td` after each rising edge.
fn wave_var(t0: Ps, scm: Ps, gap: Ps, per: &[Ps], high: &[Ps], td: Ps, bits: &[bool]) -> Vec<EuEv> {
    let mut ev = vec![EuEv::Pin { t: t0, dp: true, dm: true }, EuEv::Pin { t: t0 + scm, dp: false, dm: false }];
    let mut dm = false;
    let mut r = t0 + scm + gap;
    for (k, b) in bits.iter().enumerate() {
        ev.push(EuEv::Pin { t: r, dp: true, dm });
        if *b != dm {
            dm = *b;
            ev.push(EuEv::Pin { t: r + td, dp: true, dm });
        }
        ev.push(EuEv::Pin { t: r + high[k], dp: false, dm });
        r += per[k];
    }
    ev
}

fn run_ev(ev: &[EuEv]) -> EusbChecker {
    let mut c = EusbChecker::new(rep());
    for e in ev {
        c.ev(e);
    }
    c.finish(0);
    c
}

#[test]
fn every_clock_is_judged_not_only_the_first() {
    let w = CmWf::nominal();
    let bits = cm_bits(1, None, true);
    for k in 0..9 {
        let mut per = vec![w.period; 10];
        let mut hi = vec![w.high; 10];
        per[k] = fs_up(3) + 100;
        hi[k] = per[k] / 2;
        let c = run_ev(&wave_var(10 * US, w.scm, w.gap, &per, &hi, w.td, &bits));
        assert!(has(&c, &format!("clock {k}: period")), "clock {k}: {}", fmt(&c));
        // a duty of 60 percent on one clock
        let per2 = vec![w.period; 10];
        let mut hi2 = vec![w.high; 10];
        hi2[k] = w.period * 6 / 10;
        let c = run_ev(&wave_var(10 * US, w.scm, w.gap, &per2, &hi2, w.td, &bits));
        assert!(has(&c, &format!("clock {k}: high")), "clock {k}: {}", fmt(&c));
    }
}

#[test]
fn duty_cycle_limits_to_the_ps() {
    let w = CmWf::nominal();
    let per = w.period;
    let lo = (per * 9).div_ceil(20);
    let hi = per * 11 / 20;
    assert!(with_wf(CmWf { high: lo, ..w }).violations().is_empty());
    assert!(has(&with_wf(CmWf { high: lo - 1, ..w }), "percent"));
    assert!(with_wf(CmWf { high: hi, ..w }).violations().is_empty());
    assert!(has(&with_wf(CmWf { high: hi + 1, ..w }), "percent"));
}

#[test]
fn data_setup_and_hold_are_25_ns_each_to_the_ps() {
    let w = CmWf::nominal();
    // the first data bit of CM.L2 (1) changes at td after the first rising edge; the sample is at the falling edge
    let c = |td: Ps| {
        let mut s = Sc::new().wf(CmWf { td, ..w });
        s.cm(1, true);
        s.run(rep())
    };
    // setup: the change TSETUP before the falling edge is on the limit, one ps later is too late (TD fires as well)
    assert!(!has(&c(w.high - T_CM_SETUP), "TSETUP"), "{}", fmt(&c(w.high - T_CM_SETUP)));
    assert!(has(&c(w.high - T_CM_SETUP + 1), "TSETUP"));
    assert!(has(&c(w.high - T_CM_SETUP), "TD 25 ns"));
    // hold: the change THOLD after the falling edge is on the limit, one ps earlier is too early
    assert!(!has(&c(w.high + T_CM_HOLD), "THOLD"), "{}", fmt(&c(w.high + T_CM_HOLD)));
    assert!(has(&c(w.high + T_CM_HOLD - 1), "THOLD"));
    // the TD of 25 ns itself
    assert!(!has(&c(T_CM_TD), "TD 25 ns"));
    assert!(has(&c(T_CM_TD + 1), "TD 25 ns"));
}

#[test]
fn data_before_the_first_clock_and_clock_counts() {
    let w = CmWf::nominal();
    // eD- high in the eSE0 interval
    let (mut ev, _) = cm_wave(10 * US, &w, &cm_bits(1, None, true));
    ev.insert(2, EuEv::Pin { t: 10 * US + w.scm + 1000, dp: false, dm: true });
    ev.insert(3, EuEv::Pin { t: 10 * US + w.scm + 2000, dp: false, dm: false });
    assert!(has(&run_ev(&ev), "before the first clock"));
    // nine clocks, ten, eleven
    let mut s = Sc::new();
    s.bits(&cm_bits(1, None, true)[..9]);
    let c = s.run(rep());
    assert!(has(&c, "9 clocks"), "{}", fmt(&c));
    let mut b = cm_bits(1, None, true);
    b.push(false);
    let mut s = Sc::new();
    s.bits(&b);
    let c = s.run(rep());
    assert!(has(&c, "11 clocks"), "{}", fmt(&c));
    assert!(!has(&nominal_cm(), "clocks"));
    // the acknowledge frame: eD- is 1 in a clock that must be 0
    for k in [5usize, 6, 8, 9] {
        let mut b = cm_bits(1, None, true);
        b[k] = true;
        let mut s = Sc::new();
        s.bits(&b);
        let c = s.run(rep());
        assert!(has(&c, &format!("clock {k} of the acknowledge frame")), "{k}: {}", fmt(&c));
    }
}

#[test]
fn scm_widths_of_the_eight_x_message_to_the_ps() {
    let ok = |scm: Ps, cm: u8| {
        let mut s = Sc::new().wf(CmWf { scm, ..CmWf::nominal() });
        s.cm(cm, true);
        s.run(rep()).violations().is_empty()
    };
    assert!(ok(fs_up(32), 7));
    assert!(ok(fs_down(48), 7));
    assert!(!ok(fs_up(32) - 1, 7));
    assert!(!ok(fs_down(48) + 1, 7));
    // the 1X width of every other CM: 4 - 6 UI
    for cm in [0u8, 1, 15] {
        let mut s = Sc::new().wf(CmWf { scm: fs_down(6) + 1, ..CmWf::nominal() });
        s.cm(cm, true);
        let c = s.run(rep());
        assert!(has(&c, "start of control message") || has(&c, "neither a control message"), "{cm}: {}", fmt(&c));
    }
}

#[test]
fn an_extended_ese1_of_exactly_450_us_is_xese1() {
    let c = one(|s| s.xese1(T_XESE1_RX));
    assert_eq!(ids(&c), vec!["EUSB-9"], "{}", fmt(&c));
    let c = one(|s| s.xese1(T_XESE1_RX - 1));
    assert!(ids(&c).contains(&"EUSB-1"), "{}", fmt(&c));
    assert!(!ids(&c).contains(&"EUSB-9"));
}

#[test]
fn an_unreleased_se0_drive_is_reported_at_the_end() {
    let mut c = EusbChecker::new(rep());
    c.ev(&EuEv::Se0Drive { t: 10, on: true, hs: false });
    c.finish(1000);
    assert!(has(&c, "never released"));
}

#[test]
fn rap_framing_is_checked_clock_by_clock() {
    let full = |op: u8, turn: usize| {
        let mut b = cm_bits(15, None, true);
        b.extend(rap_bits(op, 12, 0x5A, turn));
        b
    };
    let msg = |b: &[bool]| {
        let mut s = Sc::new();
        s.bits(b);
        fmt(&s.run(rep()))
    };
    // truncated
    let w = full(0, 0);
    assert!(msg(&w[..17]).contains("truncated after 17 clocks"));
    assert!(msg(&w[..18]).contains("data truncated"));
    assert!(!msg(&w[..18]).contains("truncated after"));
    assert!(msg(&w[..27]).contains("write ends after 27 clocks"));
    // trailer of a write
    let mut t = w.clone();
    t[26] = true;
    assert!(msg(&t).contains("not 0 for two clocks"));
    let mut t = w.clone();
    t[27] = true;
    assert!(msg(&t).contains("not 0 for two clocks"));
    let mut t = w.clone();
    t.push(false);
    assert!(msg(&t).contains("1 clocks after the end of the RAP write"));
    assert!(msg(&w).is_empty(), "{}", msg(&w));
    // read: turnaround
    let r = full(1, 4);
    assert!(msg(&r).is_empty(), "{}", msg(&r));
    for n in [3usize, 64] {
        assert!(msg(&full(1, n)).is_empty(), "turnaround {n}: {}", msg(&full(1, n)));
    }
    for n in [2usize, 65] {
        assert!(msg(&full(1, n)).contains(&format!("turnaround of {n} clocks")), "turnaround {n}");
    }
    // no start bit: 10 zeros, then the end; more than 64 zeros
    let mut z = cm_bits(15, None, true);
    z.extend(rap_bits(1, 12, 0, 0)[..8].iter());
    z.extend(std::iter::repeat_n(false, 10));
    assert!(msg(&z).contains("no start bit after 10 turnaround clocks"));
    let mut z = cm_bits(15, None, true);
    z.extend(rap_bits(1, 12, 0, 0)[..8].iter());
    z.extend(std::iter::repeat_n(false, 70));
    assert!(msg(&z).contains("more than 64"));
    // read data truncated, read ends early, trailer of a read, clocks after the end
    let n = 18 + 4;
    assert!(msg(&r[..n + 1 + 4]).contains("read data truncated"));
    assert!(msg(&r[..n + 1 + 8 + 1]).contains("read ends after"));
    let l = r.len();
    let mut t = r.clone();
    t[l - 1] = true;
    assert!(msg(&t).contains("not 0 after the last read data bit"));
    let mut t = r.clone();
    t[l - 2] = true;
    assert!(msg(&t).contains("not 0 after the last read data bit"));
    let mut t = r.clone();
    t.push(false);
    assert!(msg(&t).contains("1 clocks after the end of the RAP read"));
}

#[test]
fn hsx_packet_lengths_and_the_stuffed_zero() {
    let chk = |syms: Vec<Sym>, plain: &[u8]| {
        let mut c = EusbChecker::new(EuCfg::repeater(Rev::LATEST));
        c.ev(&EuEv::HsxPacket { t: 0, syms, plain: plain.to_vec() });
        c
    };
    let rules = |c: &EusbChecker| c.rules().iter().map(|r| r.id()).collect::<Vec<_>>();
    let full = hsx_symbols(0xE1, &[]);
    assert_eq!(full.len(), 48);
    assert!(chk(full.clone(), &[]).violations().is_empty());
    assert_eq!(rules(&chk(full[..47].to_vec(), &[])), vec!["EUSB-28"]);
    assert_eq!(rules(&chk(full[..40].to_vec(), &[])), vec!["EUSB-28"]);
    assert_eq!(rules(&chk(full[..39].to_vec(), &[])), vec!["EUSB-27"]);
    assert_eq!(rules(&chk(full[..41].to_vec(), &[])), vec!["EUSB-28"]);
    // a payload whose scrambled byte ends in six 1s (0x03 scrambles to FCH: the bits 2 - 7 are 1): the stuffed 0 follows
    let syms = hsx_symbols(0x00, &[0x03]);
    assert!(chk(syms.clone(), &[0x03]).violations().is_empty());
    // the stuff symbol cut off at the end of the packet is not an error of the payload
    let mut cut = syms.clone();
    cut.pop();
    assert!(chk(cut, &[0x03]).violations().is_empty());
    // a missing stuffed 0: the symbol repeats instead of toggling
    let mut bad = syms.clone();
    let l = bad.len();
    bad[l - 1] = bad[l - 2];
    assert!(has(&chk(bad, &[0x03]), "no stuffed 0"));
}

#[test]
fn hs_forwarding_edges_to_the_symbol() {
    let hyb = |first_dur: Ps, sync_ui: u32| {
        let mut c = EusbChecker::new(EuCfg { hybrid: true, ..EuCfg::repeater(Rev::LATEST) });
        c.ev(&EuEv::HsPacket { t: 0, first: Sym::K, first_dur, sync_ui, dribble: vec![] });
        c
    };
    // a hybrid repeater may consume 8: 24 whole bits are the least
    assert!(hyb(hs_up(1), 23).violations().is_empty());
    assert!(!hyb(hs_up(1), 22).violations().is_empty());
    assert!(hyb(1, 24).violations().is_empty());
    assert!(!hyb(1, 23).violations().is_empty());
    // a partial first bit is not counted as forwarded
    assert!(hs(Sym::K, hs_up(1) - 1, 28, vec![], Rev::LATEST).violations().is_empty());
    assert!(!hs(Sym::K, hs_up(1) - 1, 27, vec![], Rev::LATEST).violations().is_empty());
    assert!(hs(Sym::K, hs_up(1), 27, vec![], Rev::LATEST).violations().is_empty());
    // before the repeater effects ECN a dribble toggle has a whole UI
    assert!(hs(Sym::K, hs_up(1), 28, vec![(Sym::J, hs_up(1))], Rev::BASE).violations().is_empty());
    assert!(!hs(Sym::K, hs_up(1), 28, vec![(Sym::J, hs_up(1) - 1)], Rev::BASE).violations().is_empty());
}

#[test]
fn double_iso_in_counts_outside_one_to_six() {
    let mk = |pids: Vec<u8>| {
        let n = pids.len();
        let mut sizes = vec![1024u16; n];
        if n > 0 {
            sizes[n - 1] = 1;
        }
        let mut c = EusbChecker::new(rep());
        c.ev(&EuEv::IsoIn { t: 0, bcd: 0x0220, pids, sizes });
        c
    };
    assert!(has(&mk(vec![]), "0 transactions"));
    assert!(has(&mk(vec![2, 1, 0, 2, 1, 0, 0]), "7 transactions"));
    assert!(!has(&mk(vec![2, 1, 0, 2, 1, 0]), "transactions"));
}

#[test]
fn duty_and_setup_boundaries_with_exact_ratios() {
    // a 200 000 ps period: 45 percent is 90 000 ps and 55 percent 110 000 ps exactly
    let w = CmWf::nominal();
    let p = 200_000;
    assert!(with_wf(CmWf { period: p, high: 90_000, ..w }).violations().is_empty());
    assert!(with_wf(CmWf { period: p, high: 110_000, ..w }).violations().is_empty());
    assert!(has(&with_wf(CmWf { period: p, high: 89_999, ..w }), "percent"));
    assert!(has(&with_wf(CmWf { period: p, high: 110_001, ..w }), "percent"));
    // a data change exactly at the falling edge is a setup violation (not a hold violation)
    let c = {
        let mut s = Sc::new().wf(CmWf { td: w.high, ..w });
        s.cm(1, true);
        s.run(rep())
    };
    assert!(has(&c, "TSETUP") && !has(&c, "THOLD"), "{}", fmt(&c));
    // a change at the very first rising edge with a high time under 25 ns: setup is violated from the first edge on
    let c = {
        let mut s = Sc::new().wf(CmWf { td: 0, high: 10 * NS, ..w });
        s.cm(1, true);
        s.run(rep())
    };
    // all four data edges of CM.L2 (the 0 to 1 at the first rising edge, the 1 to 0 at the second, the ACK) are judged
    assert_eq!(c.violations().iter().filter(|v| v.to_string().contains("TSETUP")).count(), 4, "{}", fmt(&c));
}

#[test]
fn the_end_of_a_rap_message_sets_the_back_to_back_gap() {
    // a write RAP, then a CM exactly 2 clock periods after its last falling edge, and one ps earlier
    let mk = |extra: i64| {
        let mut s = Sc::new();
        let mut b = cm_bits(15, None, true);
        b.extend(rap_bits(0, 12, 0x5A, 0));
        let end = s.bits(&b);
        s.t = (end as i64 + 2 * s.wf.period as i64 + extra) as Ps;
        s.cm(1, true);
        s.run(rep())
    };
    assert!(mk(0).violations().is_empty(), "{}", fmt(&mk(0)));
    assert_eq!(ids(&mk(-1)), vec!["EUSB-7"]);
    // the same after a malformed (truncated) RAP: the message ends at its last clock
    let mk = |extra: i64| {
        let mut s = Sc::new();
        let mut b = cm_bits(15, None, true);
        b.extend(rap_bits(0, 12, 0x5A, 0)[..8].iter());
        let end = s.bits(&b);
        s.t = (end as i64 + 2 * s.wf.period as i64 + extra) as Ps;
        s.cm(1, true);
        s.run(rep())
    };
    assert!(!ids(&mk(0)).contains(&"EUSB-7"), "{}", fmt(&mk(0)));
    assert!(ids(&mk(-1)).contains(&"EUSB-7"), "{}", fmt(&mk(-1)));
}

#[test]
fn a_read_that_ends_at_the_start_bit_and_the_turnaround_limits() {
    let msg = |b: &[bool]| {
        let mut s = Sc::new();
        s.bits(b);
        fmt(&s.run(rep()))
    };
    let head = |zeros: usize| {
        let mut z = cm_bits(15, None, true);
        z.extend(rap_bits(1, 12, 0, 0)[..8].iter());
        z.extend(std::iter::repeat_n(false, zeros));
        z
    };
    // S is the last clock: the data is truncated, there is a start bit
    let mut z = head(4);
    z.push(true);
    assert!(msg(&z).contains("read data truncated"), "{}", msg(&z));
    // 64 zeros and no start bit: no start bit after 64 (not yet more than 64); 65: more than 64
    assert!(msg(&head(64)).contains("no start bit after 64 turnaround clocks"), "{}", msg(&head(64)));
    assert!(msg(&head(65)).contains("more than 64 clocks (65)"), "{}", msg(&head(65)));
}
