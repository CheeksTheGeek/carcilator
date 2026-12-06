// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative and one clean twin per HDMI 2.0 rule of the scrambling / ratio / SCDC / Read Request / 4:2:0 / HF-VSDB slice: `case(rule)` returns the scenario that violates exactly
//! that rule and the minimally different compliant one. The exhaustive `match` makes a rule without a negative a compile error; at-limit and picosecond-exact tests are in
//! `link20_limits.rs`.
mod t20;
use hdmi::edid::{CeaExt, EdidBuilder, Vsdb};
use hdmi::hf_vsdb::{self, HfRule, HfVsdb};
use hdmi::infoframe::Avi;
use hdmi::link20::Cfg20;
use hdmi::rev::Rev;
use hdmi::rules20::{RrRule, ScdcRule, ScrRule, YccRule};
use hdmi::tmds;
use hdmi::{MS, US};
use t20::*;

pub struct Case {
    pub bad: (Tl, Cfg20),
    pub good: (Tl, Cfg20),
}

fn same(bad: Tl, good: Tl) -> Case {
    Case { bad: (bad, cfg()), good: (good, cfg()) }
}

fn avi420(pr: u8, y: u8) -> Avi {
    Avi { y, pr, vic: 97, ..Default::default() }
}

fn rr_setup(tl: &mut Tl) {
    tl.at(0, Ev::Write(0x30, 1)).at(0, Ev::Stop);
}

/// Sink pulls SDA low at `t` (bus idle before), SCL goes low `scl_after` later, the sink releases `release_after` after the START. All times in ps.
fn rr_bus(tl: &mut Tl, t: u64, scl_after: Option<u64>, release_after: u64) {
    tl.at(t.saturating_sub(10 * US), Ev::Bus(true, true, false));
    tl.at(t, Ev::Bus(true, false, true));
    if let Some(s) = scl_after {
        tl.at(t + s, Ev::Bus(false, false, true));
    }
    let idle = scl_after.is_none();
    tl.at(t + release_after, Ev::Bus(idle, idle, false));
}

fn case_scr(r: ScrRule) -> Case {
    let canon = frames(4, Avi::default());
    let good_raw = scramble(&canon, &[0, 1, 2, 3]);
    let fr = first_run(&canon);
    let st = sscp_starts(&canon);
    let good = || base(&good_raw, true, 1);
    match r {
        ScrRule::ScramblingRequired => {
            let mk = |v: u8| {
                let mut tl = Tl::default();
                tl.at(0, Ev::Write(0x20, v)).clocks(MS, 2_900, 8);
                tl
            };
            same(mk(2), mk(3))
        }
        ScrRule::RatioWrong => {
            let mk = |v: u8, p: u64| {
                let mut tl = Tl::default();
                tl.at(0, Ev::Write(0x20, v)).clocks(MS, p, 8);
                tl
            };
            same(mk(3, 20_000), mk(1, 5_000))
        }
        ScrRule::ScrambledWhileOff => same(base(&good_raw, false, 0), good()),
        ScrRule::ScrambleStartLate => {
            let mut bad = base(&canon, true, 1);
            bad.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
            bad.at(200 * MS, Ev::Tick);
            same(bad, good())
        }
        ScrRule::SscpLength => {
            let runs: Vec<(usize, usize)> = std::iter::once((fr, 8)).chain(st.iter().enumerate().map(|(i, s)| (*s, if i == 1 { 7 } else { 8 }))).collect();
            same(base(&scramble_runs(&canon, &runs), true, 1), good())
        }
        ScrRule::SscpChannels => {
            let mut raw = good_raw.clone();
            let i = st[0] + 20;
            let j = (i..raw.len()).find(|&j| raw[j - 1..=j].iter().all(|t| t.iter().all(|c| hdmi::scramble::scv_of(*c).is_some()))).unwrap();
            raw[j][1] = tmds::control(false, false);
            same(base(&raw, true, 1), good())
        }
        ScrRule::SscpPerField => {
            let runs = vec![(fr, 8), (st[0], 8)];
            same(base(&scramble_runs(&canon, &runs), true, 1), good())
        }
        ScrRule::ControlLane => {
            let mut raw = good_raw.clone();
            let j = (st[0] + 20..raw.len()).find(|&j| raw[j - 1..=j].iter().all(|t| t.iter().all(|c| hdmi::scramble::scv_of(*c).is_some()))).unwrap();
            raw[j].swap(1, 2);
            same(base(&raw, true, 1), good())
        }
        ScrRule::IToggle => {
            let mut raw = good_raw.clone();
            let j = (st[0] + 20..raw.len()).find(|&j| raw[j - 1..=j].iter().all(|t| t.iter().all(|c| hdmi::scramble::scv_of(*c).is_some()))).unwrap();
            raw[j][0] = !raw[j][0] & 0x3FF;
            same(base(&raw, true, 1), good())
        }
        ScrRule::VideoBalance => {
            let mut raw = good_raw.clone();
            // a video character inside an active line: the same decoded byte in the other disparity group
            let vg = (st[0]..raw.len()).find(|&j| canon[j] == tmds::VIDEO_GUARD && canon[j + 1] == tmds::VIDEO_GUARD).unwrap();
            let j = (vg + 4..vg + 30).find(|&j| {
                let c = raw[j][1];
                let alt = c ^ 0x2FF;
                tmds::is_video_char(c) && tmds::is_video_char(alt) && tmds::decode_video(alt) == tmds::decode_video(c)
            });
            let j = j.expect("a video character with a second encoding");
            raw[j][1] ^= 0x2FF;
            same(base(&raw, true, 1), good())
        }
        ScrRule::ScramblerDesync => {
            let mut raw = good_raw.clone();
            let vg = (st[0]..raw.len()).find(|&j| canon[j] == tmds::VIDEO_GUARD && canon[j + 1] == tmds::VIDEO_GUARD).unwrap();
            raw[vg] = tmds::VIDEO_GUARD;
            same(base(&raw, true, 1), good())
        }
        ScrRule::RatioResumeEarly | ScrRule::RatioResumeLate => {
            let gap = if r == ScrRule::RatioResumeEarly { 500 * US } else { 150 * MS };
            let mk = |gap: u64| {
                let mut tl = Tl::default();
                tl.at(0, Ev::Write(0x20, 0)).clocks(0, CLK, 10);
                let tw = MS;
                tl.at(tw, Ev::Write(0x20, 2)).at(tw + gap, Ev::Clock);
                tl
            };
            same(mk(gap), mk(2 * MS))
        }
        ScrRule::StatusEarly => {
            let mk = |v: u8| {
                let mut tl = Tl::default();
                tl.at(0, Ev::Write(0x20, 1)).at(MS, Ev::Read(0x21, v));
                tl
            };
            same(mk(1), mk(0))
        }
        ScrRule::StatusMissing => {
            let mut bad = base(&good_raw, true, 1);
            bad.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
            let end = MS + good_raw.len() as u64 * CLK;
            bad.at(end, Ev::Read(0x21, 0));
            same(bad, good())
        }
        ScrRule::StatusStale => {
            let mut bad = base(&good_raw, true, 1);
            bad.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
            let end = MS + good_raw.len() as u64 * CLK;
            bad.at(end + 3 * frame_len() as u64 * CLK, Ev::Read(0x21, 1));
            let mut good = base(&good_raw, true, 1);
            good.ev.retain(|e| !matches!(e.2, Ev::Read(0x21, _)));
            good.at(end + 3 * frame_len() as u64 * CLK, Ev::Read(0x21, 0));
            same(bad, good)
        }
        ScrRule::StatusWhileOff => {
            let mk = |v: u8| {
                let mut tl = Tl::default();
                tl.at(0, Ev::Write(0x20, 0)).at(MS, Ev::Read(0x21, v));
                tl
            };
            same(mk(1), mk(0))
        }
    }
}

fn case_scdc(r: ScdcRule) -> Case {
    let _rd = |tl: &mut Tl, t: u64, o: u8, v: u8| {
        tl.at(t, Ev::Read(o, v)).at(t, Ev::Stop);
    };
    let mk1 = |f: &dyn Fn(&mut Tl, u8), bad: u8, good: u8| {
        let (mut a, mut b) = (Tl::default(), Tl::default());
        f(&mut a, bad);
        f(&mut b, good);
        same(a, b)
    };
    match r {
        ScdcRule::AccessWithoutScdc => {
            let mut tl = Tl::default();
            tl.at(0, Ev::Write(0x20, 1));
            let mut c = same(tl.clone(), tl);
            c.bad.1.hf = None;
            c
        }
        ScdcRule::SinkVersion => mk1(&|tl, v| tl.at(MS, Ev::Read(0x01, v)).end = MS, 2, 1),
        ScdcRule::SourceVersionValue => mk1(&|tl, v| tl.at(MS, Ev::Write(0x02, v)).end = MS, 2, 1),
        ScdcRule::ReservedRead => mk1(&|tl, v| tl.at(MS, Ev::Read(0x03, v)).end = MS, 5, 0),
        ScdcRule::VersionReset => mk1(
            &|tl, v| {
                tl.at(0, Ev::Write(0x02, 1)).at(MS, Ev::Hpd(false)).at(101 * MS, Ev::Hpd(true)).at(102 * MS, Ev::Read(0x02, v));
            },
            1,
            0,
        ),
        ScdcRule::FlagClear => {
            let mk = |raise: bool| {
                let mut tl = Tl::default();
                tl.at(MS, Ev::Write(0x10, 1));
                if raise {
                    tl.at(2 * MS, Ev::Raise(1));
                }
                tl.at(3 * MS, Ev::Read(0x10, 1));
                tl
            };
            same(mk(false), mk(true))
        }
        ScdcRule::PollingRate => {
            let mk = |last: u64| {
                let canon = frames(4, Avi::default());
                let raw = scramble(&canon, &[0, 1, 2, 3]);
                let mut tl = Tl::default();
                tl.at(0, Ev::Write(0x20, 1));
                tl.chars(MS, CLK, &raw);
                tl.poll(5 * MS, last, 100 * MS);
                tl.at(5 * MS + 260 * MS, Ev::Tick);
                tl
            };
            same(mk(5 * MS), mk(300 * MS))
        }
        ScdcRule::FlagsWriteBack => {
            let mk = |wb: bool| {
                let mut tl = Tl::default();
                tl.at(MS, Ev::Raise(2)).at(2 * MS, Ev::Read(0x10, 2));
                if wb {
                    tl.at(3 * MS, Ev::Write(0x10, 2));
                }
                tl.at(4 * MS, Ev::Read(0x10, if wb { 0 } else { 2 }));
                tl
            };
            let mut c = same(mk(false), mk(true));
            // the stuck flag is read again without a write: only the write-back rule applies (the sink raised it at 1 ms and it is still set)
            c.bad.0.at(0, Ev::Tick);
            c
        }
        ScdcRule::ResetOnHpd => mk1(
            &|tl, v| {
                tl.at(0, Ev::Write(0x20, 1)).at(MS, Ev::Hpd(false)).at(101 * MS, Ev::Hpd(true)).at(102 * MS, Ev::Read(0x20, v));
            },
            1,
            0,
        ),
        ScdcRule::ResetOn5v => mk1(
            &|tl, v| {
                tl.at(0, Ev::Write(0x20, 3)).at(MS, Ev::P5v(false)).at(2 * MS, Ev::P5v(true)).at(3 * MS, Ev::Read(0x20, v));
            },
            3,
            0,
        ),
        ScdcRule::CedChecksum => {
            let mk = |last: u8| {
                let mut tl = Tl::default();
                for (i, v) in [1u8, 0x80, 0, 0, 0, 0, last].iter().enumerate() {
                    tl.at(MS, Ev::Read(0x50 + i as u8, *v));
                }
                tl.at(MS, Ev::Stop);
                tl
            };
            same(mk(0), mk(0x7F))
        }
        ScdcRule::CedClearOnRead => {
            let mk = |err: bool| {
                let mut tl = Tl::default();
                for t in [MS, 5 * MS] {
                    if t == 5 * MS && err {
                        tl.at(3 * MS, Ev::CedErr(1));
                    }
                    for (i, v) in [1u8, 0x80, 0, 0, 0, 0, 0x7F].iter().enumerate() {
                        tl.at(t, Ev::Read(0x50 + i as u8, *v));
                    }
                    tl.at(t, Ev::Stop);
                }
                tl
            };
            same(mk(false), mk(true))
        }
        ScdcRule::CedUpdate => mk1(&|tl, v| tl.at(MS, Ev::CedErr(5)).at(2 * MS, Ev::Read(0x10, v)).end = 2 * MS, 0, 2),
        ScdcRule::StatusUpdate => mk1(&|tl, v| tl.at(MS, Ev::StatusChange).at(2 * MS, Ev::Read(0x10, v)).end = 2 * MS, 0, 1),
        ScdcRule::RrEnableWithoutCapable => {
            let mut tl = Tl::default();
            tl.at(MS, Ev::Write(0x30, 1));
            let mut c = same(tl.clone(), tl);
            c.bad.1.hf.as_mut().unwrap().rr_capable = false;
            c
        }
        ScdcRule::TestOnlyBit => {
            let mut tl = Tl::default();
            tl.at(MS, Ev::Write(0x30, 2));
            let mut c = same(tl.clone(), tl);
            c.good.1.test_equipment = true;
            c
        }
    }
}

fn case_rr(r: RrRule) -> Case {
    let ok_start = 5 * MS;
    let mut good = Tl::default();
    rr_setup(&mut good);
    good.at(MS, Ev::Raise(1));
    rr_bus(&mut good, ok_start, Some(US), 2 * US);
    match r {
        RrRule::StartBusy => {
            let mut bad = Tl::default();
            rr_setup(&mut bad);
            bad.at(MS, Ev::Raise(1));
            bad.at(ok_start, Ev::Bus(true, true, false));
            bad.at(ok_start + US, Ev::Bus(true, false, true));
            bad.at(ok_start + 2 * US, Ev::Bus(false, false, true));
            bad.at(ok_start + 3 * US, Ev::Bus(false, false, false));
            same(bad, good)
        }
        RrRule::ReleaseLate => {
            let mut bad = Tl::default();
            rr_setup(&mut bad);
            bad.at(MS, Ev::Raise(1));
            bad.at(ok_start - 10 * US, Ev::Bus(true, true, false));
            bad.at(ok_start, Ev::Bus(true, false, true));
            bad.at(ok_start + US, Ev::Bus(false, false, true));
            bad.at(ok_start + US + 3_450_000 + 1, Ev::Bus(false, false, true));
            bad.at(ok_start + 10 * US, Ev::Bus(false, false, false));
            same(bad, good)
        }
        RrRule::TimeoutLate => {
            let mk = |rel: u64| {
                let mut tl = Tl::default();
                rr_setup(&mut tl);
                tl.at(MS, Ev::Raise(1));
                tl.at(ok_start - 10 * US, Ev::Bus(true, true, false));
                tl.at(ok_start, Ev::Bus(true, false, true));
                tl.at(ok_start + rel, Ev::Bus(true, true, false));
                tl
            };
            same(mk(MS + 1), mk(MS))
        }
        RrRule::RetryEarly => {
            let mk = |retry: u64| {
                let mut tl = Tl::default();
                rr_setup(&mut tl);
                tl.at(MS, Ev::Raise(1));
                tl.at(ok_start - 10 * US, Ev::Bus(true, true, false));
                tl.at(ok_start, Ev::Bus(true, false, true));
                tl.at(ok_start + MS, Ev::Bus(true, true, false));
                let r2 = ok_start + MS + retry;
                tl.at(r2 - 10 * US, Ev::Bus(true, true, false));
                tl.at(r2, Ev::Bus(true, false, true));
                tl.at(r2 + US, Ev::Bus(false, false, true));
                tl.at(r2 + 2 * US, Ev::Bus(false, false, false));
                tl
            };
            same(mk(5 * MS), mk(10 * MS))
        }
        RrRule::RequestDisabled => {
            let mut bad = Tl::default();
            bad.at(MS, Ev::Raise(1));
            rr_bus(&mut bad, ok_start, Some(US), 2 * US);
            same(bad, good)
        }
        RrRule::TestRequestEarly | RrRule::TestRequestLate => {
            let mk = |at: u64| {
                let mut tl = Tl::default();
                rr_setup(&mut tl);
                tl.at(MS, Ev::Write(0xC0, 0x80 | 10)).at(MS, Ev::Stop);
                rr_bus(&mut tl, MS + at, Some(US), 2 * US);
                tl
            };
            if r == RrRule::TestRequestEarly { same(mk(10 * MS - 600 * US), mk(10 * MS)) } else { same(mk(12 * MS + 1_000_000), mk(10 * MS)) }
        }
        RrRule::NoRequest => {
            let mut bad = Tl::default();
            rr_setup(&mut bad);
            bad.at(MS, Ev::Raise(1)).at(40 * MS, Ev::Tick);
            same(bad, good)
        }
    }
}

fn case_ycc(r: YccRule) -> Case {
    let mk = |avi: Avi, f: &dyn Fn(&mut hdmi::source::SourceCfg), c: &dyn Fn(&mut Cfg20)| {
        let canon = frames_cfg(3, |s| {
            s.avi = Some(avi);
            f(s);
        });
        let mut tl = Tl::default();
        tl.chars(MS, 3_000, &canon).clocks(MS, 3_000, 10);
        let mut cf = cfg();
        cf.sends_420 = true;
        cf.pixel_clock_hz = Some(666_000_000);
        c(&mut cf);
        (tl, cf)
    };
    let nf = |_: &mut hdmi::source::SourceCfg| {};
    let nc = |_: &mut Cfg20| {};
    let good = mk(avi420(0, 3), &nf, &nc);
    match r {
        YccRule::PixelClock => Case { bad: mk(avi420(0, 3), &nf, &|c| c.pixel_clock_hz = Some(589_999_999)), good },
        YccRule::NoRepetition => Case { bad: mk(avi420(1, 3), &|s| s.pr = 1, &nc), good },
        YccRule::Signalling => Case { bad: mk(avi420(0, 0), &nf, &nc), good },
        YccRule::DeepColor => Case {
            bad: mk(avi420(0, 3), &|s| {
                s.depth = hdmi::deepcolor::Depth::D30;
                s.gcp = true;
            }, &|c| {
                c.depth_bits = 30;
                c.hf.as_mut().unwrap().dc_30_420 = false;
            }),
            good: mk(avi420(0, 3), &|s| {
                s.depth = hdmi::deepcolor::Depth::D30;
                s.gcp = true;
            }, &|c| c.depth_bits = 30),
        },
        YccRule::DepthAccurate => Case {
            bad: mk(avi420(0, 3), &|s| {
                s.gcp = true;
                s.gcp_cd24 = true;
            }, &|c| c.depth_bits = 30),
            good: mk(avi420(0, 3), &|s| {
                s.depth = hdmi::deepcolor::Depth::D30;
                s.gcp = true;
            }, &|c| c.depth_bits = 30),
        },
        YccRule::Progressive => Case { bad: mk(avi420(0, 3), &nf, &|c| c.interlaced = true), good },
    }
}

fn run(c: &(Tl, Cfg20)) -> Vec<String> {
    c.0.run(c.1.clone()).ids()
}

fn check_case(id: &str, c: Case) {
    let g = run(&c.good);
    assert!(g.is_empty(), "{id}: the clean twin reports {g:?}");
    let b = run(&c.bad);
    assert_eq!(b, vec![id.to_string()], "{id}: the negative must be caught by exactly its own rule: {:?}", c.bad.0.run(c.bad.1.clone()).reports);
}

#[test]
fn every_scrambling_rule_has_a_negative_caught_by_exactly_that_rule() {
    for r in ScrRule::ALL {
        check_case(r.id(), case_scr(*r));
    }
}

#[test]
fn every_scdc_rule_has_a_negative_caught_by_exactly_that_rule() {
    for r in ScdcRule::ALL {
        check_case(r.id(), case_scdc(*r));
    }
}

#[test]
fn every_read_request_rule_has_a_negative_caught_by_exactly_that_rule() {
    for r in RrRule::ALL {
        check_case(r.id(), case_rr(*r));
    }
}

#[test]
fn every_420_rule_has_a_negative_caught_by_exactly_that_rule() {
    for r in YccRule::ALL {
        check_case(r.id(), case_ycc(*r));
    }
}

fn edid_with(h: HfVsdb) -> Vec<u8> {
    let mut e = EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], ..Default::default() });
    let mut c: CeaExt = e.cea.take().unwrap();
    c.extra_blocks.push(h.block());
    e.cea = Some(c);
    e.build()
}

#[test]
fn every_hf_vsdb_rule_has_a_negative_caught_by_exactly_that_rule() {
    let good = || {
        let mut h = HfVsdb::scdc();
        h.max_tmds_char_rate = 120;
        h.lte_340_scramble = true;
        h.rr_capable = true;
        h
    };
    assert!(hf_vsdb::check(&edid_with(good()), Rev::V20).is_empty());
    for r in HfRule::ALL {
        let mut h = good();
        match r {
            HfRule::Framing => {
                h.length = Some(5);
                h.max_tmds_char_rate = 0;
                h.lte_340_scramble = false;
                h.rr_capable = false;
            }
            HfRule::Version => h.version = 2,
            HfRule::ScdcDependent => {
                h.scdc_present = false;
                h.max_tmds_char_rate = 0;
            }
            HfRule::RateConsistency => {
                h.max_frl_rate = 2;
                h.max_tmds_char_rate = 100;
            }
            HfRule::Table105 => {
                h.max_tmds_char_rate = 0;
                h.dc_30_420 = true;
            }
        }
        h.version = if *r == HfRule::Version { 2 } else { 1 };
        let ids: Vec<&str> = hf_vsdb::check(&edid_with(h), Rev::V20).iter().map(|v| v.rule.id()).collect();
        assert_eq!(ids, vec![r.id()], "{}", r.id());
    }
    // the 1.4 revision does not apply any of them
    let mut h = good();
    h.version = 2;
    assert!(hf_vsdb::check(&edid_with(h), Rev::V14).is_empty());
}

#[test]
fn the_clean_scenario_has_no_report() {
    let (tl, _) = clean();
    let l = tl.run(cfg());
    assert!(l.ids().is_empty(), "{:?} {:?}", l.ids(), l.reports);
    assert!(l.descr.sscps.len() >= 4);
    assert!(l.descr.scrambled);
}
