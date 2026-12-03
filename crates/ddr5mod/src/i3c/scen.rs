// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenarios of the sideband rules: one key per rule variant, each in a violating form (`neg`: a controller waveform with one changed
//! timing / byte, or a device defect) and its clean twin. Used by the Rust-level runner (`run`) and by the Carcilator host / device
//! modules (`ddr5mod-carc`), which build the same scenario from the key.

use super::ctl::{Op, Res};
use super::sim::{Sim, seq};
use super::tgt::{Tgt, TgtFault};
use super::{I3cRule, Ps, Timing};
use crate::pmic::{Pmic, PmicFault, PmicKind, T10_MAX, TMGMT_MAX, TOV_DISABLE_MAX, TVIN_TO_EN_MIN};
use crate::sb::{SbDev, ccc};
use crate::spd5::{self, ModType, Spd5};
use crate::spd5118::{Hub, HubFault};
use crate::ts5111::{TSENSE_SA_PS, Ts5111, TsFault};

pub const HUB: u8 = 0x50;
pub const PMIC: u8 = 0x4F;
pub const TS: u8 = 0x17;
const MS: Ps = 1_000_000_000;
const US: Ps = 1_000_000;
/// The controller starts its first operation 2 us in; the PMIC scenarios begin with `Stim(1)` (VIN_Bulk stable) there.
const T_VIN: Ps = 2_000_000;

/// How the host judges the result list (the scoreboard rules that the pin monitor cannot see).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judge {
    None,
    /// D6: the register read before and after a write with a bad PEC is the same
    Discard,
    /// D7: GETSTATUS shows the PEC error twice, then (after the global clear) not
    Status,
    /// D9: after the timed reset the device answers in I2C mode with MR18 = 0
    TimedReset,
    /// SPD5118 O7: SETAASA sets MR18[5], RSTDAA clears it
    HubO7,
    /// SPD5118 O8: SETHID moves the hub to the new HID address
    HubO8,
    /// SPD5118 O9: an NVM write wraps inside its 16-byte block and reads back unchanged
    HubO9,
    /// SPD5118 O10: a byte with a bad T bit is ignored and MR52[0] is set
    HubO10,
    /// SPD5118 O12: DEVCAP returns the hub's capability bytes
    HubO12,
    /// module bring-up: the SPD image read through the hub is judged by every SPD5 rule, PWR_GOOD, the PMIC status and the temperature
    Module,
    /// PMIC / TS5111 output rules: the probes, acknowledges and bytes of the scenario judged by key
    Dev,
}

pub struct Scen {
    pub key: String,
    pub neg: bool,
    /// the rule a violating run must show (`None` for the clean base run)
    pub rule: Option<I3cRule>,
    pub timing: Timing,
    pub ops: Vec<Op>,
    pub fault: Option<TgtFault>,
    /// die temperature of the hub (above the limit: pending interrupt)
    pub hub_temp: Option<f64>,
    pub judge: Judge,
    /// the module type of the SPD image the hub holds (module bring-up scenarios)
    pub spd: Option<ModType>,
    /// the PMIC kind / defect and the TS5111 defect of the `PMIC-*` / `TS-*` scenarios
    pub pmic_kind: PmicKind,
    pub pmic_fault: Option<PmicFault>,
    pub ts_fault: Option<TsFault>,
    /// the rule a PMIC / TS scenario shows when violating (`neg`)
    pub dev_rule: Option<&'static str>,
    /// a hub defect (the hub scenarios `HO*`)
    pub hub_fault: Option<HubFault>,
    /// the SPD5118 rule id a hub scenario judges
    pub hub_rule: Option<&'static str>,
    /// a host rule the scenario violates on purpose (the error packet the device has to survive): its findings are expected
    pub injected: Option<I3cRule>,
}

/// The hub scenarios: key, SPD5118 rule id, defect name.
pub const HUB_KEYS: &[(&str, &str, &str)] = &[
    ("HO7", "SPD5118-O7", "no_setaasa"),
    ("HO8", "SPD5118-O8", "no_sethid"),
    ("HO9", "SPD5118-O9", "nvm_flip"),
    ("HO10", "SPD5118-O10", "no_parity"),
    ("HO12", "SPD5118-O12", "bad_devcap"),
];

/// The PMIC and TS5111 scenarios: key, rule id, defect name (empty: the violating form is a host script, `PMIC-I*`).
pub const DEV_KEYS: &[(&str, &str, &str)] = &[
    ("PMIC-I1", "PMIC-I1", ""),
    ("PMIC-I2", "PMIC-I2", ""),
    ("PMIC-O1", "PMIC-O1", "slow_18"),
    ("PMIC-O1b", "PMIC-O1", "slow_18"),
    ("PMIC-O2", "PMIC-O2", "pg_stuck"),
    ("PMIC-O3", "PMIC-O3", "no_clear"),
    ("PMIC-O4", "PMIC-O4", "status_writable"),
    ("PMIC-O5", "PMIC-O5", "no_ov_shutdown"),
    ("PMIC-O6", "PMIC-O6", "pg_in_ignored"),
    ("PMIC-O7", "PMIC-O7", "bad_addr"),
    ("PMIC-O8", "PMIC-O8", "early_mgmt"),
    ("TS-O1", "TS5111-O1", "bad_id"),
    ("TS-O2", "TS5111-O2", "bad_lid"),
    ("TS-O3", "TS5111-O3", "ts_sign"),
    ("TS-O4", "TS5111-O4", "no_gate"),
    ("TS-O5", "TS5111-O5", "no_clear"),
];

/// Every key with the rule its violating form shows.
pub const KEYS: &[(&str, Option<I3cRule>)] = &[
    ("BASE", None),
    ("H1", Some(I3cRule::H1)),
    ("H1pp", Some(I3cRule::H1)),
    ("H2", Some(I3cRule::H2)),
    ("H2pp", Some(I3cRule::H2)),
    ("H3a", Some(I3cRule::H3)),
    ("H3b", Some(I3cRule::H3)),
    ("H3c", Some(I3cRule::H3)),
    ("H4", Some(I3cRule::H4)),
    ("H5", Some(I3cRule::H5)),
    ("H5pp", Some(I3cRule::H5)),
    ("H6", Some(I3cRule::H6)),
    ("H7", Some(I3cRule::H7)),
    ("H8", Some(I3cRule::H8)),
    ("H9", Some(I3cRule::H9)),
    ("D1", Some(I3cRule::D1)),
    ("D2", Some(I3cRule::D2)),
    ("D3", Some(I3cRule::D3)),
    ("D4", Some(I3cRule::D4)),
    ("D5", Some(I3cRule::D5)),
    ("D6", Some(I3cRule::D6)),
    ("D7", Some(I3cRule::D7)),
    ("D8", Some(I3cRule::D8)),
    ("D9", Some(I3cRule::D9)),
];

fn devctrl_pec() -> Vec<Op> {
    seq::bcast(super::code::DEVCTRL, &[0xE0, 0x00, 0x80], false)
}
fn devctrl_clear() -> Vec<Op> {
    // StartOffset 1: Byte 1 [3] = global clear, PEC_BL = 0 (one data byte), PEC enabled
    seq::bcast(super::code::DEVCTRL, &[0xE8, 0x00, 0x08], true)
}
fn setaasa() -> Vec<Op> {
    seq::bcast(ccc::SETAASA, &[], false)
}
fn bad_pec_write() -> Vec<Op> {
    vec![Op::Start, Op::Addr(HUB, false), Op::WrSdr(0x1E), Op::WrSdr(0xAA), Op::WrSdr(0xBB), Op::WrPecBad, Op::Stop]
}

fn base_ops() -> Vec<Op> {
    let mut v = vec![Op::Idle(10 * MS)];
    v.extend(seq::i2c_read(HUB, &[0x00], 2));
    v.extend(seq::i2c_read(PMIC, &[0x04], 1));
    v.extend(seq::i2c_read(TS, &[0x00], 2));
    v.extend(setaasa());
    v.extend(seq::sdr_read(HUB, &[0x00], 2, false));
    v.extend(seq::sdr_read(PMIC, &[0x04], 1, false));
    v.extend(seq::sdr_read(TS, &[0x00], 2, false));
    v.extend(seq::bcast(ccc::DISEC_B, &[0x01], false));
    v.extend(seq::bcast(ccc::ENEC_B, &[0x01], false));
    v.extend(seq::direct_get(ccc::GETSTATUS, HUB, 2, false));
    v.extend(seq::direct_get(ccc::DEVCAP, HUB, 2, false));
    v.extend(devctrl_pec());
    v.extend(seq::sdr_write(HUB, &[0x1E, 0x34, 0x12], true));
    v.extend(seq::sdr_read(HUB, &[0x1E], 2, true));
    v.extend(seq::sdr_read(PMIC, &[0x04], 2, true));
    v.extend(seq::sdr_read(TS, &[0x00], 2, true));
    v.extend(seq::bcast(ccc::RSTDAA, &[], true));
    v.extend(seq::i2c_read(HUB, &[0x00], 1));
    v
}

fn temp_code(c: f64) -> u64 {
    (((c * 4.0).round() as i16) & 0x7ff) as u64
}

fn ts_ops(key: &str) -> Vec<Op> {
    let on = (TSENSE_SA_PS as Ps) + 100 * US;
    let mut v = vec![Op::Until(on)];
    let enc = |c: f64| {
        let q = ((c * 4.0).round() as i16) & 0x7ff;
        [(((q & 0x3f) << 2) as u8), ((q >> 6) & 0x1f) as u8]
    };
    match key {
        "TS-O1" => v.extend(seq::i2c_read(TS, &[0x00], 2)),
        "TS-O2" => {
            let probe = |a: u8| vec![Op::Start, Op::Addr(a, false), Op::Stop];
            v.extend(probe(0x17));
            v.extend(probe(0x37));
            v.extend(seq::i2c_write(TS, &[0x07, 0x04]));
            v.extend(probe(0x12));
            v.extend(probe(0x17));
        }
        "TS-O3" => {
            for c in [95.0, -40.0, 0.75] {
                v.push(Op::Stim(temp_code(c)));
                v.extend(seq::i2c_read(TS, &[0x31], 2));
            }
        }
        "TS-O4" => {
            v = vec![Op::Until((TSENSE_SA_PS as Ps) - 100 * US), Op::Start, Op::Addr(TS, false), Op::Stop, Op::Until((TSENSE_SA_PS as Ps) + 100 * US), Op::Start, Op::Addr(TS, false), Op::Stop];
        }
        _ => {
            for (reg, c) in [(0x1C, 75.0), (0x1E, 5.0), (0x20, 90.0), (0x22, 0.0)] {
                let e = enc(c);
                v.extend(seq::i2c_write(TS, &[reg, e[0], e[1]]));
            }
            v.push(Op::Stim(temp_code(80.0)));
            v.extend(seq::i2c_read(TS, &[0x33], 1));
            v.extend(seq::i2c_write(TS, &[0x13, 0x01]));
            v.extend(seq::i2c_read(TS, &[0x33], 1));
            v.extend(seq::i2c_write(TS, &[0x00, 0xAA]));
            v.extend(seq::i2c_read(TS, &[0x00], 1));
        }
    }
    v
}

/// The model values of a PMIC: (t1.8V_Ready max, management ready, switch step, PWR_GOOD delay, switches).
fn pm_model(kind: PmicKind) -> (Ps, Ps, Ps, Ps, usize) {
    let p = Pmic::new(kind, 7);
    (kind.t18_max() as Ps, (p.t18 + p.tmgmt) as Ps, p.t_step as Ps, p.t_pg as Ps, kind.switches())
}

fn pmic_ops(key: &str, neg: bool, kind: PmicKind) -> Vec<Op> {
    let (t18max, ready, step, pg, n) = pm_model(kind);
    let _ = (step, pg, n);
    let v0 = T_VIN;
    let sel = || seq::i2c_write(PMIC, &[0x40, 0x58]);
    let en = |x: u8| seq::i2c_write(PMIC, &[0x32, 0x80 | x]);
    let tstart = v0 + (TVIN_TO_EN_MIN as Ps) + 10 * (MS as Ps);
    let ms = MS;
    let us = US;
    let mut v = vec![Op::Stim(1)];
    let base = |v: &mut Vec<Op>| {
        v.push(Op::Until(tstart - ms));
        v.extend(sel());
        v.push(Op::Until(tstart));
        v.extend(en(0));
    };
    let rd = |reg: u8| seq::i2c_read(PMIC, &[reg], 1);
    let (tstep, tpg) = (pm_model(kind).2, pm_model(kind).3);
    match key {
        "PMIC-I1" => {
            v.push(Op::Until(v0 + ready + ms));
            v.extend(sel());
            // the data byte of the enable lands about 30 us after the start of the transaction
            v.push(Op::Until(v0 + TVIN_TO_EN_MIN as Ps - if neg { 100 * us } else { 0 }));
            v.extend(en(0));
        }
        "PMIC-I2" => {
            v.push(Op::Until(v0 + ready + ms));
            if !neg {
                v.extend(sel());
            }
            v.push(Op::Until(tstart));
            v.extend(en(0));
        }
        "PMIC-O1" | "PMIC-O1b" => {
            for (at, _) in [(v0 + 2_000, 0), (v0 + t18max + 2_000, 0), (v0 + t18max + T10_MAX as Ps + 2_000, 0), (v0 + t18max + TMGMT_MAX as Ps + 2_000, 0)] {
                v.push(Op::Until(at));
                v.push(Op::Probe);
            }
            base(&mut v);
            let nn = kind.switches() as Ps;
            for at in [tstart + tstep - 100 * us, tstart + tpg - 100 * us, tstart + (nn * tstep).max(tpg) + 200 * us] {
                v.push(Op::Until(at));
                v.push(Op::Probe);
            }
            v.push(Op::Until(tstart + 20 * ms));
            v.extend(rd(0x08));
            v.extend(rd(0x09));
        }
        "PMIC-O2" => {
            base(&mut v);
            let t = tstart + 20 * ms;
            v.push(Op::Until(t));
            v.push(Op::Probe);
            v.extend(seq::i2c_write(PMIC, &[0x32, 0x00]));
            v.push(Op::Until(t + 300 * us));
            v.push(Op::Probe);
            v.push(Op::Until(t + 2_300 * us));
            v.push(Op::Probe);
        }
        "PMIC-O3" => {
            base(&mut v);
            v.push(Op::Until(tstart + 20 * ms));
            v.extend(rd(0x08));
            v.extend(seq::i2c_write(PMIC, &[0x10, 0x20]));
            v.extend(rd(0x08));
            v.extend(rd(0x10));
        }
        "PMIC-O4" => {
            v.push(Op::Until(v0 + ready + ms));
            v.extend(seq::i2c_write(PMIC, &[0x08, 0xFF]));
            v.extend(seq::i2c_write(PMIC, &[0x00, 0xA5]));
            v.extend(rd(0x08));
            v.extend(rd(0x00));
            v.extend(seq::i2c_write(PMIC, &[0x15, 0x04]));
            v.extend(rd(0x15));
        }
        "PMIC-O5" => {
            base(&mut v);
            let t = tstart + 20 * ms;
            v.push(Op::Until(t));
            v.push(Op::Stim(1 | 2));
            v.push(Op::Until(t + TOV_DISABLE_MAX as Ps + 2_000));
            v.push(Op::Probe);
            v.extend(rd(0x0A));
            v.push(Op::Until(t + 2_500 * us));
            v.push(Op::Probe);
        }
        "PMIC-O6" => {
            v.push(Op::Until(tstart - ms));
            v.extend(sel());
            v.push(Op::Until(tstart));
            v.extend(en(0x20));
            let t = tstart + 20 * ms;
            v.push(Op::Until(t));
            v.push(Op::Probe);
            v.push(Op::Stim(1 | 4));
            v.push(Op::Until(t + 10 * us));
            v.push(Op::Probe);
        }
        "PMIC-O7" => {
            v.push(Op::Until(v0 + ready + ms));
            v.extend([Op::Start, Op::Addr(PMIC, false), Op::Stop, Op::Start, Op::Addr(0x5F, false), Op::Stop]);
        }
        _ => {
            // PMIC-O8: the management interface is not ready before tManagement_Ready
            v.push(Op::Until(v0 + ready - 100 * us));
            v.extend([Op::Start, Op::Addr(PMIC, false), Op::Stop]);
            v.push(Op::Until(v0 + ready + 100 * us));
            v.extend([Op::Start, Op::Addr(PMIC, false), Op::Stop]);
        }
    }
    v
}

/// Build the scenario `key` in its violating (`neg`) or clean form; every scheduled time is a multiple of `q` ps.
pub fn build(key: &str, neg: bool, q: Ps) -> Scen {
    let mut tm = Timing::new(1_000_000, 1_000_000, q);
    let tm_pp = Timing::new(1_000_000, 12_500_000, q);
    let mut s = Scen {
        key: key.to_string(),
        neg,
        rule: KEYS.iter().find(|k| k.0 == key).and_then(|k| k.1),
        timing: tm,
        ops: Vec::new(),
        fault: None,
        hub_temp: None,
        judge: Judge::None,
        spd: None,
        pmic_kind: PmicKind::P5100,
        pmic_fault: None,
        ts_fault: None,
        dev_rule: None,
        hub_fault: None,
        hub_rule: None,
        injected: None,
    };
    let sdr_traffic = || {
        let mut v = setaasa();
        v.extend(seq::sdr_write(HUB, &[0x1E, 0x34, 0x12], false));
        v.extend(seq::sdr_read(HUB, &[0x1E], 2, false));
        v
    };
    let i2c_traffic = || {
        let mut v = seq::i2c_read(HUB, &[0x00], 2);
        v.extend(seq::i2c_write(HUB, &[0x1E, 0x11]));
        v
    };
    let ns = |n: Ps| n * 1000;
    match key {
        "BASE" => s.ops = base_ops(),
        "H1" => {
            tm.lo_od = if neg { ns(499) } else { ns(500) };
            s.ops = i2c_traffic();
        }
        "H1pp" => {
            tm = tm_pp;
            tm.lo_pp = if neg { ns(34) } else { ns(35) };
            tm.dly_pp = ns(14);
            s.ops = sdr_traffic();
        }
        "H2" => {
            tm.hi_od = if neg { ns(259) } else { ns(260) };
            s.ops = i2c_traffic();
        }
        "H2pp" => {
            tm = tm_pp;
            tm.hi_pp = if neg { ns(34) } else { ns(35) };
            s.ops = sdr_traffic();
        }
        "H3a" => {
            tm.su_sta = if neg { ns(259) } else { ns(260) };
            s.ops = i2c_traffic();
        }
        "H3b" => {
            tm.hd_sta = if neg { ns(259) } else { ns(260) };
            s.ops = i2c_traffic();
        }
        "H3c" => {
            tm.su_sto = if neg { ns(259) } else { ns(260) };
            s.ops = i2c_traffic();
        }
        "H4" => {
            tm.t_buf = if neg { ns(499) } else { ns(500) };
            s.ops = i2c_traffic();
        }
        "H5" => {
            tm.dly_od = tm.lo_od - if neg { ns(49) } else { ns(50) };
            s.ops = i2c_traffic();
        }
        "H5pp" => {
            tm = tm_pp;
            tm.dly_pp = tm.lo_pp - if neg { ns(7) } else { ns(8) };
            s.ops = sdr_traffic();
        }
        "H6" => {
            let mut v = setaasa();
            let b = 0x34;
            v.extend([Op::Start, Op::Addr(HUB, false), Op::WrSdr(0x1E), if neg { Op::WrSdrBadT(b) } else { Op::WrSdr(b) }, Op::Stop]);
            s.ops = v;
        }
        "H7" => {
            let mut v = setaasa();
            v.extend(devctrl_pec());
            v.extend([Op::Start, Op::Addr(HUB, false), Op::WrSdr(0x1E), Op::WrSdr(0x34), if neg { Op::WrPecBad } else { Op::WrPec }, Op::Stop]);
            s.ops = v;
        }
        "H8" => {
            s.ops = vec![Op::Start, if neg { Op::AddrPp(HUB, false) } else { Op::Addr(HUB, false) }, Op::Wr(0x00), Op::Start, Op::Addr(HUB, true), Op::RdI2c(false), Op::Stop];
        }
        "H9" => {
            let mut v = vec![Op::Start, Op::Addr(0x7E, false), Op::WrSdr(ccc::SETAASA)];
            v.push(if neg { Op::Start } else { Op::Stop });
            if !neg {
                v.push(Op::Start);
            }
            v.extend([Op::Addr(0x7E, false), Op::WrSdr(ccc::DISEC_B), Op::WrSdr(0x01), Op::Stop]);
            s.ops = v;
        }
        "D1" => {
            s.fault = neg.then_some(TgtFault::LateOut);
            s.ops = sdr_traffic();
        }
        "D2" => {
            s.fault = neg.then_some(TgtFault::AckPushPull);
            // an NVM write starts the hub's write cycle (5 ms): the next address is NACKed
            s.ops = vec![Op::Start, Op::Addr(HUB, false), Op::Wr(0x80), Op::Wr(0x55), Op::Stop, Op::Start, Op::Addr(HUB, false), Op::Stop];
        }
        "D3" => {
            s.fault = neg.then_some(TgtFault::HoldBus);
            let mut v = setaasa();
            v.extend(seq::sdr_read(HUB, &[0x00], 2, false));
            s.ops = v;
        }
        "D4" => {
            s.fault = neg.then_some(TgtFault::TAlwaysZero);
            let mut v = setaasa();
            v.extend(seq::sdr_read(HUB, &[0x00], 3, false));
            s.ops = v;
        }
        "D5" => {
            s.fault = neg.then_some(TgtFault::BadPec);
            let mut v = setaasa();
            v.extend(devctrl_pec());
            v.extend(seq::sdr_read(HUB, &[0x1E], 2, true));
            s.ops = v;
        }
        "D6" => {
            s.fault = neg.then_some(TgtFault::ApplyBad);
            s.judge = Judge::Discard;
            s.injected = Some(I3cRule::H7);
            let mut v = setaasa();
            v.extend(devctrl_pec());
            v.extend(seq::sdr_read(HUB, &[0x1E], 2, true));
            v.extend(bad_pec_write());
            v.extend(seq::sdr_read(HUB, &[0x1E], 2, true));
            s.ops = v;
        }
        "D7" => {
            s.fault = neg.then_some(TgtFault::NoStatus);
            s.judge = Judge::Status;
            s.injected = Some(I3cRule::H7);
            let mut v = setaasa();
            v.extend(devctrl_pec());
            v.extend(bad_pec_write());
            v.extend(seq::direct_get(ccc::GETSTATUS, HUB, 2, true));
            v.extend(seq::direct_get(ccc::GETSTATUS, HUB, 2, true));
            v.extend(devctrl_clear());
            v.extend(seq::direct_get(ccc::GETSTATUS, HUB, 2, true));
            s.ops = v;
        }
        "D8" => {
            s.fault = neg.then_some(TgtFault::BadMdb);
            s.hub_temp = Some(130.0);
            let mut v = setaasa();
            v.extend(seq::bcast(ccc::ENEC_B, &[0x01], false));
            v.extend([Op::IbiListen(2 * MS), Op::IbiAck(true), Op::RdSdr(false), Op::RdSdr(false), Op::Stop]);
            s.ops = v;
        }
        "D9" => {
            s.fault = neg.then_some(TgtFault::NoTimedReset);
            s.judge = Judge::TimedReset;
            let mut v = setaasa();
            v.extend(devctrl_pec());
            v.extend([Op::Start, Op::HoldLow(52 * MS), Op::Stop]);
            v.extend(seq::i2c_read(HUB, &[0x12], 1));
            s.ops = v;
        }
        "HO7" | "HO8" | "HO9" | "HO10" | "HO12" => {
            let (_, id, f) = HUB_KEYS.iter().find(|k| k.0 == key).copied().unwrap();
            s.hub_rule = Some(id);
            s.hub_fault = if neg { HubFault::by_name(f) } else { None };
            let mut v = Vec::new();
            match key {
                "HO7" => {
                    s.judge = Judge::HubO7;
                    v.extend(seq::i2c_read(HUB, &[0x12], 1));
                    v.extend(setaasa());
                    // the pointer byte I2C-framed (not acknowledged by a hub in I3C mode, its T bit is a released line), the read ended the SDR
                    // way (a repeated START in the T clock; a hub still in I2C mode sees a NACK there)
                    v.extend([Op::Start, Op::Addr(HUB, false), Op::Wr(0x12), Op::Start, Op::Addr(HUB, true), Op::RdSdr(true), Op::Stop]);
                    v.extend(seq::bcast(ccc::RSTDAA, &[], false));
                    v.extend(seq::i2c_read(HUB, &[0x12], 1));
                }
                "HO8" => {
                    s.judge = Judge::HubO8;
                    v.extend(seq::bcast(ccc::SETHID, &[0x03], false));
                    v.extend([Op::Start, Op::Addr(0x53, false), Op::Stop, Op::Start, Op::Addr(HUB, false), Op::Stop]);
                }
                "HO9" => {
                    s.judge = Judge::HubO9;
                    v.extend(seq::i2c_write(HUB, &[0x0B, 0x08]));
                    let mut w = vec![0x80 | 0x0E, 0x05];
                    w.extend((0..20u8).map(|i| 0xA0 + i));
                    v.extend(seq::i2c_write(HUB, &w));
                    v.push(Op::Idle(6 * MS));
                    v.extend(seq::i2c_read(HUB, &[0x80, 0x05], 16));
                }
                "HO10" => {
                    s.judge = Judge::HubO10;
                    s.injected = Some(I3cRule::H6);
                    v.extend(setaasa());
                    v.extend([Op::Start, Op::Addr(HUB, false), Op::WrSdr(0x0B), Op::WrSdrBadT(0x02), Op::Stop]);
                    v.extend(seq::sdr_read(HUB, &[0x34], 1, false));
                    v.extend(seq::sdr_read(HUB, &[0x0B], 1, false));
                }
                _ => {
                    s.judge = Judge::HubO12;
                    v.extend(setaasa());
                    v.extend(seq::direct_get(ccc::DEVCAP, HUB, 2, false));
                }
            }
            s.ops = v;
        }
        k if DEV_KEYS.iter().any(|d| d.0 == k) => {
            let (_, id, f) = DEV_KEYS.iter().find(|d| d.0 == k).copied().unwrap();
            s.dev_rule = Some(id);
            s.judge = Judge::Dev;
            if k == "PMIC-O1b" {
                s.pmic_kind = PmicKind::P5000;
            }
            if neg && !f.is_empty() {
                if k.starts_with("PMIC") {
                    s.pmic_fault = PmicFault::by_name(f);
                } else {
                    s.ts_fault = TsFault::by_name(f);
                }
            }
            s.ops = if k.starts_with("PMIC") { pmic_ops(k, neg, s.pmic_kind) } else { ts_ops(k) };
        }
        "MOD" | "MOD-CU" => {
            let mt = if key == "MOD" { ModType::Rdimm } else { ModType::Cudimm };
            s.spd = Some(mt);
            s.judge = Judge::Module;
            let (_, ready, _, _, _) = pm_model(PmicKind::P5100);
            let v0 = T_VIN;
            let mut v = vec![Op::Stim(1), Op::Until(v0 + ready + MS)];
            for page in 0..8u8 {
                v.extend(seq::i2c_write(HUB, &[0x0B, page]));
                v.extend(seq::i2c_read(HUB, &[0x80], 128));
            }
            v.extend(seq::i2c_write(HUB, &[0x0B, 0]));
            v.push(Op::Until(v0 + 20 * MS));
            v.extend(seq::i2c_write(PMIC, &[0x40, 0x58]));
            v.push(Op::Until(v0 + 30 * MS));
            v.extend(seq::i2c_write(PMIC, &[0x32, 0x80]));
            v.push(Op::Until(v0 + 70 * MS));
            v.push(Op::Probe);
            v.extend(seq::i2c_read(PMIC, &[0x08], 1));
            v.push(Op::Stim(temp_code(41.25)));
            v.push(Op::Until(v0 + 80 * MS));
            v.extend(seq::i2c_read(TS, &[0x31], 2));
            s.ops = v;
        }
        _ => panic!("sideband scenario `{key}` does not exist"),
    }
    s.timing = tm;
    s
}

/// Judge the result list of the scoreboard rules (the pin monitor judges the others).
pub fn judge(s: &Scen, res: &[Res]) -> Vec<(&'static str, String)> {
    let bytes: Vec<u8> = res.iter().filter_map(|r| if let Res::Byte(b, _) = r { Some(*b) } else { None }).collect();
    let mut out = Vec::new();
    match s.judge {
        Judge::None => {}
        Judge::HubO7 => {
            let ok = bytes.len() >= 3 && bytes[0] & 0x20 == 0 && bytes[1] & 0x20 != 0 && bytes[2] & 0x20 == 0;
            if !ok {
                out.push(("SPD5118-O7", format!("MR18 read before SETAASA / after SETAASA / after RSTDAA: {bytes:02x?} (want bit 5 clear, set, clear)")));
            }
        }
        Judge::HubO8 => {
            let all: Vec<bool> = res.iter().filter_map(|r| if let Res::Ack(a) = r { Some(*a) } else { None }).collect();
            let acks = all[all.len().saturating_sub(2)..].to_vec();
            if acks.len() != 2 || !acks[0] || acks[1] {
                out.push(("SPD5118-O8", format!("address acknowledges after SETHID: {acks:?} (want the new address 0x53 acknowledged, the old one not)")));
            }
        }
        Judge::HubO9 => {
            let mut want = [0u8; 16];
            let mut p = 0x0E;
            for i in 0..20u8 {
                want[p] = 0xA0 + i;
                p = (p + 1) & 15;
            }
            if bytes != want {
                out.push(("SPD5118-O9", format!("NVM page read-back {bytes:02x?}, want {want:02x?}")));
            }
        }
        Judge::HubO10 => {
            // MR52 (bit 0 = parity error), MR11 (the ignored byte)
            if bytes.len() < 2 || bytes[0] & 1 == 0 || bytes[1] != 0 {
                out.push(("SPD5118-O10", format!("MR52 / MR11 after a byte with a bad T bit: {bytes:02x?} (want parity flag set, byte ignored)")));
            }
        }
        Judge::HubO12 => {
            if bytes != [0x03, 0x01] {
                out.push(("SPD5118-O12", format!("DEVCAP {bytes:02x?}, want 03 01")));
            }
        }
        Judge::Module => {
            let probes: Vec<u64> = res.iter().filter_map(|r| if let Res::Probe(p) = r { Some(*p) } else { None }).collect();
            if bytes.len() == 1024 + 3 {
                let img: [u8; 1024] = bytes[..1024].try_into().unwrap_or([0; 1024]);
                for r in spd5::check(&img) {
                    out.push((r.id(), format!("SPD image read through the hub breaks {}", r.id())));
                }
                if u8::from(s.spd == Some(ModType::Cudimm)) * 5 + u8::from(s.spd == Some(ModType::Rdimm)) != img[3] & 0xf {
                    out.push(("SPD5-S4", format!("key byte 3 low nibble {:#x} is not the module type of the scenario", img[3] & 0xf)));
                }
                if !(probes.len() == 1 && probes[0] >> 7 == 1 && bytes[1024] & 0x2c == 0x2c) {
                    out.push(("PMIC-O1", format!("PWR_GOOD probe {probes:02x?}, R08 {:#04x}", bytes[1024])));
                }
                let q = i16::from(bytes[1025] >> 2) | (i16::from(bytes[1026] & 0x1f) << 6);
                let t = f64::from((q << 5) >> 5) / 4.0;
                if (t - 41.25).abs() > 0.26 {
                    out.push(("TS5111-O3", format!("temperature {t} C, driven 41.25 C")));
                }
            } else {
                out.push(("SPD5-S1", format!("the SPD read returned {} bytes", bytes.len())));
            }
        }
        Judge::Dev => {
            let probes: Vec<u64> = res.iter().filter_map(|r| if let Res::Probe(p) = r { Some(*p) } else { None }).collect();
            let acks: Vec<bool> = res.iter().filter_map(|r| if let Res::Ack(a) = r { Some(*a) } else { None }).collect();
            let id = s.dev_rule.unwrap_or("");
            let mut bad = |m: String| out.push((id, m));
            let sw = |p: u64| (p >> 3) & 0xf;
            let all = (1u64 << s.pmic_kind.switches()) - 1;
            match s.key.as_str() {
                "PMIC-O1" | "PMIC-O1b" => {
                    let ok = probes.len() == 7
                        && probes[0] & 1 == 0
                        && probes[1] & 1 == 1
                        && probes[2] >> 1 & 1 == 1
                        && probes[3] >> 2 & 1 == 1
                        && sw(probes[4]) == 0
                        && probes[5] >> 7 == 0
                        && sw(probes[6]) == all
                        && probes[6] >> 7 == 1
                        && bytes.len() == 2
                        && bytes[0] & 0x2c == 0x2c
                        && bytes[1] & 0x20 != 0;
                    if !ok {
                        bad(format!("probes {probes:02x?} bytes {bytes:02x?}"));
                    }
                }
                "PMIC-O2" => {
                    if !(probes.len() == 3 && probes[0] >> 7 == 1 && probes[1] >> 7 == 0 && sw(probes[2]) == 0) {
                        bad(format!("PWR_GOOD / regulators around VR Disable: {probes:02x?}"));
                    }
                }
                "PMIC-O3" => {
                    if !(bytes.len() == 3 && bytes[0] & 0x20 != 0 && bytes[1] & 0x20 == 0 && bytes[2] == 0) {
                        bad(format!("R08 before / after the clear, R10: {bytes:02x?}"));
                    }
                }
                "PMIC-O4" => {
                    if bytes != [0, 0, 4] {
                        bad(format!("R08 / R00 / R15 after the writes: {bytes:02x?} (want 00 00 04)"));
                    }
                }
                "PMIC-O5" => {
                    if !(probes.len() == 2 && probes[0] >> 7 == 0 && sw(probes[1]) == 0 && bytes.len() == 1 && bytes[0] & 0x80 != 0) {
                        bad(format!("after the over-voltage: probes {probes:02x?} R0A {bytes:02x?}"));
                    }
                }
                "PMIC-O6" => {
                    if !(probes.len() == 2 && probes[0] >> 7 == 1 && probes[1] >> 7 == 0) {
                        bad(format!("PWR_GOOD before / after the PWR_GOOD input went low: {probes:02x?}"));
                    }
                }
                "PMIC-O7" => {
                    if acks != [true, false] {
                        bad(format!("address acknowledges {acks:?} (want 1001 111 acknowledged, 1011 111 not)"));
                    }
                }
                "PMIC-O8" | "TS-O4" => {
                    if acks != [false, true] {
                        bad(format!("acknowledge before / after the ready time: {acks:?}"));
                    }
                }
                "TS-O1" => {
                    if bytes != [0x51, 0x11] {
                        bad(format!("MR0 / MR1 {bytes:02x?}"));
                    }
                }
                "TS-O2" => {
                    if !(acks.len() == 7 && acks[0] && acks[1] && acks[5] && !acks[6]) {
                        bad(format!("address acknowledges {acks:?} (SA low 0x17, SA high 0x37, after MR7 = 0x04: 0x12 only)"));
                    }
                }
                "TS-O3" => {
                    if bytes != [0xF0, 0x05, 0x80, 0x1D, 0x0C, 0x00] {
                        bad(format!("temperature registers {bytes:02x?}"));
                    }
                }
                "TS-O5" => {
                    if bytes != [1, 0, 0x51] {
                        bad(format!("MR51 / MR51 after the clear / MR0 after a write: {bytes:02x?}"));
                    }
                }
                _ => {}
            }
        }
        Judge::Discard => {
            // two PEC reads of two bytes + PEC: the data bytes must not change
            if bytes.len() >= 6 && bytes[0] != bytes[3] {
                out.push(("I3C-D6", format!("register read {:#04x} before and {:#04x} after a write with a bad PEC", bytes[0], bytes[3])));
            } else if bytes.len() < 6 {
                out.push(("I3C-D6", format!("only {} bytes read", bytes.len())));
            }
        }
        Judge::Status => {
            if bytes.len() >= 9 {
                let pec = |k: usize| bytes[3 * k] & 0x80 != 0;
                if !pec(0) {
                    out.push(("I3C-D7", "GETSTATUS does not report the PEC error".to_string()));
                } else if !pec(1) {
                    out.push(("I3C-D7", "GETSTATUS cleared the PEC error by itself".to_string()));
                }
                if pec(2) && pec(0) {
                    out.push(("I3C-D7", "the PEC error survives the DEVCTRL global clear".to_string()));
                }
            } else {
                out.push(("I3C-D7", format!("only {} bytes read", bytes.len())));
            }
        }
        Judge::TimedReset => match bytes.last() {
            Some(0) => {}
            v => out.push(("I3C-D9", format!("MR18 reads {v:?} after the timed reset (want 0: I2C mode, PEC and parity disable cleared)"))),
        },
    }
    out
}

/// A device set of the scenario (Rust-level runner): the hub (with the scenario's defect and temperature), the PMIC and the TS5111.
pub fn add_devices(sim: &mut Sim, s: &Scen) {
    let mut hub = Hub::new(0);
    if let Some(mt) = s.spd {
        hub = hub.with_nvm(&Spd5::reference(mt).0);
    }
    hub.fault = s.hub_fault;
    if let Some(t) = s.hub_temp {
        hub.set_temp_c(t);
    }
    let mut th = Tgt::new(hub);
    th.fault = s.fault;
    sim.add(th);
    let mut pm = Pmic::new(s.pmic_kind, 7);
    pm.fault = s.pmic_fault;
    if !s.key.starts_with("PMIC") {
        pm.vin_stable(0);
    }
    sim.add(Tgt::new(pm));
    let mut ts = Ts5111::new(false);
    ts.powered_at = 0;
    ts.fault = s.ts_fault;
    sim.add(Tgt::new(ts));
    let mut ts_hi = Ts5111::new(true);
    ts_hi.powered_at = 0;
    sim.add(Tgt::new(ts_hi));
}

/// Run a scenario at Rust level: the pin monitor's findings and the host's judgment, as rule IDs.
pub fn run(key: &str, neg: bool) -> Vec<(&'static str, String)> {
    let q = 1000;
    let s = build(key, neg, q);
    let mut sim = Sim::new(s.timing, q);
    add_devices(&mut sim, &s);
    sim.ops(s.ops.clone());
    sim.run(200 * MS);
    let mut out: Vec<(&'static str, String)> = sim.findings().into_iter().filter(|f| Some(f.rule) != s.injected).map(|f| (f.rule.id(), f.msg)).collect();
    out.extend(sim.device_findings().into_iter().map(|f| (f.0, f.2)));
    let res: Vec<Res> = sim.ctl.res.iter().map(|r| r.1.clone()).collect();
    out.extend(judge(&s, &res));
    out
}

/// Whether a device is an SbDev of this module (helper for the foreign wrappers).
pub fn name_of<D: SbDev>(d: &D) -> &'static str {
    d.name()
}
