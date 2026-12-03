// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MAC Merge (Clause 99): fragmented frames with the frame count and frag_count rolling, the mCRC, the 60-octet minimum at its limit, express frames in between, the verify
//! handshake at its limits, and a negative for every `MergeRule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::crc;
use eth::merge::*;
use eth::rules::MergeRule;
use periph::{MS, US};

fn body(f: usize, n: usize) -> Vec<u8> {
    (0..n).map(|j| if j < 6 { 2 } else if j < 12 { j as u8 } else if j == 12 { 8 } else if j == 13 { 0 } else { (0x11 * f + 0x07 * j) as u8 }).collect()
}

fn start(smd: u8, mdata: &[u8], crc4: [u8; 4]) -> Vec<u8> {
    let mut v = vec![0x55; 7];
    v.push(smd);
    v.extend_from_slice(mdata);
    v.extend_from_slice(&crc4);
    v
}

fn cont(smd: u8, frag: u8, mdata: &[u8], crc4: [u8; 4]) -> Vec<u8> {
    let mut v = vec![0x55; 6];
    v.push(smd);
    v.push(frag);
    v.extend_from_slice(mdata);
    v.extend_from_slice(&crc4);
    v
}

fn fcs(b: &[u8]) -> [u8; 4] {
    crc::fcs_octets(b)
}

/// A preemptable frame `f` of `cuts.len() + 1` fragments: the first `cuts[0]` octets in the first mPacket, ... the rest (at least 60) in the last. Returns the mPackets.
fn preempted(f: usize, cuts: &[usize], last: usize) -> Vec<Vec<u8>> {
    let total: usize = cuts.iter().sum::<usize>() + last;
    let all = body(f, total);
    let mut out = Vec::new();
    let mut at = 0;
    for (i, &c) in cuts.iter().enumerate() {
        let part = &all[at..at + c];
        at += c;
        let crc4 = mcrc(&all[..at]);
        out.push(if i == 0 { start(SMD_S[f % 4], part, crc4) } else { cont(SMD_C[f % 4], FRAG[(i - 1) % 4], part, crc4) });
    }
    let part = &all[at..];
    let crc4 = fcs(&all);
    out.push(if cuts.is_empty() { start(SMD_S[f % 4], part, crc4) } else { cont(SMD_C[f % 4], FRAG[(cuts.len() - 1) % 4], part, crc4) });
    out
}

fn express(f: usize) -> Vec<u8> {
    let b = body(100 + f, 60);
    let mut v = vec![0x55; 7];
    v.push(SMD_E);
    v.extend_from_slice(&b);
    v.extend_from_slice(&fcs(&b));
    v
}

fn run(pkts: &[Vec<u8>], afs: usize) -> MergeChecker {
    let mut c = MergeChecker::new(afs);
    for (i, p) in pkts.iter().enumerate() {
        c.mpacket(i as u64 * 100_000, p);
    }
    c
}

/// six frames: the frame count wraps; with one to four fragments and express frames in between
fn clean_stream() -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    for f in 0..6 {
        let cuts: Vec<usize> = (0..f % 4).map(|k| 60 + 10 * k).collect();
        let mut p = preempted(f, &cuts, 60 + f);
        // an express frame after every fragment but the last
        let last = p.pop().unwrap();
        for x in p {
            v.push(x);
            v.push(express(f));
        }
        v.push(last);
    }
    v
}

#[test]
fn smd_and_frag_count_tables() {
    assert_eq!(SMD_S, [0xE6, 0x4C, 0x7F, 0xB3]);
    assert_eq!(SMD_C, [0x61, 0x52, 0x9E, 0x2A]);
    assert_eq!(FRAG, [0xE6, 0x4C, 0x7F, 0xB3]);
    assert_eq!((SMD_V, SMD_R, SMD_E), (0x07, 0x19, 0xD5));
    // the mCRC is the FCS with the two low order octets inverted
    let d = body(3, 80);
    let (f, m) = (fcs(&d), mcrc(&d));
    assert_eq!([f[0], f[1], f[2] ^ 0xFF, f[3] ^ 0xFF], m);
}

#[test]
fn a_clean_merged_stream_passes() {
    let c = run(&clean_stream(), 0);
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert_eq!((c.preemptable, c.express > 0, c.continuations > 3), (6, true, true));
    assert!(!c.pending());
}

#[test]
fn min_mdata_at_its_limit_and_with_add_frag_size() {
    for (afs, first, ok) in [(0usize, 60usize, true), (0, 59, false), (1, 124, true), (1, 123, false), (3, 252, true), (3, 251, false)] {
        let c = run(&preempted(0, &[first], 60), afs);
        assert_eq!(c.log.is_empty(), ok, "addFragSize {afs}, first fragment {first}: {:?}", c.log.v);
        if !ok {
            assert_eq!(c.log.ids(), vec![MergeRule::MinMData.id()]);
        }
    }
    // the final mPacket: 60 octets of mData is the minimum
    let c = run(&preempted(0, &[60], 59), 0);
    assert_eq!(c.log.ids(), vec![MergeRule::MinMData.id()], "{:?}", c.log.v);
    assert!(run(&preempted(0, &[60], 60), 0).log.is_empty());
}

#[test]
fn every_transmit_rule_has_a_negative() {
    for &rule in MergeRule::ALL {
        match rule {
            MergeRule::Smd => {
                // an undefined SMD; a frame count that does not roll; a continuation of another frame count; a preamble octet 0x54
                let mut s = clean_stream();
                s[0][7] = 0xE7;
                assert_eq!(run(&s, 0).log.ids().first().copied(), Some(rule.id()));
                let mut p = preempted(1, &[60], 60);
                p[0] = start(SMD_S[2], &p[0][8..p[0].len() - 4].to_vec(), mcrc(&body(1, 60)));
                let mut s = preempted(0, &[], 60);
                s.extend(p);
                let c = run(&s, 0);
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
                let mut s = preempted(0, &[60], 60);
                s[1][6] = SMD_C[1];
                let c = run(&s, 0);
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
                let mut s = clean_stream();
                s[0][3] = 0x54;
                assert_eq!(run(&s, 0).log.ids(), vec![rule.id()]);
            }
            MergeRule::FragCount => {
                let mut s = preempted(0, &[60, 60], 60);
                s[1][7] = FRAG[1];
                s[2][7] = FRAG[1];
                let c = run(&s, 0);
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                // a continuation without an interrupted frame
                let s = vec![cont(SMD_C[0], FRAG[0], &body(0, 60), fcs(&body(0, 60)))];
                assert_eq!(run(&s, 0).log.ids(), vec![rule.id()]);
            }
            MergeRule::Mcrc => {
                let mut s = preempted(0, &[60], 60);
                let n = s[0].len();
                s[0][n - 1] ^= 1;
                let c = run(&s, 0);
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                // a final mPacket with a wrong FCS
                let mut s = preempted(0, &[60], 60);
                let n = s[1].len();
                s[1][n - 2] ^= 1;
                assert_eq!(run(&s, 0).log.ids(), vec![rule.id()]);
                // a verify mPacket with a wrong mCRC
                let mut v = start(SMD_V, &[0; 60], mcrc(&[0; 60]));
                let n = v.len();
                v[n - 4] ^= 1;
                assert_eq!(run(&[v], 0).log.ids(), vec![rule.id()]);
            }
            MergeRule::MinMData => {} // min_mdata_at_its_limit_and_with_add_frag_size
            MergeRule::Interleave => {
                // a second frame starts while the first is interrupted
                let mut s = vec![preempted(0, &[60], 60)[0].clone()];
                s.extend(preempted(1, &[], 60));
                let c = run(&s, 0);
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            MergeRule::Verify => {} // verify_handshake_at_its_limits
        }
    }
}

fn verify_checker() -> VerifyChecker {
    VerifyChecker::new(10 * MS)
}

#[test]
fn verify_handshake_at_its_limits() {
    let rule = MergeRule::Verify.id();
    // retry gaps: 8 ms and 12 ms pass, 1 ps less / more fail
    for (gap, ok) in [(8 * MS, true), (12 * MS, true), (8 * MS - 1, false), (12 * MS + 1, false)] {
        let mut v = verify_checker();
        v.verify_sent(0);
        v.verify_sent(gap);
        v.respond_sent(gap + 50 * US);
        v.verified();
        assert_eq!(v.log.is_empty(), ok, "gap {gap}: {:?}", v.log.v);
        if !ok {
            assert_eq!(v.log.ids(), vec![rule]);
        }
    }
    // at most 3 attempts without an answer
    let mut v = verify_checker();
    for i in 0..3 {
        v.verify_sent(i * 10 * MS);
    }
    assert!(v.log.is_empty());
    v.verify_sent(30 * MS);
    assert_eq!(v.log.ids(), vec![rule]);
    // the response window: 100 us pass, 1 ps more fails; no response at all fails
    for (d, ok) in [(100 * US, true), (100 * US + 1, false)] {
        let mut v = verify_checker();
        v.verify_sent(0);
        v.respond_sent(d);
        v.verified();
        assert_eq!(v.log.is_empty(), ok, "response after {d}");
    }
    let mut v = verify_checker();
    v.verify_sent(0);
    v.finish(5 * MS);
    assert_eq!(v.log.ids(), vec![rule]);
    let mut v = verify_checker();
    v.respond_sent(10);
    assert_eq!(v.log.ids(), vec![rule]);
}
