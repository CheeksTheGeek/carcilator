<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation report (usbclass checkers)

Tool: `tools/usbclass/mutate.sh` (`tools/mutate/mutate.py`): every `viol(...)` guard of the class checkers and descriptor validators
(`cdc.rs msc.rs hid.rs net.rs uac.rs uac4.rs uvc.rs uasp.rs inst.rs`) is mutated one site at a time (guard disabled / inverted, literal changed
by one, comparison and logic operator swapped); each mutant is built and tested in a private copy, memory capped, with a timeout (a cap or timeout
kill counts as killed). Tests used: `negatives sweeps boundary fuzz grids limits` (the per-class session tests are not needed to kill).

| Round | Mutants | Killed | Survived | Notes |
|---|---|---|---|---|
| 1 | 1972 (2 did not compile: `inst.rs:91`, `inst.rs:642`, a literal out of range, not counted) | 1753 | 217 | `round1-all.tsv` |
| 2 | the 217 | 155 | 62 | after `tests/grids.rs` (multi-field grids with digest goldens) |
| 3 | the 62 | 34 | 28 | after `tests/limits.rs` (limit vectors) and two real fixes, below |
| 4 | the 28 | 8 | 20 | after message-level tests; the 20th (`net.rs:436`) was then killed by `net_format_mismatch_with_other_issue` |

Final: 1972 mutants, 1953 killed, **19 survivors, every one an equivalent mutant (below), 0 unexplained**.

## Second pass (this tree: packet-level rules, SV devices, harness change)

`tools/usbclass/mutate.sh` now runs every mutant under `prlimit --as=8589934592 -- timeout 900` (`mutate.py --cap`): a timeout or a cap kill is
KILLED (reason `timeout` / `cap`; none occurred). Files: `cdc.rs msc.rs hid.rs net.rs uac.rs uac4.rs uvc.rs uasp.rs inst.rs pkt.rs`; tests `negatives sweeps
boundary fuzz grids limits pkt` (+ `pkt_limits` for the rerun).

| Run | Mutants | Killed | Survived | Not compiled | Result file |
|---|---|---|---|---|---|
| full | 2009 | 1975 | 31 | 3 | `mutation-results/pass2-all.tsv` |
| `pkt.rs` after `tests/pkt_limits.rs` (final code) | 36 | 35 | 1 | 1 | `mutation-results/pass2-pkt-final.tsv` |
| `net.rs:436` `!=` to `==` (the survivor of the first pass, killed by `net_format_mismatch_with_other_issue`) | 1 | 1 | 0 | 0 | `mutation-results/pass2-net436-rerun.tsv` |

The 31 survivors of the full run are the 19 equivalent mutants below (same sites, shifted lines: `msc.rs:143 / 544 / 570`, `inst.rs:398 / 410 / 429 / 699`)
and 12 in `pkt.rs`, which then had its boundary vectors (`tests/pkt_limits.rs`); on the final code one is left: **`pkt.rs:65` `0` to `1` in
`got > 0` is equivalent** (the packets counted are all full control packets of at least 8 bytes, so `got > 1` holds whenever `got > 0` does). Total: 20 survivors, all
equivalent, **0 unexplained**.

## Real defects the mutation run found

* `inst.rs` MBIM functional descriptor: `wMaxSegmentSize` was read at offset 8 instead of 9 (byte 8 is the high byte of `wMaxControlMessage`). Fixed.
  The model device announced 1500 for it; the specification says it must not be below 2048 (MBIM 1.0 Table 6-3). Fixed in the model too.
* The UAC feedback and UASP stream checks depend on the bus speed (`Ev::Rate`); the tests that fed events without announcing the speed ran the
  Full-speed branch only. `Checker::for_config_at` announces it and the grids / limits tests use it.

## The 19 equivalent mutants

A mutant is equivalent when no input can make its rule verdict differ from the original. Reasons:

| Site | Mutation | Why no input can tell it apart |
|---|---|---|
| `cdc.rs:294` | `x.len() < 8` to `< 7` | a notification shorter than 8 bytes fails the following `len != 8 + wLength` test (the right side is at least 8) |
| `hid.rs:375` | `n < 1` to `n < 0` | bNumDescriptors 0 is also reported by the length test and by the missing report descriptor test, same rule `HID-1` |
| `hid.rs:480` | `map_or(0, ..)` to `map_or(1, ..)` | the branch runs only when the transfer succeeded, so the default is never used |
| `inst.rs:395` | `sub(10, 2)` to `sub(10, 3)` | the length must be 12 and bytes past the end read as 0 |
| `inst.rs:407` | `d.len() < 12` to `< 11` | an 11-byte header is also reported by the transfer-size test below, same rule `TMC-3` |
| `inst.rs:426` | `sub(6, 18)` to `sub(6, 19)` | the length must be 24 and bytes past the end read as 0 |
| `inst.rs:695` | `d.len() < 12` to `< 11` | an 11-byte container fails `(len - 12) % 4` (wraps to a non-multiple), same rule `SIC-4` |
| `inst.rs:695` | `d.len() > 24` to `> 25` | 25 bytes fails `(len - 12) % 4 != 0`, same rule |
| `msc.rs:141` | `eps.len() < 2` to `< 1` | one endpoint is reported by the bulk-IN / bulk-OUT presence tests, same rule `MSC-2` |
| `msc.rs:542` | `bs < 512` to `bs < 511` | 511 is not a power of two and is reported by the next test |
| `msc.rs:568` | mask `0x7F` to `0x7E` | the accepted codes 70h / 71h (and with bit 7, F0h / F1h) mask to 70h either way |
| `net.rs:368` | `in_align < 4` to `< 3` | the alignment is a power of two, so 3 cannot occur |
| `net.rs:368` | `out_align < 4` to `< 3` | same |
| `uac.rs:160` | `attr & 2 != 0` to `attr & 3 != 0` | the term follows `attr & 1 == 0`, so bit 0 is clear |
| `uvc.rs:315` | `unwrap_or(0)` to `unwrap_or(1)` | differs only for a function with no streaming endpoint and no alternate setting, where no payload size can be valid and the probe cannot be committed |
| `uvc.rs:390` | `(2..=12)` to `(2..=13)` | `hl != want` rejects it (want is at most 12) |
| `uvc.rs:390` | `(2..=12)` to `(1..=12)` | `hl != want` rejects 1 (want is at least 2) |
| `uvc.rs:404` | `!= 0` to `== 0` | the FID is inverted everywhere; only equality of two FIDs is used |
| `uvc.rs:404` | `0` to `1` in `info & 1 != 0` | same (it is `!bit`) |

The killed mutants of the 28-mutant rounds 3 and 4 and the lines they were killed by are in `mutation-results/round*.tsv` (columns: id, file,
line, kind, rules, original, mutated, status, killers).

## Third pass (this tree: Bridge, UVC-11, PKT-6 / PKT-7, high-bandwidth, 16-bit, FPGA-USB-Device lane)

Same tool and limits (`tools/usbclass/mutate.sh`, every mutant under `prlimit --as=8589934592 -- timeout 900`, 8 workers); files `cdc.rs msc.rs hid.rs net.rs uac.rs uac4.rs uvc.rs uasp.rs inst.rs pkt.rs bridge.rs`;
tests `negatives sweeps boundary fuzz grids limits pkt pkt_limits bridge hb`.

| Run | Mutants | Killed | Survived | Not compiled | Result file |
|---|---|---|---|---|---|
| full | 2359 | 2314 | 42 | 3 | `mutation-results/pass3-all.tsv` |
| the 42 after boundary tests (`tests/bridge.rs`, `tests/hb.rs`) | 42 | 14 | 28 | 0 | `mutation-results/pass3-survivors-rerun.tsv` |
| `bridge.rs:819`, `bridge.rs:1030` after two more vectors | 2 | 2 | 0 | 0 | `mutation-results/pass3-bridge-rerun2.tsv` |

Final: 26 survivors, **every one equivalent, 0 unexplained**: the 20 of the second pass (same sites, lines shifted: `uvc.rs:315 / 390 / 407` and `pkt.rs:67` among them; the `uvc.rs:404` pair of the first pass is
now `uvc.rs:407`) and these six in `bridge.rs`:

| Site | Mutation | Why no input can tell it apart |
|---|---|---|
| `bridge.rs:130` | `b.len() != 7 \|\| b.u8(0) != 7` to `&&` | the descriptor slice is cut by its own bLength, so `len` and `u8(0)` are the same number |
| `bridge.rs:675`, `bridge.rs:708` | `w_index >> 8 != 0` to `>> 7` | the request is judged only when the low byte of wIndex is the interface number (0 .. 127), so bit 7 is clear and `>> 7` equals `>> 8` |
| `bridge.rs:810` | `v & !1 != 0` to `!0` / `!2` | `!0`: the second term (bit 0 clear) already excludes the case that differs (v = 1); `!2`: differs only for v = 2, a reserved bit that the line above reports as the same rule `BRG-5` |
| `bridge.rs:872` | mask `0x01FF_0000` to `0x01FF_0001` | bit 0 is tested by the first term of the same `\|\|` |

New real findings of the pass: the first tests of the Bridge checker did not cover the boundary of the 64-byte notification (`>` vs `>=` at 40h), the Billboard-only attribute combinations, a GET_PD_DATA of the wrong
direction and the Source Capabilities Type field of GET_PDOS; the vectors are in `tests/bridge.rs`; the SCR reserved bits (UVC-11) have the vectors of `tests/hb.rs` (`uvc_scr_reserved_bits`).
