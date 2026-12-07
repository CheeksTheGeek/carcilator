// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2) of `codec_gen3` against the C `Gen3*` functions: random operation sequences over four banks (C
//! nodes 0..3 / Rust `Gen3State`s), comparing every return value, every output buffer, and after every operation the LFSR of
//! every lane through the C `Gen3GetScramblerLfsr` (the precoder bit is compared through the outputs of the next precode).
//! Lanes include the out-of-range values the C functions guard against.

mod common;
use common::Rng;
use pcievhost::codec_gen3 as r3;
use pcievhost_cref::codec_gen3 as c3;
use std::sync::Mutex;

static C_LOCK: Mutex<()> = Mutex::new(());

const BANKS: usize = 4;

fn lane_of(r: &mut Rng) -> i32 {
    if r.below(20) == 0 { [-1, 16, 17, 100, i32::MIN, i32::MAX][r.below(6) as usize] } else { r.below(16) as i32 }
}

fn payload(r: &mut Rng) -> [u8; 16] {
    let mut p = [0u8; 16];
    for b in p.iter_mut() {
        *b = r.byte();
    }
    p
}

fn cls_of(r: &mut Rng) -> (r3::Gen3OsScramClass, i32) {
    match r.below(4) {
        0 => (r3::Gen3OsScramClass::Skp, 0),
        1 => (r3::Gen3OsScramClass::Ts, 1),
        2 => (r3::Gen3OsScramClass::Eieos, 2),
        _ => (r3::Gen3OsScramClass::Other, 3),
    }
}

fn check_lfsrs(states: &[r3::Gen3State; BANKS], ctx: &str) {
    for (node, st) in states.iter().enumerate() {
        for lane in 0..16 {
            assert_eq!(
                r3::gen3_get_scrambler_lfsr(lane, st),
                unsafe { c3::Gen3GetScramblerLfsr(lane, node as i32) },
                "lfsr node {node} lane {lane} {ctx}"
            );
        }
    }
}

#[test]
fn seeds_and_out_of_range_lanes_match_c() {
    let _g = C_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for lane in (-40..60).chain([i32::MIN, i32::MAX]) {
        assert_eq!(r3::gen3_lane_seed_value(lane), unsafe { c3::Gen3LaneSeedValue(lane) }, "lane {lane}");
    }
}

#[test]
fn random_operation_sequences_match_c() {
    let _g = C_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng::new(0x6E43);
    let mut states: [r3::Gen3State; BANKS] = Default::default();
    // C banks start as the all-zero statics of this process (nothing else in this binary touches them before)
    check_lfsrs(&states, "initial");

    for op in 0..40_000 {
        let n = r.below(BANKS as u32) as usize;
        let node = n as i32;
        let lane = lane_of(&mut r);
        let ctx = format!("op {op} node {node} lane {lane}");
        match r.below(16) {
            0 => {
                unsafe { c3::Gen3CodecInit(node) };
                r3::gen3_codec_init(&mut states[n]);
            }
            1 => {
                unsafe { c3::Gen3ScramblerSyncReset(node) };
                r3::gen3_scrambler_sync_reset(&mut states[n]);
            }
            2 => {
                let v = r.u32();
                unsafe { c3::Gen3ScramblerReseed(lane, node, v) };
                r3::gen3_scrambler_reseed(lane, &mut states[n], v);
            }
            3..=5 => {
                let b = r.byte();
                let (e, a) = unsafe { (c3::Gen3Scramble(b, lane, node), r3::gen3_scramble(b, lane, &mut states[n])) };
                assert_eq!(a, e, "scramble {ctx}");
            }
            6 => {
                let b = r.byte();
                let (e, a) = unsafe { (c3::Gen3Descramble(b, lane, node), r3::gen3_descramble(b, lane, &mut states[n])) };
                assert_eq!(a, e, "descramble {ctx}");
            }
            7 | 8 => {
                let b = r.byte();
                let (e, a) = unsafe { (c3::Gen3Precode(b, lane, node), r3::gen3_precode(b, lane, &mut states[n])) };
                assert_eq!(a, e, "precode {ctx}");
            }
            9 => {
                let b = r.byte();
                let (e, a) = unsafe { (c3::Gen3Deprecode(b, lane, node), r3::gen3_deprecode(b, lane, &mut states[n])) };
                assert_eq!(a, e, "deprecode {ctx}");
            }
            10 | 11 => {
                // legacy block encode/decode; sync is Data, OS or garbage
                let sync = [r3::GEN3_SYNC_DATA, r3::GEN3_SYNC_OS, 0, 3][r.below(4) as usize];
                let data = payload(&mut r);
                let cb = c3::Block130 { sync, data };
                let rb = r3::Block130 { sync, data };
                let (mut cout, mut csync) = ([0u8; 16], -1);
                let (mut aout, mut async_) = ([0u8; 16], -1);
                unsafe { c3::Gen3EncodeBlock(&cb, lane, node, cout.as_mut_ptr(), &mut csync) };
                r3::gen3_encode_block(&rb, lane, &mut states[n], &mut aout, Some(&mut async_));
                assert_eq!((aout, async_), (cout, csync), "encode_block {ctx}");

                let mut cdec = c3::Block130::default();
                let mut adec = r3::Block130::default();
                unsafe { c3::Gen3DecodeBlock(cout.as_ptr(), sync, lane, node, &mut cdec) };
                r3::gen3_decode_block(&aout, sync, lane, &mut states[n], &mut adec);
                assert_eq!((adec.sync, adec.data), (cdec.sync, cdec.data), "decode_block {ctx}");
            }
            12 | 13 => {
                let (cls, ci) = cls_of(&mut r);
                let data = payload(&mut r);
                let cb = c3::Block130 { sync: 9, data };
                let rb = r3::Block130 { sync: 9, data };
                let (mut cout, mut csync) = ([0u8; 16], -1);
                let (mut aout, mut async_) = ([0u8; 16], -1);
                unsafe { c3::Gen3EncodeOsBlock(&cb, ci, lane, node, cout.as_mut_ptr(), &mut csync) };
                r3::gen3_encode_os_block(&rb, cls, lane, &mut states[n], &mut aout, Some(&mut async_));
                assert_eq!((aout, async_), (cout, csync), "encode_os_block {ctx}");

                let (cls2, ci2) = cls_of(&mut r);
                let mut cdec = c3::Block130::default();
                let mut adec = r3::Block130::default();
                unsafe { c3::Gen3DecodeOsBlock(cout.as_ptr(), ci2, lane, node, &mut cdec) };
                r3::gen3_decode_os_block(&aout, cls2, lane, &mut states[n], &mut adec);
                assert_eq!((adec.sync, adec.data), (cdec.sync, cdec.data), "decode_os_block {ctx}");
            }
            14 => {
                let sync = r.u32() as i32;
                let p = payload(&mut r);
                let (mut cpack, mut apack) = ([0u8; 17], [0u8; 17]);
                unsafe { c3::Gen3PackBlock(sync, p.as_ptr(), cpack.as_mut_ptr()) };
                r3::gen3_pack_block(sync, &p, &mut apack);
                assert_eq!(apack, cpack, "pack {ctx}");

                let mut raw = [0u8; 17];
                for b in raw.iter_mut() {
                    *b = r.byte();
                }
                let (mut csync, mut asy) = (-1, -1);
                let (mut cp, mut ap) = ([0u8; 16], [0u8; 16]);
                unsafe { c3::Gen3UnpackBlock(raw.as_ptr(), &mut csync, cp.as_mut_ptr()) };
                r3::gen3_unpack_block(&raw, Some(&mut asy), &mut ap);
                assert_eq!((asy, ap), (csync, cp), "unpack {ctx}");
            }
            _ => {
                let v = r.u32();
                unsafe { c3::Gen3ScramblerReseed(lane, node, v) };
                r3::gen3_scrambler_reseed(lane, &mut states[n], v);
            }
        }
        check_lfsrs(&states, &ctx);
    }
}

#[test]
fn lockstep_tx_rx_through_the_rust_port_with_c_as_reference() {
    // A TX/RX pair as the codec uses it (per-packet reseed at the framing token, scramble then precode), each side run in
    // both C and Rust, long packets over every lane.
    let _g = C_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng::new(0x71);
    let (cn_tx, cn_rx) = (8, 9); // banks the random-sequence test (nodes 0..4) never touches
    let (mut tx, mut rx) = (r3::Gen3State::default(), r3::Gen3State::default());
    for _ in 0..200 {
        unsafe {
            c3::Gen3CodecInit(cn_tx);
            c3::Gen3CodecInit(cn_rx);
        }
        r3::gen3_codec_init(&mut tx);
        r3::gen3_codec_init(&mut rx);
        for _ in 0..200 {
            let lane = r.below(16) as i32;
            let b = r.byte();
            let pre = r.below(2) == 0;
            let (ct, at) = unsafe {
                let mut c = c3::Gen3Scramble(b, lane, cn_tx);
                let mut a = r3::gen3_scramble(b, lane, &mut tx);
                if pre {
                    c = c3::Gen3Precode(c, lane, cn_tx);
                    a = r3::gen3_precode(a, lane, &mut tx);
                }
                (c, a)
            };
            assert_eq!(at, ct);
            let (cr, ar) = unsafe {
                let (mut c, mut a) = (ct, at);
                if pre {
                    c = c3::Gen3Deprecode(c, lane, cn_rx);
                    a = r3::gen3_deprecode(a, lane, &mut rx);
                }
                (c3::Gen3Descramble(c, lane, cn_rx), r3::gen3_descramble(a, lane, &mut rx))
            };
            assert_eq!((ar, cr), (b, b));
        }
    }
}
