<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon-ST TLP interface rules: Intel F-tile

Source: Intel/Altera 683140 "F-Tile Avalon Streaming IP for PCI Express User Guide" (UG-20331, 2026.10.08, Quartus Prime Design Suite 25.3), cited by table /
figure number and, where the guide's headings are unnumbered, by heading (`Tbl 5-8`, `Fig. 3-26`, "Tag Allocation"); the local text copy is
`/mnt/ssd/carc-models-specs/vendor-new/F-Tile-Avalon-ST-IP-for-PCIe-UG-683140.txt`. The F-tile's Avalon-ST interface is the P-tile's (`intel_ptile_rules.md`): the
rule set is the P-tile's, each rule re-verified against the F-tile text, with the differences listed at the end ("Differences from the P-tile"). Version history of every
rule: `docs/ref/pcie-versions.md` (the guide has one revision on disk; its own revision history is summarised in `docs/design/ftile-shell.md`).
Ports: `docs/ref/intel_ftile_ports.md`. Executable form: crate `ftile-axis` (`src/check.rs`, catalogue `RULES`); the test
`tests/rules_gate.rs` requires that the IDs in the tables below, the catalogue and the negative tests are the same set.

Who is checked: **A** = the application (user RTL) must do this, a violation is reported against the user's design; **M** = the
hard IP (our model) must do this, a violation is a model bug; **I** = the guide leaves the point open: the checker enforces our
reading and the report says so (an `[I]` finding is a prompt to look, not proof of a user bug). Every rule is evaluated every
`coreclkout_hip` edge. Segments: x16 = 2 (seg 0 = bits [255:0], seg 1 = [511:256]); x8 = 1; x4 = 1 (128-bit data).

## Packet framing (both directions; `rx_`/`tx_` apply to the output / input of the IP)

| ID | who | rule | source |
|---|---|---|---|
| FT-FR-01 | A+M | `valid[s]` qualifies segment `s` data, `sop[s]`, `eop[s]`; `sop` and `eop` are meaningful only when `valid[s]` is high | Tbl 5-6 `rx_st_sop_o` / `rx_st_eop_o` ("in conjunction with the corresponding bit of rx_st_valid_o"), Tbl 5-8 `tx_st_sop_i` / `tx_st_eop_i` / `tx_st_valid_i` |
| FT-FR-02 | A+M | `sop[s]` is asserted for exactly one cycle per TLP and the segment holding the TLP's first data DW (or its header, for a TLP without data); `hdr`/`tlp_prfx` of segment `s` are valid with `sop[s]` | Tbl 5-8 `tx_st_sop_i` ("asserted for one clock cycle per each TLP", qualifies `tx_st_hdr_i` and `tx_st_tlp_prfx_i`), Tbl 5-6 `rx_st_tlp_prfx_o` (valid with `rx_st_sop_o`) |
| FT-FR-03 | A+M | a TLP's data fills segments in index order within a cycle, then segment 0 of the next cycle; `eop[s]` is in the segment holding its last data DW | Fig. 3-17 / 3-23 (x16), Fig. 3-18 / 3-24 (x8) |
| FT-FR-04 | A+M | x16: `sop[1]` (a TLP starting in the upper segment) is allowed only in a cycle where the TLP in progress ends in segment 0 (`eop[0]`), or no TLP is in progress; a TLP never starts in the upper segment while another continues into it | Tbl 5-6 `rx_st_data_o` (Port 0: "TLP with an end-of-packet at the lower 256 bits is allowed to have start-of-packet at the upper 256 bits"), Avalon-ST TX ("multiple TLPs per cycle only when an end-of-packet cycle occurs in the lower 256 bits") |
| FT-FR-05 | A+M | between `sop` and `eop` of a TLP no cycle in which its segment is idle (`valid` low) unless the sink backpressured (TX: `tx_st_ready_o` low that cycle, reported as FT-RD-02 in a ready cycle; RX: `rx_st_ready_i` low at some point in the last 28 cycles, readyAllowance 27) | Tbl 5-8 `tx_st_data_i` / `tx_st_valid_i` notes ("no Idle cycle between the tx_st_sop_i and tx_st_eop_i cycles unless there is backpressure"), Fig. 3-26 text, Fig. 3-20 note |
| FT-FR-06 | A+M | `empty[s]` (3 bits per segment) is valid only with `eop[s]` and counts the DWs of segment `s` that are ignored, from the most significant end; `8 - empty` is the number of valid DWs of the last data cycle | Tbl 5-6 `rx_st_empty_o` ("not valid when the rx_st_eop_o signals are not asserted"), Tbl 5-2 (`p`; 2 bits in the x4 configurations), Fig. 3-17 / 3-18 / 3-19 |
| FT-FR-07 | A+M | the number of data DWs of a TLP equals the Length field of its header (no payload for a TLP type without data; Length 0 = 1024 DW); a mismatch is fatal: "results in the TX interface hanging" | Tbl 5-8 `tx_st_data_i` ("Issuing a packet with an incorrect number of data cycles results in the TX interface hanging"), PCIe Base 6.0 2.2.2 |
| FT-FR-08 | A+M | `tlp_prfx` carries the first end-to-end/local prefix (Fmt in [31:29], Type in [28:24]) and is all zero when the TLP has no prefix | Tbl 5-6 `rx_st_tlp_prfx_o`, Tbl 5-8 `tx_st_tlp_prfx_i` ("If no prefix is present ... all zeros") |
| FT-FR-09 | A+M | a TLP with no payload (read, non-posted request, Cpl) occupies one segment slot, `sop` and `eop` together; its data DWs are not valid | Fig. 3-17 `[I]` |
| FT-FR-10 | A | the 3-DW and 4-DW header forms: DW0 at [127:96] of the segment header bus; Fmt/Type must name a TLP type the IP transmits (Mem, I/O, Cfg per mode, Msg, Cpl, AtomicOp); 3-DW header word [31:0] is not examined | Fig. 3-15 / 3-16, Tbl 5-8 `tx_st_hdr_i` `[I for bits 31:0]` |
| FT-FR-11 | A | `tx_st_hdr_i[127]` of the segment of a TX TLP is 0 (the reserved top bit of DW0; "tx_st_hdr_sn[127]: must be set to 0") | SR-IOV Implementation (BDF Assignment) |
| FT-FR-12 | A+M | no `X`/`Z` on `valid`, `sop`, `eop`, `ready` or (while `valid` and `sop`) the header, ever | project rule TL7 |

## Codec facts (known-answer tests in `tests/kat.rs`, not checker rules)

* Data DW byte order: the first byte of a data DW is in bits [7:0] of the DW on the data bus (Fig. 3-16). Header DW order: DW0 in [127:96].
* Credit cost of a TLP: header credits 1 each (prefix and digest included), data credits ceil(DW/4) (a 16-byte unit); P = MWr/Msg, NP = MRd/IO/Cfg/AtomicOp,
  CPL = Cpl/CplD (Tbl 3-6; Tbl 3-7 for the credit units advertised).
* Header bus placement and `empty` encoding for the TLP shapes the figures show (Fig. 3-17: 0x1 for a 7-DW tail, 0x7 for a 1-DW tail).

## Ready, latency, backpressure

| ID | who | rule | source |
|---|---|---|---|
| FT-RD-01 | A | TX, readyLatency 3: a cycle `t` is a *ready cycle* iff `tx_st_ready_o` was high at `t-3`; the application drives `valid` only in ready cycles; after a deassertion at `n` it deasserts `valid` by `n+3` | Tbl 5-8 `tx_st_ready_o` ("The readyLatency is three cycles"), Fig. 3-26 ("deasserts tx_st_valid_i within three clock cycles after tx_st_ready_o is deasserted") |
| FT-RD-02 | A | TX: a TLP in progress is not interrupted: no idle cycle between `sop` and `eop` in ready cycles (an interruption "may cause the transmission of a TLP with an invalid LCRC" [R-tile 4.3.1.4.1]) | Avalon-ST TX ("Transmission of a packet must be uninterrupted when tx_st_ready_o is asserted"), Fig. 3-26 text ("must not deassert tx_st_valid_i between tx_st_sop_i and tx_st_eop_i on a ready cycle") |
| FT-RD-03 | M | RX, readyLatency/readyAllowance 27: after `rx_st_ready_i` falls at `n` the IP may keep sending until `n+27`, and resumes within 27 cycles of reassertion; it does not send at `t` if `rx_st_ready_i` was low throughout `t-27 ..` (the model does not send in a cycle whose ready 27 cycles before was low) | Tbl 5-6 `rx_st_ready_i` ("The readyLatency is 27 cycles"), Fig. 3-20 `[I: exact edge of the window]` |
| FT-RD-04 | M | RX data is held (not dropped) while the application is not ready; no TLP is lost across a ready drop: at the end of a run no RX TLP is still open (sop without eop) | Fig. 3-20 note ("rx_st_data_o is held until the application is able to accept it") |
| FT-RD-05 | M | `tx_st_ready_o` is low (a) while the LTSSM is not ready (link not up), (b) when credits do not allow the next TLP, (c) while internally generated TLPs are sent, (d) when the TX FIFO is full | Tbl 5-8 `tx_st_ready_o` ("can be deasserted in the following conditions": LTSSM not ready, a Retry in progress, not enough credits, internally generated TLPs, TX FIFO full) |
| FT-RD-06 | M | no TLP is accepted (no ready cycle) before `reset_status_n` is high and the link is up | Tbl 5-4 `reset_status_n`, Tbl 5-12 `[I: link-up vs reset order]` |

## Sideband on the RX interface (EP)

| ID | who | rule | source |
|---|---|---|---|
| FT-RX-01 | M | `bar_range` (3 bits per segment) is valid with `sop & valid`; 000..101 = memory BAR0..5, 110 = I/O BAR, 111 = expansion ROM; a request that matches no BAR is not delivered | Tbl 5-6 `rx_st_bar_range_o` |
| FT-RX-02 | M | `func_num`, `vf_active`, (`vf_num` with `vf_active`) are valid with `sop`; for a completion they name the requester's function | Tbl 5-6 `rx_st_func_num_o` / `rx_st_vf_active_o` / `rx_st_vf_num_o` ("For a completion TLP, these bits specify the VF number of the requester") |
| FT-RX-03 | M | a Type-0 configuration request is serviced inside the IP and not delivered (EP, no bypass) | Hard IP Reconfiguration Interface / Configuration TLP (only TLP Bypass "forwards any received Type0/1 Configuration TLP") `[I]` |
| FT-RX-04 | M | RX payload length (completions included) never exceeds the configured Max Payload Size | PCIe Base 6.0 2.2.2, Tbl 3-14 address 0x00 [2:0] |

## Flow control and credits

| ID | who | rule | source |
|---|---|---|---|
| FT-CR-01 | M | while the link is up, `tx_cdts_limit_o` for a given type (`tx_cdts_limit_tdm_idx_o`) only ever increments (modulo 2^16, header types modulo 2^12); a new link restarts the counters | Tbl 5-9 `tx_cdts_limit_o` ("The value of these signals always increments and rolls over"), Fig. 3-27 / 3-28 |
| FT-CR-02 | M | for header types only the low 12 bits of `tx_cdts_limit_o` are valid; encodings 011 and 111 of `tx_cdts_limit_tdm_idx_o` are reserved and never driven | Tbl 5-9 `tx_cdts_limit_o` ("When the traffic type is header credit, only the LSB 12 bits are valid") and `tx_cdts_limit_tdm_idx_o` (011 and 111 reserved) |
| FT-CR-03 | M | when the partner advertises infinite Completion credits (configurable in the checker: the Rust root-complex engine advertises finite ones), the initial limit is the infinite encoding: infinite Completion credits are advertised as a Completion header value 0xFFF and Completion data 0xFFFF in the initial limit | Fig. 3-28 (the link partner's initial CPLH / CPLD limits 0xFFF) `[I]` |
| FT-CR-04 | M | every type is reported at least once per TDM round while the link is up (the TDM visits all of 000,001,010,100,101,110) | Fig. 3-27 (TDM 0,1,2,4,5,6) `[I: the period is not given]` |
| FT-CR-05 | A | the application never lets `credits consumed` (the credit units of the TLPs it sent, plus the IP's own TLPs) exceed the advertised limit by more than the IP's TX FIFO can absorb: the hard IP stalls with `tx_st_ready_o` low; a TLP accepted without credits is a model bug | Tbl 5-8 `tx_st_ready_o` ("There are not enough credits available to send the request"), Tbl 5-9 |
| FT-CR-06 | A | `rx_buffer_limit_i` (when the RX flow control interface is used) only increments modulo 4096 and its initial value is at most 2048; `rx_buffer_limit_tdm_idx_i` never uses 11 | Tbl 5-7 `rx_buffer_limit_i` ("always increments and rolls over", "cannot be larger than 2048 TLPs"), `rx_buffer_limit_tdm_idx_i` (11 reserved) |
| FT-CR-07 | A | with infinite Completion credits advertised (EP), the application keeps outstanding non-posted requests within the Completion buffer sizes | Tbl 3-8 (Completion Buffer Size), Completion Buffer Size ("your application must manage the number of outstanding requests according to the buffer size") `[I: a request-side bound]` |

## Header, identification and tags

| ID | who | rule | source |
|---|---|---|---|
| FT-ID-01 | A | `tx_st_hdr_i[82:80]` is a function number of an enabled PF; `[83]` (vf_active) is 0 when SR-IOV is off; the IP replaces the ID field | Tbl 5-8 `tx_st_hdr_i`, SR-IOV Implementation (BDF Assignment) |
| FT-ID-02 | A | non-posted requests use tags unique among the outstanding ones (all PFs and VFs share one tag space); 8-bit tags 0..255 unless the 10-bit tag capability (Port 0) is used with tags 256..767 | Tag Allocation ("All PFs and their associated VFs share the same tag space"; "the LSB 8 bits of the 8-bit tags cannot be shared with the LSB 8 bits of the 10-bit tags"), PCIe Base 6.0 2.2.6.2 |
| FT-ID-03 | A | a TLP's payload (completions included) does not exceed Max Payload Size (`tl_cfg` 0x00 [2:0]) and a Memory Read / Locked Read request does not exceed Max Read Request Size ([5:3]) | PCIe Base 6.0 2.2.2, 2.2.7.1, 2.3.1.1; Tbl 3-14 address 0x00 |
| FT-ID-04 | M | completions delivered to the application match an outstanding request's tag or are delivered as unexpected (the IP does not track tags: the application owns the Completion table) | Tag Allocation / Completion Buffer Size `[I]` |

## TX error nullification

| ID | who | rule | source |
|---|---|---|---|
| FT-TE-01 | A | `tx_st_err_i[s]` is asserted only together with `eop[s]` and `valid[s]`; the packet is then nullified | Tbl 5-8 `tx_st_err_i` ("asserted with tx_st_eop_i and nullify a packet") |

## Interrupts, configuration output, status, reset

| ID | who | rule | source |
|---|---|---|---|
| FT-IN-01 | A | `app_int_i[f]` is held for at least 8 `coreclkout_hip` cycles; a rising edge is an Assert_INTx, a falling edge a Deassert_INTx of PF `f` | Tbl 5-10 `app_int_i` ("must be asserted for at least 8 cycles"), Fig. 3-29 |
| FT-IN-02 | A | MSI and legacy interrupts are mutually exclusive: the application issues an MSI MWr only when `tl_cfg` MSI enable (0x0C bit 0) is set and the vector is within Multiple Message Enable; INTx only with MSI disabled | Interrupts ("MSI and legacy interrupts are mutually exclusive"), Legacy Interrupts |
| FT-IN-03 | A | an MSI-X or MSI memory write is a single-DW MWr, 3-DW header when the upper address is 0, else 4-DW | MSI, MSI-X (Fig. 3-30: single-Dword Memory Write) |
| FT-IN-04 | A | an MSI write's data equals the base data (`tl_cfg` 0x0D) outside the low Multiple Message Enable bits (`tl_cfg` 0x0C [4:2]); the vector in those bits is below 2^MME | MSI, Tbl 3-14 addresses 0x0C [4:2] / 0x0D / 0x1D |
| FT-ID-05 | M | a completion delivered for a 10-bit tag request carries the T9/T8 bits of its request (the low 8 bits alone do not identify it) | Tag Allocation ("10-bit Completer capability"), PCIe Base 6.0 2.2.6.2 |
| FT-ID-06 | A | `[I]` T9/T8 of a request are set only while `p0_10bits_tag_req_en_o[0]` is high (Device Control 2 bit 12); valid 10-bit tags are 256..767 | Tbl 5-15 `p0_10bits_tag_req_en_o`, Tag Allocation ("valid tag values ranging from 256 to 767") `[I]` |
| FT-CF-01 | M | `tl_cfg_func_o` steps through the enabled PFs; `tl_cfg_ctl_o` carries the register selected by `tl_cfg_add_o` (Tbl 74) for that function, and the full set 0x00..0x1D of one PF is driven before the next | Tbl 3-14 (TDM by `tl_cfg_func_o`), Fig. 3-39 `[I: order and period]` |
| FT-CF-02 | M | `tl_cfg` values are valid encodings: Max Payload / Max Read Request <= 5 (4096 B), link speed one-hot Gen1..4 (0x05), link width 1/2/4/8/16 (0x1C); they reflect the configuration space (checked against the model's own configuration space by the shell test, not by the checker) | Tbl 3-14 (address 0x00 [5:0], 0x05 [15:12], 0x1C [5:0]) |
| FT-ST-01 | M | `link_up_o` implies `dl_up_o` implies LTSSM state S_L0 (0x11) or a recovery state; `reset_status_n` is low until `pin_perst_n` is released | Tbl 5-12 `link_up_o` / `dl_up_o` / `ltssm_state_o`, Tbl 5-4 `reset_status_n` `[I for the implication of link_up]` |
| FT-ST-02 | M | `dl_timer_update_o` pulses when link speed, link width or Max Payload Size changes | Tbl 5-19 `dl_timer_update_o` ("whenever the current link speed, link width, or max payload size changes") |
| FT-FL-01 | A | after `flr_rcvd_pf_o[f]` the application asserts `flr_completed_pf_i[f]` within 100 ms | PCIe Base 6.0 6.6.2 (the guide gives no time limit) |
| FT-FL-02 | M | `flr_rcvd_pf_o[f]` stays high until `flr_completed_pf_i[f]` | Tbl 5-24 `flr_rcvd_pf_o` ("Once asserted, the signals remain high until the Application Layer sets the p#_flr_completed_pf_num_i[2:0] high") |
| FT-FL-03 | A | `flr_completed_pf_i[f]` is a one-cycle pulse | Tbl 5-24 `flr_completed_pf_i` ("A one cycle pulse on any bit") |
| FT-FL-04 | M | `flr_rcvd_pf_o[f]` falls within 1024 cycles after the `flr_completed_pf_i[f]` pulse; the guide says it stays high "until" the pulse and gives no figure [I] | Tbl 5-24 `[I]` |
| FT-ER-01 | A | `app_err_hdr_i` carries header DW0..3 then the prefix in the four cycles after `app_err_valid_i`; the cycle of `app_err_valid_i` has `app_err_info_i` and `app_err_func_num_i` valid | Tbl 5-13 `app_err_valid_i` / `app_err_hdr_i` (header[31:0] .. header[127:96], then the prefix), Fig. 5-2 |

## SR-IOV: virtual functions (SR-IOV Implementation, Tbl 5-6, Tbl 5-8, Tbl 5-24)

The VF fields: RX `rx_st_func_num_o` = the PF, `rx_st_vf_active_o` = 1 and `rx_st_vf_num_o` = the VF number within that PF; TX `tx_st_hdr_i[95:84]` =
`vf_num`, `[83]` = `vf_active`, `[82:80]` = the PF (the example of "BDF Assignment": "VF3 of PF1": `func_num` 1, `vf_num` 3, `vf_active` 1). `[I]` The guide does not say
whether `vf_num` counts from 0 or 1 within the PF; the 11-bit field holds 2048 values and the guide's maximum is 2K VFs per endpoint, so we number from 0.
`[I]` The VF configuration space is not visible on `tl_cfg`; the application learns a VF's bus-master / MSI-X state from the CII (rules in the CII section) or the
Hard IP reconfiguration interface.

| ID | who | rule | source |
|---|---|---|---|
| FT-VF-01 | A | a TX header with `vf_active` names a VF number below TotalVFs of the PF in `func_num` (SR-IOV on, an enabled PF) | SR-IOV Implementation (BDF Assignment: `tx_st_hdr_sn[83]` vf_active, `[82:80]` func_num, `[95:84]` vf_num), Tbl 5-8 |
| FT-VF-02 | A | `[I]` the VF a TX TLP names is enabled (PF's VF Enable set and the VF below NumVFs): a function that does not exist cannot send | SR-IOV Implementation `[I]` |
| FT-VF-03 | M | an RX TLP with `vf_active` names an enabled VF of the PF in `func_num` | Tbl 5-6 `rx_st_vf_active_o` / `rx_st_vf_num_o`, SR-IOV Implementation (example "VF3 of PF1") |
| FT-VF-04 | M | a completion delivered to the application carries the function (PF, `vf_active`, VF number) that sent the request; all PFs and VFs share one tag space | Tbl 5-6 `rx_st_vf_num_o`, Tag Allocation |
| FT-FL-05 | M | `flr_rcvd_vf_o` is a one-cycle pulse and `flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o` name an existing VF | Tbl 5-24 `flr_rcvd_vf_o` ("A one-cycle pulse"), `flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o` |
| FT-FL-06 | A | after `flr_rcvd_vf_o` the application pulses `flr_completed_vf_i` within 100 ms | PCIe Base 6.0 6.6.2 (VFs), Tbl 5-24 `flr_completed_vf_i` |
| FT-FL-07 | A | `flr_completed_vf_i` is a one-cycle pulse with `flr_completed_pf_num_i` / `flr_completed_vf_num_i` naming the VF whose FLR is pending | Tbl 5-24 `flr_completed_vf_i` ("One-cycle pulse"), `flr_completed_pf_num_i` ("Parent PF number of the VF to re-enable"), `flr_completed_vf_num_i` |
| FT-FL-08 | M | `[I]` between the FLR notification of a function and the application's completion the IP delivers no TLP for it (posted requests discarded, non-posted answered Unsupported Request, completions discarded as unexpected); the checker allows 64 cycles for TLPs already queued | Functional Level Reset (FLR) ("It discards all posted requests and returns Unsupported Request (UR) for non-posted requests. It discards completions as Unexpected Completions"); the 64-cycle allowance `[I]` |
| FT-FL-09 | A | consecutive `flr_completed_vf_i` pulses are at least 4 clocks apart ("The minimum separation between two consecutive pulses is 4 clocks") | Tbl 5-24 `flr_completed_vf_i` |

## Port bifurcation: 2x8 and 4x4 (Tbl 3-1, Tbl 5-1, Tbl 5-2, Tag Allocation, Tbl 3-8)

Every port of a bifurcated IP is a complete, independent interface `p<n>_...` (own Avalon-ST, link, configuration space, FLR, interrupts, reset status); the clock
`coreclkout_hip`, `refclk0..3`, `pin_perst_n`, `ninit_done` and the serial lanes are shared (one application clock for every port). Port 0 of a 2x8 is the x16
core running x8 (one 256-bit segment); Port 1 is the x8 core. The x4 ports of the 4x4 mode are Root Port / TLP Bypass only (Tbl 3-1 C, G, N); the 1x4 mode (H, R, Q) has one x4 port. An x4 port carries 128-bit data, 128-bit header, 32-bit prefix; `[I]` `rx_st_empty_o` is 2 bits there.

| ID | who | rule | source |
|---|---|---|---|
| FT-MP-01 | A | a port other than Port 0 has no 10-bit tag requester: its non-posted requests use tags 0..255 (T9 / T8 clear); Port 0's tags are checked by FT-ID-02 / FT-ID-06 | Tag Allocation ("supports the 10-bit tag Requester capability in the x16 Controller (Port 0) only"; x8 / x4 controllers: tags 0 to 255) |
| FT-MP-02 | M | the negotiated link width a port reports in `tl_cfg` 0x1C does not exceed the lanes of the port (x8 ports 8, x4 ports 4) | Tbl 3-14 address 0x1C [5:0], Tbl 5-1 / 5-2 |

## Configuration intercept interface (Tbl 5-20, Fig. 3-41, Fig. 5-4 / 5-5; EP only, optional; not in the 1x4 configuration or Topology H)

The CII lets the application see a configuration request when it reaches the controller, delay it (`cii_halt_i`) and replace the data of a write or of a read's completion
(`cii_override_en_i` / `cii_override_din_i`). Addresses 0xD00..0xFFF (the Intel VSEC) are mapped to it. `[I]` The guide gives Fig. 41 (a waveform without numbers) and "cii_req can
be deasserted many cycles after the deassertion of cii_halt": the model holds `cii_req_o` at least 6 cycles, releases it once `cii_halt_i` was low 3 cycles in a row, takes the override of
the last cycle `cii_req_o` is high, and leaves 2 cycles between requests (`CII_MIN`, `CII_LAT`, `CII_GAP`). Reads are shown too (`cii_wr_o` low). Not shown (guide note): PF AER
Uncorrectable Error Mask / Severity writes and a few reads; the shell shows them all.

| ID | who | rule | source |
|---|---|---|---|
| FT-CI-01 | M | the `cii_*` fields (first_be, func, vf_active, vf_num, wr, addr, dout) are valid and stable while `cii_req_o` is high and zero while it is low | Tbl 5-20 |
| FT-CI-02 | M | `cii_req_o` is high at least 6 cycles and falls only once `cii_halt_i` has been low for 3 consecutive cycles | Tbl 5-20, Fig. 3-41 ("Due to the latency of the EMIB, the cii_req can be deasserted many cycles after the deassertion of cii_halt") `[I: the numbers]` |
| FT-CI-03 | M | `cii_func_num_o` names an enabled PF; `cii_wr_vf_active_o` only with SR-IOV and `cii_vf_num_o` below that PF's VFs | Tbl 5-20 `cii_func_num_o` / `cii_wr_vf_active_o` / `cii_vf_num_o` |
| FT-CI-04 | A | `cii_halt_i` is not held longer than the limit (the configuration request would be hung; default 100000 cycles) | Configuration Intercept Interface ("Delay the processing of a CFG request by the controller"; "If you are not using this interface, tie cii_halt_i to logic 0") `[I: the limit]` |
| FT-CI-05 | A | `cii_override_en_i` only while `cii_req_o` is high (two idle cycles of grace for an application that registers it) | Tbl 5-20 `cii_override_en_i`, Fig. 3-41 / 3-42 |
| FT-CI-06 | M | two requests are separated by at least 2 cycles with `cii_req_o` low | Tbl 5-20, Fig. 3-41 `[I]` |

## TLP rules of the PCI Express Base Specification (both directions; section numbers of Revision 6.0, Non-Flit Mode)

Shared with the P-tile and R-tile checkers through `pcie4_axis::tlprules`. Requests are checked on the interface that carries them (TX from the application, RX from the
link partner); a completion is matched to its request by 10-bit tag (completions the application receives) or Requester ID and tag (completions it sends).
Completions without a request seen on the interface are not reported here (unexpected completions are FT-ID-04).

| ID | who | rule | source |
|---|---|---|---|
| FT-TL-01 | AM | byte enables of a Memory (or locked) Read/Write request: Last DW BE is 0000b for a 1-DW request and neither BE is 0000b for a longer one; the enabled bytes are contiguous for any request of 3 DW or more and for a 2-DW request that is not QW aligned (not checked for a read with TH set: the BE bits carry ST) | PCIe Base 6.0 2.2.5.1 |
| FT-TL-02 | AM | a Memory/AtomicOp request does not cross a 4 KB boundary (Address + 4 x Length), and a request below 4 GB uses the 32-bit (3-DW) format | PCIe Base 6.0 2.2.7.1, 2.2.4.1 |
| FT-TL-03 | AM | I/O and Configuration requests: Length 1, Last DW BE 0000b, TC 0, Attr[1:0] 00b, 3-DW header | PCIe Base 6.0 2.2.7.1 |
| FT-TL-04 | AM | AtomicOp Length is an architected operand size (FetchAdd/Swap 1 or 2 DW, CAS 2, 4 or 8 DW) and the address is naturally aligned to the operand (CAS: half the Length) | PCIe Base 6.0 2.2.7.1 Tbl 2-15 |
| FT-TL-05 | AM | Message requests with a fixed definition (INTx, PM, error, Unlock, Set_Slot_Power_Limit, LTR, OBFF): TC 0, the code's routing r[2:0], no payload (Set_Slot_Power_Limit exactly 1 DW), 4-DW header | PCIe Base 6.0 2.2.8, Tbl 2-21/2-23/2-24/2-26/2-27/2-33 |
| FT-TL-06 | AM | completion header fields on their own: Completion Status is one of 000 SC, 001 UR, 010 RRS, 100 CA; BCM is 0; a successful completion without data has Byte Count 4 and Lower Address 0 | PCIe Base 6.0 2.2.9.1 Tbl 2-37 |
| FT-TL-07 | AM | Split Completions of a read: Byte Count is the previous completion's minus the bytes it carried, Lower Address is the next byte address, the Length of the final completion covers Lower Address[1:0] plus the remaining bytes, and every non-final completion ends on an RCB boundary (CheckCfg `rcb`, default 64 B) | PCIe Base 6.0 2.3.1.1 |
| FT-TL-08 | AM | the first completion of a request seen on the interface matches it: TC and Attr[1:0] equal; Byte Count and Lower Address as Tables 2-40 / 2-41 (Memory Read), 4 and 0 (I/O, Configuration), operand size (AtomicOp); data only for reads and AtomicOps, exactly 1 DW for an I/O or Configuration read | PCIe Base 6.0 2.2.9.1, 2.3.1, 2.3.1.1 |

## Root Port mode (Tbl 3-1 Topologies C, D, J, K, R, S; the 4x4 x4 ports are Root Port / TLP Bypass only)

In Root Port mode the user's logic is the root port: it sends configuration requests, memory requests to the device's BARs and completions of the device's
upstream requests; the IP model is the device behind it. The endpoint rules about functions, VFs, interrupts and FLR have nothing to check (the ports are absent). The
Root Port's own configuration space is what the application reaches through the Hard IP reconfiguration interface (Type 1 header, `[I]` byte addresses as the
configuration space offsets) and `tl_cfg_*` reports. `FT-ID-02` / `FT-ID-04` also cover the configuration requests of the root port (their completions come back
with the tag).

| ID | who | rule | source |
|---|---|---|---|
| FT-RP-01 | A | in Root Port mode the requester / completer ID field of a TX header (`tx_st_hdr_i[95:80]`) is 0: the IP supplies the Root Port's ID | Tbl 5-8 `tx_st_hdr_i` `[I]`: the guide does not state the Root Port rule (the P-tile and R-tile guides say the field must be 0x0) |
| FT-RP-02 | A | `[I]` a Type 0 configuration request is for the bus below the Root Port: the bus number of its Completer ID equals the Secondary Bus Number the application programmed (Type 1 header 0x19) | Root Port Enumeration (appendix D), Hard IP Reconfiguration Interface `[I]` |
| FT-RP-03 | A | `[I]` a memory request goes downstream only inside the Root Port's Memory Base / Limit window (Type 1 header 0x20 / 0x22, bits 31:20) | Root Port Enumeration (appendix D) `[I]` |
| FT-HP-01 | A | `[I]` Root Port: a hot plug event (Slot Status bit set, Slot Control enable and Hot-Plug Interrupt Enable set) that raises `int_status_o` is serviced: the application writes the Slot Status register through `hip_reconfig` within 5000 cycles of the line rising | Tbl 5-10 `int_status_o`, Tbl 5-18 `[I]` |
| FT-AE-01 | A | `[I]` Root Port: an AER root error (Root Error Status bit set, its Root Error Command enable set) that raises `int_status_o` is serviced: the application writes a status register through `hip_reconfig` within 5000 cycles of the line rising | Tbl 5-10 `int_status_o` ("The source of the interrupt will be logged in the Root Port Interrupt Status registers") `[I]` |
| FT-BP-01 | A | `[I]` TLP Bypass: a Type 0 / Type 1 Configuration request the IP forwarded to the application is answered by a Completion (same requester ID and tag) within 20000 cycles: "Application logic has the responsibility to respond with a Completion TLP ..." (3.3.4.1). In TLP Bypass the function / VF / tag / Max Payload Size / Root Port ID rules are not applied to what the application sends ("In the TLP bypass mode, there is no restriction on the tag allocation since the F-Tile PCIe Hard IP does not do any tag management", 4.4.8) | Configuration TLP ("User logic has the responsibility to respond with a Completion TLP with a Completion code of ... SC, UR, CRS, or CA"), Transmit Interface ("does not perform any check on the TLPs") `[I]` |
| FT-BP-02 | M | TLP Bypass receive filter: a TLP that Appendix D does not forward to the application never reaches the RX interface (a malformed TLP: "ALL TLPs received by the IP are transmitted to the application through the RX streaming interface (except Malformed TLPs)"; the types the table marks "No" for this port: the same table as the R-tile's, Tbl 151 / 152), and a TLP the link partner never sent does not either | TLP Bypass Mode / Receive Interface ("ALL TLPs received by the IP are transmitted to the application through the RX streaming interface (except Malformed TLPs)"), Appendix C Tbl C-1 / C-2 (`docs/ref/intel_bypass_forwarding.md`) |
| FT-BP-03 | M | TLP Bypass receive filter: every TLP Appendix D forwards reaches the RX interface, once, in order, with its payload, within 20000 cycles (poisoned TLPs, ECRC errors, mismatches and the Completion statuses UR / CA / CRS are forwarded); a TLP that is overtaken, lost or altered is a violation; a (type, routing, corruption) the table does not list is forwarded `[I]` | Receive Interface, Appendix C `[I for the rows the table does not list]` |
| FT-BP-04 | M | `[I]` TLP Bypass error reporting: a malformed TLP (dropped) and, with Strip ECRC, an ECRC error set their `TLPBYPASS_ERR_STATUS` bit (`cfg_mlf_tlp_err_sts` [15], `cfg_ecrc_err_sts` [0], 0x104190) and pulse `serr_out_o` within 200 cycles when the `TLPBYPASS_ERR_EN` bit (0x104194) is set ("In TLP Bypass mode, a malformed TLP is dropped in the F-Tile IP for PCIe and its event is logged in the AER capability registers. F-Tile also notifies you of this event by asserting the serr_out_o signal"; Tbl 67 "BP mode: The transaction layer or data link layer errors detected by the Hard IP core trigger this signal") | Malformed TLP ("a malformed TLP is dropped in the F-Tile AVST IP for PCIe and its event is logged in the AER capability registers ... asserting the serr_out_o signal"), Tbl 4-27 / 4-28 (0x14194 / 0x14190), Tbl 5-13 `serr_out_o` `[I]` |
| FT-BP-05 | M | TLP Bypass error reporting: `serr_out_o` is pulsed and a `TLPBYPASS_ERR_STATUS` bit is set only for an error that happened and whose enable bit was set ("When this feature is disabled, the TLPBYPASS_ERR_ STATUS bits associated with an error are not set when the error is detected"); no spurious pulse | Tbl 4-27 ("When this feature is disabled, the TLPBYPASS_ERR_STATUS bits associated with an error are not set"), Tbl 5-13 `serr_out_o` |
| FT-BP-07 | M | TLP Bypass without Strip ECRC: the digest stays in the payload (one more data DW after the Length DWs: FT-FR-07 counts it) and is not checked ("In TLP bypass mode, the ECRC is not generated or stripped by the F-Tile Avalon-ST IP for PCIe"; "the PCIe Hard IP does not generate/check the ECRC and will not remove it if the received TLP has the ECRC") | ECRC, TLP Bypass Mode ("the PCIe Hard IP does not generate/check the ECRC and will not remove it if the received TLP has the ECRC") |
| FT-BP-08 | A | `[I]` TLP Bypass Upstream write-back: a forwarded Configuration write to a register of the Lite configuration space (Power Management Control / Status Power State, PCI Express Link Control, the AER error status, mask and severity registers; the R-tile guide's Tbl 45 lists them, the F-tile guide has the "Lite" space behind the User Avalon-MM interface, 3.3.3) is followed within 5000 cycles by a write of every byte it wrote through that interface | Tbl 4-29 ("Write-back is required", "Need to write back since it is required to trigger a PCI-PM entry"), Avalon-MM usage for TLP Bypass Mode `[I]` |
| FT-BP-09 | A | `[I]` TLP Bypass Upstream: a low power Power State is not written back into the Lite space before the Completion of the Configuration write that set it has been sent ("The application needs to prevent link programming side effects such as writing into low-power states before sending the Completion associated with the request") | Configuration TLP ("The application needs to prevent link programming side effects such as writing into low-power states before sending the Completion associated with the request") |
| FT-BP-10 | M | `[I]` TLP Bypass: `rx_st_tlp_abort_o` (x16: one bit per segment) is asserted, valid with `rx_st_valid_o`, for a forwarded TLP whose digest failed the check (Strip ECRC on) and for no other TLP: "It indicates to the application logic to drop a TLP because of an ECRC error. Application logic should not expect the TLP to be replayed. By default, the PCIe Hard IP drops errored TLPs. However, while in TLP Bypass mode, errored TLPs are forwarded to the RX packet interface" (the row does not say which ECRC check raises it: the model raises it for the ECRC error of FT-BP-04 / 06) | Tbl 5-6 `rx_st_tlp_abort_o` ("Indicates to application to drop the TLP because of ECRC error. ... Operating in TLP Bypass mode, errored TLPs will be forwarded to the RX packet interface") `[I]` |
| FT-PA-02 | M | `rx_par_err_o` (byte parity ports enabled) is never asserted: "Asserted for a single cycle to indicate that a parity error was detected in a TLP at the input of the RX buffer ... If this error occurs, you must reset the Hard IP because parity errors can leave the Hard IP in an unknown state" | Tbl 5-6 `rx_par_err_o` ("you must reset the Hard IP because parity errors can leave the Hard IP in an unknown state") |
| FT-PA-01 | A | with the byte parity ports enabled (`parity_enabled`) the parity the application drives on `tx_st_data_par_i` / `tx_st_hdr_par_i` / `tx_st_tlp_prfx_par_i` is the parity (the XOR, `[I]` even) of the byte it covers, one bit per byte of the whole bus | Tbl 5-8 `tx_st_data_par_i` ("Bit[0] corresponds to tx_st_data_i[7:0]", "when ECC is off, the parity can be passed in from the FPGA core by setting the k_pcie_parity_bypass register") `[I: even parity]` |

## Differences from the P-tile (`intel_ptile_rules.md`)

* Citations are the F-tile guide's (UG-20331); the P-tile's section numbers (4.4.x) have no counterpart (the F-tile guide's chapter 5 headings are unnumbered).
* FT-FL-01 / FT-FL-06 (FLR within 100 ms): the F-tile guide gives no time limit for the FLR handshake (Tbl 5-24 only says the signals "remain high until" the completion); the limit is PCIe Base 6.0 6.6.2.
* FT-FR-11 (`tx_st_hdr_i[127]` = 0) and FT-FL-09 (4 clocks between `flr_completed_vf_i` pulses) are rules of the F-tile guide's text that the P-tile catalogue does not have.
* No Strip ECRC option (the P-tile's FT-BP-06 does not exist): "In TLP bypass mode, the ECRC is not generated or stripped by the F-Tile Avalon-ST IP"; the digest of a received TLP stays in the
  payload (FT-BP-07), `rx_st_tlp_abort_o` is never asserted by the model (FT-BP-10), and the Lite space registers are at 0x14190 / 0x14194 (the P-tile's are 0x104190 / 0x104194).
* The TLP Bypass topologies are those of Tbl 4-26 (x16 UP | DN; x8x8 UP/UP, UP/DN, EP/UP, DN/DN; x4x4x4x4 UP | DN; 1x4 DN): there is no UP/EP.
* The Root Port rule FT-RP-01 (requester ID field 0) is `[I]`: the F-tile guide does not state it.
* The completion timeout interface is the single output `cpl_timeout_o` (Tbl 5-16): there is no `cpl_timeout_avmm_*` interface to check.
* Completion buffer sizes (Tbl 3-8), advertised credits (Tbl 3-7) and the `tl_cfg` bit map (Tbl 3-14) equal the P-tile's (Tbl 59, Tbl 74): the same constants apply.
