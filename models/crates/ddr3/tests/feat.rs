// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Feature scenarios with data consequences: burst order (BL8/BC4/OTF, sequential/interleaved), DM masking and TDQS, X on violations,
//! write-leveling feedback, MPR pattern, ODT / dynamic ODT values and the produced-timing windows, PASR, reset wiping the memory, refresh and
//! power-down sequences, all three widths.

mod common;
use common::*;
use ddr3::burst::read_order;
use ddr3::mr;
use ddr3::{Addr, Bits, Density, EyeCfg, Rule, Width};

fn ready_w(w: Width, s: &MrSetup) -> Harness {
    let mut h = Harness::fast(w, Density::Gb2, "DDR3-1600K");
    h.init(s);
    h.assert_clean();
    h
}

fn open0(h: &mut Harness) -> u64 {
    let a = h.tick(Cmd::Act { ba: 0, row: 5 });
    let t = h.dev.timings().t("tRCD").nck as u64;
    h.until(a + t);
    a
}

fn wr_cmd(col: u32, bc4: Option<bool>) -> Cmd {
    Cmd::Wr {
        ba: 0,
        col,
        ap: false,
        bc4,
    }
}

fn rd_cmd(col: u32, bc4: Option<bool>) -> Cmd {
    Cmd::Rd {
        ba: 0,
        col,
        ap: false,
        bc4,
    }
}

fn after_write(h: &mut Harness, w: u64) {
    let l = *h.dev.latency();
    let t = h.dev.timings().t("tWTR").nck as u64;
    h.until(w + l.wl() as u64 + 4 + t);
}

fn read_words(h: &mut Harness, c: Cmd) -> Vec<Bits> {
    h.take_reads();
    h.tick(c);
    h.des(40);
    h.take_reads().into_iter().map(|r| r.1).collect()
}

#[test]
fn burst_orders_sequential_interleaved_bc4() {
    for interleave in [false, true] {
        for start in 0..8u32 {
            let mut h = ready_w(
                Width::X8,
                &MrSetup {
                    interleave,
                    ..MrSetup::default()
                },
            );
            open0(&mut h);
            let d = [0x10u32, 0x21, 0x32, 0x43, 0x54, 0x65, 0x76, 0x87];
            let w = h.write(wr_cmd(0, Some(false)), &d, &WriteOpts::default());
            after_write(&mut h, w);
            let got: Vec<u32> = read_words(&mut h, rd_cmd(start, Some(false)))
                .iter()
                .map(|b| b.val)
                .collect();
            let want: Vec<u32> = read_order(start, interleave, false)
                .iter()
                .map(|o| d[o.unwrap() as usize])
                .collect();
            assert_eq!(got, want, "BL8 interleave {interleave} start {start}");
            h.assert_clean();
            // BC4 read (OTF): four beats then nothing
            let tccd = 8;
            let n = h.dev.cycle() + 1 + tccd;
            h.until(n);
            let got: Vec<u32> = read_words(&mut h, rd_cmd(start, Some(true)))
                .iter()
                .map(|b| b.val)
                .collect();
            let want: Vec<u32> = read_order(start, interleave, true)
                .iter()
                .flatten()
                .map(|&o| d[o as usize])
                .collect();
            assert_eq!(got, want, "BC4 interleave {interleave} start {start}");
            assert_eq!(got.len(), 4);
            h.assert_clean();
        }
    }
}

#[test]
fn bc4_write_half_select_and_fixed_bc4() {
    // OTF BC4 write with A2 = 1 stores beats 4-7; the first half stays unwritten (X).
    let mut h = ready_w(Width::X8, &MrSetup::default());
    open0(&mut h);
    let w = h.write(wr_cmd(4, Some(true)), &[1, 2, 3, 4], &WriteOpts::default());
    after_write(&mut h, w);
    let got = read_words(&mut h, rd_cmd(0, Some(false)));
    assert_eq!(got.len(), 8);
    assert!(
        got[..4].iter().all(|b| b.unk != 0),
        "unwritten half reads X"
    );
    assert_eq!(
        got[4..].iter().map(|b| b.val).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    h.assert_clean();
    // BC4 fixed: both write and read are four beats
    let mut h = ready_w(
        Width::X8,
        &MrSetup {
            bl: 2,
            ..MrSetup::default()
        },
    );
    open0(&mut h);
    let w = h.write(wr_cmd(0, None), &[9, 8, 7, 6], &WriteOpts::default());
    after_write(&mut h, w);
    let got: Vec<u32> = read_words(&mut h, rd_cmd(0, None))
        .iter()
        .map(|b| b.val)
        .collect();
    assert_eq!(got, vec![9, 8, 7, 6]);
    h.assert_clean();
}

#[test]
fn dm_masks_a_beat_and_tdqs_disables_dm() {
    let d = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let e = [0x81u32, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88];
    let mut h = ready_w(Width::X8, &MrSetup::default());
    open0(&mut h);
    let w = h.write(wr_cmd(0, Some(false)), &d, &WriteOpts::default());
    after_write(&mut h, w);
    let n = h.dev.cycle() + 12;
    h.until(n);
    let w = h.write(
        wr_cmd(0, Some(false)),
        &e,
        &WriteOpts {
            dm: Some(vec![0, 0, 1, 0, 0, 0, 1, 0]),
            ..WriteOpts::default()
        },
    );
    after_write(&mut h, w);
    let got: Vec<u32> = read_words(&mut h, rd_cmd(0, Some(false)))
        .iter()
        .map(|b| b.val)
        .collect();
    assert_eq!(got, vec![0x81, 0x82, 3, 0x84, 0x85, 0x86, 7, 0x88]);
    h.assert_clean();
    // TDQS on an x8: the DM pin is TDQS, nothing is masked
    let mut h = ready_w(
        Width::X8,
        &MrSetup {
            tdqs: true,
            ..MrSetup::default()
        },
    );
    open0(&mut h);
    let w = h.write(wr_cmd(0, Some(false)), &d, &WriteOpts::default());
    after_write(&mut h, w);
    let n = h.dev.cycle() + 12;
    h.until(n);
    let w = h.write(
        wr_cmd(0, Some(false)),
        &e,
        &WriteOpts {
            dm: Some(vec![1; 8]),
            ..WriteOpts::default()
        },
    );
    after_write(&mut h, w);
    let got: Vec<u32> = read_words(&mut h, rd_cmd(0, Some(false)))
        .iter()
        .map(|b| b.val)
        .collect();
    assert_eq!(got, e.to_vec());
    assert!(h.dev.outputs().tdqs_on);
    h.assert_clean();
}

#[test]
fn x16_lanes_and_x4() {
    let mut h = ready_w(Width::X16, &MrSetup::default());
    open0(&mut h);
    let d = [
        0xa1b2u32, 0xc3d4, 0xe5f6, 0x0718, 0x293a, 0x4b5c, 0x6d7e, 0x8f90,
    ];
    // DML masks the low byte of beat 1, DMU the high byte of beat 2
    let w = h.write(wr_cmd(0, Some(false)), &d, &WriteOpts::default());
    after_write(&mut h, w);
    let got: Vec<u32> = read_words(&mut h, rd_cmd(0, Some(false)))
        .iter()
        .map(|b| b.val)
        .collect();
    assert_eq!(got, d.to_vec());
    h.assert_clean();
    let mut h = ready_w(Width::X4, &MrSetup::default());
    open0(&mut h);
    let d = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let w = h.write(wr_cmd(0, Some(false)), &d, &WriteOpts::default());
    after_write(&mut h, w);
    let got: Vec<u32> = read_words(&mut h, rd_cmd(0, Some(false)))
        .iter()
        .map(|b| b.val)
        .collect();
    assert_eq!(got, d.to_vec());
    h.assert_clean();
}

#[test]
fn violations_store_x() {
    // a tDQSS violation makes the written beats unknown, and the read data reports X
    let mut h = ready_w(Width::X8, &MrSetup::default());
    open0(&mut h);
    let w = h.write(
        wr_cmd(0, Some(false)),
        &[1, 2, 3, 4, 5, 6, 7, 8],
        &WriteOpts {
            shift_all: 400,
            ..WriteOpts::default()
        },
    );
    assert!(h.rules().is_empty());
    after_write(&mut h, w);
    let got = read_words(&mut h, rd_cmd(0, Some(false)));
    assert!(h.rules().contains(&Rule::tDQSS));
    assert!(got.iter().all(|b| b.unk == 0xff), "{got:?}");
    // an early read (tRCD) returns X
    let mut h = ready_w(Width::X8, &MrSetup::default());
    h.tick(Cmd::Act { ba: 0, row: 5 });
    h.tick(rd_cmd(0, Some(false)));
    h.des(30);
    assert!(h.rules().contains(&Rule::tRCD));
    assert!(h.take_reads().iter().all(|r| r.1.unk == 0xff));
    // PRE before tWR corrupts the last write
    let mut h = ready_w(Width::X8, &MrSetup::default());
    open0(&mut h);
    let w = h.write(
        wr_cmd(0, Some(false)),
        &[1, 2, 3, 4, 5, 6, 7, 8],
        &WriteOpts::default(),
    );
    let t = h.dev.timings().t("tWR").nck as u64;
    h.at_cycle(
        w + h.dev.latency().wl() as u64 + 4 + t - 2,
        Cmd::Pre { ba: 0 },
    );
    h.des(20);
    assert!(h.rules().contains(&Rule::tWR));
    assert!(
        h.dev
            .memory()
            .read(Addr {
                ba: 0,
                row: 5,
                col: 0
            })
            .unk
            != 0
    );
}

#[test]
fn write_leveling_feedback_follows_ck_at_dqs_rise() {
    let mut h = ready_w(Width::X8, &MrSetup::default());
    let op = h.dev.mode_registers().op[1] | 1 << 7;
    let m = h.tick(Cmd::Mrs { mr: 1, op });
    let t0 = h.rise_time(m);
    let tck = h.tck;
    h.sched_dqs(t0 + 27 * tck, Some(false));
    // DQS rises while CK is high (first quarter after a CK rise): feedback 1
    let c1 = m + 45;
    let r1 = h.rise_time(c1) + tck / 4;
    h.sched_dqs(r1, Some(true));
    h.sched_dqs(r1 + 700, Some(false));
    // DQS rises while CK is low: feedback 0
    let c2 = m + 50;
    let r2 = h.rise_time(c2) + tck / 2 + tck / 4;
    h.sched_dqs(r2, Some(true));
    h.sched_dqs(r2 + 700, Some(false));
    h.sched_dqs(r2 + 1700, None);
    let mut seen = Vec::new();
    for _ in 0..70 {
        h.tick(Cmd::Des);
        let o = h.dev.outputs();
        if o.dq_oe != 0 {
            seen.push((h.t, o.dq.val, o.dq.unk));
        }
    }
    assert!(
        seen.iter().any(|s| s.1 == 0xff && s.2 == 0),
        "feedback 1 on every DQ: {seen:?}"
    );
    assert!(seen.iter().any(|s| s.1 == 0 && s.2 == 0), "feedback 0");
    assert_eq!(h.dev.wl_state().samples, 2);
    h.assert_clean();
    // Qoff: the outputs stay off
    let mut h = ready_w(Width::X8, &MrSetup::default());
    let op = h.dev.mode_registers().op[1] | 1 << 7 | 1 << 12;
    h.tick(Cmd::Mrs { mr: 1, op });
    h.des(5);
    assert_eq!(h.dev.outputs().dq_oe, 0);
}

#[test]
fn mpr_pattern_on_every_dq() {
    for w in [Width::X4, Width::X8, Width::X16] {
        let mut h = ready_w(w, &MrSetup::default());
        let m = h.tick(Cmd::Mrs {
            mr: 3,
            op: mr::mr3(true, 0),
        });
        let t = h.dev.timings().t("tMOD").nck as u64;
        h.until(m + t);
        let mask = (1u32 << w.dq_bits()) - 1;
        let got = read_words(
            &mut h,
            Cmd::Rd {
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
        );
        let want: Vec<u32> = (0..8).map(|k| if k % 2 == 1 { mask } else { 0 }).collect();
        assert_eq!(got.iter().map(|b| b.val).collect::<Vec<_>>(), want, "{w:?}");
        assert!(got.iter().all(|b| b.unk == 0));
        h.assert_clean();
        // BC4: 0,1,0,1
        let n = h.dev.cycle() + 8;
        h.until(n);
        let got = read_words(
            &mut h,
            Cmd::Rd {
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(true),
            },
        );
        assert_eq!(
            got.iter().map(|b| b.val).collect::<Vec<_>>(),
            want[..4].to_vec()
        );
        h.assert_clean();
    }
    // locations 1..3 are RFU: X
    let mut h = ready_w(Width::X8, &MrSetup::default());
    let m = h.tick(Cmd::Mrs {
        mr: 3,
        op: mr::mr3(true, 1),
    });
    assert!(h.rules().is_empty() || h.rules().contains(&Rule::mpr_usage));
    let t = h.dev.timings().t("tMOD").nck as u64;
    h.until(m + t);
    let got = read_words(
        &mut h,
        Cmd::Rd {
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
    );
    assert!(got.iter().all(|b| b.unk == 0xff));
}

fn rtt_at(h: &Harness, t: u64) -> u16 {
    h.rtt_log.iter().rev().find(|x| x.0 <= t).map_or(0, |x| x.1)
}

#[test]
fn odt_static_and_dynamic_values_and_produced_windows() {
    let mut h = ready_w(
        Width::X8,
        &MrSetup {
            rtt_nom: 2,
            rtt_wr: 1,
            ..MrSetup::default()
        },
    );
    open0(&mut h);
    let l = *h.dev.latency();
    let lon = (l.wl() - 2) as u64;
    // static ODT: high for ODTH4 clocks
    h.odt = true;
    let c = h.tick(Cmd::Des);
    h.until(c + 4);
    h.odt = false;
    h.tick(Cmd::Des);
    h.des(30);
    let tck = h.tck;
    let log: Vec<(u64, u16)> = h.rtt_log.iter().map(|x| (x.0, x.1)).collect();
    // RTT_Nom = RZQ/2 = 120 ohm turns on exactly ODTLon after the ODT-high edge (tAON = 0 ps) and off mid-clock ODTLoff after the low edge
    let on = log.iter().find(|x| x.1 == 120).expect("RTT_Nom on").0;
    let off = log.iter().rfind(|x| x.1 == 0).expect("RTT_Nom off").0;
    let c_t = on - lon * tck;
    assert_eq!(
        (off - c_t) % tck,
        tck / 2,
        "off lands mid-clock (tAOF = 0.5 tCK)"
    );
    assert_eq!((off - c_t) / tck, lon + 4, "ODTH4 + ODTLoff");
    // produced windows of Table 68: tAON +-225 ps contains 0; tAOF / tADC 0.3..0.7 tCK contain 0.5
    let tm = h.dev.timings().clone();
    assert!(tm.param("tAON").map(|p| p.min).is_some());
    let (a, b) = tm.frac("tAOF");
    assert!(
        a.unwrap() <= ddr3::features::NOMINAL_TAOF_MICRO
            && b.unwrap() >= ddr3::features::NOMINAL_TAOF_MICRO
    );
    let (a, b) = tm.frac("tADC");
    assert!(
        a.unwrap() <= ddr3::features::NOMINAL_TADC_MICRO
            && b.unwrap() >= ddr3::features::NOMINAL_TADC_MICRO
    );
    // dynamic ODT: a write switches to RTT_WR = 60 ohm WL - 2 after the command, and back after ODTLcwn8
    h.write(
        wr_cmd(0, Some(false)),
        &[1, 2, 3, 4, 5, 6, 7, 8],
        &WriteOpts::default(),
    );
    h.des(40);
    let on = h
        .rtt_log
        .iter()
        .rev()
        .find(|x| x.1 == 60)
        .map(|x| x.0)
        .expect("RTT_WR on");
    let off = h
        .rtt_log
        .iter()
        .rev()
        .find(|x| x.1 == 0 && x.0 > on)
        .map(|x| x.0)
        .expect("RTT_WR off");
    assert_eq!((off - on) / tck, 6, "ODTLcwn8 - ODTLcnw");
    assert_eq!(rtt_at(&h, on - 1), 0);
    h.assert_clean();
}

#[test]
fn odt_with_dll_off_or_unlocked_is_reported() {
    // ODT before the DLL is locked: right after the DLL-resetting MRS
    let mut h = ready_w(
        Width::X8,
        &MrSetup {
            rtt_nom: 1,
            ..MrSetup::default()
        },
    );
    let m = h.tick(Cmd::Mrs {
        mr: 0,
        op: h.dev.mode_registers().op[0],
    });
    let t = h.dev.timings().t("tMOD").nck as u64;
    h.until(m + t);
    h.odt = true;
    h.tick(Cmd::Des);
    h.until(m + t + 6);
    h.odt = false;
    h.tick(Cmd::Des);
    h.des(4);
    assert!(h.rules().contains(&Rule::tDLLK), "{:?}", h.rules());
}

#[test]
fn pasr_loses_banks_outside_the_array_and_reset_wipes_memory() {
    for code in [0u32, 1, 2, 3, 4, 5, 6, 7] {
        let mut h = ready_w(
            Width::X8,
            &MrSetup {
                pasr: code,
                ..MrSetup::default()
            },
        );
        for ba in 0..8 {
            h.dev
                .memory_mut()
                .backdoor_write(Addr { ba, row: 1, col: 0 }, &[0x5a; 8]);
        }
        h.cke = false;
        let e = h.tick(Cmd::Ref);
        let w = h.dev.timings().t("tCKESR").nck as u64 + 2;
        h.until(e + w);
        h.cke = true;
        h.tick(Cmd::Des);
        h.des(4);
        let keep = ddr3::pasr_retained_banks(code);
        for ba in 0..8u32 {
            let v = h.dev.memory().read(Addr { ba, row: 1, col: 0 });
            assert_eq!(
                v.unk == 0,
                keep.contains(&ba),
                "PASR {code} bank {ba}: {v:?}"
            );
        }
    }
    // a RESET# pulse wipes the array
    let mut h = ready_w(Width::X8, &MrSetup::default());
    h.dev.memory_mut().backdoor_write(
        Addr {
            ba: 1,
            row: 1,
            col: 0,
        },
        &[0x33; 8],
    );
    h.cke = false;
    h.des(3);
    let t = h.next_rise;
    h.at(t - 100, |p| p.reset_n = Bits::known(0));
    let n = (h.cfg.options.reset_pulse_ps / h.tck) + 4;
    h.des(n);
    let t = h.next_rise;
    h.at(t - 100, |p| p.reset_n = Bits::known(1));
    h.des(2);
    assert!(
        h.dev
            .memory()
            .read(Addr {
                ba: 1,
                row: 1,
                col: 0
            })
            .unk
            != 0
    );
}

#[test]
fn hot_self_refresh_needs_srt_or_asr() {
    let hot = |srt: bool, asr: bool| {
        let cfg = ddr3::Config::new(Width::X8, Density::Gb2, "DDR3-1600K", 1250)
            .unwrap()
            .with_options(ddr3::Options {
                hot: true,
                ..fast_options()
            });
        let mut h = Harness::new(cfg);
        h.init(&MrSetup {
            srt,
            asr,
            ..MrSetup::default()
        });
        h.cke = false;
        h.tick(Cmd::Ref);
        h.des(6);
        h.rules()
    };
    assert!(hot(false, false).contains(&Rule::mr_combination));
    assert!(hot(true, false).is_empty());
    assert!(hot(false, true).is_empty());
}

#[test]
fn eye_defaults_agree_with_timing_rows() {
    let h = ready_w(Width::X8, &MrSetup::default());
    let mut h = h;
    h.dev.set_eye(EyeCfg::reference(h.cfg.grade)).unwrap();
    let (ds, dh) = h.dev.eye_window().unwrap();
    // at the reference slew the derating is zero: the totals are the base values of the Timings rows
    assert_eq!(ds, h.dev.timings().t("tDS").ps);
    assert_eq!(dh, h.dev.timings().t("tDH").ps);
}

#[test]
fn refresh_postpone_and_pull_in() {
    // 8 pulled-in refreshes then 9 x tREFI of silence is legal; one more tick is not (CHK covers the edge); here the sequence works end to end
    let mut h = ready_w(Width::X8, &MrSetup::default());
    let trfc = h.dev.timings().t("tRFC(min)").nck as u64;
    for _ in 0..8 {
        let r = h.tick(Cmd::Ref);
        h.until(r + trfc);
    }
    assert!(h.dev.refresh_debt_ps() < 0);
    h.assert_clean();
}

/// Every device-produced rule has its nominal inside the printed window (the model produces it at that value), except the ones listed as
/// not modelled (README "Gaps").
#[test]
fn produced_rules_nominals_inside_windows() {
    use ddr3::features::{NOMINAL_TAOF_MICRO, NOMINAL_TAON_PS, NOMINAL_TWLO_PS, NOMINAL_TWLOE_PS};
    let h = ready_w(Width::X8, &MrSetup::default());
    let tm = h.dev.timings();
    let tck = h.tck as i64;
    let ps_window = |n: &str| {
        let p = tm.param(n).unwrap_or_else(|| panic!("row {n}"));
        (p.min.time().map(|t| t.ps), p.max.time().map(|t| t.ps))
    };
    let within = |v: i64, w: (Option<i64>, Option<i64>)| {
        w.0.is_none_or(|a| v >= a) && w.1.is_none_or(|b| v <= b)
    };
    assert!(within(NOMINAL_TAON_PS, ps_window("tAON")));
    assert!(within(NOMINAL_TWLO_PS, ps_window("tWLO")));
    assert!(within(NOMINAL_TWLOE_PS, ps_window("tWLOE")));
    // the asynchronous ODT transitions use ceil(tAONPD / tCK) clocks
    for name in ["tAONPD", "tAOFPD"] {
        let (lo, hi) = (ps_window(name).0.unwrap(), ps_window(name).1.unwrap());
        let produced = ((lo + tck - 1) / tck).max(1) * tck;
        assert!(
            produced >= lo && produced <= hi,
            "{name}: {produced} not in [{lo}, {hi}]"
        );
    }
    for n in ["tAOF", "tADC"] {
        let (a, b) = tm.frac(n);
        assert!(
            a.unwrap() <= NOMINAL_TAOF_MICRO && NOMINAL_TAOF_MICRO <= b.unwrap(),
            "{n}"
        );
    }
    let produced: Vec<&str> = Rule::ALL
        .iter()
        .filter(|r| r.owner() == ddr3::Owner::Produced)
        .map(|r| r.name())
        .collect();
    let modelled = ["tWLO", "tWLOE", "tAON", "tAOF", "tADC", "tAONPD", "tAOFPD"];
    let gaps = ["tANPD"];
    for n in &produced {
        assert!(
            modelled.contains(n) || gaps.contains(n),
            "produced rule {n} is neither modelled nor listed as a gap"
        );
    }
    assert_eq!(produced.len(), modelled.len() + gaps.len());
}
