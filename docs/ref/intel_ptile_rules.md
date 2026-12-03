<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon-ST TLP interface rules: Intel P-tile (and R-tile deltas)

Source: Intel/Altera 683059 "P-Tile Avalon Streaming IP for PCI Express User Guide" v26.1.1 (2026-10-07), cited `683059 <section>
[Tbl n]`; R-tile deltas from 683501 "R-Tile Avalon Streaming IP for PCI Express User Guide" v26.1.1 (2026-10-23), cited `683501 ...`.
Ports: `docs/ref/intel_ptile_ports.md`. Executable form: crate `ptile-axis` (`src/check.rs`, catalogue `RULES`); the test
`tests/rules_gate.rs` requires that the IDs in the tables below, the catalogue and the negative tests are the same set.

Who is checked: **A** = the application (user RTL) must do this, a violation is reported against the user's design; **M** = the
hard IP (our model) must do this, a violation is a model bug; **I** = the guide leaves the point open: the checker enforces our
reading and the report says so (an `[I]` finding is a prompt to look, not proof of a user bug). Every rule is evaluated every
`coreclkout_hip` edge. Segments: x16 = 2 (seg 0 = bits [255:0], seg 1 = [511:256]); x8 = 1.

## Packet framing (both directions; `rx_`/`tx_` apply to the output / input of the IP)

| ID | who | rule | source |
|---|---|---|---|
| PT-FR-01 | A+M | `valid[s]` qualifies segment `s` data, `sop[s]`, `eop[s]`; `sop` and `eop` are meaningful only when `valid[s]` is high | 4.4.2 Tbl 52, 4.4.5 Tbl 56 |
| PT-FR-02 | A+M | `sop[s]` is asserted for exactly one cycle per TLP and the segment holding the TLP's first data DW (or its header, for a TLP without data); `hdr`/`tlp_prfx` of segment `s` are valid with `sop[s]` | Tbl 52, Tbl 56 |
| PT-FR-03 | A+M | a TLP's data fills segments in index order within a cycle, then segment 0 of the next cycle; `eop[s]` is in the segment holding its last data DW | 4.4.2 Fig. 17, 4.4.5 Fig. 23 |
| PT-FR-04 | A+M | x16: `sop[1]` (a TLP starting in the upper segment) is allowed only in a cycle where the TLP in progress ends in segment 0 (`eop[0]`), or no TLP is in progress; a TLP never starts in the upper segment while another continues into it | 4.4.5 ("two TLPs ... when an end-of-packet occurs in the lower 256 bits"), 4.4.2 Tbl 52 `rx_st_data_o` |
| PT-FR-05 | A+M | between `sop` and `eop` of a TLP no cycle in which its segment is idle (`valid` low) unless the sink backpressured (TX: `tx_st_ready_o` low that cycle, reported as PT-RD-02 in a ready cycle; RX: `rx_st_ready_i` low at some point in the last 28 cycles, readyAllowance 27) | 4.4.5 Tbl 56 note, 4.4.6 |
| PT-FR-06 | A+M | `empty[s]` (3 bits per segment) is valid only with `eop[s]` and counts the DWs of segment `s` that are ignored, from the most significant end; `8 - empty` is the number of valid DWs of the last data cycle | 4.4.2 Tbl 52 |
| PT-FR-07 | A+M | the number of data DWs of a TLP equals the Length field of its header (no payload for a TLP type without data; Length 0 = 1024 DW); a mismatch is fatal: "results in the TX interface hanging" | 4.4.5 Tbl 56 `tx_st_data_i`, PCIe Base Spec |
| PT-FR-08 | A+M | `tlp_prfx` carries the first end-to-end/local prefix (Fmt in [31:29], Type in [28:24]) and is all zero when the TLP has no prefix | Tbl 52, Tbl 56 |
| PT-FR-09 | A+M | a TLP with no payload (read, non-posted request, Cpl) occupies one segment slot, `sop` and `eop` together; its data DWs are not valid | 4.4.2 Fig. 17 [I: `empty` for such a TLP is not given; we require `eop` in the same cycle as `sop` and do not check `empty`] |
| PT-FR-10 | A | the 3-DW and 4-DW header forms: DW0 at [127:96] of the segment header bus; Fmt/Type must name a TLP type the IP transmits (Mem, I/O, Cfg per mode, Msg, Cpl, AtomicOp); 3-DW header word [31:0] is not examined | 4.4.1, 4.4.5 Tbl 56 [I for bits 31:0] |
| PT-FR-12 | A+M | no `X`/`Z` on `valid`, `sop`, `eop`, `ready` or (while `valid` and `sop`) the header, ever | project rule TL7 |

## Codec facts (known-answer tests in `tests/kat.rs`, not checker rules)

* Data DW byte order: the first byte of a data DW is in bits [7:0] of the DW on the data bus (4.4.1). Header DW order: DW0 in [127:96].
* Credit cost of a TLP: header credits 1 each (prefix and digest included), data credits ceil(DW/4) (a 16-byte unit); P = MWr/Msg, NP = MRd/IO/Cfg/AtomicOp,
  CPL = Cpl/CplD (4.4.4 Tbl 53; 683501 4.3.1.2.1 for the units).
* Header bus placement and `empty` encoding for the TLP shapes the figures show (Fig. 17: 0x7 for a 1-DW tail, 0x1 for a 7-DW tail).

## Ready, latency, backpressure

| ID | who | rule | source |
|---|---|---|---|
| PT-RD-01 | A | TX, readyLatency 3: a cycle `t` is a *ready cycle* iff `tx_st_ready_o` was high at `t-3`; the application drives `valid` only in ready cycles; after a deassertion at `n` it deasserts `valid` by `n+3` | 4.4.5 Tbl 56 `tx_st_ready_o`, 4.4.6 |
| PT-RD-02 | A | TX: a TLP in progress is not interrupted: no idle cycle between `sop` and `eop` in ready cycles (an interruption "may cause the transmission of a TLP with an invalid LCRC" [R-tile 4.3.1.4.1]) | 4.4.6, 683501 4.3.1.4.1 |
| PT-RD-03 | M | RX, readyLatency/readyAllowance 27: after `rx_st_ready_i` falls at `n` the IP may keep sending until `n+27`, and resumes within 27 cycles of reassertion; it does not send at `t` if `rx_st_ready_i` was low throughout `t-27 ..` (the model does not send in a cycle whose ready 27 cycles before was low) | 4.4.2 Tbl 52 `rx_st_ready_i`, 4.4.3 [I: exact edge of the window] |
| PT-RD-04 | M | RX data is held (not dropped) while the application is not ready; no TLP is lost across a ready drop: at the end of a run no RX TLP is still open (sop without eop) | 4.4.3 |
| PT-RD-05 | M | `tx_st_ready_o` is low (a) while the LTSSM is not ready (link not up), (b) when credits do not allow the next TLP, (c) while internally generated TLPs are sent, (d) when the TX FIFO is full | 4.4.5 Tbl 56 `tx_st_ready_o` |
| PT-RD-06 | M | no TLP is accepted (no ready cycle) before `reset_status_n` is high and the link is up | 4.2.2.1 Tbl 48, 4.5 Tbl 61 [I: link-up vs reset order] |

## Sideband on the RX interface (EP)

| ID | who | rule | source |
|---|---|---|---|
| PT-RX-01 | M | `bar_range` (3 bits per segment) is valid with `sop & valid`; 000..101 = memory BAR0..5, 110 = I/O BAR, 111 = expansion ROM; a request that matches no BAR is not delivered | Tbl 52 |
| PT-RX-02 | M | `func_num`, `vf_active`, (`vf_num` with `vf_active`) are valid with `sop`; for a completion they name the requester's function | Tbl 52 |
| PT-RX-03 | M | a Type-0 configuration request is serviced inside the IP and not delivered (EP, no bypass) | 2.2, 3.3 [I: stated by the guide as architecture, not as a port rule] |
| PT-RX-04 | M | RX payload length (completions included) never exceeds the configured Max Payload Size | PCIe Base Spec, `tl_cfg` 0x00 [2:0] |

## Flow control and credits

| ID | who | rule | source |
|---|---|---|---|
| PT-CR-01 | M | while the link is up, `tx_cdts_limit_o` for a given type (`tx_cdts_limit_tdm_idx_o`) only ever increments (modulo 2^16, header types modulo 2^12); a new link restarts the counters | 4.4.7 Tbl 57 |
| PT-CR-02 | M | for header types only the low 12 bits of `tx_cdts_limit_o` are valid; encodings 011 and 111 of `tx_cdts_limit_tdm_idx_o` are reserved and never driven | Tbl 57 |
| PT-CR-03 | M | when the partner advertises infinite Completion credits (configurable in the checker: the Rust root-complex engine advertises finite ones), the initial limit is the infinite encoding: infinite Completion credits are advertised as a Completion header value 0xFFF and Completion data 0xFFFF in the initial limit | Tbl 57 |
| PT-CR-04 | M | every type is reported at least once per TDM round while the link is up (the TDM visits all of 000,001,010,100,101,110) | 4.4.7 Fig. 27 [I: the period is not given] |
| PT-CR-05 | A | the application never lets `credits consumed` (the credit units of the TLPs it sent, plus the IP's own TLPs) exceed the advertised limit by more than the IP's TX FIFO can absorb: the hard IP stalls with `tx_st_ready_o` low; a TLP accepted without credits is a model bug | 4.4.5 Tbl 56, Tbl 57 |
| PT-CR-06 | A | `rx_buffer_limit_i` (when the RX flow control interface is used) only increments modulo 4096 and its initial value is at most 2048; `rx_buffer_limit_tdm_idx_i` never uses 11 | 4.4.4 Tbl 55 |
| PT-CR-07 | A | with infinite Completion credits advertised (EP), the application keeps outstanding non-posted requests within the Completion buffer sizes | 4.4.8.1 Tbl 59 [I: a request-side bound, checked as outstanding NP header credits <= Tbl 59 depth] |

## Header, identification and tags

| ID | who | rule | source |
|---|---|---|---|
| PT-ID-01 | A | `tx_st_hdr_i[82:80]` is a function number of an enabled PF; `[83]` (vf_active) is 0 when SR-IOV is off; the IP replaces the ID field | Tbl 56 `tx_st_hdr_i` |
| PT-ID-02 | A | non-posted requests use tags unique among the outstanding ones (all PFs and VFs share one tag space); 8-bit tags 0..255 unless the 10-bit tag capability (Port 0) is used with tags 256..767 | 4.4.8 Tbl 58 |
| PT-ID-03 | A | a TLP's payload (completions included) does not exceed Max Payload Size (`tl_cfg` 0x00 [2:0]) and a Memory Read / Locked Read request does not exceed Max Read Request Size ([5:3]) | PCIe Base 6.0 2.2.2, 2.2.7.1, 2.3.1.1; Tbl 74 |
| PT-ID-04 | M | completions delivered to the application match an outstanding request's tag or are delivered as unexpected (the IP does not track tags: the application owns the Completion table) | 4.4.8 [I] |

## TX error nullification

| ID | who | rule | source |
|---|---|---|---|
| PT-TE-01 | A | `tx_st_err_i[s]` is asserted only together with `eop[s]` and `valid[s]`; the packet is then nullified | Tbl 56 `tx_st_err_i` |

## Interrupts, configuration output, status, reset

| ID | who | rule | source |
|---|---|---|---|
| PT-IN-01 | A | `app_int_i[f]` is held for at least 8 `coreclkout_hip` cycles; a rising edge is an Assert_INTx, a falling edge a Deassert_INTx of PF `f` | 4.6.1 Tbl 62 |
| PT-IN-02 | A | MSI and legacy interrupts are mutually exclusive: the application issues an MSI MWr only when `tl_cfg` MSI enable (0x0C bit 0) is set and the vector is within Multiple Message Enable; INTx only with MSI disabled | 4.6, 4.6.2 |
| PT-IN-03 | A | an MSI-X or MSI memory write is a single-DW MWr, 3-DW header when the upper address is 0, else 4-DW | 4.6.2, 4.6.3.1 |
| PT-IN-04 | A | an MSI write's data equals the base data (`tl_cfg` 0x0D) outside the low Multiple Message Enable bits (`tl_cfg` 0x0C [4:2]); the vector in those bits is below 2^MME | 4.6.2, PCI Local Bus MSI |
| PT-ID-05 | M | a completion delivered for a 10-bit tag request carries the T9/T8 bits of its request (the low 8 bits alone do not identify it) | 4.4.8 |
| PT-ID-06 | A | `[I]` T9/T8 of a request are set only while `p0_10bits_tag_req_en_o[0]` is high (Device Control 2 bit 12); valid 10-bit tags are 256..767 | 4.4.8 Tbl 58 |
| PT-CF-01 | M | `tl_cfg_func_o` steps through the enabled PFs; `tl_cfg_ctl_o` carries the register selected by `tl_cfg_add_o` (Tbl 74) for that function, and the full set 0x00..0x1D of one PF is driven before the next | 4.10 Tbl 73/74, Fig. 40 [I: order and period] |
| PT-CF-02 | M | `tl_cfg` values are valid encodings: Max Payload / Max Read Request <= 5 (4096 B), link speed one-hot Gen1..4 (0x05), link width 1/2/4/8/16 (0x1C); they reflect the configuration space (checked against the model's own configuration space by the shell test, not by the checker) | 4.10 Tbl 74 |
| PT-ST-01 | M | `link_up_o` implies `dl_up_o` implies LTSSM state S_L0 (0x11) or a recovery state; `reset_status_n` is low until `pin_perst_n` is released | 4.5 Tbl 61, 4.2.2.1 Tbl 48 [I for the implication of link_up] |
| PT-ST-02 | M | `dl_timer_update_o` pulses when link speed, link width or Max Payload Size changes | 4.10 Tbl 75 |
| PT-FL-01 | A | after `flr_rcvd_pf_o[f]` the application asserts `flr_completed_pf_i[f]` within 100 ms | 4.2.2.2 Tbl 49 |
| PT-FL-02 | M | `flr_rcvd_pf_o[f]` stays high until `flr_completed_pf_i[f]` | Tbl 49 |
| PT-FL-03 | A | `flr_completed_pf_i[f]` is a one-cycle pulse | 4.2.2.2 Tbl 49 ("A one-cycle pulse on any bit") |
| PT-FL-04 | M | `flr_rcvd_pf_o[f]` falls within 1024 cycles after the `flr_completed_pf_i[f]` pulse; the guide says it stays high "until" the pulse and gives no figure [I] | Tbl 49 |
| PT-ER-01 | A | `app_err_hdr_i` carries header DW0..3 then the prefix in the four cycles after `app_err_valid_i`; the cycle of `app_err_valid_i` has `app_err_info_i` and `app_err_func_num_i` valid | 4.7 Tbl 67 |

## SR-IOV: virtual functions (683059 3.2.1, 4.2.2.2 Tbl 49, 4.4.2 Tbl 52, 4.4.5 Tbl 56)

The VF fields: RX `rx_st_func_num_o` = the PF, `rx_st_vf_active_o` = 1 and `rx_st_vf_num_o` = the VF number within that PF; TX `tx_st_hdr_i[95:84]` =
`vf_num`, `[83]` = `vf_active`, `[82:80]` = the PF (the example of 3.2.1.2: "VF3 of PF1": `func_num` 1, `vf_num` 3, `vf_active` 1). `[I]` The guide does not say
whether `vf_num` counts from 0 or 1 within the PF; the 11-bit field holds 2048 values and the guide's maximum is 2K VFs per endpoint, so we number from 0.
`[I]` The VF configuration space is not visible on `tl_cfg`; the application learns a VF's bus-master / MSI-X state from the CII (rules in the CII section) or the
Hard IP reconfiguration interface.

| ID | who | rule | source |
|---|---|---|---|
| PT-VF-01 | A | a TX header with `vf_active` names a VF number below TotalVFs of the PF in `func_num` (SR-IOV on, an enabled PF) | 4.4.5 Tbl 56, 3.2.1.2 |
| PT-VF-02 | A | `[I]` the VF a TX TLP names is enabled (PF's VF Enable set and the VF below NumVFs): a function that does not exist cannot send | 3.2.1.2 "VF configuration space implemented in P-tile logic" |
| PT-VF-03 | M | an RX TLP with `vf_active` names an enabled VF of the PF in `func_num` | 4.4.2 Tbl 52 |
| PT-VF-04 | M | a completion delivered to the application carries the function (PF, `vf_active`, VF number) that sent the request; all PFs and VFs share one tag space | 4.4.2 Tbl 52, 4.4.8 |
| PT-FL-05 | M | `flr_rcvd_vf_o` is a one-cycle pulse and `flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o` name an existing VF | 4.2.2.2 Tbl 49 |
| PT-FL-06 | A | after `flr_rcvd_vf_o` the application pulses `flr_completed_vf_i` within 100 ms | 4.2.2.2 Tbl 49 |
| PT-FL-07 | A | `flr_completed_vf_i` is a one-cycle pulse with `flr_completed_pf_num_i` / `flr_completed_vf_num_i` naming the VF whose FLR is pending | 4.2.2.2 Tbl 49 |
| PT-FL-08 | M | `[I]` between the FLR notification of a function and the application's completion the IP delivers no TLP for it (posted requests discarded, non-posted answered Unsupported Request, completions discarded as unexpected); the checker allows 64 cycles for TLPs already queued | 3.2.1.4 |

## Port bifurcation: 2x8 and 4x4 (683059 2.1, 3.1 Tbl 12, 4.1, 4.4 Tbl 51, 4.4.8 Tbl 58 / 59)

Every port of a bifurcated IP is a complete, independent interface `p<n>_...` (own Avalon-ST, link, configuration space, FLR, interrupts, reset status); the clock
`coreclkout_hip`, `refclk`, `pin_perst_n`, `ninit_done` and the serial lanes are shared (F.2 Constraint 1: all ports on the clock domain of Port 0). Port 0 of a 2x8 is the x16
core running x8 (one 256-bit segment); Port 1 is the x8 core. `[I]` The guide offers the x4 ports (4x4) in Root Port mode only (Tbl 45, Tbl 51 note): the shell instantiates them
as endpoints with the Port 0 EP sideband (a model extension). An x4 port carries 128-bit data, 128-bit header, 32-bit prefix; `[I]` `rx_st_empty_o` is 2 bits there.

| ID | who | rule | source |
|---|---|---|---|
| PT-MP-01 | A | a port other than Port 0 has no 10-bit tag requester: its non-posted requests use tags 0..255 (T9 / T8 clear); Port 0's tags are checked by PT-ID-02 / PT-ID-06 | 4.4.8 Tbl 58 |
| PT-MP-02 | M | the negotiated link width a port reports in `tl_cfg` 0x1C does not exceed the lanes of the port (x8 ports 8, x4 ports 4) | 3.1 Tbl 12, 4.10 Tbl 74 |

## Configuration intercept interface (683059 4.11 Tbl 76, Fig. 41; EP only, optional)

The CII lets the application see a configuration request when it reaches the controller, delay it (`cii_halt_i`) and replace the data of a write or of a read's completion
(`cii_override_en_i` / `cii_override_din_i`). Addresses 0xD00..0xFFF (the Intel VSEC) are mapped to it. `[I]` The guide gives Fig. 41 (a waveform without numbers) and "cii_req can
be deasserted many cycles after the deassertion of cii_halt": the model holds `cii_req_o` at least 6 cycles, releases it once `cii_halt_i` was low 3 cycles in a row, takes the override of
the last cycle `cii_req_o` is high, and leaves 2 cycles between requests (`CII_MIN`, `CII_LAT`, `CII_GAP`). Reads are shown too (`cii_wr_o` low). Not shown (guide note): PF AER
Uncorrectable Error Mask / Severity writes and a few reads; the shell shows them all.

| ID | who | rule | source |
|---|---|---|---|
| PT-CI-01 | M | the `cii_*` fields (first_be, func, vf_active, vf_num, wr, addr, dout) are valid and stable while `cii_req_o` is high and zero while it is low | 4.11 Tbl 76 |
| PT-CI-02 | M | `cii_req_o` is high at least 6 cycles and falls only once `cii_halt_i` has been low for 3 consecutive cycles | 4.11, Fig. 41 [I: the numbers] |
| PT-CI-03 | M | `cii_func_num_o` names an enabled PF; `cii_wr_vf_active_o` only with SR-IOV and `cii_vf_num_o` below that PF's VFs | 4.11 Tbl 76 |
| PT-CI-04 | A | `cii_halt_i` is not held longer than the limit (the configuration request would be hung; default 100000 cycles) | 4.11 [I: the limit] |
| PT-CI-05 | A | `cii_override_en_i` only while `cii_req_o` is high (two idle cycles of grace for an application that registers it) | 4.11 Tbl 76 |
| PT-CI-06 | M | two requests are separated by at least 2 cycles with `cii_req_o` low | 4.11 [I] |

## TLP rules of the PCI Express Base Specification (both directions; section numbers of Revision 6.0, Non-Flit Mode)

Shared with the R-tile checker through `pcie4_axis::tlprules`. Requests are checked on the interface that carries them (TX from the application, RX from the
link partner); a completion is matched to its request by 10-bit tag (completions the application receives) or Requester ID and tag (completions it sends).
Completions without a request seen on the interface are not reported here (unexpected completions are PT-ID-04).

| ID | who | rule | source |
|---|---|---|---|
| PT-TL-01 | AM | byte enables of a Memory (or locked) Read/Write request: Last DW BE is 0000b for a 1-DW request and neither BE is 0000b for a longer one; the enabled bytes are contiguous for any request of 3 DW or more and for a 2-DW request that is not QW aligned (not checked for a read with TH set: the BE bits carry ST) | PCIe Base 6.0 2.2.5.1 |
| PT-TL-02 | AM | a Memory/AtomicOp request does not cross a 4 KB boundary (Address + 4 x Length), and a request below 4 GB uses the 32-bit (3-DW) format | PCIe Base 6.0 2.2.7.1, 2.2.4.1 |
| PT-TL-03 | AM | I/O and Configuration requests: Length 1, Last DW BE 0000b, TC 0, Attr[1:0] 00b, 3-DW header | PCIe Base 6.0 2.2.7.1 |
| PT-TL-04 | AM | AtomicOp Length is an architected operand size (FetchAdd/Swap 1 or 2 DW, CAS 2, 4 or 8 DW) and the address is naturally aligned to the operand (CAS: half the Length) | PCIe Base 6.0 2.2.7.1 Tbl 2-15 |
| PT-TL-05 | AM | Message requests with a fixed definition (INTx, PM, error, Unlock, Set_Slot_Power_Limit, LTR, OBFF): TC 0, the code's routing r[2:0], no payload (Set_Slot_Power_Limit exactly 1 DW), 4-DW header | PCIe Base 6.0 2.2.8, Tbl 2-21/2-23/2-24/2-26/2-27/2-33 |
| PT-TL-06 | AM | completion header fields on their own: Completion Status is one of 000 SC, 001 UR, 010 RRS, 100 CA; BCM is 0; a successful completion without data has Byte Count 4 and Lower Address 0 | PCIe Base 6.0 2.2.9.1 Tbl 2-37 |
| PT-TL-07 | AM | Split Completions of a read: Byte Count is the previous completion's minus the bytes it carried, Lower Address is the next byte address, the Length of the final completion covers Lower Address[1:0] plus the remaining bytes, and every non-final completion ends on an RCB boundary (CheckCfg `rcb`, default 64 B) | PCIe Base 6.0 2.3.1.1 |
| PT-TL-08 | AM | the first completion of a request seen on the interface matches it: TC and Attr[1:0] equal; Byte Count and Lower Address as Tables 2-40 / 2-41 (Memory Read), 4 and 0 (I/O, Configuration), operand size (AtomicOp); data only for reads and AtomicOps, exactly 1 DW for an I/O or Configuration read | PCIe Base 6.0 2.2.9.1, 2.3.1, 2.3.1.1 |

## Root Port mode (the 4x4 bifurcation, guide Tbl 10: Configuration Mode 2 "RP/BP")

In Root Port mode the user's logic is the root port: it sends configuration requests, memory requests to the device's BARs and completions of the device's
upstream requests; the IP model is the device behind it. The endpoint rules about functions, VFs, interrupts and FLR have nothing to check (the ports are absent). The
Root Port's own configuration space is what the application reaches through the Hard IP reconfiguration interface (Type 1 header, `[I]` byte addresses as the
configuration space offsets) and `tl_cfg_*` reports. `PT-ID-02` / `PT-ID-04` also cover the configuration requests of the root port (their completions come back
with the tag).

| ID | who | rule | source |
|---|---|---|---|
| PT-RP-01 | A | in Root Port mode the requester / completer ID field of a TX header (`tx_st_hdr_i[95:80]`) is 0: the IP supplies the Root Port's ID | 4.4 Tbl 56 (R-tile 683501 4.3.1.4 spells it out for RP: "must be set to 0x0") |
| PT-RP-02 | A | `[I]` a Type 0 configuration request is for the bus below the Root Port: the bus number of its Completer ID equals the Secondary Bus Number the application programmed (Type 1 header 0x19) | B (Root Port enumeration), 4.12 |
| PT-RP-03 | A | `[I]` a memory request goes downstream only inside the Root Port's Memory Base / Limit window (Type 1 header 0x20 / 0x22, bits 31:20) | B (Root Port enumeration) |
| PT-HP-01 | A | `[I]` Root Port: a hot plug event (Slot Status bit set, Slot Control enable and Hot-Plug Interrupt Enable set) that raises `int_status_o` is serviced: the application writes the Slot Status register through `hip_reconfig` within 5000 cycles of the line rising | 4.6.1 Tbl 62, 4.8 Tbl 70 |
| PT-AE-01 | A | `[I]` Root Port: an AER root error (Root Error Status bit set, its Root Error Command enable set) that raises `int_status_o` is serviced: the application writes a status register through `hip_reconfig` within 5000 cycles of the line rising | 4.6.1 Tbl 62 ("The source of the interrupt will be logged in the Root Port Interrupt Status registers") |
| PT-BP-01 | A | `[I]` TLP Bypass: a Type 0 / Type 1 Configuration request the IP forwarded to the application is answered by a Completion (same requester ID and tag) within 20000 cycles: "Application logic has the responsibility to respond with a Completion TLP ..." (3.3.4.1). In TLP Bypass the function / VF / tag / Max Payload Size / Root Port ID rules are not applied to what the application sends ("In the TLP bypass mode, there is no restriction on the tag allocation since the P-Tile PCIe Hard IP does not do any tag management", 4.4.8) | 3.3.4.1, 4.4.8 |
| PT-BP-02 | M | TLP Bypass receive filter: a TLP that Appendix D does not forward to the application never reaches the RX interface (a malformed TLP: "ALL TLPs received by the IP are transmitted to the application through the RX streaming interface (except Malformed TLPs)"; the types the table marks "No" for this port: the same table as the R-tile's, Tbl 151 / 152), and a TLP the link partner never sent does not either | 3.3.4.3, 3.3.4.4, Appendix D Tbl 151 / 152 (`docs/ref/intel_bypass_forwarding.md`) |
| PT-BP-03 | M | TLP Bypass receive filter: every TLP Appendix D forwards reaches the RX interface, once, in order, with its payload, within 20000 cycles (poisoned TLPs, ECRC errors, mismatches and the Completion statuses UR / CA / CRS are forwarded); a TLP that is overtaken, lost or altered is a violation; a (type, routing, corruption) the table does not list is forwarded `[I]` | 3.3.4.3, Appendix D |
| PT-BP-04 | M | `[I]` TLP Bypass error reporting: a malformed TLP (dropped) and, with Strip ECRC, an ECRC error set their `TLPBYPASS_ERR_STATUS` bit (`cfg_mlf_tlp_err_sts` [15], `cfg_ecrc_err_sts` [0], 0x104190) and pulse `serr_out_o` within 200 cycles when the `TLPBYPASS_ERR_EN` bit (0x104194) is set ("In TLP Bypass mode, a malformed TLP is dropped in the P-Tile IP for PCIe and its event is logged in the AER capability registers. P-Tile also notifies you of this event by asserting the serr_out_o signal"; Tbl 67 "BP mode: The transaction layer or data link layer errors detected by the Hard IP core trigger this signal") | 3.3.4.4, Tbl 42 / 43, 4.7 Tbl 67 |
| PT-BP-05 | M | TLP Bypass error reporting: `serr_out_o` is pulsed and a `TLPBYPASS_ERR_STATUS` bit is set only for an error that happened and whose enable bit was set ("When this feature is disabled, the TLPBYPASS_ERR_ STATUS bits associated with an error are not set when the error is detected"); no spurious pulse | Tbl 42, 4.7 Tbl 67 |
| PT-BP-06 | M | TLP Bypass with Strip ECRC ("Strip off the ECRC field from the TLP payload when the TD bit is set. Note that this option is only available in the TLP-Bypass mode"): the digest of a received TLP with TD set is removed from the payload that reaches the application; the IP checks it (the `cfg_ecrc_err_sts` status of the Lite space: PT-BP-04) `[I]` and still forwards the TLP (Appendix D) | 5.2 Configuration, Debug and Extension parameters, 3.3.4.5, Appendix D |
| PT-BP-07 | M | TLP Bypass without Strip ECRC: the digest stays in the payload (one more data DW after the Length DWs: PT-FR-07 counts it) and is not checked ("In TLP bypass mode, the ECRC is not generated or stripped by the P-Tile Avalon-ST IP for PCIe"; "the PCIe Hard IP does not generate/check the ECRC and will not remove it if the received TLP has the ECRC") | 3.3.4.5, 3.3.1 |
| PT-BP-08 | A | `[I]` TLP Bypass Upstream write-back: a forwarded Configuration write to a register of the Lite configuration space (Power Management Control / Status Power State, PCI Express Link Control, the AER error status, mask and severity registers; the R-tile guide's Tbl 45 lists them, the P-tile guide has the "Lite" space behind the User Avalon-MM interface, 3.3.3) is followed within 5000 cycles by a write of every byte it wrote through that interface | 3.3.3 |
| PT-BP-09 | A | `[I]` TLP Bypass Upstream: a low power Power State is not written back into the Lite space before the Completion of the Configuration write that set it has been sent ("The application needs to prevent link programming side effects such as writing into low-power states before sending the Completion associated with the request") | 3.3.4.1 |
| PT-BP-10 | M | `[I]` TLP Bypass: `rx_st_tlp_abort_o` (x16: one bit per segment) is asserted, valid with `rx_st_valid_o`, for a forwarded TLP whose digest failed the check (Strip ECRC on) and for no other TLP: "It indicates to the application logic to drop a TLP because of an ECRC error. Application logic should not expect the TLP to be replayed. By default, the PCIe Hard IP drops errored TLPs. However, while in TLP Bypass mode, errored TLPs are forwarded to the RX packet interface" (the row does not say which ECRC check raises it: the model raises it for the ECRC error of PT-BP-04 / 06) | 4.4 Tbl 52 `rx_st_tlp_abort_o` |
| PT-PA-02 | M | `rx_par_err_o` (byte parity ports enabled) is never asserted: "Asserted for a single cycle to indicate that a parity error was detected in a TLP at the input of the RX buffer ... If this error occurs, you must reset the Hard IP because parity errors can leave the Hard IP in an unknown state" | 4.4.5 Tbl 56 |
| PT-PA-01 | A | with the byte parity ports enabled (`parity_enabled`) the parity the application drives on `tx_st_data_par_i` / `tx_st_hdr_par_i` / `tx_st_tlp_prfx_par_i` is the parity (the XOR, `[I]` even) of the byte it covers, one bit per byte of the whole bus | 4.4.5 Tbl 56 |

## R-tile deltas (683501 v26.1.1): interface differences that make an R-tile shell a different shape

Not implemented as a shell (gap); recorded so a later shell does not guess. All from `4.3.1` unless noted.

* Up to four segments (`pX_rx_stN_*`, `pX_tx_stN_*`, N = 0..3), 256-bit data, 128-bit header, 32-bit prefix each; x16 Gen3..5 double-width
  mode = 1024-bit data. Per segment separate `hvalid`, `dvalid`, `pvalid` instead of one `valid` ("header valid ORed with data valid is the
  P-tile compatible valid", 4.3.1.1); a TLP's header may be sent while the previous TLP's data is still going (pipelined hdr/prefix/data).
* RX `pX_rx_st_ready_i` must be tied high; RX flow control is by the credit interface only. TX ready latency: `valid` must drop within
  16 cycles of `tx_st_ready_o` falling (4.3.1.4); when it rises with a TLP suspended `valid` returns within 1 cycle.
* Credits are an init/ack/update handshake per direction and per header/data type (`*_hcrdt_update/_cnt/_init/_init_ack`, `*_dcrdt_*`,
  4.3.1.2.2-4.3.1.2.5): sink asserts `init`, source acks, sink sends `update` with `cnt` (headers <= 3 per cycle, data <= 15), deasserts
  `init` at least 2 cycles after the last `update`; infinite = an `update` with count 0 during init. Header credit = header + 1 DW prefix +
  digest; data credit = 16 bytes. There is no cumulative-limit bus.
* TX sop only in segment 0 or 2 (x16 double-width, Tbl 59); a TX TLP shorter than a segment ends in the segment where it began. RX can start a
  TLP in any segment, at most three SOPs per cycle (Tbl 57). TX requester/completer ID: EP: the IP supplies it; RP: must be 0.
* No `tl_cfg` (4.3.1 note at "Configuration Intercept Interface"): MSI/MSI-X configuration is read through the Hard IP reconfiguration
  interface or the Configuration Intercept Interface; legacy INTx has `pX_app_int_ready_o`, MSI pending bits have `pX_msi_pnd_ready_o`; interrupt,
  PM and status ports run on `slow_clk`. Header can be little endian (GUI "PCIe Header format" off, 4.3.1.1).
* 10-bit tags: Port 0 up to 768 outstanding (256..1023); Ports 1..3 up to 512 (256..768) (4.3.1.5).
