# AXI Bridge for PCI Express Gen3 (PG194 v3.0) rule catalogue

Generated from `crates/axipcie3/src/rules.rs`. Clauses cite PG194 v3.0 (2025-11-20); the history column is the guide's own Revision History.
Kind: `pin` = checked at the IP's ports by `chk::Monitor`, `model` = checked on the behaviour model, `config` = static configuration check.
Every rule has a fault (`fault.rs`) that breaks exactly it (`tests/faults.rs`).

| ID | kind | clause | limit | history | fault(s) | rule |
|---|---|---|---|---|---|---|
| A3-REG-1 | Model | Table 14 (Bridge Info, 0x130) | bits 0 / 1 / 3 only | v2.1 (2016-06-08); updated 2025-11-20 | InfoReserved | Bridge Info is read-only: bit 0 Gen2 capable, bit 1 Root Port, bit 3 Gen3 capable, every other bit 0 |
| A3-REG-2 | Model | Table 15 (Bridge Status and Control, 0x134) | bit 8 only | v2.1 (2016-06-08); attribute table added 2018-12-05 |  | only Global Disable (bit 8) is writable; the other bits read 0 |
| A3-REG-3 | Model | Table 16 (Interrupt Decode, 0x138) | reserved bits 1, 2, 4, 12-15, 18, 19, 22, 28-31 | v2.1 (2016-06-08); bits 2 and 28 reserved 2016-10-05; table updated 2022-11-16 | DecodeNoClear | defined bits are write-1-to-clear, reserved bits read 0 and ignore writes |
| A3-REG-4 | Model | Table 17 (Interrupt Mask, 0x13C) | Endpoint-writable bits 0, 3, 20, 21, 23-27 | v2.1 (2016-06-08); bits 2 and 28 reserved 2016-10-05; table updated 2022-11-16 | MaskAll | mask resets to 0; Root-Port-only and reserved bits are not writable on an Endpoint |
| A3-REG-5 | Model | Table 18 (Bus Location, 0x140) | none | v2.1 (2016-06-08) | BusNumber | function number 0, device and bus number as set by the Root Port, port number reads 0 and is not writable on an Endpoint |
| A3-REG-6 | Model | Table 19 (PHY Status/Control, 0x144) | bits 0-2, 8:3, 11-13 | v2.1 (2016-06-08); bit 13 added 2016-10-05 | PhyLinkUp | link rate / width / LTSSM / link-up fields follow the link; bit 13 is link width x16 |
| A3-REG-7 | Model | Table 13 and "PCIe Configuration Space Header" | none | v2.1 (2016-06-08) | ReservedReadsNonZero | reserved or undefined addresses read 0 and writes have no effect; the configuration header is read-only on an Endpoint |
| A3-REG-8 | Model | Tables 33, 34 (VSEC, 0x200 / 0x204) | ID 0x000B, version 1, length 0x038 | v2.1 (2016-06-08) | VsecWrongId | VSEC capability and header registers read their hard-wired values |
| A3-REG-9 | Model | Tables 35, 36 (0x208-0x234) | 6 windows | v2.1 (2016-06-08) | XlatSwapped | AXIBAR2PCIEBAR_nU at 0x208 + 8n and _nL at 0x20C + 8n are read/write and reset to the configured translation |
| A3-REG-10 | Model | Table 32 (Configuration Control, 0x168) | 1 axi_aclk cycle | v2.1 (2016-06-08) | CfgCtlSticky | bits 0 and 1 assert for one clock cycle and reset to 0 in the next |
| A3-INT-1 | Pin | Table 3 (interrupt_out) and Table 15 bit 8 | none | v2.1 (2016-06-08); detail added 2018-04-04 | GlobalDisableIgnored, IntOutUnmasked | interrupt_out is high exactly while a decode bit is set and unmasked, and Global Disable is clear |
| A3-TRN-1 | Config | BAR Addressing | size >= 4 KB, power of two | v2.1 (2016-06-08); BAR Addressing updated 2023-11-24 | ApertureNotPow2 | an AXI BAR aperture (high - base + 1) is a power of two of at least 4 KB |
| A3-TRN-2 | Config | Address Translation, Example 1 | bits below the aperture size are 0 | v2.1 (2016-06-08) | XlatLowBits | an AXI to PCIe translation value has no bits set below the aperture size |
| A3-TRN-3 | Config | BAR Addressing | 48 bits | v2.1 (2016-06-08) | AxiWidth64 | the AXI address width is limited to 48 bits |
| A3-TRN-4 | Model | Address Translation, Figure 9 | none | v2.1 (2016-06-08) | AxiPcieNoOffset | an AXI address inside AXI BAR n leaves on PCIe as the translation value plus the offset in the aperture |
| A3-TRN-5 | Model | Table 54 and BAR Addressing | none | v2.1 (2016-06-08); renamed C_PCIEBAR2AXIBAR_n 2018-04-04 | PcieAxiWrongBase | a PCIe request to BAR n becomes an AXI access at C_PCIEBAR2AXIBAR_n plus the offset in the BAR |
| A3-TRN-6 | Model | BAR Addressing | none | v2.1 (2016-06-08) | MissOkay | an AXI access outside every AXI BAR is answered SLVERR (defined here: the guide assigns this to the AXI Interconnect, the shell does it itself) and nothing is sent on PCIe |
| A3-SLV-1 | Pin | Table 55 (illegal burst type), Illegal Burst Type | INCR (2'b01) only | v2.1 (2016-06-08) | BurstFixedOkay | a non-INCR slave burst raises SIB (decode bit 25), is answered SLVERR (every read beat; the write response) and a write's data is discarded |
| A3-SLV-2 | Model | Table 55 (Unsupported Request) | none | v2.1 (2016-06-08) | UrAsSlverr | a completion with status UR raises SUR (bit 20) and is answered DECERR |
| A3-SLV-3 | Model | Table 55 (Unexpected completion), Unexpected Completion | none | v2.1 (2016-06-08) | UcNotRaised | a completion matching no outstanding RequesterID and Tag is discarded and raises SUC (bit 21) |
| A3-SLV-4 | Model | Table 55 (Completion timeout) | none | v2.1 (2016-06-08); updated 2022-11-16 (timeout kept in the PCIe IP, bit 22 reserved) | TimeoutOkay | a completion timeout of a memory read is answered SLVERR (bit 22 stays reserved) |
| A3-SLV-5 | Model | Table 55 (Poison bit in completion) | none | v2.1 (2016-06-08) | EpOkay | a completion with EP set raises SEP (bit 23), its data is discarded and the read is answered SLVERR |
| A3-SLV-6 | Model | Table 55 (Completer Abort) | none | v2.1 (2016-06-08); updated 2022-11-16 | CaAsDecerr | a completion with status CA raises SCA (bit 24) and is answered SLVERR |
| A3-SLV-7 | Model | AXI Transactions for PCIe (Table 53) | MPS, MRRS, RCB, 4 KB | v2.1 (2016-06-08); updated 2023-11-24 | SplitNoMps | an AXI burst becomes MemWr / MemRd TLPs split at MPS, MRRS and 4 KB, each TLP in the translated window |
| A3-SLV-8 | Model | General Updates 10/12/2016 | 8 reads | 2016-10-12 | NineReads | the slave bridge handles up to 8 memory-mapped AXI4 read requests with pending completions |
| A3-MST-1 | Pin | Table 54 | INCR (2'b01) only | v2.1 (2016-06-08); updated 2023-11-24 | MstFixed | the master port issues INCR bursts only |
| A3-MST-2 | Pin | Table 54 text, Table 5 (awsize / arsize) | size = bus width; a 1 DW request is single-beat with size 2 | v2.1 (2016-06-08); narrow bursts on the slave 2016-11-30 | MstNarrow | the burst size equals the AXI data width except a 1 DW request, which is one beat of size 2; no narrow bursts |
| A3-MST-3 | Pin | Master Bridge Abnormal Conditions (MPS, MRRS or 4 KB) | 4 KB | v2.1 (2016-06-08) | Cross4k | a master burst never crosses a 4 KB boundary |
| A3-MST-4 | Pin | Table 54 text (wstrb) | contiguous first-to-last byte enable | v2.1 (2016-06-08); updated 2023-11-24 | StrobeHole | the valid bytes of a write burst are contiguous from the first to the last byte enable |
| A3-MST-5 | Model | Table 56 (DECERR), AXI DECERR Response | none | v2.1 (2016-06-08) | DecerrAsCa | a DECERR response raises MDE (bit 26); a non-posted request is completed with UR, a write is discarded |
| A3-MST-6 | Model | Table 56 (SLVERR), AXI SLVERR Response | none | v2.1 (2016-06-08) | SlverrAsUr | a SLVERR response raises MSE (bit 27); a non-posted request is completed with CA |
| A3-MST-7 | Model | Table 56 (Poison bit set in request), Poison Bit | none | v2.1 (2016-06-08) | PoisonForwarded | a memory request TLP with EP set is discarded (no AXI access) and MEP strobes |
| A3-MST-8 | Model | Zero Length Requests | Length 1, FirstBE 0, LastBE 0 | v2.1 (2016-06-08) | ZeroLenRead | a zero-length read completes Successful without an AXI read; a zero-length write has no effect |
| A3-MST-9 | Model | Completion Packets | MPS, RCB | v2.1 (2016-06-08) | SplitNoRcb | a read larger than MPS is completed in several packets of at most MPS, RCB observed |
| A3-ORD-1 | Model | Transaction Ordering for PCIe | none | v2.1 (2016-06-08) | BrespEarly | bresp of an AXI write is not issued until its MemWr TLP is guaranteed to precede any later TX transfer |
| A3-ORD-2 | Model | Transaction Ordering for PCIe | none | v2.1 (2016-06-08); relaxed ordering updated 2019-07-16 | ReadPassesWrite | without Relaxed Ordering a PCIe read of AXI does not pass earlier PCIe writes to AXI: its AXI read waits for their bresp |
| A3-ORD-3 | Model | Transaction Ordering for PCIe | none | v2.1 (2016-06-08) | CplPassesWrite | completion data does not pass earlier PCIe writes to AXI: their bresp comes before it is presented on the read data channel |
| A3-LD-1 | Model | Link Down Behavior | none | v2.1 (2016-06-08); updated 2016-10-05 | LinkDownWriteOkay | an AXI write not complete when the link goes down gets SLVERR and its data is discarded |
| A3-LD-2 | Model | Link Down Behavior | none | v2.1 (2016-06-08); updated 2016-10-05 | LinkDownReadOkay | an AXI read not complete when the link goes down gets SLVERR with arbitrary data |
| A3-LD-3 | Model | Link Down Behavior | none | v2.1 (2016-06-08); updated 2016-10-05 | LinkDownMemWrKept | MemWr TLPs received but not yet started on AXI when the link goes down are discarded |
| A3-INTX-1 | Pin | Legacy Interrupts | second grant | v2.1 (2016-06-08); descriptions updated 2020-07-22 | IntxEarlyReassert | after intx_msi_request is deasserted it is not reasserted until intx_msi_grant has been asserted a second time |
| A3-MSI-1 | Pin | MSI Interrupts | 1 cycle low between requests | v2.1 (2016-06-08); descriptions updated 2020-07-22 | MsiBackToBack | intx_msi_request is edge detected: it is deasserted for at least one axi_aclk cycle before another MSI request |
| A3-MSI-2 | Pin | MSI Interrupts | vector < 2^msi_vector_width | v2.1 (2016-06-08); descriptions updated 2020-07-22 | MsiVectorUnchecked | the MSI vector number does not exceed the number of vectors the host enabled |
| A3-MSI-3 | Model | Table 57 | 000..101 | v2.1 (2016-06-08) | MsiWidthWrong | msi_vector_width encodes 1, 2, 4, 8, 16, 32 vectors as 0..5 |
| A3-MSI-4 | Pin | MSI Interrupts | none | v2.1 (2016-06-08); descriptions updated 2020-07-22 | MsiDoubleGrant | intx_msi_grant is given only for a request, once per MSI request |
| A3-MSIX-1 | Pin | Table 8 (cfg_interrupt_msix_int) | none | v2.1 (2016-06-08); descriptions updated 2020-07-22; updated 2023-11-24 | MsixNoWait | cfg_interrupt_msix_int is not asserted while MSI-X is not enabled, nor again before sent / fail |
| A3-RST-1 | Pin | Table 3 (axi_ctl_aresetn) | 2 axi_aclk cycles | v2.1 (2016-06-08); default changed 2018-04-04 | RstCtlEarly | axi_ctl_aresetn deasserts two axi_aclk cycles after sys_rst_n deasserts (defined here: counted in axi_aclk edges) |
| A3-RST-2 | Pin | Table 3 (axi_aresetn) | none | v2.1 (2016-06-08); default changed 2018-04-04 | RstAxiEarly | axi_aresetn deasserts only after the function is configured and enabled (D0_active); both resets are asserted while sys_rst_n is low |
| A3-CLK-1 | Pin | Table 3 (axi_aclk), Table 52 | configured user clock period | v2.1 (2016-06-08); frequency table 2017-12-20, Gen4 rows 2018-12-05 | ClkPeriod | axi_aclk runs at the configured frequency; its period is exact to the picosecond |
