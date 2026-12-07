<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Interface rules: Intel GTS AXI Streaming IP for PCI Express

Source: Intel/Altera 813754 "GTS AXI Streaming IP for PCI Express User Guide: Agilex 5 and Agilex 3 FPGAs and SoCs" (2026.08.14), cited by section number (the guide's headings are
numbered: 4.8 AXI4-Stream Interface, 6.2 .. 6.17 interfaces, 7 Registers) and table / figure number (`Tbl 67`, `Fig. 66`); local text copy
`/mnt/ssd/carc-models-specs/vendor-new/GTS-AXI-Streaming-IP-for-PCIe-UG-813754.txt`. Ports: `docs/ref/intel_gts_ports.md`. Executable form: crate `gts-axis` (`src/check.rs`, catalogue
`RULES`); the test `crates/gts-axis/tests/rules_gate.rs` requires that the IDs in the tables below, the catalogue and the negative tests are the same set and that every negative fires its
rule and no other. Version history of every rule: `docs/ref/pcie-versions.md` (one revision of the guide is on disk; its own change history is summarised in `docs/design/gts-shell.md`).

Who is checked: **A** = the application (user RTL) must do this, a violation is reported against the user's design; **M** = the hard IP (our model) must do this, a violation is a model
bug; **AM** both; **I** = the guide leaves the point open: the checker enforces our reading and the report says so. Every rule is evaluated every `p0_axi_st_clk` edge (the model samples
the AXI4-Lite and FLR interfaces on that clock too: the application drives `p0_axi_lite_clk` from the same clock).

## AXI4-Stream framing, header (both directions; `rx` is the IP's output, `tx` its input)

| ID | who | rule | source |
|---|---|---|---|
| GT-AX-01 | AM | a beat that was driven with `tvalid` and not accepted (`tready` low) stays on the bus unchanged (`tdata` under `tkeep`, `tkeep`, `tlast`, `tvalid`) until it is | 6.3.1 / 6.3.2 ("holds the information on the bus until it observes ready"), Fig. 51 / 56 |
| GT-AX-02 | AM | `tkeep` is contiguous from byte 0 and non-zero; invalid bytes only in the `tlast` beat (every other beat has all `tkeep` bits set) | Tbl 67 / 68 `tkeep` ("The sparse tkeep is not allowed"), note under Fig. 52 / 57 |
| GT-AX-03 | AM | a TLP is at least the 32-byte header: the header starts at byte 0 of the first beat and is complete before `tlast` (two beats on the 128-bit interface) | 4.8.1 Tbl 23, 4.8.5 ("The header always starts from Byte Index 0", "the header is transferred over two clock cycles") |
| GT-AX-04 | AM | the bytes of a TLP are 32 plus 4 x its data DWs (Length, 0 = 1024; none for a type without data), plus one DW when TD is set | 4.8.5 Fig. 51 / 53, PCIe Base 6.0 2.2.2 |
| GT-AX-05 | AM | the reserved bits of the header are 0: [159:158], [191:184], [255:192] | 4.8.1 Tbl 23 |
| GT-AX-06 | A | `[I]` Prefix and Prefix Type are 0 when Prefix Present is 0 | 4.8.2 ("Altera recommends to drive zero on Prefix and Prefix Type fields when Prefix Present is equal to '0'") |
| GT-AX-07 | AM | no `X` / `Z` on `tvalid`, `tready`, `tlast`, `tkeep` of a channel, ever | project rule TL7 |
| GT-RX-01 | M | the sideband fields of a received TLP name something that exists: BAR number 0000..0101 or 0111 of an enabled BAR, PF number below the number of PFs, VF Active only with SR-IOV and a VF number below the PF's VFs, Slot number 0 (no switch functionality) | 4.8.3 Tbl 25, 4.8.4 (BAR numbers) |
| GT-RD-01 | M | `tready` of the TX interface is low while the link is not up (the LTSSM is not ready) | 6.3.2 Tbl 68 `tready` |

## Flow control credits (transmit flow control credit interface)

Header credit = one maximum-size header plus the optional digest, data credit = 4 DWs (`credit::cost`, shared with the P-tile).

| ID | who | rule | source |
|---|---|---|---|
| GT-CR-01 | M | `txcrdt_tvalid` is asserted only when the credit limit of the category in `tdata[18:16]` has increased since its last update (modulo 2^12 for the header types, 2^16 for the data types) | 6.7 Tbl 75, Fig. 66 ("asserted only when the corresponding credit limit value in tdata has increased") |
| GT-CR-02 | M | the credit type 011 and 111 are never driven | 6.7 Tbl 75 (3'b011 / 3'b111 Reserved) |
| GT-CR-03 | M | `[I]` every category's initial limit is reported before the IP takes a TLP (`tready` high with `tvalid`) | 6.7 Fig. 66 ("credits are initialized for all the TLP categories based on the initial credits from the link partner in cycles 2-7") |
| GT-CR-04 | A | `[I]` the application transmits a TLP only against credits: consumed credits do not exceed the limit by more than the IP's TX FIFO can absorb (`credit_slack`) | 6.7 ("the application transmits packet only when link partner receive buffer has enough space to accept the TLP") |

## Identification, tags, size

| ID | who | rule | source |
|---|---|---|---|
| GT-ID-01 | A | a TX header names an enabled function: PF Number below the number of PFs; VF Active only with SR-IOV and a VF number below the PF's VFs | 4.8.3 Tbl 25 |
| GT-ID-02 | A | a non-posted request does not reuse a tag that is outstanding | PCIe Base 6.0 2.2.6.2 |
| GT-ID-03 | A | `[I]` TX payload (completions included) not above Max Payload Size and a Memory Read request not above Max Read Request Size, as the CSR interface / control shadow report them | Tbl 73 / 74 (MPS, MRRS), PCIe Base 6.0 2.2.2, 2.2.7.1 |

## Function Level Reset (EP)

| ID | who | rule | source |
|---|---|---|---|
| GT-FL-01 | M | `flrrcvd_tvalid` is a one-cycle pulse; `tdata` names an existing PF (VF with SR-IOV: a VF below the PF's VFs); bits [21:15] are 0 | 6.10.1 Tbl 78 |
| GT-FL-02 | A | `flrcmpl_tvalid` is a one-cycle pulse ("The signal is valid for one clock cycle") | 6.10.2 Tbl 79 |
| GT-FL-03 | A | every FLR the IP reported is completed by the application, within `flr_limit` cycles (the guide: "does not implement a timeout for this handshake"; the checker's bound is the 100 ms of Base) | 6.10 ("the application must send FLR completion for any FLR request received"), PCIe Base 6.0 6.6.2 |
| GT-FL-04 | A | a completion names a function (PF, VF, VF Active) whose FLR is pending | 6.10.2 Tbl 79 |
| GT-FL-05 | M | `[I]` once the FLR of PF 0 is pending for more than 64 cycles no TLP is delivered to the application for it (the IP discards posted requests and completes non-posted ones with Unsupported Request) | 6.10 ("Before this completion event, the PCIe Hard IP responds to all transactions for the function undergoing FLR with completions that have an Unsupported Request (UR) status") |

## Control and status register responder (AXI4-Lite)

| ID | who | rule | source |
|---|---|---|---|
| GT-CS-01 | M | an access inside the register map (Tbl 89) completes with OKAY (a reserved offset reads 0), an access beyond it with DECERR and read data 0 | 7.1 ("AXI-Lite access to address ranges defined in the Register Address Map must be completed successfully with BRESP/RRESP=OK", "beyond the register map ... DECERR") |
| GT-CS-02 | A | `arvalid` / `araddr` and `awvalid` / `awaddr` are held until `arready` / `awready` | 6.9 Tbl 77 (AXI4-Lite) |
| GT-CS-03 | M | `rvalid` only for an accepted read, `bvalid` only for an accepted write | 6.9 Tbl 77 |

## Status, control shadow, reset

| ID | who | rule | source |
|---|---|---|---|
| GT-ST-01 | M | `linkup` implies `dlup` and an L0 or recovery LTSSM state (0x0d..0x12, 0x20..0x23) `[I: the set of states]` | 6.17 Tbl 87 |
| GT-ST-02 | M | `reset_status_n` is low until PERST# is released and the device is configured (`ninit_done` low) | 6.2.2 Tbl 64 |
| GT-SH-01 | M | the control shadow update (`ctrlshadow_tvalid`) is one cycle and reports a change of the monitored fields (`tdata[39:20]`) since the last update | 6.6 Tbl 74 ("asserts this output for one clock cycle when there is an update to the register fields being monitored") |
| GT-RS-01 | A | a subsystem reset is asserted only while the System PLL is locked (`i_ss_vccl_syspll_locked`) | 6.2.1 Tbl 63 ("needs to achieve lock before cold or warm reset take place") |
| GT-RS-02 | M | `[I]` `cold_rst_ack_n` / `warm_rst_ack_n` are asserted (low) only for a reset that is asserted | 6.2.2 Tbl 64 (acknowledgement of a reset action) |
| GT-RS-03 | A | the application holds `cold_rst_n` / `warm_rst_n` asserted until its acknowledgement asserts | 6.2.2 Tbl 64 ("should remain asserted until the p<n>_subsystem_cold_rst_ack_n assertion") |

## TLP rules of the PCI Express Base Specification (both directions; section numbers of Revision 6.0, Non-Flit Mode)

Shared with the P-tile, R-tile and F-tile checkers through `pcie4_axis::tlprules`. Requests are checked on the interface that carries them (TX from the application, RX from the link partner); a
completion is matched to its request by 10-bit tag (completions the application receives) or Requester ID and tag (completions it sends).

| ID | who | rule | source |
|---|---|---|---|
| GT-TL-01 | AM | byte enables of a Memory (or locked) Read/Write request: Last DW BE is 0000b for a 1-DW request and neither BE is 0000b for a longer one; the enabled bytes are contiguous for any request of 3 DW or more and for a 2-DW request that is not QW aligned | PCIe Base 6.0 2.2.5.1 |
| GT-TL-02 | AM | a Memory/AtomicOp request does not cross a 4 KB boundary, and a request below 4 GB uses the 32-bit (3-DW) format | PCIe Base 6.0 2.2.7.1, 2.2.4.1 |
| GT-TL-03 | AM | I/O and Configuration requests: Length 1, Last DW BE 0000b, TC 0, Attr[1:0] 00b, 3-DW header | PCIe Base 6.0 2.2.7.1 |
| GT-TL-04 | AM | AtomicOp Length is an architected operand size and the address is naturally aligned to the operand | PCIe Base 6.0 2.2.7.1 Tbl 2-15 |
| GT-TL-05 | AM | Message requests with a fixed definition (INTx, PM, error, Unlock, Set_Slot_Power_Limit, LTR, OBFF): TC 0, the code's routing, no payload (Set_Slot_Power_Limit exactly 1 DW), 4-DW header | PCIe Base 6.0 2.2.8 |
| GT-TL-06 | AM | completion header fields on their own: Completion Status 000 / 001 / 010 / 100; BCM 0; a successful completion without data has Byte Count 4 and Lower Address 0 | PCIe Base 6.0 2.2.9.1 Tbl 2-37 |
| GT-TL-07 | AM | Split Completions of a read: Byte Count and Lower Address follow the previous completion, every non-final completion ends on an RCB boundary | PCIe Base 6.0 2.3.1.1 |
| GT-TL-08 | AM | the first completion of a request matches it: TC and Attr, Byte Count and Lower Address as Tables 2-40 / 2-41, data only for reads and AtomicOps | PCIe Base 6.0 2.2.9.1, 2.3.1, 2.3.1.1 |

## Not modelled (gaps, recorded so nothing is claimed)

* Port 1 (D-Series), Root Port and TLP Bypass modes, the optional interfaces of Tbl 33 other than the control shadow (completion timeout, configuration extension bus, configuration intercept, VirtIO PCI CFG, error interface), the PTM and VF error flag interfaces, `tuser_halt` of the RX interface.
* Asynchronous `p0_axi_lite_clk` (the AXI4-Lite and FLR interfaces are sampled on `p0_axi_st_clk`); the full reset entry / exit handshake of 6.2.2 (the acknowledgements follow the reset requests, `[I]`).
* Sideband header mode in the checker (the shell generates the ports; the rules above are for the inline header).
