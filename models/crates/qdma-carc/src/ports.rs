// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The user side of the qdma shell as plain values: one `UserIn` sampled and one `UserOut` driven per `axi_aclk` edge (no simulator
//! dependency; `lib.rs` maps them to the Vivado port names). Data is bytes, lane 0 first.

use crate::axi::{LiteMIn, LiteMOut, MmIn, MmOut};
use crate::env::*;

/// A beat of `s_axis_c2h_*` with its sideband (`ctrl_*` are meaningful on the first beat of a packet).
#[derive(Clone, Debug, Default)]
pub struct C2hBeat {
    pub data: Vec<u8>,
    pub last: bool,
    /// `mty`: unused bytes at the end of the last beat.
    pub mty: u8,
    pub len: u16,
    pub qid: u16,
    pub has_cmpt: bool,
    pub marker: bool,
    pub port_id: u8,
}

/// A beat of `m_axis_h2c_*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct H2cBeat {
    pub data: Vec<u8>,
    pub last: bool,
    pub mty: u8,
    pub qid: u16,
    pub port_id: u8,
    pub err: bool,
    pub mdata: u32,
    pub zero_byte: bool,
}

/// `h2c_byp_in_*` / `c2h_byp_in_*` presented by the user (valid).
#[derive(Clone, Debug, Default)]
pub struct BypIn {
    pub h2c_mm: Option<BypInMm>,
    pub c2h_mm: Option<BypInMm>,
    pub h2c_st: Option<BypInSt>,
    pub c2h_st: Option<BypInC2hSt>,
}

#[derive(Clone, Debug, Default)]
pub struct UserIn {
    pub sys_reset_n: bool,
    pub mm: MmIn,
    pub lite_m: LiteMIn,
    /// `usr_irq_in_vld` with `vec` and `fnc`.
    pub usr_irq: Option<(u16, u16)>,
    pub h2c_tready: bool,
    pub c2h: Option<C2hBeat>,
    pub cmpt: Option<CmptBeat>,
    pub tm_rdy: bool,
    pub qsts_rdy: bool,
    /// `dsc_crdt_in_*`: (c2h = dir, qid, credits, fence).
    pub crdt: Option<(bool, u16, u16, bool)>,
    pub byp: BypIn,
    /// `h2c_byp_out_rdy`, `c2h_byp_out_rdy`.
    pub byp_out_rdy: [bool; 2],
    /// `usr_flr_done_vld` with `usr_flr_done_fnc`.
    pub flr_done: Option<u16>,
}

#[derive(Clone, Debug, Default)]
pub struct UserOut {
    pub lnk_up: bool,
    pub aresetn: bool,
    pub mm: MmOut,
    pub lite_m: LiteMOut,
    pub usr_irq_ack: bool,
    pub usr_irq_fail: bool,
    pub h2c: Option<H2cBeat>,
    pub c2h_ready: bool,
    pub cmpt_ready: bool,
    pub tm: Option<TmDscSts>,
    pub qsts: Option<Qsts>,
    pub crdt_rdy: bool,
    pub c2h_status: Option<C2hStatus>,
    pub c2h_wr_cmp: bool,
    /// `h2c_byp_in_mm_rdy`, `c2h_byp_in_mm_rdy`, `h2c_byp_in_st_rdy`, `c2h_byp_in_st_csh_rdy`.
    pub byp_in_rdy: [bool; 4],
    /// `h2c_byp_out_*` (index 0) and `c2h_byp_out_*` (index 1).
    pub byp_out: [Option<BypOut>; 2],
    pub flr_set: Option<u16>,
    pub msi_enable: bool,
    pub msix_enable: bool,
    /// Lines to print and the run's end (host program ended) / failure.
    pub log: Vec<String>,
    pub done: Option<bool>,
    pub fatal: Option<String>,
}
