// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Emits the SystemVerilog parameter include (`gddr7_params.svh`) of the reference controller for one channel configuration: the resolved
//! limits in nCK4 (profile values are DEFINED HERE, docs/ref/gddr7/README.md), the programmed latencies and the mode register opcodes.
//! Used by `tools/gddr7/build.sh`; the controller RTL itself is hand-written.
//!
//! Usage: gddr7_params <density Gb> <tWCK ps>

use gddr7::bench::Bench;
use gddr7::{Config, Density, Timings};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: gddr7_params <density Gb> <tWCK ps>");
        std::process::exit(2);
    }
    let density = match a[1].as_str() {
        "4" => Density::Gb4,
        "6" => Density::Gb6,
        "8" => Density::Gb8,
        "12" => Density::Gb12,
        "16" => Density::Gb16,
        "24" => Density::Gb24,
        "32" => Density::Gb32,
        d => panic!("density {d}"),
    };
    let twck: u32 = a[2].parse().unwrap();
    let cfg = Config::new(twck, density).unwrap();
    let t = Timings::resolve(&cfg);
    let l = Bench::default_lats(&t);
    let mut o = String::new();
    let mut p = |n: &str, v: i64| o.push_str(&format!("localparam int {n} = {v};\n"));
    p("P_TWCK_PS", twck as i64);
    p("P_TCK4_PS", t.tck4_ps as i64);
    p("P_DENSITY_GB", density.gb() as i64);
    p("P_ROW_BITS", density.row_bits() as i64);
    p("P_MR12_CODE", cfg.mr12_code() as i64);
    p("P_RL", l.rl as i64);
    p("P_DQERL", l.dqerl as i64);
    p("P_WL", l.wl as i64);
    p("P_WRCRC2ERR", l.wrcrc2err as i64);
    p("P_RAS", l.ras as i64);
    p("P_WR", l.wr as i64);
    p("P_RTPSB", l.rtpsb as i64);
    p("MR1_OP", (l.rl | l.dqerl << 8) as i64);
    p("MR2_OP", (l.wl | l.wrcrc2err << 7) as i64);
    p("MR3_OP", l.ras as i64);
    p("MR4_OP", (l.wr | l.rtpsb << 8) as i64);
    p("MR12_OP", ((cfg.mr12_code() as u32) << 4) as i64);
    p("T_RCDRD", t.trcdrd);
    p("T_RCDWR", t.trcdwr);
    p("T_RCDTR", t.trcdtr);
    p("T_RASMIN", (l.ras as i64).max(t.tras_min));
    p("T_RP", t.trp);
    p("T_RRD", t.trrd);
    p("T_RREFD", t.trrefd);
    p("T_RTPSB", t.trtpsb);
    p("T_WRNS", t.twr);
    p("T_WTR", t.twtr);
    p("T_WTRSB", t.twtrsb);
    p("T_RFCAB", t.trfcab);
    p("T_RFCPB", t.trfcpb);
    p("T_KO", t.tko);
    p("T_MRD", t.tmrd);
    p("T_MOD", t.tmod);
    p("T_XP", t.txp);
    p("T_SR", t.tsr);
    p("T_SRE2LDFF", t.tsre2ldff);
    p("T_SRE2RDTR", t.tsre2rdtr);
    p("T_SRE2WRTR", t.tsre2wrtr);
    p("T_CATX", t.tcatx);
    p("T_CSP_POST", t.tcsp_post);
    p("T_REFI", t.tref_i);
    p("T_LTLTR", t.tltltr);
    p("T_LTRTR", t.tltrtr);
    p("T_IRD2IRD", t.tird2ird);
    p("T_RCK_HS_MIN", t.rck_hs_min);
    p("T_RCK2LZ", t.rck2lz);
    p("T_RCK2LZ_FLOOR", t.rck_lz_ps / t.tck4_ps as i64);
    p("T_TCK4_PS", t.tck4_ps as i64);
    p("T_RCK2LZ_PS", t.rck_lz_ps);
    p("T_RCK2HZ_PS", t.rck_hz_ps);
    p("T_AON_CATX_PS", t.aon_catx_ps);
    p("T_AON_SLX_PS", t.aon_slx_ps);
    p("T_CATE2RCK_PS", t.cate2rck_ps);
    p("T_SLXCAT2RCK_PS", t.slxcat2rck_ps);
    p("T_CATX_STOP_PS", t.catx_stop_ps);
    p("T_RCK2HZ", t.rck2hz);
    p("T_MODRCK", t.tmodrck);
    p("T_SLEEP", t.tsleep);
    p("T_DCC", t.tdcc);
    p("T_DQE_POST_PS", t.tdqe_post_ps);
    p("T_SLX", t.tslx);
    p("T_CSP_PRE", t.tcsp_pre);
    p("T_SLX_ECS_PS", t.tslx_ecs_ps);
    p("T_CSP2IRD_ECS_PS", t.tcsp2ird_ecs_ps);
    p("T_REF_ECS_PDE", t.tref_ecs_pde);
    p("T_RP_PS", t.trp_ps as i64);
    p("T_RFMPB", t.trfmpb);
    p("T_RFMAB", t.trfmab);
    p("T_DRFM", t.tdrfm_per_brc * 2);
    p("T_CSP_ACK_PRE_PS", t.tcsp_ack_pre_ps);
    p("T_THSLEEP_PS", t.thsleep_ps);
    p("T_TXHP_PS", t.txhp_ps);
    p("T_TXSH_PS", t.txsh_ps);
    p("T_TSRFSLP_PS", t.tsrfslp_ps);
    p("T_TSLXFC_PS", t.tslxfc_ps);
    p("T_TVS_PS", t.tvs_ps);
    p("T_TCPDED_PS", 10 * t.tck4_ps as i64);
    // an alternative WCK rate (about 14 % slower) for the frequency change through sleep
    let alt = (twck as u64 * 114 / 100) as u32;
    let acfg = Config::new(alt, density).unwrap();
    p("P_ALT_TWCK_PS", alt as i64);
    p("P_ALT_MR12_OP", ((acfg.mr12_code() as u32) << 4) as i64);
    p("T_CAOSC", (t.tcaosc_ps + t.tck4_ps as i64 - 1) / t.tck4_ps as i64);
    p("P_CAOSC_PERIOD_PS", t.caosc_period_ps as i64);
    p("T_CSP_ACK_POST_PS", t.tcsp_ack_post_ps);
    print!("{o}");
}
