// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Public API: check modes, feature hooks (the extension points other modules build on), snapshots, states.

mod common;
use common::*;
use ddr4::datapath::{ReadBurst, WriteBurst};
use ddr4::feature::{CommandAction, Ctx, Feature, FrameAction, WriteAction};
use ddr4::{
    BankState, Bits, CaFrame, CheckMode, Command, Config, Density, Options, PinsOut, RankState,
    Rule, Width,
};

fn cfg(check: CheckMode) -> Config {
    let o = Options {
        check,
        ..Options::fast_init(20_000, 20_000)
    };
    Config::with_options(Width::X8, Density::Gb8, "DDR4-2400R", 833, o).unwrap()
}

#[test]
fn strict_mode_records_the_first_violation() {
    let mut h = Harness::new(cfg(CheckMode::Strict));
    h.init(&MrSetup::default());
    assert!(h.dev.fatal().is_none());
    h.tick(Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    });
    h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 0,
    });
    h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 0,
    });
    let f = h.dev.fatal().unwrap();
    assert_eq!(f.rule, Rule::state);
    assert_eq!(f.command, Some("RDS8"));
    assert!(f.src.starts_with("JESD79-4C"));
    assert!(h.dev.violations().len() >= 2);
    let s = f.to_string();
    assert!(
        s.contains("STATE") && s.contains("RDS8") && s.contains("BG0 BA0"),
        "{s}"
    );
}

#[test]
#[should_panic(expected = "DDR4 tRCD violated")]
fn panic_mode() {
    let mut h = Harness::new(cfg(CheckMode::Panic));
    h.init(&MrSetup::default());
    h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 0,
    });
    h.tick(Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    });
}

/// A feature exercising every hook: swallows NOPs at the frame stage, handles ZQCS itself, replaces read data,
/// drops writes to column 64 and drives ALERT_n low while a flag is set.
#[derive(Clone, Default)]
struct Probe {
    frames: u64,
    zqcs: u64,
    mrs: Vec<(u32, u32, u32)>,
    alert: bool,
    edges: u64,
}

impl Feature for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn on_frame(&mut self, _ctx: &mut Ctx, f: &mut CaFrame) -> FrameAction {
        self.frames += 1;
        // NOP (CS_n low, all H) is consumed.
        if f.cs_n.level() == Some(false) && f.act_n.level() == Some(true) && f.a.val >> 14 & 7 == 7
        {
            return FrameAction::Consume;
        }
        FrameAction::Decode
    }
    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        if *cmd == Command::Zqcs {
            self.zqcs += 1;
            self.alert = true;
            ctx.report(Rule::tCRC_ALERT, Some("ZQCS"), None, "probe".into());
            return CommandAction::Handled;
        }
        CommandAction::Core
    }
    fn on_mrs(&mut self, _ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        self.mrs.push((mr, old, new));
    }
    fn on_read_burst(&mut self, _ctx: &mut Ctx, b: &mut ReadBurst) {
        if b.col == 128 {
            for d in b.dq.iter_mut() {
                *d = Bits::known(0x5a);
            }
        }
    }
    fn on_write_burst(&mut self, _ctx: &mut Ctx, b: &mut WriteBurst) -> WriteAction {
        if b.col == 64 {
            WriteAction::Drop
        } else {
            WriteAction::Commit
        }
    }
    fn on_edge(&mut self, _ctx: &mut Ctx, _rising: bool) {
        self.edges += 1;
    }
    fn drive(&mut self, _ctx: &mut Ctx, out: &mut PinsOut) {
        if self.alert {
            out.alert_n = Bits::known(0);
            out.alert_oe = true;
        }
    }
}

#[test]
fn feature_hooks() {
    let mut h = Harness::new(cfg(CheckMode::Report));
    h.dev.add_feature(Box::new(Probe::default()));
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    h.tick(Cmd::Nop);
    h.tick(Cmd::Zqcs);
    assert!(h.dev.outputs().alert_oe);
    assert_eq!(
        h.rules().into_iter().collect::<Vec<_>>(),
        vec![Rule::tCRC_ALERT]
    );
    assert_eq!(h.dev.violations()[0].command, Some("ZQCS"));
    h.clear();
    // Handled ZQCS: no ZQ quiet window in the core.
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 0,
    });
    h.until(a + tm.core.trcd.nck as u64);
    h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 64,
            ap: false,
            bc4: Some(false),
        },
        &[9; 8],
        &WriteOpts::default(),
    );
    h.des(40);
    h.take_reads();
    h.tick(Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 64,
        ap: false,
        bc4: Some(false),
    });
    h.des(40);
    assert!(
        h.take_reads().iter().all(|x| x.1.unk == 0xff),
        "dropped write left the cells X"
    );
    h.tick(Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 128,
        ap: false,
        bc4: Some(false),
    });
    h.des(40);
    assert!(h.take_reads().iter().all(|x| x.1 == Bits::known(0x5a)));
    h.assert_clean();
    // A snapshot (Clone) carries the feature state.
    let snap = h.dev.clone();
    assert_eq!(snap.cycle(), h.dev.cycle());
}

/// A CRC-like feature: write bursts to column 32 carry 10 UI; the core must capture beats 8 and 9.
#[derive(Clone, Default)]
struct Crc10 {
    seen: Vec<Vec<u32>>,
    dqs_edges: u64,
}

impl Feature for Crc10 {
    fn name(&self) -> &'static str {
        "crc10"
    }
    fn on_write_command(&mut self, _ctx: &mut Ctx, b: &mut WriteBurst) {
        if b.col == 32 {
            b.nbeats = 10;
        }
    }
    fn on_dqs_edge(&mut self, _ctx: &mut Ctx, _lane: usize, _rising: bool) {
        self.dqs_edges += 1;
    }
    fn on_write_burst(&mut self, ctx: &mut Ctx, b: &mut WriteBurst) -> WriteAction {
        let beats: Vec<u32> = b.beats[0]
            .iter()
            .map(|x| x.map_or(u32::MAX, |x| x.dq.val))
            .collect();
        self.seen.push(beats.clone());
        if b.col == 32 && beats[8..] != [0xc8, 0xc9] {
            ctx.report(
                Rule::tCRC_ALERT,
                None,
                None,
                format!("CRC beats not captured: {beats:?}"),
            );
        }
        if b.col == 32 {
            WriteAction::Drop
        } else {
            WriteAction::Commit
        }
    }
    fn drive(&mut self, _ctx: &mut Ctx, out: &mut PinsOut) {
        // Visible proof that drive ran after DQS edges.
        out.alert_oe = self.dqs_edges > 0;
    }
}

#[test]
fn feature_extends_a_write_burst() {
    let mut h = Harness::new(cfg(CheckMode::Report));
    h.dev.add_feature(Box::new(Crc10::default()));
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 0,
    });
    h.until(a + tm.core.trcd.nck as u64);
    let data: Vec<u32> = (0..10).map(|i| 0xc0 + i).collect();
    h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 32,
            ap: false,
            bc4: Some(false),
        },
        &data,
        &WriteOpts::default(),
    );
    h.des(40);
    h.assert_clean();
    assert!(h.dev.outputs().alert_oe, "on_dqs_edge/drive ran");
}

#[test]
fn bank_and_rank_states() {
    let mut h = Harness::new(cfg(CheckMode::Report));
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let a = h.tick(Cmd::Act {
        bg: 2,
        ba: 1,
        row: 0,
    });
    h.until(a + tm.core.trcd.nck as u64);
    h.tick(Cmd::Rd {
        bg: 2,
        ba: 1,
        col: 0,
        ap: false,
        bc4: Some(false),
    });
    assert_eq!(h.dev.bank_state(2, 1), BankState::Reading);
    h.des(40);
    assert_eq!(h.dev.bank_state(2, 1), BankState::Active);
    h.write(
        Cmd::Wr {
            bg: 2,
            ba: 1,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        &[0; 8],
        &WriteOpts::default(),
    );
    assert_eq!(h.dev.bank_state(2, 1), BankState::Writing);
    h.des(60);
    h.tick(Cmd::Pre { bg: 2, ba: 1 });
    assert_eq!(h.dev.bank_state(2, 1), BankState::Precharging);
    h.des(tm.core.trp.nck as u64);
    assert_eq!(h.dev.bank_state(2, 1), BankState::Idle);
    // MPR mode is reported from MR3 A2.
    let op = h.dev.mode_registers().op[3] | 1 << 2;
    h.tick(Cmd::Mrs { mr: 3, op });
    assert_eq!(h.dev.rank_state(), RankState::Mpr);
    h.des(30);
    h.assert_clean();
}

/// The DQ eye (`ddr4::eye`) is a public part of the API: install it, write through it, read the mask back. (Also the test
/// the mutation runner uses to see that the eye limits are consulted at all.)
#[test]
fn eye_api_smoke() {
    let mut h = Harness::new(cfg(CheckMode::Report));
    h.init(&MrSetup::default());
    let e = ddr4::EyeCfg { vcent_pct_x100: h.dev.effective_vref_pct_x100(), ..ddr4::EyeCfg::default() };
    h.dev.set_eye(e.clone()).unwrap();
    assert_eq!(h.dev.eye(), Some(&e));
    let rx = h.dev.rx(true).unwrap();
    assert!(rx.half_mask_fs > 0 && rx.half_band_fs > 0 && rx.min_pulse_fs > 0);
    assert_eq!(rx.shift_fs, 0);
    let a = h.tick(Cmd::Act { bg: 0, ba: 0, row: 1 });
    let t = h.dev.timings().core.trcd.nck as u64;
    h.until(a + t);
    h.write(Cmd::Wr { bg: 0, ba: 0, col: 0, ap: false, bc4: Some(false) }, &[1, 2, 3, 4, 5, 6, 7, 8], &WriteOpts::default());
    h.des(30);
    h.assert_clean();
    // DDR4-3200: tDQ2DQ is defined from DDR4-2666 on ("tbd" below), the configuration limits are consulted
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-3200AA");
    h.init(&MrSetup::default());
    let mut e = ddr4::EyeCfg::default();
    e.rx_offset_ps[0] = 10;
    h.dev.set_eye(e).unwrap();
}
