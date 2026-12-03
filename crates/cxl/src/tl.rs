// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.cache and CXL.mem transaction layer checker (CXL-CA*, CXL-CM*): opcode encodings, request / response mappings, buried cache state rules, snoop rules, Tag and
//! CQID matching and the Back-Invalidate channel, judged from the messages both directions carry (decoded from the 68B and 256B flits).

use crate::flex::Dir;
use crate::msg::{Kind, Msg};
use crate::mutation::skip;
use crate::report::Reporter;
use crate::rules::Rule;
use std::collections::HashMap;

/// Opcodes of the message classes.
pub mod opc {
    // D2H requests (Table 3-22)
    pub const RD_CURR: u8 = 1;
    pub const RD_OWN: u8 = 2;
    pub const RD_SHARED: u8 = 3;
    pub const RD_ANY: u8 = 4;
    pub const RD_OWN_NO_DATA: u8 = 5;
    pub const ITOMWR: u8 = 6;
    pub const WRCUR: u8 = 7;
    pub const CLFLUSH: u8 = 8;
    pub const CLEAN_EVICT: u8 = 9;
    pub const DIRTY_EVICT: u8 = 10;
    pub const CLEAN_EVICT_NO_DATA: u8 = 11;
    pub const WOWRINV: u8 = 12;
    pub const WOWRINVF: u8 = 13;
    pub const WRINV: u8 = 14;
    pub const CACHE_FLUSHED: u8 = 16;
    // D2H responses (Table 3-25)
    pub const RSP_SHITSE: u8 = 1;
    pub const RSP_IHITI: u8 = 4;
    pub const RSP_IHITSE: u8 = 5;
    pub const RSP_VHITV: u8 = 6;
    pub const RSP_SFWDM: u8 = 7;
    pub const RSP_IFWDM: u8 = 15;
    pub const RSP_VFWDV: u8 = 22;
    // H2D requests
    pub const SNP_DATA: u8 = 1;
    pub const SNP_INV: u8 = 2;
    pub const SNP_CUR: u8 = 3;
    // H2D responses (Table 3-27)
    pub const WRITE_PULL: u8 = 1;
    pub const GO: u8 = 4;
    pub const GO_WRITE_PULL: u8 = 5;
    pub const EXT_CMP: u8 = 6;
    pub const GO_WRITE_PULL_DROP: u8 = 8;
    pub const FAST_GO_WRITE_PULL: u8 = 13;
    pub const GO_ERR_WRITE_PULL: u8 = 15;
    // cache state of a GO (Table 3-20)
    pub const ST_I: u16 = 3;
    pub const ST_S: u16 = 1;
    pub const ST_E: u16 = 2;
    pub const ST_M: u16 = 6;
    pub const ST_ERR: u16 = 4;
    // M2S Req (Table 3-35)
    pub const MEM_INV: u8 = 0;
    pub const MEM_RD: u8 = 1;
    pub const MEM_RD_DATA: u8 = 2;
    pub const MEM_RD_FWD: u8 = 3;
    pub const MEM_WR_FWD: u8 = 4;
    pub const MEM_SPEC_RD: u8 = 8;
    pub const MEM_INV_NT: u8 = 9;
    pub const MEM_CLN_EVCT: u8 = 10;
    // M2S RwD (Table 3-41)
    pub const MEM_WR: u8 = 1;
    pub const MEM_WR_PTL: u8 = 2;
    pub const BI_CONFLICT: u8 = 4;
    pub const MEM_RD_FILL: u8 = 5;
    // S2M NDR (Table 3-50)
    pub const CMP: u8 = 0;
    pub const CMP_S: u8 = 1;
    pub const CMP_E: u8 = 2;
    pub const CMP_M: u8 = 3;
    pub const BI_CONFLICT_ACK: u8 = 4;
    // S2M DRS (Table 3-53)
    pub const MEM_DATA: u8 = 0;
    pub const MEM_DATA_NXM: u8 = 1;
    // BISnp / BIRsp (Tables 3-47, 3-45)
    pub const BISNP_CUR: u8 = 0;
    pub const BISNP_DATA: u8 = 1;
    pub const BISNP_INV: u8 = 2;
    pub const BIRSP_I: u8 = 0;
    pub const BIRSP_S: u8 = 1;
    pub const BIRSP_E: u8 = 2;
    // metadata and snoop type
    pub const MF_META0: u8 = 0;
    pub const MF_EMS: u8 = 1;
    pub const MF_NOOP: u8 = 3;
    pub const MV_I: u8 = 0;
    pub const MV_A: u8 = 2;
    pub const MV_S: u8 = 3;
    pub const SNP_NOOP: u8 = 0;
    pub const SNPT_DATA: u8 = 1;
    pub const SNPT_CUR: u8 = 2;
    pub const SNPT_INV: u8 = 3;
}

use opc::*;

/// Cache states of a buried line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CState {
    I,
    S,
    E,
    M,
}

/// H2D response classes of Table 3-23 (a GO is split by the state it carries).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RspClass {
    WritePull,
    GoWritePull,
    ExtCmp,
    GoWritePullDrop,
    FastGoWritePull,
    GoErrWritePull,
    GoErr,
    GoI,
    GoS,
    GoE,
    GoM,
}

pub fn rsp_class(m: &Msg) -> Option<RspClass> {
    Some(match m.op {
        WRITE_PULL => RspClass::WritePull,
        GO => match m.rsp_data & 0xF {
            ST_I => RspClass::GoI,
            ST_S => RspClass::GoS,
            ST_E => RspClass::GoE,
            ST_M => RspClass::GoM,
            ST_ERR => RspClass::GoErr,
            _ => return None,
        },
        GO_WRITE_PULL => RspClass::GoWritePull,
        EXT_CMP => RspClass::ExtCmp,
        GO_WRITE_PULL_DROP => RspClass::GoWritePullDrop,
        FAST_GO_WRITE_PULL => RspClass::FastGoWritePull,
        GO_ERR_WRITE_PULL => RspClass::GoErrWritePull,
        _ => return None,
    })
}

/// Table 3-23: the H2D responses a D2H request may receive.
pub fn allowed_rsp(req: u8) -> &'static [RspClass] {
    use RspClass::*;
    match req {
        RD_CURR => &[],
        RD_OWN => &[GoErr, GoI, GoE, GoM],
        RD_SHARED => &[GoErr, GoI, GoS],
        RD_ANY => &[GoErr, GoI, GoS, GoE, GoM],
        RD_OWN_NO_DATA => &[GoErr, GoE],
        ITOMWR | WRCUR | DIRTY_EVICT => &[GoWritePull, GoErrWritePull],
        CLFLUSH => &[GoErr, GoI],
        CLEAN_EVICT => &[GoWritePull, GoWritePullDrop],
        CLEAN_EVICT_NO_DATA | CACHE_FLUSHED => &[GoI],
        WOWRINV | WOWRINVF => &[ExtCmp, FastGoWritePull, GoErrWritePull],
        WRINV => &[WritePull, GoErr, GoI],
        _ => &[],
    }
}

/// Table 3-26: the D2H responses to an H2D snoop.
pub fn allowed_snoop_rsp(snp: u8) -> &'static [u8] {
    match snp {
        SNP_DATA => &[RSP_IHITI, RSP_SHITSE, RSP_SFWDM, RSP_IFWDM],
        SNP_INV => &[RSP_IHITI, RSP_IHITSE, RSP_IFWDM],
        SNP_CUR => &[RSP_IHITI, RSP_VHITV, RSP_SHITSE, RSP_SFWDM, RSP_IFWDM, RSP_VFWDV],
        _ => &[],
    }
}

/// Table 3-28: may a D2H request be issued for a line buried in `s`?
pub fn buried_ok(op: u8, s: CState) -> bool {
    use CState::*;
    match op {
        RD_CURR | RD_OWN | RD_SHARED | RD_ANY | ITOMWR | WRCUR | CLFLUSH | WOWRINV | WOWRINVF | WRINV | CACHE_FLUSHED => s == I,
        RD_OWN_NO_DATA => s == S || s == I,
        CLEAN_EVICT => s == E,
        DIRTY_EVICT => s == M,
        CLEAN_EVICT_NO_DATA => s == E || s == S,
        _ => false,
    }
}

pub fn is_d2h_req(op: u8) -> bool {
    matches!(op, 1..=14 | 16)
}

pub fn is_d2h_rsp(op: u8) -> bool {
    matches!(op, RSP_SHITSE | RSP_IHITI | RSP_IHITSE | RSP_VHITV | RSP_SFWDM | RSP_IFWDM | RSP_VFWDV)
}

pub fn is_h2d_rsp(op: u8) -> bool {
    matches!(op, WRITE_PULL | GO | GO_WRITE_PULL | EXT_CMP | GO_WRITE_PULL_DROP | FAST_GO_WRITE_PULL | GO_ERR_WRITE_PULL)
}

fn is_evict(op: u8) -> bool {
    matches!(op, CLEAN_EVICT | DIRTY_EVICT | CLEAN_EVICT_NO_DATA)
}

fn is_write_req(op: u8) -> bool {
    matches!(op, ITOMWR | WRCUR | WOWRINV | WOWRINVF | WRINV)
}

/// The expected responses of an M2S request: the NDR opcodes that may answer it and whether a DRS answers it.
#[derive(Clone, Copy, Debug)]
struct Expect {
    ndr: &'static [u8],
    drs: bool,
}

/// Table 3-39 / 3-42 (and 3.6 for HDM-H, where a read is answered by MemData only): `None` for a combination the tables do not list.
fn usage(kind: Kind, op: u8, mf: u8, mv: u8, snp: u8, hdm_h: bool) -> Option<Expect> {
    let meta0 = mf == MF_META0;
    let noop = mf == MF_NOOP;
    match kind {
        Kind::M2sReq => match op {
            MEM_RD => {
                if meta0 && mv == MV_A && snp == SNPT_INV {
                    Some(Expect { ndr: &[CMP_E], drs: true })
                } else if meta0 && mv == MV_S && snp == SNPT_DATA {
                    Some(Expect { ndr: &[CMP_S, CMP_E], drs: true })
                } else if noop && matches!(snp, SNPT_CUR | SNPT_INV | SNP_NOOP) {
                    Some(Expect { ndr: if hdm_h { &[] } else { &[CMP] }, drs: true })
                } else {
                    None
                }
            }
            MEM_INV | MEM_INV_NT => {
                if meta0 && mv == MV_A && snp == SNPT_INV {
                    Some(Expect { ndr: &[CMP_E], drs: false })
                } else if op == MEM_INV && meta0 && mv == MV_I && snp == SNPT_INV {
                    Some(Expect { ndr: &[CMP], drs: false })
                } else {
                    None
                }
            }
            MEM_RD_DATA => {
                if noop && snp == SNPT_DATA {
                    Some(Expect { ndr: &[CMP_S, CMP_E], drs: true })
                } else {
                    None
                }
            }
            MEM_CLN_EVCT => {
                if meta0 && mv == MV_I && snp == SNP_NOOP {
                    Some(Expect { ndr: &[CMP], drs: false })
                } else {
                    None
                }
            }
            MEM_SPEC_RD | MEM_RD_FWD | MEM_WR_FWD => Some(Expect { ndr: &[], drs: false }),
            _ => None,
        },
        Kind::M2sRwd => match op {
            MEM_WR | MEM_WR_PTL => {
                let ok = (meta0 && mv == MV_I && snp == SNP_NOOP && op == MEM_WR)
                    || (meta0 && mv == MV_A && snp == SNP_NOOP && op == MEM_WR)
                    || (meta0 && mv == MV_I && snp == SNPT_INV)
                    || (noop && matches!(snp, SNP_NOOP | SNPT_INV));
                if ok { Some(Expect { ndr: &[CMP], drs: false }) } else { None }
            }
            BI_CONFLICT => Some(Expect { ndr: &[BI_CONFLICT_ACK], drs: false }),
            _ => None,
        },
        _ => None,
    }
}

/// Configuration of the transaction layer checker.
#[derive(Clone, Debug)]
pub struct TlCfg {
    /// 256B Flit mode (BISnp / BIRsp exist).
    pub f256: bool,
    /// The device's HDM is HDM-H (a Type 3 device without DCOH): reads are answered by MemData only.
    pub hdm_h: bool,
    /// Host physical address ranges that exist as HDM (an address outside every range is non-existent memory); empty: every address exists.
    pub hdm_ranges: Vec<(u64, u64)>,
    /// A single logical device (LD-ID 0).
    pub sld: bool,
    /// TEE Security Protocol enabled: the TEE variants of the opcodes are used.
    pub tsp: bool,
}

impl Default for TlCfg {
    fn default() -> Self {
        TlCfg { f256: false, hdm_h: true, hdm_ranges: vec![], sld: true, tsp: false }
    }
}

#[derive(Clone, Debug)]
struct D2hReq {
    op: u8,
    addr: u64,
    go_seen: bool,
    data_seen: u8,
    pull_uqid: Option<u16>,
    extcmp_pending: bool,
}

#[derive(Clone, Debug)]
struct Snoop {
    op: u8,
    addr: u64,
    rsp_seen: bool,
    rsp_op: u8,
}

#[derive(Clone, Debug)]
struct MemReq {
    kind: Kind,
    op: u8,
    addr: u64,
    exp: Option<Expect>,
    ndr_seen: bool,
    drs_seen: bool,
    nxm: bool,
}

pub struct TlChecker {
    pub r: Reporter,
    pub cfg: TlCfg,
    d2h: HashMap<u16, D2hReq>,
    snoops: HashMap<u16, Snoop>,
    lines: HashMap<u64, CState>,
    mem: Vec<(u16, MemReq)>,
    bisnp: HashMap<(u16, u16), u64>,
    pulls: Vec<(u16, u16, u64)>,
    nmsg: u64,
    /// A GPF Phase 1 request was sent: the device injects no new CXL.cache transaction except write backs (set by the monitor).
    pub gpf_quiesce: bool,
}

impl TlChecker {
    pub fn new(cfg: TlCfg) -> TlChecker {
        TlChecker { r: Reporter::new(), cfg, d2h: HashMap::new(), snoops: HashMap::new(), lines: HashMap::new(), mem: vec![], bisnp: HashMap::new(), pulls: vec![], nmsg: 0, gpf_quiesce: false }
    }

    pub fn line_state(&self, addr: u64) -> CState {
        self.lines.get(&(addr & !63)).copied().unwrap_or(CState::I)
    }

    fn nxm(&self, addr: u64) -> bool {
        !self.cfg.hdm_ranges.is_empty() && !self.cfg.hdm_ranges.iter().any(|(b, s)| addr >= *b && addr < b + s)
    }

    /// End of the run: obligations that never came due.
    pub fn finish(&mut self) {
        for (uq, cq, _) in std::mem::take(&mut self.pulls) {
            self.r.fail(Rule::WritePullData, || format!("WritePull (UQID {uq}) for CQID {cq} never received its D2H data"));
        }
    }

    pub fn feed(&mut self, d: Dir, m: &Msg) {
        self.nmsg += 1;
        match m.kind {
            Kind::D2hReq => self.d2h_req(m),
            Kind::D2hRsp => self.d2h_rsp(m),
            Kind::D2hDh => self.d2h_dh(m),
            Kind::H2dReq => self.h2d_req(m),
            Kind::H2dRsp => self.h2d_rsp(m),
            Kind::H2dDh => self.h2d_dh(m),
            Kind::M2sReq | Kind::M2sRwd => self.m2s(m),
            Kind::S2mNdr => self.s2m(m, false),
            Kind::S2mDrs => self.s2m(m, true),
            Kind::M2sBirsp | Kind::S2mBisnp => self.bi(d, m),
        }
        // a WritePull whose data does not come within 256 messages is reported
        let n = self.nmsg;
        let late: Vec<(u16, u16, u64)> = self.pulls.iter().filter(|p| n > p.2 + 256).copied().collect();
        for (uq, cq, t) in late {
            self.pulls.retain(|p| p.0 != uq);
            self.r.fail(Rule::WritePullData, || format!("WritePull (UQID {uq}) for CQID {cq} got no D2H data within {} messages", n - t));
        }
    }

    fn d2h_req(&mut self, m: &Msg) {
        let ok = is_d2h_req(m.op);
        self.r.chk(Rule::D2hReqOpcode, ok, || format!("D2H request opcode {:#04x} is reserved", m.op));
        if !ok {
            return;
        }
        if self.gpf_quiesce {
            self.r.chk(Rule::GpfQuiesce, m.op == DIRTY_EVICT, || format!("D2H request {:#04x} after the GPF Phase 1 request", m.op));
        }
        let dup = self.d2h.contains_key(&m.id);
        self.r.chk(Rule::CqidUnique, !dup, || format!("CQID {} reused while its request is outstanding", m.id));
        let line = m.addr & !63;
        let st = self.line_state(line);
        if m.op == CACHE_FLUSHED {
            let busy = self.lines.values().any(|s| *s != CState::I);
            self.r.chk(Rule::CacheFlushedState, !busy, || "CacheFlushed with a line buried in M, E or S".into());
        } else {
            self.r.chk(Rule::BuriedState, buried_ok(m.op, st) || skip("CXL-CA6", 0), || format!("D2H request {:#04x} for a line buried in {st:?}", m.op));
        }
        self.d2h.insert(m.id, D2hReq { op: m.op, addr: line, go_seen: false, data_seen: 0, pull_uqid: None, extcmp_pending: false });
    }

    fn h2d_dh(&mut self, m: &Msg) {
        let Some(q) = self.d2h.get_mut(&m.id) else { return };
        q.data_seen += 1;
        let n = q.data_seen;
        self.r.chk(Rule::SingleDataResponse, n <= 1, || format!("second data response for CQID {}", m.id));
    }

    fn h2d_rsp(&mut self, m: &Msg) {
        let ok = is_h2d_rsp(m.op) && (m.op != GO || rsp_class(m).is_some());
        self.r.chk(Rule::H2dRspOpcode, ok, || format!("H2D response opcode {:#04x} / state {:#x} is not defined", m.op, m.rsp_data & 0xF));
        let Some(cls) = rsp_class(m) else { return };
        let Some(q) = self.d2h.get_mut(&m.id) else {
            self.r.fail(Rule::ReqRspMapping, || format!("H2D response {cls:?} for CQID {} without an outstanding request", m.id));
            return;
        };
        let op = q.op;
        let allowed = allowed_rsp(op);
        let line = q.addr;
        let is_ok = allowed.contains(&cls);
        let pull_class = matches!(cls, RspClass::WritePull | RspClass::GoWritePull | RspClass::FastGoWritePull);
        let uqid = m.rsp_data & 0xFFF;
        q.go_seen = true;
        if pull_class {
            q.pull_uqid = Some(uqid);
        }
        if cls == RspClass::FastGoWritePull {
            q.extcmp_pending = true;
        }
        // completion
        let done = match cls {
            RspClass::GoWritePull | RspClass::WritePull | RspClass::FastGoWritePull => false,
            RspClass::ExtCmp => true,
            _ => true,
        };
        // new cache state
        let newst = match (op, cls) {
            (RD_OWN | RD_SHARED | RD_ANY | RD_OWN_NO_DATA, RspClass::GoS) => Some(CState::S),
            (RD_OWN | RD_SHARED | RD_ANY | RD_OWN_NO_DATA, RspClass::GoE) => Some(CState::E),
            (RD_OWN | RD_SHARED | RD_ANY | RD_OWN_NO_DATA, RspClass::GoM) => Some(CState::M),
            (RD_OWN | RD_SHARED | RD_ANY | RD_OWN_NO_DATA, RspClass::GoI) => Some(CState::I),
            (CLEAN_EVICT | DIRTY_EVICT | CLEAN_EVICT_NO_DATA | CLFLUSH, _) => Some(CState::I),
            _ => None,
        };
        let _ = is_evict(op);
        self.r.chk(Rule::ReqRspMapping, is_ok, || format!("{cls:?} is not a response to D2H request {op:#04x} (Table 3-23)"));
        if let Some(s) = newst {
            self.lines.insert(line, s);
        }
        if pull_class {
            self.pulls.push((uqid, m.id, self.nmsg));
        }
        if done {
            self.d2h.remove(&m.id);
        }
    }

    fn d2h_dh(&mut self, m: &Msg) {
        // data for a WritePull (UQID of the pull) or for a snoop response (UQID of the snoop)
        if let Some(pos) = self.pulls.iter().position(|p| p.0 == m.id) {
            let (_, cq, _) = self.pulls.remove(pos);
            let op = self.d2h.get(&cq).map(|q| q.op);
            if let Some(op) = op {
                if m.bogus {
                    self.r.chk(Rule::BogusWrite, !is_write_req(op), || format!("Bogus data for the WritePull of write request {op:#04x}"));
                }
                // completion of a write after its data
                let pull_done = self.d2h.get(&cq).is_some_and(|q| !q.extcmp_pending);
                if pull_done {
                    self.d2h.remove(&cq);
                } else if let Some(q) = self.d2h.get_mut(&cq) {
                    q.data_seen = 1;
                }
            }
        }
    }

    fn h2d_req(&mut self, m: &Msg) {
        let ok = matches!(m.op, SNP_DATA | SNP_INV | SNP_CUR);
        self.r.chk(Rule::H2dReqOpcode, ok, || format!("H2D request opcode {:#04x} is reserved", m.op));
        if !ok {
            return;
        }
        let line = m.addr & !63;
        let busy = self.snoops.values().any(|s| s.addr == line);
        self.r.chk(Rule::SnoopSerialize, !busy, || format!("second snoop to {line:#x} before the responses of the first were collected"));
        let pending_go = self.d2h.values().any(|q| q.addr == line && q.data_seen > 0 && !q.go_seen);
        self.r.chk(Rule::SnoopBeforeGo, !pending_go, || format!("snoop to {line:#x} after read data was sent but before the GO"));
        self.snoops.insert(m.id, Snoop { op: m.op, addr: line, rsp_seen: false, rsp_op: 0 });
    }

    fn d2h_rsp(&mut self, m: &Msg) {
        let ok = is_d2h_rsp(m.op);
        self.r.chk(Rule::D2hRspOpcode, ok, || format!("D2H response opcode {:#04x} is reserved", m.op));
        if !ok {
            return;
        }
        let Some(s) = self.snoops.remove(&m.id) else { return };
        self.r.chk(Rule::SnoopRspMapping, allowed_snoop_rsp(s.op).contains(&m.op), || format!("D2H response {:#04x} to snoop {:#04x} (Table 3-26)", m.op, s.op));
        let _ = (s.rsp_seen, s.rsp_op);
        let st = match m.op {
            RSP_IHITI | RSP_IHITSE | RSP_IFWDM => Some(CState::I),
            RSP_SHITSE | RSP_SFWDM => Some(CState::S),
            _ => None,
        };
        if let Some(st) = st {
            self.lines.insert(s.addr, st);
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // CXL.mem
    // ------------------------------------------------------------------------------------------------------------------------

    fn m2s(&mut self, m: &Msg) {
        let req = m.kind == Kind::M2sReq;
        let tsp = self.cfg.tsp;
        let valid_op = if req { matches!(m.op, 0..=4 | 8..=10) || (tsp && m.op <= 15) } else { matches!(m.op, MEM_WR | MEM_WR_PTL | BI_CONFLICT | MEM_RD_FILL) || (tsp && matches!(m.op, 9 | 10 | 13)) };
        self.r.chk(if req { Rule::M2sReqOpcode } else { Rule::M2sRwdOpcode }, valid_op, || format!("{} opcode {:#04x} is not defined", m.kind.name(), m.op));
        self.r.chk(Rule::LdIdSld, !self.cfg.sld || m.ld_id == 0, || format!("LD-ID {} in an M2S message of a single logical device", m.ld_id));
        if !valid_op {
            return;
        }
        let meta_ok = m.mf != 2 && (m.mf != MF_META0 || m.mv <= 3);
        self.r.chk(Rule::MetaEncoding, meta_ok, || format!("MetaField {} / MetaValue {}", m.mf, m.mv));
        self.r.chk(Rule::SnpTypeEncoding, m.snp <= 3, || format!("SnpType {}", m.snp));
        let exp = usage(m.kind, m.op, m.mf, m.mv, m.snp, self.cfg.hdm_h);
        if meta_ok && m.snp <= 3 {
            self.r.chk(if req { Rule::ReqUsage } else { Rule::RwdUsage }, exp.is_some(), || format!("{} op {:#04x} MetaField {} MetaValue {} SnpType {} is not a row of Table 3-39 / 3-42", m.kind.name(), m.op, m.mf, m.mv, m.snp));
        }
        let nxm = self.nxm(m.addr);
        if let Some(e) = exp
            && (!e.ndr.is_empty() || e.drs)
        {
            self.mem.push((m.id, MemReq { kind: m.kind, op: m.op, addr: m.addr, exp, ndr_seen: false, drs_seen: false, nxm }));
        }
    }

    fn s2m(&mut self, m: &Msg, drs: bool) {
        let valid_op = if drs { matches!(m.op, 0..=1) || (self.cfg.tsp && m.op == 2) } else { matches!(m.op, 0..=4) || (self.cfg.tsp && matches!(m.op, 5..=7)) };
        self.r.chk(if drs { Rule::DrsOpcode } else { Rule::NdrOpcode }, valid_op, || format!("S2M {} opcode {:#04x} is not defined", if drs { "DRS" } else { "NDR" }, m.op));
        self.r.chk(Rule::LdIdSld, !self.cfg.sld || m.ld_id == 0, || format!("LD-ID {} in an S2M message of a single logical device", m.ld_id));
        if !valid_op {
            return;
        }
        // BI-ConflictAck answers a BIConflict
        let pos = self.mem.iter().position(|(t, q)| *t == m.id && if drs { q.exp.is_some_and(|e| e.drs) && !q.drs_seen } else { !q.ndr_seen && (q.exp.is_some_and(|e| !e.ndr.is_empty()) || q.op == BI_CONFLICT) });
        let Some(pos) = pos else {
            if !(m.op == BI_CONFLICT_ACK && !drs) {
                self.r.fail(Rule::TagMatch, || format!("S2M {} with Tag {} that no outstanding request expects", if drs { "DRS" } else { "NDR" }, m.id));
            } else {
                self.r.fail(Rule::BiConflict, || format!("BI-ConflictAck with Tag {} without a BIConflict", m.id));
            }
            return;
        };
        let q = self.mem[pos].1.clone();
        let e = q.exp.expect("exp");
        if drs {
            if q.nxm {
                self.r.chk(Rule::NxmResponse, m.op == MEM_DATA_NXM, || format!("read of non-existent memory {:#x} answered with DRS opcode {:#04x}", q.addr, m.op));
            } else {
                self.r.chk(Rule::NxmResponse, m.op != MEM_DATA_NXM, || format!("MemData-NXM for existing memory {:#x}", q.addr));
            }
            self.mem[pos].1.drs_seen = true;
        } else {
            if q.op == BI_CONFLICT {
                self.r.chk(Rule::BiConflict, m.op == BI_CONFLICT_ACK, || format!("BIConflict answered with NDR opcode {:#04x}", m.op));
            } else {
                let ok = if q.nxm { m.op == CMP } else { e.ndr.contains(&m.op) };
                let rule = if q.nxm { Rule::NxmResponse } else if q.kind == Kind::M2sReq { Rule::ReqUsage } else { Rule::RwdUsage };
                self.r.chk(rule, ok, || format!("NDR opcode {:#04x} answers {} op {:#04x} (allowed {:?})", m.op, q.kind.name(), q.op, e.ndr));
            }
            self.mem[pos].1.ndr_seen = true;
        }
        let q = &self.mem[pos].1;
        let done = (q.ndr_seen || e.ndr.is_empty()) && (q.drs_seen || !e.drs);
        if done {
            self.mem.remove(pos);
        }
    }

    fn bi(&mut self, d: Dir, m: &Msg) {
        self.r.chk(Rule::BiOnly256, self.cfg.f256, || format!("{} in 68B Flit mode", m.kind.name()));
        let snp = m.kind == Kind::S2mBisnp;
        let base_ok = if snp { matches!(m.op, 0..=2 | 4..=6) || (self.cfg.tsp && matches!(m.op, 8..=10 | 12..=14)) } else { matches!(m.op, 0..=2 | 4..=6) };
        self.r.chk(Rule::BiOpcodes, base_ok, || format!("{} opcode {:#04x}", m.kind.name(), m.op));
        let _ = d;
        if !base_ok {
            return;
        }
        if snp {
            let blk = m.op & 4 != 0;
            let a76 = (m.addr >> 6) & 3;
            self.r.chk(Rule::BiBlkAddress, if blk { a76 != 0 } else { a76 == 0 }, || format!("{} with Address[7:6] = {a76}", m.kind.name()));
            let dup = self.bisnp.contains_key(&(m.bi_id, m.bi_tag));
            self.r.chk(Rule::BiTagMatch, !dup, || format!("BITag {} reused while outstanding", m.bi_tag));
            self.bisnp.insert((m.bi_id, m.bi_tag), m.addr);
        } else if self.bisnp.remove(&(m.bi_id, m.bi_tag)).is_none() {
            self.r.fail(Rule::BiTagMatch, || format!("BIRsp for BI-ID {} BITag {} that no BISnp is waiting for", m.bi_id, m.bi_tag));
        }
    }
}
