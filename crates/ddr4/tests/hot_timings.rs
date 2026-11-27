// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `Timings::hot` (the rows the device core reads per clock edge / command / pin change, resolved once) and the hash index of
//! `Timings::param` agree with a plain scan of the resolved rows, for every speed bin, width and density.

use ddr4::generated::SPEED_BINS;
use ddr4::timing::Value;
use ddr4::{Config, Density, Timings, Width};

fn scan<'a>(t: &'a Timings, name: &str) -> Option<&'a ddr4::timing::Param> {
    t.params.iter().find(|p| p.name == name)
}

#[test]
fn hot_rows_and_the_param_index_match_a_scan() {
    let mut n = 0;
    for bin in SPEED_BINS.iter() {
        let Some(tck) = Config::bin_tck_ps(bin.name) else { continue };
        for width in [Width::X4, Width::X8, Width::X16] {
            for density in [Density::Gb2, Density::Gb4, Density::Gb8, Density::Gb16] {
                let Ok(cfg) = Config::new(width, density, bin.name, tck) else { continue };
                let t = Timings::resolve(&cfg);
                // the index finds the first row of a name, like a scan
                for p in &t.params {
                    let q = t.param(p.name).expect("indexed");
                    assert!(std::ptr::eq(q, scan(&t, p.name).unwrap()), "{} {}", bin.name, p.name);
                }
                assert!(t.param("no such row").is_none());
                // every row of `Hot` is a resolved time in every configuration: a missing row would silently disable its check
                let time = |name: &str| match scan(&t, name).map(|p| p.min) {
                    Some(Value::Time(x)) => x,
                    other => panic!("{} {width:?} {density:?}: {name} is not a resolved time: {other:?}", bin.name),
                };
                let h = &t.hot;
                for (name, got) in [
                    ("tREFI1", h.trefi1),
                    ("tZQinit", h.tzqinit),
                    ("tCPDED", h.tcpded),
                    ("tCKSRE", h.tcksre),
                    ("tCKESR", h.tckesr),
                    ("tCKSRX", h.tcksrx),
                    ("tCKE", h.tcke),
                    ("tPD", h.tpd),
                    ("tXPR", h.txpr),
                    ("tMOD", h.tmod),
                    ("tMRD", h.tmrd),
                    ("tXS", h.txs),
                    ("tXSDLL", h.txsdll),
                    ("tXS_FAST(min)", h.txs_fast),
                    ("tXS_ABORT(min)", h.txs_abort),
                    ("tXP", h.txp),
                    ("tRRD_S", h.trrd_s),
                    ("tRRD_L", h.trrd_l),
                    ("tFAW", h.tfaw),
                    ("tCCD_S", h.tccd_s),
                    ("tCCD_L", h.tccd_l),
                    ("tWTR_S", h.twtr_s),
                    ("tWTR_L", h.twtr_l),
                    ("tRTP", h.trtp),
                    ("tWR", h.twr),
                    ("tDLLK", h.tdllk),
                    ("tIS(Vref)", h.tis),
                    ("tIH(Vref)", h.tih),
                    ("tIPW", h.tipw),
                ] {
                    assert_eq!(got, time(name), "{} {width:?} {density:?} {name}", bin.name);
                }
                for (name, got) in [
                    ("tCL(abs)", h.f_tcl_abs),
                    ("tCH(abs)", h.f_tch_abs),
                    ("tWPST", h.f_twpst),
                    ("tWPRE", h.f_twpre),
                    ("tWPRE2", h.f_twpre2),
                    ("tDQSS", h.f_tdqss),
                    ("tDQSS2", h.f_tdqss2),
                    ("tDSS", h.f_tdss),
                    ("tDSH", h.f_tdsh),
                    ("tDQSH", h.f_tdqsh),
                    ("tDQSL", h.f_tdqsl),
                ] {
                    let want = match scan(&t, name) {
                        Some(p) => (p.min.frac_micro(), p.max.frac_micro()),
                        None => (None, None),
                    };
                    assert_eq!(got, want, "{} {width:?} {density:?} {name}", bin.name);
                }
                let j = scan(&t, "tJIT(per)_tot");
                let want = (
                    j.and_then(|p| p.min.time()).map_or(0, |x| x.ps),
                    j.and_then(|p| p.max.time()).map_or(0, |x| x.ps),
                );
                assert_eq!(h.jit, want, "{} jitter", bin.name);
                n += 1;
            }
        }
    }
    assert!(n >= 24 * 3, "{n} configurations checked");
}

/// The accessors that read their bits directly agree with the table-driven decode of the mode-register rows for every opcode.
#[test]
fn direct_mode_register_accessors_match_the_tables() {
    use ddr4::ModeRegisters;
    use ddr4::mr::{field, field_value};
    for op in 0..(1u32 << 14) {
        let mr = ModeRegisters {
            op: [op; 7],
            ..ModeRegisters::default()
        };
        assert_eq!(mr.rtt_nom(), field_value(field(1, "RTT_NOM"), op), "RTT_NOM {op:#x}");
        assert_eq!(mr.rtt_wr(), field_value(field(2, "RTT_WR"), op), "RTT_WR {op:#x}");
        assert_eq!(mr.mpr_page(), field_value(field(3, "MPR Page"), op), "MPR page {op:#x}");
        assert_eq!(mr.mpr_format(), field_value(field(3, "MPR Read Format"), op), "MPR format {op:#x}");
        let fgr = field_value(field(3, "Fine Granularity"), op);
        let want = match fgr {
            0 => ddr4::mr::Fgr::Fixed1x,
            1 => ddr4::mr::Fgr::Fixed2x,
            2 => ddr4::mr::Fgr::Fixed4x,
            5 => ddr4::mr::Fgr::Otf2x,
            6 => ddr4::mr::Fgr::Otf4x,
            _ => ddr4::mr::Fgr::Reserved,
        };
        assert_eq!(mr.fgr(), want, "FGR {op:#x}");
    }
}
