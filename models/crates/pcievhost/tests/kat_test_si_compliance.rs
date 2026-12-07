// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_compliance.c` (Phase-W SI compliance-suite KAT, Movement V gate W): same vectors, same expected
//! values. The C `main` runs the four tests in order over one node and uses earlier results later, so one `#[test]`.
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use pcievhost::si::codec_si::*;
use pcievhost::si::compliance::*;
use pcievhost::si::margin::MarginShared;

const NODE: usize = 0;
const LANE: usize = 0;
const SPUI: i32 = 16;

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

fn show(tag: &str, r: &SiComplianceResult) {
    let ok = |b: bool| if b { "ok" } else { "X" };
    println!(
        "    {:<22} eyeH={:+.4} V ({})  COM={:+7.3} dB ({})  Vmargin={:.4} V ({})  Tmargin={:.4} UI ({})  => {}",
        tag,
        r.eye_height_v,
        ok(r.eye_pass),
        r.com_db,
        ok(r.com_pass),
        r.volt_margin_v,
        ok(r.volt_pass),
        r.time_margin_ui,
        ok(r.time_pass),
        if r.pass { "PASS" } else { "FAIL" }
    );
}

#[test]
fn si_compliance_kat() {
    let mut sn = SiNodeState::new(NODE);
    let msh = MarginShared::default(); // the C main never calls SiMarginSetParams
    si_init(&mut sn);
    println!("=== Phase-W SI compliance-suite KAT (Movement V, Gate W) ===");
    let lim = si_compliance_default_limits();
    println!(
        "    limits: eyeH>={:.3} V  COM>={:.1} dB  Vmargin>={:.3} V  Tmargin>={:.3} UI",
        lim.min_eye_height_v, lim.min_com_db, lim.min_volt_margin_v, lim.min_time_margin_ui
    );

    let mut clean = SiComplianceResult::default();
    let mut lossy = SiComplianceResult::default();
    let mut marg_noeq = SiComplianceResult::default();
    let mut marg_eq = SiComplianceResult::default();

    // 1. clean channel passes
    configure(&mut sn, 1.0, 0.01);
    let cp = si_compliance_check(&msh, &mut sn, LANE, false, Some(&lim), &mut clean);
    show("clean (1 dB)", &clean);
    report(
        "Test 1: a clean low-loss channel PASSES compliance on all four metrics",
        cp && clean.eye_pass && clean.com_pass && clean.volt_pass && clean.time_pass,
    );

    // 2. too-lossy channel fails even with EQ
    configure(&mut sn, 18.0, 0.02);
    let lp = si_compliance_check(&msh, &mut sn, LANE, true, Some(&lim), &mut lossy);
    show("too-lossy (18 dB +EQ)", &lossy);
    report("Test 2: a too-lossy channel FAILS compliance even with the equaliser", !lp);

    // 3. marginal channel: fails open-loop, EQ restores compliance
    configure(&mut sn, 6.0, 0.02);
    let mnp = si_compliance_check(&msh, &mut sn, LANE, false, Some(&lim), &mut marg_noeq);
    show("marginal (6 dB, no EQ)", &marg_noeq);
    configure(&mut sn, 6.0, 0.02); // reconfigure -> fresh channel before EQ run
    let mep = si_compliance_check(&msh, &mut sn, LANE, true, Some(&lim), &mut marg_eq);
    show("marginal (6 dB, +EQ)", &marg_eq);
    report(
        "Test 3: EQ brings a marginal channel from FAIL into compliance (and strictly improves COM + eye)",
        !mnp && mep && marg_eq.com_db > marg_noeq.com_db && marg_eq.eye_height_v > marg_noeq.eye_height_v,
    );

    // 4. overall verdict == AND of the four flags, checked against a PINNED truth table rather than by re-evaluating the
    //    same `a&&b&&c&&d` the implementation uses. PASS iff all four flags are set. Index = (eye<<3)|(com<<2)|(volt<<1)|time.
    let expect_pass: [i32; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let mut and_ok = true;
    for r in [&clean, &lossy, &marg_noeq, &marg_eq] {
        let idx = (if r.eye_pass { 8 } else { 0 })
            | (if r.com_pass { 4 } else { 0 })
            | (if r.volt_pass { 2 } else { 0 })
            | (if r.time_pass { 1 } else { 0 });
        if (r.pass as i32) != expect_pass[idx] {
            and_ok = false;
        }
    }
    report("Test 4: overall verdict matches the pinned PASS-iff-all-four truth table", and_ok);

    println!("SUMMARY: PASS (all 4 tests passed)");
}
