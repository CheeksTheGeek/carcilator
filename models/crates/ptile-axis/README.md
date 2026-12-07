<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ptile-axis

Pure codecs (no I/O, no simulator) for the Avalon-ST TLP interface of the Intel P-tile Avalon-ST IP for PCI Express
(Intel/Altera 683059 v26.1.1; ports `docs/ref/intel_ptile_ports.md`, rules `docs/ref/intel_ptile_rules.md`).

* `lib.rs`: `Seg` / `Cycle` (one segment = 256-bit data, 128-bit header with DW0 in [127:96], 32-bit prefix, sop/eop/valid/empty and the
  RX sideband), `Tlp`, `Packer` (TLPs -> cycles, slot after slot, so a TLP that ends in segment 0 is followed by the next one in
  segment 1), `Unpacker` (cycles -> TLPs; RX uses `empty`, TX the Length field: the TX interface has no `empty`). Reuses `pcie4-axis::tlp`.
* `credit.rs`: the TX credit-limit TDM stream (`CdtsModel`: six counters, 12-bit header / 16-bit data, infinite Completion credits as
  0xFFF / 0xFFFF plus what was consumed), TLP credit costs, the application's own accounting (`AppCredits`).
* `check.rs`: the checker, 67 rules (`RULES`), one `Sample` of the whole interface per edge; each violation names its rule, cycle and
  what was seen, with `inferred` set when the rule rests on an open point of the guide.
* Tests: `tests/kat.rs` (codec round trips, figure facts, credit model), `tests/rules_gate.rs` (the rule IDs of the document, the catalogue
  and the negative tests are the same set; the baseline is clean in both modes; every negative makes its own rule fire; the gate
  detects a blind checker).

## Gaps

* Single-port endpoint modes only: x16 (two segments) and x8 / x4 (one); the 2x8 and 4x4 multi-port interfaces are not modelled.
* The R-tile (four segments, separate header/data/prefix valids, init/update credit handshake) has a port document and rule notes
  (`docs/ref/intel_rtile_ports.md`) but no codec: its shape differs materially (see the document).
* Rules whose statement rests on an open point of the guide are listed in `check::INFERRED` and flagged `[I]` in the rule document.
