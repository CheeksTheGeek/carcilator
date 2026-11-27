// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device features built on the core's [`Feature`] hooks: write CRC, CA parity, MPR, write leveling, VrefDQ training,
//! per-DRAM addressability and the ODT state machine.
//!
//! The seven modules are plain sub-components held by one composite [`FeatureSet`] that implements [`Feature`]: MPR
//! page 1 reads the CA-parity error log and the CRC status, MPR page 2 reads the effective VrefDQ, ALERT_n is the OR
//! of the CRC and parity pulses, so the components need to see each other (separately boxed features cannot).
//!
//! Registration order matters against features that re-time the command frame (CAL, gear-down): register those
//! BEFORE [`add_all`] so CA parity checks the re-timed frame the DRAM actually decodes.

pub mod ca_parity;
pub mod cal;
pub mod connectivity_test;
pub mod dll;
pub mod equalization;
pub mod freq_change;
pub mod gear_down;
pub mod mpsm;
pub mod ppr;
pub mod read_preamble_training;
pub mod tdqs;
pub mod temperature;
pub mod crc;
pub mod mpr;
pub mod odt;
pub mod pda;
pub mod vrefdq;
pub mod write_leveling;

use crate::command::{CaFrame, Command};
use crate::datapath::{ReadBurst, WriteBurst};
use crate::device::Device;
use crate::feature::{CommandAction, Ctx, Feature, FrameAction, WriteAction};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::timing::{Time, Timings, Value};

pub use odt::{OdtCause, OdtState, OdtTransition};

/// Register the feature set of this module on `dev`.
pub fn add_all(dev: &mut Device) {
    dev.add_feature(Box::new(FeatureSet::default()));
}

/// The max of a timing row as a resolved time (`None` = no limit / not a time).
#[cfg_attr(feature = "mutation", track_caller)]
pub fn max_time(tm: &Timings, name: &str) -> Option<Time> {
    match tm.param(name)?.max {
        Value::Time(t) => Some(t),
        _ => None,
    }
}

/// A scheduled ALERT_n low pulse: it starts at the first CK crossing at or after `not_before` and lasts `width_ps`.
#[derive(Clone, Debug, Default)]
pub(crate) struct AlertPulses {
    pulses: Vec<Pulse>,
}

#[derive(Clone, Copy, Debug)]
struct Pulse {
    not_before: u64,
    width_ps: u64,
    start: Option<u64>,
}

impl AlertPulses {
    pub fn schedule(&mut self, not_before: u64, width_ps: u64) {
        self.pulses.push(Pulse {
            not_before,
            width_ps,
            start: None,
        });
    }
    /// A CK crossing at `t`: start due pulses, retire finished ones.
    pub fn on_edge(&mut self, t: u64) {
        for p in &mut self.pulses {
            if p.start.is_none() && t >= p.not_before {
                p.start = Some(t);
            }
        }
        self.pulses
            .retain(|p| p.start.is_none_or(|s| t < s + p.width_ps));
    }
    /// ALERT_n is driven low by this source.
    pub fn low(&self) -> bool {
        self.pulses.iter().any(|p| p.start.is_some())
    }
    /// Scheduled or driving.
    pub fn busy(&self) -> bool {
        !self.pulses.is_empty()
    }
    /// Start time of the earliest driving pulse.
    pub fn first_start(&self) -> Option<u64> {
        self.pulses.iter().filter_map(|p| p.start).min()
    }
}

/// The composite feature: every module of this crate in the order the hooks must see them.
#[derive(Clone, Default)]
pub struct FeatureSet {
    pub crc: crc::Crc,
    pub parity: ca_parity::CaParity,
    pub mpr: mpr::Mpr,
    pub wl: write_leveling::WriteLeveling,
    pub vref: vrefdq::VrefDq,
    pub pda: pda::Pda,
    pub odt: odt::Odt,
    alert_driven: bool,
}

impl FeatureSet {
    /// The effective termination per byte lane (ODT module, §5).
    pub fn odt_state(&self) -> OdtState {
        self.odt.state()
    }
}

impl Device {
    /// The effective on-die termination (JESD79-4C §5) of each DQ/DQS group at the latest CK edge, when the
    /// feature set of [`add_all`] is registered.
    pub fn odt_state(&self) -> Option<OdtState> {
        self.feature::<FeatureSet>().map(|f| f.odt_state())
    }
}

impl Feature for FeatureSet {
    fn name(&self) -> &'static str {
        "ddr4-features"
    }

    fn on_frame(&mut self, ctx: &mut Ctx, frame: &mut CaFrame) -> FrameAction {
        self.odt.on_frame(ctx, frame);
        self.wl.on_frame(ctx, frame);
        // Parity last: it rewrites an errant frame to DES.
        self.parity.on_frame(ctx, frame);
        FrameAction::Decode
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        self.parity.on_command(ctx, cmd);
        self.vref.on_command(ctx, cmd);
        self.crc.on_command(ctx, cmd);
        self.odt.on_command(ctx, cmd);
        let wl = self.wl.on_command(ctx, cmd);
        let pda = self.pda.on_command(ctx, cmd);
        let mpr = self.mpr.on_command(ctx, cmd);
        [wl, pda, mpr]
            .into_iter()
            .find(|a| *a != CommandAction::Core)
            .unwrap_or(CommandAction::Core)
    }

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        self.crc.on_mrs(ctx, mr, old, new);
        self.parity.on_mrs(ctx, mr, old, new);
        self.mpr.on_mrs(ctx, mr, old, new);
        self.wl.on_mrs(ctx, mr, old, new);
        self.vref.on_mrs(ctx, mr, old, new);
        self.pda.on_mrs(ctx, mr, old, new);
        self.odt.on_mrs(ctx, mr, old, new);
    }

    fn on_read_burst(&mut self, ctx: &mut Ctx, b: &mut ReadBurst) {
        self.mpr.on_read_burst(ctx, b, &self.parity, &self.vref);
    }

    fn on_write_command(&mut self, ctx: &mut Ctx, b: &mut WriteBurst) {
        self.crc.on_write_command(ctx, b);
    }

    fn on_dqs_edge(&mut self, ctx: &mut Ctx, lane: usize, rising: bool) {
        self.wl.on_dqs_edge(ctx, lane, rising);
        self.pda.on_dqs_edge(ctx, lane, rising);
    }

    fn on_write_burst(&mut self, ctx: &mut Ctx, b: &mut WriteBurst) -> WriteAction {
        self.vref.on_write_burst(ctx, b);
        self.crc.on_write_burst(ctx, b)
    }

    fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        self.crc.on_edge(ctx, rising);
        self.parity.on_edge(ctx, rising);
        self.wl.on_edge(ctx, rising);
        self.pda.on_edge(ctx, rising);
        self.odt.on_edge(ctx, rising);
    }

    fn on_input(&mut self, ctx: &mut Ctx, prev: &PinsIn) {
        self.wl.on_input(ctx, prev);
        self.pda.on_input(ctx, prev);
    }

    fn drive(&mut self, ctx: &mut Ctx, out: &mut PinsOut) {
        let low = self.crc.alert_low() || self.parity.alert_low();
        if low {
            out.alert_n = Bits::known(0);
            out.alert_oe = true;
            self.alert_driven = true;
        } else if self.alert_driven {
            out.alert_n = Bits::known(1);
            out.alert_oe = false;
            self.alert_driven = false;
        }
        self.wl.drive(ctx, out);
        self.odt.drive(ctx, out);
    }

    fn on_reset(&mut self) {
        self.crc.on_reset();
        self.parity.on_reset();
        self.mpr.on_reset();
        self.wl.on_reset();
        self.vref.on_reset();
        self.pda.on_reset();
        self.odt.on_reset();
        self.alert_driven = false;
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

// ---- device features: CAL, gear-down, MPSM, CT, PPR, DLL off, frequency change, temperature, RPT, TDQS --------------

/// Register the frame re-timers (gear-down, then CAL) on `dev`. They must be registered BEFORE [`add_all`]: they
/// decide which edges sample CS_n/CKE and delay CS_n by tCAL, so the CA parity check of [`add_all`] sees the frame
/// the DRAM actually decodes (the command pins with the PAR pin of the same edge).
pub fn add_retimers(dev: &mut Device) {
    dev.add_feature(Box::new(gear_down::GearDown::default()));
    dev.add_feature(Box::new(cal::Cal::default()));
}

/// Register the other device features (MPSM, CT, PPR, DLL off, frequency change, temperature, read preamble
/// training, equalization, TDQS). Order against [`add_all`] does not matter.
pub fn add_device_features(dev: &mut Device) {
    dev.add_feature(Box::new(mpsm::Mpsm::default()));
    dev.add_feature(Box::new(connectivity_test::ConnectivityTest::default()));
    dev.add_feature(Box::new(ppr::Ppr::default()));
    dev.add_feature(Box::new(dll::Dll::default()));
    dev.add_feature(Box::new(freq_change::FreqChange::default()));
    dev.add_feature(Box::new(temperature::Temperature::default()));
    dev.add_feature(Box::new(read_preamble_training::ReadPreambleTraining::default()));
    dev.add_feature(Box::new(equalization::Equalization::default()));
    dev.add_feature(Box::new(tdqs::Tdqs::default()));
}

/// Everything of both sets in the required order: re-timers, the feature set of [`add_all`], the other device
/// features.
pub fn install(dev: &mut Device) {
    add_retimers(dev);
    add_all(dev);
    add_device_features(dev);
}

/// A literal limit of a feature check; with the `mutation` feature `DDR4_MUTATE=lit:<key>:<n>` offsets it by `n`.
#[inline(always)]
pub(crate) fn lit(_key: &str, v: u64) -> u64 {
    #[cfg(feature = "mutation")]
    {
        (v as i64 + crate::mutation::lit_delta(_key)).max(0) as u64
    }
    #[cfg(not(feature = "mutation"))]
    v
}

/// The `mutation` offset of the literal limit `key` as a signed clock count (0 without the feature).
#[inline(always)]
pub(crate) fn lit_i(_key: &str) -> i64 {
    #[cfg(feature = "mutation")]
    {
        crate::mutation::lit_delta(_key)
    }
    #[cfg(not(feature = "mutation"))]
    0
}

/// A resolved `timing.toml` minimum as a [`Time`], `None` when the row is absent in the grade's column or blank
/// (tGEAR_setup/tGEAR_hold at DDR4-2933, rows that exist only from DDR4-2666 up).
#[cfg_attr(feature = "mutation", track_caller)]
pub(crate) fn tmin(t: &Timings, name: &str) -> Option<Time> {
    t.param(name).and_then(|p| p.min.time())
}

/// Like [`tmin`] with a fallback in clocks.
#[cfg_attr(feature = "mutation", track_caller)]
pub(crate) fn tmin_or(t: &Timings, name: &str, nck: i64) -> Time {
    #[allow(unused_mut)]
    let mut v = tmin(t, name).unwrap_or(Time {
        nck,
        ps: nck * t.tck_ps,
    });
    #[cfg(feature = "mutation")]
    {
        let d = crate::mutation::lit_delta(name);
        v.nck += d;
        v.ps += d * t.tck_ps;
    }
    v
}

/// Implement the `Feature::as_any` pair for a concrete feature (state access through `Device::feature`).
macro_rules! feature_any {
    () => {
        fn as_any(&self) -> Option<&dyn std::any::Any> {
            Some(self)
        }
        fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
            Some(self)
        }
    };
}
pub(crate) use feature_any;
