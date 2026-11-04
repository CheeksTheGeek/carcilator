# v8-natarr: unpacked arrays of wide and struct elements as native fields

Lane v8-natarr on lane/v8-natarr (from integ/v31, merged with 451d720).

## Census (OpenTitan hello, `CARC_NATARR_CENSUS=1`, `CARC_GEN_ONLY=1`)

All 61 distinct arrays excluded in the v31 replans are ONE-dimensional arrays of two-state packed values
(72..1600 bits; packed-struct elements are ordinary `bits_info` widths, there are no unpacked-struct elements
and no four-state arrays). Not one is excluded by an initialiser, a resolved net or > ARRAY_SYNC_MAX: the
`not_native_cause` text ("resolved net or array") is only the tag of any `exclude_native`. The real causes,
from the emission failures that the replan collects (`NATARR:<var>` markers):

| cause | arrays | where |
|---|---|---|
| event-driven code names the whole array (`a = b`, `data_i = reqs`, row of struct array) (`body.rs resolve`) | 37 | otp, aes, kmac, xbar `hreq_fifo_o`, csrng |
| event-driven wait on an array without `arr_sync` (element > 128 bits, or an explicit `always @(posedge)` block whose self-trigger check (`hier.rs collect_rw`) read it) | 24 | keccak, aes keys, kmac, spi dpram `mem` |

They were all dragged into event-driven code by the closure of the FIRST-round forced units (round 1 of
the v31 build, 23 units). Those that touch arrays:
* 3 x "local unpacked array of this element type" (`local_array` knew only <= 128 bits): aes/csrng
  `key_full_d` (an `always_comb` `case` of whole-array copies), otp `req_arb.data_i`;
* 4 x "non-blocking write to a dynamic part of an array element" for elements > 128 bits (`store_w`):
  aes `key_init_q`, kmac `sw_key_data_reg` x2, otbn dmem `mem`.
The remaining 16 first-round units are outside this lane (4 `real` ADC, 4 lc_ctrl wide `inside`/320-384-bit
values, 4 four-state `reg_rdata_next`, 4 kmac `AppCfg` parameter array).

## What changed
* `fast/wide.rs store_w`: non-blocking write of a part of a wide element at a run-time bit position
  (value and mask built with `w_ins`, queued like the constant case).
* `fast.rs`: local unpacked arrays (locals, array parameters of static functions, call-argument copies) of
  elements up to MAX_WIDE as `[[u64; K]; N]`; `LArr` read/store in the wide path; whole-array copy no longer
  uses `Default::default()` (not implemented for `[u64; K]`, K > 32).
* `stat.rs`/`kernel.rs`: `arr_sync` for elements > 128 bits (`Kernel::notify_elem_big`, `term_nelem_big`,
  `Now::ElemBig`).
* `body.rs` (event-driven code): whole one-dimensional native array read (`natv`) and store, blocking and NBA
  (`nats`), with `dirty_in` and `arr_sync`; multi-dimensional native arrays are indexed through one flat
  position (`outer * len + inner`).
* `hier.rs collect_rw`: the self-trigger scan of an explicitly sensitive block (`writes_only`) no longer fails on
  a read of an array nothing waits on (this was the spi dpram `mem` exclusion).
* Observables for tests: `carc_codegen_native::last_dynamic_units()` / `last_excluded_arrays()`;
  `CARC_NATARR_CENSUS=1` prints variable, shape and reason of every NATARR hit; `[proc N]` is appended to the
  hit text in `CARC_NATIVE_LOG`.

## Tests (`crates/carc-codegen-native/tests/natarr.rs`, 12)
Red before: NBA dynamic part (2 designs), `case` of whole wide arrays, event-driven whole copies, wait on wide
elements (excluded array), 2-D wide arrays (dynamic `initial` indexing). Green before the change (documents the
shapes that already worked, nothing static was lost): struct arrays through a port (264 and 109 bits), 1600-bit
copies/indexing, fields/part selects of struct elements. Plus whole-array stores of event-driven code reaching
static readers/waiters, and `$readmemh` into 200-bit elements (integ 451d720) which stays correct.
Wake counts are never compared (interpreter and native element filters differ, see `arrwake.rs`).

## OpenTitan hello (replanning rounds in build.log)
| | v31 | after |
|---|---|---|
| NATARR replan rounds | 4 | 0 |
| arrays excluded | 109 (61 distinct) | 0 |
| final dynamic / forced | 7019 / 625 | 6338 / 94 |
| gen-only time | 462 s | 167 s |

The 94 forced are the 16 first-round units listed above (v8-gaps2's) and 78 `usbdev.hw2reg` "written by both"
units; nothing array related is left. Run measurements: see below.

## Not done
* Whole-row reads/writes (`row = m[i]`) of multi-dimensional arrays by event-driven code still replan the array
  out (not in OpenTitan).
* Event control on a whole array (`@(arr)`) by event-driven code.
* The dynamic count cannot reach the schedule's 12 until the 16 first-round gaps and the usbdev closure are fixed.
