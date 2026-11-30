<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# PCIe TLP checkers: mutation report (CHK-TL, `tlprules`, P-tile, R-tile, configuration-space rules)

Method as in `docs/ref/usb2/mutation-report.md` (`tools/mutate/mutate.py`: every place a checker reports a rule removed, the enclosing guard inverted, literals
+-1, comparisons moved to their boundary twin, `&&` / `||` swapped; one release build and the crate's `cargo test` per mutant). For `tlprules.rs`, whose
rules are pure functions that build `Finding`s (`out.push(f(Class::X, ..))`), the driver also treats those statements as emissions and the two table
regions (`read_byte_count` .. `tag10`, `CplTracker::on_request`) are mutated token by token (`--region`); its tests are those of `pcie4-axis`, `ptile-axis` and
`rtile-axis` together, because the three checkers share it. A fault run counts only if its own rule ID appears; nothing here is counted on a timeout.

## Result

| checker | mutants | not compiled | killed | explained (equivalent) | unexplained |
|---|---|---|---|---|---|
| `pcie4-axis/src/check.rs` (CHK-TL, PG213 AXI4-Stream) | 462 | 0 | 448 | 14 | **0** |
| `pcie4-axis/src/tlprules.rs` (shared TLP rules) | 387 | 0 | 376 | 11 | **0** |
| `ptile-axis/src/check.rs` (P-tile) | 580 | 6 | 415 | 0 | 159 |
| `rtile-axis/src/check.rs` (R-tile) | 451 | 0 | 316 | 0 | 135 |
| `pcie4-carc/src/cfgrules.rs` (configuration conformance) | 9 | 0 | 8 | 0 | 1 |

CHK-TL and `tlprules` are closed. The P-tile / R-tile checkers are not: their negative suites (`rules_gate.rs`, one negative per rule) pin each rule, not the
constants inside it, and about 140 mutants per checker were not yet pinned. The survivors are listed in
`docs/ref/pcie-tl/mutation-results/pt-final.tsv` and `rt-final.tsv` (status per mutant). By rule:

* P-tile (159): PT-CR-06 22, PT-ID-05 14, PT-RX-01 13, PT-IN-01 10, PT-IN-02 8, PT-IN-04 8, PT-FL-05 6, PT-CI-03 7, PT-FR-06 4, PT-FL-02 4, PT-RP-03 5, and
  1 to 3 each of PT-CF-01/02, PT-CI-01/02/04/05/06, PT-CR-01/03/04/07, PT-ER-01, PT-FL-03/04/08, PT-FR-05/07/08, PT-ID-01/03/04, PT-IN-03, PT-RD-06, PT-RP-01/02,
  PT-RX-02, PT-ST-01, PT-TE-01, PT-VF-01/02/03.
* R-tile (135): RT-VF-03 12, RT-FR-06 12, RT-ID-02 10, RT-ID-03 7, RT-FL-05 7, RT-CI-03 7, RT-CR-10 5, RT-IN-03 5, RT-RP-03 5, RT-RP-01 4, RT-FL-07 4, RT-IN-04 4,
  RT-FR-10 4, and 1 to 3 each of the remaining RT-CI, RT-CR, RT-FL, RT-FR, RT-ID, RT-IN, RT-MP, RT-RC, RT-RD, RT-RP, RT-VF rules.
* `cfgrules.rs:150` `&&` -> `||` in `if !vf && i.has(PM_CAP)`: a Virtual Function's configuration space is not exercised by the Rust tests of `pcie4-carc`.

Part of both groups will turn out to be equivalent (for example the `rcb - 1` mask and `0xfff0` window-register mask sites that were shown equivalent in
`tlprules`), but none of them has been shown so, which is why they are counted as unexplained rather than explained.

## New tests

* `pcie4-axis/tests/chk_tl.rs` (`lim_*`): I/O address up to the top bit of 4 GB, byte-enable edges, message byte enables for data and no-data messages, first-completion
  Lower Address bit 0, the 3-DWORD completion descriptor of CC / RC, dword count against byte count and lower address, the 11-bit dword count and its 1024
  maximum, the 4 KB crossing on the dword address (and not for I/O or zero-length), request-completed from one DWORD up, Byte Count 0 = 4096, sideband limits
  inclusive. `tests/straddle.rs`: the straddle-path `addr_offset`, parity and RQ-discontinue-in-the-only-beat rules.
* `pcie4-axis/tests/tlprules_boundary.rs`: `read_byte_count` / `first_lower_bits` / `edge_*` against independent oracles over their whole input space, the
  message-code table, `tag10`, memory / I/O / configuration / AtomicOp / message request rules at their edges, the completion tracker for 32-bit, 64-bit,
  atomic, I/O and configuration requests, the split-completion chain and the Read Completion Boundary at 64 and 128 bytes.
* `ptile-axis/tests/boundary.rs`: PT-ST-01 for every LTSSM state, the tag ranges per port and enable, the Root Port bus and Memory Base / Limit window, the tl_cfg
  value encodings and the sweep order. `rtile-axis/tests/boundary.rs`: the Root Port window, negotiated width against lanes, 10-bit tag enable and reuse.

No checker defect was found. The `pcie4-axis` sources, `pcie4-carc` and the shells are unchanged, so the single-function before / after diff gate does not apply.

## Equivalent mutants (25)

CHK-TL (`check.rs`, 14):

| site | mutant | reason |
|---|---|---|
| 717 | `/ 64` -> `/ 63`, `/ 65` (three) | The expected word counts are `bits / 64` for 64, 128, 256, 512 bits (1, 2, 4, 8) and `ceil(tuser_width / 64)` for the eight widths 33, 62, 75, 81, 88, 137, 161, 183 (1 or 2 or 3): none of them changes when 64 becomes 63 or 65. |
| 1013 | `map_or(0, ..)` default 0 -> 1 | The value is used only behind `be_field.is_some()` and for RC, which has the field. |
| 1127 | `addr & 4` -> `& 5` | `addr` is the descriptor address with bits 1:0 cleared (`d[0] & !3`), so bit 0 is zero. |
| 1259 | `rcb - 1` -> `rcb - 2` | `lower + valid` of a non-final completion is a multiple of 4 (a whole number of DWORDs from a DWORD-aligned start), so bit 0 of the mask is never set. |
| 1306 x2, 1520 | `4096` -> `4095` / `4097` | `ceil(4095 / 4) == ceil(4096 / 4)`, and the largest DWORD count is 1024; `4097` only moves the condition `dc * 4 >= l2 + bc`, whose equality case already implies the DWORD counts are equal. |
| 1308 | `>=` -> `>` | At `dc * 4 == l2 + bc` the count `dc` is `ceil((l2 + bc) / 4)`, so the second operand is false and the rule cannot fire. |
| 1416 | `count > 0` -> `> 1` | A 1-DWORD request on a DWORD address cannot cross a 4 KB boundary. |
| 1417 x2 | `<< 32` -> `<< 31` / `<< 33` | The upper address bits do not enter `addr >> 12 != (end - 1) >> 12` (they only add the same value to both sides). |
| 1419 | `end - 1` -> `end - 2` | `end` is a multiple of 4, so `end - 1` and `end - 2` are in the same page. |

`tlprules.rs` (11): `.max(1)` -> `.max(0)` / `.max(2)` (52: the byte count of a multi-DWORD request is at least 2); `first & 0xf == 0` -> `& 14` (58:
the case it adds, first = 1, has a lower-address field of 0 either way); `addr & 4` -> `& 5` (124) and `& !3` -> `& !2` (259 x2) and `0x7c` -> `0x7d` (263)
(addresses have bits 1:0 cleared and the table masks them); `end - 1` -> `end - 2` (130); the Atomic `lower` 0 -> 1 (266: the lower address of an atomic
completion is not compared); `>=` -> `>` (335) and `rcb - 1` -> `rcb - 2` (349) as in CHK-TL.
