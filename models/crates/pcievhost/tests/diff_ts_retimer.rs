// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2): `ts_retimer` against the C header-only functions, through the `c/shims.c` wrappers. The latch is
//! driven with long deterministic pseudo-random operation sequences (biased to produce runs of eight) and the whole latch
//! state is compared after every operation.

mod common;

use common::Rng;
use pcievhost::ts_retimer::*;
use pcievhost_cref::ts_retimer as c;

fn to_c(l: &TsRetimerLatch) -> c::TsRetimerLatch_t {
    c::TsRetimerLatch_t { rp_last: l.rp_last, rp_run: l.rp_run, rp_qual: l.rp_qual, two_last: l.two_last, two_run: l.two_run, two_qual: l.two_qual }
}

#[test]
fn encode_and_decode_control() {
    // Every 8-bit base control with every flag combination.
    for base in 0..=0xFFi32 {
        for rp in [0, 1] {
            for two in [0, 1] {
                for r in [0, 1] {
                    assert_eq!(
                        ts_retimer_encode_control(base, rp, two, r),
                        unsafe { c::cref_TsRetimerEncodeControl(base, rp, two, r) },
                        "base={base:#x} rp={rp} two={two} r={r}"
                    );
                }
            }
        }
        for r in [0, 1] {
            assert_eq!(ts_retimer_present_from_control(base, r), unsafe { c::cref_TsRetimerPresentFromControl(base, r) });
            assert_eq!(ts_two_retimers_from_control(base, r), unsafe { c::cref_TsTwoRetimersFromControl(base, r) });
        }
    }
    let mut rng = Rng::new(0x7512_0001);
    for _ in 0..50_000 {
        let (base, rp, two, r) = (rng.i32(), rng.i32(), rng.i32(), rng.i32());
        assert_eq!(ts_retimer_encode_control(base, rp, two, r), unsafe { c::cref_TsRetimerEncodeControl(base, rp, two, r) });
        assert_eq!(ts_retimer_present_from_control(base, r), unsafe { c::cref_TsRetimerPresentFromControl(base, r) });
        assert_eq!(ts_two_retimers_from_control(base, r), unsafe { c::cref_TsTwoRetimersFromControl(base, r) });
        assert_eq!(ts_retimer_is_rate_2p5(base), unsafe { c::cref_TsRetimerIsRate2p5(base) });
    }
    for rate in -2..=0x3FFi32 {
        assert_eq!(ts_retimer_is_rate_2p5(rate), unsafe { c::cref_TsRetimerIsRate2p5(rate) }, "rate {rate:#x}");
    }
}

#[test]
fn latch_random_operation_sequences() {
    let mut rng = Rng::new(0x7512_0002);
    for seq in 0..40 {
        let mut rl = TsRetimerLatch::default();
        let mut cl = c::TsRetimerLatch_t::default();
        // Identical, non-zero garbage start on some sequences (the C latch is reset by the engine, but the observe path must
        // behave the same from any state).
        if seq % 4 == 3 {
            for i in 0..16 {
                rl.rp_last[i] = rng.range(0, 2) as u8;
                rl.rp_run[i] = rng.byte();
                rl.rp_qual[i] = rng.range(0, 2) as u8;
                rl.two_last[i] = rng.range(0, 4) as u8;
                rl.two_run[i] = rng.byte();
                rl.two_qual[i] = rng.range(0, 2) as u8;
            }
            cl = to_c(&rl);
        } else {
            ts_retimer_latch_reset(&mut rl);
            unsafe { c::cref_TsRetimerLatchReset(&mut cl) };
        }
        assert_eq!(to_c(&rl), cl);

        let mut last_control = [0x10i32; 20];
        for step in 0..6_000 {
            if rng.chance(1, 800) {
                ts_retimer_latch_reset(&mut rl);
                unsafe { c::cref_TsRetimerLatchReset(&mut cl) };
            } else {
                // Mostly in-range lanes, sometimes out of range.
                let lane = if rng.chance(1, 12) { rng.range(-3, 20) } else { rng.range(0, 4) };
                let li = lane.clamp(0, 19) as usize;
                let control = if rng.chance(9, 10) {
                    last_control[li]
                } else {
                    let v = rng.pick(&[0x00, 0x10, 0x20, 0x30, 0x0f, 0x3f, 0xC0, 0xF0]);
                    if rng.chance(1, 8) { rng.i32() } else { v }
                };
                last_control[li] = control;
                let r2p5 = if rng.chance(1, 10) { rng.range(0, 3) } else { 1 };
                ts_retimer_latch_observe_ts2(&mut rl, lane, control, r2p5);
                unsafe { c::cref_TsRetimerLatchObserveTs2(&mut cl, lane, control, r2p5) };
            }
            assert_eq!(to_c(&rl), cl, "seq {seq} step {step}");

            if step % 7 == 0 {
                let caps = match rng.range(0, 6) {
                    0 => 0,
                    1 => LNKCAP2_RETIMER_DET_SUP,
                    2 => LNKCAP2_TWO_RETIMERS_DET_SUP,
                    3 => LNKCAP2_RETIMER_DET_SUP | LNKCAP2_TWO_RETIMERS_DET_SUP,
                    _ => rng.u32(),
                };
                let lanes = rng.range(-2, 22);
                assert_eq!(
                    ts_retimer_link_status2(&rl, caps, lanes),
                    unsafe { c::cref_TsRetimerLinkStatus2(&cl, caps, lanes) },
                    "seq {seq} step {step} caps={caps:#x} lanes={lanes}"
                );
            }
        }
    }
}
