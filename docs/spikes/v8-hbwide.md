# v8-hbwide: HammerBlade 16x8 buses as native fields

Base integ/v53, CPUs 22-31, runs pinned to one CPU, builds under `carc-lanes.slice` (40 GB cap), harness
`tools/bench/rtlmeter_carc.py` with `NATIVE_ONLY=1` (script `/mnt/ssd/carc-lanes/v8-hbwide/rm.sh`).

## 1. What was left (from v8-huge, section 8)

HammerBlade 16x8 had four buses over the 20 480-bit native limit: `ruche_link_in` / `ruche_link_out`
(107 520 bits) and `link_in` / `link_out` (78 848 bits), packed arrays of structs. They were kernel `BitVec`
cells, every lane assign (2 563 units) was forced onto the event kernel (`Incomplete`, "value of width N in the
static path"), and 25 % of the cycles went to the event-kernel side of those 10 M lane activations.

## 2. What it took

Almost nothing in the emitter. `fast/wide.rs` already has in-place slice reads (`w_sel`, `w_get`) and slice
stores (`w_ins`, `bits_stmt_w`), the whole-variable read of a body that never writes it is an alias, not a copy
(`plan_alias`), `Read(var); Extract` fuses, slice marks (`CARC_SLICE_MARKS`) wake the readers of the bytes that
changed. What kept the buses out was the width limit alone: `max_wide()` (20 480) bounded variables and values
alike. A synthetic reducer (64 lanes x 1 700 bits, tiles with a clocked register, lane drivers and readers as port
connections of a ring) already ran with `CARC_MAX_WIDE=200000`: 18.5 s -> 0.40 s for 20 000 cycles
(Verilator 0.10-0.18 s on the same loaded machine; 130x -> 2-3x), output equal.

| commit | change | switch |
|---|---|---|
| 3f08438 | `max_wide()` (the width of a value in the static emitter) is 262 144; a variable above `PLAIN_WIDE` (20 480) is a wide native field only as a *bus*: `bus_irregular_uses` counts the uses in the Definition's bodies that are not a constant-offset slice | `CARC_NO_BUS=1` (old), `CARC_MAX_WIDE=n` |
| c35a039 | the same filter on the default candidate path (`wide_candidates`, wide variables that event-driven code touches are native too); a lane is any chain of constant-offset selects and member selects (`bus[y][x].fwd`), at most `CARC_BUS_WHOLE_MAX` (256) uses that are not (whole-variable copies, run-time offsets) | `CARC_BUS_WHOLE_MAX`, `CARC_BUS_LOG=1` (prints the first offending place) |

On HammerBlade 16x8 `CARC_BUS_LOG` finds 0 irregular uses on `link_in`, `ruche_link_in`, `ruche_link_out` and 48
whole-variable reads of `link_out` (the mesh stitch module takes the whole bus as a port), so a limit of 8 was too
strict and the default is 256: a whole read costs one memcpy, a design with thousands of them stays a kernel value.

Tests (`crates/carc-codegen-native/tests/hbwide.rs`): the ring of 16 tiles x 1 700 bits (27 200 bits) is one
`[u64; 425]` field, its lanes are stored with `w_ins`, no forced dynamic unit, native == interpreter (red with
`CARC_NO_BUS=1`: "not a native wide field"); an undriven lane (X in a four-state run) changes nothing;
`CARC_NO_BUS=1` keeps the old kernel value with equal output; a packed array of structs (48 000 bits) is a bus;
a read at a run-time offset with `CARC_BUS_WHOLE_MAX=0` keeps the kernel value, the default takes the bus.
`selterms.rs` (the event-kernel subscription of lane assigns, v8-huge) now sets `CARC_NO_BUS=1`: as a native
field the bus has no subscriptions.

## 3. Results (CPU seconds, one run each; Verilator measured back to back by the harness on the same CPUs)

Generated sources of the measured build (commit 3f08438) and of the final commit (c35a039) are byte-identical
on HammerBlade 16x8 (`CARC_GEN_ONLY=1` run, md5 of all 119 generated files), so the numbers below belong to the
final code.

| config / test | before (integ/v53-era main bench) | after | Verilator |
|---|---|---|---|
| HammerBlade 16x8 hello | 45.9 s | 20.8 s | 23.1-24.3 s (quiet), 32-34 s (loaded) |
| HammerBlade 16x8 amoadd | 401.8 s | 215.7 s | 200.1 s / 214.1 s (same run) |
| HammerBlade 2x1 amoadd | 46.3 s | 47.3 s | 40.5 s |
| OpenTitan hello | 2.12 s | 2.05-2.10 s (generated sources identical to base) | 11.4 s |
| VeeR-EL2 default dhry | 36.6 s | 38.7 s (loaded machine; Verilator 54.9 s in the same run) | 49.0 s |
| Caliptra hello | about 4 s | 3.8-4.0 s (sources differ from base: 14 fewer forced-dynamic units; same time) | 3.3 s |

HammerBlade 16x8 build: 2 340 s, 23.0 GB peak (v8-huge: 2 176 s, 22.9 GB). Census: forced dynamic units 2 563 ->
3 (the 3 are a string and two functions returning a non-bit value), static units 1 386 914 -> 1 390 962.
`perf` on hello: no symbol outside the `crun*` design clusters above 2 % (run_dirty 1.9 %, dirty_scan 0.75 %,
check_waiter 0.4 %, memmove nothing): the event-kernel share of v8-huge is gone and what is left is the design's
own logic.

The elaboration-time `## work... instantiating` lines of hello come in the same order as on main (the stdout is
identical to the earlier native run, sorted equal to Verilator's).

## 4. Not done

* A per-lane compare at the writer (instead of the whole-bus snapshot `let o = s.vN` of a lane-writer cluster
  before `ne_range`): measured in the reducer's `dc*` clusters, not visible in the HammerBlade profile (the
  clusters are 0.2 % there), so left out. A range snapshot (copy only the bytes the cluster's pieces cover) was
  written and dropped: no cluster of the reducer covers under half of its bus, so it never fired.
* Four-state buses (a `logic` bus with an X driver) stay kernel values: `wide_candidate` is two-state only.
