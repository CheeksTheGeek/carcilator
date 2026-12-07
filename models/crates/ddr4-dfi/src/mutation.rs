// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (tools/dfi/mutate.sh, MODE=ddr4): `DFI_MUTATE=<limit>:<delta>` offsets one named limit of the checker's configuration by
//! `delta` when the checker is created; `DFI_MUTATE_MARK=<file>` is created when the limit exists. Compiled only with the `mutation` feature.

use crate::dfi::DfiCfg;

static CLAMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn add(v: u32, d: i64) -> u32 {
    if v as i64 + d < 0 {
        // the limit is at its floor: the mutant equals the original (reported as not applicable)
        CLAMPED.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    (v as i64 + d).max(0) as u32
}

pub fn apply(cfg: &mut DfiCfg) {
    let Ok(s) = std::env::var("DFI_MUTATE") else { return };
    let Some((name, d)) = s.split_once(':') else { return };
    let Ok(d) = d.parse::<i64>() else { return };
    let t = &mut cfg.timing;
    let mut hit = true;
    match name {
        "tctrl_delay" => t.tctrl_delay = add(t.tctrl_delay, d),
        "tphy_wrlat" => t.tphy_wrlat = add(t.tphy_wrlat, d),
        "trddata_en" => t.trddata_en = add(t.trddata_en, d),
        "tphy_rdlat" => t.tphy_rdlat = add(t.tphy_rdlat, d),
        "twrdata_delay" => t.twrdata_delay = add(t.twrdata_delay, d),
        "tinit_complete" => t.tinit_complete = add(t.tinit_complete, d),
        "tinit_start" => t.tinit_start = add(t.tinit_start, d),
        "tctrlupd_min" => t.tctrlupd_min = add(t.tctrlupd_min, d),
        "tctrlupd_max" => t.tctrlupd_max = add(t.tctrlupd_max, d),
        "tphyupd_resp" => t.tphyupd_resp = add(t.tphyupd_resp, d),
        "tlp_resp" => t.tlp_resp = add(t.tlp_resp, d),
        "tphy_paritylat" => t.tphy_paritylat = add(t.tphy_paritylat, d),
        "tphy_crcmin_lat" => t.tphy_crcmin_lat = add(t.tphy_crcmin_lat, d),
        "tphy_crcmax_lat" => t.tphy_crcmax_lat = add(t.tphy_crcmax_lat, d),
        "trdlvl_en" => t.trdlvl_en = add(t.trdlvl_en, d),
        "trdlvl_rr" => t.trdlvl_rr = add(t.trdlvl_rr, d),
        "trdlvl_max" => t.trdlvl_max = add(t.trdlvl_max, d),
        "twrlvl_en" => t.twrlvl_en = add(t.twrlvl_en, d),
        "twrlvl_max" => t.twrlvl_max = add(t.twrlvl_max, d),
        n if n.starts_with("tphyupd_type") => match n["tphyupd_type".len()..].parse::<usize>() {
            Ok(i) if i < 4 => t.tphyupd_type[i] = add(t.tphyupd_type[i], d),
            _ => hit = false,
        },
        _ => hit = false,
    }
    if hit && !CLAMPED.load(std::sync::atomic::Ordering::SeqCst) && let Ok(f) = std::env::var("DFI_MUTATE_MARK") {
        let _ = std::fs::write(f, "applied");
    }
}

/// Every limit the hook can offset.
pub const TARGETS: &[&str] = &[
    "tctrl_delay",
    "tphy_wrlat",
    "trddata_en",
    "tphy_rdlat",
    "twrdata_delay",
    "tinit_complete",
    "tinit_start",
    "tctrlupd_min",
    "tctrlupd_max",
    "tphyupd_resp",
    "tlp_resp",
    "tphy_paritylat",
    "tphy_crcmin_lat",
    "tphy_crcmax_lat",
    "trdlvl_en",
    "trdlvl_rr",
    "trdlvl_max",
    "twrlvl_en",
    "twrlvl_max",
    "tphyupd_type0",
    "tphyupd_type1",
    "tphyupd_type2",
    "tphyupd_type3",
];
