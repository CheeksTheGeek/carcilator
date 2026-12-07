// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::compliance` against the C `si_compliance.c`: the default limit set and the full compliance
//! check (eye height, COM, voltage and timing margin, per-metric and overall verdicts) are compared bit for bit on random
//! channels, with and without the equalizer and with default or explicit limits, together with the SI state of the node
//! afterwards. A check drives about 2400 eye symbols plus 42 margin measurements, so the case count is below 10 000; the
//! margin engine's measurement length is shortened identically on both sides (`SiMarginSetParams`).
#[path = "common_si/mod.rs"]
mod common;
#[path = "common_si5/mod.rs"]
mod common5;

use common::*;
use common5::*;
use pcievhost::si::compliance::*;
use pcievhost::si::margin::*;
use pcievhost_cref::si_compliance as cc;
use pcievhost_cref::si_margin as cm;

const BASE: usize = 0;
const NODES: usize = 12;

fn res_bits(r: &SiComplianceResult) -> Vec<u64> {
    vec![
        r.eye_height_v.to_bits(),
        r.com_db.to_bits(),
        r.volt_margin_v.to_bits(),
        r.time_margin_ui.to_bits(),
        r.eye_pass as u64,
        r.com_pass as u64,
        r.volt_pass as u64,
        r.time_pass as u64,
        r.pass as u64,
    ]
}

fn cres_bits(r: &cc::SiComplianceResult_t) -> Vec<u64> {
    vec![
        r.eyeHeightV.to_bits(),
        r.comDb.to_bits(),
        r.voltMarginV.to_bits(),
        r.timeMarginUi.to_bits(),
        (r.eyePass != 0) as u64,
        (r.comPass != 0) as u64,
        (r.voltPass != 0) as u64,
        (r.timePass != 0) as u64,
        (r.pass != 0) as u64,
    ]
}

#[test]
fn default_limits_match_c() {
    let _g = c_lock();
    let mut cl = cc::SiComplianceLimits_t::default();
    // SAFETY: valid out-pointer; C accepts NULL and returns.
    unsafe {
        cc::SiComplianceDefaultLimits(&mut cl);
        cc::SiComplianceDefaultLimits(std::ptr::null_mut());
    }
    let rl = si_compliance_default_limits();
    assert_eq!(
        [cl.minEyeHeightV.to_bits(), cl.minComDb.to_bits(), cl.minVoltMarginV.to_bits(), cl.minTimeMarginUi.to_bits()],
        [rl.min_eye_height_v.to_bits(), rl.min_com_db.to_bits(), rl.min_volt_margin_v.to_bits(), rl.min_time_margin_ui.to_bits()]
    );
}

#[test]
fn compliance_check_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(101);
    let mut nodes = pool(BASE, NODES);
    let mut sh = MarginShared::default();
    // SAFETY: plain value arguments.
    unsafe { cm::SiMarginSetParams(1.0e-3, 20, 6) };
    si_margin_set_params(&mut sh, 1.0e-3, 20, 6);

    let mut cases = 0;
    for it in 0..260 {
        let ni = r.below(NODES as u64) as usize;
        let node = BASE + ni;
        let lane = r.below(16) as usize;
        let sn = &mut nodes[ni];
        let apply_eq = r.chance(1, 5);
        let tag = format!("case {it} node {node} lane {lane} eq {apply_eq}");

        let mut p = cheap_params(&mut r);
        if p.samples_per_ui < 1 || p.samples_per_ui > 3 {
            p.samples_per_ui = r.pick(&[1, 2, 3]);
        }
        sync_configure(sn, Some(&p));

        // limits: default (NULL) or random, including degenerate ones
        let lim = if r.chance(1, 3) {
            None
        } else {
            Some(SiComplianceLimits {
                min_eye_height_v: r.range_f(-0.2, 1.0),
                min_com_db: r.range_f(-10.0, 30.0),
                min_volt_margin_v: r.range_f(-0.1, 1.0),
                min_time_margin_ui: r.range_f(-0.1, 0.6),
            })
        };
        let clim = lim.map(|l| cc::SiComplianceLimits_t {
            minEyeHeightV: l.min_eye_height_v,
            minComDb: l.min_com_db,
            minVoltMarginV: l.min_volt_margin_v,
            minTimeMarginUi: l.min_time_margin_ui,
        });

        let mut cr = cc::SiComplianceResult_t::default();
        // SAFETY: valid pointers (limits may be NULL).
        let cp = unsafe {
            cc::SiComplianceCheck(
                lane as i32,
                node as i32,
                apply_eq as i32,
                clim.as_ref().map_or(std::ptr::null(), |l| l as *const _),
                &mut cr,
            )
        };
        let mut rr = SiComplianceResult::default();
        let rp = si_compliance_check(&sh, sn, lane, apply_eq, lim.as_ref(), &mut rr);
        assert_eq!(cp != 0, rp, "{tag}: verdict");
        assert_eq!(cres_bits(&cr), res_bits(&rr), "{tag}: result");
        assert_node_equal(sn, &tag);
        cases += 1;
    }
    assert!(cases >= 200);
}
