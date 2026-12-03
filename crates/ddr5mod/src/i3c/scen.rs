// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenarios of the sideband rules: one key per rule variant, each in a violating form (`neg`: a controller waveform with one changed
//! timing / byte, or a device defect) and its clean twin. Used by the Rust-level runner (`run`) and by the Carcilator host / device
//! modules (`ddr5mod-carc`), which build the same scenario from the key.

use super::ctl::{Op, Res};
use super::sim::{Sim, seq};
use super::tgt::{Tgt, TgtFault};
use super::{I3cRule, Ps, Timing};
use crate::pmic::{Pmic, PmicKind};
use crate::sb::{SbDev, ccc};
use crate::spd5118::Hub;
use crate::ts5111::Ts5111;

pub const HUB: u8 = 0x50;
pub const PMIC: u8 = 0x4F;
pub const TS: u8 = 0x17;
const MS: Ps = 1_000_000_000;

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
    /// a host rule the scenario violates on purpose (the error packet the device has to survive): its findings are expected
    pub injected: Option<I3cRule>,
}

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
        _ => panic!("sideband scenario `{key}` does not exist"),
    }
    s.timing = tm;
    s
}

/// Judge the result list of the scoreboard rules (the pin monitor judges the others).
pub fn judge(s: &Scen, res: &[Res]) -> Vec<(I3cRule, String)> {
    let bytes: Vec<u8> = res.iter().filter_map(|r| if let Res::Byte(b, _) = r { Some(*b) } else { None }).collect();
    let mut out = Vec::new();
    match s.judge {
        Judge::None => {}
        Judge::Discard => {
            // two PEC reads of two bytes + PEC: the data bytes must not change
            if bytes.len() >= 6 && bytes[0] != bytes[3] {
                out.push((I3cRule::D6, format!("register read {:#04x} before and {:#04x} after a write with a bad PEC", bytes[0], bytes[3])));
            } else if bytes.len() < 6 {
                out.push((I3cRule::D6, format!("only {} bytes read", bytes.len())));
            }
        }
        Judge::Status => {
            if bytes.len() >= 9 {
                let pec = |k: usize| bytes[3 * k] & 0x80 != 0;
                if !pec(0) {
                    out.push((I3cRule::D7, "GETSTATUS does not report the PEC error".to_string()));
                } else if !pec(1) {
                    out.push((I3cRule::D7, "GETSTATUS cleared the PEC error by itself".to_string()));
                }
                if pec(2) && pec(0) {
                    out.push((I3cRule::D7, "the PEC error survives the DEVCTRL global clear".to_string()));
                }
            } else {
                out.push((I3cRule::D7, format!("only {} bytes read", bytes.len())));
            }
        }
        Judge::TimedReset => match bytes.last() {
            Some(0) => {}
            v => out.push((I3cRule::D9, format!("MR18 reads {v:?} after the timed reset (want 0: I2C mode, PEC and parity disable cleared)"))),
        },
    }
    out
}

/// A device set of the scenario (Rust-level runner): the hub (with the scenario's defect and temperature), the PMIC and the TS5111.
pub fn add_devices(sim: &mut Sim, s: &Scen) {
    let mut hub = Hub::new(0);
    if let Some(t) = s.hub_temp {
        hub.set_temp_c(t);
    }
    let mut th = Tgt::new(hub);
    th.fault = s.fault;
    sim.add(th);
    let mut pm = Pmic::new(PmicKind::P5100, 7);
    pm.vin_stable(0);
    sim.add(Tgt::new(pm));
    let mut ts = Ts5111::new(false);
    ts.powered_at = 0;
    sim.add(Tgt::new(ts));
}

/// Run a scenario at Rust level: the pin monitor's findings and the host's judgment, as rule IDs.
pub fn run(key: &str, neg: bool) -> Vec<(I3cRule, String)> {
    let q = 1000;
    let s = build(key, neg, q);
    let mut sim = Sim::new(s.timing, q);
    add_devices(&mut sim, &s);
    sim.ops(s.ops.clone());
    sim.run(200 * MS);
    let mut out: Vec<(I3cRule, String)> = sim.findings().into_iter().filter(|f| Some(f.rule) != s.injected).map(|f| (f.rule, f.msg)).collect();
    if sim.contention > 0 && !out.iter().any(|f| f.0 == I3cRule::D3) {
        // the contention flag of the net is the same defect as the monitor's D3
    }
    let res: Vec<Res> = sim.ctl.res.iter().map(|r| r.1.clone()).collect();
    out.extend(judge(&s, &res));
    out
}

/// Whether a device is an SbDev of this module (helper for the foreign wrappers).
pub fn name_of<D: SbDev>(d: &D) -> &'static str {
    d.name()
}
