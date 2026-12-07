// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue of the AXI Bridge for PCI Express Gen3 (PG194 v3.0, 2025-11-20). Every rule has an ID (`A3-<group>-<n>`), the
//! clause or table it comes from, the guide revision that introduced or last changed it (the guide's own Revision History) and the
//! limit it checks ("defined here" where the guide gives none). docs/ref/axipcie3/rules.md is generated from this table
//! (`cargo run -p axipcie3 --example rules_md`).

/// How a rule is observed: at the IP's pins by [`crate::chk::Monitor`], in the bridge's behaviour model, or as a static configuration check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pin,
    Model,
    Config,
}

pub struct Info {
    pub id: &'static str,
    pub clause: &'static str,
    pub text: &'static str,
    /// History: the earliest guide revision there is evidence for (v2.1, 2016-06-08, the first entry of PG194's Revision History) and the
    /// revisions whose Revision History entry names the clause. A rule dated only v2.1 was not named by any later entry.
    pub history: &'static str,
    pub kind: Kind,
    /// The numeric limit the rule checks, or "none" (a pure ordering / value rule).
    pub limit: &'static str,
}

macro_rules! rules {
    ($($v:ident, $id:literal, $kind:ident, $since:literal, $clause:literal, $limit:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($v),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$v),*];
            pub fn info(self) -> Info {
                match self { $(Rule::$v => Info { id: $id, clause: $clause, text: $text, history: $since, kind: Kind::$kind, limit: $limit }),* }
            }
        }
    };
}

rules! {
    // ---- registers (Chapter 3 "Memory Map")
    RegInfo, "A3-REG-1", Model, "v2.1 (2016-06-08); updated 2025-11-20", "Table 14 (Bridge Info, 0x130)", "bits 0 / 1 / 3 only", "Bridge Info is read-only: bit 0 Gen2 capable, bit 1 Root Port, bit 3 Gen3 capable, every other bit 0";
    RegStatus, "A3-REG-2", Model, "v2.1 (2016-06-08); attribute table added 2018-12-05", "Table 15 (Bridge Status and Control, 0x134)", "bit 8 only", "only Global Disable (bit 8) is writable; the other bits read 0";
    RegDecode, "A3-REG-3", Model, "v2.1 (2016-06-08); bits 2 and 28 reserved 2016-10-05; table updated 2022-11-16", "Table 16 (Interrupt Decode, 0x138)", "reserved bits 1, 2, 4, 12-15, 18, 19, 22, 28-31", "defined bits are write-1-to-clear, reserved bits read 0 and ignore writes";
    RegMask, "A3-REG-4", Model, "v2.1 (2016-06-08); bits 2 and 28 reserved 2016-10-05; table updated 2022-11-16", "Table 17 (Interrupt Mask, 0x13C)", "Endpoint-writable bits 0, 3, 20, 21, 23-27", "mask resets to 0; Root-Port-only and reserved bits are not writable on an Endpoint";
    RegBus, "A3-REG-5", Model, "v2.1 (2016-06-08)", "Table 18 (Bus Location, 0x140)", "none", "function number 0, device and bus number as set by the Root Port, port number reads 0 and is not writable on an Endpoint";
    RegPhy, "A3-REG-6", Model, "v2.1 (2016-06-08); bit 13 added 2016-10-05", "Table 19 (PHY Status/Control, 0x144)", "bits 0-2, 8:3, 11-13", "link rate / width / LTSSM / link-up fields follow the link; bit 13 is link width x16";
    RegReserved, "A3-REG-7", Model, "v2.1 (2016-06-08)", "Table 13 and \"PCIe Configuration Space Header\"", "none", "reserved or undefined addresses read 0 and writes have no effect; the configuration header is read-only on an Endpoint";
    RegVsec, "A3-REG-8", Model, "v2.1 (2016-06-08)", "Tables 33, 34 (VSEC, 0x200 / 0x204)", "ID 0x000B, version 1, length 0x038", "VSEC capability and header registers read their hard-wired values";
    RegXlat, "A3-REG-9", Model, "v2.1 (2016-06-08)", "Tables 35, 36 (0x208-0x234)", "6 windows", "AXIBAR2PCIEBAR_nU at 0x208 + 8n and _nL at 0x20C + 8n are read/write and reset to the configured translation";
    RegCfgCtl, "A3-REG-10", Model, "v2.1 (2016-06-08)", "Table 32 (Configuration Control, 0x168)", "1 axi_aclk cycle", "bits 0 and 1 assert for one clock cycle and reset to 0 in the next";
    IntOut, "A3-INT-1", Pin, "v2.1 (2016-06-08); detail added 2018-04-04", "Table 3 (interrupt_out) and Table 15 bit 8", "none", "interrupt_out is high exactly while a decode bit is set and unmasked, and Global Disable is clear";
    // ---- address translation (Chapter 4 "BAR and Address Translation")
    TrnAperture, "A3-TRN-1", Config, "v2.1 (2016-06-08); BAR Addressing updated 2023-11-24", "BAR Addressing", "size >= 4 KB, power of two", "an AXI BAR aperture (high - base + 1) is a power of two of at least 4 KB";
    TrnAlign, "A3-TRN-2", Config, "v2.1 (2016-06-08)", "Address Translation, Example 1", "bits below the aperture size are 0", "an AXI to PCIe translation value has no bits set below the aperture size";
    TrnWidth, "A3-TRN-3", Config, "v2.1 (2016-06-08)", "BAR Addressing", "48 bits", "the AXI address width is limited to 48 bits";
    TrnAxiPcie, "A3-TRN-4", Model, "v2.1 (2016-06-08)", "Address Translation, Figure 9", "none", "an AXI address inside AXI BAR n leaves on PCIe as the translation value plus the offset in the aperture";
    TrnPcieAxi, "A3-TRN-5", Model, "v2.1 (2016-06-08); renamed C_PCIEBAR2AXIBAR_n 2018-04-04", "Table 54 and BAR Addressing", "none", "a PCIe request to BAR n becomes an AXI access at C_PCIEBAR2AXIBAR_n plus the offset in the BAR";
    TrnMiss, "A3-TRN-6", Model, "v2.1 (2016-06-08)", "BAR Addressing", "none", "an AXI access outside every AXI BAR is answered SLVERR (defined here: the guide assigns this to the AXI Interconnect, the shell does it itself) and nothing is sent on PCIe";
    // ---- slave bridge (AXI -> PCIe)
    SlvBurst, "A3-SLV-1", Pin, "v2.1 (2016-06-08)", "Table 55 (illegal burst type), Illegal Burst Type", "INCR (2'b01) only", "a non-INCR slave burst raises SIB (decode bit 25), is answered SLVERR (every read beat; the write response) and a write's data is discarded";
    SlvUr, "A3-SLV-2", Model, "v2.1 (2016-06-08)", "Table 55 (Unsupported Request)", "none", "a completion with status UR raises SUR (bit 20) and is answered DECERR";
    SlvUc, "A3-SLV-3", Model, "v2.1 (2016-06-08)", "Table 55 (Unexpected completion), Unexpected Completion", "none", "a completion matching no outstanding RequesterID and Tag is discarded and raises SUC (bit 21)";
    SlvTimeout, "A3-SLV-4", Model, "v2.1 (2016-06-08); updated 2022-11-16 (timeout kept in the PCIe IP, bit 22 reserved)", "Table 55 (Completion timeout)", "none", "a completion timeout of a memory read is answered SLVERR (bit 22 stays reserved)";
    SlvEp, "A3-SLV-5", Model, "v2.1 (2016-06-08)", "Table 55 (Poison bit in completion)", "none", "a completion with EP set raises SEP (bit 23), its data is discarded and the read is answered SLVERR";
    SlvCa, "A3-SLV-6", Model, "v2.1 (2016-06-08); updated 2022-11-16", "Table 55 (Completer Abort)", "none", "a completion with status CA raises SCA (bit 24) and is answered SLVERR";
    SlvSplit, "A3-SLV-7", Model, "v2.1 (2016-06-08); updated 2023-11-24", "AXI Transactions for PCIe (Table 53)", "MPS, MRRS, RCB, 4 KB", "an AXI burst becomes MemWr / MemRd TLPs split at MPS, MRRS and 4 KB, each TLP in the translated window";
    SlvOutstanding, "A3-SLV-8", Model, "2016-10-12", "General Updates 10/12/2016", "8 reads", "the slave bridge handles up to 8 memory-mapped AXI4 read requests with pending completions";
    // ---- master bridge (PCIe -> AXI)
    MstBurst, "A3-MST-1", Pin, "v2.1 (2016-06-08); updated 2023-11-24", "Table 54", "INCR (2'b01) only", "the master port issues INCR bursts only";
    MstSize, "A3-MST-2", Pin, "v2.1 (2016-06-08); narrow bursts on the slave 2016-11-30", "Table 54 text, Table 5 (awsize / arsize)", "size = bus width; a 1 DW request is single-beat with size 2", "the burst size equals the AXI data width except a 1 DW request, which is one beat of size 2; no narrow bursts";
    MstBoundary, "A3-MST-3", Pin, "v2.1 (2016-06-08)", "Master Bridge Abnormal Conditions (MPS, MRRS or 4 KB)", "4 KB", "a master burst never crosses a 4 KB boundary";
    MstStrobe, "A3-MST-4", Pin, "v2.1 (2016-06-08); updated 2023-11-24", "Table 54 text (wstrb)", "contiguous first-to-last byte enable", "the valid bytes of a write burst are contiguous from the first to the last byte enable";
    MstDecerr, "A3-MST-5", Model, "v2.1 (2016-06-08)", "Table 56 (DECERR), AXI DECERR Response", "none", "a DECERR response raises MDE (bit 26); a non-posted request is completed with UR, a write is discarded";
    MstSlverr, "A3-MST-6", Model, "v2.1 (2016-06-08)", "Table 56 (SLVERR), AXI SLVERR Response", "none", "a SLVERR response raises MSE (bit 27); a non-posted request is completed with CA";
    MstPoison, "A3-MST-7", Model, "v2.1 (2016-06-08)", "Table 56 (Poison bit set in request), Poison Bit", "none", "a memory request TLP with EP set is discarded (no AXI access) and MEP strobes";
    MstZero, "A3-MST-8", Model, "v2.1 (2016-06-08)", "Zero Length Requests", "Length 1, FirstBE 0, LastBE 0", "a zero-length read completes Successful without an AXI read; a zero-length write has no effect";
    MstSplit, "A3-MST-9", Model, "v2.1 (2016-06-08)", "Completion Packets", "MPS, RCB", "a read larger than MPS is completed in several packets of at most MPS, RCB observed";
    // ---- ordering (Chapter 4 "Transaction Ordering for PCIe")
    OrdBresp, "A3-ORD-1", Model, "v2.1 (2016-06-08)", "Transaction Ordering for PCIe", "none", "bresp of an AXI write is not issued until its MemWr TLP is guaranteed to precede any later TX transfer";
    OrdRead, "A3-ORD-2", Model, "v2.1 (2016-06-08); relaxed ordering updated 2019-07-16", "Transaction Ordering for PCIe", "none", "without Relaxed Ordering a PCIe read of AXI does not pass earlier PCIe writes to AXI: its AXI read waits for their bresp";
    OrdCpl, "A3-ORD-3", Model, "v2.1 (2016-06-08)", "Transaction Ordering for PCIe", "none", "completion data does not pass earlier PCIe writes to AXI: their bresp comes before it is presented on the read data channel";
    // ---- link down
    LdWrite, "A3-LD-1", Model, "v2.1 (2016-06-08); updated 2016-10-05", "Link Down Behavior", "none", "an AXI write not complete when the link goes down gets SLVERR and its data is discarded";
    LdRead, "A3-LD-2", Model, "v2.1 (2016-06-08); updated 2016-10-05", "Link Down Behavior", "none", "an AXI read not complete when the link goes down gets SLVERR with arbitrary data";
    LdMemWr, "A3-LD-3", Model, "v2.1 (2016-06-08); updated 2016-10-05", "Link Down Behavior", "none", "MemWr TLPs received but not yet started on AXI when the link goes down are discarded";
    // ---- interrupts
    IntxReassert, "A3-INTX-1", Pin, "v2.1 (2016-06-08); descriptions updated 2020-07-22", "Legacy Interrupts", "second grant", "after intx_msi_request is deasserted it is not reasserted until intx_msi_grant has been asserted a second time";
    MsiPulse, "A3-MSI-1", Pin, "v2.1 (2016-06-08); descriptions updated 2020-07-22", "MSI Interrupts", "1 cycle low between requests", "intx_msi_request is edge detected: it is deasserted for at least one axi_aclk cycle before another MSI request";
    MsiVector, "A3-MSI-2", Pin, "v2.1 (2016-06-08); descriptions updated 2020-07-22", "MSI Interrupts", "vector < 2^msi_vector_width", "the MSI vector number does not exceed the number of vectors the host enabled";
    MsiWidth, "A3-MSI-3", Model, "v2.1 (2016-06-08)", "Table 57", "000..101", "msi_vector_width encodes 1, 2, 4, 8, 16, 32 vectors as 0..5";
    MsiGrant, "A3-MSI-4", Pin, "v2.1 (2016-06-08); descriptions updated 2020-07-22", "MSI Interrupts", "none", "intx_msi_grant is given only for a request, once per MSI request";
    MsixSeq, "A3-MSIX-1", Pin, "v2.1 (2016-06-08); descriptions updated 2020-07-22; updated 2023-11-24", "Table 8 (cfg_interrupt_msix_int)", "none", "cfg_interrupt_msix_int is not asserted while MSI-X is not enabled, nor again before sent / fail";
    // ---- reset and clock
    RstCtl, "A3-RST-1", Pin, "v2.1 (2016-06-08); default changed 2018-04-04", "Table 3 (axi_ctl_aresetn)", "2 axi_aclk cycles", "axi_ctl_aresetn deasserts two axi_aclk cycles after sys_rst_n deasserts (defined here: counted in axi_aclk edges)";
    RstAxi, "A3-RST-2", Pin, "v2.1 (2016-06-08); default changed 2018-04-04", "Table 3 (axi_aresetn)", "none", "axi_aresetn deasserts only after the function is configured and enabled (D0_active); both resets are asserted while sys_rst_n is low";
    ClkPeriod, "A3-CLK-1", Pin, "v2.1 (2016-06-08); frequency table 2017-12-20, Gen4 rows 2018-12-05", "Table 3 (axi_aclk), Table 52", "configured user clock period", "axi_aclk runs at the configured frequency; its period is exact to the picosecond";
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_unique_and_cited() {
        let mut seen = std::collections::HashSet::new();
        for r in Rule::ALL {
            let i = r.info();
            assert!(seen.insert(i.id), "duplicate id {}", i.id);
            assert!(i.id.starts_with("A3-") && !i.clause.is_empty() && !i.text.is_empty() && !i.history.is_empty() && !i.limit.is_empty());
        }
    }
}
