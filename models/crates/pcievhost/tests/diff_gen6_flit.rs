// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `gen6_flit`: typed flit build/parse, the TLP/DLLP byte-stream transmitter (push/flush with the emit
//! callback), the receiver, and L0p striping/destriping, driving the C object (through `pcievhost-cref`) and the Rust port on the
//! same deterministic inputs and comparing return values, output buffers, emitted flits and state.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::gen6_flit::*;
use pcievhost_cref::gen6_flit as c;
use std::os::raw::{c_int, c_void};

/// C emit callback collecting each flit into the `Vec<[u8; 256]>` that `u` points to.
unsafe extern "C" fn collect_c(flit: *const u8, u: *mut c_void) {
    let v = unsafe { &mut *(u as *mut Vec<[u8; 256]>) };
    let mut f = [0u8; 256];
    f.copy_from_slice(unsafe { std::slice::from_raw_parts(flit, 256) });
    v.push(f);
}

fn corrupt(r: &mut Rng, flit: &mut [u8; 256]) {
    match r.below(8) {
        0 => r.fill(flit),
        1..=3 => {
            for _ in 0..1 + r.below(4) {
                flit[r.below(256) as usize] ^= r.byte() | 1;
            }
        }
        _ => {}
    }
}

#[test]
fn diff_content_cap() {
    for v in 0..=5 {
        assert_eq!(unsafe { c::Gen6FlitContentCap(v) }, gen6_flit_content_cap(Gen6FlitVariant(v)), "variant {v}");
    }
}

#[test]
fn diff_build_parse() {
    let mut r = Rng::new(0x6F10);
    let (mut n_good, mut n_bad) = (0, 0);
    for case in 0..30_000 {
        let ty = if r.chance(2, 3) { r.range(1, 3) } else { r.range(0, 20) };
        let variant = if r.chance(5, 6) { r.range(0, 1) } else { r.range(0, 3) };
        let clen = match r.below(5) {
            0 => r.range(-5, 0),
            1 => r.range(0, 300),
            2 => 233,
            3 => 128,
            _ => r.range(0, 235),
        };
        let mut content = [0u8; 320];
        r.fill(&mut content);
        let use_null = r.chance(1, 10);

        let (mut fa, mut fb) = ([0x3Cu8; 256], [0x3Cu8; 256]);
        let na = unsafe {
            c::Gen6FlitBuild(ty, variant, if use_null { std::ptr::null() } else { content.as_ptr() }, clen, fa.as_mut_ptr())
        };
        let nb = gen6_flit_build(
            Gen6FlitType(ty),
            Gen6FlitVariant(variant),
            if use_null { None } else { Some(&content) },
            clen,
            &mut fb,
        );
        assert_eq!(na, nb, "build rc case {case}");
        if use_null {
            // C-BUG: with a NULL `content` the C leaves `payload[1..]` uninitialised (stack garbage) and packs it; the port
            // packs zeros. Only the header byte is defined, so compare that and the length field.
            assert_eq!(fa[..3], fb[..3], "build header (NULL content) case {case}");
            fa = fb; // the flit is not comparable; continue the parse comparison from the port's flit
        } else {
            assert_eq!(fa[..], fb[..], "build flit case {case} ty {ty} var {variant} clen {clen}");
        }

        // parse of the (possibly corrupted) flit, with every optional output present or NULL
        corrupt(&mut r, &mut fa);
        fb = fa;
        let mask = r.below(16);
        let (mut ta, mut tb) = (-77, Gen6FlitType(-77));
        let (mut va, mut vb) = (-77, Gen6FlitVariant(-77));
        let (mut oa, mut ob) = ([0x5Au8; 256], [0x5Au8; 256]);
        let (mut la, mut lb) = (-77, -77);
        let pa = unsafe {
            c::Gen6FlitParse(
                fa.as_mut_ptr(),
                if mask & 1 != 0 { &mut ta } else { std::ptr::null_mut() },
                if mask & 2 != 0 { &mut va } else { std::ptr::null_mut() },
                if mask & 4 != 0 { oa.as_mut_ptr() } else { std::ptr::null_mut() },
                if mask & 8 != 0 { &mut la } else { std::ptr::null_mut() },
            )
        };
        let pb = gen6_flit_parse(
            &mut fb,
            if mask & 1 != 0 { Some(&mut tb) } else { None },
            if mask & 2 != 0 { Some(&mut vb) } else { None },
            if mask & 4 != 0 { Some(&mut ob[..]) } else { None },
            if mask & 8 != 0 { Some(&mut lb) } else { None },
        );
        assert_eq!(pa, pb, "parse rc case {case}");
        assert_eq!((ta, va, la), (tb.0, vb.0, lb), "parse outputs case {case} mask {mask}");
        assert_eq!(oa[..], ob[..], "parse content case {case}");
        assert_eq!(fa[..], fb[..], "parse flit-after case {case}");
        if pa == 0 {
            n_good += 1;
        } else {
            n_bad += 1;
        }
    }
    println!("diff_gen6_flit build/parse: {n_good} good, {n_bad} bad");
    assert!(n_good > 5000 && n_bad > 5000);
}

#[test]
fn diff_rx() {
    let mut r = Rng::new(0x6F11);
    let (mut n_app, mut n_zero, mut n_bad) = (0, 0, 0);
    for case in 0..30_000 {
        let ty = if r.chance(1, 2) { 1 } else { r.range(0, 5) };
        let variant = r.range(0, 1);
        let clen = r.range(0, 233);
        let mut content = [0u8; 256];
        r.fill(&mut content);
        let mut fa = [0u8; 256];
        unsafe { c::Gen6FlitBuild(ty, variant, content.as_ptr(), clen, fa.as_mut_ptr()) };
        corrupt(&mut r, &mut fa);
        let mut fb = fa;
        let (mut oa, mut ob) = ([0x66u8; 256], [0x66u8; 256]);
        let (mut aa, mut ab) = (-9, -9);
        let with_out = r.chance(9, 10);
        let with_app = r.chance(9, 10);
        let ra = unsafe {
            c::Gen6FlitRx(
                fa.as_mut_ptr(),
                if with_out { oa.as_mut_ptr() } else { std::ptr::null_mut() },
                if with_app { &mut aa } else { std::ptr::null_mut() },
            )
        };
        let rb = gen6_flit_rx(
            &mut fb,
            if with_out { Some(&mut ob[..]) } else { None },
            if with_app { Some(&mut ab) } else { None },
        );
        assert_eq!((ra, aa), (rb, ab), "rx case {case}");
        assert_eq!(oa[..], ob[..], "rx out case {case}");
        assert_eq!(fa[..], fb[..], "rx flit-after case {case}");
        if ra != 0 {
            n_bad += 1;
        } else if aa > 0 {
            n_app += 1;
        } else {
            n_zero += 1;
        }
    }
    println!("diff_gen6_flit rx: {n_app} delivered, {n_zero} no-content, {n_bad} bad");
    assert!(n_app > 3000 && n_zero > 1000 && n_bad > 3000);
}

#[test]
fn diff_tx_push_flush() {
    let mut r = Rng::new(0x6F12);
    let (mut n_emit, mut n_flush) = (0usize, 0);
    for scenario in 0..3000 {
        let variant = if r.chance(1, 2) { 0 } else if r.chance(4, 5) { 1 } else { r.range(2, 4) };
        let mut ta = c::Gen6FlitTx_t { buf: [0x99; 234], fill: 55, variant: 77 };
        let mut tb = Gen6FlitTx { buf: [0x99; 234], fill: 55, variant: Gen6FlitVariant(77) };
        unsafe { c::Gen6FlitTxInit(&mut ta, variant) };
        gen6_flit_tx_init(&mut tb, Gen6FlitVariant(variant));
        assert_eq!((ta.fill, ta.variant), (tb.fill, tb.variant.0), "init scenario {scenario}");

        for op in 0..r.range(1, 14) {
            let what = format!("scenario {scenario} op {op}");
            if r.chance(3, 4) {
                let len = match r.below(6) {
                    0 => 0,
                    1 => r.range(1, 20),
                    2 => 233,
                    3 => 128,
                    4 => r.range(200, 700),
                    _ => r.range(0, 1200),
                };
                let mut data = vec![0u8; len as usize];
                r.fill(&mut data);
                let mut ea: Vec<[u8; 256]> = Vec::new();
                let mut eb: Vec<[u8; 256]> = Vec::new();
                let with_emit = r.chance(9, 10);
                let na = unsafe {
                    c::Gen6FlitTxPush(
                        &mut ta,
                        data.as_ptr(),
                        len as c_int,
                        if with_emit { Some(collect_c) } else { None },
                        &mut ea as *mut Vec<[u8; 256]> as *mut c_void,
                    )
                };
                let nb = {
                    let mut f = |fl: &[u8; 256]| eb.push(*fl);
                    gen6_flit_tx_push(&mut tb, &data, len, if with_emit { Some(&mut f) } else { None })
                };
                assert_eq!(na, nb, "push rc {what}");
                assert_eq!(ea, eb, "push emitted flits {what}");
                n_emit += eb.len();
            } else {
                let mut ea: Vec<[u8; 256]> = Vec::new();
                let mut eb: Vec<[u8; 256]> = Vec::new();
                let with_emit = r.chance(9, 10);
                let na = unsafe {
                    c::Gen6FlitTxFlush(
                        &mut ta,
                        if with_emit { Some(collect_c) } else { None },
                        &mut ea as *mut Vec<[u8; 256]> as *mut c_void,
                    )
                };
                let nb = {
                    let mut f = |fl: &[u8; 256]| eb.push(*fl);
                    gen6_flit_tx_flush(&mut tb, if with_emit { Some(&mut f) } else { None })
                };
                assert_eq!(na, nb, "flush rc {what}");
                assert_eq!(ea, eb, "flush emitted flits {what}");
                n_flush += na as usize;
            }
            assert_eq!(ta.buf[..], tb.buf[..], "buf {what}");
            assert_eq!((ta.fill, ta.variant), (tb.fill, tb.variant.0), "state {what}");
        }
    }
    println!("diff_gen6_flit tx: {n_emit} flits emitted by push, {n_flush} by flush");
    assert!(n_emit > 5000 && n_flush > 500);
}

#[test]
fn diff_stripe_destripe() {
    let mut r = Rng::new(0x6F13);
    // every lane count 0..=16 (and negatives), random flits
    for n_active in -2..=16 {
        for _ in 0..200 {
            let mut flit = [0u8; 256];
            r.fill(&mut flit);

            let mut la_c = [[0xEEu8; 256]; 16];
            let mut la_r = [[0xEEu8; 256]; 16];
            let mut cnt_c = [-1i32; 16];
            let mut cnt_r = [-1i32; 16];
            unsafe { c::Gen6FlitStripe(flit.as_ptr(), n_active, la_c.as_mut_ptr(), cnt_c.as_mut_ptr()) };
            gen6_flit_stripe(&flit, n_active, &mut la_r, &mut cnt_r);
            assert_eq!(cnt_c, cnt_r, "stripe counts n={n_active}");
            assert_eq!(la_c, la_r, "stripe lanes n={n_active}");

            // destripe of the striped data and of unrelated random lane buffers
            let (mut oc, mut or) = ([0x11u8; 256], [0x11u8; 256]);
            unsafe { c::Gen6FlitDestripe(oc.as_mut_ptr(), n_active, la_c.as_ptr()) };
            gen6_flit_destripe(&mut or, n_active, &la_r);
            assert_eq!(oc[..], or[..], "destripe n={n_active}");
            if n_active >= 1 {
                assert_eq!(or[..], flit[..], "round trip n={n_active}");
            }
            let mut rnd_lanes = [[0u8; 256]; 16];
            for l in rnd_lanes.iter_mut() {
                r.fill(l);
            }
            unsafe { c::Gen6FlitDestripe(oc.as_mut_ptr(), n_active, rnd_lanes.as_ptr()) };
            gen6_flit_destripe(&mut or, n_active, &rnd_lanes);
            assert_eq!(oc[..], or[..], "destripe random lanes n={n_active}");
        }
    }
}
