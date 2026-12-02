// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DP++ dual-mode devices and cable adaptors (rules `DP-E1` .. `DP-E8`). The E2E run (reference RTL `rtl/dp_ref/dp_dm.sv` against `dp-carc` `DmPort`) is README section 37.
//!
//! **Source of the rules.** The document in hand as "VESA DP Dual-Mode 1.1" is the *VESA DisplayPort Interoperability Guideline, version 1.1* (January 2008, 32 pages): cable adaptors
//! with a DisplayPort plug and a DVI 1.0 / HDMI receptacle, the dual-mode source and sink behaviour towards them (DDC / AUX CH routing, CEC, the cable adaptor discovery by CA_DET
//! (pin 13), the DDC buffer ID, the DP_PWR user detection). It is cited here as `DPIG <section>`. The *DisplayPort Dual-Mode (DP++) Standard 1.1* (February 2013) that DP2 lists in its
//! references is **not in hand**: so the adaptor register map beyond the ID buffer (the TMDS output enable, the maximum TMDS clock register, the type 1 / type 2 adaptor distinction by
//! its ID string and revision) is not modelled; what DP2 itself says about DP++ is the DPCD side (DFP type DP++, Detailed Capabilities, 00080h; DP2 5.3.3.3 Table 5-7) and the LTTPR
//! mandates of 3.6.8, none of which is a rule over the adaptor's I2C registers.
//!
//! **Modelled** (DPIG 1.1): the 16 byte ID of a Source-side HDMI cable adaptor in its DDC buffer at I2C device address 80h / 81h (Table 5-1; a DVI adaptor's DDC buffer must not
//! have it), the DDC buffer and the E-DDC EDID target behind it (`hdmi::ddc`), the cable adaptor discovery of a dual-mode source (5.4.1, 5.4.2) and sink (5.4.3, 5.4.4), the
//! DDC / AUX CH exclusion, the lane to TMDS channel and AUX to DDC mapping of the pins (5.1.1), the DP_PWR, DMSINK_TERM and DDC pull-up voltages and the DDC capacitance limits, and the
//! DP_PWR user detection of a sink with a permanently tethered cable (Table 5-2). **Defined here**: the logic thresholds VIL / VIH of CA_DET (the document names the levels but not
//! their values: 0.8 V and 2.0 V), and that the check of the ID by a source ("should", 5.4.2) is a rule for a source that outputs HDMI.

use crate::mutation::limu;
use crate::rules::Rule;
use hdmi::ddc::DdcSink;
use periph::i2c::controller::{Bus, Drive};
use periph::i2c::target::{Behavior, Target, TargetCfg};

type Ps = u64;

/// The I2C device address of the DDC buffer ID, 7-bit (80h / 81h on the wire, DPIG Table 5-1).
pub const ID_ADDR7: u8 = 0x40;
/// DPIG Table 5-1: "DP-HDMI ADAPTOR" followed by 04h.
pub const ID: [u8; 16] = [0x44, 0x50, 0x2d, 0x48, 0x44, 0x4d, 0x49, 0x20, 0x41, 0x44, 0x41, 0x50, 0x54, 0x4f, 0x52, 0x04];

/// Logic thresholds of CA_DET in mV (defined here).
pub const VIL_MV: u64 = 800;
pub const VIH_MV: u64 = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adaptor {
    Hdmi,
    Dvi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Powered up, nothing discovered yet.
    Off,
    Dp,
    Dvi,
    Hdmi,
}

/// The DDC buffer of a Source-side cable adaptor: an HDMI adaptor holds the ID, a DVI adaptor's buffer must not have it.
pub struct IdBuf {
    pub kind: Adaptor,
    /// Fault injection: byte `i` of the ID is wrong (HDMI), or the ID is present (DVI).
    pub fault: bool,
    ptr: usize,
}

impl IdBuf {
    pub fn new(kind: Adaptor, fault: bool) -> IdBuf {
        IdBuf { kind, fault, ptr: 0 }
    }

    pub fn content(&self) -> Option<[u8; 16]> {
        match (self.kind, self.fault) {
            (Adaptor::Hdmi, false) => Some(ID),
            (Adaptor::Hdmi, true) => {
                let mut x = ID;
                x[15] = 0x05;
                Some(x)
            }
            (Adaptor::Dvi, true) => Some(ID),
            (Adaptor::Dvi, false) => None,
        }
    }
}

impl Behavior for IdBuf {
    fn select(&mut self, _t: Ps, _a7: u8, read: bool) -> bool {
        if !read {
            self.ptr = 0;
        }
        // a DVI cable adaptor does not have the ID: its DDC buffer does not answer this address
        self.content().is_some()
    }
    fn write(&mut self, _t: Ps, byte: u8) -> bool {
        self.ptr = usize::from(byte);
        true
    }
    fn read(&mut self, _t: Ps) -> u8 {
        let c = self.content().unwrap_or([0xff; 16]);
        let v = c[self.ptr % 16];
        self.ptr += 1;
        v
    }
}

/// The DDC pins of a Source-side cable adaptor: the ID buffer at 80h / 81h and the E-DDC sink behind it (EDID at A0h / A1h, segment pointer at 60h), HDMI 1.4 8.4 (`hdmi::ddc`).
pub struct AdaptorDdc {
    pub id: Target<IdBuf>,
    pub sink: DdcSink,
}

impl AdaptorDdc {
    pub fn new(kind: Adaptor, fault: bool, edid: &[u8]) -> AdaptorDdc {
        AdaptorDdc { id: Target::new(TargetCfg::seven(ID_ADDR7), IdBuf::new(kind, fault)), sink: DdcSink::new(edid) }
    }

    pub fn wake(&self) -> Option<Ps> {
        match (self.id.wake(), self.sink.wake()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        let a = self.id.eval(t, bus);
        let b = self.sink.eval(t, bus);
        Drive { scl_lo: a.scl_lo || b.scl_lo, sda_lo: a.sda_lo || b.sda_lo }
    }
}

/// The CA_DET level the adaptor presents at the source (DPIG 5.4.1: "if below VIL, the cable adaptor is plugged"): low with an adaptor, high without (mV).
pub fn ca_det_mv(plugged: bool) -> u64 {
    if plugged { 100 } else { 3300 }
}

/// What the checker watches of a dual-mode port.
pub struct DmChk {
    pub viol: Vec<(Rule, String)>,
    /// The adaptor the harness plugged (for the ID rule); `None`: no adaptor.
    pub adaptor: Option<Adaptor>,
    ca_plugged: Option<bool>,
    ddc_en: bool,
    aux_en: bool,
    pub mode: Mode,
    id_ok: bool,
    id_read: bool,
    discovered: bool,
    pub id_reads: u64,
    pub modes: u64,
}

/// A voltage the checker judges (mV).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supply {
    /// DP_PWR of a dual-mode source: 3.3 V +/- 10 %.
    DpPwr,
    /// DMSINK_TERM of a dual-mode sink: 3.3 V +/- 5 % in DVI / HDMI mode, 2.0 V or less in DisplayPort mode.
    SinkTerm,
    /// DDC_Pullup: 3.3 V +/- 10 %.
    DdcPullup,
}

impl DmChk {
    pub fn new(adaptor: Option<Adaptor>) -> DmChk {
        DmChk { viol: vec![], adaptor, ca_plugged: None, ddc_en: false, aux_en: false, mode: Mode::Off, id_ok: false, id_read: false, discovered: false, id_reads: 0, modes: 0 }
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        if !crate::mutation::off(r.id()) {
            self.viol.push((r, m.into()));
        }
    }

    /// CA_DET (pin 13) sampled at `t`: below VIL an adaptor is plugged, above VIH it is not; in between nothing is decided.
    pub fn ca_det(&mut self, _t: Ps, mv: u64) {
        if mv < limu("E_vil", VIL_MV) {
            self.ca_plugged = Some(true);
        } else if mv > limu("E_vih", VIH_MV) {
            self.ca_plugged = Some(false);
        }
        self.check_exclusion();
    }

    /// The DDC and the AUX CH enable of the device changed.
    pub fn enables(&mut self, _t: Ps, ddc: bool, aux: bool) {
        self.ddc_en = ddc;
        self.aux_en = aux;
        self.check_exclusion();
    }

    fn check_exclusion(&mut self) {
        if self.ddc_en && self.aux_en {
            self.v(Rule::DmRouting, "DDC and AUX CH are both enabled (the AUX CH / DDC lines are shared; DPIG 5.2, 5.4.1)");
        }
        match self.ca_plugged {
            Some(true) if self.aux_en => self.v(Rule::DmRouting, "AUX CH enabled while a cable adaptor is plugged (DVI / HDMI mode keeps the AUX CH disabled, DPIG 5.4.1)"),
            Some(false) if self.ddc_en => self.v(Rule::DmRouting, "DDC enabled while no cable adaptor is plugged (DisplayPort mode keeps DDC disabled, DPIG 5.4.1)"),
            _ => {}
        }
    }

    /// A read of the 16 byte ID at 80h / 81h by the source: `acked` whether the adaptor answered, `data` what it returned.
    pub fn id_read(&mut self, _t: Ps, acked: bool, data: &[u8]) {
        self.id_reads += 1;
        self.id_read = true;
        let ok = acked && data == ID;
        self.id_ok = ok;
        match self.adaptor {
            Some(Adaptor::Hdmi) if !ok => self.v(Rule::DmAdaptorId, format!("a Source-side HDMI cable adaptor answers the ID read with {} (Table 5-1: DP-HDMI ADAPTOR 04h)", if acked { format!("{data:02x?}") } else { "no ACK".into() })),
            Some(Adaptor::Dvi) if ok => self.v(Rule::DmAdaptorId, "the DDC buffer of a DVI cable adaptor has the HDMI adaptor ID (it must not)"),
            _ => {}
        }
    }

    /// The device decided its mode at `t` (DP mode, DVI, HDMI): discovery is complete.
    pub fn mode(&mut self, _t: Ps, m: Mode) {
        self.mode = m;
        self.discovered = true;
        self.modes += 1;
        match (m, self.ca_plugged) {
            (Mode::Dvi | Mode::Hdmi, Some(false)) | (Mode::Dp, Some(true)) => self.v(Rule::DmRouting, format!("mode {m:?} with CA_DET saying the adaptor is {}", if self.ca_plugged == Some(true) { "plugged" } else { "not plugged" })),
            _ => {}
        }
        if m == Mode::Hdmi && !(self.id_read && self.id_ok) {
            self.v(Rule::DmHdmiId, "HDMI output without the ID of an HDMI cable adaptor read first (DPIG 5.4.2: the source checks the DDC buffer ID to tell an HDMI adaptor from a DVI one)");
        }
    }

    /// A dual-mode sink asserted HPD at `t`: only after it discovered the presence of a Sink-side cable adaptor (DPIG 5.4.3).
    pub fn sink_hpd(&mut self, _t: Ps, level: bool) {
        if level && !self.discovered {
            self.v(Rule::DmSinkHpd, "HPD asserted before the presence of a Sink-side cable adaptor was discovered (DPIG 5.4.3)");
        }
    }

    /// A sink with a permanently tethered cable decided about its DP_PWR output (DPIG Table 5-2): the pin 13 / pin 14 levels (H = true) after the probe power was withdrawn.
    pub fn pwr_user(&mut self, _t: Ps, pin13_h: bool, pin14_h: bool, enabled: bool) {
        if let Some(m) = check_pwr_enable(pin13_h, pin14_h, enabled) {
            self.v(Rule::DmPwrUser, m);
        }
    }

    /// A supply voltage in mV.
    pub fn supply(&mut self, _t: Ps, s: Supply, mv: u64) {
        let (lo, hi, what) = match s {
            Supply::DpPwr => (limu("E_pwr_lo", 2970), limu("E_pwr_hi", 3630), "DP_PWR of a dual-mode source must be 3.3 V +/- 10 %"),
            Supply::DdcPullup => (limu("E_pull_lo", 2970), limu("E_pull_hi", 3630), "DDC_Pullup must be 3.3 V +/- 10 %"),
            Supply::SinkTerm if self.mode == Mode::Dp => (0, limu("E_term_dp", 2000), "DMSINK_TERM in DisplayPort mode must be 2.0 V or less"),
            Supply::SinkTerm => (limu("E_term_lo", 3135), limu("E_term_hi", 3465), "DMSINK_TERM in DVI / HDMI mode must be 3.3 V +/- 5 %"),
        };
        if mv < lo || mv > hi {
            self.v(Rule::DmSupply, format!("{mv} mV: {what} ({lo} .. {hi} mV)"));
        }
    }

    /// The parasitic capacitance of the DDC lines in pF: a dual-mode sink 30 pF or less, a Sink-side cable adaptor 20 pF or less (DPIG 5.7).
    pub fn ddc_capacitance(&mut self, _t: Ps, pf: u64, adaptor: bool) {
        let lim = if adaptor { limu("E_cap_adaptor", 20) } else { limu("E_cap_sink", 30) };
        if pf > lim {
            self.v(Rule::DmSupply, format!("DDC capacitance {pf} pF of a {} (at most {lim} pF)", if adaptor { "Sink-side cable adaptor" } else { "dual-mode sink" }));
        }
    }

    /// The lane to channel mapping of a dual-mode source in DVI / HDMI mode (DPIG 5.1.1): lane 0 carries channel 2, lane 1 channel 1, lane 2 channel 0, lane 3 the clock (3), and
    /// AUX CH+ is the DDC clock, AUX CH- the DDC data.
    pub fn pin_map(&mut self, _t: Ps, lane_channel: [u8; 4], aux_ddc: [u8; 2]) {
        if lane_channel != [2, 1, 0, 3] || aux_ddc != [0, 1] {
            self.v(Rule::DmPinMap, format!("lane -> TMDS channel {lane_channel:?} (2 1 0 3 = channel 2, 1, 0, clock), AUX+ / AUX- -> DDC clock / data {aux_ddc:?} (0 1)"));
        }
    }
}

/// Table 5-2: DP_PWR user detection by a sink with a permanently tethered cable: the pin 13 / pin 14 levels (`true` = H) after the probe power was withdrawn and whether the sink
/// enabled its DP_PWR output; the output is enabled for a DP_PWR user only (L, L).
pub fn dp_pwr_user(pin13_h: bool, pin14_h: bool) -> bool {
    !pin13_h && !pin14_h
}

/// Judge a sink's DP_PWR output enable against Table 5-2.
pub fn check_pwr_enable(pin13_h: bool, pin14_h: bool, enabled: bool) -> Option<String> {
    if enabled != dp_pwr_user(pin13_h, pin14_h) {
        Some(format!("DP_PWR output {} with pin 13 {} and pin 14 {} (Table 5-2: enabled only for L / L, a DP_PWR user)", if enabled { "enabled" } else { "disabled" }, if pin13_h { "H" } else { "L" }, if pin14_h { "H" } else { "L" }))
    } else {
        None
    }
}
