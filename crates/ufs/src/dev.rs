// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UFS device (target) model at the UniPro service boundary: UPIU in, UPIU out, picosecond timestamps. It implements the UTP transaction
//! rules of JESD220 clause 10 (NOP, QUERY, COMMAND with DATA IN / READY TO TRANSFER / DATA OUT, TASK MANAGEMENT, REJECT), the SCSI subset of clause 11,
//! the flags / attributes / descriptors of clause 14, logical units and well known logical units (10.8), unit attention (10.8.9), the power
//! modes of clause 7.4 and the reset behaviour of clause 7.1. Every latency is "defined here" (the specification gives none): see [`Lat`].

use crate::desc::*;
use crate::rpmb::Rpmb;
use crate::scsi::{self, asc, op, sk};
use crate::upiu::{self, qf, qop, qr, tc, tmf, Upiu};
use periph::Ps;
use std::collections::{BTreeMap, HashMap};

pub const PS_US: Ps = 1_000_000;
pub const PS_MS: Ps = 1_000_000_000;

/// Device latencies (defined here). Each response is made available this long after the request UPIU arrived.
#[derive(Clone, Copy, Debug)]
pub struct Lat {
    pub nop: Ps,
    pub query: Ps,
    pub cmd: Ps,
    pub read_block: Ps,
    pub write_block: Ps,
    pub ssu: Ps,
    pub init: Ps,
    pub tm: Ps,
}

impl Default for Lat {
    fn default() -> Lat {
        Lat { nop: 2 * PS_US, query: 10 * PS_US, cmd: 5 * PS_US, read_block: 2 * PS_US, write_block: 20 * PS_US, ssu: 100 * PS_US, init: PS_MS, tm: 5 * PS_US }
    }
}

#[derive(Clone, Debug)]
pub struct DevCfg {
    pub rev: Rev,
    pub lus: Vec<LuCfg>,
    pub lat: Lat,
    pub rpmb_key_programmed: bool,
    /// RPMB mode: Advanced RPMB (EHS, 12.4.5) when set, Normal RPMB otherwise (bRPMBRegionEnable bit 4 of the RPMB Unit Descriptor, 12.4.1)
    pub rpmb_adv: bool,
}

impl Default for DevCfg {
    fn default() -> DevCfg {
        DevCfg {
            rev: Rev::V40,
            lus: vec![LuCfg { enabled: true, blocks: 256 }, LuCfg { enabled: true, blocks: 64 }],
            lat: Lat::default(),
            rpmb_key_programmed: false,
            rpmb_adv: false,
        }
    }
}

/// Defects of the device. Each one breaks exactly one rule of the catalogue (see `tests/rules.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DevFault {
    #[default]
    None,
    /// U10: an invalid Transaction Type is not answered with a REJECT UPIU
    RejectNone,
    /// U10: a valid UPIU (the first NOP OUT) is answered with a REJECT UPIU
    RejectSpurious,
    /// U9: a REJECT UPIU with Flags set
    RejectFlags,
    /// U3: a NOP IN UPIU with 4 bytes more than its header announces
    NopInLong,
    /// U5: a reserved byte of NOP IN is set
    NopInReserved,
    /// U2: the DD bit is set in a RESPONSE UPIU
    ResponseDd,
    /// U7: a RESPONSE UPIU with a wrong Task Tag
    ResponseTag,
    /// U8: Response field 02h in NOP IN
    NopInResponse,
    /// U11: the answer to an incorrect Command Set Type carries a data segment
    CmdSetData,
    /// D1: Flags.O and Flags.U both set
    ResidualBoth,
    /// D2: CHECK CONDITION without sense data
    SenseMissing,
    /// D3: SCSI status 0Ah
    StatusBogus,
    /// D4: DATA IN offset off by 4
    DataInOffset,
    /// D5: DATA IN of half a logical block
    DataInHalf,
    /// D6: DATA IN above bMaxDataInSize
    DataInBig,
    /// D7: one byte of READ data flipped
    ReadFlip,
    /// D8: Device Information bit 7 set
    DevInfoBit,
    /// D9: residual count one too small
    ResidualOff,
    /// W5: READY TO TRANSFER above bMaxNumOfRTT
    RttMany,
    /// W3: first READY TO TRANSFER of half a logical block
    RttHalf,
    /// W4: READY TO TRANSFER above bMaxDataOutSize
    RttBig,
    /// W6: RESPONSE of a write before its last DATA OUT
    ResponseEarly,
    /// W7: no Flags.D after a DATA OUT mismatch
    NoDFlag,
    /// Q3: Query response echoes the wrong IDN
    QueryEcho,
    /// Q4: Query Response code 10h
    QueryCode,
    /// Q6: a read only flag can be set
    WriteRoFlag,
    /// Q7: a write once flag can be written twice
    WriteOnceTwice,
    /// Q8: an undefined flag IDN is accepted
    NoIdnCheck,
    /// Q9: INDEX not checked
    NoIndexCheck,
    /// Q10: SELECTOR not checked
    NoSelCheck,
    /// Q11: a write only flag can be read
    ReadWoFlag,
    /// Q12: Set Flag does nothing
    SetFlagNoop,
    /// Q13: Write Attribute does not store
    AttrNoStore,
    /// Q14: a descriptor whose bLength is wrong
    DescLen,
    /// Q15: bActiveICCLevel above 0Fh accepted
    NoValueCheck,
    /// Q16: wSpecVersion of the other revision
    SpecVersion,
    /// Q17: fDeviceInit never clears
    InitNeverClears,
    /// Q18: a valid query answered with General failure
    QueryFails,
    /// Q2: opcode / function mismatch accepted
    OpcodeMismatchOk,
    /// S1: INQUIRY VERSION 05h
    InquiryVersion,
    /// S2: READ CAPACITY returns the capacity instead of the last LBA
    CapacityOff,
    /// S3: no LBA range check
    NoRangeCheck,
    /// S4: no unit attention on LU 1 after power on
    NoUaLu1,
    /// S4: unit attention not cleared
    UaSticky,
    /// S5: INQUIRY fails with a pending unit attention
    UaOnInquiry,
    /// S6: a W-LUN accepts a command outside its list
    WlunAccepts,
    /// S7: REPORT LUNS omits the RPMB W-LUN
    ReportLunsShort,
    /// S8: a reserved GROUP NUMBER is accepted
    NoGroupCheck,
    /// S9: an unsupported opcode succeeds
    UnsupportedOk,
    /// P1: START STOP UNIT does not change the power mode
    SsuNoEffect,
    /// P2: an invalid power condition is accepted
    SsuAcceptsAll,
    /// P4: bCurrentPowerMode reads an undefined value in UFS-Sleep
    BadPowerMode,
    /// M3: QUERY TASK answers Function Complete for a present task
    TmQueryWrong,
    /// M4: ABORT TASK leaves the task running
    TmAbortNoStop,
    /// M1: an undefined task management function is not answered
    TmNoAnswer,
    /// T1: a RST_n pulse of 1 us is not detected
    RstNoDetect,
    /// T2: a RST_n pulse of 100 ns resets the device
    RstGlitch,
    /// T8: a reset leaves the flags as they were
    ResetKeepsFlags,
    /// T9: NOP IN after 60 us
    NopSlow,
    /// R1: the MAC of RPMB responses is wrong
    RpmbMacBad,
    /// R2: the RPMB write counter does not increment
    RpmbCounterStuck,
    /// R3: the nonce is not copied into RPMB responses
    RpmbNonceLost,
    /// R4: a write with a wrong MAC is accepted
    RpmbAcceptsBadMac,
    /// R5: a write with a stale write counter is accepted
    RpmbAcceptsStale,
    /// R6: an RPMB address beyond the region is accepted
    RpmbNoAddressCheck,
    /// R7: the authentication key can be programmed twice
    RpmbKeyTwice,
    /// R8: an authenticated read returns zeroes
    RpmbReadStale,
    /// R9: a Secure Write Protect Configuration Block with invalid parameters is accepted
    RpmbSwpAcceptsInvalid,
    /// R10: the Secure Write Protect Configuration Block read returns no entries
    RpmbSwpReadWrong,
    /// R11: a write to a Secure Write Protect area with WPF = 1 succeeds
    RpmbSwpNotEnforced,
    /// R12: a P-type entry keeps its WPF across a hardware reset
    RpmbSwpPtypeKept,
    /// R13: the purge is over at once (the status never reads 'in progress')
    RpmbPurgeInstant,
    /// R14: an authenticated read / write is accepted while a purge is in progress
    RpmbPurgeAuthAllowed,
    /// R15: a request of the other RPMB mode is accepted
    RpmbModeAccepted,
    /// R16: the Advanced RPMB response carries a wrong EHS header
    RpmbAdvEhsBad,
}

impl DevFault {
    pub const ALL: &'static [DevFault] = &[
        DevFault::RejectNone,
        DevFault::RejectSpurious,
        DevFault::RejectFlags,
        DevFault::NopInLong,
        DevFault::NopInReserved,
        DevFault::ResponseDd,
        DevFault::ResponseTag,
        DevFault::NopInResponse,
        DevFault::CmdSetData,
        DevFault::ResidualBoth,
        DevFault::SenseMissing,
        DevFault::StatusBogus,
        DevFault::DataInOffset,
        DevFault::DataInHalf,
        DevFault::DataInBig,
        DevFault::ReadFlip,
        DevFault::DevInfoBit,
        DevFault::ResidualOff,
        DevFault::RttMany,
        DevFault::RttHalf,
        DevFault::RttBig,
        DevFault::ResponseEarly,
        DevFault::NoDFlag,
        DevFault::QueryEcho,
        DevFault::QueryCode,
        DevFault::WriteRoFlag,
        DevFault::WriteOnceTwice,
        DevFault::NoIdnCheck,
        DevFault::NoIndexCheck,
        DevFault::NoSelCheck,
        DevFault::ReadWoFlag,
        DevFault::SetFlagNoop,
        DevFault::AttrNoStore,
        DevFault::DescLen,
        DevFault::NoValueCheck,
        DevFault::SpecVersion,
        DevFault::InitNeverClears,
        DevFault::QueryFails,
        DevFault::OpcodeMismatchOk,
        DevFault::InquiryVersion,
        DevFault::CapacityOff,
        DevFault::NoRangeCheck,
        DevFault::NoUaLu1,
        DevFault::UaSticky,
        DevFault::UaOnInquiry,
        DevFault::WlunAccepts,
        DevFault::ReportLunsShort,
        DevFault::NoGroupCheck,
        DevFault::UnsupportedOk,
        DevFault::SsuNoEffect,
        DevFault::SsuAcceptsAll,
        DevFault::BadPowerMode,
        DevFault::TmQueryWrong,
        DevFault::TmAbortNoStop,
        DevFault::TmNoAnswer,
        DevFault::RstNoDetect,
        DevFault::RstGlitch,
        DevFault::ResetKeepsFlags,
        DevFault::NopSlow,
        DevFault::RpmbMacBad,
        DevFault::RpmbCounterStuck,
        DevFault::RpmbNonceLost,
        DevFault::RpmbAcceptsBadMac,
        DevFault::RpmbAcceptsStale,
        DevFault::RpmbNoAddressCheck,
        DevFault::RpmbKeyTwice,
        DevFault::RpmbReadStale,
        DevFault::RpmbSwpAcceptsInvalid,
        DevFault::RpmbSwpReadWrong,
        DevFault::RpmbSwpNotEnforced,
        DevFault::RpmbSwpPtypeKept,
        DevFault::RpmbPurgeInstant,
        DevFault::RpmbPurgeAuthAllowed,
        DevFault::RpmbModeAccepted,
        DevFault::RpmbAdvEhsBad,
    ];
}

/// W-LUN encodings in the UPIU LUN field (Table 10.64).
pub const WLUN_REPORT: u8 = 0x81;
pub const WLUN_DEVICE: u8 = 0xd0;
pub const WLUN_BOOT: u8 = 0xb0;
pub const WLUN_RPMB: u8 = 0xc4;
pub const WLUNS: [u8; 4] = [WLUN_REPORT, WLUN_DEVICE, WLUN_BOOT, WLUN_RPMB];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetKind {
    /// Power-on reset (7.1.1)
    PowerOn,
    /// Hardware reset RST_n (7.1.2)
    Hardware,
    /// EndPointReset (7.1.3)
    EndPoint,
}

#[derive(Clone, Debug)]
struct Task {
    cmd: Upiu,
    lun: u8,
    /// bytes still to request from the host with READY TO TRANSFER (write commands)
    next_off: u32,
    edtl: u32,
    outstanding: Vec<(u32, u32)>,
    buf: Vec<u8>,
    got: u32,
    mismatch: bool,
    rpmb: bool,
}

#[derive(Clone, Debug, Default)]
struct Lu {
    uac: bool,
    store: HashMap<u64, Vec<u8>>,
    last_sense: Option<[u8; 18]>,
}

pub struct Device {
    pub cfg: DevCfg,
    pub fault: DevFault,
    pub now: Ps,
    flags: BTreeMap<u8, bool>,
    attrs: BTreeMap<u8, u64>,
    /// write once / power on reset attributes and flags already written
    written: BTreeMap<(u8, u8), bool>,
    lus: Vec<Lu>,
    wl_uac: BTreeMap<u8, bool>,
    tasks: Vec<Task>,
    out: Vec<(Ps, u64, Vec<u8>)>,
    seq: u64,
    busy_until: Ps,
    init_done_at: Option<Ps>,
    rst_fall: Option<Ps>,
    pending_deep: Option<Ps>,
    /// UFS-DeepSleep: the device answers nothing until it is reset (Table 7.4)
    deep: bool,
    power_mode: u8,
    pm_done_at: Option<(Ps, u8)>,
    pub rpmb: Rpmb,
    /// the EHS of the next RESPONSE UPIU (an Advanced RPMB response)
    resp_ehs: Option<Vec<u8>>,
    config_desc: Vec<Vec<u8>>,
    pub stats: Stats,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub nops: u64,
    pub queries: u64,
    pub commands: u64,
    pub reads: u64,
    pub writes: u64,
    pub rtts: u64,
    pub tms: u64,
    pub rejects: u64,
    pub check_conditions: u64,
    pub resets: u64,
}

impl Device {
    pub fn new(cfg: DevCfg) -> Device {
        let mut d = Device {
            lus: vec![Lu::default(); MAX_LU],
            flags: BTreeMap::new(),
            attrs: BTreeMap::new(),
            written: BTreeMap::new(),
            wl_uac: BTreeMap::new(),
            tasks: Vec::new(),
            out: Vec::new(),
            seq: 0,
            busy_until: 0,
            init_done_at: None,
            rst_fall: None,
            pending_deep: None,
            deep: false,
            power_mode: pm::ACTIVE,
            pm_done_at: None,
            rpmb: Rpmb::new(),
            resp_ehs: None,
            config_desc: vec![vec![0u8; 0xe6]; 4],
            stats: Stats::default(),
            fault: DevFault::None,
            now: 0,
            cfg,
        };
        let caps: Vec<u64> = d.cfg.lus.iter().map(|l| if l.enabled { l.blocks } else { 0 }).collect();
        d.rpmb.set_lus(caps);
        d.reset(0, ResetKind::PowerOn);
        d.stats.resets = 0;
        d
    }

    // ---------------------------------------------------------------------------------------------------------------- reset (7.1)
    /// Table 7.3: flags and attributes go back to their defaults, except those the persistent / write once properties keep. A power on reset
    /// resets everything including the persistent values; UAC is established on every LU (Table 10.66).
    pub fn reset(&mut self, t: Ps, kind: ResetKind) {
        self.now = t;
        self.deep = false;
        self.stats.resets += 1;
        let power = kind == ResetKind::PowerOn;
        for f in FLAGS {
            let keep = (matches!(f.acc, FAcc::WriteOnce | FAcc::SetOnlyPersistent) && !power) || (self.fault == DevFault::ResetKeepsFlags && self.flags.contains_key(&f.idn));
            if !keep {
                self.flags.insert(f.idn, f.default);
                self.written.remove(&(0, f.idn));
            }
        }
        // a hardware / EndPointReset also clears the Power on reset flags, same as power on
        for a in ATTRS {
            let keep = matches!(a.acc, AAcc::Persistent | AAcc::WriteOnce) && !power && self.attrs.contains_key(&a.idn);
            if !keep {
                let d = if a.idn == ATTR_REF_CLK && self.cfg.rev == Rev::V31 { 1 } else { a.default };
                self.attrs.insert(a.idn, d);
                self.written.remove(&(1, a.idn));
            }
        }
        self.power_mode = pm::ACTIVE;
        self.attrs.insert(ATTR_CURRENT_POWER_MODE, u64::from(pm::ACTIVE));
        self.rpmb.d = self.rpmb_defect();
        self.rpmb.reset();
        if kind != ResetKind::EndPoint {
            self.rpmb.power_reset();
        }
        self.pm_done_at = None;
        self.init_done_at = None;
        self.tasks.clear();
        self.out.clear();
        self.busy_until = t;
        for l in self.lus.iter_mut() {
            l.uac = true;
            l.last_sense = None;
        }
        if self.fault == DevFault::NoUaLu1 && power {
            self.lus[1].uac = false;
        }
        for w in WLUNS {
            self.wl_uac.insert(w, true);
        }
    }

    /// Reset of one logical unit by the LOGICAL UNIT RESET task management function (10.7.6.1 d): UAC on the addressed LU only.
    fn lu_reset(&mut self, lun: u8) {
        self.tasks.retain(|t| t.lun != lun);
        if let Some(l) = self.lus.get_mut(lun as usize) {
            l.uac = true;
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- output queue
    fn emit(&mut self, t: Ps, u: Upiu) {
        let t = t.max(self.now);
        self.seq += 1;
        let b = u.to_bytes();
        self.out.push((t, self.seq, b));
    }

    /// The response UPIUs that are ready at time `t`, in order.
    pub fn poll(&mut self, t: Ps) -> Vec<(Ps, Vec<u8>)> {
        self.now = self.now.max(t);
        self.tick(t);
        let mut ready: Vec<(Ps, u64, Vec<u8>)> = Vec::new();
        let mut keep = Vec::new();
        for o in self.out.drain(..) {
            if o.0 <= t { ready.push(o) } else { keep.push(o) }
        }
        self.out = keep;
        ready.sort_by_key(|o| (o.0, o.1));
        ready.into_iter().map(|o| (o.0, o.2)).collect()
    }

    pub fn next_event(&self) -> Option<Ps> {
        let mut m = self.out.iter().map(|o| o.0).min();
        for t in [self.init_done_at, self.pm_done_at.map(|p| p.0)].into_iter().flatten() {
            m = Some(m.map_or(t, |x| x.min(t)));
        }
        m
    }

    fn tick(&mut self, t: Ps) {
        if let Some(d) = self.init_done_at {
            if t >= d {
                if self.fault != DevFault::InitNeverClears {
                    self.flags.insert(0x01, false);
                }
                self.init_done_at = None;
            }
        }
        if let Some(d) = self.pending_deep {
            if t >= d {
                self.deep = true;
                self.pending_deep = None;
            }
        }
        if let Some((d, m)) = self.pm_done_at {
            if t >= d {
                self.power_mode = m;
                self.attrs.insert(ATTR_CURRENT_POWER_MODE, u64::from(m));
                self.pm_done_at = None;
            }
        }
    }

    /// RST_n (7.1.2, Table 7.1): a pulse of 1 us or more resets the device, one of 100 ns or less is not detected; the width in between is not
    /// specified (defined here: not detected). Returns true when the device reset.
    pub fn rst_pin(&mut self, t: Ps, level: bool) -> bool {
        if !level {
            self.rst_fall = Some(t);
            return false;
        }
        let Some(f) = self.rst_fall.take() else { return false };
        let w = t - f;
        let hit = (w >= 1_000_000 && self.fault != DevFault::RstNoDetect) || (w <= 100_000 && self.fault == DevFault::RstGlitch);
        if hit {
            self.reset(t, ResetKind::Hardware);
        }
        hit
    }

    pub fn power_mode(&self) -> u8 {
        self.power_mode
    }

    // ---------------------------------------------------------------------------------------------------------------- UPIU in
    pub fn rx(&mut self, t: Ps, bytes: &[u8]) {
        self.now = self.now.max(t);
        self.tick(t);
        if self.deep {
            return;
        }
        let Some(u) = Upiu::parse(bytes) else { return };
        // 10.7.10: a UPIU with an invalid Transaction Type is answered with a REJECT UPIU
        if u.hd() || u.dd() || !u.is_defined() || u.from_target() {
            if self.fault == DevFault::RejectNone {
                return;
            }
            self.stats.rejects += 1;
            let mut r = Upiu::reject(&u, 0x01);
            if self.fault == DevFault::RejectFlags {
                r.flags = 1;
            }
            self.emit(t + self.cfg.lat.nop, r);
            return;
        }
        if self.fault == DevFault::RejectSpurious && u.code() == tc::NOP_OUT && self.stats.nops == 0 {
            self.stats.nops += 1;
            let r = Upiu::reject(&u, 0x01);
            self.emit(t + self.cfg.lat.nop, r);
            return;
        }
        match u.code() {
            tc::NOP_OUT => self.nop(t, &u),
            tc::QUERY_REQ => self.query(t, &u),
            tc::COMMAND => self.command(t, &u),
            tc::DATA_OUT => self.data_out(t, &u),
            tc::TM_REQ => self.tm(t, &u),
            _ => {}
        }
    }

    fn nop(&mut self, t: Ps, u: &Upiu) {
        self.stats.nops += 1;
        let mut r = Upiu::nop_in(u);
        let mut at = t + self.cfg.lat.nop;
        match self.fault {
            DevFault::NopInReserved => r.b7 = 1,
            DevFault::NopInResponse => r.b6 = 2,
            DevFault::NopSlow => at = t + 60 * PS_US,
            DevFault::NopInLong => {
                self.seq += 1;
                let mut b = r.to_bytes();
                b.extend_from_slice(&[0; 4]);
                self.out.push((at.max(self.now), self.seq, b));
                return;
            }
            _ => {}
        }
        self.emit(at, r);
    }

    // ---------------------------------------------------------------------------------------------------------------- query (10.7.8, 10.7.9, 14)
    fn query(&mut self, t: Ps, u: &Upiu) {
        self.stats.queries += 1;
        let mut r = Upiu::query_resp(u, qr::SUCCESS);
        let (func, opc, idn, idx, sel) = (u.q_func(), u.q_op(), u.q_idn(), u.q_index(), u.q_sel());
        let is_read_op = matches!(opc, qop::READ_DESC | qop::READ_ATTR | qop::READ_FLAG);
        let is_write_op = matches!(opc, qop::WRITE_DESC | qop::WRITE_ATTR | qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG);
        // the power mode rule of 7.4.1.10.11: outside Active / Idle only bCurrentPowerMode has to be readable
        let mismatch = opc != qop::NOP && ((func == qf::READ && is_write_op) || (func == qf::WRITE && is_read_op) || !(is_read_op || is_write_op));
        let code = if func != qf::READ && func != qf::WRITE {
            qr::GENERAL_FAILURE
        } else if mismatch && self.fault != DevFault::OpcodeMismatchOk {
            qr::INVALID_OPCODE
        } else {
            match opc {
                qop::NOP => qr::SUCCESS,
                qop::READ_FLAG | qop::SET_FLAG | qop::CLEAR_FLAG | qop::TOGGLE_FLAG => self.q_flag(opc, idn, idx, sel),
                qop::READ_ATTR | qop::WRITE_ATTR => self.q_attr(opc, idn, idx, sel, u, &mut r),
                qop::READ_DESC => self.q_read_desc(idn, idx, sel, u, &mut r),
                _ => self.q_write_desc(idn, idx, sel, u),
            }
        };
        r.b6 = code;
        match self.fault {
            DevFault::QueryEcho => r.tsf[1] ^= 1,
            DevFault::QueryCode => r.b6 = 0x10,
            DevFault::QueryFails if opc == qop::READ_FLAG && idn == 0x04 => r.b6 = qr::GENERAL_FAILURE,
            _ => {}
        }
        if code == qr::SUCCESS && opc == qop::READ_FLAG {
            r.tsf[11] = u8::from(*self.flags.get(&idn).unwrap_or(&false));
        }
        let mut done = t + self.cfg.lat.query;
        if code == qr::SUCCESS && opc == qop::SET_FLAG && idn == 0x01 {
            // fDeviceInit: the device resets the flag when device initialization is completed (Table 14.26)
            self.init_done_at = Some(done + self.cfg.lat.init);
        }
        done = done.max(self.busy_until);
        self.emit(done, r);
    }

    fn q_flag(&mut self, opc: u8, idn: u8, idx: u8, sel: u8) -> u8 {
        let Some(f) = flag_def(idn) else {
            return if self.fault == DevFault::NoIdnCheck {
                qr::SUCCESS
            } else if flag_reserved(idn) {
                qr::INVALID_IDN
            } else {
                qr::GENERAL_FAILURE
            };
        };
        if idx != 0 && self.fault != DevFault::NoIndexCheck {
            return qr::INVALID_INDEX;
        }
        if sel != 0 && self.fault != DevFault::NoSelCheck {
            return qr::INVALID_SELECTOR;
        }
        if opc == qop::READ_FLAG {
            return if f.acc == FAcc::WriteOnlyVolatile && self.fault != DevFault::ReadWoFlag { qr::NOT_READABLE } else { qr::SUCCESS };
        }
        if self.fault == DevFault::SetFlagNoop && opc == qop::SET_FLAG && idn == 0x05 {
            return qr::SUCCESS;
        }
        match f.acc {
            FAcc::ReadOnly if self.fault == DevFault::WriteRoFlag => {}
            FAcc::ReadOnly => return qr::NOT_WRITEABLE,
            FAcc::SetOnly | FAcc::SetOnlyPersistent if opc != qop::SET_FLAG => return qr::NOT_WRITEABLE,
            FAcc::WriteOnce | FAcc::PowerOnReset => {
                if *self.written.get(&(0, idn)).unwrap_or(&false) && self.fault != DevFault::WriteOnceTwice {
                    return qr::ALREADY_WRITTEN;
                }
                if f.acc == FAcc::PowerOnReset && idn == 0x03 && self.flags[&idn] && opc != qop::SET_FLAG {
                    return qr::ALREADY_WRITTEN;
                }
            }
            _ => {}
        }
        let cur = self.flags[&idn];
        let new = match opc {
            qop::SET_FLAG => true,
            qop::CLEAR_FLAG => false,
            _ => !cur,
        };
        self.flags.insert(idn, new);
        if matches!(f.acc, FAcc::WriteOnce | FAcc::PowerOnReset) {
            self.written.insert((0, idn), true);
        }
        qr::SUCCESS
    }

    fn q_attr(&mut self, opc: u8, idn: u8, idx: u8, sel: u8, u: &Upiu, r: &mut Upiu) -> u8 {
        let Some(a) = attr_def_rev(self.cfg.rev, idn) else {
            return if attr_reserved(self.cfg.rev, idn) { qr::INVALID_IDN } else { qr::GENERAL_FAILURE };
        };
        if idx != 0 {
            return qr::INVALID_INDEX;
        }
        if sel != 0 {
            return qr::INVALID_SELECTOR;
        }
        if opc == qop::READ_ATTR {
            if a.acc == AAcc::WriteOnly {
                return qr::NOT_READABLE;
            }
            let mut v = self.attrs[&idn];
            if idn == ATTR_CURRENT_POWER_MODE && self.fault == DevFault::BadPowerMode && v == u64::from(pm::SLEEP) {
                v = 0x23;
            }
            r.set_q_value(v);
            return qr::SUCCESS;
        }
        match a.acc {
            AAcc::ReadOnly => return qr::NOT_WRITEABLE,
            AAcc::WriteOnce if *self.written.get(&(1, idn)).unwrap_or(&false) => return qr::ALREADY_WRITTEN,
            _ => {}
        }
        let v = u.q_value();
        if v > a.max && !(self.fault == DevFault::NoValueCheck && idn == ATTR_ICC_LEVEL) {
            return qr::INVALID_VALUE;
        }
        if idn == ATTR_MAX_NUM_RTT && self.tasks.iter().any(|t| !t.outstanding.is_empty() || t.cmd.flag_w()) {
            // 10.7.13 rule 2: may be set only when the command queues of all logical units are empty
            return qr::GENERAL_FAILURE;
        }
        if !(self.fault == DevFault::AttrNoStore && idn == ATTR_ICC_LEVEL) {
            self.attrs.insert(idn, v);
        }
        if a.acc == AAcc::WriteOnce {
            self.written.insert((1, idn), true);
        }
        r.set_q_value(v);
        qr::SUCCESS
    }

    fn descriptor(&self, idn: u8, idx: u8) -> Result<Vec<u8>, u8> {
        let nlu = self.cfg.lus.iter().filter(|l| l.enabled).count() as u8;
        match idn {
            didn::DEVICE if idx == 0 => Ok(device_desc(self.cfg.rev, nlu)),
            didn::CONFIG if (idx as usize) < 4 => Ok(self.config_desc[idx as usize].clone()),
            didn::CONFIG => Err(qr::INVALID_INDEX),
            didn::UNIT => {
                if (idx as usize) < self.cfg.lus.len() {
                    Ok(unit_desc(idx, &self.cfg.lus[idx as usize]))
                } else if idx == WLUN_RPMB {
                    let mut d = unit_desc(idx, &LuCfg { enabled: true, blocks: 16 });
                    d[1] = didn::UNIT;
                    Ok(d)
                } else {
                    Err(qr::INVALID_INDEX)
                }
            }
            didn::INTERCONNECT if idx == 0 => Ok(interconnect_desc(self.cfg.rev)),
            didn::STRING => match idx {
                1 => Ok(string_desc(NAME_MFR)),
                2 => Ok(string_desc(NAME_PRODUCT)),
                _ => Err(qr::INVALID_INDEX),
            },
            didn::GEOMETRY if idx == 0 => Ok(geometry_desc(self.cfg.lus.iter().map(|l| l.blocks).sum())),
            didn::POWER if idx == 0 => Ok(power_desc()),
            didn::HEALTH if idx == 0 => Ok(health_desc()),
            didn::DEVICE | didn::INTERCONNECT | didn::GEOMETRY | didn::POWER | didn::HEALTH => Err(qr::INVALID_INDEX),
            i if desc_reserved(i) => Err(qr::INVALID_IDN),
            _ => Err(qr::GENERAL_FAILURE),
        }
    }

    fn q_read_desc(&mut self, idn: u8, idx: u8, sel: u8, u: &Upiu, r: &mut Upiu) -> u8 {
        if sel != 0 {
            return qr::INVALID_SELECTOR;
        }
        match self.descriptor(idn, idx) {
            Ok(mut d) => {
                if self.fault == DevFault::DescLen && idn == didn::DEVICE {
                    d[0] = 0x58;
                }
                if self.fault == DevFault::SpecVersion && idn == didn::DEVICE {
                    let other = if self.cfg.rev == Rev::V40 { Rev::V31 } else { Rev::V40 };
                    d[0x10..0x12].copy_from_slice(&other.spec_version().to_be_bytes());
                }
                let want = u.q_length() as usize;
                if want == 0 {
                    return qr::INVALID_LENGTH;
                }
                let n = want.min(d.len());
                r.data = d[..n].to_vec();
                r.dsl = n as u16;
                r.set_q_length(n as u16);
                qr::SUCCESS
            }
            Err(c) => c,
        }
    }

    fn q_write_desc(&mut self, idn: u8, idx: u8, sel: u8, u: &Upiu) -> u8 {
        if sel != 0 {
            return qr::INVALID_SELECTOR;
        }
        if idn == didn::CONFIG {
            if (idx as usize) >= 4 {
                return qr::INVALID_INDEX;
            }
            if self.attrs[&ATTR_CONFIG_LOCK] == 1 {
                return qr::NOT_WRITEABLE;
            }
            if u.q_length() as usize != self.config_desc[idx as usize].len() || u.dsl != u.q_length() {
                return qr::INVALID_LENGTH;
            }
            self.config_desc[idx as usize] = u.data[..u.dsl as usize].to_vec();
            return qr::SUCCESS;
        }
        match self.descriptor(idn, idx) {
            Ok(_) => qr::NOT_WRITEABLE,
            Err(c) => c,
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- command (10.7.1, clause 11)
    fn lun_kind(&self, lun: u8) -> LunKind {
        if WLUNS.contains(&lun) {
            LunKind::Well(lun)
        } else if (lun as usize) < self.cfg.lus.len() && self.cfg.lus[lun as usize].enabled {
            LunKind::Unit(lun as usize)
        } else {
            LunKind::Bad
        }
    }

    fn respond(&mut self, t: Ps, cmd: &Upiu, status: u8, key: u8, a: (u8, u8), o: bool, uf: bool, residual: u32) {
        let sn = if status == upiu::ST_CHECK { Some(scsi::sense(key, a)) } else { None };
        let (o, uf) = if self.fault == DevFault::ResidualBoth && (o || uf) { (true, true) } else { (o, uf) };
        let residual = if self.fault == DevFault::ResidualOff && uf && residual > 0 { residual - 1 } else { residual };
        let status = if self.fault == DevFault::StatusBogus && self.stats.commands == 3 { 0x0a } else { status };
        let sn = if self.fault == DevFault::SenseMissing && status == upiu::ST_CHECK { None } else { sn };
        let mut r = Upiu::response(cmd, status, o, uf, residual, sn.as_ref());
        if let Some(e) = self.resp_ehs.take() {
            r.ehs_len = (e.len() / 32) as u8;
            r.ehs = e;
        }
        match self.fault {
            DevFault::DevInfoBit => r.dev_info = 0x80,
            DevFault::ResponseDd => r.b0 |= 0x40,
            DevFault::ResponseTag if self.stats.commands == 3 => r.tag ^= 0x10,
            _ => {}
        }
        if status == upiu::ST_CHECK {
            self.stats.check_conditions += 1;
            if let LunKind::Unit(l) = self.lun_kind(cmd.lun) {
                self.lus[l].last_sense = sn;
            }
        }
        self.emit(t, r);
    }

    /// A RESPONSE UPIU with SCSI status GOOD: `respond` builds sense data for CHECK CONDITION only, so the sense key and ASC of a GOOD status are not
    /// arguments (they would be dead parameters).
    fn respond_good(&mut self, t: Ps, cmd: &Upiu, o: bool, uf: bool, residual: u32) {
        self.respond(t, cmd, upiu::ST_GOOD, 0, asc::NONE, o, uf, residual);
    }

    fn check(&mut self, t: Ps, cmd: &Upiu, key: u8, a: (u8, u8)) {
        self.respond(t, cmd, upiu::ST_CHECK, key, a, false, false, 0);
    }

    fn command(&mut self, t: Ps, u: &Upiu) {
        self.stats.commands += 1;
        self.rpmb.d = self.rpmb_defect();
        self.rpmb.now = t;
        let l = self.cfg.lat;
        let start = (t + l.cmd).max(self.busy_until);
        // 10.7.10: an incorrect Command Set Type is answered with a RESPONSE UPIU whose Data Segment is empty
        if u.cmd_set_type() != 0 {
            let mut r = Upiu::response(u, upiu::ST_CHECK, false, false, 0, None);
            r.b6 = upiu::RESP_FAILURE;
            if self.fault == DevFault::CmdSetData {
                r.dsl = 4;
                r.data = vec![0; 4];
            }
            self.emit(start, r);
            return;
        }
        let cdb = u.cdb();
        let opc = cdb[0];
        let kind = self.lun_kind(u.lun);
        if kind == LunKind::Bad {
            self.check(start, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
            return;
        }
        // unit attention (10.8.9, Table 10.67)
        let uac = match kind {
            LunKind::Unit(1) if self.fault == DevFault::NoUaLu1 && self.stats.resets == 0 => false,
            LunKind::Unit(i) => self.lus[i].uac,
            LunKind::Well(w) => *self.wl_uac.get(&w).unwrap_or(&false),
            LunKind::Bad => false,
        };
        let exempt = matches!(opc, op::INQUIRY | op::REPORT_LUNS | op::REQUEST_SENSE) && !(self.fault == DevFault::UaOnInquiry && opc == op::INQUIRY);
        if uac && !exempt {
            if self.fault != DevFault::UaSticky {
                self.clear_uac(kind);
            }
            self.check(start, u, sk::UNIT_ATTENTION, asc::POWER_ON_RESET);
            return;
        }
        // power modes (Table 7.4, 7.6): in Sleep / PowerDown only the Device W-LUN takes START STOP UNIT and REQUEST SENSE
        if matches!(self.power_mode, pm::SLEEP | pm::POWERDOWN) && opc != op::REQUEST_SENSE && !(u.lun == WLUN_DEVICE && opc == op::START_STOP_UNIT) {
            self.check(start, u, sk::NOT_READY, asc::NONE);
            return;
        }
        if let LunKind::Well(w) = kind {
            let allowed: &[u8] = match w {
                WLUN_REPORT => &[op::INQUIRY, op::REQUEST_SENSE, op::REPORT_LUNS],
                WLUN_DEVICE => &[op::INQUIRY, op::REQUEST_SENSE, op::TEST_UNIT_READY, op::START_STOP_UNIT, op::FORMAT_UNIT, op::REPORT_LUNS],
                WLUN_BOOT => &[op::INQUIRY, op::REQUEST_SENSE, op::TEST_UNIT_READY, op::READ6, op::READ10, op::READ16, op::READ_BUFFER],
                _ => &[op::INQUIRY, op::REQUEST_SENSE, op::TEST_UNIT_READY, op::SECURITY_IN, op::SECURITY_OUT],
            };
            if !allowed.contains(&opc) {
                if self.fault == DevFault::WlunAccepts && w == WLUN_REPORT && opc == op::READ10 {
                    self.respond_good(start, u, false, u.flag_r(), u.edtl());
                    return;
                }
                self.check(start, u, sk::ILLEGAL_REQUEST, asc::INVALID_OPCODE);
                return;
            }
        }
        if !scsi::is_known(opc) {
            if self.fault == DevFault::UnsupportedOk {
                self.respond_good(start, u, false, false, 0);
                return;
            }
            self.check(start, u, sk::ILLEGAL_REQUEST, asc::INVALID_OPCODE);
            return;
        }
        match opc {
            op::READ6 | op::READ10 | op::READ16 => self.cmd_read(start, u, kind),
            op::WRITE6 | op::WRITE10 | op::WRITE16 => self.cmd_write(start, u, kind),
            op::INQUIRY => {
                let alloc = u16::from(cdb[3]) << 8 | u16::from(cdb[4]);
                let mut d = vec![0u8; 36];
                d[0] = if matches!(kind, LunKind::Well(_)) { 0x1e } else { 0x00 };
                d[2] = if self.fault == DevFault::InquiryVersion { 0x05 } else { 0x06 };
                d[3] = 0x02;
                d[4] = 31;
                d[7] = 0x02;
                d[8..16].copy_from_slice(NAME_MFR.as_bytes());
                d[16..25].copy_from_slice(NAME_PRODUCT.as_bytes());
                d[16 + 9..32].fill(b' ');
                d[32..36].copy_from_slice(b"1.00");
                d.truncate(36.min(alloc as usize));
                self.data_in_resp(start, u, d);
            }
            op::TEST_UNIT_READY | op::SEND_DIAGNOSTIC | op::PREFETCH10 | op::PREFETCH16 | op::VERIFY10 | op::SYNC_CACHE10 | op::SYNC_CACHE16 | op::FORMAT_UNIT => {
                self.respond_good(start, u, false, false, 0);
            }
            op::READ_CAPACITY10 | op::READ_CAPACITY16 => {
                let LunKind::Unit(i) = kind else {
                    self.check(start, u, sk::ILLEGAL_REQUEST, asc::INVALID_OPCODE);
                    return;
                };
                let last = self.cfg.lus[i].blocks - u64::from(self.fault != DevFault::CapacityOff);
                let d = if opc == op::READ_CAPACITY10 {
                    let mut d = Vec::new();
                    d.extend_from_slice(&(last.min(0xffff_ffff) as u32).to_be_bytes());
                    d.extend_from_slice(&BLOCK.to_be_bytes());
                    d
                } else {
                    let mut d = Vec::new();
                    d.extend_from_slice(&last.to_be_bytes());
                    d.extend_from_slice(&BLOCK.to_be_bytes());
                    d.resize(32, 0);
                    let alloc = u32::from_be_bytes([cdb[10], cdb[11], cdb[12], cdb[13]]) as usize;
                    d.truncate(alloc);
                    d
                };
                self.data_in_resp(start, u, d);
            }
            op::REPORT_LUNS => {
                let mut ents = Vec::new();
                // Table 11.21: 00h the logical units, 01h the well known logical units, 02h all of them; 03h - FFh are reserved
                if cdb[2] > 2 {
                    self.check(start, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
                    return;
                }
                for (i, lu) in self.cfg.lus.iter().enumerate() {
                    if lu.enabled && cdb[2] != 1 {
                        ents.push([0u8, i as u8, 0, 0, 0, 0, 0, 0]);
                    }
                }
                if matches!(cdb[2], 1 | 2) {
                    for w in WLUNS.iter().copied().take(if self.fault == DevFault::ReportLunsShort { 3 } else { 4 }) {
                        // Table 10.65: W-LUN addressing C1h followed by the W-LUN value
                        ents.push([0xc1, w & 0x7f, 0, 0, 0, 0, 0, 0]);
                    }
                }
                let mut d = ((ents.len() * 8) as u32).to_be_bytes().to_vec();
                d.extend_from_slice(&[0; 4]);
                for e in ents {
                    d.extend_from_slice(&e);
                }
                let alloc = u32::from_be_bytes([cdb[6], cdb[7], cdb[8], cdb[9]]) as usize;
                d.truncate(alloc);
                self.data_in_resp(start, u, d);
            }
            op::REQUEST_SENSE => {
                let s = match kind {
                    LunKind::Unit(i) if self.lus[i].uac => {
                        self.clear_uac(kind);
                        scsi::sense(sk::UNIT_ATTENTION, asc::POWER_ON_RESET)
                    }
                    LunKind::Well(w) if *self.wl_uac.get(&w).unwrap_or(&false) => {
                        self.clear_uac(kind);
                        scsi::sense(sk::UNIT_ATTENTION, asc::POWER_ON_RESET)
                    }
                    LunKind::Unit(i) => self.lus[i].last_sense.take().unwrap_or_else(|| scsi::sense(sk::NO_SENSE, asc::NONE)),
                    _ => scsi::sense(sk::NO_SENSE, asc::NONE),
                };
                let alloc = cdb[4] as usize;
                let mut d = s.to_vec();
                d.truncate(alloc);
                self.data_in_resp(start, u, d);
            }
            op::START_STOP_UNIT => self.cmd_ssu(start, u, kind),
            op::MODE_SENSE10 => {
                let mut d = vec![0u8; 8];
                d[1] = 6;
                self.data_in_resp(start, u, d);
            }
            op::SECURITY_IN | op::SECURITY_OUT => self.cmd_security(start, u),
            _ => self.respond_good(start, u, false, false, 0),
        }
    }

    fn clear_uac(&mut self, kind: LunKind) {
        match kind {
            LunKind::Unit(i) => self.lus[i].uac = false,
            LunKind::Well(w) => {
                self.wl_uac.insert(w, false);
            }
            LunKind::Bad => {}
        }
    }

    /// Reply with a short data buffer: one DATA IN UPIU (when there is data) and the RESPONSE (11.3.2.3).
    fn data_in_resp(&mut self, t: Ps, cmd: &Upiu, data: Vec<u8>) {
        let edtl = cmd.edtl() as usize;
        let n = data.len().min(edtl);
        let mut ts = t;
        if n > 0 && cmd.flag_r() {
            let d = Upiu::data_in(cmd, 0, &data[..n]);
            self.emit(ts, d);
            ts += 1;
        }
        let avail = data.len();
        let (o, uf, res) = if cmd.flag_r() && avail > edtl {
            (true, false, (avail - edtl) as u32)
        } else if cmd.flag_r() && avail < edtl {
            (false, true, (edtl - avail) as u32)
        } else {
            (false, false, 0)
        };
        self.respond_good(ts, cmd, o, uf, res);
    }

    fn rw_range(&mut self, t: Ps, u: &Upiu, i: usize) -> Option<(u64, u32)> {
        let cdb = u.cdb();
        let (lba, mut n) = scsi::rw_params(&cdb).unwrap_or((0, 0));
        if matches!(cdb[0], op::READ6 | op::WRITE6) && n == 0 {
            n = 256;
        }
        if matches!(cdb[0], op::READ6 | op::WRITE6) && cdb[4] == 0 {
            n = 256;
        }
        // GROUP NUMBER (READ / WRITE (10)): reserved values 10000b..11111b fail with ILLEGAL REQUEST (11.3.6.1)
        let group = if matches!(cdb[0], op::READ10 | op::WRITE10) { cdb[6] & 0x1f } else { 0 };
        if group >= 0x10 && self.fault != DevFault::NoGroupCheck {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
            return None;
        }
        if lba + u64::from(n) > self.cfg.lus[i].blocks && self.fault != DevFault::NoRangeCheck {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::LBA_RANGE);
            return None;
        }
        Some((lba, n))
    }

    fn cmd_read(&mut self, t: Ps, u: &Upiu, kind: LunKind) {
        let LunKind::Unit(i) = kind else {
            // Boot W-LUN: not mapped, 10.8.5 note
            self.check(t, u, sk::NOT_READY, asc::NONE);
            return;
        };
        let Some((lba, n)) = self.rw_range(t, u, i) else { return };
        self.stats.reads += 1;
        let edtl = u.edtl();
        let avail = n * BLOCK;
        let xfer = if u.flag_r() { avail.min(edtl) } else { 0 };
        let max_in = if self.fault == DevFault::DataInBig { 2 * (self.attrs[&ATTR_MAX_DATA_IN] as u32) * 512 } else { (self.attrs[&ATTR_MAX_DATA_IN] as u32) * 512 };
        let mut first = true;
        let mut chunks: Vec<(Ps, Upiu)> = Vec::new();
        let mut off = 0u32;
        let mut ts = t;
        while off < xfer {
            let c = (xfer - off).min(max_in);
            let mut bytes = Vec::with_capacity(c as usize);
            let mut p = off;
            while p < off + c {
                let blk = lba + u64::from(p / BLOCK);
                let d = self.lus[i].store.get(&blk).cloned().unwrap_or_else(|| vec![0; BLOCK as usize]);
                let from = (p % BLOCK) as usize;
                let take = ((off + c - p) as usize).min(BLOCK as usize - from);
                bytes.extend_from_slice(&d[from..from + take]);
                p += take as u32;
            }
            ts += self.cfg.lat.read_block * u64::from(c.div_ceil(BLOCK));
            if self.fault == DevFault::ReadFlip && first && !bytes.is_empty() {
                bytes[0] ^= 0x01;
            }
            let mut c = c;
            if self.fault == DevFault::DataInHalf && first && c > BLOCK / 2 {
                c = BLOCK / 2;
                bytes.truncate(c as usize);
            }
            let d = Upiu::data_in(u, off, &bytes);
            first = false;
            chunks.push((ts, d));
            off += c;
        }
        if self.fault == DevFault::DataInOffset && chunks.len() >= 2 {
            // the defect: the first two DATA IN UPIUs leave in the wrong order (the offsets do not follow each other)
            let (a, b) = (chunks[0].1.clone(), chunks[1].1.clone());
            chunks[0].1 = b;
            chunks[1].1 = a;
        }
        for (ts, d) in chunks {
            self.emit(ts, d);
        }
        let (o, uf, res) = if u.flag_r() && avail > edtl {
            (true, false, avail - edtl)
        } else if u.flag_r() && avail < edtl {
            (false, true, edtl - avail)
        } else {
            (false, false, 0)
        };
        self.busy_until = self.busy_until.max(ts);
        self.respond_good(ts + 1, u, o, uf, res);
    }

    fn cmd_write(&mut self, t: Ps, u: &Upiu, kind: LunKind) {
        let LunKind::Unit(i) = kind else {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::INVALID_OPCODE);
            return;
        };
        let Some((lba, n)) = self.rw_range(t, u, i) else { return };
        self.stats.writes += 1;
        if n > 0 && self.rpmb.write_protected(i, lba, u64::from(n)) {
            // 12.4.3.1 e: a write to a Secure Write Protect area with WPF = 1 is terminated with CHECK CONDITION, DATA PROTECT, WRITE PROTECTED
            self.check(t, u, sk::DATA_PROTECT, asc::WRITE_PROTECTED);
            return;
        }
        let edtl = u.edtl();
        let need = n * BLOCK;
        if n == 0 || !u.flag_w() {
            let (o, uf, res) = (false, false, 0);
            self.respond_good(t, u, o, uf, res);
            return;
        }
        let total = need.min(edtl);
        let task = Task { cmd: u.clone(), lun: u.lun, next_off: 0, edtl: total, outstanding: Vec::new(), buf: vec![0; total as usize], got: 0, mismatch: false, rpmb: false };
        self.tasks.push(task);
        let k = self.tasks.len() - 1;
        self.issue_rtts(t, k);
    }

    fn issue_rtts(&mut self, t: Ps, k: usize) {
        let max_rtt = if self.fault == DevFault::RttMany { usize::MAX } else { self.attrs[&ATTR_MAX_NUM_RTT] as usize };
        let max_out = (self.attrs[&ATTR_MAX_DATA_OUT] as u32) * 512;
        loop {
            let outstanding_all: usize = self.tasks.iter().map(|x| x.outstanding.len()).sum();
            let tk = &mut self.tasks[k];
            if tk.mismatch || tk.next_off >= tk.edtl || outstanding_all >= max_rtt {
                break;
            }
            let mut count = (tk.edtl - tk.next_off).min(max_out);
            if self.fault == DevFault::RttHalf && tk.next_off == 0 && count > BLOCK {
                count = BLOCK / 2;
            }
            if self.fault == DevFault::RttBig && tk.next_off == 0 {
                count = (tk.edtl - tk.next_off).min(2 * max_out);
            }
            let r = Upiu::rtt(&tk.cmd, tk.next_off, count);
            tk.outstanding.push((tk.next_off, count));
            tk.next_off += count;
            self.stats.rtts += 1;
            self.emit(t, r);
        }
    }

    fn data_out(&mut self, t: Ps, u: &Upiu) {
        let Some(k) = self.tasks.iter().position(|x| x.cmd.tag == u.tag && x.lun == u.lun) else { return };
        let (off, cnt) = (u.buf_offset(), u.xfer_count());
        let tk = &mut self.tasks[k];
        let pos = tk.outstanding.iter().position(|&(o, c)| o == off && c == cnt && u.dsl as u32 == c);
        match pos {
            Some(p) if !tk.mismatch => {
                tk.outstanding.remove(p);
                tk.buf[off as usize..(off + cnt) as usize].copy_from_slice(&u.data[..cnt as usize]);
                tk.got += cnt;
            }
            _ => {
                tk.mismatch = true;
                if !tk.outstanding.is_empty() {
                    tk.outstanding.remove(0);
                }
            }
        }
        self.issue_rtts(t + self.cfg.lat.cmd, k);
        if self.fault == DevFault::ResponseEarly && self.tasks[k].got > 0 && !self.tasks[k].outstanding.is_empty() && !self.tasks[k].mismatch {
            let tk = self.tasks.remove(k);
            let cmd = tk.cmd.clone();
            self.respond_good(t + self.cfg.lat.cmd, &cmd, false, false, 0);
            self.issue_waiting_rtts(t + self.cfg.lat.cmd);
            return;
        }
        let tk = &self.tasks[k];
        if tk.outstanding.is_empty() && (tk.mismatch || tk.got >= tk.edtl) {
            let tk = self.tasks.remove(k);
            self.finish_write(t, tk);
        }
        self.issue_waiting_rtts(t + self.cfg.lat.cmd);
    }

    /// A READY TO TRANSFER slot is free again (a DATA OUT UPIU answered one, or its task ended): the writes that waited for one, oldest first, get theirs
    /// (10.7.13 rule 2 bounds the number outstanding, it does not let a write wait for ever).
    fn issue_waiting_rtts(&mut self, t: Ps) {
        for k in 0..self.tasks.len() {
            self.issue_rtts(t, k);
        }
    }

    fn finish_write(&mut self, t: Ps, tk: Task) {
        let cmd = tk.cmd.clone();
        if tk.mismatch {
            let mut sn = scsi::sense(sk::ABORTED_COMMAND, asc::NONE);
            sn[2] = sk::ABORTED_COMMAND;
            let mut r = Upiu::response(&cmd, upiu::ST_CHECK, false, false, 0, Some(&sn));
            if self.fault != DevFault::NoDFlag {
                r.flags |= 0x10; // Flags.D
            }
            self.stats.check_conditions += 1;
            self.emit(t + self.cfg.lat.cmd, r);
            return;
        }
        if tk.rpmb && cmd.ehs_len != 0 {
            let Some(mut m) = crate::rpmb::adv_from_ehs(&cmd.ehs, Vec::new()) else { return };
            m.data = tk.buf.clone();
            let o = self.rpmb.adv_request(&m);
            self.adv_respond(t + self.cfg.lat.write_block, &cmd, o, false);
            return;
        }
        if tk.rpmb {
            let frames: Vec<crate::rpmb::Frame> = tk.buf.chunks_exact(crate::rpmb::FRAME).map(|c| { let mut f = crate::rpmb::frame(); f.copy_from_slice(c); f }).collect();
            self.rpmb.request(&frames);
            self.respond_good(t + self.cfg.lat.write_block, &cmd, false, false, 0);
            return;
        }
        let LunKind::Unit(i) = self.lun_kind(cmd.lun) else { return };
        let (lba, n) = {
            let cdb = cmd.cdb();
            let (l, mut n) = scsi::rw_params(&cdb).unwrap_or((0, 0));
            if matches!(cdb[0], op::WRITE6) && cdb[4] == 0 {
                n = 256;
            }
            (l, n)
        };
        for b in 0..n {
            let from = (b * BLOCK) as usize;
            if from + BLOCK as usize <= tk.buf.len() {
                self.lus[i].store.insert(lba + u64::from(b), tk.buf[from..from + BLOCK as usize].to_vec());
            }
        }
        let done = t + self.cfg.lat.write_block * u64::from(n);
        let edtl = cmd.edtl();
        let need = n * BLOCK;
        let (o, uf, res) = if edtl > need { (false, true, edtl - need) } else if edtl < need { (true, false, need - edtl) } else { (false, false, 0) };
        self.respond_good(done, &cmd, o, uf, res);
    }

    fn cmd_ssu(&mut self, t: Ps, u: &Upiu, kind: LunKind) {
        let cdb = u.cdb();
        let pc = cdb[4] >> 4;
        let start = cdb[4] & 1 != 0;
        let immed = cdb[1] & 1 != 0;
        let LunKind::Well(WLUN_DEVICE) = kind else {
            // other logical units: start / stop the LU, the power condition may be ignored (7.4.2)
            self.respond_good(t, u, false, false, 0);
            return;
        };
        let target = match pc {
            1 => Some((pm::PRE_ACTIVE, pm::ACTIVE)),
            2 => Some((pm::PRE_SLEEP, pm::SLEEP)),
            3 => Some((pm::PRE_POWERDOWN, pm::POWERDOWN)),
            _ => None,
        };
        let _ = start;
        // Table 7.5: power condition 4h (UFS-DeepSleep) is accepted in Active and UFS-Sleep, with IMMED = 0 only (7.4.1.10.11)
        if pc == 4 && !immed && matches!(self.power_mode, pm::ACTIVE | pm::IDLE | pm::SLEEP) {
            let done = t + self.cfg.lat.ssu;
            self.respond_good(done, u, false, false, 0);
            self.pending_deep = Some(done);
            return;
        }
        if self.fault == DevFault::SsuAcceptsAll && pc > 3 {
            self.respond_good(t, u, false, false, 0);
            return;
        }
        let ok = matches!((self.power_mode, pc), (pm::ACTIVE | pm::IDLE, 1..=3) | (pm::SLEEP, 1..=3) | (pm::POWERDOWN, 1 | 3));
        let Some((pre, post)) = target.filter(|_| ok) else {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
            return;
        };
        if self.fault == DevFault::SsuNoEffect {
            self.respond_good(t, u, false, false, 0);
            return;
        }
        // 7.4.1.10.11: IMMED = 0: the response is sent when the target power mode is reached
        let done = t + self.cfg.lat.ssu;
        self.power_mode = pre;
        self.attrs.insert(ATTR_CURRENT_POWER_MODE, u64::from(pre));
        self.pm_done_at = Some((done, post));
        self.busy_until = self.busy_until.max(done);
        let when = if immed { t } else { done };
        self.respond_good(when, u, false, false, 0);
    }

    fn rpmb_defect(&self) -> crate::rpmb::Defect {
        let f = self.fault;
        crate::rpmb::Defect {
            mac_bad: f == DevFault::RpmbMacBad,
            counter_stuck: f == DevFault::RpmbCounterStuck,
            nonce_lost: f == DevFault::RpmbNonceLost,
            accepts_bad_mac: f == DevFault::RpmbAcceptsBadMac,
            accepts_stale_counter: f == DevFault::RpmbAcceptsStale,
            no_address_check: f == DevFault::RpmbNoAddressCheck,
            key_twice: f == DevFault::RpmbKeyTwice,
            read_stale: f == DevFault::RpmbReadStale,
            swp_accepts_invalid: f == DevFault::RpmbSwpAcceptsInvalid,
            swp_read_wrong: f == DevFault::RpmbSwpReadWrong,
            swp_not_enforced: f == DevFault::RpmbSwpNotEnforced,
            swp_ptype_kept: f == DevFault::RpmbSwpPtypeKept,
            purge_instant: f == DevFault::RpmbPurgeInstant,
            purge_auth_allowed: f == DevFault::RpmbPurgeAuthAllowed,
        }
    }

    /// SECURITY PROTOCOL OUT / IN on the RPMB well known logical unit (12.4.6, 12.4.7): requests go in with OUT, responses come out with IN.
    fn cmd_security(&mut self, t: Ps, u: &Upiu) {
        let cdb = u.cdb();
        let len = u32::from_be_bytes([cdb[6], cdb[7], cdb[8], cdb[9]]);
        // a request of the mode the device is not configured for is answered with ILLEGAL REQUEST (12.4.1); the Advanced request carries its message in the EHS
        let adv_req = u.ehs_len != 0;
        let adv = if self.fault == DevFault::RpmbModeAccepted { adv_req } else { self.cfg.rpmb_adv };
        // the SECURITY PROTOCOL must be ECh (JEDEC UFS), the protocol specific field 0001h (RPMB region 0), the length a multiple of 512 (4 KB in Advanced mode)
        let unit = if adv { 4096 } else { 512 };
        if cdb[1] != 0xec || cdb[2] != 0 || cdb[3] != 1 || len % unit != 0 {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
            return;
        }
        if adv_req != adv {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
            return;
        }
        if adv {
            self.cmd_security_adv(t, u, len);
            return;
        }
        if cdb[0] == op::SECURITY_IN {
            let mut d: Vec<u8> = self.rpmb.resp.iter().flat_map(|f| f.iter().copied()).collect();
            d.truncate(len as usize);
            self.data_in_resp(t, u, d);
            return;
        }
        let total = len.min(u.edtl());
        if !u.flag_w() || total == 0 {
            self.respond_good(t, u, false, false, 0);
            return;
        }
        let task = Task { cmd: u.clone(), lun: u.lun, next_off: 0, edtl: total, outstanding: Vec::new(), buf: vec![0; total as usize], got: 0, mismatch: false, rpmb: true };
        self.tasks.push(task);
        let k = self.tasks.len() - 1;
        self.issue_rtts(t, k);
    }

    /// Advanced RPMB (12.4.5, 12.4.7.4): the request message is in the EHS of the COMMAND UPIU, data travels in DATA OUT / DATA IN, the response
    /// message comes back in the EHS of the RESPONSE UPIU.
    fn cmd_security_adv(&mut self, t: Ps, u: &Upiu, len: u32) {
        let cdb = u.cdb();
        let Some(mut m) = crate::rpmb::adv_from_ehs(&u.ehs, Vec::new()) else {
            self.check(t, u, sk::ILLEGAL_REQUEST, asc::INVALID_FIELD_CDB);
            return;
        };
        if cdb[0] == op::SECURITY_IN {
            let o = self.rpmb.adv_request(&m);
            self.adv_respond(t, u, o, true);
            return;
        }
        let total = len.min(u.edtl());
        if total == 0 || !u.flag_w() {
            m.data = Vec::new();
            let o = self.rpmb.adv_request(&m);
            self.adv_respond(t + self.cfg.lat.write_block, u, o, false);
            return;
        }
        let task = Task { cmd: u.clone(), lun: u.lun, next_off: 0, edtl: total, outstanding: Vec::new(), buf: vec![0; total as usize], got: 0, mismatch: false, rpmb: true };
        self.tasks.push(task);
        let k = self.tasks.len() - 1;
        self.issue_rtts(t, k);
    }

    /// Deliver an Advanced RPMB response message: DATA IN for a read, the meta information and MAC in the EHS of the RESPONSE.
    fn adv_respond(&mut self, t: Ps, u: &Upiu, o: crate::rpmb::Msg, data_in: bool) {
        let mut e = crate::rpmb::adv_ehs(&o);
        if self.fault == DevFault::RpmbAdvEhsBad {
            e[0] = 3;
        }
        self.resp_ehs = Some(e);
        if data_in && !o.data.is_empty() {
            self.data_in_resp(t, u, o.data);
        } else {
            self.respond_good(t, u, false, false, 0);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- task management (10.7.6, 10.9.8)
    fn tm(&mut self, t: Ps, u: &Upiu) {
        self.stats.tms += 1;
        let func = u.tm_func();
        let lun = (u.tm_p(0) & 0xff) as u8;
        let tag = (u.tm_p(1) & 0xff) as u8;
        let kind = self.lun_kind(lun);
        if !tmf::ALL.contains(&func) && self.fault == DevFault::TmNoAnswer {
            return;
        }
        let service = if !tmf::ALL.contains(&func) {
            tmf::SR_FAILED
        } else if kind == LunKind::Bad {
            tmf::SR_INCORRECT_LUN
        } else {
            match func {
                tmf::ABORT_TASK => {
                    if self.fault != DevFault::TmAbortNoStop {
                        self.tasks.retain(|x| !(x.lun == lun && x.cmd.tag == tag));
                    }
                    tmf::SR_COMPLETE
                }
                tmf::ABORT_TASK_SET | tmf::CLEAR_TASK_SET => {
                    self.tasks.retain(|x| x.lun != lun);
                    tmf::SR_COMPLETE
                }
                tmf::LU_RESET => {
                    self.lu_reset(lun);
                    tmf::SR_COMPLETE
                }
                tmf::QUERY_TASK => {
                    if self.tasks.iter().any(|x| x.lun == lun && x.cmd.tag == tag) && self.fault != DevFault::TmQueryWrong { tmf::SR_SUCCEEDED } else { tmf::SR_COMPLETE }
                }
                _ => {
                    if self.tasks.iter().any(|x| x.lun == lun) { tmf::SR_SUCCEEDED } else { tmf::SR_COMPLETE }
                }
            }
        };
        let r = Upiu::tm_resp(u, service);
        self.emit(t + self.cfg.lat.tm, r);
        if self.fault == DevFault::TmAbortNoStop && func == tmf::ABORT_TASK {
            // the defect: the task is not aborted and completes as if nothing had happened
            if let Some(p) = self.tasks.iter().position(|x| x.lun == lun && x.cmd.tag == tag) {
                let tk = self.tasks.remove(p);
                self.respond_good(t + self.cfg.lat.tm + PS_US, &tk.cmd, false, false, 0);
            }
        }
    }

    pub fn outstanding_tasks(&self) -> usize {
        self.tasks.len()
    }
    pub fn flag(&self, idn: u8) -> bool {
        self.flags.get(&idn).copied().unwrap_or(false)
    }
    pub fn attr(&self, idn: u8) -> u64 {
        self.attrs.get(&idn).copied().unwrap_or(0)
    }
    pub fn block(&self, lu: usize, blk: u64) -> Vec<u8> {
        self.lus[lu].store.get(&blk).cloned().unwrap_or_else(|| vec![0; BLOCK as usize])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LunKind {
    Unit(usize),
    Well(u8),
    Bad,
}
