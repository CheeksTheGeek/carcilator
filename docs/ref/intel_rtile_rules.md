<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon-ST TLP interface rules: Intel R-tile

Source: Intel/Altera 683501 "R-Tile Avalon Streaming IP for PCI Express User Guide" v26.1.1 (2026-10-23), cited `683501 <section>`
(local text copy `/mnt/ssd/carc-models-specs/intel-pcie/rtile-683501-26.1.1.txt`). Ports: `docs/ref/intel_rtile_ports.md`. Executable form:
crate `rtile-axis` (`src/check.rs`, catalogue `RULES`); the test `crates/rtile-axis/tests/rules_gate.rs` ties this table, the catalogue and one
negative test per rule together. The P-tile deltas are in `docs/ref/intel_ptile_rules.md`.

Who: **A** the application must do this, a violation is an application bug; **M** the hard IP (our model) must do this, a violation is a
model bug; **AM** both sides. **I** = the guide leaves the point open: the checker enforces our reading and the rule is flagged `[I]`.

Modelled: EP, one port, 1, 2 or 4 segments (`X8`, `X16`, `X16W`), 256-bit data / 128-bit header / 32-bit prefix per segment, header layout of the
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
| RT-FL-01 | A | after `flr_rcvd_pf_o[f]` the application pulses `flr_completed_pf_i[f]` within 100 ms | 4.3.12 Tbl 78 (P-tile Tbl 49: 100 ms) |
| RT-FL-02 | M | `flr_rcvd_pf_o[f]` is a pulse (not held) `[I: at most 8 cycles; the guide says "pulse-based" without a width]` | 4.3.12 |
| RT-FL-03 | A | `flr_completed_pf_i[f]` is a one-cycle pulse of `slow_clk` `[I: at most 2 coreclkout_hip cycles]` | 4.3.12 |
| RT-FL-04 | A | `[I]` no `flr_completed_pf_i` without an FLR pending | 4.3.12 |

## Open points of the R-tile guide the model resolves (`[I]`)

* The MSI / MSI-X configuration (enable, mask, address, data, MME), MPS and MRRS are read through the Hard IP reconfiguration interface
  (Avalon-MM, 8-bit data, `pX_hip_reconfig_*`, offsets of the endpoint's configuration space; the guide's own offsets (0xB0 / 0x050) differ between
  its examples; the shell serves the offsets of the configuration space the inner core implements and the application walks the capability list).
  The Configuration Intercept Interface (CII) needs per-write events of the configuration engine: not modelled (`cii_req_o` stays low).
* A configuration read through `hip_reconfig` answers `readdatavalid` 4 slow-clock cycles after the accepted read `[I]`.
* The segment in which an RX TLP starts after an idle cycle is the one after the previous TLP's last slot (the guide's Fig. 31 shows starts in segment 1).
* Credits: the TX counters start 128 cycles after the inner link came up (flow-control initialisation); infinite credits (limit 0 of the engine)
  are one `update` with count 0.
