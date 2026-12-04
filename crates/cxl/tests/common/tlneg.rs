// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.cache and CXL.mem scenarios: message sequences fed to the transaction layer checker; clean flows and one negative per rule.
#![allow(dead_code)]

use cxl::flex::Dir;
use cxl::msg::{Kind, Msg};
use cxl::tl::opc::*;
use cxl::tl::*;
use cxl::Rule;

pub fn d2h_req(op: u8, cqid: u16, addr: u64) -> Msg {
    let mut m = Msg::new(Kind::D2hReq);
    m.op = op;
    m.id = cqid;
    m.addr = addr;
    m
}

pub fn d2h_rsp(op: u8, uqid: u16) -> Msg {
    let mut m = Msg::new(Kind::D2hRsp);
    m.op = op;
    m.id = uqid;
    m
}

pub fn d2h_dh(uqid: u16, bogus: bool) -> Msg {
    let mut m = Msg::new(Kind::D2hDh);
    m.id = uqid;
    m.bogus = bogus;
    m
}

pub fn h2d_req(op: u8, uqid: u16, addr: u64) -> Msg {
    let mut m = Msg::new(Kind::H2dReq);
    m.op = op;
    m.id = uqid;
    m.addr = addr;
    m
}

pub fn go(cqid: u16, st: u16) -> Msg {
    let mut m = Msg::new(Kind::H2dRsp);
    m.op = GO;
    m.id = cqid;
    m.rsp_data = st;
    m
}

pub fn h2d_rsp(op: u8, cqid: u16, uqid: u16) -> Msg {
    let mut m = Msg::new(Kind::H2dRsp);
    m.op = op;
    m.id = cqid;
    m.rsp_data = uqid;
    m
}

pub fn h2d_dh(cqid: u16) -> Msg {
    let mut m = Msg::new(Kind::H2dDh);
    m.id = cqid;
    m
}

pub fn m2s_req(op: u8, mf: u8, mv: u8, snp: u8, tag: u16, addr: u64) -> Msg {
    let mut m = Msg::new(Kind::M2sReq);
    m.op = op;
    m.mf = mf;
    m.mv = mv;
    m.snp = snp;
    m.id = tag;
    m.addr = addr;
    m
}

pub fn m2s_rwd(op: u8, mf: u8, mv: u8, snp: u8, tag: u16, addr: u64) -> Msg {
    let mut m = m2s_req(op, mf, mv, snp, tag, addr);
    m.kind = Kind::M2sRwd;
    m
}

pub fn ndr(op: u8, tag: u16) -> Msg {
    let mut m = Msg::new(Kind::S2mNdr);
    m.op = op;
    m.id = tag;
    m
}

pub fn drs(op: u8, tag: u16) -> Msg {
    let mut m = Msg::new(Kind::S2mDrs);
    m.op = op;
    m.id = tag;
    m
}

pub fn bisnp(op: u8, id: u16, tag: u16, addr: u64) -> Msg {
    let mut m = Msg::new(Kind::S2mBisnp);
    m.op = op;
    m.bi_id = id;
    m.bi_tag = tag;
    m.addr = addr;
    m
}

pub fn birsp(op: u8, id: u16, tag: u16) -> Msg {
    let mut m = Msg::new(Kind::M2sBirsp);
    m.op = op;
    m.bi_id = id;
    m.bi_tag = tag;
    m
}

pub struct Tl(pub TlChecker);

impl Tl {
    pub fn new() -> Tl {
        Tl(TlChecker::new(TlCfg::default()))
    }
    pub fn send(&mut self, m: Msg) {
        let d = if m.kind.upstream() { Dir::Up } else { Dir::Dn };
        self.0.feed(d, &m);
    }
    pub fn ids(&self) -> Vec<&'static str> {
        self.0.r.ids()
    }
}

impl Default for Tl {
    fn default() -> Self {
        Self::new()
    }
}

const A: u64 = 0x1000;

pub fn tl_neg(rule: Rule) -> Vec<&'static str> {
    let mut t = Tl::new();
    match rule {
        Rule::D2hReqOpcode => t.send(d2h_req(0x1F, 1, A)),
        Rule::D2hRspOpcode => t.send(d2h_rsp(0x1F, 1)),
        Rule::H2dReqOpcode => t.send(h2d_req(0, 1, A)),
        Rule::H2dRspOpcode => t.send(h2d_rsp(0x0A, 1, 0)),
        Rule::CqidUnique => {
            t.send(d2h_req(RD_SHARED, 1, A));
            t.send(d2h_req(RD_SHARED, 1, A + 64));
        }
        Rule::BuriedState => {
            t.send(d2h_req(RD_OWN, 1, A));
            t.send(go(1, ST_E));
            t.send(d2h_req(RD_SHARED, 2, A));
        }
        Rule::ReqRspMapping => {
            t.send(d2h_req(RD_SHARED, 1, A));
            t.send(go(1, ST_M));
        }
        Rule::SnoopRspMapping => {
            t.send(h2d_req(SNP_DATA, 1, A));
            t.send(d2h_rsp(RSP_VHITV, 1));
        }
        Rule::SingleDataResponse => {
            t.send(d2h_req(RD_SHARED, 1, A));
            t.send(h2d_dh(1));
            t.send(h2d_dh(1));
        }
        Rule::SnoopSerialize => {
            t.send(h2d_req(SNP_INV, 1, A));
            t.send(h2d_req(SNP_INV, 2, A));
        }
        Rule::SnoopBeforeGo => {
            t.send(d2h_req(RD_SHARED, 1, A));
            t.send(h2d_dh(1));
            t.send(h2d_req(SNP_INV, 2, A));
        }
        Rule::BogusWrite => {
            t.send(d2h_req(ITOMWR, 1, A));
            t.send(h2d_rsp(GO_WRITE_PULL, 1, 5));
            t.send(d2h_dh(5, true));
        }
        Rule::GpfQuiesce => {
            // a D2H read after the GPF Phase 1 request; a write back is allowed
            t.send(d2h_req(RD_OWN, 1, A));
            t.send(go(1, ST_M));
            t.0.gpf_quiesce = true;
            t.send(d2h_req(DIRTY_EVICT, 2, A));
            assert!(t.0.r.is_clean(), "a write back is allowed");
            t.send(d2h_req(RD_SHARED, 3, A + 0x1000));
        }
        Rule::CacheFlushedState => {
            t.send(d2h_req(RD_OWN, 1, A));
            t.send(go(1, ST_E));
            t.send(d2h_req(CACHE_FLUSHED, 2, 0));
        }
        Rule::WritePullData => {
            t.send(d2h_req(ITOMWR, 1, A));
            t.send(h2d_rsp(GO_WRITE_PULL, 1, 5));
            t.0.finish();
        }
        Rule::M2sReqOpcode => t.send(m2s_req(6, MF_NOOP, 0, SNPT_CUR, 1, A)),
        Rule::M2sRwdOpcode => t.send(m2s_rwd(3, MF_META0, MV_I, SNP_NOOP, 1, A)),
        Rule::MetaEncoding => t.send(m2s_req(MEM_RD, 2, 0, SNPT_CUR, 1, A)),
        Rule::SnpTypeEncoding => t.send(m2s_req(MEM_RD, MF_NOOP, 0, 5, 1, A)),
        Rule::ReqUsage => t.send(m2s_req(MEM_RD, MF_META0, MV_A, SNP_NOOP, 1, A)),
        Rule::RwdUsage => t.send(m2s_rwd(MEM_WR, MF_META0, MV_S, SNP_NOOP, 1, A)),
        Rule::NdrOpcode => t.send(ndr(5, 1)),
        Rule::DrsOpcode => t.send(drs(4, 1)),
        Rule::TagMatch => t.send(ndr(CMP, 77)),
        Rule::LdIdSld => {
            let mut m = m2s_req(MEM_RD, MF_NOOP, 0, SNPT_CUR, 1, A);
            m.ld_id = 3;
            t.send(m);
        }
        Rule::NxmResponse => {
            t.0.cfg.hdm_ranges = vec![(0x1000, 0x1000)];
            t.send(m2s_req(MEM_RD, MF_NOOP, 0, SNPT_CUR, 1, 0x9000));
            t.send(drs(MEM_DATA, 1));
        }
        Rule::BiOpcodes => {
            t.0.cfg.f256 = true;
            t.send(bisnp(3, 1, 1, A));
        }
        Rule::BiTagMatch => {
            t.0.cfg.f256 = true;
            t.send(birsp(BIRSP_I, 1, 9));
        }
        Rule::BiBlkAddress => {
            t.0.cfg.f256 = true;
            t.send(bisnp(4, 1, 1, A));
        }
        Rule::BiConflict => {
            t.send(m2s_rwd(BI_CONFLICT, MF_NOOP, 0, SNP_NOOP, 1, A));
            t.send(ndr(CMP, 1));
        }
        Rule::BiOnly256 => t.send(bisnp(BISNP_INV, 1, 1, A)),
        _ => unreachable!("not a CXL.cache / CXL.mem rule: {rule:?}"),
    }
    t.ids()
}
