<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie4-axis

Pure codecs (no I/O, no simulator, no dependencies) for the AXI4-Stream user interfaces of the AMD `pcie4_uscale_plus`
block (PG213): decision TL5 of `docs/design/pcie-tl-shell.md`.

* `desc`: TLP header (`[u32]` DWs, big-endian per DW) <-> descriptor: `cq_descriptor_from_tlp`, `tlp_from_cc_descriptor`,
  `tlp_from_rq_descriptor` (+ `_ex`), `rq_descriptor_from_tlp`, `rc_descriptor_from_tlp`; `CcDesc`/`RcDesc` field structs.
* `reqtype`: the Request Type[3:0] enum, both directions, plus TLP Fmt/Type mapping.
* `beats`: `CqPacker`/`CqUnpacker`, `CcPacker`/`CcUnpacker`, `RqPacker`/`RqUnpacker`, `RcPacker`/`RcUnpacker` for
  64/128/256/512 bits, DWORD_Aligned and Address_Aligned; with `AxiConfig::straddle` also continuous straddled streams
  (`pack_stream` / `push_all`, see `STRADDLE.md`). `Beat { tdata: Vec<u64>, tkeep, tlast, tuser: Vec<u64> }`.
* `tuser`: field maps per interface/width (`fields`, `tuser_width`).

Sources: `docs/ref/pcie4_uscale_plus_ports.md` (widths), `docs/ref/pg213-axis.md` (bit maps, tags [A] v1.3 / [B] v1.1 / [C] PG156).
Deviations from the task's signatures: fallible functions return `Result<_, Error>`; `tlp_from_rq_descriptor` also takes
`first_be`/`last_be` (they live in tuser, not the descriptor; the header needs them); the user-driven packers
(`CcPacker`, `RqPacker`) and core-driven unpackers (`CqUnpacker`, `RcUnpacker`) exist for testbenches and round trips.

## KNOWN_GAPS

1. **`m_axis_cq_tuser[87:85]` at 64/128/256 bits.** The generated port is 88 bits; PG213 v1.1 Table 2-7 defines bits 84:0 only
   (85 bits, same as PG156). The map defines 85 bits and nothing is invented for 87:85. Test
   `cq_narrow_tuser_map_covers_the_whole_port` (kat_tuser.rs) is `#[ignore]`d for this reason. Every other interface/width
   map sums to exactly its port width (CQ 183, CC 33/81, RQ 62/137, RC 75/161).
2. **Straddle** (`STRADDLE.md`, `src/straddle.rs`) is implemented for CQ/CC/RQ 512-bit (2 TLPs), RC 256-bit (2) and RC 512-bit
   (2 or 4; `AxiConfig::straddle_tlps`), Dword-aligned only, with greedy minimum-beat packers (`pack_stream`), unpackers
   (`push_all`) and checker rules. PG213 describes the pointer rules as prose and gives no packing algorithm, so the packing
   is defined here; `STRADDLE.md` marks every rule as sourced or "defined here". Remaining uncertainty, all on the "defined
   here" side and to be settled by the G-TL differential against AMD's example design: the RC 512 2-TLP mode's encoding (S15),
   `discontinue` attribution to the last-ending TLP of a beat (S14), the RC 256 literal `is_eof_1` => `is_sof_1` reading (S9),
   gaps between straddled TLPs (legal in the decoder per the RC Figure 1 text, never produced by the packers beyond S11), and
   the CQ/CC/RQ straddle pages of docs.amd.com, which were not reachable (rules taken from `pg213-axis.md` 3.4). The Figure 1
   text of the RC page also puts COMPL 2 inside COMPL 1's span; that sentence is not modelled. Straddle with `AddressAligned`
   or at a width with no straddle form is rejected by the constructors.
3. **`addr_offset` units at 64/128/256 bits.** [B] says "byte lane (modulo 4 of this bus)"; the 512-bit text (docs.amd.com
   `Requester-Request-Interface`) says "in multiples of 4 bytes". Implemented as a DW offset at every width
   (`RqItem::addr_offset`, 3 bits narrow / 4 bits at 512, must be < DWs-per-beat, or < 4 at 512, and 0 when Dword-aligned).
4. **64/128/256-bit port and tuser tables are PG213 v1.1 only** (v1.3 pages unreachable); v1.2/v1.3 changes are unchecked.
5. **Undescribed descriptor bits** (CC DW1 bit 47, RC DW0 bit 31 and DW1 bit 47, CC bit 30, RC 88/95) are written 0 and not
   modelled. RC attribute bit 94 is reserved: only attr[1:0] is encoded.
6. **Message header mapping is partly outside PG213.** PG213 gives descriptor fields for vendor-defined, ATS and "other"
   messages but not the TLP-header side. Taken from the PCIe Base Specification, not PG213: vendor-defined message codes
   0x7E/0x7F, ATS codes 0x01/0x02/0x04/0x05, LTR (0x10: header DW3 = {snoop[31:16], no-snoop[15:0]}) and OBFF (0x12: code in
   DW3[3:0]). Unverified against the real core.
7. **Completion header details not in PG213:** the CC descriptor's Address Type is written to the completion header AT bits
   (11:10); `force_ecrc` sets TD (the digest itself is the link layer's job); a no-data completion gets Length 0.
8. **RC `Lower Address` bits 11:7** come from the core's Split Completion Table, not the TLP; `rc_descriptor_from_tlp` fills
   [6:0] only (patch with `RcDesc`).
9. **RC error code 1000:** [A] says "VF not enabled", [C] says "FLR". Exposed as `RcErrorCode::VfOrFlr`.
10. **Non-straddle sideband conventions chosen from the field descriptions, not observed on a core:** CQ/CC/RQ 512 drive
    `is_sop[0]`, `is_eop[0]` and `is_eop0_ptr` (last DW offset in the beat); RC 512 drives only `is_sop[0]`; RC 64/128/256
    drives `is_sof_0` and leaves `is_eof_*` 0; `first_be`/`last_be`/TPH are driven in the first beat only; `discontinue` only in
    the last beat. To be settled by the G-TL differential against AMD's example design.
11. **Parity** (`AxiConfig::parity`) is computed over every tdata byte including null gap bytes; unverified for gaps.
12. **CC UR/CA 8-DW packets** (PG213 3.3: 3 descriptor DWs + 5 header-log DWs) are returned by `CcUnpacker` as descriptor +
    5-DW payload; the log layout is not decoded.
13. **RC `byte_en`** is derived as bytes `[lower, lower + min(byte_count, 4*dwords - lower))` of the payload (also for
    zero-length reads: 1 byte); PG213 states only "contiguous 1s; set even for zero-length reads".
14. **Tag-valid / sequence-number / `*_av` ports** are not part of this crate (TL5 shell logic).

## `check` (CHK-TL)

`check::Checker::new(AxiConfig)` (or `with_config(CheckerConfig)` for per-interface configs and client-managed tags) takes one
`Sample` per clock edge (four `AxisSample`s with per-signal X flags, plus `Sideband`) and collects `Violation { rule, interface,
cycle, beat, detail }`; `summary()` gives one line. Each `Rule` variant cites its PG213 source. Tests: `tests/chk_tl.rs`.
Not expressible exactly from the sources (the checker accepts, never rejects, these):

* RC payload offset in address-aligned mode (depends on the matching RQ address): any offset below the beat is accepted; RC
  payload length is checked only for error codes 0/1. CC address-aligned accepts lane 0 or the lower-address lane (the checker
  cannot tell memory-read completions from the others). CC UR/CA accept 5 or `dword_count` payload DWs (KNOWN_GAPS 12).
* `pcie_cq_np_req` credit uses the PG213 4.1 text literally and the user-side input immediately (the core's own count lags by an
  unspecified number of cycles), so it never false-flags but can miss a delivery just after credit was granted. `np_req_count`
  is only range-checked (at most 32).
* `pcie_rq_tag_av` is stale by 2-8 cycles (PG213 gives both): the rule fires only when the value at the packet's first beat is 0.
* Not checked: RQ `addr_offset` equal to the address lane (units unsettled, KNOWN_GAPS 3), first-completion byte count against
  the CQ request. Straddle is checked (STRADDLE.md; second-TLP sequence numbers via `seq_num1`; tags only as far as
  `vld1` needs `vld0` and RQ straddle); not checkable: which tag belongs to which TLP of a `vld0`+`vld1` pair.
* Per-beat rules run on transferred beats only; a beat stalled forever is covered by the handshake and X rules only.
