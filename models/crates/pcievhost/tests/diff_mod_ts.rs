// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2): `mod_ts` against the C header-only functions, through the `c/shims.c` wrappers. Field packing is
//! exhaustive over small domains; Modified TS symbol encoding/decoding uses random 16-symbol sets (valid, mutated and wholly
//! random); the Alternate Protocol Negotiation state machine is driven with long random operation sequences and the whole
//! context is compared after every operation.

mod common;

use common::Rng;
use pcievhost::mod_ts::*;
use pcievhost_cref::mod_ts as c;

const N: usize = MODTS_SYM_COUNT;

fn ts_to_c(t: &ModTs) -> c::ModTs_t {
    c::ModTs_t {
        is_ts2: t.is_ts2,
        link_num: t.link_num,
        lane_num: t.lane_num,
        n_fts: t.n_fts,
        rate_id: t.rate_id,
        train_ctl: t.train_ctl,
        usage: t.usage,
        info1: t.info1,
        vendor_id: t.vendor_id,
        info2: t.info2,
    }
}

fn ctx_to_c(x: &ModTsApCtx) -> c::ModTsApCtx_t {
    c::ModTsApCtx_t {
        is_downstream: x.is_downstream,
        local_vendor_id: x.local_vendor_id,
        local_details: x.local_details,
        supports_alt_proto: x.supports_alt_proto,
        usage_selected: x.usage_selected,
        consecutive_ts1: x.consecutive_ts1,
        last_rx_vendor_id: x.last_rx_vendor_id,
        last_rx_details: x.last_rx_details,
        last_rx_status: x.last_rx_status,
        have_last_rx: x.have_last_rx,
        tx_status: x.tx_status,
        up_answered_supported: x.up_answered_supported,
        dp_saw_supported: x.dp_saw_supported,
        confirm_tx: x.confirm_tx,
        confirm_rx: x.confirm_rx,
        outcome: x.outcome as i32,
    }
}

fn random_ts(r: &mut Rng) -> ModTs {
    let wide = r.chance(1, 3);
    ModTs {
        is_ts2: if wide { r.i32() } else { r.range(0, 2) },
        link_num: if wide { r.i32() } else { r.pick(&[0, 1, 3, 0x1f7, 0xff, 31]) },
        lane_num: if wide { r.i32() } else { r.pick(&[0, 1, 7, 0x1f7, 0xff, 31]) },
        n_fts: if wide { r.i32() } else { r.range(0, 256) },
        rate_id: if wide { r.i32() } else { r.pick(&[0x02, 0x06, 0x0F, 0x3F, 0x7F, 0xFF, 0x2F]) },
        train_ctl: if wide { r.i32() } else { r.range(0, 256) },
        usage: if wide { r.u32() } else { r.range(0, 8) as u32 },
        info1: if wide { r.u32() } else { r.range(0, 0x2000) as u32 },
        vendor_id: if wide { r.u32() } else { r.range(0, 0x10000) as u32 },
        info2: if wide { r.u32() } else { r.u32() & 0xFF_FFFF },
    }
}

fn random_syms(r: &mut Rng) -> [i32; N] {
    let mut s = [0i32; N];
    let mode = r.range(0, 3);
    for v in s.iter_mut() {
        *v = match mode {
            0 => r.i32(),
            1 => r.range(0, 0x200),
            _ => r.range(0, 256),
        };
    }
    s
}

#[test]
fn field_packing_exhaustive_and_random() {
    // info1_from_alt_proto: every status 0..8 against every 11-bit-plus details.
    for status in 0..8u32 {
        for details in 0..0x1000u32 {
            assert_eq!(mod_ts_info1_from_alt_proto(status, details), unsafe { c::cref_ModTsInfo1FromAltProto(status, details) }, "status {status} details {details:#x}");
        }
    }
    // status/details extraction: every 16-bit info1 (13-bit field plus spill-over bits that the C masks away).
    for info1 in 0..=0xFFFFu32 {
        assert_eq!(mod_ts_ap_status(info1), unsafe { c::cref_ModTsApStatus(info1) }, "info1 {info1:#x}");
        assert_eq!(mod_ts_ap_details(info1), unsafe { c::cref_ModTsApDetails(info1) }, "info1 {info1:#x}");
    }
    let mut r = Rng::new(0x30d7_0001);
    for _ in 0..50_000 {
        let (a, b) = (r.u32(), r.u32());
        assert_eq!(mod_ts_info1_from_alt_proto(a, b), unsafe { c::cref_ModTsInfo1FromAltProto(a, b) });
        assert_eq!(mod_ts_ap_status(a), unsafe { c::cref_ModTsApStatus(a) });
        assert_eq!(mod_ts_ap_details(b), unsafe { c::cref_ModTsApDetails(b) });
    }
}

#[test]
fn enhanced_link_behavior_control() {
    for control in -2..=0x1FFi32 {
        assert_eq!(ts_elbc_field(control), unsafe { c::cref_TsElbcField(control) }, "control {control:#x}");
        assert_eq!(ts_elbc_modified_ts_supported(control), unsafe { c::cref_TsElbcModifiedTsSupported(control) }, "control {control:#x}");
        for elbc in 0..=8u32 {
            assert_eq!(ts_elbc_encode(control, elbc), unsafe { c::cref_TsElbcEncode(control, elbc) }, "control {control:#x} elbc {elbc}");
        }
    }
    let mut r = Rng::new(0x30d7_0002);
    for _ in 0..50_000 {
        let (control, elbc) = (r.i32(), r.u32());
        assert_eq!(ts_elbc_field(control), unsafe { c::cref_TsElbcField(control) });
        assert_eq!(ts_elbc_modified_ts_supported(control), unsafe { c::cref_TsElbcModifiedTsSupported(control) });
        assert_eq!(ts_elbc_encode(control, elbc), unsafe { c::cref_TsElbcEncode(control, elbc) }, "control {control:#x} elbc {elbc:#x}");
    }
}

#[test]
fn parity_and_encode_random_sets() {
    let mut r = Rng::new(0x30d7_0003);
    for i in 0..60_000 {
        let s = random_syms(&mut r);
        assert_eq!(mod_ts_parity(&s), unsafe { c::cref_ModTsParity(s.as_ptr()) }, "case {i}: {s:?}");

        let ts = random_ts(&mut r);
        let cts = ts_to_c(&ts);
        // Encode into identical garbage, so symbols the encoder must not touch are compared too.
        let garbage = random_syms(&mut r);
        let (mut sr, mut sc) = (garbage, garbage);
        mod_ts_encode(&ts, &mut sr);
        unsafe { c::cref_ModTsEncode(&cts, sc.as_mut_ptr()) };
        assert_eq!(sr, sc, "case {i}: encode {ts:?}");
    }
}

/// A well-formed Modified TS, then possibly broken in one of the ways Decode checks (or none).
fn candidate_for_decode(r: &mut Rng) -> [i32; N] {
    if r.chance(1, 6) {
        return random_syms(r);
    }
    let ts = random_ts(r);
    let mut s = [0i32; N];
    mod_ts_encode(&ts, &mut s);
    match r.range(0, 9) {
        0 => {} // valid
        1 => {
            let junk = r.i32();
            s[0] = r.pick(&[0, 0x1bc ^ 1, 0x1f7, junk]);
        }
        2 => {
            s[5] = r.range(0, 256);
            s[15] = mod_ts_parity(&s);
        }
        3 => {
            let any = r.range(0, 256);
            s[7] = r.pick(&[0x4a, 0x45, 0xb5, 0xba, 0, any]);
            s[15] = mod_ts_parity(&s);
        }
        4 => s[15] ^= 1 << r.range(0, 9),
        5 => {
            let k = r.range(1, 15) as usize;
            s[k] = r.range(0, 0x200);
            if r.chance(1, 2) {
                s[15] = mod_ts_parity(&s);
            }
        }
        6 => {
            // Reserved bits set, parity kept valid.
            s[4] |= 0x80;
            s[5] |= 0x0C;
            s[15] = mod_ts_parity(&s);
        }
        7 => {
            // Symbols outside a byte (the C masks them with 0xFF in most, not all, places).
            let k = r.range(1, 15) as usize;
            s[k] |= r.range(1, 0x40) << 8;
            if r.chance(1, 2) {
                s[15] = mod_ts_parity(&s);
            }
        }
        _ => {
            s[6] = 0x45;
            s[7] = 0x45;
            s[15] = mod_ts_parity(&s);
        }
    }
    s
}

#[test]
fn decode_random_and_mutated_sets() {
    let mut r = Rng::new(0x30d7_0004);
    let mut accepted = 0;
    for i in 0..120_000 {
        let s = candidate_for_decode(&mut r);
        // Decode into identical pre-filled structs: a rejection must leave them untouched in both.
        let pre = random_ts(&mut r);
        let (mut tr, mut tc) = (pre, ts_to_c(&pre));
        let rr = mod_ts_decode(&s, &mut tr);
        let rc = unsafe { c::cref_ModTsDecode(s.as_ptr(), &mut tc) };
        assert_eq!(rr, rc, "case {i}: {s:?}");
        assert_eq!(ts_to_c(&tr), tc, "case {i}: {s:?}");
        accepted += rr;

        // Consecutiveness / lane-identity against a variation of the same set.
        let mut t = s;
        match r.range(0, 4) {
            0 => {}
            1 => {
                let k = r.range(0, N as i32) as usize;
                t[k] ^= 1 << r.range(0, 9);
            }
            2 => {
                let k = r.range(1, 15) as usize;
                t[k] = r.range(0, 0x200);
                t[15] = mod_ts_parity(&t);
            }
            _ => t = candidate_for_decode(&mut r),
        }
        assert_eq!(mod_ts_consecutive(&s, &t), unsafe { c::cref_ModTsConsecutive(s.as_ptr(), t.as_ptr()) }, "case {i}");
        assert_eq!(mod_ts_symbols8_to14_identical(&s, &t), unsafe { c::cref_ModTsSymbols8To14Identical(s.as_ptr(), t.as_ptr()) }, "case {i}");
    }
    // The candidates must actually exercise the accept path or the comparison above is vacuous.
    assert!(accepted > 10_000, "only {accepted} accepted decodes");
}

fn same_ctx(rust: &ModTsApCtx, cc: &c::ModTsApCtx_t, what: &str) {
    assert_eq!(&ctx_to_c(rust), cc, "{what}");
}

/// A received Modified TS that is close to what the negotiation expects.
fn random_rx_ts(r: &mut Rng, rust: &ModTsApCtx) -> ModTs {
    let mut t = random_ts(r);
    if r.chance(3, 4) {
        t.usage = if r.chance(7, 8) { MODTS_USAGE_ALT_PROTOCOL } else { r.range(0, 8) as u32 };
        let status = r.pick(&[0u32, 0, 1, 2, 2, 3]);
        let details = if r.chance(2, 3) { rust.local_details } else { r.range(0, 0x800) as u32 };
        t.info1 = mod_ts_info1_from_alt_proto(status, details);
        t.vendor_id = if r.chance(2, 3) { rust.local_vendor_id } else { r.pick(&[0x8086u32, 0x1D9F, 0x1E98, 0, 0xFFFF]) };
        t.is_ts2 = if r.chance(1, 5) { 1 } else { 0 };
    }
    t
}

#[test]
fn alt_proto_state_machine_random_sequences() {
    let mut r = Rng::new(0x30d7_0005);
    let mut selected = 0;
    let mut fell_back = 0;
    for seq in 0..400 {
        let mut rust = ModTsApCtx::default();
        let mut cc = c::ModTsApCtx_t::default();
        let vendor_pool = [0x8086u32, 0x1D9F, 0x1E98, 0x1_0001, 0xFFFF];
        let details_pool = [0x2A5u32, 0x0F, 0x07, 0x7FF, 0x800, 0x1_2345];

        for step in 0..300 {
            let what = format!("seq {seq} step {step}");
            match r.range(0, 24) {
                0 => {
                    let (dsd, sup) = (r.range(-1, 3), r.range(-1, 3));
                    let (v, d) = (r.pick(&vendor_pool), r.pick(&details_pool));
                    mod_ts_ap_init(&mut rust, dsd, sup, v, d);
                    unsafe { c::cref_ModTsApInit(&mut cc, dsd, sup, v, d) };
                }
                1..=8 => {
                    let t = random_rx_ts(&mut r, &rust);
                    let ct = ts_to_c(&t);
                    mod_ts_ap_observe_ts1(&mut rust, &t);
                    unsafe { c::cref_ModTsApObserveTs1(&mut cc, &ct) };
                }
                9..=11 => {
                    let pre = random_ts(&mut r);
                    let (mut tr, mut tc) = (pre, ts_to_c(&pre));
                    mod_ts_ap_build_ts1(&rust, &mut tr);
                    unsafe { c::cref_ModTsApBuildTs1(&cc, &mut tc) };
                    assert_eq!(ts_to_c(&tr), tc, "{what}: build_ts1");
                    // Feed the built TS1 to the peer role of a copy, as the negotiation does (also exercises round trips).
                    if r.chance(1, 2) {
                        let mut peer = rust;
                        let mut cpeer = cc;
                        peer.is_downstream ^= 1;
                        cpeer.is_downstream ^= 1;
                        mod_ts_ap_observe_ts1(&mut peer, &tr);
                        unsafe { c::cref_ModTsApObserveTs1(&mut cpeer, &tc) };
                        same_ctx(&peer, &cpeer, &format!("{what}: peer observe"));
                    }
                }
                12..=14 => {
                    let pre = random_ts(&mut r);
                    let (mut tr, mut tc) = (pre, ts_to_c(&pre));
                    let br = mod_ts_ap_build_ts2(&mut rust, &mut tr);
                    let bc = unsafe { c::cref_ModTsApBuildTs2(&mut cc, &mut tc) };
                    assert_eq!(br, bc, "{what}: build_ts2 result");
                    assert_eq!(ts_to_c(&tr), tc, "{what}: build_ts2");
                }
                15..=18 => {
                    let t = random_rx_ts(&mut r, &rust);
                    let ct = ts_to_c(&t);
                    mod_ts_ap_observe_ts2(&mut rust, &t);
                    unsafe { c::cref_ModTsApObserveTs2(&mut cc, &ct) };
                }
                19..=20 => {
                    let o = mod_ts_ap_resolve(&mut rust);
                    let oc = unsafe { c::cref_ModTsApResolve(&mut cc) };
                    assert_eq!(o as i32, oc, "{what}: resolve");
                    match o {
                        ModTsApOutcome::Selected => selected += 1,
                        ModTsApOutcome::FallbackPcie => fell_back += 1,
                        ModTsApOutcome::InProgress => {}
                    }
                }
                21 => {
                    assert_eq!(mod_ts_ap_may_confirm(&rust), unsafe { c::cref_ModTsApMayConfirm(&cc) }, "{what}: may_confirm");
                }
                22 => {
                    let u = r.range(0, 9) as u32;
                    assert_eq!(mod_ts_ap_respond_usage(&rust, u), unsafe { c::cref_ModTsApRespondUsage(&cc, u) }, "{what}: respond_usage {u}");
                }
                _ => {
                    // Run a few steps of a cooperating TS1/TS2 exchange: this is the path that reaches Selected.
                    let pre = random_ts(&mut r);
                    let (mut tr, mut tc) = (pre, ts_to_c(&pre));
                    mod_ts_ap_build_ts1(&rust, &mut tr);
                    unsafe { c::cref_ModTsApBuildTs1(&cc, &mut tc) };
                    mod_ts_ap_observe_ts1(&mut rust, &tr);
                    unsafe { c::cref_ModTsApObserveTs1(&mut cc, &tc) };
                }
            }
            same_ctx(&rust, &cc, &what);
        }
    }
    // The random walk must reach both outcomes or the resolve comparison is thin.
    assert!(selected > 0 && fell_back > 0, "selected {selected} fell_back {fell_back}");
}

#[test]
fn alt_proto_cooperating_pair_matches_c() {
    // A DP and a UP, in Rust and in C side by side, over a grid of vendor/detail agreement, with both TS1 and TS2 phases.
    for (dp_vendor, up_vendor) in [(0x8086u32, 0x8086u32), (0x8086, 0x1D9F)] {
        for (dp_details, up_details) in [(0x2A5u32, 0x2A5u32), (0x0F, 0x07), (0x07, 0x0F)] {
            for (dp_sup, up_sup) in [(1, 1), (1, 0), (0, 1), (0, 0)] {
                for ts1_rounds in [0, 1, 2, 3, 8] {
                    let (mut dp, mut up) = (ModTsApCtx::default(), ModTsApCtx::default());
                    let (mut cdp, mut cup) = (c::ModTsApCtx_t::default(), c::ModTsApCtx_t::default());
                    mod_ts_ap_init(&mut dp, 1, dp_sup, dp_vendor, dp_details);
                    mod_ts_ap_init(&mut up, 0, up_sup, up_vendor, up_details);
                    unsafe {
                        c::cref_ModTsApInit(&mut cdp, 1, dp_sup, dp_vendor, dp_details);
                        c::cref_ModTsApInit(&mut cup, 0, up_sup, up_vendor, up_details);
                    }
                    let (mut t, mut ct) = (ModTs::default(), c::ModTs_t::default());
                    for _ in 0..ts1_rounds {
                        mod_ts_ap_build_ts1(&dp, &mut t);
                        unsafe { c::cref_ModTsApBuildTs1(&cdp, &mut ct) };
                        assert_eq!(ts_to_c(&t), ct);
                        mod_ts_ap_observe_ts1(&mut up, &t);
                        unsafe { c::cref_ModTsApObserveTs1(&mut cup, &ct) };

                        mod_ts_ap_build_ts1(&up, &mut t);
                        unsafe { c::cref_ModTsApBuildTs1(&cup, &mut ct) };
                        assert_eq!(ts_to_c(&t), ct);
                        mod_ts_ap_observe_ts1(&mut dp, &t);
                        unsafe { c::cref_ModTsApObserveTs1(&mut cdp, &ct) };
                    }
                    for _ in 0..2 {
                        let a = mod_ts_ap_build_ts2(&mut dp, &mut t);
                        let ac = unsafe { c::cref_ModTsApBuildTs2(&mut cdp, &mut ct) };
                        assert_eq!((a, ts_to_c(&t)), (ac, ct));
                        mod_ts_ap_observe_ts2(&mut up, &t);
                        unsafe { c::cref_ModTsApObserveTs2(&mut cup, &ct) };

                        let b = mod_ts_ap_build_ts2(&mut up, &mut t);
                        let bc = unsafe { c::cref_ModTsApBuildTs2(&mut cup, &mut ct) };
                        assert_eq!((b, ts_to_c(&t)), (bc, ct));
                        mod_ts_ap_observe_ts2(&mut dp, &t);
                        unsafe { c::cref_ModTsApObserveTs2(&mut cdp, &ct) };
                    }
                    assert_eq!(mod_ts_ap_resolve(&mut dp) as i32, unsafe { c::cref_ModTsApResolve(&mut cdp) });
                    assert_eq!(mod_ts_ap_resolve(&mut up) as i32, unsafe { c::cref_ModTsApResolve(&mut cup) });
                    same_ctx(&dp, &cdp, "dp");
                    same_ctx(&up, &cup, "up");
                }
            }
        }
    }
}
