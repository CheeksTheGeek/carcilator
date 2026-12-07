// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_margin.c` (Phase-F SI lane-margining KAT, gate F): same vectors, same expected values.
//! The C `main` runs the four tests in order (Test 2 reads the profile Test 1 saved, and the process-global margin
//! parameters are set once), so they run in order inside one `#[test]`.
#![allow(clippy::needless_range_loop)]
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use pcievhost::libm;
use pcievhost::si::codec_si::*;
use pcievhost::si::margin::*;

const NODE: usize = 0;
const LANE: usize = 0;

// Measurement parameters shared by the whole KAT.
const SPUI: i32 = 16; // oversample factor (timing-offset resolution)
const SIGMA: f64 = 0.05; // injected Gaussian noise RMS (finite eye edges)
const TARGET: f64 = 1.0e-3; // margin pass/fail BER
const STEPS: usize = 15; // odd => exact centre at offset 0
const MAX_T_UI: f64 = 0.50; // timing sweep half-range (UI)
const MAX_V_V: f64 = 0.90; // voltage sweep half-range (volts)

fn report(name: &str, ok: bool) {
    println!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
    assert!(ok, "{name}");
}

fn configure(sn: &mut SiNodeState, loss_db: f64, sigma: f64) {
    let p = SiParams {
        samples_per_ui: SPUI,
        levels: SI_DEFAULT_LEVELS,
        rng_seed: 0,
        ch_loss_nyquist_db: loss_db,
        noise_rms_v: sigma,
        rj_rms_ui: 0.0,
        dj_pk_ui: 0.0,
    };
    si_configure(sn, Some(&p));
}

/// Warm up + fold a clean steady-state eye for cross-checking the margin.
fn measure_eye_height(sn: &mut SiNodeState, lane: usize) -> f64 {
    let mut st: u32 = 0x1234u32 ^ ((sn.node * 16 + lane) as u32);
    for _ in 0..400 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_eye_reset(sn, lane);
    for _ in 0..2000 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_get_eye(sn, lane).0
}

/// Saved lossy-eye sweeps for the symmetry test (captured during Test 1).
#[derive(Default)]
struct Saved {
    t_off: [f64; STEPS],
    t_ber: [f64; STEPS],
    v_off: [f64; STEPS],
    v_ber: [f64; STEPS],
    saved: bool,
}

/// Test 1: margin map tracks the eye -- positive margins that shrink with loss.
fn test_margin_tracks_eye(sh: &MarginShared, sn: &mut SiNodeState, sv: &mut Saved) {
    let mut ok = true;
    let loss = [0.0, 2.0, 4.0, 6.0, 8.0];
    let n = loss.len();
    let mut tm = [0.0f64; 8];
    let mut vm = [0.0f64; 8];
    let mut eh = [0.0f64; 8];

    println!("    margin map vs eye (spui={SPUI}, noise sigma={SIGMA:.2}, BER target={TARGET:e}):");
    println!("       {:<8} {:<10} {:<14} {:<16}", "loss dB", "eye H (V)", "time-margin UI", "volt-margin V");

    for i in 0..n {
        configure(sn, loss[i], SIGMA);
        eh[i] = measure_eye_height(sn, LANE);

        // Scan into per-iteration locals so each loss keeps its OWN profile.
        let mut t_off = [0.0f64; STEPS];
        let mut t_ber = [0.0f64; STEPS];
        let mut v_off = [0.0f64; STEPS];
        let mut v_ber = [0.0f64; STEPS];
        tm[i] = si_margin_scan_time(sh, sn, LANE, MAX_T_UI, STEPS as i32, Some(&mut t_off), Some(&mut t_ber));
        vm[i] = si_margin_scan_voltage(sh, sn, LANE, MAX_V_V, STEPS as i32, Some(&mut v_off), Some(&mut v_ber));

        println!("       {:<8.1} {:<10.4} {:<14.4} {:<16.4}", loss[i], eh[i], tm[i], vm[i]);

        // Capture the representative partly-closed eye (loss 6 dB) for Test 2.
        if loss[i] == 6.0 {
            sv.t_off = t_off;
            sv.t_ber = t_ber;
            sv.v_off = v_off;
            sv.v_ber = v_ber;
            sv.saved = true;
        }
    }

    // (a) all margins strictly positive (the eye is open at every tested loss).
    for i in 0..n {
        if !(tm[i] > 0.0 && vm[i] > 0.0) {
            println!("       -> non-positive margin at loss {:.0} dB (t={:.4} v={:.4})", loss[i], tm[i], vm[i]);
            ok = false;
        }
    }

    // (b) monotonic non-increasing in loss (tolerate a one-step statistical wiggle; the grid quantizes the margin to one
    //     step).
    let t_step = 2.0 * MAX_T_UI / (STEPS - 1) as f64;
    let v_step = 2.0 * MAX_V_V / (STEPS - 1) as f64;
    for i in 1..n {
        if tm[i] > tm[i - 1] + 1.01 * t_step {
            println!("       -> time-margin rose with loss at {:.0} dB", loss[i]);
            ok = false;
        }
        if vm[i] > vm[i - 1] + 1.01 * v_step {
            println!("       -> volt-margin rose with loss at {:.0} dB", loss[i]);
            ok = false;
        }
        if eh[i] > eh[i - 1] + 1e-6 {
            println!("       -> eye height rose with loss at {:.0} dB", loss[i]);
            ok = false;
        }
    }

    // (c) overall shrink: the worst-loss margin is at least one step below the best-loss margin (the eye demonstrably closes
    //     as loss rises).
    if !(tm[n - 1] <= tm[0] - t_step + 1e-9) {
        println!("       -> time-margin did not shrink ({:.4} -> {:.4})", tm[0], tm[n - 1]);
        ok = false;
    }
    if !(vm[n - 1] <= vm[0] - v_step + 1e-9) {
        println!("       -> volt-margin did not shrink ({:.4} -> {:.4})", vm[0], vm[n - 1]);
        ok = false;
    }

    report("Test 1: time & voltage margins are positive and shrink as loss closes the eye", ok);
}

/// Test 2 helper: the BER bathtub/eye-contour is valley-shaped about the eye centre.
fn check_bathtub(axis: &str, off: &[f64], ber: &[f64], steps: usize, ok: &mut bool) {
    let c = steps / 2; // exact centre (STEPS is odd)
    let eps = 2.0e-4; // absorbs ~10 errors in 48000 bits

    // (a) the eye centre is the global-minimum BER (the floor of the bathtub).
    for i in 0..steps {
        if ber[c] > ber[i] + 1e-12 {
            println!("       -> {axis}: centre BER {:.3e} not the minimum ({:.3e} at off {:.4})", ber[c], ber[i], off[i]);
            *ok = false;
        }
    }

    // (a2) BER is monotonic non-decreasing moving OUTWARD from the centre on both sides (the bathtub/eye-contour shape),
    //      tolerating a tiny statistical dip.
    for i in c..steps - 1 {
        if ber[i + 1] < ber[i] - eps {
            println!("       -> {axis}: not rising toward +edge at off {:.4}", off[i + 1]);
            *ok = false;
        }
    }
    for i in (1..=c).rev() {
        if ber[i - 1] < ber[i] - eps {
            println!("       -> {axis}: not rising toward -edge at off {:.4}", off[i - 1]);
            *ok = false;
        }
    }

    // (b) the centre passes the target and both edges fail it clearly (>10x).
    if !(ber[c] <= TARGET) {
        println!("       -> {axis}: centre BER {:.3e} exceeds target", ber[c]);
        *ok = false;
    }
    if !(ber[0] > 10.0 * TARGET && ber[steps - 1] > 10.0 * TARGET) {
        println!(
            "       -> {axis}: edges not clearly worse than centre ({:.3e} / {:.3e} vs {:.3e})",
            ber[0],
            ber[steps - 1],
            ber[c]
        );
        *ok = false;
    }
}

fn test_symmetry_centre(sv: &Saved) {
    let mut ok = true;
    if !sv.saved {
        report("Test 2: BER bathtub valley-shaped about the eye centre", false);
        return;
    }

    println!("    eye-contour at 6 dB (centre = lowest BER, edges = highest):");
    println!("       {:<12} {:<13}   {:<12} {:<13}", "t-off(UI)", "BER", "v-off(V)", "BER");
    for i in 0..STEPS {
        println!("       {:<+12.4} {:<13.3e}   {:<+12.4} {:<13.3e}", sv.t_off[i], sv.t_ber[i], sv.v_off[i], sv.v_ber[i]);
    }

    check_bathtub("time", &sv.t_off, &sv.t_ber, STEPS, &mut ok);
    check_bathtub("voltage", &sv.v_off, &sv.v_ber, STEPS, &mut ok);

    report("Test 2: BER is lowest at the eye centre and rises toward both edges (bathtub)", ok);
}

/// Test 3: command/response protocol round-trip vs the direct scan.
fn test_command_protocol(sh: &MarginShared, sn: &mut SiNodeState) {
    let mut ok = true;
    configure(sn, 6.0, SIGMA);

    // (a) capability report.
    let caps = si_margin_command(sh, sn, LANE, SI_MARGIN_REPORT_CAPS, 0);
    if !(caps.valid != 0
        && caps.num_timing_steps == SI_MARGIN_NUM_TIMING_STEPS
        && caps.num_voltage_steps == SI_MARGIN_NUM_VOLTAGE_STEPS
        && (caps.max_timing_offset_ui - SI_MARGIN_MAX_TIMING_UI).abs() < 1e-12
        && (caps.max_voltage_offset_v - SI_MARGIN_MAX_VOLTAGE_V).abs() < 1e-12)
    {
        println!("       -> REPORT_CAPS returned wrong capabilities");
        ok = false;
    }
    println!(
        "    caps: {} timing steps (max {:.2} UI), {} voltage steps (max {:.2} V)",
        caps.num_timing_steps, caps.max_timing_offset_ui, caps.num_voltage_steps, caps.max_voltage_offset_v
    );

    si_margin_command(sh, sn, LANE, SI_MARGIN_SET_ERROR_LIMIT, 1000000);

    // (b) step timing to index +10 and check the response against INDEPENDENT expectations: the offset is the
    //     hand-computed step size and the engine measures a fixed, known number of decision bits.
    let tk = 10;
    let rt = si_margin_command(sh, sn, LANE, SI_MARGIN_STEP_TIMING, tk);
    let expect_off_ui = 10.0 * (0.50 / 16.0); // step tk * (MAX_UI/NUM_STEPS) = 0.3125 UI, pinned
    let expect_bits: i64 = 3000 * 16; // g_nsym(=3000) symbols * 16 UI = 48000 bits, pinned
    println!(
        "    STEP_TIMING({tk}): off={:.4} UI (expect {:.4})  err={} bits={} (expect {})  BER={:.3e}",
        rt.time_offset_ui, expect_off_ui, rt.error_count, rt.bit_count, expect_bits, rt.ber
    );
    if !(rt.valid != 0 && rt.timing_step == tk && (rt.time_offset_ui - expect_off_ui).abs() < 1e-9 && rt.bit_count == expect_bits) {
        println!("       -> STEP_TIMING response did not match the pinned expectations");
        ok = false;
    }

    // (b2) Known-answer BER against an analytic Q-function reference, computed a DIFFERENT way from the counting engine. At
    //      loss 0 the NRZ decision distance is the full unit swing (1.0 V), so with Gaussian noise sigma the centre-eye BER
    //      must be BER = 0.5*erfc(1/(sigma*sqrt2)). Use a noise level (sigma=0.5) that produces ~1000 errors so the
    //      estimate is statistically tight.
    configure(sn, 0.0, 0.5);
    let (kmeas, kb, keu) = si_margin_measure_at(sh, sn, LANE, 0.0, 0.0);
    let kref = 0.5 * libm::erfc(1.0 / (0.5 * 2.0f64.sqrt())); // ~0.02275
    println!("    KAT BER @ loss0 sigma0.5: measured={kmeas:.4e}  analytic Q={kref:.4e}  ({keu}/{kb})");
    if !(kmeas > 0.80 * kref && kmeas < 1.20 * kref) {
        println!("       -> centre BER off the analytic Q-function reference");
        ok = false;
    }
    configure(sn, 6.0, SIGMA); // restore the 6 dB operating point for the rest

    // (c) go to normal settings clears the offset at the slicer.
    let rn = si_margin_command(sh, sn, LANE, SI_MARGIN_NO_COMMAND, 0);
    let (to, vo) = si_get_margin_offsets(sn, LANE);
    if !(rn.valid != 0 && rn.timing_step == 0 && rn.voltage_step == 0 && to == 0.0 && vo == 0.0) {
        println!("       -> NO_COMMAND did not restore normal settings (off {to:.3}/{vo:.3})");
        ok = false;
    }

    // (d) step voltage to index +20; check against INDEPENDENT pinned values (the hand-computed step size and the fixed
    //     decision-bit count), not the function under test re-run with identical args.
    let vk = 20;
    let rv = si_margin_command(sh, sn, LANE, SI_MARGIN_STEP_VOLTAGE, vk);
    let expect_off_v = 20.0 * (0.90 / 32.0); // vk * (MAX_V/NUM_STEPS) = 0.5625 V, pinned
    println!(
        "    STEP_VOLTAGE({vk}): off={:.4} V (expect {:.4})  err={} bits={} (expect {})  BER={:.3e}",
        rv.volt_offset_v, expect_off_v, rv.error_count, rv.bit_count, expect_bits, rv.ber
    );
    if !(rv.valid != 0 && rv.voltage_step == vk && (rv.volt_offset_v - expect_off_v).abs() < 1e-9 && rv.bit_count == expect_bits) {
        println!("       -> STEP_VOLTAGE response did not match the pinned expectations");
        ok = false;
    }

    // (e) error-count limit: a small limit at a high-error edge step flags "exceeded"; a centre step under a generous limit
    //     does not.
    si_margin_command(sh, sn, LANE, SI_MARGIN_NO_COMMAND, 0);
    si_margin_command(sh, sn, LANE, SI_MARGIN_SET_ERROR_LIMIT, 5);
    let re = si_margin_command(sh, sn, LANE, SI_MARGIN_STEP_TIMING, 14);
    si_margin_command(sh, sn, LANE, SI_MARGIN_NO_COMMAND, 0);
    si_margin_command(sh, sn, LANE, SI_MARGIN_SET_ERROR_LIMIT, 1000000);
    let rc = si_margin_command(sh, sn, LANE, SI_MARGIN_STEP_TIMING, 0);
    println!(
        "    error-limit: edge step exceeded={} (errs={}), centre step exceeded={} (errs={})",
        re.error_limit_exceeded, re.error_count, rc.error_limit_exceeded, rc.error_count
    );
    if !(re.error_limit_exceeded == 1 && rc.error_limit_exceeded == 0) {
        println!("       -> error-count-limit flag wrong");
        ok = false;
    }

    // (f) REPORT_STATUS echoes the stored error count without re-measuring.
    let rs = si_margin_command(sh, sn, LANE, SI_MARGIN_REPORT_STATUS, 0);
    if !(rs.valid != 0 && rs.error_count == rc.error_count && rs.bit_count == rc.bit_count) {
        println!("       -> REPORT_STATUS did not echo the current step status");
        ok = false;
    }

    si_margin_command(sh, sn, LANE, SI_MARGIN_NO_COMMAND, 0);
    report("Test 3: margining command/response round-trips and matches the direct scan", ok);
}

/// Test 4: margining off => datapath byte-identical (preserves the matrix).
fn test_off_byte_identical(sh: &MarginShared, sn: &mut SiNodeState) {
    let mut ok = true;

    // (a) untouched margining: open eye, no noise => bit-exact + BER 0.
    configure(sn, 0.0, 0.0);
    let (to, vo) = si_get_margin_offsets(sn, LANE);
    if !(to == 0.0 && vo == 0.0) {
        println!("       -> default margin offsets not zero");
        ok = false;
    }

    for b in 0..=0xffu32 {
        if !ok {
            break;
        }
        if si_process_symbol_tx(sn, b, LANE) != b {
            println!("       -> round-trip not exact at byte {b} (margining off)");
            ok = false;
        }
    }

    si_ber_reset(sn, LANE);
    let mut st = 0xBEEF1234u32;
    for _ in 0..20000 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, LANE);
    }
    let (_ber, bits, errs) = si_get_ber(sn, LANE);
    if !(bits > 0 && errs == 0) {
        println!("       -> open-eye BER non-zero with margining off (errs={errs})");
        ok = false;
    }

    // (b) the engine restores normal settings after a sweep: run a full scan, issue NO_COMMAND, then the plain round-trip is
    //     again bit-exact and the slicer offsets read back zero (the live datapath is left unchanged).
    configure(sn, 0.0, 0.0);
    let _ = si_margin_scan_time(sh, sn, LANE, MAX_T_UI, STEPS as i32, None, None);
    let _ = si_margin_scan_voltage(sh, sn, LANE, MAX_V_V, STEPS as i32, None, None);
    si_margin_command(sh, sn, LANE, SI_MARGIN_NO_COMMAND, 0);
    let (to, vo) = si_get_margin_offsets(sn, LANE);
    if !(to == 0.0 && vo == 0.0) {
        println!("       -> slicer not restored to normal settings after sweep ({to:.3}/{vo:.3})");
        ok = false;
    }
    for b in 0..=0xffu32 {
        if !ok {
            break;
        }
        if si_process_symbol_tx(sn, b, LANE) != b {
            println!("       -> round-trip not exact at byte {b} (after sweep)");
            ok = false;
        }
    }

    report("Test 4: margining off => bit-exact datapath, BER 0, restored after sweep", ok);
}

#[test]
fn si_margin_kat() {
    println!("=== Phase-F SI lane-margining KAT (Gate F) ===");

    let mut sh = MarginShared::default();
    si_margin_set_params(&mut sh, TARGET, 3000 /*nsym*/, 64 /*warmup*/);
    let mut sn = SiNodeState::new(NODE);
    let mut sv = Saved::default();

    test_margin_tracks_eye(&sh, &mut sn, &mut sv);
    test_symmetry_centre(&sv);
    test_command_protocol(&sh, &mut sn);
    test_off_byte_identical(&sh, &mut sn);

    println!("------------------------------------------------------------");
    println!("SUMMARY: PASS (all 4 tests passed)");
}
