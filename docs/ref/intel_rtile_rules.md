<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon-ST TLP interface rules: Intel R-tile

Source: Intel/Altera 683501 "R-Tile Avalon Streaming IP for PCI Express User Guide" v26.1.1 (2026-10-23), cited `683501 <section>`
(local text copy `/mnt/ssd/carc-models-specs/intel-pcie/rtile-683501-26.1.1.txt`). Ports: `docs/ref/intel_rtile_ports.md`. Executable form:
crate `rtile-axis` (`src/check.rs`, catalogue `RULES`); the test `crates/rtile-axis/tests/rules_gate.rs` ties this table, the catalogue and one
negative test per rule together. The P-tile deltas are in `docs/ref/intel_ptile_rules.md`.

Who: **A** the application must do this, a violation is an application bug; **M** the hard IP (our model) must do this, a violation is a
model bug; **AM** both sides. **I** = the guide leaves the point open: the checker enforces our reading and the rule is flagged `[I]`.

Modelled: EP, one port or the ports of a 2x8 / 4x4 bifurcation (single-width: one 256-bit segment per x8 port, one 128-bit segment per x4 port, `X4`), 1, 2 or 4 segments (`X8`, `X16`, `X16W`), 256-bit data / 128-bit header / 32-bit prefix per segment, header layout of the
P-tile (DW0 in bits [127:96]; the guide's "PCIe Header format" option, Fig. 27/28, is not modelled `[I]`). `slow_clk` is `coreclkout_hip`/2: the
slow-domain ports (`app_int*`, `flr_*`, `hip_reconfig_*`) are sampled and changed on every second edge; an application on `coreclkout_hip` holds
its values for at least two cycles (guide: "should be held until ready").

## Framing and ready

| ID | who | rule | source |
|---|---|---|---|
| RT-FR-01 | AM | `sop`/`eop` of a segment are qualified by `hvalid`, `dvalid` or `pvalid`; a TLP does not start (`sop`) while the previous one in segment order has not ended | 4.3.1.1, 4.3.1.3.1 |
| RT-FR-02 | AM | a segment with `hvalid`/`dvalid` outside a TLP (no `sop` and none in progress) | 4.3.1.1 |
| RT-FR-03 | A | TX: a TLP starts only in segment 0 or 2 of the four-segment mode `[I]: segment 0 only in the one- and two-segment modes` | 4.3.1.4 `pX_tx_stN_sop_i` "N = 0,2", Tbl 59 |
| RT-FR-04 | AM | `hvalid` is asserted exactly in the `sop` segment (the header is sent with the first data of its TLP) | 4.3.1.1, Fig. 31/32 |
| RT-FR-05 | AM | `pvalid` only with `sop`, and the prefix is a TLP prefix (Fmt = 100) | 4.3.1.3 `rx_stN_prefix_o` |
| RT-FR-06 | AM | `dvalid` only for a TLP with data; the sop slot of a TLP with data has it; the data DWs equal the Length field; `eop` ends the TLP with all data sent (a mismatch hangs the TX interface) | 4.3.1.4 `tx_stN_data_i` |
| RT-FR-07 | M | RX `empty` of the `eop` slot is the number of unused DWs of the last data slot | 4.3.1.3 `rx_stN_empty_o` |
| RT-FR-08 | A | no X/Z on `hvalid`/`dvalid`/`pvalid`/`sop`/`eop` or, with `sop`, the header of the TX interface | 4.3.1.4 |
| RT-FR-09 | M | RX: at most three `sop` in one cycle | 4.3.1.3.1 Tbl 57 |
| RT-FR-10 | A | TX: no cycle without a valid segment between `sop` and `eop` while `tx_st_ready_o` has been high for the last 3 cycles (the application reacts to ready one or two cycles late; "may cause the transmission of a TLP with an invalid LCRC") `[I: the 3 cycles]`; and no segment is skipped inside a TLP (its slots follow in segment order) | 4.3.1.4.1 |
| RT-FR-11 | A | TX in the double-width bifurcated modes (`2x8w`, `4x4w`): a TLP starts in segment 1 only while segment 0 ends a TLP with data (`sop`+`eop`+`hvalid`+`dvalid`, or `eop`+`dvalid` of its last slot) and the new TLP has `hvalid` and `dvalid` | 4.3.1.4 Tbl 60 |
| RT-RD-01 | A | TX: when `tx_st_ready_o` is low the application drives `hvalid`/`dvalid`/`pvalid` low within 16 clock cycles | 4.3.1.4 `pX_tx_st_ready_o` |
| RT-RD-02 | M | `tx_st_ready_o` is low while the link is down or the IP is in reset (the LTSSM is not in L0) `[I: only the link-down cause is checkable]` | 4.3.1.4 |
| RT-RD-03 | A | `rx_st_ready_i` is tied high: once it was seen high it never falls | 4.3.1.3 |
| RT-RX-01 | M | RX: a TLP's slots follow each other in segment order (st0 -> st1 -> st2 -> st3 -> st0); the application processes TLPs in that order | 4.3.1.3.1 |
| RT-RX-02 | M | an RX TLP that starts ends (no TLP is left open at the end of the run) | 4.3.1.3 |

## Credits (init / ack / update handshake, one per counter: PH, NPH, CPLH, PD, NPD, CPLD)

| ID | who | rule | source |
|---|---|---|---|
| RT-CR-01 | M | RX: `rx_st_*crdt_init_ack_o` follows `init_i`: no ack without `init` | 4.3.1.2.2, Tbl 54 |
| RT-CR-02 | A | RX: the application sends `update_i` (during init) only after `init_ack_o` | 4.3.1.2.2 |
| RT-CR-03 | A | RX: `init_i` falls at least 2 cycles after the last `update_i` of its counter `[I: counted from the last update cycle to the first cycle of init low, 3]` | 4.3.1.2.2 Fig. 29 |
| RT-CR-04 | A | RX: the finite credits the application grants at initialisation are at least 32 per counter (the IP halts delivery below 32) `[I: the note does not say per counter or in total]`; infinite = one update with count 0 | 4.3.1.2.4 note |
| RT-CR-05 | M | RX: a TLP the IP delivers fits the credits the application granted (1 header credit; 1 data credit per 16 bytes) | 4.3.1.2.1 |
| RT-CR-06 | M | RX: no TLP is delivered before the RX credit initialisation of every counter has finished | 4.3.1.2.2 |
| RT-CR-07 | M | TX: `tx_st_*crdt_update_o` during init only after the application's `init_ack_i` | 4.3.1.2.5 Tbl 55 |
| RT-CR-08 | M | TX: `init_o` falls at least 2 cycles after the last `update_o` of its counter `[I: as RT-CR-03]` | 4.3.1.2.2 |
| RT-CR-09 | A | TX: `init_ack_i` only while `init_o` is high | 4.3.1.2.5 |
| RT-CR-10 | A | TX: the application does not send a TLP for which it has no credits (sum of `update_o` counts minus what it consumed, infinite counters excepted) | 4.3.1.2.3 |

## Identity, tags

| ID | who | rule | source |
|---|---|---|---|
| RT-ID-01 | A | the function in the requester / completer ID of a TX TLP is an enabled function (the IP supplies bus and device) | 4.3.1.4 `pX_tx_stN_hdr_i` |
| RT-ID-02 | A | a non-posted request does not reuse a tag that is outstanding; the low 8 bits of 8-bit and 10-bit tags are not shared | 4.3.1.5 |
| RT-ID-03 | A | TX payload (completions included) not above Max Payload Size (Device Control), Memory Read / Locked Read request not above Max Read Request Size | PCIe Base 6.0 2.2.2, 2.2.7.1, 2.3.1.1 |
| RT-ID-04 | A | `[I]` a request with tag bits T9/T8 only when the 10-bit tag requester is enabled (Device Control 2 bit 12; no `10bits_tag_req_en` port is documented for the R-tile) | 4.3.1.5 |
| RT-ID-05 | M | a completion delivered for a 10-bit tag request carries the T9/T8 bits of its request (the low 8 bits alone do not identify it) | 4.3.1.5 |

## TLP rules of the PCI Express Base Specification (both directions; section numbers of Revision 6.0, Non-Flit Mode)

Shared with the R-tile checker through `pcie4_axis::tlprules`. Requests are checked on the interface that carries them (TX from the application, RX from the
link partner); a completion is matched to its request by 10-bit tag (completions the application receives) or Requester ID and tag (completions it sends).
Completions without a request seen on the interface are not reported here (unexpected completions are PT-ID-04).

| ID | who | rule | source |
|---|---|---|---|
| RT-TL-01 | AM | byte enables of a Memory (or locked) Read/Write request: Last DW BE is 0000b for a 1-DW request and neither BE is 0000b for a longer one; the enabled bytes are contiguous for any request of 3 DW or more and for a 2-DW request that is not QW aligned (not checked for a read with TH set: the BE bits carry ST) | PCIe Base 6.0 2.2.5.1 |
| RT-TL-02 | AM | a Memory/AtomicOp request does not cross a 4 KB boundary (Address + 4 x Length), and a request below 4 GB uses the 32-bit (3-DW) format | PCIe Base 6.0 2.2.7.1, 2.2.4.1 |
| RT-TL-03 | AM | I/O and Configuration requests: Length 1, Last DW BE 0000b, TC 0, Attr[1:0] 00b, 3-DW header | PCIe Base 6.0 2.2.7.1 |
| RT-TL-04 | AM | AtomicOp Length is an architected operand size (FetchAdd/Swap 1 or 2 DW, CAS 2, 4 or 8 DW) and the address is naturally aligned to the operand (CAS: half the Length) | PCIe Base 6.0 2.2.7.1 Tbl 2-15 |
| RT-TL-05 | AM | Message requests with a fixed definition (INTx, PM, error, Unlock, Set_Slot_Power_Limit, LTR, OBFF): TC 0, the code's routing r[2:0], no payload (Set_Slot_Power_Limit exactly 1 DW), 4-DW header | PCIe Base 6.0 2.2.8, Tbl 2-21/2-23/2-24/2-26/2-27/2-33 |
| RT-TL-06 | AM | completion header fields on their own: Completion Status is one of 000 SC, 001 UR, 010 RRS, 100 CA; BCM is 0; a successful completion without data has Byte Count 4 and Lower Address 0 | PCIe Base 6.0 2.2.9.1 Tbl 2-37 |
| RT-TL-07 | AM | Split Completions of a read: Byte Count is the previous completion's minus the bytes it carried, Lower Address is the next byte address, the Length of the final completion covers Lower Address[1:0] plus the remaining bytes, and every non-final completion ends on an RCB boundary (CheckCfg `rcb`, default 64 B) | PCIe Base 6.0 2.3.1.1 |
| RT-TL-08 | AM | the first completion of a request seen on the interface matches it: TC and Attr[1:0] equal; Byte Count and Lower Address as Tables 2-40 / 2-41 (Memory Read), 4 and 0 (I/O, Configuration), operand size (AtomicOp); data only for reads and AtomicOps, exactly 1 DW for an I/O or Configuration read | PCIe Base 6.0 2.2.9.1, 2.3.1, 2.3.1.1 |

## Interrupts (slow_clk), reconfiguration, FLR

| ID | who | rule | source |
|---|---|---|---|
| RT-IN-01 | A | `app_int_i[f]` holds a new value until `app_int_ready_o[f]` is 1 (no second change before the acknowledgement) | 4.3.4.1 Tbl 65 |
| RT-IN-02 | A | legacy INTx and MSI are mutually exclusive: no `app_int_i` assertion while MSI is enabled | 4.3.4 |
| RT-IN-03 | A | an MSI or MSI-X write is a single-DW MWr, 3-DW header when the upper address is 0, else 4-DW | 4.3.4.2, 4.3.4.3.1 |
| RT-IN-04 | A | the MSI data is the base data with the vector in the low Multiple Message Enable bits | 4.3.4.2 |
| RT-IN-05 | A | an MSI write only when MSI is enabled (the application reads the enable and mask through the reconfiguration interface or CII) | 4.3.4.2 |
| RT-RC-01 | A | `hip_reconfig_read_i` is held until `hip_reconfig_waitrequest_o` is low (the request is accepted then) | 4.3.5 Tbl 69 |
| RT-RC-02 | A | the reconfiguration interface is not pipelined: no new read before `readdatavalid` of the last one | 4.3.5 `read_i` |
| RT-RC-03 | M | `hip_reconfig_readdatavalid_o` only for an accepted read | 4.3.5 |
| RT-RC-04 | A | `hip_reconfig_write_i` (with its address and data) is held until `hip_reconfig_waitrequest_o` is low (the write is accepted then) | 4.3.5 Tbl 69 |
| RT-FL-01 | A | after `flr_rcvd_pf_o[f]` the application pulses `flr_completed_pf_i[f]` within 100 ms | 4.3.12 Tbl 78 (P-tile Tbl 49: 100 ms) |
| RT-FL-02 | M | `flr_rcvd_pf_o[f]` is a pulse (not held) `[I: at most 8 cycles; the guide says "pulse-based" without a width]` | 4.3.12 |
| RT-FL-03 | A | `flr_completed_pf_i[f]` is a one-cycle pulse of `slow_clk` `[I: at most 2 coreclkout_hip cycles]` | 4.3.12 |
| RT-FL-04 | A | `[I]` no `flr_completed_pf_i` without an FLR pending | 4.3.12 |

## SR-IOV, per-function FLR, bifurcation, CII (guide 3.2.1, 3.1, 4.3.8, 4.3.12)

Ports 0 and 1 are the SR-IOV capable controllers (up to 8 PFs and 2048 VFs in the guide; the model has up to 4 PFs and 60 VFs on Port 0 / 1), Ports 2 and 3
(x4) have one PF and no SR-IOV (3.2.1, Tbl 15). The VF numbering is that of the P-tile (`[I]`: counted from 0 within its PF).

| ID | who | rule | source |
|---|---|---|---|
| RT-VF-01 | A | a TX header with `vf_active` (`tx_st<N>_hdr_i[83]`) names a VF number (`[95:84]`) below TotalVFs of the PF in `[82:80]` (SR-IOV on, an enabled PF) | 3.2.1 BDF Assignments |
| RT-VF-02 | A | `[I]` the VF a TX TLP names is enabled (the PF's VF Enable set and the VF below NumVFs): a function that does not exist cannot send | 3.2.1 |
| RT-VF-03 | M | `[I]` an RX TLP names an enabled function: `rx_st<N>_pfnum_o` below the number of PFs, with `vfactive` a VF number below the VFs enabled in that PF | 3.2.1 Accessing VF PCIe Information, 4.3.1.3 |
| RT-VF-04 | M | a completion delivered to the application carries the function (PF, `vfactive`, VF number) that sent the request; all PFs and VFs share one tag space | 3.2.1, 4.3.1.5 |
| RT-FL-05 | M | `[I]` `flr_rcvd_vf_o` is a pulse (at most 8 cycles) and `flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o` name an existing VF | 4.3.12 Tbl 78 |
| RT-FL-06 | A | after `flr_rcvd_vf_o` the application pulses `flr_completed_vf_i` within 100 ms | 4.3.12 Tbl 78 |
| RT-FL-07 | A | `[I]` `flr_completed_vf_i` is a pulse of at most 2 cycles (one `slow_clk` cycle) with `flr_completed_pf_num_i` / `flr_completed_vf_num_i` naming the VF whose FLR is pending | 4.3.12 Tbl 78 |
| RT-FL-08 | M | `[I]` between the FLR notification of a function and the application's completion the IP delivers no TLP for it (posted requests discarded, non-posted answered Unsupported Request, completions discarded); the checker allows 64 cycles for TLPs already queued | 3.2.1.4 (P-tile 683059) |
| RT-MP-01 | M | the negotiated link width a port reports (Link Status, read through `hip_reconfig`) does not exceed the lanes of the port (x8 ports 8, x4 ports 4) | 3.1 Tbl 14 |
| RT-CI-01 | M | the `cii_*` fields (first_be, func, vf_active, vf_num, wr, addr, dout) are valid and stable while `cii_req_o` is high and zero while it is low | 4.3.8 Tbl 72 |
| RT-CI-02 | M | `[I]` `cii_req_o` is high at least 12 `coreclkout_hip` cycles (6 `slow_clk`) and falls only once `cii_halt_i` has been low for 6 consecutive cycles | 4.3.8 |
| RT-CI-03 | M | `cii_func_num_o` names an enabled PF; `cii_wr_vf_active_o` only with SR-IOV and `cii_vf_num_o` below that PF's VFs | 4.3.8 Tbl 72 |
| RT-CI-04 | A | `[I]` `cii_halt_i` is not held longer than the limit (the configuration request would be hung; default 100000 cycles) | 4.3.8 |
| RT-CI-05 | A | `cii_override_en_i` only while `cii_req_o` is high (two idle cycles of grace for an application that registers it) | 4.3.8 Tbl 72 |
| RT-CI-06 | M | `[I]` two requests are separated by at least 4 cycles with `cii_req_o` low | 4.3.8 |

## Root Port mode (`rtile_port_mode` = `root_port`; guide Tbl 2: every R-tile topology is EP / RP / BP)

In Root Port mode the user's logic is the root port: it sends configuration requests, memory requests to the device's BARs and completions of the device's upstream requests; the IP model is the device behind it. The
ports follow the EP / RP column of each table (docs/ref/intel_rtile_ports.md, "Root Port mode"): `app_int_*`, `msi_pnd_*`, `flr_*`, the CII and the VF error flags (EP only) are absent, `irq_status_o`, `apps_pm_xmt_turnoff_i`
and `app_init_rst_i` are present, and the Hard IP reconfiguration interface (read and write) is the way the application reaches the Root Port's own configuration space (guide 4.3.5: "In Root Port mode, the
application logic uses this interface to access its PCIe configuration space"). The endpoint rules about functions, VFs, interrupts and FLR have nothing to check. RT-ID-02 / RT-ID-04 also cover the configuration requests of the
root port (their completions come back with the tag). The IP translates the zero requester ID to the port's fixed B:D.F (Tbl of 4.3.1.4: ports 0..3 are 00:00.0, 00:01.0, 00:02.0, 00:03.0).

| ID | who | rule | source |
|---|---|---|---|
| RT-RP-01 | A | in Root Port mode the requester / completer ID field of a TX header (`tx_st<N>_hdr_i[95:80]`) is 0 | 4.3.1.4 `pX_tx_stN_hdr_i` ("must be set to 0x0") |
| RT-RP-02 | A | `[I]` a Type 0 configuration request is for the bus below the Root Port: its bus number equals the Secondary Bus Number the application programmed (Type 1 header 0x19) | Root Port Enumeration (appendix B), 4.3.5 |
| RT-RP-03 | A | `[I]` a memory request goes downstream only inside the Root Port's Memory Base / Limit window (Type 1 header 0x20 / 0x22, bits 31:20) | Root Port Enumeration (appendix B) |
| RT-HP-01 | A | `[I]` Root Port: a hot plug event (Slot Status bit set, Slot Control enable and Hot-Plug Interrupt Enable set) that raises `irq_status_o` is serviced: the application writes the Slot Status register through `hip_reconfig` within 5000 cycles of the line rising (the guide: "monitor the pX_irq_status_o signal", 4.3.3) | 4.3.3, 4.3.4.1 Tbl 65 |
| RT-AE-01 | A | `[I]` Root Port: an AER root error (an error message received with its Root Error Command enable set) that raises `irq_status_o` is serviced: the application writes the Root Error Status register within 5000 cycles | 4.3.4.1 Tbl 65, 4.10 AER |
| RT-PA-01 | A | with the parity ports enabled (`parity_enabled`) the parity the application drives on `tx_stN_data_par_i` / `_hdr_par_i` / `_prefix_par_i` is the XOR of the 32 bits it covers (data with `dvalid`, header with `hvalid`, prefix with `pvalid`; `[I]`: every DW of the data bus is covered) | 4.3.1.4 Tbl 58 |
| RT-PA-02 | M | the IP's own check of the received data stays clean: `rx_parity_err` (bit 2 of the error status register at `hip_reconfig` address 0x1319, "There is a parity check internal to the R-Tile for the data being received") is never set; with the parity ports on, the application's parity check of `rx_stN_*_par_o` is the second line; a set bit means the Hard IP datapath was corrupted | 5.2.1 Tbl 90 (4.3.1.3) |
| RT-PA-03 | M | `tx_parity_err` at the back end of the datapath inside the Hard IP (bit 6 of 0x1319, after the front-end check of RT-PA-01 passed) is never set: a corruption of an application TLP that the front end accepted `[I]` (the guide does not say what the IP does with the TLP) | 5.2.1 Tbl 90 (4.3.1.3) |
| RT-BP-01 | A | `[I]` TL Bypass: a Type 0 / Type 1 Configuration request the IP forwarded to the application is answered by a Completion (same requester ID and tag) within 20000 cycles: "Application logic has the responsibility to respond with a Completion TLP with a Completion code of Successful Completion (SC), Unsupported Request (UR), Configuration Request Retry Status (CRS), or Completer Abort (CA)". In TL Bypass the function / VF / tag / Max Payload Size / Root Port ID rules (RT-ID-*, RT-VF-*, RT-RP-*) are not applied to what the application sends: "The R-Tile IP for PCIe does not perform any check on the TLPs" | 3.3.4.1, 3.3.4.2 |
| RT-BP-02 | M | TL Bypass receive filter: a TLP that Appendix D does not forward to the application never reaches the RX interface: a malformed TLP ("ALL TLPs received by the IP are transmitted to the application through the RX streaming interface (except Malformed TLPs)") and the TLP types the table marks "No" for this port (Upstream: the Upstream-direction messages INTx, PM_PME, PME_TO_ACK, ERR_*, PTM_REQUEST, LTR, VENDOR_MESSAGE_0 and the Downstream-direction OBFF, PTM_RESPONSE / _D; Downstream: only the malformed ones); a TLP the link partner never sent does not either (the checker is given every TLP that arrived: `Sample::bp_arrivals`) | 3.3.4.3, 3.3.4.4, Appendix D Tbl 122 / 123 (`docs/ref/intel_bypass_forwarding.md`) |
| RT-BP-03 | M | TL Bypass receive filter: every TLP Appendix D forwards reaches the RX interface, once, in the order it arrived, with its payload (poisoned TLPs, ECRC errors, ID / address / LUT mismatches, Completions with UR / CA / CRS status are all forwarded: the IP decodes none of them, `[I]` for the mismatches) within 20000 cycles; a TLP that is overtaken, lost or altered is a violation. A (type, routing, corruption) that the table does not list is forwarded `[I]` | 3.3.4.3, Appendix D |
| RT-BP-04 | M | `[I]` TL Bypass error reporting: a malformed TLP (dropped) and, with Strip ECRC, an ECRC error set their `TLPBYPASS_ERR_STATUS` bit (`cfg_mlf_tlp_err_sts` [15], `cfg_ecrc_err_sts` [0]) and pulse `serr_out_o` within 200 cycles, when the `TLPBYPASS_ERR_EN` bit is set ("In TL Bypass mode, a malformed TLP is dropped in the R-Tile IP for PCIe and its event is logged in the AER capability registers. R-Tile also notifies you of this event by asserting the serr_out_o signal"; Tbl 43 "Enable error indication on serr_out_o for Malformed TLP Error"); the model also logs the AER Uncorrectable Error Status (bit 18 Malformed TLP, bit 19 ECRC Error), the First Error Pointer and the header log in the Lite space | 3.3.4.4, 3.3.4.5, Tbl 43 / 44, 4.3.6 Tbl 70 |
| RT-BP-05 | M | TL Bypass error reporting: `serr_out_o` is pulsed and a `TLPBYPASS_ERR_STATUS` bit is set only for an error that happened and whose enable bit was set ("When this feature is disabled, the TLPBYPASS_ERR_ STATUS bit associated with an error is not set when the error is detected"); no spurious pulse | Tbl 43, 4.3.6 Tbl 70 |
| RT-BP-06 | M | TL Bypass with Strip ECRC: the digest of a received TLP with TD set is removed from the payload that reaches the application ("you can configure the IP to strip the ECRC from the TLP payload (when the TD bit is set) by enabling the Strip ECRC option"); the IP then checks it: an ECRC error is reported by RT-BP-04 and the TLP is still forwarded (Appendix D: Ecrc_err rows) | 3.3.4.5, Appendix D |
| RT-BP-07 | M | TL Bypass without Strip ECRC: the digest stays in the payload (one more data DW after the Length DWs, accounted in the framing rules RT-FR-06 / 07 of the RX interface) and is not checked ("the R-Tile Avalon-ST FPGA IP for PCIe does not check the ECRC for received TLPs"; "the PCIe Hard IP does not generate/check the ECRC and does not remove it if the received TLP has the ECRC") | 3.3.4.5, 3.3.1 (Transaction Layer block diagram note) |
| RT-BP-08 | A | `[I]` TL Bypass Upstream write-back: a forwarded Configuration write to a register that the Lite PCIe Configuration Space holds (Power Management Control / Status Power State, PCI Express Link Control, the AER error status, mask and severity registers: Tbl 45 "Write-back is required", "Need to write back since it is required to trigger a PCI-PM entry", "Write-back to error status registers is required for TL Bypass") is followed, within 5000 cycles, by a `hip_reconfig` write of every byte it wrote, with its writable bits (the register offsets of the Lite space are `[I]`: those of the inner core's configuration space, `ptile_carc::lite`) | 3.3.3, Tbl 45 |
| RT-BP-09 | A | `[I]` TL Bypass Upstream: the application does not write a low power Power State (D1..D3hot) back into the Lite space before it has sent the Completion of the Configuration write that set it ("The application logic needs to prevent link programming side effects such as writing into low-power states before sending the Completion associated with the request") | 3.3.4.1 |
| RT-PT-01 | A | `ptm_manual_update_i` is asserted for one `coreclkout_hip` clock (EP, Ports 0 and 1, PTM enabled) | 4.3.2 Tbl 63 |
| RT-HP-02 | A | `[I]` Root Port: a hot plug command (a Slot Control write that changes the Attention / Power Indicator Control, the Power Controller Control or the Electromechanical Interlock Control) is completed by the hot plug controller: `sys_cmd_cpled_int_i` pulses within 5000 cycles (PCIe Base 6.0 7.5.3.10 Command Completed; the guide's Tbl 64: "Indicates that the Hot Plug controller completed a command") | 4.3.3 Tbl 64 |
| RT-PM-01 | A | `apps_pm_xmt_turnoff_i` is a single-cycle pulse ("The Application Layer must assert this signal for one clock cycle", Root Port) | 4.3.9 |
| RT-PM-02 | A | `[I]` `apps_pm_xmt_turnoff_i` is not pulsed again until the previous PME_Turn_Off message has been transmitted ("The IP core does not return an acknowledgement or grant signal. The Application Layer must not pulse the same signal again until the previous message has been transmitted"; the model's transmission is the message leaving the TX queue towards the link) | 4.3.9 |
| RT-RS-01 | A | `app_init_rst_i` is a single-cycle pulse ("The hot reset request is sent when a single-cycle pulse is applied to this signal") | 4.3.9 |
| RT-RS-02 | A | no TLP is started on the TX interface while the hot reset the application requested with `app_init_rst_i` is in progress (the link is down: the IP does not take traffic) | 4.3.9 [I] |
| RT-PT-02 | A | `ptm_manual_update_i` is asserted only while PTM Enable of the PTM Control register (PTM extended capability, PCIe Base 6.0 7.9.15) is set | 4.3.2 Tbl 63 |
| RT-PT-04 | M | the master time `ptm_local_clock_o` reports after a PTM dialogue (PTM Request, PTM ResponseD with the previous dialogue's t2' and t3' - t2', Equation 6-2: master time at t1 = t2' - ((t4 - t1) - (t3 - t2)) / 2) is within +-50 ns of the PTM Root's master time ("PTM accuracy in the common clock scheme is +/-50 ns") | 4.3.2 |
| RT-PT-03 | M | a PTM dialog: `ptm_context_valid_o` is low from the request until `clk_updated_o`, a one-cycle pulse, completes it (guide Tbl 63: "Hardware deasserts this bit whenever a PTM dialogue is requested and an update is in progress"; "one clock pulse") | 4.3.2 Tbl 63 |

## Open points of the R-tile guide the model resolves (`[I]`)

* The MSI / MSI-X configuration (enable, mask, address, data, MME), MPS and MRRS are read through the Hard IP reconfiguration interface
  (Avalon-MM, 8-bit data, `pX_hip_reconfig_*`, offsets of the endpoint's configuration space; the guide's own offsets (0xB0 / 0x050) differ between
  its examples; the shell serves the offsets of the configuration space the inner core implements and the application walks the capability list).
  The Configuration Intercept Interface (CII) is built on the host-side event queue (`pcie4_carc::cii`) and enabled by `cii_enabled` (below).
* A configuration read through `hip_reconfig` answers `readdatavalid` 4 slow-clock cycles after the accepted read `[I]`.
* The segment in which an RX TLP starts after an idle cycle is the one after the previous TLP's last slot (the guide's Fig. 31 shows starts in segment 1).
* Credits: the TX counters start 128 cycles after the inner link came up (flow-control initialisation); infinite credits (limit 0 of the engine)
  are one `update` with count 0.
