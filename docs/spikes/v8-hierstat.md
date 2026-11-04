# v8-hierstat: why Caliptra had no static schedule, and what runs statically now

Base integ/v31. Generation census: `CARC_GEN_ONLY=1 CARC_NATIVE_LOG=1 CARCILATOR_CODEGEN=native-only`, RTLMeter
argument lists (`tools/bench/rtlmeter_carc.py` translation), CPUs 28-31.

## 1. Causes, per design

| design (config) | route taken on v31 | cause |
|---|---|---|
| Caliptra (default) | `hier::emit`, **no plan at all** (0 static evals, 156 782 threads) | the testbench uses `force`/`release` (`caliptra_top_tb_soc_bfm.sv:556-634`): `emit_planned_in2` sent any design with `design_has_force` straight to the kernel emitter |
| NVDLA (default) | `hier::emit` (per-Definition plan refused: 161 897 of 966 749 units dynamic, "a unit of a child instance runs dynamically"; flatten refused) | `flatten` refuses `instances with different time units`: `csb_master_seq` (no `timescale`, inherits 10ps/1ps) prints `$time`/`%0t`; a flat body has one unit. Not fixed (see 4) |
| BlackParrot 1x1 | flatten, 61 230 static units | per-Definition plan refuses ("a unit of a child instance runs dynamically"); flatten takes it. Residual dynamic part is v8-settle's |
| VeeR-EH1, VeeR-EH2 | flatten, 12 496 / 37 160 static units | same |
| Vortex mini, OpenPiton 1x1 | flatten, 19 930 / 26 506 static units | "aliased port in the static path"; flatten takes it |
| XiangShan mini | not generated | `CARC_GEN_ONLY` still compiles the DPI C++ (`flash.cpp` fails); not a hierarchy question |

So of the listed designs only Caliptra (force) and NVDLA (time units) end on the hierarchical event kernel.

Minimal reproducers (both in `crates/carc-codegen-native/tests/force.rs`):
`force_keeps_unrelated_logic_static` (flat, a `force` of a wire in the testbench `initial`) and
`force_in_a_hierarchy_flattens_to_the_static_path` (two instances, forces of a child net and a child port).
Both were red (`last_static_units() == 0`) before the change. For NVDLA:
```
`timescale 1ns/1ns
module top; sub s(); endmodule
`timescale 10ps/1ps
module sub; initial $display("%0t", $time); endmodule
```
flattens only after the `$time` of `sub` can be scaled (not done).

## 2. The change

* `design.rs` `emit_planned_in2`: a design with `force` no longer short-circuits to the kernel.
  One instance: the variables a `force`/`release` names (`body.rs` `forced_vars`, the root variable of the
  place) are put in the excluded set, so they are never native fields (their stores are the kernel's
  force-aware stores); the scheduler sees them as opaque, so every unit that reads or writes one stays on the
  event kernel (and `Forces` units were dynamic already). Everything else is planned as usual.
  More than one instance: flatten first (a forced child port is not merged with its parent net: `merge_copies`
  needs exactly one writer and a force is a second), plan the flat design, fall back to `hier::emit` as before.
  Unchanged paths (old behaviour): `forceable` variables (VPI), `--vpi`, a testbench, package/class `force`.
  A/B switch: `CARC_NO_FORCE_STATIC=1`.
* `carc-interp` `store_cell` (separate commit): a write to a wholly forced net now keeps the driver's value, so a
  release re-resolves to what the drivers drove meanwhile. Verilator and the native kernel did that; the
  interpreter returned the stale value (reproduced by `force_keeps_unrelated_logic_static`).

## 3. Caliptra hello (RTLMeter, one core, native-only)

| | v31 (bpcal) | now | Verilator |
|---|---|---|---|
| wall | ~1100 s | **76 s** | 4.3 s |
| activations | 200.8 M | 13.7 M | |
| threads | 156 782 | 4 207 | |
| static evals | 0 | 19 697 (about 82 000 static units, 4 064 of 90 490 dynamic) | |
| stdout | | identical except the known `BrkPoint` `$urandom_range` branch | |

Generation takes 306 s (several replans: dynamic writers of variables the static part also writes), build 898 s
in total on 4 CPUs.

## 4. Not done

* NVDLA: needs `$time`/`%t`/delay scaling for instances whose unit differs from the top (an IR op or a
  per-instance factor in the flattened body); the unit of such a module is only recoverable at run time as
  ticks / `tfactor`, which is not exact when the top unit is coarser.
* The 4 064 dynamic units left in Caliptra (1 530 forced dynamic by the emitter: "a variable written by both
  dynamic and static code", arrays reaching the kernel): the next lever; 76 s against 4.3 s is still 18x.
* XiangShan generation-only needs its C++ DPI to compile.
