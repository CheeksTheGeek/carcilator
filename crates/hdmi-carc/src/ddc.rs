// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `HdmiDdcSink`: the sink's DDC pins and Hot Plug Detect. Combinational (no `carc_clock`) with a `wake` clock input like the periph models: the E-DDC target (the E-EDID
//! in the `periph` EEPROM at 0xA0 / 0xA1, the segment pointer at 0x60), the HPD driver (asserted `HPD_DELAY_PS` after +5 V appears, a low pulse of `HPD_PULSE_PS` when the
//! EDID changes at `CHANGE_AT_PS`), and the DDC / HPD / I2C / EDID checkers.
//!
//! Ports: inputs `wake`, `scl`, `sda` (the resolved bus), `p5v`; outputs `scl_lo`, `sda_lo` (pull low), `hpd`, `viol[31:0]`.
//! Parameters: `KIND` (0 HDMI sink with one CEA extension, 1 DVI sink (no extension), 2 HDMI sink with two more extension blocks: 512 bytes, the second half is read with the
//! segment pointer), `PHYS` (source physical address A.B.C.D as 16 bits), `DC` (1: DC_30bit and DC_36bit), `HPD_DELAY_PS`, `HPD_PULSE_PS`, `CHANGE_AT_PS` (0: never),
//! `EDID_FAULT`, `WAKE_PS`, `TIME_UNIT_FS`. Plusargs: `+HPD_FAULT=5v` (HPD asserted without +5 V), `+HPD_FAULT=pulse` (a pulse of half the specified length),
//! `+DDC_FAULT=nack` (the sink does not answer on the DDC).
//!
//! `EDID_FAULT` (parameter, or plusarg `+EDID_FAULT=n`): 1 wrong block checksum, 2 EDID version 1.2, 3 CEA extension version 2, 4 no VSDB in an HDMI sink, 5 Max_TMDS_Clock 0 with Deep Color, 6 DC_30bit without
//! DC_36bit, 7 YCbCr flags differ.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::ddc::{DdcChecker, DdcSink, HpdSink};
use hdmi::edid::{self, CeaExt, EdidBuilder, Vsdb, checksum_fix};
use periph::i2c::controller::Bus;

pub struct HdmiDdcSink {
    ddc: DdcSink,
    hpd: HpdSink,
    chk: DdcChecker,
    rep: Reporter,
    tb: TimeBase,
    nack: bool,
    pulse_fault: bool,
    change_at: u64,
    changed: bool,
    /// The EDID served after the change: the source physical address differs (`PHYS ^ 0x3000`), so a source that re-reads it after the Hot Plug Detect pulse sees it.
    changed_edid: Vec<u8>,
    pending_edid: Vec<(String, String)>,
    printed_d: usize,
    printed_i: usize,
    wake: usize,
    scl: usize,
    sda: usize,
    p5v: usize,
    o_scl: usize,
    o_sda: usize,
    o_hpd: usize,
    o_viol: usize,
}

fn build_edid(kind: i64, phys: u16, dc: bool, ai: bool, fault: i64) -> (Vec<u8>, bool) {
    let p = [(phys >> 12) as u8 & 0xF, (phys >> 8) as u8 & 0xF, (phys >> 4) as u8 & 0xF, phys as u8 & 0xF];
    let mut v = Vsdb { phys: p, dc_30: dc, dc_36: dc, supports_ai: ai, max_tmds: if dc { 34 } else { 0 }, ..Default::default() };
    let mut cea = CeaExt { vsdb: Some(v.clone()), ..Default::default() };
    match fault {
        3 => cea.revision = 2,
        4 => cea.vsdb = None,
        5 => {
            v.dc_30 = true;
            v.dc_36 = true;
            v.max_tmds = 0;
            cea.vsdb = Some(v.clone());
        }
        6 => {
            v.dc_30 = true;
            v.dc_36 = false;
            v.max_tmds = 34;
            cea.vsdb = Some(v.clone());
        }
        7 => cea.ycbcr444 = true,
        _ => {}
    }
    let mut b = if kind == 1 { EdidBuilder::dvi() } else { EdidBuilder { cea: Some(cea), ..Default::default() } };
    if kind == 2 {
        let mut blk = [0u8; 128];
        blk[0] = 0x02;
        blk[1] = 3;
        blk[2] = 4;
        b.more = vec![blk, blk];
    }
    if fault == 2 {
        b.version = (1, 2);
    }
    let mut e = b.build();
    if fault == 1 {
        e[20] ^= 0x40;
    } else if fault == 2 {
        let mut a = [0u8; 128];
        a.copy_from_slice(&e[..128]);
        checksum_fix(&mut a);
        e[..128].copy_from_slice(&a);
    }
    (e, kind != 1)
}

impl Foreign for HdmiDdcSink {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (edid_bytes, claims_hdmi) = build_edid(param(init, "KIND", 0), param(init, "PHYS", 0x1000) as u16, param(init, "DC", 0) != 0, param(init, "AI", 0) != 0, init.plusarg("EDID_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or_else(|| param(init, "EDID_FAULT", 0)));
        let pending_edid = edid::check(&edid_bytes, claims_hdmi).into_iter().map(|v| (v.rule.id().to_string(), format!("{v}"))).collect();
        let pulse = param(init, "HPD_PULSE_PS", 100_000_000_000) as u64;
        let hpd_fault = init.plusarg("HPD_FAULT=");
        let mut hpd = HpdSink::new(param(init, "HPD_DELAY_PS", 200_000_000) as u64, if hpd_fault == Some("pulse") { pulse / 2 } else { pulse });
        hpd.fault_ignore_5v = hpd_fault == Some("5v");
        HdmiDdcSink {
            ddc: DdcSink::new(&edid_bytes),
            hpd,
            chk: DdcChecker::new(),
            rep: Reporter::new(init),
            tb: TimeBase::new(init),
            nack: init.plusarg("DDC_FAULT=") == Some("nack"),
            pulse_fault: hpd_fault == Some("pulse"),
            change_at: param(init, "CHANGE_AT_PS", 0) as u64,
            changed: false,
            changed_edid: build_edid(if param(init, "CHANGE_KIND", -1) >= 0 { param(init, "CHANGE_KIND", -1) } else { param(init, "KIND", 0) }, (param(init, "PHYS", 0x1000) as u16) ^ 0x3000, param(init, "DC", 0) != 0, param(init, "AI", 0) != 0, 0).0,
            pending_edid,
            printed_d: 0,
            printed_i: 0,
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            p5v: idx_in(init, "p5v"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
            o_hpd: idx_out(init, "hpd"),
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_scl, 0);
        io.set_output(self.o_sda, 0);
        io.set_output(self.o_hpd, 0);
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        let name = self.rep.name.clone();
        self.tb.guard(io, &format!("HDMI DDC sink {name}"), w);
        let t = self.tb.ps(io);
        for (id, line) in std::mem::take(&mut self.pending_edid) {
            self.rep.violation(io, "HDMI", &id, &line);
        }
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let p5v = bit(io, self.p5v, false);
        if self.change_at != 0 && !self.changed && t >= self.change_at {
            self.changed = true;
            self.hpd.edid_changed(t);
            self.ddc = DdcSink::new(&self.changed_edid);
        }
        let hpd = self.hpd.eval(t, p5v);
        let d = if self.nack { Default::default() } else { self.ddc.eval(t, bus) };
        self.chk.eval(t, bus.scl, bus.sda, p5v, hpd);
        while self.printed_d < self.chk.violations.len() {
            let v = &self.chk.violations[self.printed_d];
            let (id, line) = (v.rule.id(), format!("{v}"));
            self.printed_d += 1;
            self.rep.violation(io, "HDMI", id, &line);
        }
        while self.printed_i < self.chk.i2c_violations.len() {
            let v = &self.chk.i2c_violations[self.printed_i];
            let (id, line) = (v.rule.id(), format!("{v}"));
            self.printed_i += 1;
            self.rep.violation(io, "I2C", id, &line);
        }
        let _ = self.pulse_fault;
        io.set_output(self.o_scl, u64::from(d.scl_lo));
        io.set_output(self.o_sda, u64::from(d.sda_lo));
        io.set_output(self.o_hpd, u64::from(hpd));
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}
