// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Emits the SystemVerilog parameter include (`lpddr5_params.svh`) of the reference controller for one device configuration and (optionally) a
//! second operating point: the resolved timings in nCK (JESD209-5C §9 Tables 381-405 at the clock, §7.5 refresh, §7.5.7 power down ...), the
//! latencies, the burst lengths of Table 339 and the mode register opcodes. Used by `tools/lpddr5/build.sh`; the controller itself is hand-written.
//!
//! Usage: lpddr5_params <L5|L5X> <width 8|16> <density Gb> <grade Mbps> <tck_ps> <ckr 2|4> <BG|B8|B16> [<tck2_ps> <ckr2> <org2>]
//! The first operating point is emitted as P_*, the second as P2_* (the FSP switch test).

use lpddr5::mr::codes_for_rate;
use lpddr5::timing::{bl_n, rate_mbps, Mode, Org, Timings};
use lpddr5::{Config, Kind, Width};

fn emit(p: &str, cfg: &Config, tck: u64, ckr: u8, org: Org, out: &mut String) {
    let mut c = cfg.clone();
    c.tck_ps = tck;
    let mode = Mode { org, ckr, dvfsc: 0, wecc: false, recc: false };
    let t = Timings::resolve(&c, &mode).unwrap_or_else(|e| panic!("{e}"));
    let rate = rate_mbps(tck, ckr);
    let (wlc, rlc, nwr) = codes_for_rate(&c, ckr, rate).unwrap_or_else(|| panic!("no latency band for {rate} Mbps at {ckr}:1"));
    let org_code = match org {
        Org::Bg => 0u8,
        Org::B8 => 1,
        Org::B16 => 2,
    };
    let mr1 = wlc << 4;
    let mr2 = nwr << 4 | rlc;
    let mr3 = org_code << 3 | 0b110;
    let mr18 = if ckr == 2 { 0x80u8 } else { 0 };
    let mut cfg2 = c.clone();
    cfg2.tck_ps = tck;
    let modr = lpddr5::mr::ModeRegisters::new(&cfg2);
    let mut modr = modr;
    modr.set(18, mr18);
    modr.set(3, mr3);
    modr.set(1, mr1);
    modr.set(2, mr2);
    let lat = lpddr5::mr::latency(&modr, &cfg2, &mode).unwrap_or_else(|e| panic!("{e}"));
    // feature latencies / timings: read DBI (MR3 OP[6]) and read link ECC (MR22 OP[7:6]) change RL, write link ECC changes the write timings
    let mut m_dbi = modr.clone();
    m_dbi.set(3, mr3 | 0x40);
    let rl_dbi = lpddr5::mr::latency(&m_dbi, &cfg2, &mode).map(|l| l.rl as u64).unwrap_or(0);
    let mut m_recc = modr.clone();
    m_recc.set(22, 0x40);
    let mode_r = Mode { recc: true, ..mode };
    let rl_recc = lpddr5::mr::latency(&m_recc, &cfg2, &mode_r).map(|l| l.rl as u64).unwrap_or(0);
    let mode_w = Mode { wecc: true, ..mode };
    let tw = Timings::resolve(&c, &mode_w).ok();
    let mut w = |n: &str, v: u64| out.push_str(&format!("localparam int {p}{n} = {v};\n"));
    w("RL_DBI", rl_dbi);
    w("RL_RECC", rl_recc);
    for (sv, name) in [("WTWR", "tWR"), ("WTWTR_S", "tWTR_S"), ("WTWTR_L", "tWTR_L"), ("WTWTR", "tWTR")] {
        w(sv, tw.as_ref().map_or(0, |t| if t.has(name) { t.pristine(name) } else { 0 }));
    }
    w("TCK_PS", tck);
    w("CKR", ckr as u64);
    w("ORG", org_code as u64);
    w("RATE", rate as u64);
    w("WL", lat.wl as u64);
    w("RL", lat.rl as u64);
    w("NWR", lat.nwr as u64);
    w("MR1", mr1 as u64);
    w("MR2", mr2 as u64);
    w("MR3", mr3 as u64);
    w("MR18", mr18 as u64);
    for (sv, name) in [
        ("TRCD", "tRCD"),
        ("TRCD_WR", "tRCD_WR"),
        ("TRPPB", "tRPpb"),
        ("TRPAB", "tRPab"),
        ("TRAS", "tRAS"),
        ("TRRD", "tRRD"),
        ("TFAW", "tFAW"),
        ("TWR", "tWR"),
        ("TWTR_S", "tWTR_S"),
        ("TWTR_L", "tWTR_L"),
        ("TWTR", "tWTR"),
        ("TRBTP", "tRBTP"),
        ("TPPD", "tPPD"),
        ("TRFCAB", "tRFCab"),
        ("TRFCPB", "tRFCpb"),
        ("TPBR2PBR", "tpbR2pbR"),
        ("TPBR2ACT", "tpbR2act"),
        ("TRFMAB", "tRFMab"),
        ("TRFMPB", "tRFMpb"),
        ("TXSR", "tXSR"),
        ("TXP", "tXP"),
        ("TCMDPD", "tCMDPD"),
        ("TCSPD", "tCSPD"),
        ("TMRW", "tMRW"),
        ("TMRD", "tMRD"),
        ("TMRR", "tMRR"),
        ("TZQLAT", "tZQLAT"),
        ("TZQRESET", "tZQRESET"),
        ("TSR", "tSR"),
        ("TESPD", "tESPD"),
        ("TFC", "tFC_Short"),
        ("TWCK_INT", "tWCK_INT"),
        ("TWLMRD", "tWLMRD"),
        ("TCACD", "tCACD"),
        ("TXCBT", "tXCBT"),
        ("TWCK2DQO", "tWCK2DQO_LF"),
        ("TZQPD", "tZQPD"),
        ("TOSCPD", "tOSCPD"),
        ("TMRWPD", "tMRWPD"),
    ] {
        w(sv, if t.has(name) { t.pristine(name) } else { 0 });
    }
    let ru = |ps: u64| ps.div_ceil(tck);
    w("TZQCAL", ru(1_500_000));
    w("TCAENT", ru(250_000));
    w("TREFI", ru(3_906_000));
    w("TREFIPB", ru(488_000));
    w("TCSH_PS", 3_000);
    w("TCSL_PS", 4_000);
    w("TXP_PS", t.pristine("tXP") * tck);
    w("TCSPD_PS", t.pristine("tCSPD") * tck);
    // clock stop windows (Tables 242 / 245): the valid-clock times after SRE / PDE, before SRX and before CS goes high at power-down exit
    w("TSRECK_PS", 5_000_u64.max(3 * tck));
    w("TCSLCK_PS", 5_000_u64.max(3 * tck));
    w("TCKSSR_PS", 2 * tck + 7_000_u64.max(3 * tck));
    w("TCKCSH_PS", 2 * tck);
    w("WCKPST",5_u64.div_ceil(2 * ckr as u64));
    // on-die termination (Tables 262 / 263 / 277-279 / 284 / 245 / 249): latencies relative to WL / RL and the printed limits (the nominal pair of the model)
    {
        let f = 1.0e6 / tck as f64;
        let wl0 = lpddr5::odt::odtl_on_wr(0, ckr, f);
        w("ODTLON_REL", (-wl0) as u64);
        w("ODTLOFF16_REL", lpddr5::odt::odtl_off_wr(0, ckr, org, false) as u64);
        w("ODTLOFF32_REL", lpddr5::odt::odtl_off_wr(0, ckr, org, true) as u64);
        for (sv, rdqs) in [("ODTRD", false), ("ODTRDQS", true)] {
            match lpddr5::odt::odtl_rd(0, ckr, f, org, false, rdqs, false) {
                Some((off, on)) => {
                    w(&format!("{sv}_OFF_K"), (-off) as u64);
                    w(&format!("{sv}_ON_M"), on as u64);
                }
                None => {
                    w(&format!("{sv}_OFF_K"), 0);
                    w(&format!("{sv}_ON_M"), 0);
                }
            }
            w(&format!("{sv}_ON_M32"), lpddr5::odt::odtl_rd(0, ckr, f, org, true, rdqs, false).map_or(0, |x| x.1 as u64));
        }
        w("ODTRD_VALID", lpddr5::odt::odtl_rd(0, ckr, f, org, false, false, false).is_some() as u64);
        for (sv, row) in [("TODTON_MIN_PS", "tODTon"), ("TODTOFF_MIN_PS", "tODToff"), ("TODT_RDON_MIN_PS", "tODT_RDon"), ("TODT_RDOFF_MIN_PS", "tODT_RDoff")] {
            w(sv, lpddr5::generated::MISC.iter().find(|m| m.0 == row).map_or(0, |m| m.1.ps as u64));
        }
        for (sv, row) in [("TODTON_MAX_PS", "tODTon"), ("TODTOFF_MAX_PS", "tODToff"), ("TODT_RDON_MAX_PS", "tODT_RDon"), ("TODT_RDOFF_MAX_PS", "tODT_RDoff"), ("TPDXCSODTON_MAX_PS", "tPDXCSODTON")] {
            w(sv, lpddr5::generated::MISC_MAX.iter().find(|m| m.0 == row).map_or(0, |m| m.1.ps as u64));
        }
        w("TPDECSODTOFF_MAX_PS", 10_000 + tck);
    }
    for (sv, bl32, same) in [("BLN16_SAME", false, true), ("BLN16_DIFF", false, false), ("BLN32_SAME", true, true), ("BLN32_DIFF", true, false)] {
        let (n, mn, mx) = bl_n(org, ckr, bl32, same);
        w(sv, n);
        w(&format!("{sv}_MIN"), mn);
        w(&format!("{sv}_MAX"), mx);
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 8 {
        eprintln!("usage: lpddr5_params <L5|L5X> <width 8|16> <density Gb> <grade Mbps> <tck_ps> <ckr 2|4> <BG|B8|B16> [<tck2_ps> <ckr2> <org2>]");
        std::process::exit(2);
    }
    let kind = if a[1] == "L5X" { Kind::L5X } else { Kind::L5 };
    let width = if a[2] == "8" { Width::X8 } else { Width::X16 };
    let density: u32 = a[3].parse().unwrap();
    let grade: u32 = a[4].parse().unwrap();
    let tck: u64 = a[5].parse().unwrap();
    let org = |s: &str| match s {
        "BG" => Org::Bg,
        "B8" => Org::B8,
        _ => Org::B16,
    };
    let cfg = Config::new(kind, width, density, tck, grade).unwrap_or_else(|e| panic!("{e:?}"));
    let mut out = String::new();
    out.push_str("// GENERATED by crates/lpddr5-carc/src/bin/lpddr5_params.rs; do not edit.\n");
    out.push_str(&format!("localparam int P_KIND = {};\nlocalparam int P_WIDTH = {};\nlocalparam int P_DENSITY = {};\nlocalparam int P_GRADE = {};\n", (kind == Kind::L5X) as u32, if width == Width::X8 { 8 } else { 16 }, density, grade));
    emit("P_", &cfg, tck, a[6].parse().unwrap(), org(&a[7]), &mut out);
    if a.len() >= 11 {
        emit("P2_", &cfg, a[8].parse().unwrap(), a[9].parse().unwrap(), org(&a[10]), &mut out);
    } else {
        emit("P2_", &cfg, tck, a[6].parse().unwrap(), org(&a[7]), &mut out);
    }
    // link ECC matrices (Tables 331 / 332) for the controller's parity generator: flat packed constants, entry i at bits [w * i +: w]
    let mut dh = String::new();
    for i in (0..128).rev() {
        dh.push_str(&format!("{:09b}", lpddr5::ecc_tables::DATA_H[i]));
    }
    let mut mh = String::new();
    for i in (0..16).rev() {
        mh.push_str(&format!("{:06b}", lpddr5::ecc_tables::DMI_H[i]));
    }
    out.push_str(&format!("localparam logic [1151:0] ECC_DH_FLAT = 1152'b{dh};\nlocalparam logic [95:0] ECC_MH_FLAT = 96'b{mh};\n"));
    print!("{out}");
}
