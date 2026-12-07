// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DRAM parameters a controller needs for one device configuration, resolved from `crates/ddr4` (JESD79-4C timing
//! rows at the speed grade and clock, mode-register opcodes): every nCK value is the device model's own (§13.5 rounding), so
//! a controller built on it and the device checker cannot disagree.

use ddr4::mr;
use ddr4::{Config, Density, Device, Width};

fn code_for(mr_i: usize, field: &str, pred: impl Fn(&str) -> bool) -> u32 {
    let f = mr::field(mr_i, field);
    let (code, _) = f
        .encoding
        .iter()
        .find(|(_, m)| pred(m))
        .unwrap_or_else(|| panic!("MR{mr_i} {field}: no code"));
    u32::from_str_radix(code, 2).unwrap()
}

fn set(op: u32, mr_i: usize, field: &str, v: u32) -> u32 {
    mr::encode_field(mr::field(mr_i, field), op, v)
}

/// Resolved DRAM parameters (all times in memory clocks).
#[derive(Clone, Debug)]
pub struct DramParams {
    pub width: Width,
    pub density: Density,
    pub grade: String,
    pub tck_ps: u32,
    pub bank_groups: u32,
    pub row_bits: u32,
    pub col_bits: u32,
    pub cl: u32,
    pub cwl: u32,
    pub al: u32,
    pub wr: u32,
    pub rtp: u32,
    pub trcd: u32,
    pub trp: u32,
    pub tras: u32,
    pub trc: u32,
    pub trrd_s: u32,
    pub trrd_l: u32,
    pub tfaw: u32,
    pub tccd_s: u32,
    pub tccd_l: u32,
    pub twtr_s: u32,
    pub twtr_l: u32,
    pub trfc: u32,
    pub trefi: u32,
    pub tmrd: u32,
    pub tmod: u32,
    pub txpr: u32,
    pub tzqinit: u32,
    pub tzqcs: u32,
    pub tdllk: u32,
    pub twlmrd: u32,
    pub twldqsen: u32,
    pub trfc_ps: i64,
    pub trefi_ps: i64,
    /// MR0..MR6 opcodes in initialization order of the array index.
    pub mr: [u32; 7],
}

impl DramParams {
    /// BL8 fixed, AL 0, DLL on, `dm` enables the data mask (MR5 A10).
    pub fn new(width: Width, density: Density, grade: &str, tck_ps: u32, dm: bool) -> Result<DramParams, String> {
        let cfg = Config::new(width, density, grade, tck_ps).map_err(|e| e.to_string())?;
        let dev = Device::new(cfg.clone());
        let tm = dev.timings().clone();
        let cl = ddr4::speedbin::legal_cls(&cfg)[0];
        let cwl = ddr4::speedbin::legal_cwls(&cfg, false)[0];
        let wr_min = tm.t("tWR").nck as u32;
        let rtp_min = tm.t("tRTP").nck as u32;
        let wr_code = (0..9)
            .map(|c| {
                let m = mr::meaning(mr::field(0, "WR and RTP"), set(0, 0, "WR and RTP", c)).unwrap();
                let wr: u32 = m[3..].split(',').next().unwrap().parse().unwrap();
                let rtp: u32 = m.rsplit('=').next().unwrap().parse().unwrap();
                (c, wr, rtp)
            })
            .filter(|&(_, wr, rtp)| wr >= wr_min && rtp >= rtp_min)
            .min_by_key(|x| x.1)
            .ok_or("no WR/RTP code")?;
        let mut op = [0u32; 7];
        op[0] = set(op[0], 0, "Burst Length", 0);
        op[0] = set(op[0], 0, "Read Burst Type", 0);
        op[0] = set(op[0], 0, "CAS Latency", code_for(0, "CAS Latency", |m| m == format!("CL {cl}")));
        op[0] = set(op[0], 0, "WR and RTP", wr_code.0);
        op[0] = set(op[0], 0, "DLL Reset", 1);
        op[1] = set(op[1], 1, "DLL Enable", 1);
        op[2] = set(
            op[2],
            2,
            "CAS Write Latency",
            code_for(2, "CAS Write Latency", |m| m.starts_with(&format!("CWL {cwl}:"))),
        );
        let tccd_l = tm.t("tCCD_L").nck as u32;
        op[6] = set(
            op[6],
            6,
            "tCCD_L",
            code_for(6, "tCCD_L", |m| m.starts_with(&format!("tCCD_L min {tccd_l} "))),
        );
        if dm {
            op[5] = set(op[5], 5, "Data Mask", 1);
        }
        let g = cfg.geometry();
        let t = |n: &str| tm.t(n).nck as u32;
        Ok(DramParams {
            width,
            density,
            grade: cfg.bin.name.to_string(),
            tck_ps,
            bank_groups: g.bank_groups,
            row_bits: g.row_bits,
            col_bits: g.col_bits,
            cl,
            cwl,
            al: 0,
            wr: wr_code.1,
            rtp: wr_code.2,
            trcd: tm.core.trcd.nck as u32,
            trp: tm.core.trp.nck as u32,
            tras: tm.core.tras.nck as u32,
            trc: tm.core.trc.nck as u32,
            trrd_s: t("tRRD_S"),
            trrd_l: t("tRRD_L"),
            tfaw: t("tFAW"),
            tccd_s: t("tCCD_S"),
            tccd_l,
            twtr_s: t("tWTR_S"),
            twtr_l: t("tWTR_L"),
            trfc: t("tRFC1(min)"),
            trefi: (tm.trefi(1).ps / tck_ps as i64) as u32,
            tmrd: t("tMRD"),
            tmod: t("tMOD"),
            txpr: t("tXPR"),
            tzqinit: t("tZQinit"),
            tzqcs: t("tZQCS"),
            tdllk: t("tDLLK"),
            twlmrd: t("tWLMRD"),
            twldqsen: t("tWLDQSEN"),
            trfc_ps: tm.t("tRFC1(min)").ps,
            trefi_ps: tm.trefi(1).ps,
            mr: op,
        })
    }

    /// The opcode of MR `mri` for rank `rank` of `ranks`. One rank: the plain opcode. More than one rank: termination is on, as a
    /// board with several ranks on the data bus needs: RTT_NOM = RZQ/4 (MR1, the ODT pin of the ranks not being accessed),
    /// RTT_WR = RZQ/2 (MR2, dynamic ODT of the rank being written) and a different RTT_PARK per rank (MR5: RZQ/4, RZQ/2, RZQ/6, RZQ/3).
    pub fn mr_rank(&self, mri: usize, rank: usize, ranks: usize) -> u32 {
        let op = self.mr[mri];
        if ranks <= 1 {
            return op;
        }
        match mri {
            1 => set(op, 1, "RTT_NOM", 0b001),
            2 => set(op, 2, "RTT_WR", 0b001),
            5 => set(op, 5, "RTT_PARK", [0b001, 0b010, 0b011, 0b110][rank & 3]),
            _ => op,
        }
    }

    /// The parameters of the PHY's calibration engine (rank 0's mode registers as the controller programs them).
    pub fn train_cfg(&self, ranks: usize) -> crate::train::TrainCfg {
        crate::train::TrainCfg {
            tck_ps: self.tck_ps,
            rl: self.rl(),
            wl: self.wl(),
            tmod: self.tmod.max(24),
            tmrd: self.tmrd,
            twlmrd: self.twlmrd,
            twldqsen: self.twldqsen,
            mr1: self.mr_rank(1, 0, ranks),
            mr2: self.mr_rank(2, 0, ranks),
            mr3: self.mr_rank(3, 0, ranks),
            mr6: self.mr_rank(6, 0, ranks),
            trcd: self.trcd,
            trp: self.trp,
            tras: self.tras,
            twr: self.wr,
            trtp: self.rtp,
            twtr_l: self.twtr_l,
            tccd_l: self.tccd_l,
            trfc: self.trfc,
            bit_stages: true,
            dm: (self.mr[5] >> 10) & 1 == 1,
        }
    }

    /// Write latency in memory clocks (`CWL + AL`).
    pub fn wl(&self) -> u32 {
        self.cwl + self.al
    }
    /// Read latency in memory clocks (`CL + AL`).
    pub fn rl(&self) -> u32 {
        self.cl + self.al
    }
}
