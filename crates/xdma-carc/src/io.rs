// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The user side of the xdma subsystem as plain values, one `UserIn` sampled and one `UserOut` driven per `axi_aclk` edge
//! (no simulator dependency; `lib.rs` maps them to ports). Data is carried as bytes, lane 0 first (the AXI data bus is
//! little endian: byte 0 is `tdata[7:0]`).

/// One AXI4 write-address beat of the DMA's memory-mapped master.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aw {
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub id: u8,
}

/// One AXI4 write-data beat; `strb` bit k = byte k.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct W {
    pub data: Vec<u8>,
    pub strb: u64,
    pub last: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ar {
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub id: u8,
}

/// What the user's AXI4 slave drives into the DMA's memory-mapped master (m_axi_* inputs).
#[derive(Clone, Debug, Default)]
pub struct MmIn {
    pub aw_ready: bool,
    pub w_ready: bool,
    pub b_valid: bool,
    pub b_resp: u8,
    pub b_id: u8,
    pub ar_ready: bool,
    pub r_valid: bool,
    pub r_data: Vec<u8>,
    pub r_resp: u8,
    pub r_last: bool,
    pub r_id: u8,
}

/// What the DMA's memory-mapped master drives (m_axi_* outputs).
#[derive(Clone, Debug, Default)]
pub struct MmOut {
    pub aw: Option<Aw>,
    pub w: Option<W>,
    pub b_ready: bool,
    pub ar: Option<Ar>,
    pub r_ready: bool,
}

/// AXI4-Lite master inputs (m_axil_*): the user's slave.
#[derive(Clone, Debug, Default)]
pub struct LiteMIn {
    pub aw_ready: bool,
    pub w_ready: bool,
    pub b_valid: bool,
    pub b_resp: u8,
    pub ar_ready: bool,
    pub r_valid: bool,
    pub r_data: u32,
    pub r_resp: u8,
}

#[derive(Clone, Debug, Default)]
pub struct LiteMOut {
    pub aw: Option<u32>,
    pub w: Option<(u32, u8)>,
    pub b_ready: bool,
    pub ar: Option<u32>,
    pub r_ready: bool,
}

/// AXI4-Lite slave inputs (s_axil_*): the user's master reaching the DMA's register space.
#[derive(Clone, Debug, Default)]
pub struct LiteSIn {
    pub aw_valid: bool,
    pub aw_addr: u32,
    pub w_valid: bool,
    pub w_data: u32,
    pub w_strb: u8,
    pub b_ready: bool,
    pub ar_valid: bool,
    pub ar_addr: u32,
    pub r_ready: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LiteSOut {
    pub aw_ready: bool,
    pub w_ready: bool,
    pub b_valid: bool,
    pub b_resp: u8,
    pub ar_ready: bool,
    pub r_valid: bool,
    pub r_data: u32,
    pub r_resp: u8,
}

/// What the user's AXI4 master drives into the bridge's AXI4 slave port (`s_axib_*`, AXI Bridge mode).
#[derive(Clone, Debug, Default)]
pub struct AxiSIn {
    pub aw_valid: bool,
    pub aw_id: u8,
    pub aw_addr: u64,
    pub aw_len: u8,
    pub aw_size: u8,
    pub aw_burst: u8,
    pub w_valid: bool,
    pub w_data: Vec<u8>,
    pub w_strb: u64,
    pub w_last: bool,
    pub b_ready: bool,
    pub ar_valid: bool,
    pub ar_id: u8,
    pub ar_addr: u64,
    pub ar_len: u8,
    pub ar_size: u8,
    pub ar_burst: u8,
    pub r_ready: bool,
}

/// What the bridge's AXI4 slave port drives back.
#[derive(Clone, Debug, Default)]
pub struct AxiSOut {
    pub aw_ready: bool,
    pub w_ready: bool,
    pub b_valid: bool,
    pub b_id: u8,
    pub b_resp: u8,
    pub ar_ready: bool,
    pub r_valid: bool,
    pub r_id: u8,
    pub r_data: Vec<u8>,
    pub r_resp: u8,
    pub r_last: bool,
}

/// One AXI4-Stream beat; `keep` bit k = byte k.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StBeat {
    pub data: Vec<u8>,
    pub keep: u64,
    pub last: bool,
}

/// One descriptor offered on a descriptor-bypass port (`h2c_dsc_byp_*` / `c2h_dsc_byp_*`, PG195 tables 35 / 36): `ctl[0]` Stop,
/// `ctl[1]` Completed, `ctl[4]` EOP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BypDesc {
    pub src: u64,
    pub dst: u64,
    pub len: u32,
    pub ctl: u16,
}

/// The configuration management interface (`cfg_mgmt_*`, PG195 Table 34): one access at a time, `read` / `write` held until
/// `cfg_mgmt_read_write_done`.
#[derive(Clone, Copy, Debug, Default)]
pub struct MgmtIn {
    /// 19 bits: [9:0] DW address of the configuration register, [17:10] function number, [18] debug access ([I]: PG213's layout).
    pub addr: u32,
    pub read: bool,
    pub write: bool,
    pub wdata: u32,
    pub be: u8,
}

/// Everything the user logic drives into the subsystem.
#[derive(Clone, Debug, Default)]
pub struct UserIn {
    /// `sys_rst_n` (the shell converts nothing: high = out of reset).
    pub sys_reset_n: bool,
    pub mm: MmIn,
    pub bypass: MmIn,
    pub lite_m: LiteMIn,
    pub lite_s: LiteSIn,
    /// `usr_irq_req` bits.
    pub usr_irq_req: u32,
    /// AXI-ST: the user's tready on `m_axis_h2c` (one H2C stream per channel) and the C2H stream beats the user offers.
    pub h2c_ready: Vec<bool>,
    pub c2h: Vec<Option<StBeat>>,
    /// Descriptor-bypass loads (`*_dsc_byp_load` high with its descriptor) per channel; empty or `None` = not loading.
    pub h2c_byp: Vec<Option<BypDesc>>,
    pub c2h_byp: Vec<Option<BypDesc>>,
    /// AXI Bridge mode: the user's AXI4 master on `s_axib_*`.
    pub axi_s: AxiSIn,
    pub mgmt: MgmtIn,
    /// AXI Bridge for PCIe Gen3: `intx_msi_request`, `msi_vector_num`, and the external MSI-X interface (`cfg_interrupt_msix_*`).
    pub intx_msi_req: bool,
    pub msi_vector: u8,
    pub msix_int: bool,
    pub msix_addr: u64,
    pub msix_data: u32,
}

#[derive(Clone, Debug, Default)]
pub struct UserOut {
    pub lnk_up: bool,
    pub aresetn: bool,
    pub mm: MmOut,
    pub bypass: MmOut,
    pub lite_m: LiteMOut,
    pub lite_s: LiteSOut,
    pub usr_irq_ack: u32,
    pub msi_enable: bool,
    pub msix_enable: bool,
    pub msi_vector_width: u8,
    pub h2c: Vec<Option<StBeat>>,
    pub c2h_ready: Vec<bool>,
    /// h2c_sts / c2h_sts (one byte per channel): bit 0 = engine busy ... (PG195 "Status Ports").
    pub h2c_sts: Vec<u8>,
    pub c2h_sts: Vec<u8>,
    /// `h2c_dsc_byp_ready` / `c2h_dsc_byp_ready` per channel.
    pub h2c_byp_ready: Vec<bool>,
    pub c2h_byp_ready: Vec<bool>,
    /// AXI Bridge mode: the AXI4 slave port `s_axib_*` and `interrupt_out`.
    pub axi_s: AxiSOut,
    pub interrupt_out: bool,
    /// AXI Bridge for PCIe Gen3: `intx_msi_grant`, `cfg_interrupt_msix_sent` / `_fail` / `_mask`.
    pub intx_msi_grant: bool,
    pub msix_sent: bool,
    pub msix_fail: bool,
    pub msix_mask: bool,
    /// `axi_ctl_aresetn` (Gen3 core): deasserts two `axi_aclk` cycles after `sys_rst_n` (A3-RST-1).
    pub ctl_aresetn: bool,
    pub mgmt_rdata: u32,
    pub mgmt_done: bool,
    /// Lines to print and the run's end (host program ended) / failure.
    pub log: Vec<String>,
    pub done: Option<bool>,
    pub fatal: Option<String>,
}
