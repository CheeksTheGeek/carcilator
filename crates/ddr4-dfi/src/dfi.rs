// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DFI types: the signal groups of one DFI clock cycle (docs/ref/dfi/README.md) and the timing parameters.
//!
//! One [`CtlCycle`] is everything the controller drives during one DFI clock, one [`PhyCycle`] everything the PHY drives.
//! With frequency ratio `R` (`DfiCfg::nph`), phase `p` of DFI cycle `n` is memory clock `R*n + p`. One to four ranks: `dfi_cs_n`, `dfi_odt`, `dfi_wrdata_cs_n` and `dfi_rddata_cs_n`
//! are per rank, held here as masks of the SELECTED ranks (bit r set = `cs_n[r]` low); CKE and RESET_n are shared by all ranks.

/// Largest supported frequency ratio (1:4).
pub const MAX_PH: usize = 4;
/// Byte lanes per beat (8 data + 1 ECC).
pub const LANES: usize = 9;
/// Bytes in the two beats of one memory clock (stride [`LANES`] per beat).
pub const DATA_BYTES: usize = 2 * LANES;

/// The two beats of one memory clock, four-state: `x` bit set = unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Data {
    pub v: [u8; DATA_BYTES],
    pub x: [u8; DATA_BYTES],
}

impl Default for Data {
    fn default() -> Data {
        Data {
            v: [0; DATA_BYTES],
            x: [0; DATA_BYTES],
        }
    }
}

impl Data {
    pub fn all_x() -> Data {
        Data {
            v: [0; DATA_BYTES],
            x: [0xff; DATA_BYTES],
        }
    }
    pub fn is_known(&self) -> bool {
        self.x.iter().all(|b| *b == 0)
    }
    /// Index of byte lane `lane` of beat `beat`.
    pub fn idx(beat: usize, lane: usize) -> usize {
        beat * LANES + lane
    }
}

/// The command pins of one phase: the DFI control interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub reset_n: bool,
    pub cke: bool,
    /// Selected ranks (bit r = `dfi_cs_n[r]` low); 0 = deselected.
    pub cs: u8,
    pub act_n: bool,
    /// A17..A0 (bits 16/15/14 = RAS_n/CAS_n/WE_n when `act_n` is high).
    pub address: u32,
    pub bg: u8,
    pub ba: u8,
    /// ODT pin per rank (bit r = `dfi_odt[r]` high).
    pub odt: u8,
    pub cid: u8,
    pub parity: bool,
}

impl Cmd {
    /// A deselected, idle phase (CKE and RESET_n as given).
    pub fn idle(reset_n: bool, cke: bool) -> Cmd {
        Cmd {
            reset_n,
            cke,
            cs: 0,
            act_n: true,
            address: 0x1c000,
            bg: 0,
            ba: 0,
            odt: 0,
            cid: 0,
            parity: false,
        }
    }
}

/// What the controller drives in one phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseCtl {
    pub cmd: Cmd,
    pub wrdata_en: bool,
    /// Rank mask of the data enable (bit r = `dfi_wrdata_cs_n[r]` low).
    pub wrdata_cs: u8,
    pub wrdata: Data,
    /// One bit per (beat, lane): index `beat * LANES + lane`, 1 = byte masked (DM_n low).
    pub wrdata_mask: u32,
    pub rddata_en: bool,
    pub rddata_cs: u8,
    pub dram_clk_disable: bool,
}

impl PhaseCtl {
    pub fn idle(reset_n: bool, cke: bool) -> PhaseCtl {
        PhaseCtl {
            cmd: Cmd::idle(reset_n, cke),
            wrdata_en: false,
            wrdata_cs: 0,
            wrdata: Data::default(),
            wrdata_mask: 0,
            rddata_en: false,
            rddata_cs: 0,
            dram_clk_disable: false,
        }
    }
}

/// Everything the controller drives during one DFI clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtlCycle {
    pub ph: [PhaseCtl; MAX_PH],
    pub init_start: bool,
    pub ctrlupd_req: bool,
    pub phyupd_ack: bool,
    pub lp_ctrl_req: bool,
    pub lp_data_req: bool,
    pub lp_wakeup: u8,
    pub wrlvl_en: bool,
    pub wrlvl_strobe: bool,
    pub rdlvl_en: bool,
    pub rdlvl_gate_en: bool,
    /// `dfi_freq_ratio` (DFI 4.0 Table 15: 0 = 1:1, 1 = 1:2, 2 = 1:4); checked only when `DfiCfg::freq_ratio_signal`.
    pub freq_ratio: u8,
    /// `dfi_frequency` (5 bits, Table 15); checked only when `DfiCfg::freq_range > 0`.
    pub frequency: u8,
    /// `dfi_lvl_pattern` (DDR4 encoding, Table 42), valid while a read leveling enable is asserted.
    pub lvl_pattern: u8,
    /// An unknown (X/Z) bit on a control signal of this cycle (set by the simulator glue, PLAN.md D4).
    pub ctl_unknown: bool,
}

impl CtlCycle {
    pub fn idle(reset_n: bool, cke: bool) -> CtlCycle {
        CtlCycle {
            ph: [PhaseCtl::idle(reset_n, cke); MAX_PH],
            init_start: false,
            ctrlupd_req: false,
            phyupd_ack: false,
            lp_ctrl_req: false,
            lp_data_req: false,
            lp_wakeup: 0,
            wrlvl_en: false,
            wrlvl_strobe: false,
            rdlvl_en: false,
            rdlvl_gate_en: false,
            freq_ratio: 0,
            frequency: 0,
            lvl_pattern: 0,
            ctl_unknown: false,
        }
    }
}

/// What the PHY drives in one phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseRsp {
    pub rddata: Data,
    pub rddata_valid: bool,
    pub alert_n: bool,
}

/// Everything the PHY drives during one DFI clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhyCycle {
    pub ph: [PhaseRsp; MAX_PH],
    pub init_complete: bool,
    pub ctrlupd_ack: bool,
    pub phyupd_req: bool,
    pub phyupd_type: u8,
    pub lp_ack: bool,
    /// Write leveling response, one bit per byte lane.
    pub wrlvl_resp: u16,
    /// Read leveling / gate response, one bit per byte lane.
    pub rdlvl_resp: u16,
    pub err: bool,
    /// `dfi_error_info` (4 bits, Tables 23 and 46), valid while `err` is set.
    pub err_info: u8,
}

impl Default for PhyCycle {
    fn default() -> PhyCycle {
        PhyCycle {
            ph: [PhaseRsp {
                alert_n: true,
                ..PhaseRsp::default()
            }; MAX_PH],
            init_complete: false,
            ctrlupd_ack: false,
            phyupd_req: false,
            phyupd_type: 0,
            lp_ack: false,
            wrlvl_resp: 0,
            rdlvl_resp: 0,
            err: false,
            err_info: 0,
        }
    }
}

/// DFI timing parameters (DFI 4.0 Tables 6, 8, 11, 14, 16, 19, 22). The latencies `tctrl_delay`, `wr_path`, `tphy_*`, `trddata_en` are in
/// DFI PHY clocks = memory clocks = phases (Table 8 note b: "defined in terms of DFI PHY clock cycles for frequency ratio systems"); every other
/// parameter is in DFI clocks, as the specification defines it. Values the specification leaves to the MC, PHY or system are "defined here"
/// (docs/ref/dfi/README.md, parameter table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DfiTiming {
    /// Command latency: DFI control bus to DRAM pins (Table 6).
    pub tctrl_delay: u32,
    /// Write data latency: `dfi_wrdata_en` to the data on DQ (R, at least 2 so the DQS preamble can start in time).
    pub wr_path: u32,
    /// Write command to `dfi_wrdata_en` (Table 8).
    pub tphy_wrlat: u32,
    /// `dfi_wrdata_en` to the data (Table 8; 0: data is in the enabled phase).
    pub tphy_wrdata: u32,
    /// Read command to `dfi_rddata_en` (Table 11).
    pub trddata_en: u32,
    /// `dfi_rddata_en` to `dfi_rddata_valid`, maximum (Table 11).
    pub tphy_rdlat: u32,
    /// Write data enable to the end of the write transfer on the DRAM bus (Table 8), DFI clocks.
    pub twrdata_delay: u32,
    /// Maximum DFI clocks from `dfi_init_start` (after a frequency change request) deassert to `dfi_init_complete` assert (Table 16).
    pub tinit_complete: u32,
    /// DFI clocks `dfi_init_start` is held to give the PHY time to answer a frequency change request (Table 16, MC defined).
    pub tinit_start: u32,
    pub tctrlupd_min: u32,
    pub tctrlupd_max: u32,
    /// `dfi_phyupd_req` to `dfi_phyupd_ack`, maximum (Table 14).
    pub tphyupd_resp: u32,
    /// `dfi_phyupd_ack` to `dfi_phyupd_req` de-assertion, maximum, per `dfi_phyupd_type` 0..3 (Table 14).
    pub tphyupd_type: [u32; 4],
    /// `dfi_lp_*_req` to `dfi_lp_ack`, maximum (Table 22: 1..=7).
    pub tlp_resp: u32,
    /// DFI clocks the PHY takes to answer a leveling enable with its response (model PHY).
    pub tphy_lvl_resp: u32,
    /// Maximum DFI clocks between a parity-bearing command and `dfi_alert_n` (Table 16, min supportable 4).
    pub tphy_paritylat: u32,
    /// Window of DFI clocks between the CRC-bearing `dfi_wrdata_en` and the alert (Table 8: crcmin >= 0, crcmax >= 1).
    pub tphy_crcmin_lat: u32,
    pub tphy_crcmax_lat: u32,
    /// Read training: `dfi_rdlvl_en` / `dfi_rdlvl_gate_en` to the first read command; read to read (Table 19), DFI clocks.
    pub trdlvl_en: u32,
    pub trdlvl_rr: u32,
    /// Maximum DFI clocks the MC waits for `dfi_rdlvl_resp` (Table 19).
    pub trdlvl_max: u32,
    /// Write leveling: `dfi_wrlvl_en` to the first `dfi_wrlvl_strobe`; the wait for `dfi_wrlvl_resp` (Table 19), DFI clocks.
    pub twrlvl_en: u32,
    pub twrlvl_max: u32,
}

/// Write CRC placement (DFI 4.0 Table 9 `phycrc_mode`, section 4.5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crc {
    /// No write CRC.
    Off,
    /// `phycrc_mode = 0`: the MC generates the CRC and extends `dfi_wrdata_en` by one DFI PHY clock of CRC data.
    Mc,
    /// `phycrc_mode = 1`: the PHY generates it; `dfi_wrdata_en` covers the data only.
    Phy,
}

/// Configuration of one DFI link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DfiCfg {
    /// Phases per DFI clock: 1, 2 or 4 (frequency ratio 1:1, 1:2, 1:4).
    pub nph: usize,
    /// Ranks (1, 2 or 4).
    pub ranks: usize,
    /// Byte lanes in use (8, or 9 with ECC).
    pub lanes: usize,
    /// Burst length in beats (8).
    pub bl: u32,
    pub timing: DfiTiming,
    /// The system uses CA parity (`dfi_parity_in` is driven, `dfi_alert_n` reports parity errors; Table 3).
    pub ca_parity: bool,
    /// Write CRC placement.
    pub crc: Crc,
    /// `dfi_freq_ratio` is implemented (optional for single-ratio systems, Table 3).
    pub freq_ratio_signal: bool,
    /// `phyfreq_range` when `dfi_frequency` is implemented (1..=32), else 0 (Table 17).
    pub freq_range: u32,
    /// Read data words are returned in the rolling order of section 4.9.4 (the checker enforces it only then; the model PHY returns word `w`
    /// at the memory-clock phase `w`, which is the rolling order when every READ starts on phase 0: docs/ref/dfi/README.md, deviations).
    pub rolling_read: bool,
}

impl DfiCfg {
    /// The model's timing for ratio `r`, write latency `wl = CWL + AL` and read latency `rl = CL + AL` (memory clocks):
    /// `tctrl_delay = R`, `tphy_wrlat = WL + tctrl_delay - wr_path` (= WL - 1 for R >= 2: the PHY delays the write waveform of every lane by one clock, see phy.rs), `trddata_en = RL`, `tphy_rdlat = 3R` (see README).
    pub fn new(nph: usize, lanes: usize, wl: u32, rl: u32) -> DfiCfg {
        assert!(matches!(nph, 1 | 2 | 4), "DFI frequency ratio 1:{nph}");
        assert!(lanes == 8 || lanes == 9);
        let r = nph as u32;
        DfiCfg {
            nph,
            ranks: 1,
            lanes,
            bl: 8,
            timing: DfiTiming {
                tctrl_delay: r,
                wr_path: r.max(2) + 1,
                tphy_wrlat: wl + r - (r.max(2) + 1),
                tphy_wrdata: 0,
                trddata_en: rl,
                tphy_rdlat: 3 * r,
                twrdata_delay: 16,
                tinit_complete: 8,
                tinit_start: 8,
                tctrlupd_min: 4,
                tctrlupd_max: 64,
                tphyupd_resp: 16,
                tphyupd_type: [16, 32, 64, 128],
                tlp_resp: 7,
                tphy_lvl_resp: 4,
                tphy_paritylat: 4,
                tphy_crcmin_lat: 0,
                tphy_crcmax_lat: 16,
                trdlvl_en: 1,
                trdlvl_rr: 8,
                trdlvl_max: 1 << 20,
                twrlvl_en: 2,
                twrlvl_max: 1 << 20,
            },
            ca_parity: false,
            crc: Crc::Off,
            freq_ratio_signal: false,
            freq_range: 0,
            rolling_read: false,
        }
    }
    /// The parameter ranges of the specification (Tables 14, 16, 19, 22), `Err` names the first one violated.
    pub fn validate(&self) -> Result<(), String> {
        let t = &self.timing;
        let chk = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_string()) };
        chk((1..=7).contains(&t.tlp_resp), "tlp_resp must be 1..=7 (Table 22)")?;
        chk(t.tctrlupd_min >= 1 && t.tctrlupd_max >= t.tctrlupd_min, "tctrlupd_min >= 1 and tctrlupd_max >= tctrlupd_min (Tables 13, 14)")?;
        chk(t.tphyupd_resp >= 1 && t.tphyupd_type.iter().all(|x| *x >= 1), "tphyupd_resp and tphyupd_typeX >= 1 (Table 14)")?;
        chk(t.tphy_paritylat >= 4, "tphy_paritylat >= 4 (Table 16)")?;
        chk(t.tphy_crcmax_lat >= 1 && t.tphy_crcmax_lat >= t.tphy_crcmin_lat, "tphy_crcmax_lat >= 1 and >= tphy_crcmin_lat (Table 8)")?;
        chk(t.trdlvl_en >= 1 && t.trdlvl_rr >= 1 && t.trdlvl_max >= 1 && t.twrlvl_en >= 1 && t.twrlvl_max >= 1, "training timing parameters >= 1 (Table 19)")?;
        chk(self.freq_range <= 32, "phyfreq_range 1..=32 (Table 17)")?;
        Ok(())
    }
    /// The same link with `ranks` ranks (1, 2 or 4).
    pub fn with_ranks(mut self, ranks: usize) -> DfiCfg {
        assert!(matches!(ranks, 1 | 2 | 4), "{ranks} ranks");
        self.ranks = ranks;
        self
    }
    /// Memory clocks one burst's data enable lasts (BL/2).
    pub fn burst_clocks(&self) -> u32 {
        self.bl / 2
    }
}

/// A decoded DRAM command of one phase (JESD79-4C Table 35 truth table, DDR4 only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DramCmd {
    Des,
    Nop,
    Act { bg: u8, ba: u8, row: u32 },
    Rd { bg: u8, ba: u8, col: u32, ap: bool },
    Wr { bg: u8, ba: u8, col: u32, ap: bool },
    Pre { bg: u8, ba: u8 },
    Prea,
    Ref,
    Mrs { mr: u32, op: u32 },
    Zq { long: bool },
    /// RAS_n/CAS_n/WE_n = L/H/H: reserved.
    Reserved,
}

impl Cmd {
    /// Decode this phase's command pins.
    pub fn decode(&self) -> DramCmd {
        if self.cs == 0 {
            return DramCmd::Des;
        }
        if !self.act_n {
            return DramCmd::Act {
                bg: self.bg,
                ba: self.ba,
                row: self.address & 0x3ffff,
            };
        }
        let a = self.address;
        let (ras, cas, we) = ((a >> 16) & 1, (a >> 15) & 1, (a >> 14) & 1);
        let col = a & 0x3ff;
        let ap = (a >> 10) & 1 == 1;
        match (ras, cas, we) {
            (0, 0, 0) => DramCmd::Mrs {
                mr: ((self.bg as u32 & 1) << 2) | self.ba as u32,
                op: a & 0x3ffff & !(7 << 14),
            },
            (0, 0, 1) => DramCmd::Ref,
            (0, 1, 0) => {
                if ap {
                    DramCmd::Prea
                } else {
                    DramCmd::Pre {
                        bg: self.bg,
                        ba: self.ba,
                    }
                }
            }
            (0, 1, 1) => DramCmd::Reserved,
            (1, 0, 0) => DramCmd::Wr {
                bg: self.bg,
                ba: self.ba,
                col,
                ap,
            },
            (1, 0, 1) => DramCmd::Rd {
                bg: self.bg,
                ba: self.ba,
                col,
                ap,
            },
            (1, 1, 0) => DramCmd::Zq { long: ap },
            _ => DramCmd::Nop,
        }
    }

    /// The same command on rank mask `cs` (bit r = rank r selected).
    pub fn on(mut self, cs: u8) -> Cmd {
        self.cs = cs;
        self
    }
    /// Lowest selected rank (0 when deselected).
    pub fn rank(&self) -> usize {
        self.cs.trailing_zeros().min(7) as usize
    }

    /// Build the pins of an ACT.
    pub fn act(bg: u8, ba: u8, row: u32) -> Cmd {
        Cmd {
            cs: 1,
            act_n: false,
            address: row & 0x3ffff,
            bg,
            ba,
            ..Cmd::idle(true, true)
        }
    }
    fn cas(rcw: u32, bg: u8, ba: u8, a: u32) -> Cmd {
        Cmd {
            cs: 1,
            act_n: true,
            address: (rcw << 14) | a,
            bg,
            ba,
            ..Cmd::idle(true, true)
        }
    }
    /// RD with BL8 fixed (A12 = 1), `col` a multiple of 8.
    pub fn rd(bg: u8, ba: u8, col: u32, ap: bool) -> Cmd {
        Cmd::cas(0b101, bg, ba, (col & 0x3ff) | ((ap as u32) << 10) | (1 << 12))
    }
    pub fn wr(bg: u8, ba: u8, col: u32, ap: bool) -> Cmd {
        Cmd::cas(0b100, bg, ba, (col & 0x3ff) | ((ap as u32) << 10) | (1 << 12))
    }
    pub fn pre(bg: u8, ba: u8) -> Cmd {
        Cmd::cas(0b010, bg, ba, 0)
    }
    pub fn prea() -> Cmd {
        Cmd::cas(0b010, 0, 0, 1 << 10)
    }
    pub fn refresh() -> Cmd {
        Cmd::cas(0b001, 0, 0, 0)
    }
    pub fn zq(long: bool) -> Cmd {
        Cmd::cas(0b110, 0, 0, (long as u32) << 10)
    }
    pub fn mrs(mr: u32, op: u32) -> Cmd {
        Cmd {
            cs: 1,
            act_n: true,
            address: op & 0x3ffff & !(7 << 14),
            bg: ((mr >> 2) & 1) as u8,
            ba: (mr & 3) as u8,
            ..Cmd::idle(true, true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_round_trips() {
        assert_eq!(Cmd::act(1, 2, 0x1234).decode(), DramCmd::Act { bg: 1, ba: 2, row: 0x1234 });
        assert_eq!(Cmd::rd(3, 1, 0x38, true).decode(), DramCmd::Rd { bg: 3, ba: 1, col: 0x38, ap: true });
        assert_eq!(Cmd::wr(0, 0, 8, false).decode(), DramCmd::Wr { bg: 0, ba: 0, col: 8, ap: false });
        assert_eq!(Cmd::pre(2, 3).decode(), DramCmd::Pre { bg: 2, ba: 3 });
        assert_eq!(Cmd::prea().decode(), DramCmd::Prea);
        assert_eq!(Cmd::refresh().decode(), DramCmd::Ref);
        assert_eq!(Cmd::zq(true).decode(), DramCmd::Zq { long: true });
        assert_eq!(Cmd::mrs(5, 0x400).decode(), DramCmd::Mrs { mr: 5, op: 0x400 });
        assert_eq!(Cmd::idle(true, true).decode(), DramCmd::Des);
    }
}
