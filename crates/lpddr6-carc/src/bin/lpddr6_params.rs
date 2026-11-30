// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Emits the SystemVerilog parameter include (`lpddr6_params.svh`) of the reference controller: the resolved nCK limits of the model
//! (Tables 49-72, 414-423, 381/382, ...) for one density, clock period and MR1 band, taken from the `lpddr6` crate itself.
//!
//! Usage: lpddr6_params <density Gb> <tck_ps> <band>

use lpddr6::config::{Config, Options, Variant, bl_n};
use lpddr6::exec::Tm;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 {
        eprintln!("usage: lpddr6_params <density Gb> <tck_ps> <band>");
        std::process::exit(2);
    }
    let density: u16 = a[1].parse().expect("density");
    let tck: u32 = a[2].parse().expect("tck_ps");
    let band: usize = a[3].parse().expect("band");
    let cfg = Config::new(tck, density, Options::default()).expect("config");
    assert_eq!(lpddr6::config::band_of_tck(tck), Some(band), "tCK {tck} ps is not in band {band}");
    let tm = Tm::resolve(&cfg, Variant::default(), band).expect("band is TBD");
    let (s24, d24, mn24, mx24) = bl_n(band, false);
    let (s48, d48, mn48, mx48) = bl_n(band, true);
    let ns = |x: f64| cfg.ns_to_nck(x);
    let rtw = |s: i64| tm.lat.rl + s + cfg.ps_to_nck(1900) - tm.lat.wl;
    let mut p = |n: &str, v: i64| println!("localparam int {n} = {v};");
    p("P_TCK_PS", tck as i64);
    p("P_BAND", band as i64);
    p("P_DENSITY", density as i64);
    p("P_RL", tm.lat.rl);
    p("P_WL", tm.lat.wl);
    p("P_NWTP", tm.lat.nwtp);
    p("P_NRTP24", tm.lat.nrtp24);
    p("P_NRTP48", tm.lat.nrtp48);
    p("P_NACU", tm.lat.nacu);
    p("P_TRCDR", tm.trcdr);
    p("P_TRCDW", tm.trcdw);
    p("P_TRAS", tm.tras);
    p("P_TRPPB", tm.trppb);
    p("P_TRPAB", tm.trpab);
    p("P_TRRD", tm.trrd);
    p("P_TFAW", tm.tfaw);
    p("P_TWTR_S", tm.twtr_s);
    p("P_TWTR_L", tm.twtr_l);
    p("P_BLS24", s24);
    p("P_BLD24", d24);
    p("P_BLMIN24", mn24);
    p("P_BLMAX24", mx24);
    p("P_BLS48", s48);
    p("P_BLD48", d48);
    p("P_BLMIN48", mn48);
    p("P_BLMAX48", mx48);
    p("P_TRTW24", rtw(s24));
    p("P_TRTW48", rtw(s48));
    p("P_TRFCAB", ns(cfg.trfc_ab_ns().expect("tRFCab TBD for this density") as f64));
    p("P_TRFCDB", ns(cfg.trfc_db_ns().expect("tRFCdb TBD for this density") as f64));
    p("P_TDBR2ACT", ns(7.5));
    p("P_TDBR2DBR_S", ns(47.0));
    p("P_TDBR2DBR_L", ns(90.0));
    p("P_TMRD", ns(14.0).max(4));
    p("P_TMRW", ns(10.0).max(4));
    p("P_TMRR", 12);
    p("P_TSR", ns(15.0).max(4));
    p("P_TXSR", ns(cfg.trfc_ab_ns().unwrap() as f64) + ns(7.5).max(4));
    p("P_TXP_PS", (7000i64).max(4 * tck as i64));
    p("P_TRTRRD", tm.lat.rl + mx24 + ns(7.5).max(6));
    p("P_TWRWTR", tm.lat.wl + mx24 + ns(7.5).max(6));
    p("P_TZQLAT", ns(30.0).max(4));
    p("P_TCKSNC", 1 + ((ns(3.0) + 1) & !1));
    p("P_TCASOFF2WS", 4);
    p("P_TREFI", cfg.ps_to_nck(3_906_000));
    p("P_TINIT5", ns(2000.0));
    p("P_TMRWPD", ns(14.0).max(6));
    p("P_TCMDPD", ns(1.75).max(4));
    p("P_PDE_RD", tm.lat.rl + cfg.ps_to_nck(1900) + mx24 + cfg.ps_to_nck(5 * tck as i64 / 4));
    p("P_PDE_WR", tm.lat.wl + cfg.ps_to_nck(900) + mx24 + tm.lat.nwtp + tm.lat.nacu);
    p("P_PDE_PRE", tm.lat.nacu + ns(1.75).max(4));
    p("P_TCSPD_PS", 10_000 + tck as i64);
    p("P_TFC", ns(250.0));
}
