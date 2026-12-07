// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (tools/dfi/mutate.sh). `DFI_MUTATE=<limit>:<delta>` offsets one named limit of the checker's configuration by `delta` (+1 / -1)
//! when the checker is created; `DFI_MUTATE_MARK=<file>` is created when the named limit exists (so that a limit no run could reach is reported as
//! such). Compiled only with the `mutation` feature; never enabled in a normal build.

use crate::types::LinkCfg;

static CLAMPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn add(v: u32, d: i64) -> u32 {
    if v as i64 + d < 0 {
        // the limit is at its floor: the mutant equals the original (reported as not applicable)
        CLAMPED.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    (v as i64 + d).max(0) as u32
}

pub fn apply(cfg: &mut LinkCfg) {
    let Ok(s) = std::env::var("DFI_MUTATE") else { return };
    let Some((name, d)) = s.split_once(':') else { return };
    let Ok(d) = d.parse::<i64>() else { return };
    let t = &mut cfg.timing;
    let mut hit = true;
    match name {
        "tphy_wrlat" => t.tphy_wrlat = add(t.tphy_wrlat, d),
        "trddata_en" => t.trddata_en = add(t.trddata_en, d),
        "tphy_rdlat" => t.tphy_rdlat = add(t.tphy_rdlat, d),
        "dfirw_length" => t.dfirw_length = add(t.dfirw_length, d),
        "tinit_start" => t.tinit_start = add(t.tinit_start, d),
        "tinit_complete" => t.tinit_complete = add(t.tinit_complete, d),
        "tsleep_start" => t.tsleep_start = add(t.tsleep_start, d),
        "tsleep_complete" => t.tsleep_complete = add(t.tsleep_complete, d),
        "tlp_resp" => t.tlp_resp = add(t.tlp_resp, d),
        "tctrlupd_min" => t.tctrlupd_min = add(t.tctrlupd_min, d),
        "tctrlupd_max" => t.tctrlupd_max = add(t.tctrlupd_max, d),
        "tphyupd_resp" => t.tphyupd_resp = add(t.tphyupd_resp, d),
        "tphymngd_resp" => t.tphymngd_resp = add(t.tphymngd_resp, d),
        "tctrlmsg_resp" => t.tctrlmsg_resp = add(t.tctrlmsg_resp, d),
        "tctrlmsg_max" => t.tctrlmsg_max = add(t.tctrlmsg_max, d),
        "wck_wr_lead" => t.wck_wr_lead = add(t.wck_wr_lead, d),
        "wck_rd_lead" => t.wck_rd_lead = add(t.wck_rd_lead, d),
        "tphy_cmd_en" => match cfg.cmd_en.as_mut() {
            Some(v) => *v = add(*v, d),
            None => hit = false,
        },
        n if n.starts_with("tphymngd_type") => {
            let i: usize = n["tphymngd_type".len()..].parse().unwrap_or(9);
            if i < 4 {
                t.tphymngd_type[i] = add(t.tphymngd_type[i], d);
            } else {
                hit = false;
            }
        }
        n if n.starts_with("tlp_ctrl_wakeup") || n.starts_with("tlp_data_wakeup") => {
            let i: usize = n[n.len() - 1..].parse().unwrap_or(9);
            let a = if n.starts_with("tlp_ctrl") { &mut t.tlp_ctrl_wakeup_option } else { &mut t.tlp_data_wakeup_option };
            if i < 8 {
                a[i] = add(a[i], d);
            } else {
                hit = false;
            }
        }
        _ => hit = false,
    }
    if hit && !CLAMPED.load(std::sync::atomic::Ordering::SeqCst) && let Ok(f) = std::env::var("DFI_MUTATE_MARK") {
        let _ = std::fs::write(f, "applied");
    }
}

/// Every limit the hook can offset (the mutation target list of tools/dfi/mutate.sh).
pub const TARGETS: &[&str] = &[
    "tphy_wrlat",
    "trddata_en",
    "tphy_rdlat",
    "dfirw_length",
    "tinit_start",
    "tinit_complete",
    "tsleep_start",
    "tsleep_complete",
    "tlp_resp",
    "tctrlupd_min",
    "tctrlupd_max",
    "tphyupd_resp",
    "tphymngd_resp",
    "tctrlmsg_resp",
    "tctrlmsg_max",
    "wck_wr_lead",
    "wck_rd_lead",
    "tphy_cmd_en",
    "tphymngd_type0",
    "tphymngd_type1",
    "tphymngd_type2",
    "tphymngd_type3",
    "tlp_ctrl_wakeup0",
    "tlp_ctrl_wakeup1",
    "tlp_ctrl_wakeup2",
    "tlp_ctrl_wakeup3",
    "tlp_ctrl_wakeup4",
    "tlp_ctrl_wakeup5",
    "tlp_ctrl_wakeup6",
    "tlp_ctrl_wakeup7",
    "tlp_data_wakeup0",
    "tlp_data_wakeup1",
    "tlp_data_wakeup2",
    "tlp_data_wakeup3",
    "tlp_data_wakeup4",
    "tlp_data_wakeup5",
    "tlp_data_wakeup6",
    "tlp_data_wakeup7",
];
