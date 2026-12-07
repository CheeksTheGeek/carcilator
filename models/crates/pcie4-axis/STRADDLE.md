<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Straddle rules implemented by `pcie4-axis`

Sources: `P` = `docs/ref/pg213-axis.md` (section number), `W` = AMD PG213 page text fetched from docs.amd.com
(`Straddle-Option-for-RC-Interface`, `Completer-Request-Interface`; the CQ/CC/RQ straddle pages are not reachable by URL, so
their rules come from `P` 3.4 and the tuser tables). "Defined here" = PG213 is prose-only or silent and the rule is this
crate's own, with the reasoning given. Code: `src/straddle.rs` (engine), `src/beats.rs` (packers/unpackers),
`src/check.rs` (checker). Rule numbers are cited in code as `S<n>`.

Terms: a *beat* is `W` DWs (CQ/CC/RQ/RC 512: 16, RC 256: 8). A *TLP* is descriptor (CQ/RQ 4 DWs, CC/RC 3 DWs) + payload.
*Position* = DW index in the beat; lane = 4 x position. The k-th *start* / *end* of a beat is the k-th TLP starting / ending in
it, in ascending position (a slot ordinal, independent of the position).

## Mode and framing

* **S1** Straddle works only with Dword-aligned payloads (P 3.4 "works only in Dword-aligned mode"; P 3.1 "not supported
  together with straddle"). `AxiConfig` with `straddle` and `AddressAligned` is rejected (`Error::BadField`).
* **S2** The interface is a continuous stream: core-driven CQ/RC drive `tkeep` all ones and `tlast` 0 (P 3.4; tables 1.2,
  1.5); the core ignores both on user-driven CC/RQ (P 3.4; tables 1.3, 1.4). Our CC/RQ packers drive all ones / 0 anyway (defined
  here: the least surprising value). A stream's last beat is therefore filled with zero DWs after the last TLP and still has
  `tkeep` all ones. Boundaries come only from `is_sop*`, `is_sop*_ptr`, `is_eop*`, `is_eop*_ptr` (P 3.4).
* **S3** Where straddle exists (P 3.4 table, P section 7): CQ/CC/RQ at 512 bits, 2 TLPs per beat; RC at 256 bits, 2 TLPs;
  RC at 512 bits, 4 TLPs (W: "start up to four Completions in the same beat"). Elsewhere `Error::StraddleUnsupported`. RC 512
  also has a 2-TLP mode (the task's `EXT_512_RC_STRADDLE`); the PG213 pages give no encoding for it, so it is defined here (S15).
  `AxiConfig::straddle_tlps` selects 2 or 4 (4 only for RC 512); any other value is `Error::BadField`.

## Where a TLP may start and end

* **S4** Start granule. CQ/CC/RQ: lane 0 or lane 32 (positions 0, 8): `is_sop0_ptr` in {00, 10}, `is_sop1_ptr` = 10, 01/11
  reserved (P 1.2-1.4 `is_sop*_ptr`, 3.4). RC 512: lanes 0/16/32/48 (positions 0/4/8/12): `is_sop0_ptr` 0..3, `is_sop1_ptr`
  1..3, `is_sop2_ptr` 2..3, `is_sop3_ptr` = 3, ascending (P 1.5, 3.4; W). RC 256: lane 0, or lane 16 (position 4) (P 1.5
  `is_sof_0`, `is_sof_1`).
* **S5** Counts. At most `straddle_tlps` TLPs start per beat (CQ/CC/RQ: `is_sop` 00/01/11, 10 prohibited; RC 512: 0000, 0001,
  0011, 0111, 1111; P 1.2, 1.5; W). `is_sop` is thermometer coded: its popcount is the number of starts. Ends are encoded
  the same way in `is_eop`. The limit on ends per beat is the same number (CQ/CC/RQ and RC 256: two, which every placement
  respects by S6; RC 512 4-TLP: four, again automatic; RC 512 2-TLP: defined here, see S15).
* **S6** Upper-half start, CQ/CC/RQ: a TLP starts at lane 32 only if the previous TLP ends in this beat, at position <= 7 (P 3.4
  "A TLP starts at lane 32 only if the previous TLP ends in this beat (`is_eop[0]`)", "new TLP can start in the beat in which
  the previous ends if that TLP ends on or before Dword 7"). Two starts in a beat (`is_sop` = 11) are therefore a TLP at lane 0
  that ends in the lower half and one at lane 32.
* **S7** Pointers. `is_sop*_ptr` = position / 4 (a lane-16 multiple index), of the slot-ordinal start. `is_eop*_ptr` = position
  of the TLP's last DW (P 1.2 "Dword offset of last Dword"), ascending by slot. Ranges: CQ `is_eop1_ptr` 11..15 (P 3.4), CC
  10..15 (P 1.3, 3.4), RQ 10..15 (P 3.4; 10 is unreachable with a 4-DW RQ descriptor, so only the length check rejects 10,
  the pointer check follows the source), RC 512 `is_eop0_ptr` 0..15, `is_eop1_ptr` 6..15, `is_eop2_ptr` 10..15,
  `is_eop3_ptr` 14..15 (P 1.5, 3.4; W quotes "6 through 15", "10 through 15", "14 or 15"). These ranges are exactly what the
  start rules imply for 3-DW minimum TLPs (e.g. the 2nd ending TLP starts at position >= 4 and has >= 3 DWs).
  RC 256: `is_eof_0[0]` = a TLP ends, `[3:1]` = its last-DW position (0..7); `is_eof_1[3:1]` = 6 or 7 (P 1.5).
* **S8** A TLP is a contiguous run of DWs: it starts at its start position, occupies consecutive positions, continues in the
  next beat at position 0 and ends at its end pointer. A start while the previous TLP is open, or an end when no TLP is open,
  is malformed. Gaps between the end of a TLP and the next start are legal (the DWs are ignored; our packers write 0). This
  is required by W: in Figure 1 "COMPL 1 ... ends in Dword position 2 of Beat 2" and the next TLP (COMPL 3) starts at position
  8 of Beat 3, so positions 3..15 of Beat 2 and 0..7 of Beat 3 are unused. (The W text also says COMPL 2 starts at position 8
  of Beat 1 and ends at 14, which would overlap COMPL 1; that sentence contradicts the continuous-stream rule and is not
  modelled.)
* **S9** RC 256 specifics (P 1.5 `is_sof_0/1`, `is_eof_0/1`, 3.4): `is_sof_1` implies `is_sof_0` and `is_eof_0[0]`; a lane-16
  start is only legal when a TLP continues into the beat and ends in it (S6 analogue). `is_sof_0` is at lane 0 when no TLP
  continues into the beat, at lane 16 when one does (P: "lane 16 if the previous TLP continues in this beat"), so the decoder
  keeps one bit of state. `is_eof_1[0]` implies `is_eof_0[0]` and `is_sof_1` (P 1.5, taken literally). Consequence (defined
  here, the literal reading of that sentence): a TLP that starts at lane 16 behind a *continuing* TLP is flagged only on
  `is_sof_0`, so it may not also end in the same beat; the packer then starts it in the next beat. A lane-16 TLP behind a TLP
  that itself started in the beat (`is_sof_1`) may end in the beat (length 3 or 4, ending at 6/7).
* **S10** Descriptor never split. Every start position leaves room for the whole descriptor in the beat (CQ/RQ: 8 + 4 <= 16,
  CC/RC: 12 + 3 <= 16, RC 256: 4 + 3 <= 8), so a descriptor is never split across beats by construction; a TLP that ends before
  its descriptor is complete is a length violation (`DescriptorTruncated`), reported when it ends.

## Packing (greedy)

* **S11** Defined here. The packers place TLPs in order. Each TLP starts at the first start-granule position at or after the end
  of the previous TLP (`end + 1`) at which every per-beat rule still holds (S5, S6, S9, S14), moving to later granules (and so
  to the next beat) otherwise. A TLP's tail runs on into following beats. This is the minimum number of beats: every
  constraint depends only on the TLPs placed before, and an earlier start never prevents an earlier end. Tests check this
  against an independent exhaustive search.
* **S12** Per-start tuser fields use the slot ordinal: CQ `first_be/last_be` nibble k, `tph_present[k]`, `tph_type[2k+1:2k]`,
  `tph_st_tag[8k+7:8k]` (P 1.2: "[3:0] first TLP in beat, [7:4] second TLP in beat ... [7:4] when `is_sop[1]`"); RQ the same plus
  `tph_indirect_tag_en[k]`, `seq_num0` for the first start and `seq_num1` for the second (P 1.4: "Sequence number for first
  TLP starting in the beat"). `byte_en` is per DW of the stream (CQ, RC). `addr_offset` is 0 (Dword-aligned only).
* **S13** Parity (when enabled) is over every byte of `tdata`, including gap bytes, as in the non-straddle codecs.

## discontinue

* **S14** `discontinue` is one bit per beat. Defined here: it refers to the TLP that ends last in the beat and must therefore be
  in a beat with at least one end (P 1.2: "asserted only in last payload beat (`is_eop[0]` high)"; for CC/RQ, where PG213 lets
  it appear in any beat, a straddled stream has no `tlast` to end the packet early, so it is tied to the end beat). "No new TLP
  starts in the same beat in which `discontinue` terminated a TLP" (P 3.4; CQ page W: "does not start a second TLP if it has
  asserted discontinue") is applied as: in that beat at most one TLP starts, and none starts after the terminated TLP's end.
  Hence a discontinued TLP is never the second start of a beat and nothing starts behind it in its last beat; the packer
  enforces both, the decoder and the checker reject the opposite. RQ `discontinue` in the only beat of a TLP is still the
  existing `RqDiscontinueFirstBeat`; CQ/RC discontinue on a descriptor-only TLP is still `DiscontinueNoPayload`.

## RC 512 two-TLP mode

* **S15** Defined here (PG213 gives no encoding for a 2-TLP RC 512 mode). Same markers and start granule as the 4-TLP mode (S4,
  S7); at most 2 starts and at most 2 ends per beat. `is_sop`/`is_eop` of 0111/1111 are `StraddleCount` violations. The packer
  starts a TLP only while the beat has fewer than 2 starts and the TLP's end beat has fewer than 2 ends.

## Checker (CHK-TL) additions

Straddle-enabled interfaces use a deframer instead of `tlast` packets; per-packet rules (descriptor, length, byte enables,
limits, split completions, tags, sequence numbers) run per TLP when it ends, with the second-start tuser fields (S12).

| Rule | Source |
|---|---|
| `StraddleTkeepTlast` | P 3.4, tables 1.2/1.5 (S2) |
| `StraddleSopEncoding`, `StraddleEopEncoding` | P 1.2-1.5 (S5, S9) |
| `StraddleSopPointer`, `StraddleEopPointer` | P 1.2-1.5, 3.4 (S4, S7, S9) |
| `StraddleUpperStart` | P 3.4 (S6, S9) |
| `StraddleOrder` | P 3.4 (S8) |
| `StraddleCount` | P 3.4 (S5, S15) |
| `StraddleDiscontinue` | P 3.4 + defined here (S14) |
| `TagVld1WithoutStraddle` | P 4.3 "`vld0`+`vld1` together (straddle only)" |
| existing `LengthMismatch`, `DescriptorTruncated`, ... | per TLP, payload length across straddled beats (P 3.2) |
| existing `AddrOffsetRange` | RQ `addr_offset` must be 0 (S1, S12) |

## Acceptance vector (W Figure 1, RC 512, 4-TLP)

Beat 1: COMPL 1 starts at 0, continues. Beat 2: COMPL 1 ends at 2; nothing else. Beat 3: COMPL 3 at 8..10, COMPL 4 starts at
12. Beat 4: COMPL 4 ends at 0; COMPL 5, 6, 7 start and end in the beat. Beat 5: COMPL 8..11, four complete TLPs
(`is_sop` = 1111, `is_eop` = 1111). Used as a hand test of `RcUnpacker` and the checker (the beat 1 COMPL 2 sentence is dropped, S8).
