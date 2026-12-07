// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The shell configuration: what `tools/pcie4/gen_shell.py` reads from the user's `.xci` and passes to the `Pcie4Core`
//! foreign instance as parameters (names below), plus the clock ratio of decision TL3.

use pcie4_axis::{Alignment, Width};

/// One base address register of PF0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BarCfg {
    /// Size in bytes (a power of two, >= 16 for memory, >= 4 for I/O); 0 = disabled.
    pub size: u64,
    /// 64-bit memory BAR (occupies this BAR and the next).
    pub is64: bool,
    pub prefetch: bool,
    /// I/O BAR instead of memory.
    pub io: bool,
}

/// Everything the core needs from the IP configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreCfg {
    pub width: Width,
    /// CQ and CC alignment (`AXISTEN_IF_CQ_ALIGNMENT_MODE`).
    pub cq_align: Alignment,
    /// RQ and RC alignment (`AXISTEN_IF_RQ_ALIGNMENT_MODE`).
    pub rq_align: Alignment,
    /// Lanes: 1, 2, 4, 8 or 16 (`PL_LINK_CAP_MAX_LINK_WIDTH`).
    pub link_width: u32,
    /// 1..=8: 2.5, 5.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0 GT/s (`PL_LINK_CAP_MAX_LINK_SPEED`; the `pcie4_uscale_plus` block has
    /// 1..=4, the rest is for forward use). The endpoint's capability: both engines train up to it.
    pub link_gen: u32,
    /// The root complex's own speed capability, 1..=8, or 0 = the same as `link_gen` (`+PCIE4_RC_GEN`, `RC_LINK_GEN`). The link
    /// settles at the lower of the two.
    pub rc_link_gen: u32,
    /// Opt-in (`+PCIE4_ALLOW_DOWNSHIFT=1`, `ALLOW_DOWNSHIFT`): a speed change to a lower rate (`Host::change_rate`,
    /// `Core::request_rate_change`) is a real downshift in both engines (`pcievhost::link_opts::CONFIG_TL_ALLOW_DOWNSHIFT`,
    /// `docs/design/pcie-downshift.md`). Off: only upward changes are supported.
    pub allow_downshift: bool,
    /// Opt-in (`+PCIE4_NEGOTIATE_WIDTH=1`, `NEGOTIATE_WIDTH`): the LTSSM's Configuration negotiates the link width from the
    /// lanes that work on both ends (`pcievhost::link_opts::CONFIG_TL_NEGOTIATE_WIDTH`), so `cfg_negotiated_width` reports the
    /// result. Required for a nonzero `rc_link_width` or `lane_fail`.
    pub negotiate_width: bool,
    /// The root complex's own lane count (1, 2, 4, 8, 16) or 0 = the same as `link_width` (`+PCIE4_RC_WIDTH`, `RC_LINK_WIDTH`).
    pub rc_link_width: u32,
    /// Failed lanes (bit i = lane i; `+PCIE4_LANE_FAIL=<hex>`, `LANE_FAIL`): a failed lane carries nothing in either direction.
    /// Lane 0 cannot fail (lane reversal is not modelled).
    pub lane_fail: u32,
    /// Opt-in (`+PCIE4_LANE_REVERSAL=1`, `LANE_REVERSAL`, needs `negotiate_width`): the board crosses the lanes (the root complex's lane
    /// i meets the endpoint's lane W-1-i over the negotiated width W) and both ends support lane reversal
    /// (`pcievhost::link_opts::CONFIG_TL_LANE_REVERSAL`): the endpoint finds the reversal in Configuration. Composed path only.
    pub lane_reversal: bool,
    /// Opt-in (`+PCIE4_X12=1`, `X12`, needs `negotiate_width`): x12 is a valid width (ports of 12 lanes, and x12 between x16 and x8 in
    /// the ladder; not at the flit rates, Gen6 and above).
    pub x12: bool,
    /// Opt-in (`+PCIE4_SPEED_EI=1`, `SPEED_EI`): Recovery.Speed with its electrical-idle step and the fallback to the previous rate
    /// when RcvrLock fails at the new one (`pcievhost::link_opts::CONFIG_TL_SPEED_EI`).
    pub speed_ei: bool,
    /// Fault injection (`+PCIE4_SPEED_FAIL=<1..8>`, `SPEED_FAIL_RATE`, needs `speed_ei`): the endpoint fails RcvrLock when a speed change
    /// commits this generation (`CONFIG_TL_FAIL_RATE`).
    pub speed_fail_rate: u32,
    /// Opt-in (`+PCIE4_AUTONOMOUS=1`, `AUTONOMOUS`): the endpoint may request speed and width changes on its own
    /// (`Core::request_autonomous_change`, `Core::request_autonomous_width`; `CONFIG_TL_AUTONOMOUS`), subject to the capability's
    /// Hardware Autonomous Speed / Width Disable bits.
    pub autonomous: bool,
    /// `user_clk` in kHz (`axisten_freq` MHz x 1000).
    pub user_clk_khz: u64,
    /// `axisten_if_enable_client_tag`.
    pub client_tag: bool,
    /// Device Capabilities 2 bit 17, 10-Bit Tag Requester Supported (7.5.3.15): makes Device Control 2 bit 12 (10-Bit Tag Requester
    /// Enable) RW. The Intel P-tile / R-tile cores support 10-bit tag requests, the Xilinx cores modelled here do not.
    pub tag10_req: bool,
    /// Device Capabilities 2 bits 4:0 (7.5.3.15): Completion Timeout Ranges Supported (bits 3:0) and Completion Timeout Disable Supported (bit 4).
    /// With a range advertised Device Control 2 bits 3:0 (Completion Timeout Value) are RW, with bit 4 so is Completion Timeout Disable;
    /// 0 (the default, the Xilinx cores modelled here): no programmable Completion Timeout, both fields are RsvdP.
    pub cto_ranges: u8,
    pub vendor_id: u16,
    pub device_id: u16,
    pub subsys_vendor_id: u16,
    pub subsys_id: u16,
    /// 24-bit class code {base, sub, interface}.
    pub class_code: u32,
    pub revision_id: u8,
    pub bars: [BarCfg; 6],
    pub msi_enabled: bool,
    /// Multiple Message Capable: log2 of the vector count (0..=5).
    pub msi_mmc: u8,
    /// MSI-X capability (`pf0_msix_enabled`): the table and PBA live in the user's BAR memory (the "external" interface:
    /// the application drives `cfg_interrupt_msix_address/data/int`).
    pub msix_enabled: bool,
    /// Table size in vectors (the capability's Table Size field + 1), 1..=2048.
    pub msix_table_size: u32,
    /// BAR index and byte offset (8-byte aligned) of the table and of the PBA.
    pub msix_table_bir: u8,
    pub msix_table_off: u32,
    pub msix_pba_bir: u8,
    pub msix_pba_off: u32,
    /// Interrupt Pin of the header: 0 = none, 1..=4 = INTA..INTD (`PF0_INTERRUPT_PIN`).
    pub intx_pin: u8,
    /// Device Serial Number extended capability at 0x100 (`pf0_dsn_cap_enable`); the value is the `cfg_dsn` port.
    pub dsn_enabled: bool,
    /// PTM Requester capability (PCIe Base 6.0 7.9.15): after the DSN of a single-function core; with several functions in PF0 only, after ARI / SR-IOV
    /// (`cfgspace::ptm_cap`). The R-tile guide: PTM on Ports 0 and 1, Endpoint.
    pub ptm: bool,
    /// Device Capabilities Max_Payload_Size Supported (0 = 128 B .. 3 = 1024 B).
    pub max_payload_cap: u8,
    /// `extended_tag_field`.
    pub ext_tag: bool,
    /// Straddle per interface, the `STRADDLE` parameter bits: [`STRADDLE_CQ`], [`STRADDLE_CC`], [`STRADDLE_RQ`] (512 bits),
    /// [`STRADDLE_RC`] (256 or 512 bits), [`STRADDLE_RC4`] (RC 512 4-TLP mode).
    pub straddle: u8,
    /// FLR guard (`+PCIE4_FLR_TIMEOUT=<cycles>`, `FLR_TIMEOUT`): `user_clk` cycles the application may keep `cfg_flr_in_process`
    /// high without pulsing `cfg_flr_done` before the run fails with the reason; 0 = unbounded. Default [`DEFAULT_FLR_TIMEOUT`].
    pub flr_timeout: u64,
    /// Where the capabilities of the type-0 configuration space sit ([`CapMap`]; the `PCIE_CAP_OFFSET` parameter). Default: the layout
    /// every trace of this crate was recorded with ([`CapMap::LEGACY`]).
    pub caps: CapMap,
    /// Several physical functions and / or SR-IOV virtual functions (ARI numbering): `None` = the single function of every other
    /// configuration, whose behaviour is unchanged.
    pub multi: Option<MultiCfg>,
}

/// The multi-function part of the IP configuration (`pcie4_uscale_plus` / QDMA: up to 4 PFs with ARI, SR-IOV VFs).
///
/// Function numbers are the ARI function numbers of the routing ID: PF `p` is function `p` (four PF slots whatever `pfs` is, as the
/// four PFs of the QDMA); VF `k` of PF `p` is function `4 + vfs[0] + .. + vfs[p-1] + k`, i.e. the SR-IOV capability of PF `p` has `First VF Offset` = that number - `p` and `VF Stride` 1
/// (the flat numbering `qdma_carc::QdmaCfg::vf_func` uses). PFs 1.. repeat PF0's header (device ID + 0x100 x p), BARs and capabilities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiCfg {
    /// Physical functions, 1..=8.
    pub pfs: u8,
    /// `TotalVFs` of PFs 0..3 (0 = no SR-IOV capability in that PF).
    pub vfs: [u16; 4],
    /// `TotalVFs` of PFs 4..7 (a core with more than four PFs: the PF slots are then 8, see [`MultiCfg::pf_slots`]).
    pub vfs_hi: [u16; 4],
    /// Device ID of the VFs of PF `p`: `vf_device_id + 0x100 p`.
    pub vf_device_id: u16,
    /// The VF BARs (the same for every VF; BAR n of VF k is at `VF BAR n` + k x size).
    pub vf_bars: [BarCfg; 6],
    /// The VFs' MSI-X capability: table size in vectors, byte offsets of the table and the PBA in VF BAR0.
    pub vf_msix_table_size: u32,
    pub vf_msix_table_off: u32,
    pub vf_msix_pba_off: u32,
}

/// VFs per device (the Intel tiles' guides: 2048).
pub const MAX_VFS: usize = 2048;

/// Function numbers 0..4 are the PF slots.
pub const PF_SLOTS: usize = 4;

impl MultiCfg {
    /// `TotalVFs` of PF `pf` (0..8).
    pub fn vf_count(&self, pf: usize) -> u16 {
        if pf < 4 { self.vfs[pf] } else { self.vfs_hi[pf - 4] }
    }

    /// `TotalVFs` of every PF slot (8 entries).
    pub fn vf_counts(&self) -> [u16; 8] {
        [self.vfs[0], self.vfs[1], self.vfs[2], self.vfs[3], self.vfs_hi[0], self.vfs_hi[1], self.vfs_hi[2], self.vfs_hi[3]]
    }

    pub fn total_vfs(&self) -> usize {
        self.vf_counts().iter().map(|v| *v as usize).sum()
    }

    /// Function numbers reserved for the PFs: [`PF_SLOTS`] (four, as the QDMA's flat numbering), or eight with more than four PFs.
    pub fn pf_slots(&self) -> usize {
        if self.pfs > 4 { 8 } else { PF_SLOTS }
    }

    /// Function offsets: PFs then VFs (offsets of 256 and more are on further bus numbers, `pcie4_axis::routing`).
    pub fn functions(&self) -> usize {
        self.pf_slots() + self.total_vfs()
    }

    /// The function number of VF `k` (0-based) of PF `pf`.
    pub fn vf_func(&self, pf: usize, k: usize) -> usize {
        self.pf_slots() + self.vf_counts()[..pf].iter().map(|v| *v as usize).sum::<usize>() + k
    }

    /// `First VF Offset` of PF `pf`.
    pub fn first_vf_offset(&self, pf: usize) -> usize {
        self.vf_func(pf, 0) - pf
    }

    /// (PF, VF index) of a function number, `None` for a PF number or one beyond the last VF.
    pub fn vf_of(&self, f: usize) -> Option<(usize, usize)> {
        let mut n = f.checked_sub(self.pf_slots())?;
        for pf in 0..self.pfs as usize {
            if n < self.vf_count(pf) as usize {
                return Some((pf, n));
            }
            n -= self.vf_count(pf) as usize;
        }
        None
    }
}

/// 100 000 `user_clk` cycles (400 us at 250 MHz): far above any application's FLR (the reference endpoint takes 8), below the
/// generated testbench's 2 ms default limit so the reason is what is reported.
pub const DEFAULT_FLR_TIMEOUT: u64 = 100_000;

pub const STRADDLE_CQ: u8 = 1;
pub const STRADDLE_CC: u8 = 2;
pub const STRADDLE_RQ: u8 = 4;
pub const STRADDLE_RC: u8 = 8;
pub const STRADDLE_RC4: u8 = 16;

impl Default for CoreCfg {
    fn default() -> Self {
        let mut bars = [BarCfg::default(); 6];
        bars[0] = BarCfg { size: 4096, ..Default::default() };
        CoreCfg {
            width: Width::W64,
            cq_align: Alignment::DwordAligned,
            rq_align: Alignment::DwordAligned,
            link_width: 1,
            link_gen: 3,
            rc_link_gen: 0,
            allow_downshift: false,
            negotiate_width: false,
            rc_link_width: 0,
            lane_fail: 0,
            lane_reversal: false,
            x12: false,
            speed_ei: false,
            speed_fail_rate: 0,
            autonomous: false,
            user_clk_khz: 250_000,
            client_tag: false,
            tag10_req: false,
            cto_ranges: 0,
            vendor_id: 0x10ee,
            device_id: 0x9031,
            subsys_vendor_id: 0x10ee,
            subsys_id: 0x0007,
            class_code: 0x05_80_00,
            revision_id: 0,
            bars,
            msi_enabled: true,
            msi_mmc: 0,
            msix_enabled: false,
            msix_table_size: 1,
            msix_table_bir: 0,
            msix_table_off: 0,
            msix_pba_bir: 0,
            msix_pba_off: 0,
            intx_pin: 0,
            dsn_enabled: false,
            ptm: false,
            max_payload_cap: 3,
            ext_tag: true,
            straddle: 0,
            flr_timeout: DEFAULT_FLR_TIMEOUT,
            caps: CapMap::LEGACY,
            multi: None,
        }
    }
}

/// Byte offsets of the PCI Express and MSI-X capabilities in the type-0 configuration space (the other capabilities are fixed: PM at
/// 0x40, MSI at 0x48).
///
/// * [`CapMap::LEGACY`] (default, `PCIE_CAP_OFFSET` 0x60): PM 0x40 -> MSI 0x48 -> PCI Express 0x60..0x9C -> MSI-X 0xA0.
/// * [`CapMap::PG213`] (`PCIE_CAP_OFFSET` 0x70): the layout of the UltraScale+ integrated block, PG213 (v1.3) "Configuration Space"
///   Table 2: PM 0x40, MSI 0x48..0x5C, MSI-X 0x60..0x68, PCI Express 0x70..0xA4 (Device Control at 0x78, Link Control at 0x80, Link
///   Control 2 at 0xA0), the PCI Express capability last in the list. Designs with a hard-coded offset (verilog-pcie's `pcie_us_cfg`
///   reads Device Control at `PCIE_CAP_OFFSET` 12'h070 + 8) read the right word only in this layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapMap {
    pub pcie: u32,
    pub msix: u32,
}

impl CapMap {
    pub const LEGACY: CapMap = CapMap { pcie: 0x60, msix: 0xa0 };
    pub const PG213: CapMap = CapMap { pcie: 0x70, msix: 0x60 };
    /// The layout of a `PCIE_CAP_OFFSET` value (0x60 or 0x70).
    pub fn from_pcie_offset(o: u32) -> Option<CapMap> {
        [CapMap::LEGACY, CapMap::PG213].into_iter().find(|m| m.pcie == o)
    }
    pub fn dev_ctl(self) -> u32 {
        self.pcie + 0x08
    }
    pub fn link_ctl(self) -> u32 {
        self.pcie + 0x10
    }
    pub fn link_ctl2(self) -> u32 {
        self.pcie + 0x30
    }
    /// The capability that follows the PCI Express capability in the linked list (0 = the end).
    pub fn pcie_next(self, msix_enabled: bool) -> u32 {
        if self == CapMap::LEGACY && msix_enabled { self.msix } else { 0 }
    }
    /// The capability that follows MSI in the linked list.
    pub fn msi_next(self, msix_enabled: bool) -> u32 {
        if self == CapMap::PG213 && msix_enabled { self.msix } else { self.pcie }
    }
}

/// Line rate of generation `g` in MT/s (1..=8: 2.5, 5, 8, 16, 32, 64, 128, 256 GT/s).
pub fn gt_mt(g: u32) -> u128 {
    match g {
        1 => 2500,
        2 => 5000,
        3 => 8000,
        4 => 16000,
        5 => 32000,
        6 => 64000,
        7 => 128000,
        _ => 256000,
    }
}

/// Physical-layer coding of a generation: the efficiency `(num, den)` of data bits on the wire, which is what turns the line
/// rate into engine symbol clocks (see [`symbol_ratio_at`]).
///
/// * Gen1, Gen2: 8b/10b, 8 data bits per 10 line bits (one 10-bit symbol per engine clock and lane).
/// * Gen3, Gen4, Gen5: 128b/130b, 128 data bits per 130 line bits (a 16-byte block per lane per 130 UI).
/// * Gen6, Gen7, Gen8: flit mode (PAM4 FEC, 256-byte flits): every one of the 256 flit bytes (236 TL, 6 DLP, 8 CRC, 6 FEC) is a
///   symbol the engine clocks, so the ratio is 1; the TL share (236/256) shows up as the engine's own flit packing.
pub fn encoding(g: u32) -> (u128, u128) {
    match g {
        1 | 2 => (8, 10),
        3..=5 => (128, 130),
        _ => (1, 1),
    }
}

/// TL3: engine symbol clocks per `user_clk` at generation `g` as the fraction `num / den`. One engine clock moves one data
/// byte (8 data bits, `encoding` accounts for the line overhead) on every lane, measured in `tests/diff_paths.rs`
/// (`engine_clock_carries_one_byte_per_lane`), so
///
/// `symbol clocks per user_clk = GT/s x 1e9 x enc / 8 / (user_clk_khz x 1e3)`
///
/// and lanes x symbol clocks per `user_clk` is the link's data bytes per `user_clk`.
pub fn symbol_ratio_at(g: u32, user_clk_khz: u64) -> (u128, u128) {
    let (enc_num, enc_den) = encoding(g);
    (gt_mt(g) * 1000 * enc_num, enc_den * 8 * u128::from(user_clk_khz))
}

/// `CONFIG_DATA_RATE_GENn` and the TS data-rate identifier of generation `g` (1..=8; Gen8 from `pcievhost::gen8`).
pub fn rate_ids(g: u32) -> (i32, i32) {
    use pcievhost::consts::*;
    match g {
        1 => (CONFIG_DATA_RATE_GEN1 as i32, TS_DATA_RATE_GEN1 as i32),
        2 => (CONFIG_DATA_RATE_GEN2 as i32, TS_DATA_RATE_GEN2 as i32),
        3 => (CONFIG_DATA_RATE_GEN3 as i32, TS_DATA_RATE_GEN3 as i32),
        4 => (CONFIG_DATA_RATE_GEN4 as i32, TS_DATA_RATE_GEN4 as i32),
        5 => (CONFIG_DATA_RATE_GEN5 as i32, TS_DATA_RATE_GEN5 as i32),
        6 => (CONFIG_DATA_RATE_GEN6 as i32, TS_DATA_RATE_GEN6 as i32),
        7 => (CONFIG_DATA_RATE_GEN7 as i32, TS_DATA_RATE_GEN7 as i32),
        _ => (pcievhost::gen8::CONFIG_DATA_RATE_GEN8, pcievhost::gen8::TS_DATA_RATE_GEN8),
    }
}

/// The generation (1..=8) of a TS data-rate identifier.
pub fn gen_of_ts_rate(ts_rate: i32) -> u32 {
    pcievhost::ltssm_rate::ts_rate_to_gen(ts_rate) as u32
}

/// The `cfg_negotiated_width` code of a lane count: 0 x1, 1 x2, 2 x4, 3 x8, 4 x16 (PG213); x12 (not a width of the block) is
/// 5, the next unused code of the 3-bit port.
pub fn width_code_of(lanes: u32) -> u64 {
    if lanes == 12 { 5 } else { u64::from(lanes.trailing_zeros()) }
}

/// Parameter names of the `Pcie4Core` foreign module (emitted by `tools/pcie4/gen_shell.py`).
pub mod param {
    pub const AXI_WIDTH: &str = "AXI_WIDTH";
    pub const CQ_ALIGN_ADDR: &str = "CQ_ALIGN_ADDR";
    pub const RQ_ALIGN_ADDR: &str = "RQ_ALIGN_ADDR";
    pub const STRADDLE: &str = "STRADDLE";
    pub const FLR_TIMEOUT: &str = "FLR_TIMEOUT";
    /// Offset of the PCI Express capability: 0x60 (default) or 0x70 (the layout of PG213, `CapMap::PG213`).
    pub const PCIE_CAP_OFFSET: &str = "PCIE_CAP_OFFSET";
    /// Multi-function (`FUNCS` > 1 or any `VF_COUNT_<p>` > 0): physical functions, per-PF SR-IOV VF counts, the VFs' device ID and
    /// `VF_BAR<n>_SIZE` / `VF_BAR<n>_FLAGS` (flags as `BAR<n>_FLAGS`).
    pub const FUNCS: &str = "FUNCS";
    pub const VF_DEVICE_ID: &str = "VF_DEVICE_ID";
    pub fn vf_count(pf: usize) -> String {
        format!("VF_COUNT_{pf}")
    }
    pub fn vf_bar_size(n: usize) -> String {
        format!("VF_BAR{n}_SIZE")
    }
    pub fn vf_bar_flags(n: usize) -> String {
        format!("VF_BAR{n}_FLAGS")
    }
    pub const LINK_WIDTH: &str = "LINK_WIDTH";
    pub const LINK_GEN: &str = "LINK_GEN";
    pub const RC_LINK_GEN: &str = "RC_LINK_GEN";
    pub const ALLOW_DOWNSHIFT: &str = "ALLOW_DOWNSHIFT";
    pub const NEGOTIATE_WIDTH: &str = "NEGOTIATE_WIDTH";
    pub const RC_LINK_WIDTH: &str = "RC_LINK_WIDTH";
    pub const LANE_FAIL: &str = "LANE_FAIL";
    pub const LANE_REVERSAL: &str = "LANE_REVERSAL";
    pub const X12: &str = "X12";
    pub const SPEED_EI: &str = "SPEED_EI";
    pub const SPEED_FAIL_RATE: &str = "SPEED_FAIL_RATE";
    pub const AUTONOMOUS: &str = "AUTONOMOUS";
    pub const USER_CLK_KHZ: &str = "USER_CLK_KHZ";
    pub const CLIENT_TAG: &str = "CLIENT_TAG";
    pub const VENDOR_ID: &str = "VENDOR_ID";
    pub const DEVICE_ID: &str = "DEVICE_ID";
    pub const SUBSYS_VENDOR_ID: &str = "SUBSYS_VENDOR_ID";
    pub const SUBSYS_ID: &str = "SUBSYS_ID";
    pub const CLASS_CODE: &str = "CLASS_CODE";
    pub const REVISION_ID: &str = "REVISION_ID";
    /// `BAR<n>_SIZE` (bytes, 0 = disabled) and `BAR<n>_FLAGS` (bit 0 64-bit, bit 1 prefetchable, bit 2 I/O).
    pub const BAR_SIZE: [&str; 6] = ["BAR0_SIZE", "BAR1_SIZE", "BAR2_SIZE", "BAR3_SIZE", "BAR4_SIZE", "BAR5_SIZE"];
    pub const BAR_FLAGS: [&str; 6] = ["BAR0_FLAGS", "BAR1_FLAGS", "BAR2_FLAGS", "BAR3_FLAGS", "BAR4_FLAGS", "BAR5_FLAGS"];
    pub const MSI_ENABLE: &str = "MSI_ENABLE";
    pub const MSI_MMC: &str = "MSI_MMC";
    pub const MSIX_ENABLE: &str = "MSIX_ENABLE";
    /// Vectors (the capability field is this minus one).
    pub const MSIX_TABLE_SIZE: &str = "MSIX_TABLE_SIZE";
    pub const MSIX_TABLE_BIR: &str = "MSIX_TABLE_BIR";
    pub const MSIX_TABLE_OFFSET: &str = "MSIX_TABLE_OFFSET";
    pub const MSIX_PBA_BIR: &str = "MSIX_PBA_BIR";
    pub const MSIX_PBA_OFFSET: &str = "MSIX_PBA_OFFSET";
    pub const INTX_PIN: &str = "INTX_PIN";
    pub const DSN_ENABLE: &str = "DSN_ENABLE";
    pub const MAX_PAYLOAD_CAP: &str = "MAX_PAYLOAD_CAP";
    pub const EXT_TAG: &str = "EXT_TAG";
}

/// Why a configuration is refused (at elaboration: the foreign instance's construction).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CfgError(pub String);

impl CoreCfg {
    /// Build from a parameter lookup (`Init::param_int`); a missing parameter keeps the default.
    pub fn from_params(p: &dyn Fn(&str) -> Option<i64>) -> Result<CoreCfg, CfgError> {
        let d = CoreCfg::default();
        let g = |n: &str, dv: i64| p(n).unwrap_or(dv);
        let width = match g(param::AXI_WIDTH, 64) {
            64 => Width::W64,
            128 => Width::W128,
            256 => Width::W256,
            512 => Width::W512,
            w => return Err(CfgError(format!("AXI_WIDTH {w} is not 64/128/256/512"))),
        };
        let al = |n: &str| if g(n, 0) != 0 { Alignment::AddressAligned } else { Alignment::DwordAligned };
        let mut bars = [BarCfg::default(); 6];
        for (i, b) in bars.iter_mut().enumerate() {
            let size = g(param::BAR_SIZE[i], if i == 0 { 4096 } else { 0 }) as u64;
            let fl = g(param::BAR_FLAGS[i], 0);
            *b = BarCfg { size, is64: fl & 1 != 0, prefetch: fl & 2 != 0, io: fl & 4 != 0 };
        }
        let c = CoreCfg {
            width,
            cq_align: al(param::CQ_ALIGN_ADDR),
            rq_align: al(param::RQ_ALIGN_ADDR),
            link_width: g(param::LINK_WIDTH, i64::from(d.link_width)) as u32,
            link_gen: g(param::LINK_GEN, i64::from(d.link_gen)) as u32,
            rc_link_gen: g(param::RC_LINK_GEN, 0) as u32,
            allow_downshift: g(param::ALLOW_DOWNSHIFT, 0) != 0,
            negotiate_width: g(param::NEGOTIATE_WIDTH, 0) != 0,
            rc_link_width: g(param::RC_LINK_WIDTH, 0) as u32,
            lane_fail: g(param::LANE_FAIL, 0) as u32,
            lane_reversal: g(param::LANE_REVERSAL, 0) != 0,
            x12: g(param::X12, 0) != 0,
            speed_ei: g(param::SPEED_EI, 0) != 0,
            speed_fail_rate: g(param::SPEED_FAIL_RATE, 0) as u32,
            autonomous: g(param::AUTONOMOUS, 0) != 0,
            user_clk_khz: g(param::USER_CLK_KHZ, d.user_clk_khz as i64) as u64,
            client_tag: g(param::CLIENT_TAG, 0) != 0,
            tag10_req: false,
            cto_ranges: 0,
            vendor_id: g(param::VENDOR_ID, i64::from(d.vendor_id)) as u16,
            device_id: g(param::DEVICE_ID, i64::from(d.device_id)) as u16,
            subsys_vendor_id: g(param::SUBSYS_VENDOR_ID, i64::from(d.subsys_vendor_id)) as u16,
            subsys_id: g(param::SUBSYS_ID, i64::from(d.subsys_id)) as u16,
            class_code: g(param::CLASS_CODE, i64::from(d.class_code)) as u32 & 0xff_ffff,
            revision_id: g(param::REVISION_ID, 0) as u8,
            bars,
            msi_enabled: g(param::MSI_ENABLE, 1) != 0,
            msi_mmc: g(param::MSI_MMC, 0) as u8,
            msix_enabled: g(param::MSIX_ENABLE, 0) != 0,
            msix_table_size: g(param::MSIX_TABLE_SIZE, 1) as u32,
            msix_table_bir: g(param::MSIX_TABLE_BIR, 0) as u8,
            msix_table_off: g(param::MSIX_TABLE_OFFSET, 0) as u32,
            msix_pba_bir: g(param::MSIX_PBA_BIR, 0) as u8,
            msix_pba_off: g(param::MSIX_PBA_OFFSET, 0) as u32,
            intx_pin: g(param::INTX_PIN, 0) as u8,
            dsn_enabled: g(param::DSN_ENABLE, 0) != 0,
            ptm: g("PTM", 0) != 0,
            max_payload_cap: g(param::MAX_PAYLOAD_CAP, i64::from(d.max_payload_cap)) as u8,
            ext_tag: g(param::EXT_TAG, 1) != 0,
            straddle: g(param::STRADDLE, 0) as u8,
            flr_timeout: g(param::FLR_TIMEOUT, DEFAULT_FLR_TIMEOUT as i64) as u64,
            caps: CapMap::from_pcie_offset(g(param::PCIE_CAP_OFFSET, 0x60) as u32)
                .ok_or_else(|| CfgError(format!("PCIE_CAP_OFFSET {:#x} is not 0x60 or 0x70", g(param::PCIE_CAP_OFFSET, 0x60))))?,
            multi: None,
        };
        let mut c = c;
        let vfs = [0, 1, 2, 3].map(|i| g(&param::vf_count(i), 0) as u16);
        let vfs_hi = [4, 5, 6, 7].map(|i| g(&param::vf_count(i), 0) as u16);
        let funcs = g(param::FUNCS, 1) as u8;
        if funcs > 1 || vfs.iter().chain(&vfs_hi).any(|v| *v != 0) {
            let mut vf_bars = [BarCfg::default(); 6];
            for (i, b) in vf_bars.iter_mut().enumerate() {
                let fl = g(&param::vf_bar_flags(i), 0);
                *b = BarCfg { size: g(&param::vf_bar_size(i), 0) as u64, is64: fl & 1 != 0, prefetch: fl & 2 != 0, io: false };
            }
            c.multi = Some(MultiCfg {
                pfs: funcs.max(1),
                vfs,
                vfs_hi,
                vf_device_id: g(param::VF_DEVICE_ID, 0xa03f) as u16,
                vf_bars,
                vf_msix_table_size: g("VF_MSIX_TABLE_SIZE", 32) as u32,
                vf_msix_table_off: g("VF_MSIX_TABLE_OFFSET", 0x4000) as u32,
                vf_msix_pba_off: g("VF_MSIX_PBA_OFFSET", 0x4800) as u32,
            });
        }
        c.validate()?;
        Ok(c)
    }

    pub fn validate(&self) -> Result<(), CfgError> {
        let e = |s: String| Err(CfgError(s));
        let widths: &[u32] = if self.x12 { &[1, 2, 4, 8, 12, 16] } else { &[1, 2, 4, 8, 16] };
        if !widths.contains(&self.link_width) {
            return e(format!("LINK_WIDTH {} is not 1/2/4/8/16 (12 with X12)", self.link_width));
        }
        if !(1..=8).contains(&self.link_gen) {
            return e(format!("LINK_GEN {} is not 1..8", self.link_gen));
        }
        if self.rc_link_gen > 8 {
            return e(format!("RC_LINK_GEN {} is not 0..8", self.rc_link_gen));
        }
        if self.rc_link_width != 0 && !widths.contains(&self.rc_link_width) {
            return e(format!("RC_LINK_WIDTH {} is not 0/1/2/4/8/16 (12 with X12)", self.rc_link_width));
        }
        if (self.lane_reversal || self.x12) && !self.negotiate_width {
            return e("LANE_REVERSAL and X12 need NEGOTIATE_WIDTH".into());
        }
        if self.x12 && (self.link_gen >= 6 || self.rc_gen() >= 6) {
            // (a flit does not divide into 12 lanes, and the two ends decide the width before they know the rate)
            return e("X12 is for links below Gen6 (LINK_GEN and RC_LINK_GEN under 6)".into());
        }
        if self.speed_fail_rate != 0 && !(self.speed_ei && (1..=8).contains(&self.speed_fail_rate)) {
            return e(format!("SPEED_FAIL_RATE {} needs SPEED_EI and a generation 1..8", self.speed_fail_rate));
        }
        if self.caps != CapMap::LEGACY && self.multi.is_some() {
            return e("PCIE_CAP_OFFSET 0x70 (the PG213 capability layout) is not modelled for a multi-function core (its virtual functions' configuration spaces use the default layout)".into());
        }
        if !self.negotiate_width && (self.rc_link_width != 0 || self.lane_fail != 0) {
            return e("RC_LINK_WIDTH and LANE_FAIL need NEGOTIATE_WIDTH".into());
        }
        if self.lane_fail & 1 != 0 || self.lane_fail >> 16 != 0 {
            return e(format!("LANE_FAIL {:#x}: lane 0 cannot fail and only lanes 1..15 exist", self.lane_fail));
        }
        if self.user_clk_khz == 0 {
            return e("USER_CLK_KHZ is 0".into());
        }
        let st = self.straddle;
        let w512 = self.width == Width::W512;
        if st & !31 != 0 {
            return e(format!("STRADDLE {st:#x}: unknown bits"));
        }
        if st & (STRADDLE_CQ | STRADDLE_CC | STRADDLE_RQ) != 0 && !w512 {
            return e("CQ/CC/RQ straddle exists at 512 bits only".into());
        }
        if st & (STRADDLE_RC | STRADDLE_RC4) != 0 && !(w512 || self.width == Width::W256) {
            return e("RC straddle exists at 256 and 512 bits only".into());
        }
        if st & (STRADDLE_CQ | STRADDLE_CC) != 0 && self.cq_align == Alignment::AddressAligned {
            return e("CQ/CC straddle needs Dword-aligned CQ/CC payloads (PG213 3.4)".into());
        }
        if st & (STRADDLE_RQ | STRADDLE_RC | STRADDLE_RC4) != 0 && self.rq_align == Alignment::AddressAligned {
            return e("RQ/RC straddle needs Dword-aligned RQ/RC payloads (PG213 3.4)".into());
        }
        if st & STRADDLE_RC4 != 0 && !w512 {
            return e("RC 4-TLP straddle exists at 512 bits only".into());
        }
        if (st & (STRADDLE_CQ | STRADDLE_CC) != 0 && self.cq_align == Alignment::AddressAligned)
            || (st & (STRADDLE_RQ | STRADDLE_RC | STRADDLE_RC4) != 0 && self.rq_align == Alignment::AddressAligned)
        {
            return e("straddle works only with DWORD-aligned payloads".into());
        }
        if self.msi_mmc > 5 {
            return e(format!("MSI_MMC {} above 5 (32 vectors)", self.msi_mmc));
        }
        if self.intx_pin > 4 {
            return e(format!("INTX_PIN {} above 4 (INTD)", self.intx_pin));
        }
        if self.msix_enabled {
            let n = self.msix_table_size;
            if !(1..=2048).contains(&n) {
                return e(format!("MSIX_TABLE_SIZE {n} is not 1..=2048"));
            }
            for (what, bir, off, len) in [
                ("table", self.msix_table_bir, self.msix_table_off, 16 * u64::from(n)),
                ("PBA", self.msix_pba_bir, self.msix_pba_off, 8 * u64::from(n.div_ceil(64))),
            ] {
                let b = self.bars.get(usize::from(bir)).copied().unwrap_or_default();
                if b.size == 0 || b.io || off % 8 != 0 || u64::from(off) + len > b.size {
                    return e(format!(
                        "MSI-X {what}: BAR{bir} offset {off:#x} length {len:#x} is not 8-byte aligned inside a memory BAR"
                    ));
                }
            }
        }
        if self.max_payload_cap > 3 {
            return e(format!("MAX_PAYLOAD_CAP {} above 3 (1024 bytes)", self.max_payload_cap));
        }
        let mut i = 0;
        while i < 6 {
            let b = self.bars[i];
            if b.size != 0 {
                if !b.size.is_power_of_two() || b.size < if b.io { 4 } else { 16 } {
                    return e(format!("BAR{i} size {} is not a power of two >= 16 (4 for I/O)", b.size));
                }
                if b.is64 && (i == 5 || b.io) {
                    return e(format!("BAR{i}: a 64-bit BAR must be a memory BAR below BAR5"));
                }
                if b.is64 && self.bars[i + 1].size != 0 {
                    return e(format!("BAR{}: the upper half of 64-bit BAR{i} must be disabled", i + 1));
                }
                if !b.is64 && b.size > (1 << 31) {
                    return e(format!("BAR{i}: a 32-bit BAR cannot be {} bytes", b.size));
                }
            }
            i += if b.is64 { 2 } else { 1 };
        }
        if let Some(m) = &self.multi {
            if !(1..=8).contains(&m.pfs) {
                return e(format!("FUNCS {} is not 1..8 physical functions", m.pfs));
            }
            // 8 PFs and 2048 VFs per SR-IOV endpoint (R-tile guide 683501, 3.2.1; the P-tile's 2K VFs): function offsets are 16 bits, the VFs
            // beyond function 255 are on further bus numbers (PCIe Base 6.0 9.2.1.2, Table 9-1) and need ARI Capable Hierarchy in PF0
            if m.total_vfs() > MAX_VFS {
                return e(format!("{} VFs: at most {MAX_VFS} are modelled", m.total_vfs()));
            }
            for pf in m.pfs as usize..8 {
                if m.vf_count(pf) != 0 {
                    return e(format!("VF_COUNT_{pf} of a PF that does not exist"));
                }
            }
            for (i, b) in m.vf_bars.iter().enumerate() {
                if b.size != 0 && !b.size.is_power_of_two() {
                    return e(format!("VF BAR{i} size {} is not a power of two", b.size));
                }
            }
        }
        Ok(())
    }

    /// TL3: engine symbol clocks per `user_clk` at the configured (maximum) speed, as the fraction `num / den`
    /// ([`symbol_ratio_at`]).
    pub fn symbol_ratio(&self) -> (u128, u128) {
        symbol_ratio_at(self.link_gen, self.user_clk_khz)
    }

    /// The speed the root complex end trains up to.
    pub fn rc_gen(&self) -> u32 {
        if self.rc_link_gen == 0 { self.link_gen } else { self.rc_link_gen }
    }

    /// The speed the link settles at: the lower of the two ends' capabilities.
    pub fn negotiated_gen(&self) -> u32 {
        self.link_gen.min(self.rc_gen())
    }

    /// The AXI configuration of interface `i` (alignment pair, straddle).
    pub fn axi(&self, i: pcie4_axis::Interface) -> pcie4_axis::AxiConfig {
        use pcie4_axis::Interface as I;
        let (al, bit) = match i {
            I::Cq => (self.cq_align, STRADDLE_CQ),
            I::Cc => (self.cq_align, STRADDLE_CC),
            I::Rq => (self.rq_align, STRADDLE_RQ),
            I::Rc => (self.rq_align, STRADDLE_RC | STRADDLE_RC4),
        };
        let mut a = pcie4_axis::AxiConfig::new(self.width, al);
        a.straddle = self.straddle & bit != 0;
        if i == I::Rc && self.straddle & STRADDLE_RC4 != 0 {
            a.straddle_tlps = 4;
        }
        a
    }

    /// The lane count the link settles at. Without `negotiate_width` the configured `link_width`; with it the widest valid width
    /// (16, 8, 4, 2, 1) of the lowest contiguous lanes that exist at both ends and have not failed
    /// (`pcievhost::link_opts::negotiated_width`, the rule the engine's Configuration applies).
    pub fn negotiated_width(&self) -> u32 {
        if !self.negotiate_width {
            return self.link_width;
        }
        let w = if self.rc_link_width == 0 { self.link_width } else { self.link_width.min(self.rc_link_width) };
        let ok = (((1u32 << w) - 1) & 0xffff) & !self.lane_fail;
        pcievhost::link_opts::negotiated_width_x12(ok, w as i32, self.x12) as u32
    }

    /// The root complex's lane count.
    pub fn rc_width(&self) -> u32 {
        if self.rc_link_width == 0 { self.link_width } else { self.rc_link_width }
    }

    /// `cfg_negotiated_width` encoding.
    pub fn width_code(&self) -> u64 {
        width_code_of(self.negotiated_width())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_matches_link_throughput() {
        // Gen3 x16 at 250 MHz: 16 lanes x 984.6 MB/s = 64 bytes per user_clk x ~0.985: 3.94 symbol clocks per user_clk
        let c = CoreCfg { link_gen: 3, link_width: 16, user_clk_khz: 250_000, ..Default::default() };
        let (n, d) = c.symbol_ratio();
        assert_eq!((n * 1000 / d), 3938);
        // Gen1 at 62.5 MHz: exactly 4
        let c = CoreCfg { link_gen: 1, user_clk_khz: 62_500, ..Default::default() };
        let (n, d) = c.symbol_ratio();
        assert_eq!(n % d, 0);
        assert_eq!(n / d, 4);
    }

    #[test]
    fn symbol_clocks_per_user_clk_follow_the_encoding() {
        // symbol clocks per user_clk x 1000 at 250 MHz: GT/s x enc / 8 / 0.25 GHz
        let at = |g: u32| {
            let (n, d) = symbol_ratio_at(g, 250_000);
            n * 1000 / d
        };
        assert_eq!(at(1), 1000, "2.5 GT/s 8b/10b: 250 Msymbols/s per lane = 1 per user_clk");
        assert_eq!(at(2), 2000, "5 GT/s 8b/10b");
        assert_eq!(at(3), 3938, "8 GT/s 128b/130b: 8 x 128/130 / 8 / 0.25");
        assert_eq!(at(4), 7876, "16 GT/s 128b/130b");
        assert_eq!(at(5), 15753, "32 GT/s 128b/130b");
        assert_eq!(at(6), 32000, "64 GT/s flit: every flit byte is a symbol");
        assert_eq!(at(7), 64000, "128 GT/s flit");
        assert_eq!(at(8), 128000, "256 GT/s flit");
        // exact fractions: 128/130 = 64/65
        let (n, d) = symbol_ratio_at(3, 250_000);
        assert_eq!((n * 65 * 4) % (d * 64 * 4), 0);
        assert_eq!(CoreCfg { link_gen: 4, rc_link_gen: 3, ..Default::default() }.negotiated_gen(), 3);
        assert_eq!(CoreCfg { link_gen: 2, rc_link_gen: 0, ..Default::default() }.negotiated_gen(), 2);
        assert!(CoreCfg { link_gen: 9, ..Default::default() }.validate().is_err());
        assert!(CoreCfg { link_gen: 7, rc_link_gen: 9, ..Default::default() }.validate().is_err());
    }

    #[test]
    fn msix_table_must_fit_a_memory_bar() {
        let p = |off: i64, size: i64, bar0: i64| {
            move |n: &str| match n {
                param::MSIX_ENABLE => Some(1),
                param::MSIX_TABLE_SIZE => Some(size),
                param::MSIX_TABLE_OFFSET => Some(off),
                param::MSIX_PBA_OFFSET => Some(0),
                "BAR0_SIZE" => Some(bar0),
                _ => None,
            }
        };
        let ok = CoreCfg::from_params(&p(0xe000, 16, 0x10000)).unwrap();
        assert!(ok.msix_enabled && ok.msix_table_size == 16 && ok.msix_table_off == 0xe000);
        // 16 entries of 16 bytes from 0xff80 end at 0x10080: outside a 64 KB BAR
        assert!(CoreCfg::from_params(&p(0xff80, 16, 0x10000)).unwrap_err().0.contains("MSI-X table"));
        assert!(CoreCfg::from_params(&p(0xe004, 16, 0x10000)).unwrap_err().0.contains("8-byte"));
        assert!(CoreCfg::from_params(&p(0, 4096, 0x10000)).unwrap_err().0.contains("MSIX_TABLE_SIZE"));
    }

    #[test]
    fn straddle_needs_512_or_rc256() {
        let r = CoreCfg::from_params(&|n| if n == param::STRADDLE { Some(1) } else { None });
        assert!(r.unwrap_err().0.contains("512"));
        let ok = CoreCfg::from_params(&|n| match n {
            param::STRADDLE => Some(31),
            param::AXI_WIDTH => Some(512),
            _ => None,
        });
        assert_eq!(ok.unwrap().axi(pcie4_axis::Interface::Rc).straddle_tlps, 4);
        assert!(CoreCfg::from_params(&|_| None).is_ok());
    }

    #[test]
    fn straddle_needs_dword_aligned_payloads() {
        let p = |st: i64, cq: i64, rq: i64| {
            move |n: &str| match n {
                param::STRADDLE => Some(st),
                param::AXI_WIDTH => Some(512),
                param::CQ_ALIGN_ADDR => Some(cq),
                param::RQ_ALIGN_ADDR => Some(rq),
                _ => None,
            }
        };
        // PG213 3.4: straddle works only in Dword-aligned mode, per pair
        assert!(CoreCfg::from_params(&p(1, 1, 0)).unwrap_err().0.contains("CQ/CC straddle"));
        assert!(CoreCfg::from_params(&p(2, 1, 0)).unwrap_err().0.contains("CQ/CC straddle"));
        assert!(CoreCfg::from_params(&p(4, 0, 1)).unwrap_err().0.contains("RQ/RC straddle"));
        assert!(CoreCfg::from_params(&p(8, 0, 1)).unwrap_err().0.contains("RQ/RC straddle"));
        // the other pair may be address-aligned, and address-aligned 512 without straddle is fine
        assert!(CoreCfg::from_params(&p(1, 0, 1)).is_ok());
        assert!(CoreCfg::from_params(&p(4, 1, 0)).is_ok());
        assert!(CoreCfg::from_params(&p(0, 1, 1)).is_ok());
    }
}
