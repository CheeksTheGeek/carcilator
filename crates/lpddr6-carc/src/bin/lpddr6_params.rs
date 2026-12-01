// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Emits the SystemVerilog parameter include (`lpddr6_params.svh`) of the reference controller: the resolved nCK limits of the model
//! (Tables 49-72, 414-423, 381/382, ...) for one density, clock period and MR1 band, taken from the `lpddr6` crate itself.
//!
//! Usage: lpddr6_params <density Gb> <tck_ps> <band> [dbi|ecc|edc|mixa|mixb]
//! The optional variant selects the data-path features of the run (MR3 / MR23): dbi = read + write DBI, ecc = write link ECC + read link, edc = write link EDC + read link,
//! mixa = read DBI + write link ECC, mixb = write DBI + read link. The latencies (Tables 49-72) and the core timings of that variant are emitted, with the link-ECC H-matrix of the model.

use lpddr6::config::{Config, Options, Variant, bl_n};
use lpddr6::exec::Tm;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 4 && a.len() != 5 {
        eprintln!("usage: lpddr6_params <density Gb> <tck_ps> <band> [dbi|ecc|edc|mixa|mixb]");
        std::process::exit(2);
    }
    let density: u16 = a[1].parse().expect("density");
    let tck: u32 = a[2].parse().expect("tck_ps");
    let band: usize = a[3].parse().expect("band");
    let cfg = Config::new(tck, density, Options::default()).expect("config");
    assert_eq!(lpddr6::config::band_of_tck(tck), Some(band), "tCK {tck} ps is not in band {band}");
    // (read DBI, write DBI, write link: 0 none / 1 ECC / 2 EDC, read link)
    let (rdbi, wdbi, wlink, rlink) = match a.get(4).map(|s| s.as_str()) {
        None | Some("") | Some("none") => (false, false, 0, false),
        Some("dbi") => (true, true, 0, false),
        Some("ecc") => (false, false, 1, true),
        Some("edc") => (false, false, 2, true),
        Some("mixa") => (true, false, 1, false),
        Some("mixb") => (false, true, 0, true),
        Some(x) => panic!("unknown variant {x}"),
    };
    let var = Variant { rdbi, wlp: wlink != 0, rlp: rlink, ..Variant::default() };
    let tm = Tm::resolve(&cfg, var, band).expect("band is TBD");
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
    p("P_RDBI", rdbi as i64);
    p("P_WDBI", wdbi as i64);
    p("P_WLINK", wlink);
    p("P_RLINK", rlink as i64);
    p("P_MR3", 0xc0 | rdbi as i64 | (wdbi as i64) << 1);
    p("P_MR23", (wlink == 1) as i64 | ((wlink == 2) as i64) << 1 | (rlink as i64) << 2);
    // the link ECC H-matrix of the model (7.8.21 Appendix B): the check-bit mask of data bit n (0..255) and system meta bit n - 256
    // packed table: entry n at bits [16 n +: 16]
    let mut hex = String::new();
    for c in lpddr6::link_ecc::COLS.iter().rev() {
        hex.push_str(&format!("{c:04x}"));
    }
    println!("localparam logic [4351:0] P_ECC_TAB = 4352'h{hex};");
    println!("function automatic logic [15:0] ecc_col(input int n);\n  ecc_col = P_ECC_TAB[16 * n +: 16];\nendfunction");
}
