// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Third batch of tests for the survivors of the round 5 source mutation: exact boundaries that are measured against another event of the same run, so that the decode latency of
//! the sideband word cancels.

mod common;
use common::*;
use ucie::rules::Rule;
use ucie::sb;

/// The smallest run length (ticks) after which `rule` has been reported by the run built by `mk`.
fn first_len(mk: impl Fn() -> Syn, rule: Rule, mut lo: u64, mut hi: u64) -> u64 {
    assert!(mk().run(hi).contains(&rule.id()), "{} never reported within {hi} ticks", rule.id());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if mk().run(mid).contains(&rule.id()) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// 7.1.2.1: a register access request that is not answered within 8 ms + 50 % is UC-SB14 at the first tick AFTER the limit: the report comes `limit + 1` ticks after the request was
/// decoded (mutant `>=`: `limit`). The decode instant is taken from a duplicate Tag (UC-SB11) that is reported when the second request is decoded, 1400 ticks after the first word.
#[test]
fn a_register_request_unanswered_is_reported_one_tick_after_12_ms() {
    let limit = 8 * MS * 3 / 2;
    let h = sb::reg_req_hdr(sb::OP_CFG_RD32, sb::SRC_ADAPTER, 3, 0xf, 0x10, None);
    let timeout = first_len(
        || {
            let mut s = Syn::new();
            s.pkt(100, 0, h, None);
            s
        },
        Rule::SbTimeout,
        1000,
        limit + 5000,
    );
    let dup = first_len(
        || {
            let mut s = Syn::new();
            s.pkt(100, 0, h, None).pkt(1500, 0, h, None);
            s
        },
        Rule::SbTag,
        1000,
        4000,
    );
    // the first request is decoded at D + 100, the duplicate at D + 1500: the timeout report is `limit + 1` ticks after the first decode
    assert_eq!(timeout + 1400 - dup, limit + 1, "timeout report at {timeout}, duplicate-tag report at {dup}");
}
