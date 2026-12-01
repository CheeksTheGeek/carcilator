// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MPEG InfoFrame, ACP and ISRC packet rules: exact boundaries of every field the checker judges, and the Supports_AI gate.
mod common;
use common::*;
use hdmi::checker::CheckCfg;
use hdmi::packet::Packet;
use hdmi::rules::Rule;
use hdmi::source::{default_acp, default_isrc, default_mpeg};

fn rules(p: &[Packet], ai: Option<bool>) -> Vec<Rule> {
    let mut cc: CheckCfg = hdmi_cfg();
    cc.supports_ai = ai;
    rules_of(&pk_stream(p), cc)
}

#[test]
fn acp_types_zero_to_three_are_formats_four_is_not() {
    for t in 0..=3u8 {
        let body = if t == 2 { default_acp().body().to_vec() } else { vec![0u8; 28] };
        assert!(rules(&[Packet::acp(t, &body)], Some(true)).is_empty(), "type {t}");
    }
    assert_eq!(rules(&[Packet::acp(4, &[0; 28])], Some(true)), vec![Rule::AcpFormat]);
    // types 0 and 1 carry nothing; DVD-Audio PB0 is 1; HB2 is zero
    assert_eq!(rules(&[Packet::acp(1, &[1])], Some(true)), vec![Rule::AcpFormat]);
    assert_eq!(rules(&[Packet::acp(2, &[2])], Some(true)), vec![Rule::AcpFormat]);
    let mut p = default_acp();
    p.hb[2] = 1;
    assert_eq!(rules(&[p], Some(true)), vec![Rule::AcpFormat]);
}

#[test]
fn isrc_status_values_and_the_pair_sequence() {
    let (a, b) = default_isrc();
    for st in [1u8, 2, 4] {
        assert!(rules(&[Packet::isrc1(true, true, st, &[0; 16]), b], Some(true)).is_empty(), "status {st}");
    }
    for st in [0u8, 3, 5, 6, 7] {
        assert_eq!(rules(&[Packet::isrc1(true, true, st, &[0; 16]), b], Some(true)), vec![Rule::IsrcFormat], "status {st}");
    }
    // ISRC_Valid clear: the status is not judged; ISRC_Cont clear: no ISRC2 follows
    assert!(rules(&[Packet::isrc1(false, false, 7, &[0; 16])], Some(true)).is_empty());
    assert_eq!(rules(&[b], Some(true)), vec![Rule::IsrcSequence]);
    assert_eq!(rules(&[a, a, b], Some(true)), vec![Rule::IsrcSequence]);
    assert_eq!(rules(&[Packet::isrc1(false, true, 2, &[0; 16]), b], Some(true)), vec![Rule::IsrcSequence]);
    let mut bad2 = b;
    bad2.hb[1] = 1;
    assert_eq!(rules(&[a, bad2], Some(true)), vec![Rule::IsrcFormat]);
}

#[test]
fn acp_and_isrc_need_supports_ai_only_when_the_sink_is_known_without_it() {
    let (a, b) = default_isrc();
    for ai in [None, Some(true)] {
        assert!(rules(&[default_acp(), a, b], ai).is_empty(), "{ai:?}");
    }
    assert_eq!(rules(&[default_acp(), a, b], Some(false)), vec![Rule::AiRequired]);
    assert_eq!(rules(&[default_mpeg()], Some(false)), Vec::<Rule>::new());
}

#[test]
fn the_mpeg_infoframe_fields() {
    assert!(rules(&[default_mpeg()], None).is_empty());
    let ok = [0u8, 0, 0, 0, 0x11, 0, 0, 0, 0, 0];
    for (i, v) in [(4usize, 0x04u8), (4, 0x80), (4, 0x40), (4, 0x20), (4, 0x08), (5, 1), (9, 1)] {
        let mut d = ok;
        d[i] |= v;
        assert_eq!(rules(&[Packet::infoframe(0x85, 1, &d)], None), vec![Rule::MpegIfFormat], "byte {i} |= {v:#x}");
    }
    assert_eq!(rules(&[Packet::infoframe(0x85, 1, &ok[..9])], None), vec![Rule::MpegIfFormat]);
}
