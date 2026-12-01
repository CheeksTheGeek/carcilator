// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! What the device sees outside itself, as plain values: the host (PCIe memory, MSI-X delivery), the user logic (AXI MM
//! slave, H2C stream sink, bypass / credit / TM interfaces) and the events it reports back.

/// Host memory and interrupt delivery as seen by the DMA engines, one call per DMA request issued with the function's requester ID.
pub trait Host {
    /// Read `buf.len()` bytes at `addr`; `false` = the completion carried an error (UR / CA / poisoned).
    fn read(&mut self, func: u16, addr: u64, buf: &mut [u8]) -> bool;
    /// Write; `false` = the request could not be sent (e.g. bus mastering off).
    fn write(&mut self, func: u16, addr: u64, data: &[u8]) -> bool;
    /// A MSI-X message (`addr`, `data` from the function's MSI-X table entry).
    fn msix(&mut self, func: u16, addr: u64, data: u32);
    /// Legacy INTA wire of a PF (level).
    fn intx(&mut self, _func: u16, _level: bool) {}
}

/// The user logic's AXI4 memory-mapped slave and AXI4-Stream sink (the `m_axi_*` / `m_axis_h2c_*` ports).
pub trait User {
    /// AXI read of `buf.len()` bytes at `addr`; returns `rresp` (0 OKAY).
    fn axi_read(&mut self, addr: u64, buf: &mut [u8]) -> u8;
    /// AXI write; returns `bresp`.
    fn axi_write(&mut self, addr: u64, data: &[u8]) -> u8;
    /// One H2C stream packet (`m_axis_h2c_*`, all beats of one packet).
    fn h2c_packet(&mut self, p: H2cPacket);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct H2cPacket {
    pub qid: u16,
    pub port_id: u8,
    pub data: Vec<u8>,
    /// `tuser_mdata`: the low 32 bits of the descriptor.
    pub mdata: u32,
    pub err: bool,
    pub zero_byte: bool,
}

/// `tm_dsc_sts_*` (Table 78): one cycle per event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TmDscSts {
    pub qid: u16,
    pub c2h: bool,
    pub mm: bool,
    pub byp: bool,
    pub avl: u16,
    pub qinv: bool,
    pub qen: bool,
    pub irq_arm: bool,
    pub error: bool,
    pub pidx: u16,
    pub port_id: u8,
}

/// `qsts_out_*` (Tables 81-83).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Qsts {
    /// 0 CMPT marker, 1 H2C-ST marker, 2 C2H-MM marker, 3 H2C-MM marker.
    pub op: u8,
    pub data: u64,
    pub port_id: u8,
    pub qid: u16,
}

/// `axis_c2h_status_*` (Table 66): one per C2H stream packet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct C2hStatus {
    pub qid: u16,
    pub drop: bool,
    pub cmp: bool,
    pub error: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Tm(TmDscSts),
    Qsts(Qsts),
    C2h(C2hStatus),
    /// `axis_c2h_dmawr_cmp`: the last payload write of a packet completed.
    C2hWrCmp,
    /// `usr_irq_out_ack` for (function, vector).
    UsrIrqAck { func: u16, vec: u16 },
    /// `usr_irq_out_fail`.
    UsrIrqFail { func: u16, vec: u16 },
    /// `usr_flr_set` + `usr_flr_fnc`: the user logic resets what belongs to the function and answers with `usr_flr_done_*`.
    FlrSet { func: u16 },
}

/// A descriptor on the bypass-out interface (`h2c_byp_out_*` / `c2h_byp_out_*`, Tables 75-76).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BypOut {
    pub c2h: bool,
    pub mm: bool,
    /// The descriptor bytes (8 / 16 / 32 / 64).
    pub dsc: Vec<u8>,
    pub qid: u16,
    pub func: u16,
    /// [I] the ring index after this descriptor (echoed back as the CIDX of the status update).
    pub cidx: u16,
    pub port_id: u8,
    pub pfch_tag: u8,
    pub error: bool,
    /// `*_byp_out_dsc_sz` = 3: this beat is one half of a 64-byte descriptor (PG302 Tables 75-76: two valid / ready cycles, the least
    /// significant 32 bytes first, "CIDX and other queue information is valid only on the second beat"). `first_half` marks the first.
    pub sz64: bool,
    pub first_half: bool,
}

impl BypOut {
    /// The bus beats of this descriptor: one, or for a 64-byte descriptor two valid / ready cycles, the least significant 32 bytes first
    /// (PG302 Tables 75-76: "CIDX and other queue information is valid only on the second beat"; the first beat carries zeros there, [I]).
    pub fn beats(self) -> Vec<BypOut> {
        if self.dsc.len() != 64 {
            return vec![self];
        }
        let first = BypOut { dsc: self.dsc[..32].to_vec(), qid: 0, func: 0, cidx: 0, port_id: 0, pfch_tag: 0, error: false, sz64: true, first_half: true, ..self.clone() };
        let second = BypOut { dsc: self.dsc[32..].to_vec(), sz64: true, ..self };
        vec![first, second]
    }
}

/// Memory-mapped bypass-in (`h2c_byp_in_mm_*` / `c2h_byp_in_mm_*`, Tables 72, 74).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BypInMm {
    pub radr: u64,
    pub wadr: u64,
    pub len: u32,
    pub sdi: bool,
    pub mrkr_req: bool,
    pub no_dma: bool,
    pub error: bool,
    pub qid: u16,
    pub func: u16,
    pub cidx: u16,
    pub port_id: u8,
}

/// H2C stream bypass-in (Table 71).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BypInSt {
    pub addr: u64,
    pub len: u32,
    pub sop: bool,
    pub eop: bool,
    pub sdi: bool,
    pub mrkr_req: bool,
    pub no_dma: bool,
    pub error: bool,
    pub qid: u16,
    pub func: u16,
    pub cidx: u16,
    pub port_id: u8,
}

/// C2H stream bypass-in (`c2h_byp_in_st_csh_*`, Table 73).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BypInC2hSt {
    pub addr: u64,
    pub qid: u16,
    pub func: u16,
    pub port_id: u8,
    pub pfch_tag: u8,
    pub error: bool,
}

/// One C2H stream packet (`s_axis_c2h_*` with its `ctrl_*`).
#[derive(Clone, Debug, Default)]
pub struct C2hPacket {
    pub qid: u16,
    pub data: Vec<u8>,
    pub has_cmpt: bool,
    pub marker: bool,
    pub port_id: u8,
}

/// One C2H completion beat (`s_axis_c2h_cmpt_*`, Table 65).
#[derive(Clone, Debug, Default)]
pub struct CmptBeat {
    /// Up to 64 bytes; only the first `size` bytes are written to the ring.
    pub data: Vec<u8>,
    /// 0 8 B, 1 16 B, 2 32 B, 3 64 B.
    pub size: u8,
    pub qid: u16,
    pub marker: bool,
    pub user_trig: bool,
    /// 0 NO_PLD_NO_WAIT, 1 NO_PLD_BUT_WAIT, 3 HAS_PLD.
    pub cmpt_type: u8,
    pub wait_pld_pkt_id: u16,
    pub port_id: u8,
    /// 7 = do not stamp.
    pub col_idx: u8,
    pub err_idx: u8,
    pub no_wrb_marker: bool,
}
