// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.cache and CXL.mem transaction flows (clean runs: zero violations) through the transaction layer checker.

mod common;

use common::tlneg::*;
use cxl::tl::opc::*;
use cxl::tl::*;

const A: u64 = 0x4000;

#[test]
fn clean_cache_flows() {
    let mut t = Tl::new();
    // RdShared -> data + GO-S; the line is S; upgrade by RdOwnNoData -> GO-E; snoop SnpInv -> RspIHitI (line I)
    t.send(d2h_req(RD_SHARED, 1, A));
    t.send(h2d_dh(1));
    t.send(go(1, ST_S));
    assert_eq!(t.0.line_state(A), CState::S);
    t.send(d2h_req(RD_OWN_NO_DATA, 2, A));
    t.send(go(2, ST_E));
    assert_eq!(t.0.line_state(A), CState::E);
    t.send(h2d_req(SNP_INV, 10, A));
    t.send(d2h_rsp(RSP_IHITI, 10));
    assert_eq!(t.0.line_state(A), CState::I);
    // RdOwn -> GO-M path with a dirty eviction: DirtyEvict only from M
    t.send(d2h_req(RD_ANY, 3, A + 64));
    t.send(h2d_dh(3));
    t.send(go(3, ST_M));
    t.send(d2h_req(DIRTY_EVICT, 4, A + 64));
    t.send(h2d_rsp(GO_WRITE_PULL, 4, 7));
    t.send(d2h_dh(7, false));
    assert_eq!(t.0.line_state(A + 64), CState::I);
    // ItoMWr: GO_WritePull, data
    t.send(d2h_req(ITOMWR, 5, A + 128));
    t.send(h2d_rsp(GO_WRITE_PULL, 5, 8));
    t.send(d2h_dh(8, false));
    // WOWrInv: Fast_GO_WritePull, data, ExtCmp
    t.send(d2h_req(WOWRINV, 6, A + 192));
    t.send(h2d_rsp(FAST_GO_WRITE_PULL, 6, 9));
    t.send(d2h_dh(9, false));
    t.send(h2d_rsp(EXT_CMP, 6, 0));
    // CleanEvictNoData from S, CacheFlushed with everything invalid
    t.send(d2h_req(RD_SHARED, 7, A + 256));
    t.send(go(7, ST_S));
    t.send(d2h_req(CLEAN_EVICT_NO_DATA, 8, A + 256));
    t.send(go(8, ST_I));
    t.send(d2h_req(CACHE_FLUSHED, 9, 0));
    t.send(go(9, ST_I));
    // a snoop for the Shared line answered with RspSFwdM is not legal for a clean line but a mapping of Table 3-26
    t.send(h2d_req(SNP_CUR, 11, A + 320));
    t.send(d2h_rsp(RSP_VHITV, 11));
    t.0.finish();
    assert!(t.0.r.is_clean(), "{:?}", t.0.r.v);
}

#[test]
fn clean_mem_flows() {
    // HDM-D / HDM-DB style: NDR and DRS; HDM-H: reads return only data
    for hdm_h in [false, true] {
        let mut t = Tl::new();
        t.0.cfg.hdm_h = hdm_h;
        t.0.cfg.f256 = true;
        t.send(m2s_req(MEM_RD, MF_NOOP, 0, SNPT_CUR, 1, A));
        if !hdm_h {
            t.send(ndr(CMP, 1));
        }
        t.send(drs(MEM_DATA, 1));
        t.send(m2s_req(MEM_RD, MF_META0, MV_A, SNPT_INV, 2, A));
        t.send(ndr(CMP_E, 2));
        t.send(drs(MEM_DATA, 2));
        t.send(m2s_req(MEM_RD, MF_META0, MV_S, SNPT_DATA, 3, A));
        t.send(ndr(CMP_S, 3));
        t.send(drs(MEM_DATA, 3));
        t.send(m2s_req(MEM_INV, MF_META0, MV_A, SNPT_INV, 4, A));
        t.send(ndr(CMP_E, 4));
        t.send(m2s_req(MEM_CLN_EVCT, MF_META0, MV_I, SNP_NOOP, 5, A));
        t.send(ndr(CMP, 5));
        t.send(m2s_rwd(MEM_WR, MF_NOOP, 0, SNP_NOOP, 6, A));
        t.send(ndr(CMP, 6));
        t.send(m2s_rwd(MEM_WR_PTL, MF_META0, MV_I, SNPT_INV, 7, A));
        t.send(ndr(CMP, 7));
        // BI
        t.send(bisnp(BISNP_INV, 1, 5, A));
        t.send(birsp(BIRSP_I, 1, 5));
        t.send(m2s_rwd(BI_CONFLICT, MF_NOOP, 0, SNP_NOOP, 8, A));
        t.send(ndr(BI_CONFLICT_ACK, 8));
        // non-existent memory
        t.0.cfg.hdm_ranges = vec![(0x1000, 0x1_0000)];
        t.send(m2s_req(MEM_RD, MF_NOOP, 0, SNPT_CUR, 9, 0x40_0000));
        if !hdm_h {
            t.send(ndr(CMP, 9));
        }
        t.send(drs(MEM_DATA_NXM, 9));
        assert!(t.0.r.is_clean(), "hdm_h={hdm_h}: {:?}", t.0.r.v);
    }
}
