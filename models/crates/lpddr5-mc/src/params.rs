// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller's limits in nCK, resolved from the device crate's own tables (`lpddr5::Timings`, `lpddr5::mr`) for one configuration, and the mode
//! register values the controller programs. Nothing here is typed in from memory: the mode registers are derived by `codes_for_rate`, decoded by the
//! device's own `latency()`, and every limit is a `Timings::nck` row.

use dfi::LinkCfg;
use lpddr5::generated::MISC;
use lpddr5::mr::{ModeRegisters, codes_for_rate, latency};
use lpddr5::timing::{Config, Mode, Org, Timings, rate_mbps, ru};

#[derive(Clone, Debug)]
pub struct Params {
    pub cfg: Config,
    pub org: Org,
    pub mode: Mode,
    pub tm: Timings,
    pub rc: usize,
    pub rd: usize,
    /// WCK cycles per CK cycle.
    pub ckr: i64,
    pub tck_ps: u64,
    pub rate: u32,
    pub wl: i64,
    pub rl: i64,
    /// nRBTP is the resolved `tRBTP` row.
    pub wckpst: i64,
    /// Data clocks of one burst (BL16: 8; the 8B architecture has BL32 only: 16) and UIs of one burst.
    pub bw: usize,
    pub beats: usize,
    pub tphy_wrlat: i64,
    pub trddata_en: i64,
    pub tphyupd_resp: u64,
    /// The MRW sequence of the initialization: (MR number, value).
    pub mrs: Vec<(u8, u8)>,
    /// tREFI / 8 in ps (the device counts refresh debt in these units) and tREFI in CK cycles.
    pub unit_ps: u64,
    pub trefi_ck: i64,
    pub tzqcal_ck: i64,
}

fn misc_ps(name: &str) -> u64 {
    MISC.iter().find(|(n, _)| *n == name).map(|(_, l)| l.ps.max(0) as u64).unwrap_or(0)
}

impl Params {
    pub fn new(cfg: Config, org: Org, link: &LinkCfg) -> Params {
        let rc = link.cmd_ratio.phases();
        let rd = link.data_ratio.phases();
        let ckr = (rd / rc) as u8;
        let rate = rate_mbps(cfg.tck_ps, ckr);
        let (wlc, rlc, nwr) = codes_for_rate(&cfg, ckr, rate).expect("no WL / RL / nWR band for this rate");
        let mut mr = ModeRegisters::new(&cfg);
        let om = match org {
            Org::Bg => 0,
            Org::B8 => 1,
            Org::B16 => 2,
        };
        mr.set(18, if ckr == 2 { 0x80 } else { 0x00 });
        mr.set(3, om << 3 | 0b110);
        mr.set(1, wlc << 4);
        mr.set(2, nwr << 4 | rlc);
        let mode = mr.mode().expect("mode");
        let lat = latency(&mr, &cfg, &mode).expect("latency");
        let tm = Timings::resolve(&cfg, &mode).expect("timings");
        let x2 = mr.wck_pst_x2() as i64;
        let bw = link.timing.dfirw_length as usize;
        Params {
            cfg: cfg.clone(),
            org,
            mode,
            rc,
            rd,
            ckr: ckr as i64,
            tck_ps: cfg.tck_ps,
            rate,
            wl: lat.wl as i64,
            rl: lat.rl as i64,
            wckpst: (x2 + 2 * ckr as i64 - 1) / (2 * ckr as i64),
            bw,
            beats: 2 * bw,
            tphy_wrlat: link.timing.tphy_wrlat as i64,
            trddata_en: link.timing.trddata_en as i64,
            tphyupd_resp: link.timing.tphyupd_resp as u64,
            mrs: vec![(28, 0x20), (1, wlc << 4), (2, nwr << 4 | rlc), (3, om << 3 | 0b110), (18, mr.get(18))],
            unit_ps: misc_ps("tREFI") / 8,
            trefi_ck: ru(misc_ps("tREFI") as i64, cfg.tck_ps) as i64,
            tzqcal_ck: ru(misc_ps("tZQCAL4") as i64, cfg.tck_ps) as i64,
            tm,
        }
    }

    pub fn nck(&self, name: &str) -> i64 {
        self.tm.nck(name) as i64
    }

    /// Banks of the architecture.
    pub fn banks(&self) -> usize {
        self.org.banks()
    }
}
