// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Extension points for the features implemented on top of the core (CRC, CA parity, MPR formats, write leveling,
//! VrefDQ, PDA, CAL, gear-down, MPSM, connectivity test, PPR, the ODT state machine, DLL-off, frequency change).
//!
//! The core runs a fixed pipeline per CK rising crossing and calls every registered [`Feature`] at each stage:
//!
//! 1. [`Feature::on_frame`]: the sampled command/address frame, before decode (CAL delays it, CA parity checks
//!    it, gear-down re-times it, MPSM/CT swallow it).
//! 2. [`Feature::on_command`]: the decoded command, after the core's legality/timing checks and before the core
//!    executes it (MPR reads/writes, PDA-qualified MRS, write-leveling DQS sampling, ...).
//! 3. [`Feature::on_mrs`]: after a mode register changed.
//! 4. [`Feature::on_read_burst`] / [`Feature::on_write_command`] (burst created, resizable) /
//!    [`Feature::on_write_burst`] (captured, before commit): the burst descriptors (MPR data, CRC beats, PDA lane masks).
//! 5. [`Feature::on_dqs_edge`]: every input DQS crossing (write leveling, PDA).
//! 6. [`Feature::on_edge`] every CK crossing and [`Feature::drive`] to compose ALERT_n, TDQS, write-leveling
//!    feedback on DQ, MPR training patterns.

use crate::command::{CaFrame, Command};
use crate::config::Config;
use crate::datapath::{ReadBurst, WriteBurst};
use crate::memory::Memory;
use crate::mr::ModeRegisters;
use crate::pins::{PinsIn, PinsOut};
use crate::rules::Rule;
use crate::timing::{Latency, Timings};

/// What the core does with a frame after [`Feature::on_frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameAction {
    /// Decode and execute (default).
    Decode,
    /// The feature consumed the frame (no command this edge; CKE is still registered).
    Consume,
}

/// What the core does with a command after [`Feature::on_command`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandAction {
    /// The core executes the command (default).
    Core,
    /// The feature executed it; the core skips its own execution (its checks already ran).
    Handled,
    /// MRS only: the core runs its registration-time checks (idle, tMRD) but holds the register update until the
    /// feature sends [`Request::CommitMrs`] or [`Request::DiscardMrs`] (per-DRAM addressability: DQ0 qualifies the MRS
    /// WL later).
    DeferMrs,
}

/// What the core does with a captured write burst after [`Feature::on_write_burst`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteAction {
    /// Commit to the array (default).
    Commit,
    /// The feature consumed the data (MPR write, write-leveling, ...).
    Drop,
}

/// A change a feature asks the core to make to state it owns (applied right after the hook returns, before the
/// frame of the same edge is decoded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// The device closes every bank by itself (CA parity error recovery, §4.17): all rows closed, precharge long
    /// complete (the controller may ACT at once).
    PrechargeAll,
    /// Overwrite device-owned bits of a mode-register opcode (MR5 A3 CRC error, MR5 A4 CA parity error status).
    MrBits { mr: u32, mask: u32, val: u32 },
    /// Execute the MRS held back by [`CommandAction::DeferMrs`] (as if registered at its own edge).
    CommitMrs,
    /// Drop the MRS held back by [`CommandAction::DeferMrs`] (PDA: the DRAM was not selected).
    DiscardMrs,
}

/// A violation reported by a feature: (rule, command, bank, detail).
pub(crate) type Report = (Rule, Option<&'static str>, Option<(u32, u32)>, String);

// ---- device-feature services (CAL, gear-down, MPSM, CT, PPR, DLL off, frequency change, temperature) -------------
/// What a feature asks of the core; applied right after the hook that made the request returns.
#[derive(Debug, Default)]
pub struct Requests {
    pub(crate) mr: Vec<(usize, u32)>,
    pub(crate) dormant: Option<bool>,
    pub(crate) tck: Option<(u32, u64)>,
    pub(crate) hot: Option<bool>,
}

/// The context a feature sees: read access to the configuration and state, write access to the memory, and a
/// violation reporter.
pub struct Ctx<'a> {
    pub t_ps: u64,
    pub cycle: u64,
    pub cfg: &'a Config,
    pub timings: &'a Timings,
    pub latency: &'a Latency,
    pub mr: &'a ModeRegisters,
    pub pins: &'a PinsIn,
    pub mem: &'a mut Memory,
    /// The temperature source (`Device::set_temperature_c`), degrees Celsius.
    pub temp_c: i32,
    /// The highest temperature since the last self refresh entry (retention checks of LP ASR).
    pub temp_peak_c: i32,
    pub(crate) reports: &'a mut Vec<Report>,
    pub(crate) req: &'a mut Requests,
    pub(crate) requests: &'a mut Vec<Request>,
}

impl Ctx<'_> {
    /// Ask the core to change state a feature cannot touch directly.
    pub fn request(&mut self, r: Request) {
        self.requests.push(r);
    }
    /// Report a violation of `rule` (normally a [`crate::rules::Owner::Feature`] rule).
    pub fn report(
        &mut self,
        rule: Rule,
        command: Option<&'static str>,
        bank: Option<(u32, u32)>,
        detail: String,
    ) {
        self.reports.push((rule, command, bank, detail));
    }

    /// Overwrite mode register `mr` with `op` without running the legality checks, the exemption bookkeeping or
    /// [`Feature::on_mrs`] (the device changed it itself: MPSM exit clears MR4 A1, JESD79-4C §4.29.4).
    pub fn set_mode_register(&mut self, mr: usize, op: u32) {
        self.req.mr.push((mr, op));
    }

    /// Dormant: the clock is a don't care and no refresh is owed (maximum power saving mode §4.29, connectivity
    /// test §4.30, the hPPR WR case §4.32.2). The core stops accruing refresh debt, checking tRAS(max) / tPD(max)
    /// and the clock pulse quality while set.
    pub fn set_dormant(&mut self, on: bool) {
        self.req.dormant = Some(on);
    }

    /// The input clock changed frequency while in self refresh (§4.6): re-resolve every timing for period `ps` and
    /// credit `stable_periods` good clock periods at the new rate (for tCKSRX).
    pub fn set_clock_period(&mut self, ps: u32, stable_periods: u64) {
        self.req.tck = Some((ps, stable_periods));
    }

    /// Select the refresh range used for tREFI (Table 168 note 6: 85-95 C = tREFI/2); `Options::hot` is the
    /// initial value.
    pub fn set_hot(&mut self, hot: bool) {
        self.req.hot = Some(hot);
    }
}

/// A feature module. All methods have no-op defaults.
pub trait Feature: FeatureClone + Send {
    fn name(&self) -> &'static str;
    fn on_frame(&mut self, _ctx: &mut Ctx, _frame: &mut CaFrame) -> FrameAction {
        FrameAction::Decode
    }
    fn on_command(&mut self, _ctx: &mut Ctx, _cmd: &Command) -> CommandAction {
        CommandAction::Core
    }
    fn on_mrs(&mut self, _ctx: &mut Ctx, _mr: u32, _old: u32, _new: u32) {}
    fn on_read_burst(&mut self, _ctx: &mut Ctx, _burst: &mut ReadBurst) {}
    /// A write command was registered and its burst created, before any DQS edge: a feature may change `nbeats`
    /// (write CRC: 10 UI for BL8, CRC after BC4) or flag the burst; the core resizes the capture and the
    /// finalize time accordingly.
    fn on_write_command(&mut self, _ctx: &mut Ctx, _burst: &mut WriteBurst) {}
    /// A DQS crossing on strobe `lane` while the device is not driving DQS (after the core captured any write beat):
    /// write leveling samples CK here, PDA qualifies DQ0. `drive` runs right after.
    fn on_dqs_edge(&mut self, _ctx: &mut Ctx, _lane: usize, _rising: bool) {}
    fn on_write_burst(&mut self, _ctx: &mut Ctx, _burst: &mut WriteBurst) -> WriteAction {
        WriteAction::Commit
    }
    /// Every CK crossing (`rising` = CK_t rising).
    fn on_edge(&mut self, _ctx: &mut Ctx, _rising: bool) {}
    /// An input pin of any kind changed (not only at CK or DQS crossings: CKE and CS_n at MPSM exit, TEN and the
    /// connectivity-test inputs); `prev` holds the pins before the change, `ctx.pins` the new ones. Called once
    /// per change (repeated `eval` calls with unchanged pins do not call it), also while RESET_n is low. Return
    /// true when the feature's outputs may have changed: [`Feature::drive`] then runs for every feature.
    fn on_pins(&mut self, _ctx: &mut Ctx, _prev: &PinsIn) -> bool {
        false
    }
    /// Compose outputs after the core drove its own.
    fn drive(&mut self, _ctx: &mut Ctx, _out: &mut PinsOut) {}
    /// RESET_n asserted.
    fn on_reset(&mut self) {}
    /// Any input pin changed (`prev` = the pins before this call; `ctx.pins` = the new ones), at `ctx.t_ps`: lets a
    /// feature timestamp changes between CK edges (PDA DQ0 setup/hold).
    fn on_input(&mut self, _ctx: &mut Ctx, _prev: &PinsIn) {}
    /// Downcast support for [`crate::Device::feature`].
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }
}

/// Clone support for boxed features (the device is `Clone` for snapshots) and access to the concrete type
/// (`Device::feature`).
pub trait FeatureClone {
    fn box_clone(&self) -> Box<dyn Feature>;
}

impl<T: Feature + Clone + 'static> FeatureClone for T {
    fn box_clone(&self) -> Box<dyn Feature> {
        Box::new(self.clone())
    }
}

impl Clone for Box<dyn Feature> {
    fn clone(&self) -> Self {
        self.box_clone()
    }
}
