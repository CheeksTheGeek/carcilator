// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that close the survivors of the source mutation of `tlchk.rs` (lane ocapi5, `docs/ref/opencapi/mutation-report.md` item 3): VC 0 / DCP 0 credits
//! (OC-TL-6, OC-TL-7) and the undefined bits of the TL credit return (OC-TL-9).
#![allow(clippy::needless_range_loop)]

use opencapi::tlchk::*;
use opencapi::tlmodel::assemble;
use opencapi::tlpkt::*;
use opencapi::tlrules::TlRule;
use opencapi::tlspec::*;
use periph::Ps;

const T0: Ps = 1_000_000;

fn frame(c: &mut TlChecker, s: usize, t: Ps, pkts: &[(Pkt, Vec<[u8; 64]>)]) {
    let f = assemble(pkts, &[1, 0, 3, 2], 0xFFFF).expect("packets fit a template");
    c.frame(s, t, &f);
}

fn count(c: &TlChecker, r: TlRule, t: Ps) -> usize {
    c.violations().iter().filter(|v| v.rule == r && v.t == t).count()
}

/// A memory read response (VC 0, DCP 0) with one data flit: it needs one VC 0 credit and one DCP 0 credit of the host.
fn resp(rev: Rev) -> (Pkt, Vec<[u8; 64]>) {
    (Pkt::encode(rev, by_name(rev, "mem_rd_response").unwrap(), &Fields { tag: 1, dl: 1, ..Default::default() }), vec![[0x81; 64]])
}

fn host_returns(c: &mut TlChecker, vc0: u8, dcp0: u8) {
    let mut cr = Credits::default();
    cr.vc[0] = vc0;
    cr.dcp[0] = dcp0;
    frame(c, HOST, 0, &[(Pkt::credits(&cr, true), vec![])]);
}

#[test]
fn vc0_and_dcp0_credits_are_checked() {
    for rev in Rev::ALL {
        // no credit at all: both pools are short at the response's own time (kills `op.vc >= 0` -> `> 0` / `>= 1`, `op.dcp >= 0` -> `> 0` / `>= 1`, `n > 0` -> `> 1`)
        let mut c = TlChecker::new(TlCfg::new(rev));
        frame(&mut c, DEV, T0, &[resp(rev)]);
        assert_eq!(count(&c, TlRule::VcCredit, T0), 1, "{rev:?}");
        assert_eq!(count(&c, TlRule::DcpCredit, T0), 1, "{rev:?}");
        // a VC 0 credit but no DCP 0 credit
        let mut c = TlChecker::new(TlCfg::new(rev));
        host_returns(&mut c, 1, 0);
        frame(&mut c, DEV, T0, &[resp(rev)]);
        assert_eq!(count(&c, TlRule::VcCredit, T0), 0, "{rev:?}");
        assert_eq!(count(&c, TlRule::DcpCredit, T0), 1, "{rev:?}");
        // both credits: nothing; the next response lacks them
        let mut c = TlChecker::new(TlCfg::new(rev));
        host_returns(&mut c, 1, 1);
        frame(&mut c, DEV, T0, &[resp(rev)]);
        assert_eq!(count(&c, TlRule::VcCredit, T0) + count(&c, TlRule::DcpCredit, T0), 0, "{rev:?}");
        frame(&mut c, DEV, T0 + 2_560, &[resp(rev)]);
        assert_eq!(count(&c, TlRule::VcCredit, T0 + 2_560), 1, "{rev:?}");
        assert_eq!(count(&c, TlRule::DcpCredit, T0 + 2_560), 1, "{rev:?}");
    }
}

#[test]
fn credit_return_bit_55_is_undefined_for_tl_credits() {
    // the top bit of the 48-bit credit field of return_tl_credits (packet bit 55) is reserved in every revision (kills the mask `(1 << 48) - 1` -> `(1 << 47) - 1`)
    for rev in Rev::ALL {
        let op = by_name(rev, "return_tl_credits").unwrap();
        let mut c = TlChecker::new(TlCfg::new(rev));
        frame(&mut c, DEV, T0, &[(Pkt { op, bits: Credits::default().encode(false) | 1 << 55 }, vec![])]);
        assert_eq!(count(&c, TlRule::CreditPool, T0), 1, "{rev:?}");
        let mut c = TlChecker::new(TlCfg::new(rev));
        frame(&mut c, DEV, T0, &[(Pkt { op, bits: Credits::default().encode(false) }, vec![])]);
        assert_eq!(count(&c, TlRule::CreditPool, T0), 0, "{rev:?}");
    }
}
