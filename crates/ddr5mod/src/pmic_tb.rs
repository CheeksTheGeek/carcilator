// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scoreboard scenarios for the PMIC (PMIC5100 and the PMIC5000 / 5010 deltas) and the TS5111: timed host scripts with the spec's limits
//! as expected values. A failed check is a finding of the rule it belongs to; the device defect of a rule must fail exactly that rule.

use crate::pmic::{MS, Pmic, PmicFault, PmicKind, PmicRule, T10_MAX, TMGMT_MAX, TOV_DISABLE_MAX, TVIN_TO_EN_MIN, US};
use crate::sb::SbDev;
use crate::ts5111::{TSENSE_SA_PS, Ts5111, TsFault, TsRule};
use periph::Ps;

fn pm_write(p: &mut Pmic, t: Ps, reg: u8, v: u8) -> bool {
    if !p.select(t, false) {
        return false;
    }
    p.wr(t, reg);
    p.wr(t, v);
    p.stop(t);
    true
}

fn pm_read(p: &mut Pmic, t: Ps, reg: u8) -> Option<u8> {
    if !p.select(t, false) {
        return None;
    }
    p.wr(t, reg);
    p.select(t, true);
    let v = p.rd(t);
    p.stop(t);
    Some(v)
}

/// Run the scenario of `rule`. For the `I*` rules `legal` = true runs the at-limit twin that must stay clean. Returns the rules found
/// (scoreboard failures and device findings), one entry per finding.
pub fn run_pmic(rule: PmicRule, kind: PmicKind, fault: Option<PmicFault>, legal: bool) -> Vec<(PmicRule, String)> {
    let mut out: Vec<(PmicRule, String)> = Vec::new();
    let mut p = Pmic::new(kind, 7);
    p.fault = fault;
    p.vin_stable(0);
    let ready = p.t18 + p.tmgmt; // the model's management-ready time
    let mut chk = |ok: bool, r: PmicRule, m: &str| {
        if !ok {
            out.push((r, m.to_string()));
        }
    };
    let tstart = TVIN_TO_EN_MIN + 10 * MS; // a time at which everything is up and VR Enable is allowed
    let sel_regs = |p: &mut Pmic, t: Ps| {
        pm_write(p, t, 0x40, 0x58);
    };
    match rule {
        PmicRule::I1 => {
            sel_regs(&mut p, ready + MS);
            // the model's management interface is ready (< 6.5 ms) before the earliest legal enable
            let tt = if legal { TVIN_TO_EN_MIN } else { TVIN_TO_EN_MIN - 1 };
            pm_write(&mut p, tt, 0x32, 0x80);
            for f in std::mem::take(&mut p.findings) {
                out.push((f.0, f.2));
            }
            return out;
        }
        PmicRule::I2 => {
            if legal {
                sel_regs(&mut p, ready + MS);
            }
            pm_write(&mut p, tstart, 0x32, 0x80);
            for f in std::mem::take(&mut p.findings) {
                out.push((f.0, f.2));
            }
            return out;
        }
        PmicRule::O1 => {
            let t18max = kind.t18_max();
            chk(!p.outputs(0).v18, PmicRule::O1, "VOUT_1.8V good at VIN_Bulk");
            chk(p.outputs(t18max).v18, PmicRule::O1, "VOUT_1.8V not good at t1.8V_Ready max");
            chk(p.outputs(t18max + T10_MAX).v10, PmicRule::O1, "VOUT_1.0V not good at its limit");
            chk(p.outputs(t18max + TMGMT_MAX).mgmt_ready, PmicRule::O1, "management not ready at tManagement_Ready max");
            sel_regs(&mut p, tstart - MS);
            pm_write(&mut p, tstart, 0x32, 0x80);
            let n = kind.switches();
            let all = (1u8 << n) - 1;
            chk(p.outputs(tstart + p.t_step - 1).sw == 0, PmicRule::O1, "a regulator on before its sequence step");
            chk(p.outputs(tstart + p.t_step * n as Ps).sw == all, PmicRule::O1, &format!("not all {n} regulators on after the sequence"));
            chk(!p.outputs(tstart + p.t_pg - 1).pwr_good, PmicRule::O1, "PWR_GOOD before the output regulators are ready");
            chk(p.outputs(tstart + p.t_pg + 1).pwr_good, PmicRule::O1, "PWR_GOOD missing after the sequence");
            let r8 = pm_read(&mut p, tstart + 20 * MS, 0x08).unwrap_or(0xff);
            chk(r8 & 0x2c == 0x2c, PmicRule::O1, &format!("R08 power-good status {r8:02X}"));
            let r9 = pm_read(&mut p, tstart + 20 * MS, 0x09).unwrap_or(0xff);
            chk(r9 & 0x20 != 0, PmicRule::O1, "R09[5] VOUT_1.8V status");
        }
        PmicRule::O2 => {
            sel_regs(&mut p, tstart - MS);
            pm_write(&mut p, tstart, 0x32, 0x80);
            let t = tstart + 20 * MS;
            chk(p.pwr_good(t), PmicRule::O2, "no PWR_GOOD before the disable");
            pm_write(&mut p, t, 0x32, 0x00);
            chk(!p.pwr_good(t + US), PmicRule::O2, "PWR_GOOD still high after VR Disable");
            chk(p.outputs(t + 2 * MS).sw == 0, PmicRule::O2, "regulators still on 2 ms after VR Disable");
        }
        PmicRule::O3 => {
            sel_regs(&mut p, tstart - MS);
            pm_write(&mut p, tstart, 0x32, 0x80);
            let t = tstart + 20 * MS;
            let before = pm_read(&mut p, t, 0x08).unwrap_or(0);
            chk(before & 0x20 != 0, PmicRule::O3, "SWA status not set before the clear");
            pm_write(&mut p, t, 0x10, 0x20);
            let after = pm_read(&mut p, t, 0x08).unwrap_or(0xff);
            chk(after & 0x20 == 0, PmicRule::O3, "R10[5] did not clear R08[5]");
            chk(pm_read(&mut p, t, 0x10) == Some(0), PmicRule::O3, "the clear bit does not read 0");
        }
        PmicRule::O4 => {
            let t = ready + MS;
            pm_write(&mut p, t, 0x08, 0xFF);
            pm_write(&mut p, t, 0x00, 0xA5);
            chk(pm_read(&mut p, t, 0x08) == Some(0), PmicRule::O4, "a write changed the read-only status R08");
            chk(pm_read(&mut p, t, 0x00) == Some(0), PmicRule::O4, "reserved R00 does not read 0");
            pm_write(&mut p, t, 0x15, 0x04);
            chk(pm_read(&mut p, t, 0x15) == Some(0x04), PmicRule::O4, "mask register R15 not writable");
        }
        PmicRule::O5 => {
            sel_regs(&mut p, tstart - MS);
            pm_write(&mut p, tstart, 0x32, 0x80);
            let t = tstart + 20 * MS;
            p.output_ov(t);
            chk(!p.pwr_good(t + TOV_DISABLE_MAX), PmicRule::O5, "PWR_GOOD high tOutput_OV_VR_Disable after the over-voltage");
            chk(pm_read(&mut p, t + TOV_DISABLE_MAX, 0x0A).is_some_and(|v| v & 0x80 != 0), PmicRule::O5, "R0A[7] not set");
            chk(p.outputs(t + TOV_DISABLE_MAX + 2 * MS).sw == 0, PmicRule::O5, "regulators still on after the automatic shut-down");
        }
        PmicRule::O6 => {
            sel_regs(&mut p, tstart - MS);
            pm_write(&mut p, tstart, 0x32, 0x80 | 0x20);
            let t = tstart + 20 * MS;
            chk(p.pwr_good(t), PmicRule::O6, "PWR_GOOD not asserted");
            p.pwr_good_in(t, false);
            chk(!p.pwr_good(t + 10 * US), PmicRule::O6, "PWR_GOOD input low did not disable the regulators");
        }
        PmicRule::O7 => {
            let mut bus = crate::sb::SbBus::new();
            let mut q = Pmic::new(kind, 7);
            q.fault = fault;
            q.vin_stable(0);
            bus.add(Box::new(q));
            bus.advance(ready + MS);
            chk(bus.i2c_write(0x4F, &[0x04], false).addr_ack, PmicRule::O7, "no answer at 1001 111");
            chk(!bus.i2c_write(0x5F, &[0x04], false).addr_ack, PmicRule::O7, "answers at a wrong address");
        }
        PmicRule::O8 => {
            chk(pm_read(&mut p, ready - 1, 0x04).is_none(), PmicRule::O8, "answered before tManagement_Ready");
            chk(pm_read(&mut p, ready, 0x04).is_some(), PmicRule::O8, "not ready at the management-ready time");
        }
    }
    for f in std::mem::take(&mut p.findings) {
        out.push((f.0, f.2));
    }
    out
}

/// TS5111 scenarios.
pub fn run_ts(rule: TsRule, fault: Option<TsFault>) -> Vec<(TsRule, String)> {
    let mut out = Vec::new();
    let mut t = Ts5111::new(false);
    t.fault = fault;
    let on = TSENSE_SA_PS + 1;
    let rd = |t: &mut Ts5111, tm: Ps, reg: u8, n: usize| -> Option<Vec<u8>> {
        if !t.select(tm, false) {
            return None;
        }
        t.wr(tm, reg);
        t.select(tm, true);
        let v: Vec<u8> = (0..n).map(|_| t.rd(tm)).collect();
        t.stop(tm);
        Some(v)
    };
    let mut chk = |ok: bool, m: &str| {
        if !ok {
            out.push((rule, m.to_string()));
        }
    };
    match rule {
        TsRule::O1 => {
            chk(rd(&mut t, on, 0, 2) == Some(vec![0x51, 0x11]), "MR0 / MR1");
        }
        TsRule::O2 => {
            chk(t.addr7() == Some(0x17), "SA low address 0010 111");
            let hi = Ts5111::new(true);
            chk(hi.addr7() == Some(0x37), "SA high address 0110 111");
            t.select(on, false);
            t.wr(on, 0x07);
            t.wr(on, 0x04); // HID = 010
            t.stop(on);
            chk(t.addr7() == Some(0x12), "MR7 write did not move the address to 0010 010");
        }
        TsRule::O3 => {
            for (c, lo, hi) in [(95.0f64, 0xF0u8, 0x05u8), (-40.0, 0x80, 0x1D), (0.75, 0x0C, 0x00)] {
                t.set_temp_c(c);
                let v = rd(&mut t, on, 0x31, 2).unwrap_or_default();
                chk(v == [lo, hi], &format!("{c} C read {v:02X?}"));
            }
        }
        TsRule::O4 => {
            chk(rd(&mut t, TSENSE_SA_PS - 1, 0, 1).is_none(), "answered before tSense_SA");
            chk(rd(&mut t, TSENSE_SA_PS, 0, 1).is_some(), "not answering at tSense_SA");
        }
        TsRule::O5 => {
            let enc = |c: f64| {
                let q = ((c * 4.0).round() as i16) & 0x7ff;
                [(((q & 0x3f) << 2) as u8), ((q >> 6) & 0x1f) as u8]
            };
            for (reg, c) in [(0x1C, 75.0), (0x1E, 5.0), (0x20, 90.0), (0x22, 0.0)] {
                let e = enc(c);
                t.select(on, false);
                t.wr(on, reg);
                t.wr(on, e[0]);
                t.wr(on, e[1]);
                t.stop(on);
            }
            t.set_temp_c(80.0);
            chk(rd(&mut t, on, 0x33, 1) == Some(vec![1]), "MR51 high flag");
            t.select(on, false);
            t.wr(on, 0x13);
            t.wr(on, 0x01);
            t.stop(on);
            chk(rd(&mut t, on, 0x33, 1) == Some(vec![0]), "MR19 did not clear the flag");
            t.select(on, false);
            t.wr(on, 0x00);
            t.wr(on, 0xAA);
            t.stop(on);
            chk(rd(&mut t, on, 0x00, 1) == Some(vec![0x51]), "a write changed read-only MR0");
        }
    }
    out
}
