// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Cross-check: the timing bytes the generator codes for a part agree with the LPDDR5 device model's timing tables (crates/lpddr5, JESD209-5C) for
//! the same part. For every kind / bank architecture / width / speed preset / density the SPD time (bytes 26~28 tRCD / tRPab / tRPpb in MTB + FTB,
//! bytes 29~32 tRFCab / tRFCpb in MTB) must give the same nCK as the device's base-mode limit at every clock period of a sweep, so the ps values
//! themselves agree up to the MTB rounding of tRFC.
use lpddr5::timing::{ru, Mode, Timings};
use lpddr5::{Config, Kind, Org, Width};
use spd::part::{Part, Speed, Timing};

const SPEEDS: [(Speed, Kind, u32); 4] =
    [(Speed::Lpddr5_6400, Kind::L5, 6400), (Speed::Lpddr5x7500, Kind::L5X, 7500), (Speed::Lpddr5x8533, Kind::L5X, 8533), (Speed::Lpddr5x9600, Kind::L5X, 8533)];

fn module(speed: Speed, density: u32, byte_mode: bool) -> Option<spd::Spd> {
    let t = Timing::preset(speed, density, byte_mode).ok()?;
    let mut p = Part::camm2_16gb();
    p.lpddr5x = speed.lpddr5x();
    p.density_gbit = density;
    p.timing = t;
    p.build().ok()
}

#[test]
fn spd_timing_bytes_agree_with_lpddr5_tables() {
    let mut checked = 0;
    let mut diffs = Vec::new();
    for (speed, kind, grade) in SPEEDS {
        for density in [8u32, 12, 16, 24, 32] {
            for byte_mode in [false, true] {
                let Some(s) = module(speed, density, byte_mode) else { continue };
                let width = if byte_mode { Width::X8 } else { Width::X16 };
                for org in [Org::Bg, Org::B8, Org::B16] {
                    let mode = Mode { org, ckr: 4, dvfsc: 0, wecc: false, recc: false };
                    let own = u64::from(speed.tck_ps());
                    for tck in (900u64..=2500).step_by(7).chain(own - 3..=own + 3) {
                        let Ok(cfg) = Config::new(kind, width, density, tck, grade) else { continue };
                        let Ok(t) = Timings::resolve(&cfg, &mode) else { continue };
                        for (name, ps) in [
                            ("tRCD", i64::from(s.base.trcd_ps())),
                            ("tRPab", i64::from(s.base.trpab_ps())),
                            ("tRPpb", i64::from(s.base.trppb_ps())),
                            ("tRFCab", s.base.trfcab_ps()),
                            ("tRFCpb", s.base.trfcpb_ps()),
                        ] {
                            if !t.has(name) {
                                continue;
                            }
                            checked += 1;
                            let want = t.pristine(name);
                            let got = ru(ps, tck);
                            if want != got {
                                diffs.push(format!("{speed:?} {density}Gb {org:?} byte={byte_mode} {name}: spd {ps} ps, model nCK differs at tck={tck} ({got} vs {want})"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 1000, "only {checked} comparisons");
    diffs.sort();
    diffs.dedup();
    assert!(diffs.is_empty(), "{} disagreements out of {checked}; first: {:#?}", diffs.len(), &diffs[..diffs.len().min(30)]);
}
