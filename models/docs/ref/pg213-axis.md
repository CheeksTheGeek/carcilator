# PG213 (pcie4_uscale_plus) user-side interface reference

Scope: AXI4-Stream CQ/CC/RQ/RC interfaces, descriptors, rules, flow control, tags, and the cfg/status/interrupt ports of the UltraScale+ Integrated Block for PCI Express (PG213). Differences against PG156 (`pcie3_ultrascale`) are in section 7.

## 0. Sources and how to read this document

Every value below was read from one of these sources. Nothing was filled from memory. Where sources disagree, both values are given and flagged.

| Tag | Source | How it was read |
|---|---|---|
| [A] | PG213 v1.3 HTML, base `https://docs.amd.com/r/en-US/pg213-pcie4-ultrascale-plus/` + page slug | WebFetch. The fetch tool paraphrased prose but its tables carry names/widths/bit ranges. Bit positions came from tables. |
| [B] | PG213 v1.1 PDF (Japanese edition, 2016-10-05), `https://docs.amd.com/api/khub/documents/e3Rh54aP894SJf3lMMdDrg/content` | Downloaded and converted with `pdftotext -layout`; read directly. Tables, port names, widths and bit indices are exact. Descriptions are Japanese and were translated by me. |
| [C] | PG156 v4.4 HTML, base `https://docs.amd.com/r/en-US/pg156-ultrascale-pcie-gen3/` + slug | WebFetch (same caveat as [A]). |

Important coverage fact: the v1.3 HTML pages for the 64/128/256-bit CQ/CC/RQ/RC port tables could not be retrieved. The slugs `Completer-Request-Interface`, `Completer-Completion-Interface`, `Requester-Request-Interface`, `Requester-Completion-Interface` returned only the 512-bit tables, and the `64/128/256-bit-*` pages returned only an introduction. The 64/128/256-bit port and tuser tables therefore come from [B] (v1.1). The 512-bit tables were read from both [A] and [B] and agree except where flagged in section 7.4.

Conventions: `DW` = configured data bus width in bits (64, 128, 256). Bit ranges are `hi:lo`. Descriptor DW numbering is derived from bit position (DW0 = bits 31:0, DW1 = 63:32, DW2 = 95:64, DW3 = 127:96) unless the source says otherwise.

---

## 1. The four AXI4-Stream interfaces

Directions are from the IP's point of view. The core drives `m_axis_*` (except `tready`) and the user drives `s_axis_*` (except `tready`).

### 1.1 Interface widths and clocks

Source [A] `Supported-Clock-Frequencies-and-Interface-Widths` (Table 1): AXI4-ST data width per link speed/width.

| Link speed | Width | AXI4-ST data widths listed (bits) |
|---|---|---|
| Gen1 | x1, x2, x4 | 64 |
| Gen1 | x8 | 64 or 128 |
| Gen1 | x16 | 128 |
| Gen2 | x1, x2 | 64 |
| Gen2 | x4 | 64 or 128 |
| Gen2 | x8 | 128 or 256 |
| Gen2 | x16 | 256 |
| Gen3 | x1 | 64 |
| Gen3 | x2 | 64 or 128 |
| Gen3 | x4 | 128 or 256 |
| Gen3 | x8 | 256 |
| Gen3 | x16 | 512 |
| Gen4 | x1 | 64 or 128 |
| Gen4 | x2 | 128 or 256 |
| Gen4 | x4 | 256 |
| Gen4 | x8 | 512 |

The same table gives `user_clk` of 62.5, 125 or 250 MHz for widths up to 256 and, for 512-bit, `user_clk2 (axi4st)` = 500 MHz with `user_clk (cfg, axi4st)` = 250 MHz (Gen3 x16, Gen4 x8). The exact pairing of clock to width row is in that table; a few rows list several clock options for the same width.

### 1.2 Completer reQuest (CQ): core to user

Table: "Completer Request Interface Port Descriptions" [B Table 2-6 for 64/128/256; B Table 2-14 and A `Completer-Request-Interface` for 512].

| Port | Dir | 64/128/256 | 512 | Notes |
|---|---|---|---|---|
| `m_axis_cq_tdata` | O | DW | 512 | At 128: only [127:0] used, [255:128] driven 0. At 64: [63:0] used, [255:64] driven 0 [B]. |
| `m_axis_cq_tuser` | O | 88 [B] (table defines 85 bits, see below) | 183 | Valid while `tvalid` high. |
| `m_axis_cq_tlast` | O | 1 | 1 | Last beat of packet. 512: always 0 when straddle enabled. |
| `m_axis_cq_tkeep` | O | DW/32 | 16 | Bit i = Dword i valid. At 128 bits [7:4] driven 0; at 64 bits [7:2] driven 0 [B]. 512: all 1s when straddle enabled. |
| `m_axis_cq_tvalid` | O | 1 | 1 | Held high for whole packet. |
| `m_axis_cq_tready` | I | 1 | 1 | Transfer when `tvalid` and `tready` both high. |
| `pcie_cq_np_req` | I | see 4.1 | 2 | Non-posted credit input. |
| `pcie_cq_np_req_count` | O | see 4.1 | 6 | Credit count, saturates at 32. |

Width note: [B] Table 2-6 states `m_axis_cq_tuser` is 88 bits for 64/128/256 but Table 2-7 defines bits 52:0 and 84:53 (85 bits). Bits 87:85 are not defined in any table I read. [C] (PG156) states 85.

`m_axis_cq_tuser` for 64/128/256 [B Table 2-7]:

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 3:0 | `first_be[3:0]` | 4 | First-Dword byte enables (TLP First_BE). Atomics and messages with payload: all 1s. Valid in first beat (`sop` and `tvalid` high). |
| 7:4 | `last_be[3:0]` | 4 | Last-Dword byte enables. Atomics and messages with payload: all 1s. Valid in first beat. |
| 39:8 | `byte_en[31:0]` | 32 | Optional per-payload-byte valid flags; not set for descriptor bytes. Payload over 2 Dwords: the 1s are contiguous. 2 Dwords or fewer: may be non-contiguous. Zero-length memory write: all 0 during the 1-DW payload. At 128: [31:16] fixed 0. At 64: [31:8] fixed 0. |
| 40 | `sop` | 1 | Asserted in first beat of packet. Use optional. |
| 41 | `discontinue` | 1 | Uncorrectable error while reading payload from the internal FIFO. Asserted only in the `tlast` cycle, never for TLPs without payload. User must discard the TLP. |
| 42 | `tph_present` | 1 | TPH present in request. Valid with `sop` and `tvalid`. |
| 44:43 | `tph_type[1:0]` | 2 | PH[1:0] of the hint. |
| 52:45 | `tph_st_tag[7:0]` | 8 | Steering tag. |
| 84:53 | `parity` | 32 | Odd parity per byte of `tdata`. At 128: lower 16 used, [31:16] fixed 0. At 64: lower 8 used, [31:8] fixed 0. |

`m_axis_cq_tuser` for 512 [A and B Table 2-15, identical]. Width 183.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 7:0 | `first_be[7:0]` | 8 | [3:0] first TLP in beat, [7:4] second TLP in beat. [7:4] valid only with straddle (else 0). [3:0] valid when `tvalid` and `is_sop[0]`; [7:4] when `tvalid` and `is_sop[1]`. Atomics and messages with payload: all 1s. |
| 15:8 | `last_be[7:0]` | 8 | Same split as `first_be`. |
| 79:16 | `byte_en[63:0]` | 64 | Per-byte valid flags for payload, not for descriptor bytes. Same contiguity rule as above (more than 2 Dwords contiguous). Zero-length memory write: all 0 during the 1-DW payload. |
| 81:80 | `is_sop[1:0]` | 2 | Without straddle only `is_sop[0]` valid, `is_sop[1]` = 0. With straddle: 00 none, 01 one new TLP (position in `is_sop0_ptr`), 11 two new TLPs (`is_sop0_ptr`, `is_sop1_ptr`), 10 prohibited. |
| 83:82 | `is_sop0_ptr[1:0]` | 2 | First TLP start lane: 00 = byte lane 0, 10 = byte lane 32, 01/11 reserved. Valid only with CQ straddle; otherwise always 0. |
| 85:84 | `is_sop1_ptr[1:0]` | 2 | Second TLP start: 10 = byte lane 32; 00/01/11 reserved. Straddle only; else 0. |
| 87:86 | `is_eop[1:0]` | 2 | Without straddle only `is_eop[0]`, `is_eop[1]` = 0. With straddle: 00 none end, 01 one ends (`is_eop0_ptr`), 11 two end (`is_eop0_ptr`, `is_eop1_ptr`), 10 prohibited. |
| 91:88 | `is_eop0_ptr[3:0]` | 4 | Dword offset of last Dword of first ending TLP. Valid when `is_eop[0]`. |
| 95:92 | `is_eop1_ptr[3:0]` | 4 | Dword offset of last Dword of second ending TLP. Valid when `is_eop[1]`. Always 0 without straddle. |
| 96 | `discontinue` | 1 | As above; asserted only in last payload beat (`is_eop[0]` high). With straddle the second TLP does not start in a beat where `discontinue` is asserted. |
| 98:97 | `tph_present[1:0]` | 2 | [0] first TLP, [1] second TLP. Valid with `tvalid` and the corresponding `is_sop` bit. |
| 102:99 | `tph_type[3:0]` | 4 | [1:0] first TLP, [3:2] second TLP. |
| 118:103 | `tph_st_tag[15:0]` | 16 | [7:0] first TLP, [15:8] second TLP. |
| 182:119 | `parity` | 64 | Odd parity per byte of `tdata`. |

### 1.3 Completer Completion (CC): user to core

Table: "Completer Completion Interface Port Descriptions" [B Table 2-8, 2-16; A `Completer-Completion-Interface`].

| Port | Dir | 64/128/256 | 512 | Notes |
|---|---|---|---|---|
| `s_axis_cc_tdata` | I | DW | 512 | At 128: lower 128 used; at 64: lower 64 used. |
| `s_axis_cc_tuser` | I | 33 | 81 | See maps. |
| `s_axis_cc_tlast` | I | 1 | 1 | Must be asserted in last beat. 512: used only when straddle disabled; ignored when straddle enabled. |
| `s_axis_cc_tkeep` | I | DW/32 | 16 | Bit i = Dword i valid. At 128: [7:4] unused; at 64: [7:2] unused. 512: used only without straddle; ignored with straddle. |
| `s_axis_cc_tvalid` | I | 1 | 1 | Must stay asserted for whole packet. |
| `s_axis_cc_tready` | O | 4 [B] | 1 [B v1.1] / 4 [A v1.3] | All four bits carry the same value when 4 wide [A]. See section 7.4. |

`s_axis_cc_tuser` for 64/128/256 [B Table 2-9]. Width 33.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 0 | `discontinue` | 1 | User aborts packet on an error (for example uncorrectable ECC while reading payload). Core nullifies the TLP on the link. May be asserted in any cycle of the transfer, either to cut the packet short or to continue to the end; if deasserted before packet end the core still treats it as a sticky error. Asserted only while `tvalid` high; the core samples it only when `tready` high, so once asserted it must stay until `tready` high. Reported as Uncorrectable Internal Error via AER in endpoint mode. |
| 32:1 | `parity` | 32 | Odd parity per byte of `s_axis_cc_tdata` when core parity checking enabled; otherwise held 0. At 128 lower 16 used; at 64 lower 8 used. A parity error invalidates the TLP and is logged as an uncorrectable internal error. |

`s_axis_cc_tuser` for 512 [A and B Table 2-17, identical]. Width 81.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 1:0 | `is_sop[1:0]` | 2 | Same encoding as CQ (00/01/11, 10 prohibited). Used by core only when straddle enabled (otherwise core uses `tlast`). |
| 3:2 | `is_sop0_ptr[1:0]` | 2 | 00 = lane 0, 10 = lane 32, 01/11 reserved. Without straddle TLPs must start at lane 0. |
| 5:4 | `is_sop1_ptr[1:0]` | 2 | 10 = lane 32; others reserved. |
| 7:6 | `is_eop[1:0]` | 2 | Same encoding as CQ. Used by core only with straddle (core uses `tlast` and `tkeep` otherwise). |
| 11:8 | `is_eop0_ptr[3:0]` | 4 | Offset of last Dword of first ending TLP. |
| 15:12 | `is_eop1_ptr[3:0]` | 4 | Offset of last Dword of second ending TLP. |
| 16 | `discontinue` | 1 | Same rules as above. With straddle, a new TLP may not start in the same beat in which `discontinue` terminated a TLP. |
| 80:17 | `parity` | 64 | Odd parity per byte; held 0 if parity checking off. |

### 1.4 Requester reQuest (RQ): user to core

Table: "Requester Request Interface Port Descriptions" [B Tables 2-10, 2-18; A `Requester-Request-Interface`].

| Port | Dir | 64/128/256 [B v1.1] | 512 [A v1.3] | Notes |
|---|---|---|---|---|
| `s_axis_rq_tdata` | I | DW | 512 | |
| `s_axis_rq_tuser` | I | 62 | 137 | |
| `s_axis_rq_tlast` | I | 1 | 1 | 512: used only without straddle. |
| `s_axis_rq_tkeep` | I | DW/32 | 16 | 512: ignored with straddle. |
| `s_axis_rq_tvalid` | I | 1 | 1 | Held for whole packet. |
| `s_axis_rq_tready` | O | 4 | 4 [A] / 1 [B v1.1] | User may treat the 4 bits as equal [B]. |
| `pcie_rq_seq_num0` | O | 6 | 6 | Sequence number echo. |
| `pcie_rq_seq_num_vld0` | O | 1 | 1 | One-cycle valid for `seq_num0`. |
| `pcie_rq_tag0` | O | 8 | 8 | Core-allocated tag (core-managed tags). |
| `pcie_rq_tag_vld0` | O | 1 | 1 | One-cycle valid for `tag0`. |
| `pcie_rq_seq_num1` | O | not in [B] 64/128/256 table | 6 | Second sequence number in same cycle. |
| `pcie_rq_seq_num_vld1` | O | not in [B] 64/128/256 table | 1 | |
| `pcie_rq_tag1` | O | not in [B] 64/128/256 table | 8 | |
| `pcie_rq_tag_vld1` | O | not in [B] 64/128/256 table | 1 | |

Appendix A of [B] (Table A-1) lists `pcie_rq_seq_num1[5:0]`, `pcie_rq_seq_num_vld1`, `pcie_rq_tag1[7:0]`, `pcie_rq_tag_vld1` as new UltraScale+ ports without stating a width restriction. In [B] Table 2-18 (512-bit RQ) the tag outputs are `pcie_rq_tag_vld[1:0]` (2 bits) and `pcie_rq_tag[15:0]`, while [A] shows separate `tag0/tag1/vld0/vld1`. Whether the `*1` ports exist at 64/128/256 is not settled; see section 7.4.

`s_axis_rq_tuser` for 64/128/256 [B Table 2-11]. Width 62.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 3:0 | `first_be[3:0]` | 4 | First-Dword byte enables. Sampled in first cycle when `tvalid` and `tready` both high. |
| 7:4 | `last_be[3:0]` | 4 | Last-Dword byte enables. For 1-Dword memory read or write drive 0. |
| 10:8 | `addr_offset[2:0]` | 3 | Address-aligned mode: byte lane (modulo 4 of this bus) where payload starts. Must be 0 in Dword-aligned mode and for config packets on a root port. |
| 11 | `discontinue` | 1 | Abort packet. Not valid for non-posted TLPs. May be asserted in any cycle except the first. Sampled when `tready` high; must hold until `tready`. Sticky once seen. |
| 12 | `tph_present` | 1 | TPH present. Must be 0 if TPH unused. |
| 14:13 | `tph_type[1:0]` | 2 | PH field. |
| 15 | `tph_indirect_tag_en` | 1 | 1: `tph_st_tag[7:0]` lower bits index the Steering Tag Table; 0: used directly as the tag. |
| 23:16 | `tph_st_tag[7:0]` | 8 | Steering tag or table index. |
| 27:24 | `seq_num[3:0]` | 4 | Optional sequence number; may be tied 0 if `pcie_rq_seq_num*` not monitored. |
| 59:28 | `parity` | 32 | Odd parity per data byte when core parity checking enabled; at 128 lower 16, at 64 lower 8. |
| 61:60 | `seq_num[5:4]` | 2 | Extension of `seq_num`, "as [27:24]" [B]. |

`s_axis_rq_tuser` for 512 [A and B Table 2-19, identical]. Width 137.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 7:0 | `first_be[7:0]` | 8 | [3:0] first TLP starting in the beat, [7:4] second (if present). |
| 15:8 | `last_be[7:0]` | 8 | Same split. |
| 19:16 | `addr_offset[3:0]` | 4 | 128-bit address-aligned mode: offset of first payload Dword in units of 4 bytes. `[1:0]` for first TLP, `[3:2]` reserved [B]/second TLP [A `Requester-Memory-Write-Operation`]. Must be 0 in Dword-aligned mode. |
| 21:20 | `is_sop[1:0]` | 2 | Same encodings as CQ; without straddle only bit 0 matters. |
| 23:22 | `is_sop0_ptr[1:0]` | 2 | 00 = lane 0, 10 = lane 32; 01/11 reserved. |
| 25:24 | `is_sop1_ptr[1:0]` | 2 | 10 = lane 32; others reserved. Straddle only. |
| 27:26 | `is_eop[1:0]` | 2 | Same encodings as CQ. |
| 31:28 | `is_eop0_ptr[3:0]` | 4 | Offset of last Dword of first ending TLP. |
| 35:32 | `is_eop1_ptr[3:0]` | 4 | Offset of last Dword of second ending TLP. |
| 36 | `discontinue` | 1 | Abort. Cannot start a new TLP in the beat that ends a discontinued TLP (straddle). |
| 38:37 | `tph_present[1:0]` | 2 | [0] first TLP, [1] second. |
| 42:39 | `tph_type[3:0]` | 4 | [1:0] first, [3:2] second. |
| 44:43 | `tph_indirect_tag_en[1:0]` | 2 | Per TLP. |
| 60:45 | `tph_st_tag[15:0]` | 16 | [7:0] first, [15:8] second. |
| 66:61 | `seq_num0[5:0]` | 6 | Sequence number for first TLP starting in the beat. Tie 0 if unused. |
| 72:67 | `seq_num1[5:0]` | 6 | Sequence number for second TLP starting in the beat. |
| 136:73 | `parity` | 64 | Odd parity per byte; may be 0 if parity checking disabled. |

### 1.5 Requester Completion (RC): core to user

Table: "Requester Completion Interface Port Descriptions" [B Tables 2-12, 2-20; A `Requester-Completion-Interface`].

| Port | Dir | 64/128/256 | 512 | Notes |
|---|---|---|---|---|
| `m_axis_rc_tdata` | O | DW | 512 | At 128: [255:128] driven 0; at 64: [255:64] driven 0. |
| `m_axis_rc_tuser` | O | 75 | 161 | |
| `m_axis_rc_tlast` | O | 1 | 1 | Always 0 when straddle enabled (256-bit straddle or 512-bit). |
| `m_axis_rc_tkeep` | O | DW/32 | 16 | At 128: [7:4] driven 0; at 64: [7:2] driven 0. All 1s when straddle enabled. |
| `m_axis_rc_tvalid` | O | 1 | 1 | |
| `m_axis_rc_tready` | I | 1 | 1 | |

`m_axis_rc_tuser` for 64/128/256 [B Table 2-13]. Width 75.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 31:0 | `byte_en[31:0]` | 32 | Per-byte valid flags for payload; contiguous 1s for TLP payload. Set even for completions to zero-length memory reads. At 128: [31:16] fixed 0; at 64: [31:8] fixed 0. |
| 32 | `is_sof_0` | 1 | Start of first completion TLP in the beat. Without straddle only one TLP starts per beat and `is_sof_1` = 0; use optional. With 256-bit straddle: first byte at lane 0 if the previous TLP ended before this beat, or lane 16 if the previous TLP continues in this beat (it must end in this beat). |
| 33 | `is_sof_1` | 1 | Second TLP starts in the beat (256-bit straddle only; otherwise 0). Starts at lane 16, only when previous TLP ends in lane 0..15, i.e. `is_eof_0[0]` also set. |
| 37:34 | `is_eof_0[3:0]` | 4 | Used only at 256-bit with straddle. Bit 0 = a TLP ends in this beat; bits [3:1] = offset of its last Dword. |
| 41:38 | `is_eof_1[3:0]` | 4 | Second TLP end and last Dword offset; reserved otherwise. Second TLP can end only in lanes 27..31, so `is_eof_1[3:1]` is 6 or 7. If `is_eof_1[0]` high then `is_eof_0[0]` and `is_sof_1` also high. |
| 42 | `discontinue` | 1 | Uncorrectable error reading payload FIFO. Asserted in last beat only, never for TLP without payload. User must discard. |
| 74:43 | `parity` | 32 | Odd parity per byte; at 128 lower 16, at 64 lower 8 (upper fixed 0). |

`m_axis_rc_tuser` for 512 [A and B Table 2-21, identical]. Width 161.

| Bits | Name | Width | Meaning |
|---|---|---|---|
| 63:0 | `byte_en[63:0]` | 64 | Per-byte valid flags for payload; not set for descriptor bytes. |
| 67:64 | `is_sop[3:0]` | 4 | Number of TLPs starting. Without straddle only bit 0 used, bits [3:1] = 0. With straddle: 0000 none, 0001 one, 0011 two, 0111 three, 1111 four; all other values reserved. |
| 69:68 | `is_sop0_ptr[1:0]` | 2 | First TLP start: 00 lane 0, 01 lane 16, 10 lane 32, 11 lane 48. Valid only with RC straddle, else 0. |
| 71:70 | `is_sop1_ptr[1:0]` | 2 | Second start: 00 reserved, 01 lane 16, 10 lane 32, 11 lane 48. |
| 73:72 | `is_sop2_ptr[1:0]` | 2 | Third start: 00 and 01 reserved, 10 lane 32, 11 lane 48. |
| 75:74 | `is_sop3_ptr[1:0]` | 2 | Fourth start: 11 = lane 48 only. |
| 79:76 | `is_eop[3:0]` | 4 | Number of TLPs ending: 0000, 0001, 0011, 0111, 1111; other values reserved. With straddle disabled `tlast` marks the end. |
| 83:80 | `is_eop0_ptr[3:0]` | 4 | Last-Dword offset of first ending TLP. Used only with RC straddle. |
| 87:84 | `is_eop1_ptr[3:0]` | 4 | Second ending TLP. |
| 91:88 | `is_eop2_ptr[3:0]` | 4 | Third. |
| 95:92 | `is_eop3_ptr[3:0]` | 4 | Fourth. |
| 96 | `discontinue` | 1 | Asserted in last payload beat (`is_eop[0]` high). With straddle, no new TLP starts when asserted. Never for TLPs without payload. |
| 160:97 | `parity` | 64 | Odd parity per byte. |

---

## 2. Descriptor formats

All fields from [A] `Completer-Request-Descriptor-Formats`, `Completer-Completion-Descriptor-Format`, `Requester-Request-Descriptor-Formats`, `Requester-Completion-Descriptor-Format`, cross-checked with [C] where noted. The 512-bit sub-pages did not return separate field tables; the descriptor text says the descriptor "is always transferred during the first beat on the 512-bit interface" and no 512-specific layout differences were found. See "Not found".

Sizes: request descriptors (CQ, RQ) are 16 bytes; completion descriptors (CC, RC) are 12 bytes ([A] `Data-Alignment-Options`). In [A] `Requester-Request-Descriptor-Formats`: the RQ descriptor occupies the first two beats on a 64-bit interface and the first beat on 128/256-bit.

### 2.1 Request type encoding (shared by CQ and RQ) [A Table 6; [C] Table 2 identical]

| `Request Type[3:0]` | Meaning |
|---|---|
| 0000 | Memory Read Request |
| 0001 | Memory Write Request |
| 0010 | I/O Read Request |
| 0011 | I/O Write Request |
| 0100 | Memory Fetch and Add Request |
| 0101 | Memory Unconditional Swap Request |
| 0110 | Memory Compare and Swap Request |
| 0111 | Locked Read Request (legacy devices only) |
| 1000 | Type 0 Configuration Read (requester side only) |
| 1001 | Type 1 Configuration Read (requester side only) |
| 1010 | Type 0 Configuration Write (requester side only) |
| 1011 | Type 1 Configuration Write (requester side only) |
| 1100 | Any message except ATS and Vendor-Defined |
| 1101 | Vendor-Defined Message |
| 1110 | ATS Message |
| 1111 | Reserved |

### 2.2 CQ descriptor (core to user), 128 bits [A `Completer-Request-Descriptor-Formats`]

Memory, I/O and Atomic Op requests (Table 1):

| Bits | DW | Field | Width | Meaning |
|---|---|---|---|---|
| 1:0 | DW0 | Address Type | 2 | AT from TLP header, memory and AtomicOp only: 00 untranslated, 01 Translation Request, 10 translated, 11 reserved. |
| 63:2 | DW0[31:2], DW1 | Address | 62 | First-Dword address. [63:32] = 0 for 32-bit addresses. Byte-level address needs `first_be` from `m_axis_cq_tuser`. |
| 74:64 | DW2[10:0] | Dword Count | 11 | 0..1024 Dwords. I/O always 1. Memory read 1..1024. Zero-length memory read/write: 1 with First_BE all 0. |
| 78:75 | DW2[14:11] | Request Type | 4 | Table 2.1. |
| 79 | DW2[15] | Reserved | 1 | |
| 95:80 | DW2[31:16] | Requester ID | 16 | Legacy: bus [95:88], device [87:83], function [82:80]. ARI: bus [95:88], function [87:80]. Non-posted: store and return in completion. |
| 103:96 | DW3[7:0] | Tag | 8 | Non-posted: store and return. May be ignored for memory writes and messages. |
| 111:104 | DW3[15:8] | Target Function | 8 | Function targeted after BAR match. With ARI all 8 bits valid, otherwise [106:104]. 0..3 = PF0..PF3, 4..7 = VF0..VF3 (VF0 starts at 4 or 64 depending on First VF Offset, then sequential) [A]. |
| 114:112 | DW3[18:16] | BAR ID | 3 | 000 BAR0 (VF-BAR0), 001 BAR1, 010 BAR2, 011 BAR3, 100 BAR4, 101 BAR5, 110 Expansion ROM. 64-bit BARs report the lower BAR of the pair. Root-port mode: always 000. |
| 120:115 | DW3[24:19] | BAR Aperture | 6 | Aperture of matching BAR. Example: 12 = 4 KB so bits [63:12] can be ignored. For VF BARs: memory consumed by one VF. |
| 123:121 | DW3[27:25] | Transaction Class | 3 | TC; non-posted: store and return. |
| 126:124 | DW3[30:28] | Attributes | 3 | 124 No Snoop, 125 Relaxed Ordering, 126 ID-Based Ordering; non-posted: store and return. |
| 127 | DW3[31] | Reserved | 1 | |

Configuration requests (Table 2):

| Bits | Field | Width | Meaning |
|---|---|---|---|
| 1:0 | Reserved | 2 | |
| 7:2 | Reg Number | 6 | Dword-based register number. |
| 11:8 | Extended Reg Number | 4 | Register addresses above FFh. |
| 63:12 | Reserved | 52 | |
| 74:64 | Dword Count | 11 | As memory; zero-length config count is 1. |
| 78:75 | Request Type | 4 | |
| 79 | Reserved | 1 | |
| 95:80 | Requester ID | 16 | As memory (upper 3 bits reserved in the Function ID form). Store for non-posted. |
| 103:96 | Tag | 8 | |
| 119:104 | Target Function / Completer ID | 16 | Legacy: 8-bit bus, 5-bit device, 3-bit function. ARI: 8-bit bus, 8-bit function. |
| 120 | Reserved | 1 | |
| 123:121 | TC | 3 | |
| 126:124 | Attributes | 3 | Forced 0 on the link if matching Device Control bit not enabled. |
| 127 | Reserved | 1 | |

Vendor-Defined Messages (Table 3):

| Bits | Field | Width | Meaning |
|---|---|---|---|
| 15:0 | Destination ID | 16 | When routed by ID (routing 010b). |
| 31:16 | Vendor ID | 16 | |
| 63:32 | Vendor-Defined Header | 32 | Bytes from Dword 3 of the TL header. |
| 74:64 | Dword Count | 11 | Message payload size. |
| 78:75 | Request Type | 4 | |
| 79 | Reserved | 1 | |
| 95:80 | Requester ID | 16 | |
| 103:96 | Tag | 8 | |
| 111:104 | Message Code | 8 | |
| 114:112 | Message Routing | 3 | r[2:0] from TL header. |
| 120:115 | Reserved | 6 | |
| 123:121 | TC | 3 | |
| 126:124 | Attributes | 3 | |
| 127 | Reserved | 1 | |

ATS Messages (Table 4): same as Vendor-Defined except bits 63:0 = ATS Header (64 bits, bytes from Dwords 2 and 3 of the TL header) and no Destination ID/Vendor ID/Vendor-Defined Header fields.

All other messages (Table 5): same upper layout (74:64 down to 127 as in Table 3) with:

| Bits | Field | Width | Meaning |
|---|---|---|---|
| 15:0 | Snoop Latency | 16 | LTR messages only. |
| 31:16 | No-Snoop Latency | 16 | LTR messages only. |
| 35:32 | OBFF Code | 4 | OBFF only: 1111b CPU Active, 0001b OBFF, 0000b Idle; other codes reserved. |
| 63:36 | Reserved | 28 | |

### 2.3 CC descriptor (user to core), 96 bits [A `Completer-Completion-Descriptor-Format`]

| DW | Bits | Field | Width | Meaning |
|---|---|---|---|---|
| DW0 | 6:0 | Lower Address | 7 | Memory read completions: 7 LSBs of the starting byte address. All others 0. |
| DW0 | 7 | Reserved | 1 | |
| DW0 | 9:8 | Address Type | 2 | Memory and AtomicOp completions: copy AT from request. Others 0. |
| DW0 | 15:10 | Reserved | 6 | |
| DW0 | 28:16 | Byte Count | 13 | 0..4096. Memory read: bytes remaining including this completion. I/O read and I/O write completions: 4. Zero-length memory read: 1 (with 1-DW dummy payload). |
| DW0 | 29 | Locked Read Completion | 1 | 1 for completion to a Locked Read; else 0. |
| DW0 | 30 | Reserved | 1 | |
| DW1 | 42:32 | Dword Count | 11 | Payload size in Dwords (0..1K). I/O read 1, I/O write 0, UR or CA 0, zero-length memory read 1. |
| DW1 | 45:43 | Completion Status | 3 | 000 SC, 001 UR, 100 CA; others invalid. |
| DW1 | 46 | Poisoned Completion | 1 | Set only when user logic detects an error in the following data and wants to signal it via poisoning. |
| DW1 | 47 | Not described | 1 | The table I read gives no field for bit 47. |
| DW1 | 63:48 | Requester ID | 16 | Copy from request. |
| DW2 | 71:64 | Tag | 8 | Copy from request. |
| DW2 | 79:72 | Target Function / Device Number | 8 | Endpoint ARI: [79:72] function. Endpoint non-ARI: [74:72] function, [79:75] unused. Switch upstream non-ARI: [74:72] function; [79:75] device number when relaying. Root port non-ARI: [74:72] function, [79:75] device number (used with bit 88). |
| DW2 | 87:80 | Completer Bus Number | 8 | Used by switch upstream (relay) and root port. |
| DW2 | 88 | Completer ID Enable | 1 | 1: client supplies bus/device/function. 0: IP uses captured bus/device, client supplies function. Endpoint: must be 0. Root port: must be 1. Switch upstream: 0 for self-originated, 1 when relaying. |
| DW2 | 91:89 | Transaction Class | 3 | Copy from request. |
| DW2 | 94:92 | Attributes | 3 | Copy from request (92 No Snoop, 93 Relaxed Ordering, 94 ID-Based Ordering). |
| DW2 | 95 | Force ECRC | 1 | 1 forces ECRC TLP digest on this completion. |

### 2.4 RQ descriptor (user to core), 128 bits [A `Requester-Request-Descriptor-Formats`; [C] cross-check]

Memory, I/O and Atomic Op requests (Table 1):

| Bits | DW | Field | Width | Meaning |
|---|---|---|---|---|
| 1:0 | DW0 | Address Type | 2 | Copied to AT; memory and AtomicOp only: 00 untranslated, 01 translation request, 10 translated, 11 reserved. |
| 63:2 | DW0[31:2], DW1 | Address | 62 | First-Dword address; [63:32] must be 0 for 32-bit addresses. With AT=01b, Address[11:2] must be 0. |
| 74:64 | DW2[10:0] | Dword Count | 11 | 0..1024 Dwords. I/O always 1. Zero-length: count 1 with First_BE all 0. Not checked against payload size, MPS or MRRS. |
| 78:75 | DW2[14:11] | Request Type | 4 | Table 2.1. |
| 79 | DW2[15] | Poisoned Request | 1 | Poisons the outgoing TLP; 0 unless poisoning a bad payload. [C]: not supported for Type 0/1 configuration writes. |
| 87:80 | DW2[23:16] | Requester Function/Device Number | 8 | See mode notes below. |
| 95:88 | DW2[31:24] | Requester Bus Number | 8 | See mode notes below. |
| 103:96 | DW3[7:0] | Tag | 8 | Posted: used. Non-posted: used only if `attr_axisten_if_enable_client_tag` set; otherwise core allocates. [C]: client-tag bits [101:96] used, [103:102] reserved. |
| 119:104 | DW3[23:8] | Completer ID | 16 | Config requests and ID-routed messages only. Legacy: bus 8, device 5, function 3. ARI: bus 8, function 8. |
| 120 | DW3[24] | Requester ID Enable | 1 | 1: use user-supplied bus/device in Requester ID. [C]: endpoint mode requires 0; root port requires 1. |
| 123:121 | DW3[27:25] | Transaction Class | 3 | |
| 126:124 | DW3[30:28] | Attributes | 3 | 124 No Snoop, 125 Relaxed Ordering, 126 ID-Based Ordering. Forced 0 if function's Device Control disables it. |
| 127 | DW3[31] | Force ECRC | 1 | Forces ECRC insertion regardless of function setting. |

Configuration requests (Table 2): bits 1:0 reserved; 7:2 Reg Number (6); 11:8 Extended Reg Number (4); 63:12 reserved (52); 74:64 Dword Count; 78:75 Request Type; 79 Poisoned Request; 87:80 Requester Function/Device; 95:88 Requester Bus; 103:96 Tag; 119:104 Completer ID; 120 Requester ID Enable; 123:121 TC; 126:124 Attributes; 127 Force ECRC.

Vendor-Defined Messages (Table 3): 15:0 Destination ID; 31:16 Vendor ID; 63:32 Vendor-Defined Header (copied to Dword 3 of TL header); 74:64 Dword Count; 78:75 Request Type; 79 Poisoned Request; 87:80 and 95:88 as above; 103:96 Tag; 111:104 Message Code (8); 114:112 Message Routing (copied to r[2:0]); 119:115 Reserved (5); 120 Requester ID Enable; 123:121 TC; 126:124 Attributes; 127 Force ECRC.

ATS Messages (Table 4, Invalid Request / Invalid Completion / Page Request / PRG Response): 63:0 ATS Header (copied into Dwords 2 and 3 of TL header); remainder as Vendor-Defined (74:64 through 127, same positions).

All other messages (Table 5): 15:0 Snoop Latency (LTR), 31:16 No-Snoop Latency (LTR), 35:32 OBFF Code (1111b CPU Active, 0001b OBFF, 0000b Idle), 63:36 reserved; remainder as Vendor-Defined (74:64 through 127).

Requester Function/Device and Bus Number by mode (Tables 1 to 5):

| Mode | [87:80] | [95:88] |
|---|---|---|
| Endpoint, ARI | function number | lower 5 bits = Function ID[12:8], upper 3 reserved |
| Endpoint, non-ARI | [82:80] function; [87:83] unused | not stated |
| Switch upstream (EP mode in IP), ARI | as Endpoint ARI | as Endpoint ARI |
| Switch upstream, non-ARI | [82:80] function; [87:83] unused if switch-originated, else originating requester's device number | unused if switch-originated, else originating bus number; used with Requester ID Enable |
| Root port (downstream) | function number; non-ARI: [87:83] device number | requester bus number; used with Requester ID Enable |

### 2.5 RC descriptor (core to user), 96 bits [A `Requester-Completion-Descriptor-Format`; fields confirmed against [C]]

| DW | Bits | Field | Width | Meaning |
|---|---|---|---|---|
| DW0 | 11:0 | Lower Address | 12 | Low 12 bits of first requested byte from the Split Completion Table. Error completions: only [6:0] valid. Reserved/0 for ATS translation requests. |
| DW0 | 15:12 | Error Code | 4 | Table below. |
| DW0 | 28:16 | Byte Count | 13 | Remaining bytes including this payload, 0..4096. I/O completions: 4. Zero-length memory read: 1 with 1-DW dummy payload. |
| DW0 | 29 | Locked Read Completion | 1 | 1 for completion to Locked Read. |
| DW0 | 30 | Request Completed | 1 | Set on the final completion of a request (normal or error). Do not reuse a tag until a matching tag with this bit set is seen. |
| DW0 | 31 | Not described | 1 | No field listed. |
| DW1 | 42:32 | Dword Count | 11 | Payload Dwords of this packet. I/O read 1, I/O write 0, zero-length memory read 1. |
| DW1 | 45:43 | Completion Status | 3 | 000 SC, 001 UR, 010 CRS, 100 CA. Others not defined. |
| DW1 | 46 | Poisoned Completion | 1 | Poison bit of completion TLP was set; treat payload as corrupted. |
| DW1 | 47 | Not described | 1 | No field listed. |
| DW1 | 63:48 | Requester ID | 16 | |
| DW2 | 71:64 | Tag | 8 | |
| DW2 | 87:72 | Completer ID | 16 | Legacy: bus 8, device 5, function 3. ARI: bus 8, function 8. |
| DW2 | 88 | Reserved | 1 | |
| DW2 | 91:89 | Transaction Class | 3 | |
| DW2 | 94:92 | Attributes | 3 | 92 No Snoop, 93 Relaxed Ordering, 94 reserved. |
| DW2 | 95 | Reserved | 1 | |

RC Error Code encodings (bits 15:12) [A]:

| Code | Meaning |
|---|---|
| 0000 | Normal termination, all data received |
| 0001 | Completion TLP is poisoned |
| 0010 | Request ended by completion with UR, CA or CRS status |
| 0011 | Request ended by completion with no data, or byte count exceeded expected |
| 0100 | Tag matches an outstanding request but Requester ID, TC or Attr does not |
| 0101 | Starting address error (low address bits did not match next expected byte) |
| 0110 | Invalid tag (matches no outstanding request) |
| 1000 | [A]: unused for PFs, for VFs the VF is not enabled. [C PG156]: terminated by Function-Level Reset (FLR). See 7.4. |
| 1001 | Completion timeout. Only bit 30, Requester Function [55:48] and Tag [71:64] valid. (Core sends a dummy descriptor not tied to a received TLP [A `Handling-of-Completion-Errors`].) |

Codes 0111 and 1010..1111 are not defined in the sources read. For 1000 (FLR) and 1001 the valid fields are bit 30, Requester Function [55:48], Tag [71:64].

---

## 3. Rules

### 3.1 Data alignment modes [A `Data-Alignment-Options`, interface-intro pages]

One option is applied to all four interfaces by the IP catalog; advanced users can set RQ/RC and CQ/CC pairs separately. Address-aligned RC requires address-aligned RQ.

64/128/256-bit:
* Dword-aligned: payload starts in the Dword position immediately after the descriptor.
  * CQ first valid byte lane: `n = (16 + (A mod 4)) mod w`, A = request address (0 for messages), w = bus width in bytes.
  * CC first valid byte lane: `n = (12 + (A mod 4)) mod w`, A = Lower Address from the descriptor.
  * RQ: payload's first Dword follows descriptor's last Dword; `addr_offset` must be 0.
  * RC: payload's first Dword follows the 96-bit descriptor immediately.
* Address-aligned: payload starts in a new beat after the descriptor, first valid byte at lane `n = A mod w`. Gaps are null-filled.
  * CC: only memory/I-O read completions use A mod w; all other completions place payload at lane 0.
  * RQ: user supplies the byte lane in `addr_offset[2:0]` (mod 4).
  * RC: position follows the address bits the user supplied on RQ and the core stored with the request.

512-bit:
* Dword-aligned: `n = (S + D + (A mod 4)) mod 64`; S = descriptor start lane (0 or 32 on CQ; 0/16/32/48 on RC), D = descriptor size (12 or 16), A as above. CQ example: S=0, A mod 4 = 2 gives lane 18.
* 128b address-aligned: `n = (S + 16 + (A mod 16)) mod 64`. Descriptor and payload never share a 128-bit sub-beat. Descriptor at 0: payload lane 16, 20, 24 or 28. Descriptor at 32: payload lane 48, 52, 56, 60 (CQ). Not supported together with straddle.
* RQ: `addr_offset[3:0]` carries the offset (units of 4 bytes) of the first payload Dword; must be 0 in Dword mode.
* RC address-aligned: descriptor in first 128-bit quarter, payload from the second; offset from `addr_offset` of the matching RQ request.

Dword-aligned mode is stated to perform better than address-aligned.

### 3.2 Packet framing, `tkeep`, `tlast`, `tvalid`, `tready`

Applies to every interface when straddle is off [A `Completer-Memory-Write-Operation`, `Requester-Memory-Write-Operation`, `Completions-with-Successful-Completion-Status`, `Transfer-of-Completions-with-Data`; [B]].

* A TLP is one AXI4-Stream packet: descriptor first, then payload only if the TLP has one. A TLP without payload is a single beat.
* `tvalid` of the sender stays asserted for the whole packet. For user-driven interfaces (CC, RQ), deasserting `tvalid` mid-packet is an error and the core nullifies the TLP.
* `tlast` asserted in the last beat of every packet (all interfaces when straddle is off).
* `tkeep[i]` = Dword i valid. Bits are 1 contiguously from the first descriptor Dword through the last payload Dword, including null gap bytes between descriptor and payload (address-aligned). A bit may be 0 only in the last beat and only when the packet does not fill the bus width.
* The receiver may deassert `tready` at any time; a transfer occurs only when both `tvalid` and `tready` are high. The sender must hold data and `tvalid` while `tready` is low. CC/RQ: do not change `tdata`, `tlast` (and tuser sampled fields) while `tready` is low.
* CC without payload alignment: no valid-byte signals exist on CC and RQ; invalid bytes are written as null bytes and the receiver ignores them (CC) [A `Completions-with-Successful-Completion-Status`].
* `byte_en` (CQ, RC tuser) marks valid payload bytes (never descriptor/null bytes). Payload over 2 Dwords: 1s contiguous from payload start. 2 Dwords or fewer: may be non-contiguous. Zero-length memory write (CQ) and zero-length read completion (RC) carry a 1-DW payload with `byte_en` all 0.
* A memory read request on CQ is a single-beat packet: 16-byte descriptor only. `first_be`/`last_be` are valid only in the first beat. Zero-length read: Dword count 1, both enables 0.
* Memory write on RQ: payload must not exceed the configured maximum payload size and must not cross a 4 KB boundary. Zero-length write: dummy 1-DW payload with `first_be` = `last_be` = 0. For 2 Dwords or fewer 1s need not be contiguous; otherwise they must be contiguous.

### 3.3 Where the descriptor sits

* CQ and RQ descriptors are 16 bytes; CC and RC descriptors 12 bytes.
* RQ: first two beats on 64-bit, first beat on 128/256-bit [A]. 512-bit: always in the first beat of the TLP.
* `is_sop[0]` / `sop` marks the beat carrying the first descriptor byte.
* Payload follows immediately (Dword-aligned) or starts the next beat / next 128-bit sub-beat (address-aligned), per 3.1.
* CC error completions (UR, CA): one packet of 8 Dwords. Dwords 1..3 are the CC descriptor; Dword 4 copies `first_be[3:0]`, `last_be[3:0]`, `tph_present`, `tph_type[1:0]`, `tph_st_tag[7:0]` from the request `m_axis_cq_tuser`; Dwords 5..8 append the four request-descriptor Dwords. The core logs the trailing five Dwords in the AER header log. [A `Completions-with-Error-Status-UR-and-CA`; the page does not give the field values for the three descriptor Dwords beyond the descriptor format.]
* Completions to non-posted requests: user must return a completion for every non-posted request. Large data is split by user logic when it exceeds the maximum payload, each Split Completion its own packet with its own 12-byte descriptor. Completions for different requests may be sent in any order; Split Completions of the same request must be in order [A `Completer-Memory-Read-Operation`].

### 3.4 Straddle

Enabled at core customization; works only in Dword-aligned mode. When enabled the interface becomes a continuous stream with no packet boundaries: `tkeep` all 1s and `tlast` 0 (core-driven CQ/RC), and the core ignores `tkeep`/`tlast` on user-driven CC/RQ. TLP boundaries come only from tuser `is_sop*`, `is_sop*_ptr`, `is_eop*`, `is_eop*_ptr`.

| Interface | Max TLPs starting per beat | Start lanes | Rules |
|---|---|---|---|
| CQ (512) | 2 | `is_sop0_ptr` in {lane 0, lane 32}; `is_sop1_ptr` = lane 32 only | New TLP can start in the beat in which the previous ends if that TLP ends on or before Dword 7. A TLP starts at lane 32 only if the previous TLP ends in this beat (`is_eop[0]`). `is_sop[1]` requires `is_eop[0]`. `is_eop1_ptr` = 11..15 (second TLP starts at lane 32). |
| CC (512) | 2 | lane 0, lane 32 | Same shape. `is_eop[1]` only when `is_eop[0]` and `is_sop[0]` set. `is_eop1_ptr` = 10..15. |
| RQ (512) | 2 | lane 0, lane 32 | Same as CC. `first_be[7:4]`, `last_be[7:4]`, `addr_offset[3:2]` carry second-TLP info. `is_eop1_ptr` = 10..15. |
| RC (512) | 4 | lanes 0, 16, 32, 48 via `is_sop0..3_ptr` | `is_sop` = 0000/0001/0011/0111/1111. `is_sop1_ptr` 1..3, `is_sop2_ptr` 2..3, `is_sop3_ptr` 3 only (Dword offsets 4, 8, 12 map to lanes 16, 32, 48); start pointers ascend. `is_eop0_ptr` 0..15, `is_eop1_ptr` 6..15, `is_eop2_ptr` 10..15, `is_eop3_ptr` 14..15. |
| RC (256) | 2 | lanes 0, 16 | New completion can start in the beat in which the previous ends if it ends at or before Dword 3. Lane 16 start only if a previous TLP continues in this beat and ends in it. `is_sof_1` implies `is_sof_0` and `is_eof_0[0]`. `is_eof_1[3:1]` = 6 or 7. |

For RC the ranges 6..15 / 10..15 / 14..15 were produced by the fetch tool from the page's constraint prose; they follow from the ascending-start rule but I did not see them printed as a table in a source I read directly. The CQ, CC, RQ rules ("11..15", "10..15") likewise come from [A] page text.

`discontinue` with straddle: no new TLP starts in the same beat as a TLP terminated by `discontinue` (CC, RQ, CQ, RC).

### 3.5 Discontinue / abort

* CQ and RC (core to user): asserted in the last beat of a payload TLP; user must discard the whole TLP. Never asserted for a TLP without payload.
* CC and RQ (user to core): may be asserted in any beat of the TLP (RQ: not the first beat; RQ: invalid for non-posted TLPs). Alternatively the packet may simply continue to the end; the error is then sticky. `discontinue` only while `tvalid` high, sampled only when `tready` high, must be held until `tready`. On endpoints the core reports an Uncorrectable Internal Error via AER. [B tuser tables; A `Aborting-a-Transfer`]
* `tlast` may be asserted in the cycle `discontinue` is signaled to end the packet immediately [A].

### 3.6 Ordering

Receive side [A `Receive-Transaction-Ordering`, Table 1]:

| Row passes column | Posted | Non-Posted | Completion |
|---|---|---|---|
| Posted | No | Yes | Yes |
| Non-Posted | No | No | Yes |
| Completion | No, or Yes with Relaxed Ordering | Yes | No |

* CQ: posted requests may pass non-posted requests; with no credit backpressure (section 4.1), posted and non-posted are delivered in link-receive order.
* RC: completions may not pass posted requests unless Relaxed Ordering is set; the core does not start a completion until earlier posted TLPs are fully transferred.
* After delivery the user must enforce any ordering it needs.

Transmit side [A `Transmit-Transaction-Ordering`, `Maintaining-Transaction-Order`]:

* The core does not reorder within RQ or within CC. Once merged, RQ/CC relative order is not predictable.
* To order a request before a later CC completion, tag the request with `seq_num` in `s_axis_rq_tuser` and wait for the matching `pcie_rq_seq_num*` + valid before starting the completion on CC. The same wait applies before signaling an MSI/MSI-X interrupt after a request.
* After a sequence number appears, any completion the core transmits afterward is guaranteed not to pass that posted request in the internal pipeline.

### 3.7 Completion handling on RC [A `Handling-of-Completion-Errors`]

* The core matches each received completion to the Split Completion Table (256 entries) and reports errors in the 4-bit Error Code.
* Request Completed (bit 30) marks the final completion of a request.
* Core-managed tags: the tag is not reused until all completions arrive or the request times out. Client-managed tags: do not reuse until Request Completed is set.
* Code 0100/0101: discard data after the descriptor; if Request Completed clear, keep discarding for that tag until it is set. Code 0110: discard data.
* Parity bits on RC tuser are valid for descriptor bytes and payload bytes enabled by `byte_en`.

---

## 4. Flow control, credits and tags

### 4.1 CQ non-posted selective backpressure [A `Selective-Flow-Control-for-Non-Posted-Requests`; B Table 2-14]

| Port | Dir | Width (PG213) | Meaning |
|---|---|---|---|
| `pcie_cq_np_req` | I | 2 [B Table 2-14; B Table A-2] | 00 no change; 01 add 1 credit; 10 or 11 add 2 credits. Need not align with packet transfers. May be tied 11 permanently if no selective backpressure is needed. |
| `pcie_cq_np_req_count` | O | 6 | Current credit count, max 32. Updates lag the input by several cycles. |

Internal counter: reset to 0. Each cycle after reset: if `np_req` nonzero and no NP request delivered that cycle, add 1 (01) or 2 (10/11), saturating at 32. If `np_req` = 00 and one NP request delivered, subtract 1; two delivered, subtract 2; saturating at 0. Otherwise unchanged. With credit 0 the core stops delivering NP requests (they accumulate in its FIFO) while posted requests keep flowing; when credit returns the accumulated NP requests that arrived before already-delivered posted requests are delivered first, then link order resumes. [A]. In [C] (PG156) `pcie_cq_np_req_count` resets on `user_reset` and on deassertion of `user_lnk_up`; I did not see that statement in PG213.

### 4.2 Requester non-posted resources [A `Configuration-Status-Interface`, `Avoiding-Head-of-Line-Blocking-for-Posted-Requests`]

| Port | Dir | Width | Encoding |
|---|---|---|---|
| `pcie_tfc_nph_av` | O | 4 | 0000 none; 0001..1110 = 1..14; 1111 = 15 or more. |
| `pcie_tfc_npd_av` | O | 4 | Same scale (the table lists 1110 as "14 or more" for npd and "14" for nph). |
| `pcie_rq_tag_av` | O | 4 | Free tags for non-posted requests, same scale. |

Values do not reflect requests sent in the most recent cycles: [A Configuration-Status-Interface] says up to 8 cycles; [A Avoiding-Head-of-Line-Blocking...] says 2 user clock cycles; [B Table 2-24] says "8 or fewer cycles". The user must subtract non-posted requests it sent in that window. At zero stop sending non-posted packets; the core does not drop packets sent past zero but the counts become inaccurate. `cfg_fc_nph`/`cfg_fc_npd` with `cfg_fc_sel` = transmit credits available give similar information.

### 4.3 Tag management [A `Tag-Management-for-Non-Posted-Transactions`]

* A Split Completion Table holds up to 256 outstanding non-posted transactions; completions matched by 8-bit tag.
* Core-managed tags (default; "Enable Client Tag" not set): the core allocates tags and reports them on `pcie_rq_tag0[7:0]` / `pcie_rq_tag1[7:0]` with `pcie_rq_tag_vld0` / `pcie_rq_tag_vld1` high for one cycle. `vld0`+`vld1` together (straddle only) = two tags, `tag0` for the earlier request. `vld1` is never asserted without `vld0`. Without straddle only `tag0` is used. Tags can arrive several cycles after the request beat and are delivered in FIFO order (the user can keep sending requests). When the outstanding limit is reached the core deasserts `s_axis_rq_tready`.
* Client-managed tags (Enable Client Tag): the user supplies the tag in the RQ descriptor bits 103:96 (descriptor attribute `attr_axisten_if_enable_client_tag`) and must avoid duplicates among outstanding non-posted requests; the core does not check uniqueness or table-full.
* Tag-valid timing from [B] Table 2-10: tag bus data valid for one cycle when `pcie_rq_tag_vld0` is high.

### 4.4 Sequence numbers [A `Maintaining-Transaction-Order`; B Tables 2-10, 2-19]

* Optional; used for posted requests (memory writes and messages). 6 bits on `seq_num0[5:0]` / `seq_num1[5:0]` in 512-bit RQ tuser; 64/128/256 [B v1.1]: `seq_num[3:0]` at 27:24 plus `seq_num[5:4]` at 61:60.
* When a posted request reaches the internal stage past which a completion cannot overtake it, the core asserts `pcie_rq_seq_num_vld0` for one cycle with `pcie_rq_seq_num0[5:0]`. If a second one reaches that stage in the same cycle, `vld1`/`seq_num1`. User must monitor both.
* [B v1.1 `pcie_rq_seq_num0` text for 64/128/256 mentions `pcie_rq_seq_num0[3:0]`]; the table width is 6.

### 4.5 Max payload, max read request, extended tags

* `cfg_max_payload[1:0]` and `cfg_max_read_req[2:0]` are listed in section 5.3.
* Request payload must not exceed the configured maximum payload size and must not cross 4 KB (3.2). Dword Count in the RQ descriptor is not checked against MPS or MRRS [A].
* Extended tags: not found. The tag management page does not discuss extended tags; the descriptor tag field is 8 bits. See Not found.

---

## 5. Configuration, status, management and interrupt ports

Widths and meanings are from [A] unless marked. Where [A] did not return a page I used [B] (v1.1). Pulse/level is as stated by the source; "level (inferred)" means the source did not say.

### 5.1 Clock, reset, link up [A `Clock-and-Reset-Interface`; B Tables 2-33, 3-2]

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `user_clk` | O | 1 | Fixed frequency of 62.5, 125 or 250 MHz chosen in the IDE [A, B]. See 1.1 for 512-bit clocks. |
| `user_reset` | O | 1 | Deasserts synchronously with `user_clk`; asserts and deasserts asynchronously with `sys_reset`; also asserts for in-band reset events (Hot Reset, Link Disable) [A]. [B Table 3-2] lists it active High. |
| `user_lnk_up` | O | 1 | Active high: the core has link up with the host [B Table 3-2]. Not found in [A] pages read. |
| `sys_clk` | I | 1 | 100 MHz reference. |
| `sys_clk_gt` | I | 1 | GT reference; must come directly from an IBUFDS_GTE. |
| `sys_reset` | I | 1 | Asynchronous, active-low by default. |
| `phy_rdy_out` | O | 1 | GT wizard ready [A]. |

### 5.2 Management interface (config space access) [B Table 2-23; A `Configuration-Management-Interface`]

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_mgmt_addr` | I | 10 | Dword address (not byte address). Example: Command/Status = 01h. |
| `cfg_mgmt_function_number` | I | 8 | Function selected. |
| `cfg_mgmt_write` | I | 1 | Active-high write enable. |
| `cfg_mgmt_write_data` | I | 32 | |
| `cfg_mgmt_byte_enable` | I | 4 | Bit 0 = `write_data[7:0]`. |
| `cfg_mgmt_read` | I | 1 | Active-high read enable. |
| `cfg_mgmt_read_data` | O | 32 | Valid when `cfg_mgmt_read_write_done` is asserted. |
| `cfg_mgmt_read_write_done` | O | 1 | One-cycle pulse when the operation completes. |
| `cfg_mgmt_debug_access` | I | 1 | Root-port mode, write to Type 1 register: forces write of certain read-only fields. |

Write: hold addr, function number, write data, byte enable and `write` stable until `read_write_done`; deassert `write` in the cycle after `done` [A]. Reads are qualified by `done` [A]. How long `done` takes (it can be several cycles) is not given numerically.

### 5.3 Status [A `Configuration-Status-Interface`]

| Port | Dir | Width | Meaning / encoding |
|---|---|---|---|
| `cfg_phy_link_down` | O | 1 | 1 = link down (LinkUp variable 0), 0 = up. Held 0 while reset asserted. |
| `cfg_phy_link_status` | O | 2 | 00 no receiver detected, 01 link training, 10 link up with DL initialization in progress, 11 link up with DL initialization complete. |
| `cfg_negotiated_width` | O | 3 | 000 x1, 001 x2, 010 x4, 011 x8, 100 x16; others reserved. Valid when `cfg_phy_link_status` = 11. |
| `cfg_current_speed` | O | 2 | 00 2.5 GT/s, 01 5.0 GT/s, 10 8.0 GT/s, 11 reserved for PCIE4 (16.0 GT/s for PCIE4C). [A]. [B] lists only 00/01/10. |
| `cfg_max_payload` | O | 2 | Device Control [7:5]: 00 128 B, 01 256 B, 10 512 B, 11 1024 B. |
| `cfg_max_read_req` | O | 3 | Device Control [14:12]: 000 128 B, 001 256 B, 010 512 B, 011 1024 B, 100 2048 B, 101 4096 B. |
| `cfg_function_status` | O | 16 | 4 bits per PF, in order {I/O Space Enable, Memory Space Enable, Bus Master Enable, INTx Disable}: Function 0 bits 3:0, Function 1 bits 7:4, Function 2 bits 11:8, Function 3 bits 15:12. [B] lists bit 0 IO enable, 1 memory, 2 bus master, 3 INTx disable for function 0, same pattern for 1..3. |
| `cfg_vf_status` | O | 504 | [A]: deprecated (PL-PCIE5). 2 bits per VF: configured/enabled, Bus Master Enable. |
| `cfg_function_power_state` | O | 12 | 3 bits per PF (PF0 [2:0] .. PF3 [11:9]): 000 D0_uninitialized, 001 D0_active, 010 D1, 100 D3_hot. |
| `cfg_vf_power_state` | O | 756 | Same encoding, 3 bits per VF. [A]: deprecated. |
| `cfg_link_power_state` | O | 2 | 00 L0, 01 TX L0s, 10 L1, 11 L2/3 ready. Valid when `cfg_phy_link_status` = 11. |
| `cfg_local_error_out` | O | 5 | Priority-ranked local error code (table below). |
| `cfg_local_error_valid` | O | 1 | One-cycle pulse when `cfg_local_error_out` is valid. |
| `cfg_err_cor_out` | O | 1 | One-cycle pulse on unmasked correctable error. Endpoint mode; multifunction = OR. |
| `cfg_err_nonfatal_out` | O | 1 | One-cycle pulse, unmasked non-fatal error (endpoint and root-port local errors). |
| `cfg_err_fatal_out` | O | 1 | One-cycle pulse, unmasked fatal error. |
| `cfg_rx_pm_state` | O | 2 | Valid when `cfg_ltssm_state` = L0: 0 not in L0s, 1 entry, 2 idle, 3 FTS. |
| `cfg_tx_pm_state` | O | 2 | Same encoding. |
| `cfg_ltssm_state` | O | 6 | See table. |
| `cfg_rcb_status` | O | 4 | RCB per PF (0 = 64 B, 1 = 128 B). RC mode: bit 0 only. |
| `cfg_dpa_substate_change` | O | 4 | One-cycle pulse when a PF's DPA state changes (bit 0 PF0, bit 1 PF1). Endpoint only. |
| `cfg_obff_enable` | O | 2 | 00 disabled, 01 message variation A, 10 message variation B, 11 WAKE#. |
| `cfg_pl_status_change` | O | 1 | Root-port interrupt for link bandwidth change or link equalization request; inactive in endpoint mode. |
| `cfg_tph_requester_enable` | O | 4 | Per PF. |
| `cfg_tph_st_mode` | O | 12 | 3 bits per PF. |
| `cfg_vf_tph_requester_enable` | O | 252 | Per VF. |
| `cfg_vf_tph_st_mode` | O | 756 | 3 bits per VF. |
| `pcie_tfc_nph_av`, `pcie_tfc_npd_av`, `pcie_rq_tag_av` | O | 4 | Section 4.2. |

`cfg_local_error_out` codes (priority in parentheses; 0 is highest) [A]:

| Code | Meaning | Prio |
|---|---|---|
| 00000 | Reserved | |
| 00001 | Physical Layer Error Detected | 21 |
| 00010 | Link Replay Timeout | 17 |
| 00011 | Link Replay Rollover | 18 |
| 00100 | Link Bad TLP Received | 15 |
| 00101 | Link Bad DLLP Received | 16 |
| 00110 | Link Protocol Error | 10 |
| 00111 | Replay Buffer RAM Correctable ECC | 27 |
| 01000 | Replay Buffer RAM Uncorrectable ECC | 4 |
| 01001 | Receive Posted Request RAM Correctable ECC | 25 |
| 01010 | Receive Posted Request RAM Uncorrectable ECC | 2 |
| 01011 | Receive Completion RAM Correctable ECC | 26 |
| 01100 | Receive Completion RAM Uncorrectable ECC | 3 |
| 01101 | Receive Posted Buffer Overflow | 6 |
| 01110 | Receive Non-Posted Buffer Overflow | 7 |
| 01111 | Receive Completion Buffer Overflow | 8 |
| 10000 | Flow Control Protocol Error | 9 |
| 10001 | Transmit Parity Error Detected | 5 |
| 10010 | Unexpected Completion Received | 20 |
| 10011 | Completion Timeout Detected | 19 |
| 10100 | AXI4ST RQ INTFC Packet Drop | 22 |
| 10101 | AXI4ST CC INTFC Packet Drop | 23 |
| 10110 | AXI4ST CQ Poisoned Drop | 24 |
| 10111 | axi2cfg_rq_parity_error_detected_i | 1 |
| 11000 | axi2cfg_cc_parity_error_detected_i | 0 |
| 11001..11111 | Reserved | |

The priorities differ from [B Table 2-24] (v1.1), where for example 00001 is Priority 16, 10111 is "user-detected internal correctable (Priority 23)" and 11000 "user-detected internal uncorrectable (Priority 0)". Also [A] lists `cfg_local_error_valid`/`cfg_local_error_out` as outputs, whereas [B Table A-1] marks them as inputs ("I") in the migration table; the status-table entries in both are outputs.

`cfg_ltssm_state[5:0]` [A, B identical]: 00 Detect.Quiet, 01 Detect.Active, 02 Polling.Active, 03 Polling.Compliance, 04 Polling.Configuration, 05 Configuration.Linkwidth.Start, 06 Configuration.Linkwidth.Accept, 07 Configuration.Lanenum.Accept, 08 Configuration.Lanenum.Wait, 09 Configuration.Complete, 0A Configuration.Idle, 0B Recovery.RcvrLock, 0C Recovery.Speed, 0D Recovery.RcvrCfg, 0E Recovery.Idle, 10 L0, 11..16 reserved, 17 L1.Entry, 18 L1.Idle, 19..1A reserved, 20 Disabled, 21 Loopback_Entry_Master, 22 Loopback_Active_Master, 23 Loopback_Exit_Master, 24 Loopback_Entry_Slave, 25 Loopback_Active_Slave, 26 Loopback_Exit_Slave, 27 Hot_Reset, 28 Recovery_Equalization_Phase0, 29 ..Phase1, 2A ..Phase2, 2B ..Phase3. (0F and 1B..1F, 2C..3F not listed.)

### 5.4 Control interface [A `Configuration-Control-Interface`; B Table 2-30]

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_hot_reset_in` | I | 1 | RP mode: drives LTSSM to hot reset; hold until it enters Hot_Reset. |
| `cfg_hot_reset_out` | O | 1 | EP mode: EP entered hot reset. |
| `cfg_config_space_enable` | I | 1 | EP: 0 returns CRS to config requests, 1 normal. Hold asserted while DRP attribute loads complete. Not used in RP. |
| `cfg_dsn` | I | 64 | PF0 Device Serial Number: [31:0] lower Dword (offset 0x4), [63:32] upper (offset 0x8). Pulse `user_cfg_input_update` after it stabilizes if not static [B]. |
| `cfg_ds_bus_number` | I | 8 | Downstream-port RID bus number used in internally generated TLPs. |
| `cfg_ds_device_number` | I | 5 | Same, device. |
| `cfg_ds_function_number` | I | 3 | [B]; [A] control page lists no `cfg_ds_function_number` in the table although its text mentions one; [B Table A-3] marks it deprecated. |
| `cfg_ds_port_number` | I | 8 | Port number in Link Capabilities [A only]. |
| `cfg_power_state_change_interrupt` | O | 1 | Asserted when a PF/VF moves to D1 or D3; held high until `cfg_power_state_change_ack`. While high, config read/write completions are withheld. Function number appears on `cfg_ext_function_number[7:0]` [B]. |
| `cfg_power_state_change_ack` | I | 1 | One-cycle pulse; may be held high permanently. |
| `cfg_err_cor_in` | I | 1 | One-cycle pulse: user logic detected correctable internal error; core sets Corrected Internal Error Status in AER. Not function-specific. |
| `cfg_err_uncor_in` | I | 1 | One-cycle pulse: uncorrectable internal error. |
| `cfg_flr_done` | I | 4 | Bit i pulses when PF i reset complete; core deasserts `cfg_flr_in_process[i]`. |
| `cfg_flr_in_process` | O | 4 | Bit i high while PF i FLR in progress; held until `cfg_flr_done`. |
| `cfg_vf_flr_done` | I | 1 | VF FLR complete strobe. |
| `cfg_vf_flr_func_num` | I | 8 | VF number with `cfg_vf_flr_done`: 8'h04..8'hFF = VF0..VF251; 00..03 reserved. |
| `cfg_vf_flr_in_process` | O | 252 | Bit i = VF i FLR in progress. [A]: deprecated. |
| `cfg_req_pm_transition_l23_ready` | I | 1 | EP: moves core to L23_READY; link goes to L3 (hard reset required to resume). Can be tied 0. Unused in RC mode. |
| `cfg_link_training_enable` | I | 1 | 1 enables LTSSM; 0 holds it in Detect.Quiet. |
| `cfg_bus_number` | O | 8 | Bus number captured from received Type 0 CfgWr; valid in endpoint configuration only. |
| `cfg_vend_id` | I | 16 | Vendor ID, all PFs. |
| `cfg_subsys_vend_id` | I | 16 | Subsystem Vendor ID, all PFs. |
| `cfg_dev_id_pf0..pf3` | I | 16 each | Device ID per PF. |
| `cfg_rev_id_pf0..pf3` | I | 8 each | Revision ID per PF. |
| `cfg_subsys_id_pf0..pf3` | I | 16 each | Subsystem ID per PF. |

Power management interface [A, B Table 2-22]: `cfg_pm_aspm_l1_entry_reject` I 1 (downstream port rejects L1 entry); `cfg_pm_aspm_tx_l0s_entry_disable` I 1 (port cannot enter TX L0s).

Interface-name search note: no `cfg_dev_ctrl` port exists in the tables read. Device Control fields are exposed through `cfg_max_payload`, `cfg_max_read_req`, `cfg_function_status`.

### 5.5 Flow-control interface [A `Configuration-Flow-Control-Interface`; B Table 2-29]

| Port | Dir | Width |
|---|---|---|
| `cfg_fc_ph` | O | 8 |
| `cfg_fc_pd` | O | 12 |
| `cfg_fc_nph` | O | 8 |
| `cfg_fc_npd` | O | 12 |
| `cfg_fc_cplh` | O | 8 |
| `cfg_fc_cpld` | O | 12 |
| `cfg_fc_sel` | I | 3 |

`cfg_fc_sel` encoding [A v1.3]: 000 receive credits available to link partner, 001 reserved, 010 receive credits consumed by link partner, 011 reserved, 100 transmit credits available, 101 transmit credit limit, 110 transmit credits consumed, 111 reserved. [B v1.1] gives a different list (000 receive credits available to link partner, 010 receive credits used, 011 space available in receive buffer, 100 transmit credits available, 101 receive credit limit, 110 transmit credits used, 001 and 111 reserved). Infinite credit: 8'h80 (header) and 12'h800 (data) when `cfg_fc_sel` = 100; 8'h00 / 12'h000 for all other selections. For 000 the value reflects unused receive FIFO space and should be used only as an approximate fullness indicator.

### 5.6 Interrupt controller interface [A `Legacy-Interrupt-Interface`, `MSI-Interrupt-Interface`, `MSI-X-Interrupt-External-Interface`, `MSI-X-Interrupt-Internal-Interface`; B Table 2-31]

Legacy:

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_interrupt_int` | I | 4 | INTA..INTD. Assert sends Assert_INTx, deassert sends Deassert_INTx (endpoint). Level. |
| `cfg_interrupt_sent` | O | 1 | Pulse after the core sent the Assert/Deassert message. |
| `cfg_interrupt_pending` | I | 4 | Per-function pending bit, wired to PCI Status interrupt-pending (level, inferred). |

MSI:

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_interrupt_msi_enable` | O | 4 | MSI Enable per PF0..3. |
| `cfg_interrupt_msi_int` | I | 32 | One of 32 interrupt conditions; set the function number first, then pulse exactly one bit for one cycle. The core registers a 0-to-1 transition. Wait for `sent` or `fail` before the next. |
| `cfg_interrupt_msi_function_number` | I | 8 | A: 00..03 PF0..PF3, 04..FF VF0..VF252. B: 00..03 PF0..3, 40..7F VF0..63; other values reserved. (Differs by version.) |
| `cfg_interrupt_msi_sent` | O | 1 | One-cycle pulse: MSI or MSI-X message sent. |
| `cfg_interrupt_msi_fail` | O | 1 | One-cycle pulse: MSI or MSI-X aborted before sending; retry. |
| `cfg_interrupt_msi_mmenable` | O | 12 | Multiple Message Enable, 3 bits per PF: 000 1 vector, 001 2, 010 4, 011 8, 100 16, 101 32. |
| `cfg_interrupt_msi_pending_status` | I | 32 | Pending status for a PF's MSI, latched when `..._data_enable` pulses. |
| `cfg_interrupt_msi_pending_status_function_num` | I | 2 | Target PF 00..11. |
| `cfg_interrupt_msi_pending_status_data_enable` | I | 1 | One-cycle strobe. |
| `cfg_interrupt_msi_mask_update` | O | 1 | One-cycle pulse when an enabled PF's MSI Mask register changes. |
| `cfg_interrupt_msi_select` | I | 2 | Selects PF for mask read; result on `cfg_interrupt_msi_data` one cycle later. |
| `cfg_interrupt_msi_data` | O | 32 | MSI mask register of the selected PF. |
| `cfg_interrupt_msi_attr` | I | 3 | Bit 0 No Snoop, bit 1 Relaxed Ordering, bit 2 ID-Based Ordering; sampled on the 0-to-1 transition of `msi_int` (or `msix_int`). |
| `cfg_interrupt_msi_tph_present` | I | 1 | TPH present; set while `msi_int`/`msix_int` is asserted. |
| `cfg_interrupt_msi_tph_type` | I | 2 | Sampled on the 0-to-1 transition. |
| `cfg_interrupt_msi_tph_st_tag` | I | 8 | Sampled on the 0-to-1 transition. |

MSI-X external:

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_interrupt_msix_enable` | O | 4 | MSI-X Enable per PF. |
| `cfg_interrupt_msix_mask` | O | 4 | MSI-X Function Mask per PF. |
| `cfg_interrupt_msix_vf_enable` | O | 252 | Per VF; [A]: deprecated (PL-PCIE5). |
| `cfg_interrupt_msix_vf_mask` | O | 252 | Per VF; deprecated. |
| `cfg_interrupt_msix_address` | I | 64 | Address for MSI-X when the table is in user memory; captured on the 0-to-1 transition of `cfg_interrupt_msix_int`. |
| `cfg_interrupt_msix_data` | I | 32 | Data; same capture. |
| `cfg_interrupt_msix_int` | I | 1 | Request MSI-X; latches the other inputs on its 0-to-1 transition. Wait for `msi_sent` or `msi_fail` before another. |
| `cfg_interrupt_msix_vec_pending` | I | 2 | Used only when the core holds the MSI-X Table and PBA: 00 normal interrupt (masked vector sets its Pending bit and sends later; `msi_sent` pulses in both cases), 01 query Pending bit (no TLP; status returned on `cfg_interrupt_msix_vec_pending_status`; function number on `cfg_interrupt_msi_function_number`), 10 clear Pending bit (returns previous state; no TLP), 11 not defined in the source. |
| `cfg_interrupt_msix_vec_pending_status` | O | 1 | Pending bit status in response to query or clear. |

MSI-X internal (table and PBA inside the core): `cfg_interrupt_msi_int` is 8 bits wide (one-hot, 8 vectors per function) in this mode [A `MSI-X-Interrupt-Internal-Interface`, B Table 2-31]. Remaining signals are those defined in the MSI/MSI-X external tables above. Identification inputs: function number on `cfg_interrupt_msi_function_number[7:0]` and the vector on `cfg_interrupt_msi_int`; with the table in user memory use address/data/function number instead.

### 5.7 Received / transmitted messages and extended config

Received message [A `Configuration-Received-Message-Interface`; B Tables 2-25 to 2-27]:

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_msg_received` | O | 1 | High for one or more consecutive cycles per decodable message; at least one idle cycle between messages. Must be enabled in the IDE. |
| `cfg_msg_received_data` | O | 8 | One parameter byte per cycle. |
| `cfg_msg_received_type` | O | 5 | Valid while `cfg_msg_received` high. |

Type encoding: 0 ERR_COR, 1 ERR_NONFATAL, 2 ERR_FATAL, 3 Assert_INTA, 4 Deassert_INTA, 5 Assert_INTB, 6 Deassert_INTB, 7 Assert_INTC, 8 Deassert_INTC, 9 Assert_INTD, 10 Deassert_INTD, 11 PM_PME, 12 PME_TO_Ack, 13 PME_Turn_Off, 14 PM_Active_State_Nak, 15 Set_Slot_Power_Limit, 16 LTR, 17 reserved, 18 Unlock, 19 Vendor_Defined Type 0, 20 Vendor_Defined Type 1, 21 ATS Invalid Request, 22 ATS Invalid Completion, 23 ATS Page Request, 24 ATS PRG Response, 25..31 reserved (21..24 per [B]; the [A] fetch omitted them).

Parameter cycles of `cfg_msg_received` / `cfg_msg_received_data[7:0]`: ERR_*, Assert/Deassert_INTx, PM_PME, PME_TO_Ack, PME_Turn_Off, PM_Active_State_Nak, Unlock, ATS messages: 2 cycles (cycle 1 requester ID bus number, cycle 2 requester ID device/function). Set_Slot_Power_Limit: 6 cycles (1 to 2 requester ID, 3 to 6 payload [7:0], [15:8], [23:16], [31:24]). LTR: 6 cycles (1 to 2 requester ID, 3 snoop latency [7:0], 4 [15:8], 5 no-snoop latency [7:0], 6 [15:8]). Vendor_Defined Type 0/1: 4 cycles without data, 8 with data (1 to 2 requester ID, 3 to 4 vendor ID low then high, 5 to 8 payload bytes low to high).

Transmit message [A `Configuration-Transmit-Message-Interface`; B Table 2-28]:

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_msg_transmit` | I | 1 | Request strobe; hold with type/data until `done`. |
| `cfg_msg_transmit_type` | I | 3 | 000 LTR, 001 OBFF, 010 SSPL, 011 PM_PME, 100..111 reserved. |
| `cfg_msg_transmit_data` | I | 32 | LTR: [31] snoop requirement, [28:26] snoop scale, [25:16] snoop value, [15] no-snoop requirement, [12:10] no-snoop scale, [9:0] no-snoop value. OBFF: [3:0] code. SSPL: [9:0] {scale, value}. PM_PME: [1:0] = {PF1, PF0}, [9:4] = {VF5..VF0}. |
| `cfg_msg_transmit_done` | O | 1 | One-cycle pulse after the request completes. |

Extended configuration [A `Configuration-Extend-Interface`; B Table 2-32]:

| Port | Dir | Width | Meaning |
|---|---|---|---|
| `cfg_ext_read_received` | O | 1 | One-cycle pulse for every config read from the link. User need only respond for reads in extended ranges (B: addresses 0xB0..0xBF and 0x100..0x3FF). |
| `cfg_ext_write_received` | O | 1 | Config write received; data on the ports below. |
| `cfg_ext_register_number` | O | 10 | Dword register address. |
| `cfg_ext_function_number` | O | 8 | Function number. |
| `cfg_ext_write_data` | O | 32 | |
| `cfg_ext_write_byte_enable` | O | 4 | |
| `cfg_ext_read_data` | I | 32 | Sampled on the clock edge after `cfg_ext_read_received` goes high when `cfg_ext_read_data_valid` set. |
| `cfg_ext_read_data_valid` | I | 1 | Response must arrive within 262144 user clock cycles; otherwise the core auto-responds with zero and the late response must be discarded [A]. |

---

## 6. Other ports named in the request

* `cfg_bus_number` O 8: in 5.4.
* `cfg_function_power_state`, `cfg_phy_link_down`, `cfg_phy_link_status`, `cfg_negotiated_width`, `cfg_current_speed`, `cfg_max_payload`, `cfg_max_read_req`: in 5.3.
* `cfg_err_*`: outputs `cfg_err_cor_out`, `cfg_err_nonfatal_out`, `cfg_err_fatal_out` (5.3); inputs `cfg_err_cor_in`, `cfg_err_uncor_in` (5.4).

---

## 7. Differences between PG213 (`pcie4_uscale_plus`) and PG156 (`pcie3_ultrascale`)

### 7.1 Interface-level differences (source [C] for PG156 unless noted)

| Item | PG156 (UltraScale) | PG213 (UltraScale+) |
|---|---|---|
| Data widths | 64/128/256 only (no 512) | 64/128/256 and 512 |
| CQ `tuser` width | 85 | 88 (bits defined to 84) [B]; 512: 183 |
| CC `tuser` width | 33 | 33; 512: 81 |
| RQ `tuser` width | 60 (seq_num[3:0] at 27:24, parity 59:28) | 62 (adds `seq_num[5:4]` at 61:60); 512: 137 |
| RC `tuser` width | 75 | 75; 512: 161 |
| CQ `first_be`/`last_be` | 4 + 4 bits | same at 64/128/256; 8 + 8 at 512 |
| `m_axis_cq_tkeep`, tuser parity, `byte_en` | DW/32, 32, 32 | same at 64/128/256 |
| `pcie_rq_seq_num` / `_vld` | 4 bits / 1 bit (`pcie_rq_seq_num`, `pcie_rq_seq_num_vld`) | `pcie_rq_seq_num0[5:0]`, `pcie_rq_seq_num_vld0` (+ `1` copies) |
| `pcie_rq_tag` / `_vld` | `pcie_rq_tag` 6 bits, `pcie_rq_tag_vld` 1 bit | `pcie_rq_tag0[7:0]`, `pcie_rq_tag_vld0` (+ `1` copies) |
| `pcie_rq_tag_av` | 2 bits | 4 bits |
| `pcie_tfc_nph_av`, `pcie_tfc_npd_av` | 2 bits each (00 none, 01 1, 10 2, 11 3 or more) | 4 bits each (section 4.2) |
| `pcie_cq_np_req` | 1 bit (listed in Config Status interface) | 2 bits |
| `pcie_cq_np_req_count` | 6 bits | 6 bits |
| `cfg_negotiated_width` | 4 bits, one-hot (0001 x1, 0010 x2, 0100 x4, 1000 x8) | 3 bits, binary (000 x1 .. 100 x16) |
| `cfg_current_speed` | 3 bits, one-hot (001 2.5, 010 5.0, 100 8.0) | 2 bits, binary (00, 01, 10) |
| `cfg_max_payload` | 3 bits (128..1024) | 2 bits |
| `cfg_max_read_req` | 3 bits | 3 bits |
| `cfg_vf_status`, `cfg_vf_power_state` | 16, 24 bits | 504, 756 bits (VF count differs; later deprecated) |
| `cfg_vf_tph_requester_enable`, `cfg_vf_tph_st_mode` | 8, 24 | 252, 756 |
| `cfg_function_status` | 16 bits, only [7:0] defined (two functions) | 16 bits, four functions at 4 bits each |
| `cfg_ltr_enable` | present | removed (also removed from `cfg_status`; [B Table A-3] lists it unavailable in UltraScale+) |
| `cfg_err_*_out` | present in config status | [A] lists them in config status; [B v1.1] status tables did not show them |
| RC straddle | up to 2 TLPs/beat (256-bit) | 256-bit 2 TLPs; 512-bit up to 4 TLPs |
| RC descriptor, request-type table, CQ/CC/RQ descriptor fields | identical bit ranges (verified: CQ field list, RQ bits 79/119:104/120/127, RC field list) | identical |
| RC error code 1000 | FLR | [A]: VF not enabled; see 7.4 |
| RQ descriptor Tag usage | client tag [101:96] used, [103:102] reserved | [A]: bits [103:96] |

Tables [B Appendix A-1] (new UltraScale+ ports vs UltraScale): `pcie_rq_seq_num0[5:0]`, `pcie_rq_seq_num_vld0`, `pcie_rq_tag0[7:0]`, `pcie_rq_tag_vld0`, `pcie_rq_seq_num1[5:0]`, `pcie_rq_seq_num_vld1`, `pcie_rq_tag1[7:0]`, `pcie_rq_tag_vld1`, `cfg_mgmt_function_number[7:0]`, `cfg_mgmt_debug_access`, `cfg_local_error_valid`, `cfg_local_error_out[4:0]`, `cfg_rx_pm_state[1:0]`, `cfg_tx_pm_state[1:0]`, `cfg_bus_number[7:0]`, `cfg_dev_id_pf0..3[15:0]`, `cfg_vend_id[15:0]`, `cfg_rev_id_pf0..3[7:0]`, `cfg_subsys_id_pf0..3[15:0]`, `cfg_vf_flr_func_num[7:0]`, `cfg_interrupt_msi_pending_status_function_num[1:0]`, `cfg_interrupt_msi_select[1:0]`, `cfg_pm_aspm_l1_entry_reject`, `cfg_pm_aspm_tx_l0s_entry_disable`, `cfg_interrupt_msix_vec_pending[1:0]`, `cfg_interrupt_msix_vec_pending_status`, `pl_redo_eq`, `pl_redo_eq_speed`, `pl_eq_mismatch`, `pl_redo_eq_pending`.

Table A-2 (width changes): `pcie_rq_tag_av[3:0]`, `pcie_tfc_nph_av[3:0]`, `pcie_tfc_npd_av[3:0]`, `pcie_cq_np_req[1:0]`, `pcie_cq_np_req_count[5:0]`, `cfg_mgmt_addr[9:0]`, `cfg_negotiated_width[2:0]`, `cfg_current_speed[1:0]`, `cfg_max_payload[1:0]`, `cfg_vf_status[503:0]`, `cfg_vf_power_state[755:0]`, `cfg_vf_tph_requester_enable[251:0]`, `cfg_vf_tph_st_mode[755:0]`, `cfg_vf_flr_in_process[251:0]`, `cfg_vf_flr_func_num[7:0]`, `cfg_interrupt_msix_vf_enable[251:0]`, `cfg_interrupt_msix_vf_mask[251:0]`, `cfg_interrupt_msi_tph_st_tag[7:0]`, `cfg_interrupt_msi_function_number[7:0]`.

Table A-3 (UltraScale ports unavailable in UltraScale+): `cfg_mgmt_type1_cfg_reg_access`, `cfg_local_error`, `cfg_ltr_enable`, `cfg_dpa_substate_change[3:0]`, `cfg_per_func_status_control[2:0]`, `cfg_per_func_status_data[15:0]`, `cfg_per_function_number[3:0]`, `cfg_per_function_output_request`, `cfg_per_function_update_done`, `cfg_ds_function_number[2:0]`, `cfg_interrupt_msi_vf_enable[7:0]`, `cfg_interrupt_msix_sent`, `cfg_interrupt_msix_fail`, `user_tph_stt_address[4:0]`, `user_tph_function_num[3:0]`, `user_tph_stt_read_data[31:0]`, `user_tph_stt_read_data_valid`, `user_tph_stt_read_enable`, `pl_eq_reset_eieos_count`. (Note: `cfg_dpa_substate_change` appears in both the PG213 v1.1 status table and in Table A-3; this is a source inconsistency.)

### 7.2 PG156 per-function notes read

* `cfg_function_status` PG156: bits 0..7 defined (functions 0 and 1), 15:8 reserved.
* `cfg_link_power_state` PG156: 11b (L2) listed, but L2 stated unsupported.
* PG156 outputs `cfg_err_cor_out` / `cfg_err_nonfatal_out` / `cfg_err_fatal_out`: one-cycle pulses; endpoint: OR of function Device Status bits; root port: local errors only; the correctable output unreliable when user and core clocks differ.

### 7.3 Not different (checked against PG156)

CQ descriptor bit ranges for memory/IO/atomic, request-type table, RC descriptor fields and Completion Status table are the same text in PG156 and PG213.

### 7.4 Conflicts between sources (do not silently pick one)

| Item | Value A (v1.3 HTML) | Value B (v1.1 PDF) |
|---|---|---|
| 512-bit `s_axis_cc_tready` | 4 bits, all equal | 1 bit |
| 512-bit `s_axis_rq_tready` | 4 bits, all equal | 1 bit |
| 512-bit RQ tag outputs | `pcie_rq_tag0[7:0]`, `pcie_rq_tag1[7:0]`, `pcie_rq_tag_vld0`, `pcie_rq_tag_vld1` (1 bit each valid) | `pcie_rq_tag[15:0]` and `pcie_rq_tag_vld[1:0]` (01 = tag in [7:0]; 11 = both; 10 reserved) |
| 64/128/256 `m_axis_cq_tuser` width | not retrieved | port table says 88, field table defines 85 bits |
| `cfg_fc_sel` encoding | 011 reserved, 101 transmit limit, 110 transmit consumed | 011 receive buffer space, 101 receive limit, 110 transmit used |
| `cfg_interrupt_msi_function_number` VF range | 04..FF = VF0..VF252 (MSI page) | 40..7F = VF0..VF63 |
| RC Error Code 1000 | VF not enabled (unused for PFs) | [C PG156]: FLR |
| `cfg_local_error_out` priorities | [A] table (1 .. 27) | [B] table (0 .. 23) |
| `pcie_tfc_*_av` / `pcie_rq_tag_av` pipeline lag | up to 8 cycles (status page) / 2 cycles (HOL-blocking page) | up to 8 cycles |
| Straddle on 256-bit RC | `is_sof_0/1`, `is_eof_0/1` in RC tuser (64/128/256 table) | same |

---

## 8. Not found / ambiguous

Not found in any source I could read:

1. The v1.3 HTML versions of the 64/128/256-bit port and tuser tables for CQ, CC, RQ, RC (all four slugs returned only 512-bit content or an introduction). The 64/128/256 tables in this document are from PG213 v1.1 only. Any v1.2/v1.3 changes to those tables are unchecked.
2. Separate 512-bit descriptor field tables (the descriptor pages show one layout and say the 512-bit descriptor is always in the first beat). If the 512-bit layout differs at all it was not visible.
3. The three bits [87:85] of `m_axis_cq_tuser` at 64/128/256 (port width 88, last defined bit 84).
4. Meaning of CC descriptor bit 47 and RC descriptor bits 31 and 47 (no field listed); CC bit 30; RC bit 88/95 listed reserved.
5. `user_lnk_up` appears only in [B] Table 3-2 (active high); not found in [A] port tables. No details of its relationship to `cfg_phy_link_status`.
6. Extended-tag handling and `pcie_rq_tag_av` semantics for client-managed tags; the tag-management page does not discuss extended tags and the free-tag release mechanism.
7. The `attr_axisten_if_enable_client_tag` attribute is named only in the RQ descriptor page; the tag-management page calls the same option "Enable Client Tag".
8. Whether `pcie_rq_tag1/vld1/seq_num1/vld1` exist at 64/128/256 widths (the v1.1 64/128/256 RQ table lists only the `*0` ports; the v1.1 migration appendix lists all eight as new ports without a width restriction; [A] tag page says `vld1` is for straddle).
9. `cfg_err_cor_out`, `cfg_err_nonfatal_out`, `cfg_err_fatal_out`: the v1.1 status table did not list them (only `cfg_err_cor_in`/`cfg_err_uncor_in` in control); [A] lists them in status. Exact reliability caveats ("unreliable for some link/speed") are only partly stated.
10. Reset/initial value of `pcie_cq_np_req_count` in PG213 (only PG156 says it clears on `user_reset` and `user_lnk_up` low). The [A] page says the internal counter is 0 after reset.
11. Exact meaning of `cfg_msg_received_type` 21..24 in the [A] page (omitted by the fetch); taken from [B].
12. `cfg_mgmt_read_write_done` latency (only "several cycles" for writes). No timing diagram values.
13. Detailed `tready` latency/skid-buffer behavior, depth of CQ/RC FIFOs, and exact `tready` deassertion conditions.
14. The CQ/CC "Aborting a Transfer" rules for CQ (the page returned RQ discontinue text); CC "Aborting a Completion Transfer" text was not returned. CC discontinue rules above come from the CC tuser table.
15. `Maximum-Request-Size`, `Read-Completion-Boundary`, completion-space management pages (LIMIT_FC, PACKET_FC, RCB_FC, DATA_FC methods) were not fetched; credits for the receive completion buffer are therefore not specified here.
16. Atomic operation payload rules on CQ, I/O read/write operation pages, message operation pages (CQ, RQ) were not read.
17. Reset behavior on straddled interfaces; DRP/GT debug ports; PIPE, GT and `pl_*` ports (out of scope).
18. `cfg_current_speed` = 11 meaning: "reserved for PCIE4 (16.0 GT/s for PCIE4C)" is from [A]; the generic PG213 text for the Gen4 PCIE4 hard block does not otherwise specify it.

Sources fetched but not used because they added nothing: Scribd copy of PG213; the Japanese viewer page.
