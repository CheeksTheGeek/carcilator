# v8-size3: Caliptra output parity, per-instance code sharing, OpenTitan DPI export table

Lane v8-size3 on integ/v19 (main + v8-bp2 + v8-speed5 + v8-size2). Scratch `/mnt/bulk/carc-tmp/v8-size3`,
bench `/mnt/bulk/carc-bench/v8s3*`. CPUs 16-31 (shared), design builds in one `systemd-run` scope (20 GB).

## 1. Caliptra hello vs Verilator

### 1a. `$time` printed 100x: `--timescale` was never applied (fixed)

The suspicion in the brief (the v8-size rule that flattens a definition under another `timescale`) is wrong:
the flatten gate keeps `$time` users out, and a mixed-timescale design (`1ns/1ps` top, `1us/1ns` child, `$time`
and `%0t` printed in the top) prints identically in Verilator and in native and interpreter output
(`12000 12 3 12`).

The real cause: RTLMeter builds Caliptra with `--timescale 1ns/100ps` and Caliptra has no `` `timescale `` at all.
`carc-options` parsed the option and `carc-front` used it only to silence TIMESCALEMOD; nothing gave the unit to
the definitions, so every module was `1ps/1ps`. `$time` was in ps, `%0t` printed ps, a factor 1000 where
Verilator's `%0t` prints 100 ps units (a factor 10): 43590000 against 435900.

Verilator (`V3Options.cpp:1878-1898`, `V3LinkLevel.cpp:132`): `--timescale` is the default unit/precision of a
module without one, `--timescale-override` replaces every module's; a missing half is 1ps (`TS_DEFAULT`).

Fix: `carc-front` passes `--timescale <unit>/<prec>` (override wins over `--timescale`) to slang, which applies it to
modules without a `` `timescale ``; `ElabOptions::time_override` (set in `carcilator/src/interp_run.rs`) replaces the
unit/precision of every definition for `--timescale-override` (`carc-elab` `defs.rs`).

Reproduction, red before the fix (interpreter and native alike):

    initial #5 $display("%0t %0d %0d", $time, $time, $stime);  $printtimescale;   // --timescale 1ns/100ps
    Verilator: 50 5 5 / Time scale of t is 1ns / 100ps      carc before: 5 5 5 / 1ps / 1ps

Tests: `crates/carcilator/tests/timescale_option.rs` (default for a module without a timescale; an explicit
`` `timescale `` wins over `--timescale`; `--timescale-override` beats an explicit one). The Verilator suite tests
`t_flag_timescale`, `t_flag_timescale_override`, `t_flag_timescale_override2` were fails in both baselines and are
in the regress below.

### 1b. `$urandom_range(1,0)` takes the other branch (root cause measured, NOT fixed)

Not a seed problem. `$urandom` is bit-identical: a small test (`$urandom`, `$urandom_range(1,0)`, `$urandom_range(10,3)`,
`$random`) prints the same four values in Verilator and the interpreter, and the first 53 draws of Caliptra
(gdb on the reference binary: breakpoint on the return of `VlRNG::vl_current_rng_rand64`; the same draws traced in the
interpreter) are the same numbers. What differs is *which statement receives which draw*:

Verilator's `_eval_initial` for Caliptra draws, in this order (99 draws traced with their callers):

| draws | caller | what |
|---|---|---|
| 1 | `_eval_initial__TOP__2` (untimed) | axi_fifo `stall_down_count = $urandom_range(7,0)` |
| 2-47 | `_eval_initial__TOP__2/6/7` | 46 `VforceRHS<n> = $urandom()` assignments |
| 48-57 | `Vtiming__0..9` | the ten timed `$urandom_range(7,0)` stall generators of the AXI complex |
| 58 | `Vtiming__11` | `BootFSM_BrkPoint = $urandom_range(1,0)` |

Three Verilator behaviours decide that table; Carcilator has none of them:

1. **A force whose right-hand side reads no signal is evaluated once, at time 0.** `V3Force` hoists
   `force KEY_ENTRY[slot_id][dword_i].data.next = $urandom()` (caliptra_top_tb_services.sv:751/768/829) into an
   initial-time `VforceRHS<n> = rhs`; the force statement later applies that constant. The generate loops
   (24 slots x 16 dwords) are unrolled and the branches with `slot_id == 23` that are false removed, 46 statements are left:
   46 draws before any timed process starts. Carcilator evaluates the right-hand side when the statement runs (the LRM).
2. **All untimed `initial` code runs before any timed one** (`eval_initial` calls `_eval_initial__TOP__0..7`, then
   `Vtiming__0..13`). The interpreter and the native kernel start the blocks in `vl_order`, timed or not, so the soc_bfm
   `ss_ocp_lock_en = $urandom()` (untimed) comes after the ten timed stall generators; in Verilator before them.
3. **Which module's `initial` goes first** depends on Verilator's inlining decisions: the reference prints services'
   `DCCM pre-load` before axi_fifo's `Randomized mode`, Carcilator prints it after (`vl_order` models the
   inlining as "everything small inlines"; Caliptra's large modules are kept as separate scopes in cell order).

With all three the BrkPoint draw would be the 58th as in Verilator. Matching only (1)+(2) shifts it to the 58th in
Carcilator too, but the `ss_ocp_lock_en` and `Randomized mode` stdout lines still would not match without (3), and (1) is a
Verilator departure from the LRM (a later `force x = $urandom()` takes the time-0 value) that should be a deliberate
`docs/divergences.md` entry, not something to add inside a lane that also owns two other items. Left for a lane that
owns `vl_order`.

(The earlier hello diff also showed the "Randomized mode" line first: that is (3).)

## 2. Per-instance code sharing: not done

Nothing new was measured beyond v8-size section 5 (Caliptra 156 707 process functions have 38 554 distinct shapes, OpenTitan
387 849 have 61 094). It needs `hier.rs` to emit each process function once per Definition taking a pointer to the
instance block (aliased ports point into the parent, hierarchical references and child ports are constants of the
instance today) and the kernel to pass a per-thread parameter block; every `Own`/`fkey`-keyed emitter path in
`hier.rs`, `body.rs`, `dpi.rs` would change at once. It was not started: it cannot be verified in one lane step
(each of C910/Caliptra/OpenTitan/NVDLA builds takes 20-30 minutes and the C910/EL2/C906 hello gate has to be redone
after every emitter change).

## 3. OpenTitan `export "DPI-C"`

The scope-keyed export table (one entry point per C name that picks the flat function of the instance named by
`svSetScope`) was **not** built. What blocks the flatten is only that an export outside the top cannot be placed, and
nothing in OpenTitan's RTLMeter build can call them: no DPI import, no C++ main, no testbench, no VPI. For that case
`carc_schedule::flatten::flatten_unreachable_exports` drops the exports instead of refusing, and `design.rs` uses it
when `design.imports.is_empty() && testbench.is_none() && !cxx_main && !vpi`. A design that can reach its exports keeps the old
refusal (hier path). Test: `exports_outside_the_top_are_dropped_when_unreachable` (carc-schedule `tests/flatten.rs`).

OpenTitan results: see the hand-back numbers (filled in below).
