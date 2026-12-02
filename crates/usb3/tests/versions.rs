// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The same stimulus under the revisions that accept it and the ones that do not: for every rule whose text or limit differs between USB 3.2 Revision 1.0, Revision 1.1 as printed
//! and the latest text (`usb3::rev`, `docs/ref/usb3/versions.md`), a stimulus that one revision flags with exactly that rule's ID and another accepts. Every row of `HISTORY` has a
//! test here (`every_history_row_has_a_version_test` lists them).

mod common;
mod gen2neg;

use common::W;
use gen2neg::{dph, tsx_stream, W2};
use usb3::hdr::*;
use usb3::rev::{Ecn, Rev, HISTORY};
use usb3::Rule;

/// The revisions every difference is shown on.
pub const REVS: [(&str, Rev); 3] = [("r1.0", Rev::BASE), ("r1.1", Rev::R1_1), ("latest", Rev::LATEST)];

fn count(c: &usb3::checker::Checker, r: Rule) -> usize {
    c.v.iter().filter(|x| x.rule == r).count()
}

/// Gen 2 Polling.RxEQ with `k` TSEQ ordered sets between SKP ordered sets (or none at all), `n` intervals.
fn rxeq(rev: Rev, k: u32, skps: u32, tail: u32) -> usize {
    let mut w = W2::with_rev(rev);
    w.tx[0].sync();
    for _ in 0..skps {
        for _ in 0..k {
            w.tx[0].tseq();
        }
        w.tx[0].skp();
    }
    for _ in 0..tail {
        w.tx[0].tseq();
    }
    w.flush();
    count(&w.c, Rule::SkpRxEq)
}

/// U3-G9. R1.0: a SKP OS once every 128 TSEQ OS; the ECN: no more often than once every 128, none is fine.
#[test]
fn g9_skp_in_rxeq_by_revision() {
    // no SKP OS at all in 130 TSEQ OS: late at R1.0 only
    assert_eq!([rxeq(Rev::BASE, 0, 0, 130), rxeq(Rev::R1_1, 0, 0, 130), rxeq(Rev::LATEST, 0, 0, 130)], [1, 0, 0]);
    // 127 TSEQ OS and no SKP OS yet: nothing is due
    assert_eq!(rxeq(Rev::BASE, 0, 0, 128), 0);
    // exactly every 128: every revision accepts it
    for (n, r) in REVS {
        assert_eq!(rxeq(r, 128, 3, 5), 0, "{n}: SKP OS exactly every 128 TSEQ OS");
    }
    // every 256: the ECN allows it, R1.0 finds each SKP OS (and the missing one before it) wrong
    assert!(rxeq(Rev::BASE, 256, 2, 0) > 0);
    assert_eq!([rxeq(Rev::R1_1, 256, 2, 0), rxeq(Rev::LATEST, 256, 2, 0)], [0, 0]);
    // every 64 and 127: too often in every revision; at R1.0 also because it is not 128
    for (n, r) in REVS {
        assert!(rxeq(r, 64, 2, 0) > 0, "{n}: SKP OS every 64 TSEQ OS");
        assert!(rxeq(r, 127, 2, 0) > 0, "{n}: SKP OS every 127 TSEQ OS");
    }
    // the first SKP OS of the phase: R1.0 wants it after 128 TSEQ OS, the ECN lets it come at any time
    assert_eq!([rxeq(Rev::BASE, 5, 1, 0), rxeq(Rev::R1_1, 5, 1, 0), rxeq(Rev::LATEST, 5, 1, 0)], [1, 0, 0]);
}

/// U3-G7. R1.0: a partially nullified DPP may keep a valid CRC-32; the ECN: the CRC-32 shall be invalidated.
fn nullified(rev: Rev, crc_ok: bool) -> Vec<&'static str> {
    let mut w = W2::with_rev(rev);
    w.to_u0();
    let d = Dph { tt: TT_BULK, ..dph(1, 0, 4) };
    let b = hp_bytes_ssp(Pkt::Dp(d).to_dw(), Lcw::default());
    w.tx[0].dph(&b, 4);
    let crc = usb3::code::crc32(&[1, 2, 3, 4]);
    w.tx[0].dpp(&[1, 2, 3, 4], if crc_ok { crc } else { crc ^ 0x5555_5555 }, true);
    w.ack(0, 0, 1);
    w.end()
}

#[test]
fn g7_partially_nullified_dpp_crc_by_revision() {
    assert_eq!(nullified(Rev::BASE, true), Vec::<&str>::new(), "R1.0 allows a valid CRC-32");
    assert_eq!(nullified(Rev::R1_1, true), vec![Rule::NullCrc.id()]);
    assert_eq!(nullified(Rev::LATEST, true), vec![Rule::NullCrc.id()]);
    // an invalidated CRC-32 is right in every revision
    for (n, r) in REVS {
        assert_eq!(nullified(r, false), Vec::<&str>::new(), "{n}: invalidated CRC-32");
    }
    // the document alone (R1.0 plus the ECN) holds the link to the rule
    assert_eq!(nullified(Rev::BASE.with(Ecn::SspNullDpp), true), vec![Rule::NullCrc.id()]);
}

/// U3-X10. Only the NRDY / ERDY ECN (not in R1.1) forbids the Retry bit after an NRDY.
fn retry_after_nrdy(rev: Rev) -> Vec<&'static str> {
    let mut w = W::with_rev(rev);
    w.to_u0();
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_NRDY, addr: 1, ep: 1, dir_in: true, ..Default::default() }));
    w.ack(1, s);
    w.flush();
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq: 0, rty: true, ..Default::default() }));
    w.ack(0, s);
    w.end()
}

#[test]
fn x10_retry_after_nrdy_by_revision() {
    assert_eq!(retry_after_nrdy(Rev::BASE), Vec::<&str>::new());
    assert_eq!(retry_after_nrdy(Rev::R1_1), Vec::<&str>::new(), "R1.1 as printed has no such rule");
    assert_eq!(retry_after_nrdy(Rev::LATEST), vec![Rule::RetryAfterNrdy.id()]);
    assert_eq!(retry_after_nrdy(Rev::BASE.with(Ecn::NrdyErdy)), vec![Rule::RetryAfterNrdy.id()]);
}

/// U3-T7. R1.0: receivers may check symbols 14 / 15; the ECN: they shall not, so a port goes on to TS2 whatever those symbols are.
fn tsx(rev: Rev, odd: bool, ts2_after: Option<u32>) -> Vec<&'static str> {
    let mut w = W2::with_rev(rev);
    w.tx[0].odd_dc = odd;
    tsx_stream(&mut w, 40, ts2_after);
    w.end()
}

#[test]
fn t7_symbols_14_15_are_not_checked_by_revision() {
    let t7 = vec![Rule::TsxIgnore.id()];
    // the port that receives the odd TS1 ordered sets keeps sending TS1: wrong from the ECN on, allowed at R1.0
    assert_eq!(tsx(Rev::BASE, true, None), Vec::<&str>::new());
    assert_eq!(tsx(Rev::R1_1, true, None), t7);
    assert_eq!(tsx(Rev::LATEST, true, None), t7);
    assert_eq!(tsx(Rev::BASE.with(Ecn::TsxNoCheck), true, None), t7);
    // it goes on to TS2 (after 12 of them): right in every revision
    for (n, r) in REVS {
        assert_eq!(tsx(r, true, Some(12)), Vec::<&str>::new(), "{n}: the odd TS1 are accepted");
        // the same silence towards well-formed TS1 is no T7 violation (the timers decide, not this rule)
        assert_eq!(tsx(r, false, None), Vec::<&str>::new(), "{n}: well-formed TS1");
    }
}

/// A negotiated line keeps its revision across the rate change (`CheckCfg::auto`, `set_gen2`).
#[test]
fn the_revision_survives_a_rate_change() {
    use usb3::checker::{CheckCfg, Checker};
    for (n, r) in REVS {
        let cfg = CheckCfg::auto(CheckCfg::default(), CheckCfg::gen2()).with_rev(r);
        let mut c = Checker::new(cfg);
        assert_eq!(c.cfg_rev(), r, "{n}");
        c.set_gen2(true, 1000);
        assert_eq!(c.cfg_rev(), r, "{n} after the switch to Gen 2");
        c.set_gen2(false, 2000);
        assert_eq!(c.cfg_rev(), r, "{n} after the switch back");
    }
}

#[test]
fn every_history_row_has_a_version_test() {
    // the rows of HISTORY and the tests of this file that exercise them
    let tested = ["U3-G9", "U3-G7", "U3-X10", "U3-T7"];
    for h in HISTORY {
        assert!(tested.contains(&h.id), "rule {} has a history but no version test in tests/versions.rs", h.id);
    }
    for t in tested {
        assert!(HISTORY.iter().any(|h| h.id == t), "{t} is tested but has no history");
    }
}
