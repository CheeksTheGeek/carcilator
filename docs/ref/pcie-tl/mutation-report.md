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
| `ptile-axis/src/check.rs` (P-tile) | 580 | 6 | 564 | 10 | **0** |
| `rtile-axis/src/check.rs` (R-tile) | 451 | 0 | 442 | 9 | **0** |
| `pcie4-carc/src/cfgrules.rs` (configuration conformance) | 9 | 0 | 9 | 0 | **0** |

All five families are closed. The P-tile / R-tile checkers were not closed by the first run: their negative suites (`rules_gate.rs`, one negative per rule) pin each rule,
not the constants inside it, and 159 / 135 mutants were alive. `ptile-axis/tests/pins.rs` and `rtile-axis/tests/pins.rs` pin every limit at its last good and first
bad value (oracle loops over the whole input space of each compound condition: tag bits T9 / T8 against DW0 noise bits, BAR type x BAR x enabled mask, PF x VF x SR-IOV x
message, MSI Multiple Message Enable x base data x every data bit, the CII fields one at a time, window registers with their flag bits), and run each operand of a
compound condition alone (the `&&` / `||` twins). `pcie4-carc/tests/cfg_vf.rs` adds the Virtual Function case for `cfgrules.rs:150`. The status of every mutant is in
`docs/ref/pcie-tl/mutation-results/{pt,rt,cfg}-final.tsv` (`KILLED`, `CFAIL`, `EQUIVALENT`).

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
* `ptile-axis/tests/pins.rs` (35 tests) and `rtile-axis/tests/pins.rs` (32): the second round. Every rule that had live mutants has its constants pinned at the last
  good and first bad value, by cycle and by message where one rule reports at several places. P-tile: CII hold / halt-low / gap / override idle / halt limit / function
  oracle / one field at a time; TDM silence at multiples of the period and the first-seen limit of each Completion counter; the RX buffer limit's reserved index, first
  value (2048), and 12-bit modular step (every boundary, across the wrap, per type); the Completion-header depth; PF and VF FLR pulses (fall without completion, one-cycle
  pulses, drop after completion, VF numbers beyond the table including PF 8, 9 and 200); framing (RX `empty` against Length for every remainder, TX `empty` ignored,
  data beyond Length, a TLP never ended, prefix Fmt 100 for ten values, a gap after a recent not-ready); tag bits of a completion (T9 / T8 x four request / completion
  pairs x five DW0 noise patterns); INTx hold of 8 cycles per function, INTx against MSI-enable (only word 0x0C bit 0, rising edge only), MSI data against base for every
  Multiple Message Enable and every data bit, MSI header length against the upper address; RD-06 against the ready of exactly three cycles before; Root Port requester ID
  and window edges (flag bits of the registers, the last byte of the window); RX BAR against type x BAR x enabled mask (384 cases); RX function / VF against
  message x SR-IOV x PF x VF (240 cases); TX VF numbers against TotalVFs and enabled VFs. R-tile: the same for its CII, RX / TX credit handshakes (update before ack, ack the
  cycle before, init-fall distance 3, 32 credits at initialisation, RX TLPs against 36 / 180 granted credits, TX overdraw per counter 0..5 with the two slack values), FLR
  pulses of 8 / 9 and 2 / 3 cycles, framing and `dvalid` accounting (RX `empty` low three bits for lengths 1..40, TX junk `empty`, four `sop` in an RX cycle, an idle
  cycle after exactly three ready cycles, all data sent without `eop`), the 8-bit / 10-bit tag low-byte sharing at the 255 / 256 edge in both orders, MRRS and MPS at
  the byte, the reconfiguration handshake, VF numbers, and RX function / VF / message oracle.
* `pcie4-carc/tests/cfg_vf.rs`: a Virtual Function's configuration space is never held to CS-PM-01 (even with a word at the PM capability offset), a PF without the
  capability has no PM verdict.

No checker defect was found: every limit was already right, only unpinned. The `pcie4-axis` / `pcie4-carc` / `ptile-axis` / `rtile-axis` sources and the shells are
unchanged (tests only), so the single-function before / after diff gate does not apply.

## Equivalent mutants (44)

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

P-tile (`ptile-axis/src/check.rs`, 10):

| site | mutant | reason |
|---|---|---|
| 613, 710, 713 | `t.hdr.len() >= 3` -> `>= 2` (three) | `hdr` comes from `bus_to_hdr`, which returns 3 or 4 DWs by Fmt: the length test is always true. |
| 715 | the limit register mask `0xfff0` -> `0xfff1` | Bit 0 of the register becomes bit 16 of the limit, which `\| 0xf_ffff` already sets. (The same change on the base register is killed.) |
| 877 | `nf == 1` -> `nf == 0` | With one function `next_func` is `((prev.0 + 1) % 1, 0) == (0, 0)`: the clause is redundant. |
| 877 | `key == (0, 0)` -> `(1, 0)` | `key.0 >= funcs` is also reported as PT-CF-01 in the same cycle by `tl_func >= funcs`, which comes first; `v` keeps one report per (rule, cycle), so the sequence report is never observable for it. |
| 899 x2 | `tl_ctl & 7 > 5` -> `& 6 > 5` (and the Max Read Request twin) | `x > 5` for a 3-bit value means bits 2 and 1 set; bit 0 does not matter. |
| 977 x2 | `cycle > 1` -> `>= 1` / `> 0` | `int_since[f] != 0` is checked first and means the cycle is at least 2: the test is always true. |

R-tile (`rtile-axis/src/check.rs`, 9):

| site | mutant | reason |
|---|---|---|
| 421 | `neg_width != 0` -> `!= 1` | `lanes != 0` and `neg_width > lanes` imply `neg_width >= 2`: the operand is redundant. |
| 566, 651, 654 | `t.hdr.len() >= 3` -> `>= 2` | `bus_to_hdr` returns 3 or 4 DWs. |
| 607 | `unwrap_or(0)` -> `unwrap_or(1)` on `hdr.get(1)` | `hdr[1]` always exists for a TLP the packer or the bus decoder built. |
| 638 | `max(128)` -> `max(129)` | `len * 4` is a multiple of 4: `> 128` and `> 129` agree. (127 is killed.) |
| 656 | the limit register mask `0xfff0` -> `0xfff1` | As in the P-tile: bit 16 of the limit is already set by the `\| 0xf_ffff`. |
| 669 x2 | `outstanding.insert(key, 1)` value 1 -> 0 / 2 | The value of the map is never read (only the keys). |
