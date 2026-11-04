# v8-incomplete: the `Incomplete` units of flat OpenTitan

Lane v8-incomplete on integ/v28 (f2ee584), merged with integ/v29 (v8-arrloop) at the end. Scratch
`/mnt/bulk/carc-tmp/v8-incomplete`. Census tool: `CARC_NATIVE_LOG=1` (every unit forced dynamic now prints
`carc-native: unit uD_U forced dynamic: <reason>`, `non-bit value` names the type), `CARC_GEN_ONLY=1` (stop after
the generator: a plan census without rustc, 10 min instead of 17+), `GenReport.forced_dynamic` (tests).

## Census (integ/v28, flat OpenTitan, final plan: 2 035 forced dynamic)

The log's per-round failures are not roots: a unit that cannot be emitted makes the arrays it touches kernel
arrays (`NATARR`), which sends every static unit touching them to the kernel too. Round 1 (all arrays native) names the roots:

| shape | units | SV |
|---|---|---|
| rows of a 2-D unpacked array as values (aggregate constant to a row, row copy, array port copy) | 7 (+ 1 100 by cascade: the ibex lockstep shadow core) | `shadow_tag_rdata_q[i] <= '{default: 0}`, `ic_tag_rdata_i = shadow_tag_rdata_q[0]` |
| array assignment pattern of expressions (local array + element writes) | 40 (`ibex_alu imd_val_d_o = '{a, 32'h0}`, rv_timer, flash_hw_if) | |
| function with an unpacked array input | 121 (AES S-box `aes_mvm(data, A2X)`) | |
| NBA to a bit of an array element at a run time position | 20 (every generic RAM `mem[addr][i] <= wdata[i]`) | |
| static and dynamic writers of one variable ("written by both") | 706 + 276 in the two plans of a round | `assign region_match_eq[c][r] = ..` where some bits are dynamic |
| wide (>128 bit) value on an integer path | 70 (alert_handler `mubi4_t [64:0]`) | not done: v8-wide |
| wide-element arrays kept by event-driven code | 1 028-1 341 (OTBN `ispr_rdata_*_mux_in`) | not done: v8-wide |
| `real` / four-state wide / parameter array of structs | 4 / 3 / 1 | not done |
| event kernel access to native arrays (`tl_u_o` of the TL-UL sockets) | 107 | not done: array boundary, v8-ot2 section 2 |

## Changes

* `fast.rs emit_agg`: array values are an `AggLoc` (variable or local, flat start, element count): rows of
  multi-dimensional arrays, aggregate constants, copies (blocking `copy_within`/`copy_from_slice`, queued per
  element), run-time row (out of range: write dropped, read default), local unpacked arrays `Root::LArr`
  (`let mut lN: [T; N]`), reads of an array that is written elsewhere in the body as long as the value is used
  before the next write (`array_value_is_fresh`). Verilator: `V3Slice.cpp:11-40` expands implicit slices to element
  assignments; here a slice operation.
* `fast.rs store_arr`: NBA to bits of an array element at a run time offset (value and mask through `setb`).
* `fast.rs ensure_func/emit_call`: unpacked array inputs (`&[T; N]`, the callee copies; arguments: variable row,
  folded constant array).
* `stat.rs bit_disjoint_writers`: a variable written by dynamic and static units stays shared when every writer's
  footprint is exact and the intervals are disjoint and no static writer queues NBA (`CARC_NO_DISJOINT_WRITERS=1`
  restores the old rule). Verilator has no such rule (one eval).

## Results

Plan census (CARC_GEN_ONLY, flat OpenTitan): forced dynamic 2 035 -> 185 (integ/v28 + this lane), dynamic units
57 209 -> 54 848; the lockstep shadow core has no dynamic unit left except 4 `ReadsDynamic` through the main
core's loop. Merged with v8-arrloop (integ/v29): 1 533 forced, of which 1 341 are the OTBN wide-array muxes.

Merged tree (m1: integ/v29 + this lane): 107.4 s / 76.07 M activations / 44 868 threads, stdout identical to Verilator. Hello (CPU 22, load ~25, wall includes noise): base 184.7 s / 125.66 M activations / 57 258 threads; v28+lane
(r2) 110.6 s / 110.58 M / 54 897 threads; stdout identical to Verilator's. E902 cmark, C906 memcpy, EL2 dhry,
E906 cmark: instructions equal to 0.05 %, stdout md5 identical to the base build.

## Not done

The OTBN wide-array muxes and the alert_handler wide path (v8-wide), the TL-UL `tl_u_o` array boundary,
`real` units (adc), four-state wide `addr_hit` (pinmux).
