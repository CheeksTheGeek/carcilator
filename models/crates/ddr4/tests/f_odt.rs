// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ODT (JESD79-4C §5): Table 106 states, synchronous ODT latencies, dynamic ODT (Table 111), data termination disable
//! (Table 109), asynchronous ODT, write leveling, self refresh, buffer-disabled power-down, the output pin group.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::features::OdtCause;
use ddr4::{Density, Rule, Width};

const NOM: u16 = 120; // RTT_NOM code 2 = RZQ/2
const PARK: u16 = 40; // RTT_PARK code 3 = RZQ/6
const WR: u16 = 80; // RTT_WR code 4 = RZQ/3

pub fn odt_h(width: Width, nom: u32, park: u32, wr: u32, mrs: &MrSetup) -> Harness {
    let mut h = Harness::with_features(width, Density::Gb8, "DDR4-2400R");
    h.init(mrs);
    h.mrs_set(1, |op| set(op, 1, "RTT_NOM", nom));
    h.mrs_set(5, |op| set(op, 5, "RTT_PARK", park));
    if wr != 0 {
        h.mrs_set(2, |op| set(op, 2, "RTT_WR", wr));
    }
    h.assert_clean();
    h
}

fn st(h: &Harness) -> ddr4::features::OdtState {
    h.dev.odt_state().unwrap()
}

/// DODTLon = DODTLoff = WL - 2 (WL - 3 with a 2 tCK preamble).
fn dodtl(h: &Harness) -> u64 {
    (h.dev.latency().wl() - if h.dev.latency().wpre == 2 { 3 } else { 2 }) as u64
}

#[test]
fn table_106_states() {
    // (RTT_PARK enabled, RTT_NOM enabled, ODT pin high) -> termination.
    let rows: [(bool, bool, bool, u16, OdtCause); 8] = [
        (true, true, true, NOM, OdtCause::Nom),
        (true, true, false, PARK, OdtCause::Park),
        (true, false, true, PARK, OdtCause::Park),
        (true, false, false, PARK, OdtCause::Park),
        (false, true, true, NOM, OdtCause::Nom),
        (false, true, false, 0, OdtCause::Disabled),
        (false, false, true, 0, OdtCause::Disabled),
        (false, false, false, 0, OdtCause::Disabled),
    ];
    for (park, nom, odt, want, cause) in rows {
        for width in [Width::X8, Width::X16] {
            let mut h = odt_h(
                width,
                if nom { 2 } else { 0 },
                if park { 3 } else { 0 },
                0,
                &MrSetup::default(),
            );
            let c = h.tick_ex(Cmd::Des, if odt { Ex::odt(true) } else { Ex::default() });
            // The ODT pin acts DODTLon after it is sampled high (a registered level change).
            let lon = dodtl(&h);
            if odt && nom {
                h.until_x(c + lon - 1);
                h.tick_ex(Cmd::Des, Ex::default());
                assert_eq!(st(&h).dqs[0], if park { PARK } else { 0 }, "before DODTLon");
                h.tick_ex(Cmd::Des, Ex::default());
            } else {
                h.des_x(lon + 2);
            }
            let s = st(&h);
            assert_eq!(
                (s.dq[0], s.dqs[0], s.cause),
                (want, want, cause),
                "park {park} nom {nom} odt {odt} {width:?}"
            );
            if width == Width::X16 {
                assert_eq!((s.dq[1], s.dqs[1]), (want, want));
            } else {
                assert_eq!((s.dq[1], s.dqs[1]), (0, 0));
            }
            let o = h.dev.outputs();
            assert_eq!((o.rtt_dq, o.rtt_dqs), (s.dq, s.dqs), "the output pin group");
            h.assert_clean();
        }
    }
}

#[test]
fn synchronous_latencies_and_the_tadc_window() {
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    let tck = h.tck;
    let lon = dodtl(&h);
    // ODT high: RTT_NOM DODTLon clocks later, within tADC min/max of that edge.
    let c = h.tick_ex(Cmd::Des, Ex::odt(true));
    let t_apply = h.rise_time(c + lon);
    h.until_x(c + lon);
    assert_eq!(st(&h).dqs[0], PARK);
    h.tick_ex(Cmd::Des, Ex::default());
    let s = st(&h);
    assert_eq!((s.dqs[0], s.odt_pin), (NOM, Some(true)));
    let tr = s.transition.expect("a change in progress after the edge");
    let (lo, hi) = h.dev.timings().frac("tADC");
    let want_lo = (lo.unwrap() as u64 * tck).div_ceil(1_000_000);
    let want_hi = (hi.unwrap() as u64 * tck).div_ceil(1_000_000);
    assert_eq!((tr.from, tr.to, tr.since_ps), (PARK, NOM, t_apply));
    assert_eq!(
        (tr.earliest_ps - tr.since_ps, tr.latest_ps - tr.since_ps),
        (want_lo, want_hi)
    );
    // Hold the pulse for ODTH, then ODT low: RTT_PARK DODTLoff clocks later.
    h.des_x(6);
    let c2 = h.tick_ex(Cmd::Des, Ex::odt(false));
    h.until_x(c2 + lon);
    assert_eq!(st(&h).dqs[0], NOM);
    h.tick_ex(Cmd::Des, Ex::default());
    assert_eq!(st(&h).dqs[0], PARK);
    h.assert_clean();
}

fn open_row(h: &mut Harness) {
    h.open(0, 0, 1);
}

#[test]
fn dynamic_odt_windows_follow_table_111() {
    // (2 tCK write preamble, CRC, BC4) -> ODTLcwn - ODTLcnw.
    let cases = [
        (false, false, false, 6),
        (false, false, true, 4),
        (false, true, false, 7),
        (false, true, true, 7),
        (true, false, false, 7),
        (true, false, true, 5),
        (true, true, false, 8),
        (true, true, true, 8),
    ];
    for (p2, crc, bc4, extra) in cases {
        let s = MrSetup {
            wpre2: p2,
            ..MrSetup::default()
        };
        let mut h = odt_h(Width::X8, 2, 3, 4, &s);
        if crc {
            h.mrs_set(2, |op| op | 1 << 12);
        }
        open_row(&mut h);
        // ODT high: RTT_NOM is the base; the write takes over for the window.
        let c0 = h.tick_ex(Cmd::Des, Ex::odt(true));
        let lon = dodtl(&h);
        h.until_x(c0 + lon + 1);
        h.des_x(6);
        let wl = h.dev.latency().wl() as u64;
        let cnw = wl - if p2 { 3 } else { 2 };
        let n = if crc {
            10
        } else if bc4 {
            4
        } else {
            8
        };
        let f = ddr4::features::crc::write_frame(
            Width::X8,
            bc4,
            false,
            &vec![0x55; if bc4 { 4 } else { 8 }],
            &[],
        );
        let beats: Vec<u32> = if crc {
            f.iter().map(|x| x.0).collect()
        } else {
            vec![0x55; n]
        };
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(bc4),
            },
            &beats,
            &WriteOpts::default(),
        );
        h.until_x(w + cnw);
        assert_eq!(st(&h).dqs[0], NOM, "before ODTLcnw");
        h.tick_ex(Cmd::Des, Ex::default());
        let s = st(&h);
        assert_eq!(
            (s.dq[0], s.dqs[0], s.cause),
            (WR, WR, OdtCause::Wr),
            "p2 {p2} crc {crc} bc4 {bc4}: ODTLcnw = WL - {}",
            if p2 { 3 } else { 2 }
        );
        let cwn = cnw + extra;
        h.until_x(w + cwn);
        assert_eq!(
            st(&h).cause,
            OdtCause::Wr,
            "still RTT_WR one clock before ODTLcwn"
        );
        h.tick_ex(Cmd::Des, Ex::default());
        let s = st(&h);
        assert_eq!(
            (s.dqs[0], s.cause),
            (NOM, OdtCause::Nom),
            "p2 {p2} crc {crc} bc4 {bc4}: ODTLcwn = ODTLcnw + {extra}"
        );
        h.des(40);
        h.assert_clean();
    }
}

#[test]
fn reads_disable_the_termination() {
    for (rp2, bc4) in [(false, false), (false, true), (true, false), (true, true)] {
        let s = MrSetup {
            rpre2: rp2,
            bl: if bc4 { 2 } else { 0 },
            ..MrSetup::default()
        };
        let mut h = odt_h(Width::X8, 2, 3, 0, &s);
        open_row(&mut h);
        let c0 = h.tick_ex(Cmd::Des, Ex::odt(true));
        let lon = dodtl(&h);
        h.until_x(c0 + lon + 8);
        assert_eq!(st(&h).dqs[0], NOM);
        let lat = *h.dev.latency();
        let r = h.tick_ex(
            Cmd::Rd {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: None,
            },
            Ex::default(),
        );
        let off = (lat.cl + lat.al + lat.pl) as u64 - if rp2 { 3 } else { 2 };
        let on = off + if bc4 { 4 } else { 6 } + rp2 as u64;
        h.until_x(r + off);
        assert_eq!(st(&h).dqs[0], NOM, "before RODTLoff");
        h.tick_ex(Cmd::Des, Ex::default());
        let s = st(&h);
        assert_eq!(
            (s.dq[0], s.dqs[0], s.cause),
            (0, 0, OdtCause::ReadDisable),
            "rp2 {rp2} bc4 {bc4}: RODTLoff"
        );
        h.until_x(r + on);
        assert_eq!(st(&h).cause, OdtCause::ReadDisable);
        h.tick_ex(Cmd::Des, Ex::default());
        assert_eq!(
            st(&h).dqs[0],
            NOM,
            "RODTLon{} after RODTLoff",
            if bc4 { 4 } else { 8 }
        );
        h.des(40);
        h.assert_clean();
    }
}

#[test]
fn asynchronous_odt_with_the_dll_off() {
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    h.mrs_set(1, |op| op & !1); // DLL off
    let tm = h.dev.timings().clone();
    let c = h.dev.cycle() + 1;
    let t = h.rise_time(c);
    h.tick_ex(Cmd::Des, Ex::odt(true));
    let s = st(&h);
    // The pin acts at the sampling edge; the resistance settles within tAONAS (1..9 ns).
    assert_eq!((s.dqs[0], s.cause), (NOM, OdtCause::Nom));
    let tr = s.transition.unwrap();
    assert_eq!(tr.since_ps, t);
    assert_eq!(tr.earliest_ps - t, tm.t("tAONAS").ps as u64);
    assert_eq!(
        tr.latest_ps - t,
        ddr4::features::max_time(&tm, "tAONAS").unwrap().ps as u64
    );
    h.des_x(8);
    let c = h.dev.cycle() + 1;
    let t = h.rise_time(c);
    h.tick_ex(Cmd::Des, Ex::odt(false));
    let s = st(&h);
    assert_eq!((s.dqs[0], s.cause), (PARK, OdtCause::Park));
    let tr = s.transition.unwrap();
    assert_eq!(tr.earliest_ps - t, tm.t("tAOFAS").ps as u64);
    assert_eq!(
        tr.latest_ps - t,
        ddr4::features::max_time(&tm, "tAOFAS").unwrap().ps as u64
    );
}

/// tAONAS is the turn-on window: it applies when the termination was off (RTT_PARK disabled), where the PARK -> NOM
/// change of `asynchronous_odt_with_the_dll_off` is classified as a change of an already terminated pin.
#[test]
fn asynchronous_turn_on_from_hi_z_uses_taonas() {
    let mut h = odt_h(Width::X8, 2, 0, 0, &MrSetup::default());
    h.mrs_set(1, |op| op & !1); // DLL off
    let tm = h.dev.timings().clone();
    let c = h.dev.cycle() + 1;
    let t = h.rise_time(c);
    h.tick_ex(Cmd::Des, Ex::odt(true));
    let s = st(&h);
    assert_eq!((s.dqs[0], s.cause), (NOM, OdtCause::Nom));
    let tr = s.transition.unwrap();
    assert_eq!(tr.since_ps, t);
    assert_eq!(tr.earliest_ps - t, tm.t("tAONAS").ps as u64);
    assert_eq!(
        tr.latest_ps - t,
        ddr4::features::max_time(&tm, "tAONAS").unwrap().ps as u64
    );
}

#[test]
fn write_leveling_terminates_dqs_only() {
    // Table 39: ODT high with RTT_NOM -> DQS on, DQ off; ODT low with RTT_PARK -> DQS on, DQ off.
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    let op = h.dev.mode_registers().op[1] | 1 << 7;
    let e = h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    h.until_x(e + 30);
    let s = st(&h);
    assert_eq!(
        (s.dq[0], s.dqs[0], s.cause),
        (0, PARK, OdtCause::WriteLeveling),
        "ODT low, RTT_PARK"
    );
    let c = h.tick_ex(Cmd::Des, Ex::odt(true));
    h.until_x(c + dodtl(&h) + 1);
    let s = st(&h);
    assert_eq!((s.dq[0], s.dqs[0]), (0, NOM), "ODT high, RTT_NOM");
    h.assert_clean();
}

#[test]
fn self_refresh_is_hi_z_and_tdqs_follows_dqs() {
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    assert_eq!(st(&h).dqs[0], PARK);
    h.cke = false;
    h.tick_ex(Cmd::Ref { bg0: false }, Ex::default());
    h.des_x(3);
    let s = st(&h);
    assert_eq!((s.dq[0], s.dqs[0], s.cause), (0, 0, OdtCause::SelfRefresh));
    // TDQS (x8, MR1 A11) is terminated like DQS.
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    h.mrs_set(1, |op| op | 1 << 11);
    h.des_x(2);
    assert_eq!(st(&h).tdqs, PARK);
    assert_eq!(h.dev.outputs().rtt_tdqs, PARK);
}

#[test]
fn buffer_disabled_power_down_provides_no_rtt_nom() {
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    h.mrs_set(5, |op| op | 1 << 5);
    let c = h.tick_ex(Cmd::Des, Ex::odt(true));
    h.until_x(c + dodtl(&h) + 8);
    assert_eq!(st(&h).dqs[0], NOM);
    h.cke = false;
    h.tick_ex(Cmd::Des, Ex::default());
    h.des_x(3);
    assert_eq!(
        st(&h).dqs[0],
        PARK,
        "RTT_NOM is not provided in power-down with the ODT buffer off"
    );
    h.assert_clean();
}

#[test]
fn tdodt_rules_are_reported_for_an_mrs_with_odt_high() {
    let mut h = odt_h(Width::X8, 2, 3, 0, &MrSetup::default());
    let c = h.tick_ex(Cmd::Des, Ex::odt(true));
    h.until_x(c + 6);
    let op = set(h.dev.mode_registers().op[1], 1, "RTT_NOM", 3);
    h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    h.des_x(40);
    assert!(h.rules().contains(&Rule::odt_mrs), "{}", h.fmt_viol());
}

/// JESD79-4C §3.3.1 loads MR2 (RTT_WR 120 ohm) before MR1 (DLL enable): an MR1 that was never written is not "DLL off" (found by the
/// LiteDRAM E2E run, whose init follows the JEDEC order and was flagged at MR2).
#[test]
fn rtt_wr_in_mr2_before_mr1_is_not_a_dll_off_violation() {
    use ddr4::rules::Rule;
    let mut h = Harness::with_features(Width::X16, Density::Gb8, "DDR4-1600K");
    let c0 = h.init_with(&MrSetup::default(), &InitKnobs { stop_after_cke: true, ..Default::default() });
    let tm = h.dev.timings().clone();
    h.until((c0 as i64 + tm.t("tXPR").nck) as u64);
    h.tick(Cmd::Mrs { mr: 3, op: 0 });
    h.des(tm.t("tMRD").nck as u64);
    h.tick(Cmd::Mrs { mr: 2, op: 1 << 9 }); // RTT_WR = 120 ohm, MR1 not written yet
    assert!(
        !h.dev.violations().iter().any(|v| v.rule == Rule::mr_combination),
        "{}",
        h.fmt_viol()
    );
}
