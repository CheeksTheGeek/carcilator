// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `flit_dlp`: the header-only C functions (through the `a2_*` wrappers in `shims.c`) against the Rust
//! port. Small domains (DLP0 x DLP1, sequence numbers, replay commands, payload discriminator) are exhaustive; the rest is
//! deterministic random.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::flit_dlp as rs;
use pcievhost_cref::flit_dlp as c;

fn to_c(d: &rs::FlitDlp) -> c::FlitDlp_t {
    c::FlitDlp_t {
        usage: d.usage,
        prior_payload: d.prior_payload,
        dllp_is_optfc: d.dllp_is_optfc,
        replay_cmd: d.replay_cmd,
        seq: d.seq,
        dllp: d.dllp,
    }
}

fn same_dlp(a: &c::FlitDlp_t, b: &rs::FlitDlp) -> bool {
    (a.usage, a.prior_payload, a.dllp_is_optfc, a.replay_cmd, a.seq, a.dllp)
        == (b.usage, b.prior_payload, b.dllp_is_optfc, b.replay_cmd, b.seq, b.dllp)
}

#[test]
fn diff_decode_exhaustive_dlp0_dlp1() {
    let mut r = Rng::new(0xD1B0);
    for b0 in 0..=255u8 {
        for b1 in 0..=255u8 {
            let mut dlp = [b0, b1, 0, 0, 0, 0];
            r.fill(&mut dlp[2..]);
            // sentinel contents so a field the function fails to write shows up
            let mut dc = c::FlitDlp_t { usage: -9, prior_payload: -9, dllp_is_optfc: -9, replay_cmd: -9, seq: 0xDEAD, dllp: 0xBEEF };
            let mut dr = rs::FlitDlp { usage: -9, prior_payload: -9, dllp_is_optfc: -9, replay_cmd: -9, seq: 0xDEAD, dllp: 0xBEEF };
            unsafe { c::a2_FlitDlpDecode(dlp.as_ptr(), &mut dc) };
            rs::flit_dlp_decode(&dlp, &mut dr);
            assert!(same_dlp(&dc, &dr), "decode {b0:02x} {b1:02x}");
        }
    }
}

#[test]
fn diff_encode_random_and_exhaustive_fields() {
    let mut r = Rng::new(0xD1B1);
    // exhaustive over the small fields with random seq/dllp
    for usage in 0..8 {
        for prior in 0..3 {
            for optfc in 0..3 {
                for replay in 0..8 {
                    for _ in 0..4 {
                        let d = rs::FlitDlp {
                            usage,
                            prior_payload: prior,
                            dllp_is_optfc: optfc,
                            replay_cmd: replay,
                            seq: r.u32(),
                            dllp: r.u32(),
                        };
                        let (mut a, mut b) = ([0xEEu8; 6], [0xEEu8; 6]);
                        unsafe { c::a2_FlitDlpEncode(&to_c(&d), a.as_mut_ptr()) };
                        rs::flit_dlp_encode(&d, &mut b);
                        assert_eq!(a, b, "encode {d:?}");
                        // and decode both of the result
                        let mut dc = c::FlitDlp_t::default();
                        let mut dr = rs::FlitDlp::default();
                        unsafe { c::a2_FlitDlpDecode(a.as_ptr(), &mut dc) };
                        rs::flit_dlp_decode(&b, &mut dr);
                        assert!(same_dlp(&dc, &dr));
                    }
                }
            }
        }
    }
    // random wide fields (non-negative ints: left-shifting negatives is undefined in C)
    for case in 0..20_000 {
        let d = rs::FlitDlp {
            usage: r.below(0x100_0000) as i32,
            prior_payload: r.below(4) as i32 * r.below(2) as i32,
            dllp_is_optfc: r.below(4) as i32 * r.below(2) as i32,
            replay_cmd: r.below(0x100_0000) as i32,
            seq: r.u32(),
            dllp: r.u32(),
        };
        let (mut a, mut b) = ([0u8; 6], [0u8; 6]);
        unsafe { c::a2_FlitDlpEncode(&to_c(&d), a.as_mut_ptr()) };
        rs::flit_dlp_encode(&d, &mut b);
        assert_eq!(a, b, "random encode case {case}: {d:?}");
    }
}

#[test]
fn diff_flit_type_builders() {
    // sequence numbers 0..=2100 (covers the 1024 wrap), replay commands 0..=3
    for seq in 0..=2100u32 {
        let (mut a, mut b) = ([0x11u8; 6], [0x11u8; 6]);
        unsafe { c::a2_FlitDlpNop(seq, a.as_mut_ptr()) };
        rs::flit_dlp_nop(seq, &mut b);
        assert_eq!(a, b, "nop {seq}");
        unsafe { c::a2_FlitDlpPayload(seq, a.as_mut_ptr()) };
        rs::flit_dlp_payload(seq, &mut b);
        assert_eq!(a, b, "payload {seq}");
        for cmd in 0..4 {
            unsafe { c::a2_FlitDlpAckNak(cmd, seq, a.as_mut_ptr()) };
            rs::flit_dlp_ack_nak(cmd, seq, &mut b);
            assert_eq!(a, b, "acknak {cmd} {seq}");
        }
    }
    let mut r = Rng::new(0xD1B2);
    for _ in 0..5000 {
        let seq = r.u32();
        let (mut a, mut b) = ([0x11u8; 6], [0x11u8; 6]);
        unsafe { c::a2_FlitDlpNop(seq, a.as_mut_ptr()) };
        rs::flit_dlp_nop(seq, &mut b);
        assert_eq!(a, b, "nop {seq}");
        unsafe { c::a2_FlitDlpPayload(seq, a.as_mut_ptr()) };
        rs::flit_dlp_payload(seq, &mut b);
        assert_eq!(a, b, "payload {seq}");
    }
    let (mut a, mut b) = ([0x11u8; 6], [0x11u8; 6]);
    unsafe { c::a2_FlitDlpIdle(a.as_mut_ptr()) };
    rs::flit_dlp_idle(&mut b);
    assert_eq!(a, b);
}

#[test]
fn diff_optfc_and_marker() {
    let mut r = Rng::new(0xD1B3);
    for case in 0..30_000 {
        // encode: fields wider than their widths to check the masking
        let f = rs::FlitOptFc { vc: r.u32(), nprh: r.u32(), prh: r.u32(), prd: r.u32() };
        let fc = c::FlitOptFc_t { vc: f.vc, nprh: f.nprh, prh: f.prh, prd: f.prd };
        assert_eq!(unsafe { c::a2_FlitOptFcEncode(&fc) }, rs::flit_opt_fc_encode(&f), "optfc encode {case}");

        let m = rs::FlitMarker { flit_status: r.u32(), ptm: r.below(5) as i32 };
        let mc = c::FlitMarker_t { flit_status: m.flit_status, ptm: m.ptm };
        assert_eq!(unsafe { c::a2_FlitMarkerEncode(&mc) }, rs::flit_marker_encode(&m), "marker encode {case}");

        // decode of an arbitrary payload, with sentinel contents to catch missed writes
        let payload = if r.chance(1, 4) { r.u32() & 0x7FFF_FFFF } else if r.chance(1, 3) { r.u32() | 0x8000_0000 } else { r.u32() };
        let mut oc = c::FlitOptFc_t { vc: 0xAAAA, nprh: 0xBBBB, prh: 0xCCCC, prd: 0xDDDD };
        let mut or = rs::FlitOptFc { vc: 0xAAAA, nprh: 0xBBBB, prh: 0xCCCC, prd: 0xDDDD };
        let ra = unsafe { c::a2_FlitOptFcDecode(payload, &mut oc) };
        let rb = rs::flit_opt_fc_decode(payload, &mut or);
        assert_eq!(ra, rb, "optfc decode rc {payload:08x}");
        assert_eq!((oc.vc, oc.nprh, oc.prh, oc.prd), (or.vc, or.nprh, or.prh, or.prd), "optfc decode {payload:08x}");

        let mut mc2 = c::FlitMarker_t { flit_status: 0xAAAA, ptm: -3 };
        let mut mr2 = rs::FlitMarker { flit_status: 0xAAAA, ptm: -3 };
        let ra = unsafe { c::a2_FlitMarkerDecode(payload, &mut mc2) };
        let rb = rs::flit_marker_decode(payload, &mut mr2);
        assert_eq!(ra, rb, "marker decode rc {payload:08x}");
        assert_eq!((mc2.flit_status, mc2.ptm), (mr2.flit_status, mr2.ptm), "marker decode {payload:08x}");
    }
}
