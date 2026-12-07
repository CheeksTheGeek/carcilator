// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared helpers of the A4 differential tests (G2): a deterministic RNG, a lock around the C library's static state, safe
//! wrappers over the `pcievhost-cref` externs, random parameter generators and bit-exact state comparison between the C
//! node `n` and a Rust `SiNodeState::new(n)`.
#![allow(dead_code)]

use pcievhost::si::channel::*;
use pcievhost::si::codec_si::*;
use pcievhost::si::eq::*;
use pcievhost_cref::{si_channel as cch, si_codec_si as csi, si_eq as ceq};
use std::sync::{Mutex, MutexGuard};

/// The C library keeps its state in process-wide statics: every test touching it holds this lock.
static C_LOCK: Mutex<()> = Mutex::new(());

pub fn c_lock() -> MutexGuard<'static, ()> {
    C_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Deterministic xorshift64* generator for the test inputs.
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `0..n`.
    pub fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 11) % n
    }
    /// Uniform in `[lo, hi)`.
    pub fn range_f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.below(den) < num
    }
    pub fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}

pub fn to_c(p: &SiParams) -> csi::SiParams_t {
    csi::SiParams_t {
        samplesPerUi: p.samples_per_ui,
        levels: p.levels,
        rngSeed: p.rng_seed,
        chLossNyquistDb: p.ch_loss_nyquist_db,
        noiseRmsV: p.noise_rms_v,
        rjRmsUi: p.rj_rms_ui,
        djPkUi: p.dj_pk_ui,
    }
}

pub fn from_c(p: &csi::SiParams_t) -> SiParams {
    SiParams {
        samples_per_ui: p.samplesPerUi,
        levels: p.levels,
        rng_seed: p.rngSeed,
        ch_loss_nyquist_db: p.chLossNyquistDb,
        noise_rms_v: p.noiseRmsV,
        rj_rms_ui: p.rjRmsUi,
        dj_pk_ui: p.djPkUi,
    }
}

/// Random SI parameters. `fast` keeps the oversample factor small so a lossy channel stays cheap in a debug build.
pub fn rand_params(r: &mut Rng, fast: bool) -> SiParams {
    let spui = if fast {
        r.pick(&[1, 2, 3, 4, 5, 8])
    } else {
        r.pick(&[1, 2, 3, 4, 7, 8, 16, 32, 32, 0, -3, 33, 64])
    };
    let loss = match r.below(8) {
        0 => 0.0,
        1 => -2.5,
        2 => f64::NAN,
        3 => r.range_f(0.0, 1.0),
        _ => r.range_f(1.0, 20.0),
    };
    let noise = match r.below(6) {
        0..=2 => 0.0,
        3 => -0.1,
        _ => r.range_f(0.01, 0.7),
    };
    let rj = match r.below(6) {
        0..=2 => 0.0,
        3 => f64::NAN,
        _ => r.range_f(0.001, 0.4),
    };
    let dj = match r.below(6) {
        0..=2 => 0.0,
        3 => -0.05,
        _ => r.range_f(0.001, 0.3),
    };
    SiParams {
        samples_per_ui: spui,
        levels: r.pick(&[2, 2, 2, 4, 4, 3, 0]),
        rng_seed: if r.chance(1, 2) { 0 } else { r.next() as u32 },
        ch_loss_nyquist_db: loss,
        noise_rms_v: noise,
        rj_rms_ui: rj,
        dj_pk_ui: dj,
    }
}

// ---------------------------------------------------------------- safe wrappers over the C library
pub fn c_configure(node: usize, p: Option<&SiParams>) {
    let cp = p.map(to_c);
    // SAFETY: plain value arguments; the pointer is valid or null for the call.
    unsafe { csi::SiConfigure(node as i32, cp.as_ref().map_or(std::ptr::null(), |x| x as *const _)) }
}
pub fn c_init(node: usize) {
    // SAFETY: plain value arguments.
    unsafe { csi::SiInit(node as i32) }
}
pub fn c_tx(node: usize, lane: usize, sym: u32) -> u32 {
    // SAFETY: plain value arguments.
    unsafe { csi::SiProcessSymbolTx(sym, lane as i32, node as i32) }
}
pub fn c_rx(node: usize, lane: usize, sym: u32) -> u32 {
    // SAFETY: plain value arguments.
    unsafe { csi::SiProcessSymbolRx(sym, lane as i32, node as i32) }
}
pub fn c_get_params(node: usize) -> SiParams {
    let mut o = csi::SiParams_t::default();
    // SAFETY: `o` is a valid out-pointer.
    unsafe { csi::SiGetParams(node as i32, &mut o) };
    from_c(&o)
}
pub fn c_eye(node: usize, lane: usize) -> (f64, f64) {
    let (mut h, mut w) = (0.0, 0.0);
    // SAFETY: valid out-pointers.
    unsafe { csi::SiGetEye(lane as i32, node as i32, &mut h, &mut w) };
    (h, w)
}
pub fn c_ber(node: usize, lane: usize) -> (f64, i64, i64) {
    let (mut b, mut bits, mut errs) = (0.0, 0i64, 0i64);
    // SAFETY: valid out-pointers (C long is 64-bit on this target).
    unsafe { csi::SiGetBer(lane as i32, node as i32, &mut b, &mut bits, &mut errs) };
    (b, bits, errs)
}
pub fn c_margin(node: usize, lane: usize) -> (f64, f64) {
    let (mut t, mut v) = (0.0, 0.0);
    // SAFETY: valid out-pointers.
    unsafe { csi::SiGetMarginOffsets(lane as i32, node as i32, &mut t, &mut v) };
    (t, v)
}
pub fn c_ffe_coeffs(node: usize, lane: usize) -> (f64, f64, f64) {
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    // SAFETY: valid out-pointers.
    unsafe { ceq::SiTxFfeGetCoeffs(lane as i32, node as i32, &mut a, &mut b, &mut c) };
    (a, b, c)
}

// ---------------------------------------------------------------- comparison
pub fn bits(x: f64) -> u64 {
    x.to_bits()
}

/// Compare every observable of the node's SI state, bit for bit, between C node `node` and the Rust state.
pub fn assert_node_equal(sn: &mut SiNodeState, tag: &str) {
    let node = sn.node;
    // The C getters that ensure initialisation do so on the C side only when called; mirror by calling both.
    let cp = c_get_params(node);
    let rp = si_get_params(sn);
    assert_eq!(params_bits(&cp), params_bits(&rp), "{tag}: params");

    for lane in 0..SI_MAX_LANES {
        let (ch, cw) = c_eye(node, lane);
        let (rh, rw) = si_get_eye(sn, lane);
        assert_eq!((bits(ch), bits(cw)), (bits(rh), bits(rw)), "{tag}: eye lane {lane}");
        let (cb, cbits, cerr) = c_ber(node, lane);
        let (rb, rbits, rerr) = si_get_ber(sn, lane);
        assert_eq!((bits(cb), cbits, cerr), (bits(rb), rbits, rerr), "{tag}: ber lane {lane}");
        for dir in 0..2usize {
            // SAFETY: plain value arguments.
            let c = unsafe { csi::SiGetRngState(lane as i32, node as i32, dir as i32) };
            assert_eq!(c, si_get_rng_state(sn, lane, dir), "{tag}: rng lane {lane} dir {dir}");
        }
        let (ct, cv) = c_margin(node, lane);
        let (rt, rv) = si_get_margin_offsets(sn, lane);
        assert_eq!((bits(ct), bits(cv)), (bits(rt), bits(rv)), "{tag}: margin lane {lane}");
        // SAFETY: plain value arguments.
        let cp4 = unsafe { csi::SiGetPam4Eye(lane as i32, node as i32) };
        assert_eq!(bits(cp4), bits(si_get_pam4_eye(sn, lane)), "{tag}: pam4 eye lane {lane}");
        // SAFETY: plain value arguments.
        let cseed = unsafe { csi::SiLaneSeedValue(lane as i32, node as i32) };
        assert_eq!(cseed, si_lane_seed_value(sn, lane), "{tag}: seed lane {lane}");
    }
    assert_channel_equal(node, &sn.chan, tag);
    assert_eq_equal(node, &sn.eq, tag);
}

fn params_bits(p: &SiParams) -> [u64; 7] {
    [
        p.samples_per_ui as u32 as u64,
        p.levels as u32 as u64,
        p.rng_seed as u64,
        bits(p.ch_loss_nyquist_db),
        bits(p.noise_rms_v),
        bits(p.rj_rms_ui),
        bits(p.dj_pk_ui),
    ]
}

pub fn assert_channel_equal(node: usize, c: &SiChan, tag: &str) {
    // SAFETY: plain value arguments.
    unsafe {
        assert_eq!(cch::SiChannelTaps(node as i32), si_channel_taps(c), "{tag}: taps");
        assert_eq!(cch::SiChannelActive(node as i32) != 0, si_channel_active(c), "{tag}: active");
        assert_eq!(cch::SiChannelDelaySamples(node as i32), si_channel_delay_samples(c), "{tag}: delay");
        assert_eq!(bits(cch::SiChannelDcGain(node as i32)), bits(si_channel_dc_gain(c)), "{tag}: dc gain");
        let n = cch::SiChannelTaps(node as i32);
        for i in -1..=n {
            assert_eq!(bits(cch::SiChannelTap(node as i32, i)), bits(si_channel_tap(c, i)), "{tag}: tap {i}");
        }
    }
}

pub fn assert_eq_equal(node: usize, eq: &SiEqBank, tag: &str) {
    for lane in 0..SI_MAX_LANES {
        let (a, b, c) = c_ffe_coeffs(node, lane);
        let (ra, rb, rc) = si_tx_ffe_get_coeffs(eq, lane);
        assert_eq!((bits(a), bits(b), bits(c)), (bits(ra), bits(rb), bits(rc)), "{tag}: ffe coeffs lane {lane}");
        // SAFETY: plain value arguments.
        unsafe {
            assert_eq!(ceq::SiTxFfeActive(lane as i32, node as i32) != 0, si_tx_ffe_active(eq, lane), "{tag}: ffe active {lane}");
            assert_eq!(ceq::SiCtleActive(lane as i32, node as i32) != 0, si_ctle_active(eq, lane), "{tag}: ctle active {lane}");
            assert_eq!(ceq::SiDfeActive(lane as i32, node as i32) != 0, si_dfe_active(eq, lane), "{tag}: dfe active {lane}");
            for f in [0.0, 0.125, 0.25, 0.5, 1.0] {
                assert_eq!(
                    bits(ceq::SiCtleGain(lane as i32, node as i32, f)),
                    bits(si_ctle_gain(eq, lane, f)),
                    "{tag}: ctle gain lane {lane} f {f}"
                );
            }
        }
    }
}
