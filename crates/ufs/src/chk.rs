// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UFS link monitor: it watches every UPIU at the UniPro service boundary (both directions, with its arrival time) plus RST_n and the
//! supply ramps, keeps a scoreboard of what the device was told (flags, attributes, logical block contents, unit attention) and reports
//! rule violations (`rules.rs`). Host rules are those only the host can break (framing, query use, write path, reset timing); device rules
//! are what the target must answer. A host defect that makes the device answer in a defined way (a REJECT UPIU, a failed query) raises only
//! the host rule: the monitor then expects that answer. `negative(true)` marks UPIUs the host sends on purpose to see how the device answers:
//! the host rules are then not reported for them.

use crate::desc::*;
use crate::dev::{WLUNS, WLUN_BOOT, WLUN_DEVICE, WLUN_REPORT, WLUN_RPMB};
use crate::rpmb::{self, Frame};

#[path = "chk_rpmb.rs"]
mod chk_rpmb;
use crate::rules::Rule;
use crate::scsi::{self, op, sk};
use crate::upiu::{self, qf, qop, qr, tc, tmf, Upiu};
use periph::{Ps, Violation};
use std::collections::{BTreeMap, BTreeSet};

pub const PS_US: Ps = 1_000_000;
pub const PS_MS: Ps = 1_000_000_000;
/// The monitor's mark for UFS-DeepSleep (no attribute reports it, Table 7.10): the device answers nothing until a reset.
const DEEP: u8 = 0xfe;

/// A numeric limit of a rule; `name` identifies it for the mutation run, which can shift it by +1 / -1.
pub fn lim(name: &'static str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("UFS_MUTATE") {
            if let Some((n, d)) = s.split_once(':') {
                if n == name {
                    if let Ok(d) = d.parse::<i64>() {
                        mark();
                        return v + d;
                    }
                }
            }
        }
    }
    let _ = name;
    v
}

#[cfg(feature = "mutation")]
fn mark() {
    static MARKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !MARKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        if let Ok(p) = std::env::var("UFS_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }
}

/// `off:<rule id>` mutant: the report of that rule is dropped.
pub fn off(id: &str) -> bool {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("UFS_MUTATE") {
            if s.strip_prefix("off:") == Some(id) {
                mark();
                return true;
            }
        }
    }
    let _ = id;
    false
}

/// Limits "defined here" (the specification gives none) and the limits of Table 7.1 and Table 6.5.
pub const NOP_MAX_PS: i64 = 50 * PS_US as i64;
pub const INIT_MAX_PS: i64 = 5 * PS_MS as i64;
pub const RST_W_MIN: i64 = PS_US as i64;
pub const RST_F_MAX: i64 = 100_000;
pub const RST_H_MIN: i64 = PS_US as i64;
pub const VCC_MAX_PS: i64 = 35 * PS_MS as i64;
pub const VCCQ2_MAX_PS: i64 = 25 * PS_MS as i64;
pub const VCCQ_MAX_PS: i64 = 20 * PS_MS as i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rail {
    Vcc,
    Vccq,
    Vccq2,
}

#[derive(Clone, Debug)]
pub struct ChkCfg {
    pub rev: Rev,
    pub lus: Vec<LuCfg>,
    /// the device is configured for Advanced RPMB (12.4.1)
    pub rpmb_adv: bool,
}

impl Default for ChkCfg {
    fn default() -> ChkCfg {
        ChkCfg { rev: Rev::V40, lus: vec![LuCfg { enabled: true, blocks: 256 }, LuCfg { enabled: true, blocks: 64 }], rpmb_adv: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Power,
    Pulse,
    LuReset,
}

#[derive(Clone, Debug)]
struct Rtt {
    off: u32,
    cnt: u32,
    answered: bool,
}

#[derive(Clone, Debug)]
struct Req {
    u: Upiu,
    t: Ps,
    in_next: u32,
    data_in: Vec<u8>,
    rtts: Vec<Rtt>,
    sent: Vec<(u32, Vec<u8>)>,
    mismatch_sent: bool,
    /// a NOP OUT whose response time ran out before its NOP IN came (reported by `tick`, not again when the NOP IN arrives)
    late: bool,
}

#[derive(Default)]
pub struct Rep {
    pub viol: Vec<Violation<Rule>>,
}

impl Rep {
    pub fn flag(&mut self, t: Ps, r: Rule, msg: String) {
        if off(r.id()) {
            return;
        }
        self.viol.push(Violation { rule: r, t, msg });
    }
    /// The distinct rules reported, in catalogue order.
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub upius: u64,
    pub reads: u64,
    pub writes: u64,
    pub queries: u64,
    pub nops: u64,
    pub tms: u64,
    pub rtts: u64,
    pub rejects: u64,
    pub uas: u64,
    pub resets: u64,
    pub blocks_checked: u64,
    pub check_conditions: u64,
}

pub struct LinkChk {
    pub cfg: ChkCfg,
    pub rep: Rep,
    pub counts: Counts,
    pub neg: bool,
    reqs: Vec<Req>,
    ua: BTreeMap<u8, Why>,
    /// the reset state is not known (a pulse between tRSTF and tRSTW: the device may or may not detect it)
    ua_unknown: bool,
    glitch: bool,
    rst_fall: Option<Ps>,
    rst_rise: Option<Ps>,
    rst_low: bool,
    flags: BTreeMap<u8, bool>,
    attrs: BTreeMap<u8, u64>,
    written: BTreeSet<(u8, u8)>,
    reset_derived: BTreeSet<(u8, u8)>,
    store: BTreeMap<(u8, u64), Vec<u8>>,
    expect_reject: Vec<(Ps, Upiu)>,
    tm_pending: Vec<(Ps, u8)>,
    done: BTreeSet<(u8, u8, u8)>,
    init_set_at: Option<Ps>,
    rails: BTreeMap<Rail, Ps>,
    pub power_mode: u8,
    aborted: BTreeSet<(u8, u8, u8)>,
    rpmb: RpmbShadow,
    /// the ideal RPMB engine (round 2 rules), the time its purge started, whether the write protect flags may have changed by a reset, whether
    /// the monitor lost track of the device's RPMB state after a reported violation, the response a Normal mode request of type 0006h - 0009h requires
    ideal: rpmb::Rpmb,
    purge_t: Option<Ps>,
    purge_pend: Option<Ps>,
    swp_dirty: bool,
    desync: bool,
    want_ext: Option<(u16, Vec<Frame>)>,
}

/// What the monitor knows of the RPMB region from the messages that crossed the link.
#[derive(Default)]
struct RpmbShadow {
    key: Option<[u8; 32]>,
    counter: u32,
    data: Vec<[u8; 256]>,
    /// the request whose response the next SECURITY PROTOCOL IN must deliver: (request type, result, nonce, address, count)
    want: Option<(u16, u16, [u8; 16], u16, u16)>,
}

fn key(u: &Upiu) -> (u8, u8, u8) {
    (u.iid(), u.lun, u.tag)
}

impl LinkChk {
    pub fn new(cfg: ChkCfg) -> LinkChk {
        let caps: Vec<u64> = cfg.lus.iter().map(|l| if l.enabled { l.blocks } else { 0 }).collect();
        let mut c = LinkChk {
            cfg,
            rep: Rep::default(),
            counts: Counts::default(),
            neg: false,
            reqs: Vec::new(),
            ua: BTreeMap::new(),
            ua_unknown: false,
            glitch: false,
            rst_fall: None,
            rst_rise: None,
            rst_low: false,
            flags: BTreeMap::new(),
            attrs: BTreeMap::new(),
            written: BTreeSet::new(),
            reset_derived: BTreeSet::new(),
            store: BTreeMap::new(),
            expect_reject: Vec::new(),
            tm_pending: Vec::new(),
            done: BTreeSet::new(),
            init_set_at: None,
            rails: BTreeMap::new(),
            power_mode: pm::ACTIVE,
            aborted: BTreeSet::new(),
            rpmb: RpmbShadow { data: vec![[0u8; 256]; rpmb::BLOCKS as usize], ..RpmbShadow::default() },
            ideal: {
                let mut e = rpmb::Rpmb::new();
                e.set_lus(caps);
                // the monitor decides the purge phases itself (guard band), the engine must not
                e.d.purge_auth_allowed = true;
                e
            },
            purge_t: None,
            purge_pend: None,
            swp_dirty: false,
            desync: false,
            want_ext: None,
        };
        c.reset_shadow(true);
        c.arm_ua(Why::Power);
        c
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.rep.rules()
    }

    /// Deadlines of answers a device must give (defined here: 50 us): a REJECT UPIU for an invalid UPIU, a TASK MANAGEMENT RESPONSE.
    pub fn tick(&mut self, t: Ps) {
        if self.expect_reject.is_empty() && self.tm_pending.is_empty() && !self.reqs.iter().any(|r| r.u.code() == tc::NOP_OUT) {
            return;
        }
        let lim_ps = lim("answer_max", NOP_MAX_PS) as u64;
        // a NOP OUT that no NOP IN answered within the response time (UFS-T9; the late NOP IN is not reported a second time)
        let nop_max = lim("nop_max", NOP_MAX_PS) as u64;
        for r in self.reqs.iter_mut().filter(|r| r.u.code() == tc::NOP_OUT && !r.late) {
            if t > r.t + nop_max {
                r.late = true;
                self.rep.flag(t, Rule::NopResponse, format!("no NOP IN {} ps after the NOP OUT", t - r.t));
            }
        }
        if let Some((t0, _)) = self.expect_reject.first().cloned() {
            if t > t0 + lim_ps {
                self.expect_reject.remove(0);
                self.rep.flag(t, Rule::RejectInvalid, "no REJECT UPIU for an invalid UPIU".into());
            }
        }
        if let Some(&(t0, tag)) = self.tm_pending.first() {
            if t > t0 + lim_ps {
                self.tm_pending.remove(0);
                self.reqs.retain(|r| !(r.u.code() == tc::TM_REQ && r.u.tag == tag));
                self.rep.flag(t, Rule::TmFunction, "no TASK MANAGEMENT RESPONSE".into());
            }
        }
    }

    pub fn negative(&mut self, on: bool) {
        self.neg = on;
    }

    fn host_flag(&mut self, t: Ps, r: Rule, msg: String) {
        if !self.neg {
            self.rep.flag(t, r, msg);
        }
    }

    fn arm_ua(&mut self, why: Why) {
        for i in 0..MAX_LU as u8 {
            self.ua.insert(i, why);
        }
        for w in WLUNS {
            self.ua.insert(w, why);
        }
        self.ua_unknown = false;
        self.glitch = false;
    }

    fn reset_shadow(&mut self, power: bool) {
        for f in FLAGS {
            let keep = matches!(f.acc, FAcc::WriteOnce | FAcc::SetOnlyPersistent) && !power;
            if !keep {
                self.flags.insert(f.idn, f.default);
                self.written.remove(&(0, f.idn));
                self.reset_derived.insert((0, f.idn));
            }
        }
        for a in ATTRS {
            let keep = matches!(a.acc, AAcc::Persistent | AAcc::WriteOnce) && !power && self.attrs.contains_key(&a.idn);
            if !keep && a.acc != AAcc::ReadOnly && a.acc != AAcc::WriteOnly {
                let d = if a.idn == ATTR_REF_CLK && self.cfg.rev == Rev::V31 { 1 } else { a.default };
                self.attrs.insert(a.idn, d);
                self.written.remove(&(1, a.idn));
                self.reset_derived.insert((1, a.idn));
            }
        }
        self.power_mode = pm::ACTIVE;
        self.init_set_at = None;
        self.rpmb_reset();
    }

    fn reset_event(&mut self, why: Why) {
        self.counts.resets += 1;
        self.reqs.clear();
        self.aborted.clear();
        self.reset_shadow(why == Why::Power);
        self.arm_ua(why);
    }

    // ---------------------------------------------------------------------------------------------------------------- pins
    /// RST_n level change (7.1.2, Table 7.1).
    pub fn rst(&mut self, t: Ps, level: bool) {
        if !level && !self.rst_low {
            self.rst_low = true;
            if let Some(r) = self.rst_rise {
                if ((t - r) as i64) < lim("rst_h_min", RST_H_MIN) {
                    self.rep.flag(t, Rule::RstHigh, format!("RST_n high for {} ps before the next pulse", t - r));
                }
            }
            self.rst_fall = Some(t);
        } else if level && self.rst_low {
            self.rst_low = false;
            self.rst_rise = Some(t);
            let w = (t - self.rst_fall.unwrap_or(t)) as i64;
            if w >= lim("rst_w_min", RST_W_MIN) {
                self.reset_event(Why::Pulse);
            } else if w > lim("rst_f_max", RST_F_MAX) {
                // between tRSTF and tRSTW the specification leaves detection open (defined here: neither required nor forbidden)
                self.rep.flag(t, Rule::RstWidth, format!("RST_n low for {w} ps, less than tRSTW"));
                self.ua_unknown = true;
            } else {
                self.glitch = true;
            }
        }
    }

    /// A supply rail: `t0` the 300 mV crossing, `t1` the minimum operating value (Table 6.5 note 2).
    pub fn rail(&mut self, t: Ps, rail: Rail, crossed_300mv: bool) {
        if crossed_300mv {
            self.rails.insert(rail, t);
            return;
        }
        let Some(t0) = self.rails.remove(&rail) else { return };
        let (r, max) = match rail {
            Rail::Vcc => (Rule::VccRamp, lim("vcc_ramp", VCC_MAX_PS)),
            Rail::Vccq2 => (Rule::Vccq2Ramp, lim("vccq2_ramp", VCCQ2_MAX_PS)),
            Rail::Vccq => (Rule::VccqRamp, lim("vccq_ramp", VCCQ_MAX_PS)),
        };
        if ((t - t0) as i64) > max {
            self.rep.flag(t, r, format!("{rail:?} took {} ps to reach its minimum", t - t0));
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- UPIUs
    fn reserved_ok(u: &Upiu, from_target: bool) -> bool {
        let tsf_zero = |from: usize| u.tsf[from..].iter().all(|&b| b == 0);
        match (u.code(), from_target) {
            (tc::NOP_OUT, false) => u.flags == 0 && u.lun == 0 && u.b4 == 0 && u.b5 == 0 && u.b6 == 0 && u.b7 == 0 && u.dev_info == 0 && tsf_zero(0),
            (tc::NOP_IN, true) => u.flags == 0 && u.lun == 0 && u.b4 == 0 && u.b5 == 0 && u.b7 == 0 && u.dev_info == 0 && tsf_zero(0),
            (tc::COMMAND, false) => u.flags & 0x98 == 0 && u.b5 == 0 && u.b6 == 0 && u.b7 & 0x0f == 0 && u.dev_info == 0,
            (tc::RESPONSE, true) => u.flags & 0x8f == 0 && u.b5 & 0x0f == 0 && tsf_zero(4),
            (tc::DATA_OUT, false) => u.flags & 0xf7 == 0 && u.b4 & 0x0f == 0 && u.b5 == 0 && u.b6 == 0 && u.b7 & 0x0f == 0 && u.dev_info == 0 && tsf_zero(8),
            (tc::DATA_IN, true) | (tc::RTT, true) => u.flags & 0xf7 == 0 && u.b4 & 0x0f == 0 && u.b5 & 0x0f == 0 && u.b6 == 0 && u.b7 == 0 && u.dev_info == 0 && u.tsf[8] & 0xfe == 0,
            (tc::TM_REQ, false) => {
                // Table 10.29: of each Input Parameter only the LSB is defined (bytes 12 - 14, 16 - 18, 20 - 22 and 24 - 31 are Reserved)
                u.flags == 0 && u.b4 & 0x0f == 0 && u.b6 == 0 && u.b7 & 0x0f == 0 && u.dev_info == 0 && u.tsf[0..3].iter().chain(&u.tsf[4..7]).chain(&u.tsf[8..11]).all(|&b| b == 0) && tsf_zero(12)
            }
            (tc::TM_RESP, true) => {
                // Table 10.31: Output Parameter 1 = the service response in its LSB (bytes 12 - 14 Reserved), Output Parameter 2 Reserved
                u.flags == 0 && u.b4 & 0x0f == 0 && u.b5 & 0x0f == 0 && u.b7 == 0 && u.dev_info == 0 && u.tsf[0..3].iter().all(|&b| b == 0) && tsf_zero(4)
            }
            (tc::QUERY_REQ, false) => u.flags == 0 && u.lun == 0 && u.b4 == 0 && u.b6 == 0 && u.b7 == 0 && u.dev_info == 0 && tsf_zero(12),
            (tc::QUERY_RESP, true) => u.flags == 0 && u.lun == 0 && u.b4 == 0 && u.b7 == 0 && tsf_zero(12),
            _ => true,
        }
    }

    /// One UPIU crossing the boundary; `to_dev` = from the host, `t` = the time its last word arrived.
    pub fn upiu(&mut self, t: Ps, to_dev: bool, bytes: &[u8]) {
        self.counts.upius += 1;
        let Some(u) = Upiu::parse(bytes) else { return };
        if to_dev {
            if !u.is_defined() || u.from_target() {
                self.host_flag(t, Rule::TxnCodeDefined, format!("transaction type {:02x} from the host", u.b0));
                self.expect_reject.push((t, u.clone()));
                return;
            }
        } else if !u.is_defined() || !u.from_target() {
            self.rep.flag(t, Rule::TxnCodeDefined, format!("transaction type {:02x} from the device", u.b0));
            return;
        }
        if u.hd() || u.dd() {
            if to_dev {
                self.host_flag(t, Rule::HdDdZero, "HD / DD set".into());
                self.expect_reject.push((t, u.clone()));
                return;
            }
            self.rep.flag(t, Rule::HdDdZero, "HD / DD set".into());
        }
        if !u.len_ok(bytes.len()) {
            if to_dev {
                self.host_flag(t, Rule::UpiuSize, format!("{} bytes with EHS {} DSL {}", bytes.len(), u.ehs_len, u.dsl));
            } else {
                self.rep.flag(t, Rule::UpiuSize, format!("{} bytes with EHS {} DSL {}", bytes.len(), u.ehs_len, u.dsl));
            }
        }
        // UFS 4.0 allows Extra Header Segments (0 to 3, COMMAND and RESPONSE only); the UFS 3.1 text sets Total EHS Length to 0 everywhere
        let ehs_max = if self.cfg.rev == Rev::V31 { 0 } else { lim("ehs_max", 3) };
        if i64::from(u.ehs_len) > ehs_max || (u.ehs_len > 0 && !matches!(u.code(), tc::COMMAND | tc::RESPONSE)) {
            if to_dev { self.host_flag(t, Rule::EhsRules, format!("Total EHS Length {}", u.ehs_len)) } else { self.rep.flag(t, Rule::EhsRules, format!("Total EHS Length {}", u.ehs_len)) }
        }
        if !Self::reserved_ok(&u, !to_dev) || (self.cfg.rev == Rev::V31 && ((to_dev && u.code() == tc::COMMAND && u.b7 != 0) || (!to_dev && u.code() == tc::RESPONSE && u.b5 & 0xf0 != 0) || (!to_dev && matches!(u.code(), tc::DATA_IN | tc::RTT) && u.tsf[8..].iter().any(|&b| b != 0)))) {
            if to_dev { self.host_flag(t, Rule::ReservedZero, "reserved field set".into()) } else { self.rep.flag(t, Rule::ReservedZero, "reserved field set".into()) }
        }
        if to_dev { self.host_upiu(t, u) } else { self.dev_upiu(t, u) }
    }

    fn unique(&mut self, t: Ps, u: &Upiu) {
        if self.reqs.iter().any(|r| key(&r.u) == key(u) && !(r.u.code() == tc::QUERY_REQ) == !(u.code() == tc::QUERY_REQ)) {
            self.host_flag(t, Rule::TaskTagUnique, format!("tag {} lun {:02x} already outstanding", u.tag, u.lun));
        }
    }

    fn push(&mut self, t: Ps, u: Upiu) {
        self.done.remove(&key(&u));
        // a new request may reuse the tag of an aborted task (the task tag space is 8 bits wide per initiator and logical unit)
        self.aborted.remove(&key(&u));
        self.reqs.push(Req { u, t, in_next: 0, data_in: Vec::new(), rtts: Vec::new(), sent: Vec::new(), mismatch_sent: false, late: false });
    }

    fn host_upiu(&mut self, t: Ps, u: Upiu) {
        match u.code() {
            tc::NOP_OUT => {
                self.counts.nops += 1;
                if self.reqs.iter().any(|r| matches!(r.u.code(), tc::QUERY_REQ | tc::NOP_OUT)) {
                    self.host_flag(t, Rule::QueryOne, "NOP OUT while a query or NOP OUT is pending".into());
                }
                self.unique(t, &u);
                self.push(t, u);
            }
            tc::QUERY_REQ => {
                self.counts.queries += 1;
                let f = u.q_func();
                if !(f == qf::READ || f == qf::WRITE || (0x40..=0x7f).contains(&f) || f >= 0xc0) {
                    self.host_flag(t, Rule::QueryFunction, format!("query function {f:02x}"));
                }
                let o = u.q_op();
                let is_read = matches!(o, qop::READ_DESC | qop::READ_ATTR | qop::READ_FLAG);
                let is_write = matches!(o, qop::WRITE_DESC | qop::WRITE_ATTR | qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG);
                if (o > qop::TOGGLE_FLAG && o < 0xf0) || (f == qf::READ && is_write) || (f == qf::WRITE && is_read) {
                    self.host_flag(t, Rule::QueryOpcode, format!("query opcode {o:02x} with function {f:02x}"));
                }
                if self.reqs.iter().any(|r| matches!(r.u.code(), tc::QUERY_REQ | tc::NOP_OUT)) {
                    self.host_flag(t, Rule::QueryOne, "QUERY REQUEST while a query or NOP OUT is pending".into());
                }
                self.unique(t, &u);
                self.push(t, u);
            }
            tc::COMMAND => self.host_command(t, u),
            tc::DATA_OUT => self.host_data_out(t, &u),
            tc::TM_REQ => {
                self.counts.tms += 1;
                self.tm_pending.push((t, u.tag));
                if !tmf::ALL.contains(&u.tm_func()) {
                    self.host_flag(t, Rule::TmFunction, format!("task management function {:02x}", u.tm_func()));
                }
                if u.tm_p(0) & 0xff != u32::from(u.lun) || u.tm_p(2) & 0xff != u32::from(u.iid() | u.ext_iid() << 4) {
                    self.host_flag(t, Rule::TmParams, "Input Parameter 1 / 3 differ from the LUN / IID".into());
                }
                self.unique(t, &u);
                self.push(t, u);
            }
            _ => {}
        }
    }

    fn host_command(&mut self, t: Ps, u: Upiu) {
        let cdb = u.cdb();
        let opc = cdb[0];
        if u.flag_r() && u.flag_w() {
            self.host_flag(t, Rule::RwFlags, "R and W set".into());
        }
        if u.dsl != 0 {
            self.host_flag(t, Rule::CmdDslZero, format!("DSL {}", u.dsl));
        }
        if u.attr() == 3 {
            self.host_flag(t, Rule::TaskAttr, "ACA".into());
        }
        if u.cmd_set_type() != 0 && !(8..=15).contains(&u.cmd_set_type()) {
            self.host_flag(t, Rule::CmdSetType, format!("command set type {}", u.cmd_set_type()));
        }
        if let Some((_, mut n)) = scsi::rw_params(&cdb).filter(|_| scsi::is_read(opc) || scsi::is_write(opc)) {
            if matches!(opc, op::READ6 | op::WRITE6) && cdb[4] == 0 {
                n = 256;
            }
            if u.flag_r() != u.flag_w() && u.edtl() != n * BLOCK {
                self.host_flag(t, Rule::EdtlBlocks, format!("EDTL {} for {} blocks", u.edtl(), n));
            }
            if n > 0 && ((scsi::is_read(opc) && !u.flag_r()) || (scsi::is_write(opc) && !u.flag_w())) {
                self.host_flag(t, Rule::DirectionFlag, "data flag missing".into());
            }
        }
        if matches!(self.power_mode, pm::SLEEP | pm::POWERDOWN) && !(u.lun == WLUN_DEVICE && matches!(opc, op::START_STOP_UNIT | op::REQUEST_SENSE)) {
            self.host_flag(t, Rule::NoCmdInSleep, format!("opcode {opc:02x} to LUN {:02x} in power mode {:02x}", u.lun, self.power_mode));
        }
        self.unique(t, &u);
        self.push(t, u);
    }

    fn host_data_out(&mut self, t: Ps, u: &Upiu) {
        let Some(i) = self.reqs.iter().position(|r| r.u.code() == tc::COMMAND && r.u.tag == u.tag && r.u.lun == u.lun && r.u.iid() == u.iid()) else {
            if !self.done.contains(&(0, u.lun, u.tag)) {
                self.host_flag(t, Rule::RttBeforeData, "DATA OUT for no command".into());
            }
            return;
        };
        let (off, cnt) = (u.buf_offset(), u.xfer_count());
        if cnt != u32::from(u.dsl) || u64::from(off) + u64::from(cnt) > u64::from(self.reqs[i].u.edtl()) {
            self.host_flag(t, Rule::DataOutShape, format!("offset {off} count {cnt} DSL {}", u.dsl));
        }
        let r = &mut self.reqs[i];
        if let Some(p) = r.rtts.iter().position(|x| !x.answered && x.off == off && x.cnt == cnt && cnt == u32::from(u.dsl)) {
            r.rtts[p].answered = true;
        } else if r.rtts.iter().any(|x| x.answered && x.off == off && x.cnt == cnt) {
            // a second DATA OUT UPIU for a READY TO TRANSFER UPIU that was answered already
            if !self.neg {
                self.rep.flag(t, Rule::RttBeforeData, "a second DATA OUT UPIU for one READY TO TRANSFER UPIU".into());
            }
            return;
        } else if let Some(p) = r.rtts.iter().position(|x| !x.answered) {
            r.rtts[p].answered = true;
            r.mismatch_sent = true;
            if !self.neg {
                self.rep.flag(t, Rule::DataOutShape, format!("DATA OUT offset {off} count {cnt} does not match the READY TO TRANSFER UPIU"));
            }
        } else {
            r.mismatch_sent = true;
            if !self.neg {
                self.rep.flag(t, Rule::RttBeforeData, "DATA OUT without an unanswered READY TO TRANSFER".into());
            }
        }
        let n = (cnt as usize).min(u.data.len());
        self.reqs[i].sent.push((off, u.data[..n].to_vec()));
    }

    // ---------------------------------------------------------------------------------------------------------------- device UPIUs
    fn dev_upiu(&mut self, t: Ps, u: Upiu) {
        if matches!(u.code(), tc::NOP_IN | tc::RESPONSE | tc::TM_RESP) {
            let r = u.b6;
            if !(r == 0 || r == 1 || r >= 0x80) {
                self.rep.flag(t, Rule::UtpResponseValue, format!("Response {r:02x}"));
            }
        }
        if u.code() == tc::REJECT {
            return self.dev_reject(t, &u);
        }
        if self.aborted.contains(&key(&u)) && matches!(u.code(), tc::RTT | tc::RESPONSE) {
            self.rep.flag(t, Rule::TmAbortWrite, format!("UPIU {:02x} for an aborted task", u.code()));
            return;
        }
        let want = match u.code() {
            tc::NOP_IN => tc::NOP_OUT,
            tc::QUERY_RESP => tc::QUERY_REQ,
            tc::TM_RESP => tc::TM_REQ,
            _ => tc::COMMAND,
        };
        let Some(i) = self.reqs.iter().position(|r| r.u.code() == want && r.u.tag == u.tag && (matches!(want, tc::NOP_OUT | tc::QUERY_REQ) || r.u.lun == u.lun)) else {
            self.rep.flag(t, Rule::RespMatchesReq, format!("UPIU {:02x} tag {} lun {:02x} matches no request", u.code(), u.tag, u.lun));
            return;
        };
        if matches!(u.code(), tc::DATA_IN | tc::RTT | tc::RESPONSE | tc::TM_RESP) && u.iid() != self.reqs[i].u.iid() {
            self.rep.flag(t, Rule::RespMatchesReq, "IID differs from the request".into());
        }
        match u.code() {
            tc::NOP_IN => {
                let r = self.reqs.remove(i);
                if u.dsl != 0 || (((t - r.t) as i64) > lim("nop_max", NOP_MAX_PS) && !r.late) {
                    self.rep.flag(t, Rule::NopResponse, format!("NOP IN after {} ps, DSL {}", t - r.t, u.dsl));
                }
            }
            tc::QUERY_RESP => {
                let r = self.reqs.remove(i);
                self.query_resp(t, &r, &u);
            }
            tc::TM_RESP => {
                let r = self.reqs.remove(i);
                self.tm_pending.retain(|x| x.1 != r.u.tag);
                self.tm_resp(t, &r, &u);
            }
            tc::DATA_IN => self.dev_data_in(t, i, &u),
            tc::RTT => self.dev_rtt(t, i, &u),
            _ => {
                let r = self.reqs.remove(i);
                self.done.insert(key(&r.u));
                self.dev_response(t, r, &u);
            }
        }
    }

    fn dev_reject(&mut self, t: Ps, u: &Upiu) {
        self.counts.rejects += 1;
        let bad = if self.expect_reject.is_empty() { None } else { Some(self.expect_reject.remove(0).1) };
        let ok_fmt = u.flags == 0 && u.b6 == upiu::RESP_FAILURE && u.dsl == 0 && u.tsf[0] == 0x01 && u.tsf[1..].iter().all(|&b| b == 0);
        let echo = bad.as_ref().is_none_or(|b| b.lun == u.lun && b.tag == u.tag && b.iid() == u.iid());
        if !ok_fmt || !echo {
            self.rep.flag(t, Rule::RejectFormat, format!("REJECT UPIU flags {:02x} response {:02x} status {:02x}", u.flags, u.b6, u.tsf[0]));
        }
        if bad.is_none() {
            self.rep.flag(t, Rule::RejectInvalid, "REJECT UPIU for a valid UPIU".into());
        }
    }

    fn dev_data_in(&mut self, t: Ps, i: usize, u: &Upiu) {
        let (off, cnt) = (u.buf_offset(), u.xfer_count());
        let r = &mut self.reqs[i];
        let edtl = r.u.edtl();
        let cdb = r.u.cdb();
        if !r.u.flag_r() {
            self.rep.flag(t, Rule::RespMatchesReq, "DATA IN for a command without Flags.R".into());
            return;
        }
        if cnt != u32::from(u.dsl) || off != r.in_next || u64::from(off) + u64::from(cnt) > u64::from(edtl) {
            self.rep.flag(t, Rule::DataInShape, format!("offset {off} (expected {}) count {cnt} DSL {} EDTL {edtl}", r.in_next, u.dsl));
        }
        let max_in = self.attrs.get(&ATTR_MAX_DATA_IN).copied().unwrap_or(u64::from(BUF_UNITS)) * 512;
        if scsi::is_read(cdb[0]) && cnt % BLOCK != 0 {
            self.rep.flag(t, Rule::DataInBlocks, format!("count {cnt}"));
        }
        if u64::from(cnt) > max_in {
            self.rep.flag(t, Rule::DataInMax, format!("count {cnt} above {max_in}"));
        }
        let n = (u.dsl as usize).min(u.data.len());
        let r = &mut self.reqs[i];
        r.data_in.extend_from_slice(&u.data[..n]);
        r.in_next = off + cnt;
        if scsi::is_read(cdb[0]) {
            let (lba, _) = scsi::rw_params(&cdb).unwrap_or((0, 0));
            let lun = r.u.lun;
            let mut b = 0usize;
            let mut bad = false;
            while b + BLOCK as usize <= n && off % BLOCK == 0 {
                let blk = lba + u64::from(off / BLOCK) + (b / BLOCK as usize) as u64;
                if let Some(d) = self.store.get(&(lun, blk)) {
                    self.counts.blocks_checked += 1;
                    if d[..] != u.data[b..b + BLOCK as usize] {
                        bad = true;
                    }
                }
                b += BLOCK as usize;
            }
            if bad {
                self.rep.flag(t, Rule::ReadData, format!("READ data differs from the last write (LUN {lun}, LBA {lba})"));
            }
        }
    }

    fn dev_rtt(&mut self, t: Ps, i: usize, u: &Upiu) {
        self.counts.rtts += 1;
        let (off, cnt) = (u.buf_offset(), u.xfer_count());
        let edtl = self.reqs[i].u.edtl();
        let cdb = self.reqs[i].u.cdb();
        if !self.reqs[i].u.flag_w() {
            self.rep.flag(t, Rule::RespMatchesReq, "READY TO TRANSFER for a command without Flags.W".into());
            return;
        }
        let blocks_ok = !scsi::is_write(cdb[0]) || (off % BLOCK == 0 && cnt % BLOCK == 0);
        if !blocks_ok || cnt == 0 || off % 4 != 0 || u64::from(off) + u64::from(cnt) > u64::from(edtl) {
            self.rep.flag(t, Rule::RttShape, format!("offset {off} count {cnt} EDTL {edtl}"));
        }
        let max_out = self.attrs.get(&ATTR_MAX_DATA_OUT).copied().unwrap_or(u64::from(BUF_UNITS)) * 512;
        if u64::from(cnt) > max_out {
            self.rep.flag(t, Rule::RttMax, format!("count {cnt} above {max_out}"));
        }
        self.reqs[i].rtts.push(Rtt { off, cnt, answered: false });
        let outstanding: i64 = self.reqs.iter().map(|r| r.rtts.iter().filter(|x| !x.answered).count() as i64).sum();
        let max_rtt = self.attrs.get(&ATTR_MAX_NUM_RTT).copied().unwrap_or(2) as i64;
        if outstanding > lim("max_rtt", max_rtt) {
            self.rep.flag(t, Rule::RttOutstanding, format!("{outstanding} outstanding READY TO TRANSFER UPIUs, bMaxNumOfRTT {max_rtt}"));
        }
    }

    fn lun_known(&self, lun: u8) -> bool {
        WLUNS.contains(&lun) || self.cfg.lus.get(lun as usize).is_some_and(|l| l.enabled)
    }

    fn dev_response(&mut self, t: Ps, r: Req, u: &Upiu) {
        let status = u.status();
        // D rules
        if (u.flag_o() && u.flag_u()) || (u.residual() != 0 && !u.flag_o() && !u.flag_u()) {
            self.rep.flag(t, Rule::ResidualFlags, format!("O {} U {} residual {}", u.flag_o(), u.flag_u(), u.residual()));
        }
        if r.u.cmd_set_type() != 0 {
            if u.dsl != 0 {
                self.rep.flag(t, Rule::CmdSetType, "data segment in the answer to an incorrect Command Set Type".into());
            }
            return;
        }
        if ![upiu::ST_GOOD, upiu::ST_CHECK, upiu::ST_BUSY, upiu::ST_RESERVATION_CONFLICT, upiu::ST_TASK_SET_FULL].contains(&status) {
            self.rep.flag(t, Rule::StatusValue, format!("status {status:02x}"));
            return;
        }
        if u.dev_info & 0xfe != 0 {
            self.rep.flag(t, Rule::DevInfoReserved, format!("Device Information {:02x}", u.dev_info));
        }
        let sense = u.sense();
        let sense_ok = match (status, sense) {
            (upiu::ST_CHECK, Some((l, s))) if i64::from(l) == lim("sense_len", 18) => i64::from(u.dsl) == lim("sense_len", 18) + 2 && s.len() == 18 && s[0] == 0x70,
            (upiu::ST_CHECK, _) => false,
            (upiu::ST_GOOD, None) => true,
            (upiu::ST_GOOD, Some(_)) => false,
            _ => true,
        };
        if !sense_ok {
            self.rep.flag(t, Rule::SenseFormat, format!("status {status:02x} DSL {}", u.dsl));
        }
        let key_ = sense.and_then(|(_, s)| s.get(2).map(|k| k & 0x0f));
        let is_cc = status == upiu::ST_CHECK;
        if is_cc {
            self.counts.check_conditions += 1;
        }
        // W rules
        if r.rtts.iter().any(|x| !x.answered) {
            self.rep.flag(t, Rule::RespAfterData, "RESPONSE with an unanswered READY TO TRANSFER".into());
            // the write is incomplete: what the logical blocks hold is not known any more
            if let Some((lba, n)) = scsi::rw_params(&r.u.cdb()) {
                for b in 0..u64::from(n.max(1)) {
                    self.store.remove(&(r.u.lun, lba + b));
                }
            }
            return;
        }
        if u.flag_d() != r.mismatch_sent || (r.mismatch_sent && !(is_cc && key_ == Some(sk::ABORTED_COMMAND))) {
            self.rep.flag(t, Rule::DataOutMismatch, format!("Flags.D {} for mismatch {}, status {status:02x}", u.flag_d(), r.mismatch_sent));
            return;
        }
        if r.mismatch_sent {
            return;
        }
        // residual (D9)
        if r.u.flag_r() || r.u.flag_w() {
            let moved = if r.u.flag_r() { r.data_in.len() as u64 } else { r.sent.iter().map(|s| s.1.len() as u64).sum() };
            let edtl = u64::from(r.u.edtl());
            if status == upiu::ST_GOOD {
                let ok = if u.flag_u() { moved + u64::from(u.residual()) == edtl } else { moved == edtl };
                if !ok {
                    self.rep.flag(t, Rule::ResidualMatch, format!("moved {moved} residual {} EDTL {edtl}", u.residual()));
                }
            }
        }
        self.scsi_checks(t, &r, u, key_);
    }

    /// The SCSI level expectations for a finished command: unit attention, ranges, well known logical units, data formats.
    fn scsi_checks(&mut self, t: Ps, r: &Req, u: &Upiu, key_: Option<u8>) {
        let cdb = r.u.cdb();
        let opc = cdb[0];
        let lun = r.u.lun;
        let status = u.status();
        let is_cc = status == upiu::ST_CHECK;
        if !self.lun_known(lun) {
            return;
        }
        // unit attention (10.8.9)
        let pending = self.ua.get(&lun).copied();
        let exempt = matches!(opc, op::INQUIRY | op::REPORT_LUNS);
        if pending.is_some() && !self.ua_unknown {
            if exempt {
                if is_cc {
                    self.rep.flag(t, Rule::UacExempt, format!("opcode {opc:02x} failed with a pending unit attention"));
                }
            } else if opc == op::REQUEST_SENSE {
                self.counts.uas += 1;
                let k = r.data_in.get(2).map(|k| k & 0x0f);
                if is_cc || k != Some(sk::UNIT_ATTENTION) {
                    self.rep.flag(t, Rule::UnitAttention, "REQUEST SENSE did not return the unit attention".into());
                }
                self.ua.remove(&lun);
                return;
            } else {
                if is_cc && key_.is_none() {
                    // CHECK CONDITION without sense data: reported as SenseFormat, the unit attention state is not known
                } else if !(is_cc && key_ == Some(sk::UNIT_ATTENTION)) {
                    let why = if pending == Some(Why::Pulse) { Rule::RstDetect } else { Rule::UnitAttention };
                    self.rep.flag(t, why, format!("opcode {opc:02x} to LUN {lun:02x} answered status {status:02x} with a unit attention pending"));
                } else {
                    self.counts.uas += 1;
                }
                self.ua.remove(&lun);
                return;
            }
        } else if is_cc && key_ == Some(sk::UNIT_ATTENTION) && !self.ua_unknown {
            let why = if self.glitch { Rule::RstFilter } else { Rule::UnitAttention };
            self.rep.flag(t, why, "UNIT ATTENTION without a reset".into());
            self.glitch = false;
            return;
        }
        if self.ua_unknown && is_cc && key_ == Some(sk::UNIT_ATTENTION) {
            self.ua.remove(&lun);
            return;
        }
        self.ua_unknown = false;
        // well known logical units (Table 10.64)
        if let Some(allowed) = Self::wlun_allowed(lun) {
            if !allowed.contains(&opc) {
                if !(is_cc && key_ == Some(sk::ILLEGAL_REQUEST)) {
                    self.rep.flag(t, Rule::WlunCommands, format!("opcode {opc:02x} to W-LUN {lun:02x} answered status {status:02x}"));
                }
                return;
            }
        }
        if !scsi::is_known(opc) && !is_cc_ir(is_cc, key_) {
            self.rep.flag(t, Rule::SenseKey, format!("unsupported opcode {opc:02x} answered status {status:02x}"));
            return;
        }
        match opc {
            op::READ6 | op::READ10 | op::READ16 | op::WRITE6 | op::WRITE10 | op::WRITE16 => {
                let Some((lba, mut n)) = scsi::rw_params(&cdb) else { return };
                if matches!(opc, op::READ6 | op::WRITE6) && cdb[4] == 0 {
                    n = 256;
                }
                let Some(cap) = self.cfg.lus.get(lun as usize).map(|l| l.blocks) else { return };
                let group = if matches!(opc, op::READ10 | op::WRITE10) { cdb[6] & 0x1f } else { 0 };
                if group >= 0x10 {
                    if !is_cc_ir(is_cc, key_) {
                        self.rep.flag(t, Rule::GroupNumber, format!("GROUP NUMBER {group:02x} accepted"));
                    }
                } else {
                    let outside = lba + u64::from(n) > cap;
                    if outside != is_cc_ir(is_cc, key_) {
                        self.rep.flag(t, Rule::LbaRange, format!("LBA {lba} blocks {n} of {cap}: status {status:02x}"));
                    }
                    if scsi::is_write(opc) && !outside && n > 0 {
                        let want = self.ideal.write_protected(lun as usize, lba, u64::from(n));
                        if want != (is_cc && key_ == Some(sk::DATA_PROTECT)) {
                            self.rep.flag(t, Rule::RpmbSwpEnforce, format!("write of {n} blocks at LBA {lba} of LU {lun}: Secure Write Protect says {want}, status {status:02x}"));
                        }
                    }
                }
                if status == upiu::ST_GOOD && scsi::is_write(opc) {
                    self.counts.writes += 1;
                    let mut buf = vec![0u8; r.u.edtl() as usize];
                    for (o, d) in &r.sent {
                        let o = *o as usize;
                        if o + d.len() <= buf.len() {
                            buf[o..o + d.len()].copy_from_slice(d);
                        }
                    }
                    for b in 0..n as usize {
                        if (b + 1) * BLOCK as usize <= buf.len() {
                            self.store.insert((lun, lba + b as u64), buf[b * BLOCK as usize..(b + 1) * BLOCK as usize].to_vec());
                        }
                    }
                } else if status == upiu::ST_GOOD {
                    self.counts.reads += 1;
                }
            }
            op::INQUIRY if status == upiu::ST_GOOD => {
                let d = &r.data_in;
                let want = (lim("inq_len", 36) as usize).min(u16::from(cdb[3]) as usize * 256 + usize::from(cdb[4]));
                let wl = WLUNS.contains(&lun);
                let ok = d.len() == want && (want < 8 || (d[0] == if wl { 0x1e } else { 0x00 } && d[2] == 0x06 && d[3] & 0x0f == 2 && d[4] == 31 && d[7] & 2 != 0)) && cdb[1] & 1 == 0;
                if cdb[1] & 1 == 0 && !ok {
                    self.rep.flag(t, Rule::InquiryData, format!("INQUIRY data {} bytes, expected {want}", d.len()));
                }
            }
            op::READ_CAPACITY10 if status == upiu::ST_GOOD => {
                let d = &r.data_in;
                let cap = self.cfg.lus.get(lun as usize).map(|l| l.blocks).unwrap_or(0);
                let ok = d.len() == 8 && {
                    let last = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
                    let bl = u32::from_be_bytes([d[4], d[5], d[6], d[7]]);
                    u64::from(last) + 1 == cap && bl >= 4096 && bl.is_power_of_two() && bl == BLOCK
                };
                if !ok {
                    self.rep.flag(t, Rule::CapacityData, format!("READ CAPACITY (10) data {:02x?}", d));
                }
            }
            op::REPORT_LUNS if status == upiu::ST_GOOD => {
                let d = &r.data_in;
                let sel = cdb[2];
                if sel > 2 {
                    if !is_cc_ir(is_cc, key_) {
                        self.rep.flag(t, Rule::ReportLuns, format!("REPORT LUNS with the reserved SELECT REPORT {sel:02x} accepted"));
                    }
                    return;
                }
                let mut want: Vec<[u8; 8]> = if sel == 1 { Vec::new() } else { self.cfg.lus.iter().enumerate().filter(|(_, l)| l.enabled).map(|(i, _)| [0, i as u8, 0, 0, 0, 0, 0, 0]).collect() };
                if sel != 0 {
                    want.extend(WLUNS.iter().map(|w| [0xc1, w & 0x7f, 0, 0, 0, 0, 0, 0]));
                }
                let alloc = u32::from_be_bytes([cdb[6], cdb[7], cdb[8], cdb[9]]) as usize;
                let mut exp = ((want.len() * 8) as u32).to_be_bytes().to_vec();
                exp.extend_from_slice(&[0; 4]);
                for e in &want {
                    exp.extend_from_slice(e);
                }
                exp.truncate(alloc);
                if *d != exp {
                    self.rep.flag(t, Rule::ReportLuns, format!("REPORT LUNS data {} bytes, expected {}", d.len(), exp.len()));
                }
            }
            op::SECURITY_OUT | op::SECURITY_IN if lun == WLUN_RPMB => {
                if self.rpmb_mode(t, r, is_cc, key_) && status == upiu::ST_GOOD {
                    if self.cfg.rpmb_adv {
                        self.rpmb_adv(t, r, u);
                    } else if opc == op::SECURITY_OUT {
                        self.rpmb_request(t, r);
                    } else {
                        self.rpmb_response(t, r);
                    }
                }
            }
            op::START_STOP_UNIT if lun == WLUN_DEVICE => {
                let pc = cdb[4] >> 4;
                let immed = cdb[1] & 1 != 0;
                let ok_pc = matches!((self.power_mode, pc), (pm::ACTIVE | pm::IDLE, 1..=3) | (pm::SLEEP, 1..=3) | (pm::POWERDOWN, 1 | 3))
                    || (pc == 4 && !immed && matches!(self.power_mode, pm::ACTIVE | pm::IDLE | pm::SLEEP));
                if ok_pc {
                    if is_cc {
                        self.rep.flag(t, Rule::SsuInvalid, format!("START STOP UNIT PC {pc} failed in power mode {:02x}", self.power_mode));
                    } else if !immed {
                        self.power_mode = match pc {
                            1 => pm::ACTIVE,
                            2 => pm::SLEEP,
                            3 => pm::POWERDOWN,
                            _ => DEEP,
                        };
                    }
                } else if !is_cc_ir(is_cc, key_) {
                    self.rep.flag(t, Rule::SsuInvalid, format!("START STOP UNIT PC {pc} accepted in power mode {:02x}", self.power_mode));
                }
            }
            _ => {}
        }
    }

    fn frames_of(buf: &[u8]) -> Vec<Frame> {
        buf.chunks_exact(rpmb::FRAME).map(|c| { let mut f = rpmb::frame(); f.copy_from_slice(c); f }).collect()
    }

    /// A request message (SECURITY PROTOCOL OUT): work out the result the specification requires and update the shadow region.
    fn rpmb_request(&mut self, t: Ps, r: &Req) {
        let mut buf = vec![0u8; r.u.edtl() as usize];
        for (o, d) in &r.sent {
            let o = *o as usize;
            if o + d.len() <= buf.len() {
                buf[o..o + d.len()].copy_from_slice(d);
            }
        }
        let frames = Self::frames_of(&buf);
        let Some(f0) = frames.first() else { return };
        if self.rpmb_ext_request(t, &frames) {
            return;
        }
        let typ = rpmb::get16(f0, rpmb::OFF_TYPE);
        if typ != rpmb::req::RESULT {
            self.want_ext = None;
        }
        let phase_busy = self.rpmb_purge_busy(t);
        let mut nonce = [0u8; 16];
        nonce.copy_from_slice(&f0[rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16]);
        let (addr, n) = (rpmb::get16(f0, rpmb::OFF_ADDR), rpmb::get16(f0, rpmb::OFF_COUNT));
        let sh = &mut self.rpmb;
        match typ {
            rpmb::req::KEY => {
                let res = if sh.key.is_none() {
                    let mut k = [0u8; 32];
                    k.copy_from_slice(&f0[rpmb::OFF_MAC..rpmb::OFF_MAC + 32]);
                    sh.key = Some(k);
                    rpmb::res::OK
                } else {
                    rpmb::res::GENERAL
                };
                sh.want = Some((typ, res, nonce, addr, n));
            }
            rpmb::req::COUNTER => sh.want = Some((typ, if sh.key.is_none() { rpmb::res::NO_KEY } else { rpmb::res::OK }, nonce, addr, n)),
            rpmb::req::WRITE => {
                let res = match sh.key {
                    None => rpmb::res::NO_KEY,
                    Some(_) if phase_busy => rpmb::res::PURGING,
                    Some(k) => {
                        if n == 0 || frames.len() != n as usize {
                            rpmb::res::GENERAL
                        } else if rpmb::mac(&k, &frames)[..] != frames[frames.len() - 1][rpmb::OFF_MAC..rpmb::OFF_MAC + 32] {
                            rpmb::res::AUTH
                        } else if rpmb::get32(f0, rpmb::OFF_COUNTER) != sh.counter {
                            rpmb::res::COUNTER
                        } else if u32::from(addr) + u32::from(n) > u32::from(rpmb::BLOCKS) {
                            rpmb::res::ADDRESS
                        } else {
                            rpmb::res::OK
                        }
                    }
                };
                if res == rpmb::res::OK {
                    for (i, f) in frames.iter().enumerate() {
                        sh.data[addr as usize + i].copy_from_slice(&f[rpmb::OFF_DATA..rpmb::OFF_DATA + 256]);
                    }
                    sh.counter = sh.counter.wrapping_add(1);
                }
                sh.want = Some((typ, res, nonce, addr, n));
            }
            rpmb::req::READ => {
                let n = n.max(1);
                let res = if sh.key.is_none() { rpmb::res::NO_KEY } else if phase_busy { rpmb::res::PURGING } else if u32::from(addr) + u32::from(n) <= u32::from(rpmb::BLOCKS) { rpmb::res::OK } else { rpmb::res::ADDRESS };
                sh.want = Some((typ, res, nonce, addr, n));
            }
            _ => {}
        }
    }

    /// A response message (SECURITY PROTOCOL IN): compare it with what the last request requires.
    fn rpmb_response(&mut self, t: Ps, r: &Req) {
        let frames = Self::frames_of(&r.data_in);
        if self.want_ext.is_some() && !frames.is_empty() {
            self.rpmb_ext_response(t, &frames);
            return;
        }
        let (Some((typ, res, nonce, addr, n)), Some(last)) = (self.rpmb.want, frames.last()) else { return };
        let f0 = &frames[0];
        let rtype = rpmb::get16(f0, rpmb::OFF_TYPE);
        let want_type = match typ {
            rpmb::req::KEY => 0x0100,
            rpmb::req::COUNTER => 0x0200,
            rpmb::req::WRITE => 0x0300,
            _ => 0x0400,
        };
        let has_nonce = matches!(typ, rpmb::req::COUNTER | rpmb::req::READ);
        if rtype != want_type || (has_nonce && f0[rpmb::OFF_NONCE..rpmb::OFF_NONCE + 16] != nonce) {
            self.rep.flag(t, Rule::RpmbEcho, format!("response type {rtype:04x} (expected {want_type:04x}) or nonce differs"));
        }
        let got = rpmb::get16(f0, rpmb::OFF_RESULT) & 0x7f;
        if got != res {
            let rule = match res {
                rpmb::res::AUTH => Rule::RpmbAuth,
                rpmb::res::COUNTER => Rule::RpmbReplay,
                rpmb::res::ADDRESS => Rule::RpmbAddress,
                rpmb::res::PURGING => Rule::RpmbPurgeBusy,
                _ => Rule::RpmbKeyOnce,
            };
            self.rep.flag(t, rule, format!("RPMB result {got:04x}, expected {res:04x} for request {typ:04x}"));
            // follow the device so that one defect is reported once: an accepted write is adopted
            if got == rpmb::res::OK && typ == rpmb::req::WRITE {
                self.rpmb.counter = self.rpmb.counter.wrapping_add(1);
            }
            return;
        }
        // Write Counter
        if typ != rpmb::req::KEY && typ != 0 && rpmb::get32(f0, rpmb::OFF_COUNTER) != self.rpmb.counter {
            self.rep.flag(t, Rule::RpmbCounter, format!("Write Counter {}, expected {}", rpmb::get32(f0, rpmb::OFF_COUNTER), self.rpmb.counter));
        }
        // MAC
        if let Some(k) = self.rpmb.key {
            if typ != rpmb::req::KEY && rpmb::mac(&k, &frames)[..] != last[rpmb::OFF_MAC..rpmb::OFF_MAC + 32] {
                self.rep.flag(t, Rule::RpmbMac, "MAC of the response differs".into());
            }
        }
        // data
        if typ == rpmb::req::READ && res == rpmb::res::OK {
            for (i, f) in frames.iter().enumerate() {
                if f[rpmb::OFF_DATA..rpmb::OFF_DATA + 256] != self.rpmb.data[addr as usize + i][..] {
                    self.rep.flag(t, Rule::RpmbReadData, format!("RPMB data of block {} differs from the last write", addr as usize + i));
                    break;
                }
            }
        }
        let _ = n;
    }

    fn wlun_allowed(lun: u8) -> Option<&'static [u8]> {
        match lun {
            WLUN_REPORT => Some(&[op::INQUIRY, op::REQUEST_SENSE, op::REPORT_LUNS]),
            WLUN_DEVICE => Some(&[op::INQUIRY, op::REQUEST_SENSE, op::TEST_UNIT_READY, op::START_STOP_UNIT, op::FORMAT_UNIT, op::REPORT_LUNS]),
            WLUN_BOOT => Some(&[op::INQUIRY, op::REQUEST_SENSE, op::TEST_UNIT_READY, op::READ6, op::READ10, op::READ16, op::READ_BUFFER]),
            WLUN_RPMB => Some(&[op::INQUIRY, op::REQUEST_SENSE, op::TEST_UNIT_READY, op::SECURITY_IN, op::SECURITY_OUT]),
            _ => None,
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- task management
    fn tm_resp(&mut self, t: Ps, r: &Req, u: &Upiu) {
        let svc = u.tm_service();
        let f = r.u.tm_func();
        let lun = (r.u.tm_p(0) & 0xff) as u8;
        let tag = (r.u.tm_p(1) & 0xff) as u8;
        let ok = if !tmf::ALL.contains(&f) {
            // Table 10.28 defines no other function; Table 10.32 offers Not Supported (04h) and Failed (05h) and the text pins neither
            svc == tmf::SR_FAILED || svc == tmf::SR_NOT_SUPPORTED
        } else if !self.lun_known(lun) {
            svc == tmf::SR_INCORRECT_LUN
        } else {
            match f {
                tmf::QUERY_TASK => {
                    let present = self.reqs.iter().any(|q| q.u.code() == tc::COMMAND && q.u.lun == lun && q.u.tag == tag);
                    svc == if present { tmf::SR_SUCCEEDED } else { tmf::SR_COMPLETE }
                }
                tmf::QUERY_TASK_SET => {
                    let present = self.reqs.iter().any(|q| q.u.code() == tc::COMMAND && q.u.lun == lun);
                    svc == if present { tmf::SR_SUCCEEDED } else { tmf::SR_COMPLETE }
                }
                _ => svc == tmf::SR_COMPLETE,
            }
        };
        if !ok {
            self.rep.flag(t, Rule::TmService, format!("function {f:02x} on LUN {lun:02x} answered {svc:02x}"));
        }
        if svc == tmf::SR_COMPLETE && matches!(f, tmf::ABORT_TASK) {
            if let Some(p) = self.reqs.iter().position(|q| q.u.code() == tc::COMMAND && q.u.lun == lun && q.u.tag == tag) {
                let q = self.reqs.remove(p);
                self.aborted.insert(key(&q.u));
            }
        }
        if svc == tmf::SR_COMPLETE && matches!(f, tmf::ABORT_TASK_SET | tmf::CLEAR_TASK_SET | tmf::LU_RESET) {
            let gone: Vec<Req> = self.reqs.iter().filter(|q| q.u.code() == tc::COMMAND && q.u.lun == lun).cloned().collect();
            self.reqs.retain(|q| !(q.u.code() == tc::COMMAND && q.u.lun == lun));
            for q in gone {
                self.aborted.insert(key(&q.u));
            }
        }
        if svc == tmf::SR_COMPLETE && f == tmf::LU_RESET {
            self.ua.insert(lun, Why::LuReset);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- query
    fn query_resp(&mut self, t: Ps, r: &Req, u: &Upiu) {
        let q = &r.u;
        if u.q_func() != q.q_func() || u.tsf[0..4] != q.tsf[0..4] {
            self.rep.flag(t, Rule::QueryEcho, "function / opcode / IDN / INDEX / SELECTOR differ from the request".into());
        }
        let code = u.q_resp();
        if !qr::defined(code) {
            self.rep.flag(t, Rule::QueryRespCode, format!("Query Response {code:02x}"));
            return;
        }
        let (opc, idn, idx, sel, func) = (q.q_op(), q.q_idn(), q.q_index(), q.q_sel(), q.q_func());
        let is_read = matches!(opc, qop::READ_DESC | qop::READ_ATTR | qop::READ_FLAG);
        let is_write = matches!(opc, qop::WRITE_DESC | qop::WRITE_ATTR | qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG);
        if opc != qop::NOP && ((func == qf::READ && is_write) || (func == qf::WRITE && is_read) || (func != qf::READ && func != qf::WRITE)) {
            if code != qr::INVALID_OPCODE && code != qr::GENERAL_FAILURE {
                self.rep.flag(t, Rule::QueryOpcode, format!("opcode {opc:02x} with function {func:02x} answered {code:02x}"));
            }
            return;
        }
        if opc == qop::NOP || (!is_read && !is_write) {
            if opc == qop::NOP && code != qr::SUCCESS {
                self.rep.flag(t, Rule::QuerySuccess, format!("NOP query answered {code:02x}"));
            }
            return;
        }
        self.counts.queries += 0;
        // expected failure codes
        let mut errs: Vec<(u8, Rule)> = Vec::new();
        let kind = match opc {
            qop::READ_FLAG | qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG => 0u8,
            qop::READ_ATTR | qop::WRITE_ATTR => 1,
            _ => 2,
        };
        let mut value_bad = false;
        match kind {
            0 => match flag_def(idn) {
                None if flag_reserved(idn) => errs.push((qr::INVALID_IDN, Rule::QueryIdn)),
                None => return,
                Some(f) => {
                    if idx != 0 {
                        errs.push((qr::INVALID_INDEX, Rule::QueryIndex));
                    }
                    if sel != 0 {
                        errs.push((qr::INVALID_SELECTOR, Rule::QuerySelector));
                    }
                    if opc == qop::READ_FLAG && f.acc == FAcc::WriteOnlyVolatile {
                        errs.push((qr::NOT_READABLE, Rule::QueryNotReadable));
                    }
                    if opc != qop::READ_FLAG {
                        if f.acc == FAcc::ReadOnly || (matches!(f.acc, FAcc::SetOnly | FAcc::SetOnlyPersistent) && opc != qop::SET_FLAG) {
                            errs.push((qr::NOT_WRITEABLE, Rule::QueryReadOnly));
                        }
                        if matches!(f.acc, FAcc::WriteOnce | FAcc::PowerOnReset) && self.written.contains(&(0, idn)) {
                            errs.push((qr::ALREADY_WRITTEN, Rule::QueryWriteOnce));
                        }
                    }
                }
            },
            1 => match attr_def_rev(self.cfg.rev, idn) {
                None if attr_reserved(self.cfg.rev, idn) => errs.push((qr::INVALID_IDN, Rule::QueryIdn)),
                None => return,
                Some(a) => {
                    if idx != 0 {
                        errs.push((qr::INVALID_INDEX, Rule::QueryIndex));
                    }
                    if sel != 0 {
                        errs.push((qr::INVALID_SELECTOR, Rule::QuerySelector));
                    }
                    if opc == qop::READ_ATTR && a.acc == AAcc::WriteOnly {
                        errs.push((qr::NOT_READABLE, Rule::QueryNotReadable));
                    }
                    if opc == qop::WRITE_ATTR {
                        if a.acc == AAcc::ReadOnly {
                            errs.push((qr::NOT_WRITEABLE, Rule::QueryReadOnly));
                        }
                        if a.acc == AAcc::WriteOnce && self.written.contains(&(1, idn)) {
                            errs.push((qr::ALREADY_WRITTEN, Rule::QueryWriteOnce));
                        }
                        if q.q_value() > a.max {
                            value_bad = true;
                            errs.push((qr::INVALID_VALUE, Rule::ValueRange));
                        }
                    }
                }
            },
            _ => {
                let known = [didn::DEVICE, didn::CONFIG, didn::UNIT, didn::INTERCONNECT, didn::STRING, didn::GEOMETRY, didn::POWER, didn::HEALTH].contains(&idn);
                if !known && desc_reserved(idn) {
                    errs.push((qr::INVALID_IDN, Rule::QueryIdn));
                } else if !known {
                    return;
                } else {
                    let idx_ok = match idn {
                        didn::UNIT => (idx as usize) < self.cfg.lus.len() || idx == WLUN_RPMB,
                        didn::STRING => idx == 1 || idx == 2,
                        didn::CONFIG => idx < 4,
                        _ => idx == 0,
                    };
                    if !idx_ok {
                        errs.push((qr::INVALID_INDEX, Rule::QueryIndex));
                    }
                    if sel != 0 {
                        errs.push((qr::INVALID_SELECTOR, Rule::QuerySelector));
                    }
                    if opc == qop::READ_DESC && q.q_length() == 0 {
                        errs.push((qr::INVALID_LENGTH, Rule::DescHeader));
                    }
                    if opc == qop::WRITE_DESC && idn != didn::CONFIG {
                        errs.push((qr::NOT_WRITEABLE, Rule::QueryReadOnly));
                    }
                }
            }
        }
        if errs.is_empty() {
            if code != qr::SUCCESS {
                // bMaxNumOfRTT write with commands outstanding fails with General failure (10.7.13 rule 2); anything else is a rejected valid query
                let busy = idn == ATTR_MAX_NUM_RTT && opc == qop::WRITE_ATTR && self.reqs.iter().any(|x| x.u.code() == tc::COMMAND);
                if !(busy && code == qr::GENERAL_FAILURE) && !(opc == qop::WRITE_DESC && kind == 2) {
                    self.rep.flag(t, Rule::QuerySuccess, format!("valid query opcode {opc:02x} IDN {idn:02x} answered {code:02x}"));
                }
                return;
            }
        } else if errs.len() == 1 {
            let (want, rule) = errs[0];
            if code != want {
                // value_bad with an accepted write is the range rule; the others name their own rule
                self.rep.flag(t, rule, format!("query opcode {opc:02x} IDN {idn:02x} answered {code:02x}, expected {want:02x}"));
            }
            return;
        } else {
            if code == qr::SUCCESS {
                self.rep.flag(t, errs[0].1, format!("query opcode {opc:02x} IDN {idn:02x} with several errors succeeded"));
            }
            return;
        }
        let _ = value_bad;
        self.query_success(t, r, u, kind);
    }

    fn query_success(&mut self, t: Ps, r: &Req, u: &Upiu, kind: u8) {
        let q = &r.u;
        let (opc, idn) = (q.q_op(), q.q_idn());
        match opc {
            qop::READ_FLAG => {
                let v = u.tsf[11] & 1 != 0;
                if idn == 0x01 {
                    if v {
                        if let Some(t0) = self.init_set_at {
                            if ((t - t0) as i64) > lim("init_max", INIT_MAX_PS) {
                                self.rep.flag(t, Rule::InitFlagClears, format!("fDeviceInit still 1 after {} ps", t - t0));
                            }
                        } else {
                            self.rep.flag(t, Rule::FlagSemantics, "fDeviceInit reads 1 without having been set".into());
                        }
                    } else {
                        self.init_set_at = None;
                    }
                    return;
                }
                if let Some(&e) = self.flags.get(&idn) {
                    if e != v {
                        let rule = if self.reset_derived.contains(&(0, idn)) { Rule::ResetDefaults } else { Rule::FlagSemantics };
                        self.rep.flag(t, rule, format!("flag {idn:02x} reads {v}, expected {e}"));
                    }
                }
            }
            qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG => {
                let cur = self.flags.get(&idn).copied().unwrap_or(false);
                let new = match opc {
                    qop::SET_FLAG => true,
                    qop::CLEAR_FLAG => false,
                    _ => !cur,
                };
                self.flags.insert(idn, new);
                self.reset_derived.remove(&(0, idn));
                if let Some(f) = flag_def(idn) {
                    if matches!(f.acc, FAcc::WriteOnce | FAcc::PowerOnReset) {
                        self.written.insert((0, idn));
                    }
                    if idn == 0x01 {
                        self.init_set_at = Some(t);
                    }
                }
            }
            qop::READ_ATTR => {
                let v = u.q_value();
                if idn == ATTR_CURRENT_POWER_MODE {
                    if !pm::defined(v as u8) {
                        self.rep.flag(t, Rule::PowerModeValue, format!("bCurrentPowerMode {v:02x}"));
                    } else if matches!(v as u8, pm::ACTIVE | pm::SLEEP | pm::POWERDOWN) && v as u8 != self.power_mode {
                        self.rep.flag(t, Rule::SsuPowerMode, format!("bCurrentPowerMode {v:02x}, expected {:02x}", self.power_mode));
                    }
                    return;
                }
                if let Some(&e) = self.attrs.get(&idn) {
                    if e != v && attr_def(idn).is_some_and(|a| a.acc != AAcc::ReadOnly) {
                        let rule = if self.reset_derived.contains(&(1, idn)) { Rule::ResetDefaults } else { Rule::AttrReadback };
                        self.rep.flag(t, rule, format!("attribute {idn:02x} reads {v:x}, expected {e:x}"));
                    }
                }
            }
            qop::WRITE_ATTR => {
                self.attrs.insert(idn, q.q_value());
                self.reset_derived.remove(&(1, idn));
                if attr_def(idn).is_some_and(|a| a.acc == AAcc::WriteOnce) {
                    self.written.insert((1, idn));
                }
            }
            qop::READ_DESC if kind == 2 => {
                let d = &u.data;
                let full = match idn {
                    didn::DEVICE | didn::UNIT | didn::INTERCONNECT | didn::GEOMETRY | didn::POWER | didn::HEALTH => desc_len(idn),
                    didn::STRING => Some(d.first().map_or(0, |&b| b as usize)),
                    _ => None,
                };
                let want = full.map(|f| f.min(q.q_length() as usize));
                let hdr_ok = !d.is_empty() && d.get(1).is_none_or(|&i| i == idn) && full.is_none_or(|f| d[0] as usize == f);
                if !hdr_ok || want.is_some_and(|w| w != d.len()) || u.q_length() as usize != d.len() || u.dsl as usize != d.len() {
                    self.rep.flag(t, Rule::DescHeader, format!("descriptor {idn:02x} returned {} bytes, header {:02x?}", d.len(), &d[..d.len().min(2)]));
                }
                if idn == didn::DEVICE && d.len() >= 0x12 && u16::from_be_bytes([d[0x10], d[0x11]]) != self.cfg.rev.spec_version() {
                    self.rep.flag(t, Rule::SpecVersion, format!("wSpecVersion {:02x}{:02x}", d[0x10], d[0x11]));
                }
                if idn == didn::INTERCONNECT && d.len() >= 6 {
                    let want = interconnect_desc(self.cfg.rev);
                    if d[2..6] != want[2..6] {
                        self.rep.flag(t, Rule::SpecVersion, format!("interconnect versions {:02x?}", &d[2..6]));
                    }
                }
            }
            _ => {}
        }
    }
}

fn is_cc_ir(is_cc: bool, key_: Option<u8>) -> bool {
    is_cc && key_ == Some(sk::ILLEGAL_REQUEST)
}
