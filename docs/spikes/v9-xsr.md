# v9-xsr: XiangShan mini at the LRM default through the design's own initialisation macros

Base main 778091fb. Follows `docs/spikes/v9-xsx.md` (XiangShan stays in an X loop at the LRM default because its registers have
no reset and RTLMeter compiles out Chisel's initialisation). Scratch: `/mnt/ssd/carc-lanes/v9-xsr/`.

## Verdict

**With the design's own initialisation macros defined to a zero start, `XiangShan:mini-chisel6` runs all four tests (hello, cmark,
dhry, microbench) to a pass at the LRM default (four-state, no `--x-initial`, no `--verilator-compat`), stdout identical to
Verilator, at 1.45-1.57x Verilator's CPU time on the three long tests.** `XiangShan:mini-chisel3` hello and cmark pass too
(2.3x and 4.2x). No simulator option and no change to the generator or runtime: the fix is a testbench/define fix in the harness,
of the same kind as the Servant/OpenTitan/EH1 testbench copies. The v9-xsx result stands (an X start is LRM-correct and stalls);
this lane supplies the two-state power-up value Verilator's top relies on through the design's own code.

The "2.5x" in the v9-xsx table is not a property of the four-state model on this design: an `--x-initial 0` build of today's
main (controlled A/B below) is 1.34x on cmark, so the gap closed through code that landed on main since v9-xsx (base 35bc9eb1),
not through the defines.

## 1. The change (tools/bench/rtlmeter_carc.py, labelled testbench/define fix)

For `XiangShan:*` configs only (`XS_INIT=off` drops it for A/B), `design_defines()` appends
`+define+RANDOMIZE_REG_INIT +define+RANDOMIZE_MEM_INIT +define+RANDOM=32'h0 +define+RANDOMIZE_DELAY=0` to the argument list taken
verbatim from RTLMeter's Verilator command, and `xs_arrays_copy()` builds a copy of `arrays.v` with `$random` replaced by `` `RANDOM ``.

* **Why zero and not the default `$random`:** Verilator, with its default `--x-initial unique` and no `+verilator+rand+reset`,
  starts every variable at 0, and the Verilator references (cycle counts, `cycle 303088 inst 416430`) come from that start. `RANDOM=32'h0`
  reproduces exactly that start through the design's own `_RANDOM[..] = `RANDOM` seeding, so the comparison is like for like. `$random`
  would be a (deterministic) pseudo-random power-up that the references never had.
* **`VERILATOR` / `RANDOMIZE_DELAY`:** our front end predefines `VERILATOR=1` (`crates/carc-front/src/compile.rs:32`), so SimTop.v's
  `INIT_RANDOM_PROLOG_` is the empty `` `INIT_RANDOM `` and the initial blocks run at time 0 with no `#0.002` delay. They therefore
  run before `tb.v`'s `reset` (declared `bit reset = 1`, released later) is deasserted, which the pass of all tests confirms.
* **`arrays.v` is the exception the brief did not mention:** the SRAM models in `arrays.v` (separate from SimTop.v, listed before it
  in the filelist) use `#`RANDOMIZE_DELAY begin end` and seed their memories with a literal `$random`, not `` `RANDOM ``. The first
  build with the three defines alone died in the front end (`unknown macro or compiler directive '`RANDOMIZE_DELAY'`: the macro is
  defined only in SimTop.v, later in the filelist). `+define+RANDOMIZE_DELAY=0` fixes that, and the `arrays.v` copy
  (generated into the build directory, original untouched) turns the memory seeding into the same zero start. Without the copy the
  SRAM arrays would start pseudo-random.

## 2. Results, `XiangShan:mini-chisel6`, LRM default, native-only

One model (final build run 1 908 s at 4 jobs, dominated by the 28 min `n_c86` crate; earlier 10-minute steps had warmed the cargo cache), each test run once on CPU 15 (sibling CPU 31 idle) under
`perf stat -e instructions:u,cycles:u,task-clock`, Verilator's own `Vsim` of the same checkout back to back, bound `max(120 s, 5 x
Verilator)`. Host load from other lanes was present, so cycle counts and seconds are single noisy runs; instruction counts are not.
Status = exit 0, stdout line-for-line equal to Verilator's and to RTLMeter's reference (`- ` statistics lines dropped), `Hit Good Trap`
(the post-hook grep) present in both.

| test | Verilator s / instr (G) | ours s / instr (G) | CPU ratio | instr ratio | status |
|---|---|---|---|---|---|
| hello | 1.62 / 3.66 | 1.80 / 3.19 | 1.11x | 0.87x | pass, stdout identical |
| cmark | 99.2 / 226.1 | 147.6 / 282.6 | 1.49x | 1.25x | pass, stdout identical |
| dhry | 114.6 / 263.6 | 180.4 / 352.9 | 1.57x | 1.34x | pass, stdout identical (`cycle 303088 inst 416430 ipc 1.373957`) |
| microbench | 119.7 / 271.0 | 173.5 / 330.3 | 1.45x | 1.22x | pass, stdout identical |

(v9-xsx at the same defines but X start: all four `timeout`.)

### Controlled A/B against `--x-initial 0` (second chisel6 build, same binary, `XS_INIT=off RTLMETER_COMPAT=x0`)

| test | Verilator s | `--x-initial 0` s (ratio) | defines, LRM default s (ratio) |
|---|---|---|---|
| hello | 1.63 | 1.65 (1.01x) | 1.80 (1.11x) |
| cmark | 99.3 | 132.6 (1.34x), 288.2 G instr | 147.6 (1.49x), 282.6 G instr |

Static units 145 534 (`--x-initial 0`) against 146 730 (defines). Instruction counts are within 2 %; the 10 % time difference is
cycle noise (the `--x-initial 0` cmark ran while a chisel3 build loaded the machine and still came out faster), not a measured
cost of the defines. `dhry`/`microbench` were not run for `--x-initial 0` (the A/B build covered hello/cmark only). The old
2.5x (v9-xsx: cmark 259 s under load, base 35bc9eb1) is therefore not reproduced on 778091fb with either start.

## 3. `XiangShan:mini-chisel3` with the same defines

A 607 007-unit schedule (14.5 GB peak), dominated by the `n_c51` crate. Two earlier attempts (3 300 s and 3 500 s limits) were cut with
that crate in flight; the third run (6 000 s limit) finished in 1 400 s of its own wall from the cargo cache.

| test | Verilator s / instr (G) | ours s / instr (G) | CPU ratio | instr ratio | status |
|---|---|---|---|---|---|
| hello | 1.50 / 3.12 | 3.45 / 5.56 | 2.30x | 1.78x | pass, stdout identical |
| cmark | 91.2 / 193.7 | 380.3 / 435.3 | 4.17x | 2.25x | pass, stdout identical (454 s bound) |

So the unreset-valid pattern of v9-xsx is cured the same way for the older FIRRTL flow, and chisel3 is the slow one: 4x the cycles at
2.25x the instructions (IPC 0.31 against 0.58 for Verilator).

## 4. Where the time goes (no optimisation in this lane)

`perf record -e instructions:u -F 999` of the first 30-40 s of the slowest test of each design, classified by generated-symbol prefix
(`crates/carc-codegen-native`: `cra{w}_{b}` outlined clocked-arm bodies `stat.rs:13700`, `shc` shared arm clusters `sshare.rs:845`,
`ccm{w}` clocked-commit dispatch `stat.rs:13776`, `crun` clocked run, `u*_f`/`u*` combinational units, `dw` dirty walk, `dc`
combinational dispatch).

| class | chisel6 dhry | chisel3 cmark |
|---|---|---|
| clocked arms (`cra` + `shc` + `ccm` + `crun`) | 55.6 % (37.1 + 7.7 + 6.3 + 4.6) | 53.1 % (10.9 + 10.9 + 24.4 + 7.0) |
| dirty walk (`dw`) | 16.0 % | 24.8 % |
| combinational (`u`, `u_f`, `dc`) | 24.6 % (16.6 + 2.4 + 5.6) | 16.5 % (14.8 + 0.8 + 0.9) |
| X dispatch / X tests (`dc_x`, `xl*`) | 0.01 % | 0 % |
| kernel, `static_eval`, `run_dirty`, libc | ~2 % | ~3 % |

* Both runs are dominated by the clocked half of the schedule (register arms and their commit dispatch), not by combinational
  evaluation or X handling. In the LRM-default model the X-plane work is already out of the picture on this design: with every register
  known after the initial blocks there is no X dispatch left to execute (0.01 %).
* chisel3 spends a quarter of its instructions walking the dirty set and another quarter in `ccm` (17 symbols), against 6 % for
  `ccm` in chisel6: the chisel3 netlist has 4x the units (607 k against 147 k) and the dispatch cost scales with them.
* That is a profile of where instructions go, not a speed-up: the next lever, if one is wanted, is the clocked-arm path
  (`cra`/`shc`/`ccm`) and, for chisel3, the dirty walk. Not touched here.

## 5. What was not done / caveats

* Perf numbers are single runs on a loaded host (other lanes were running; CPU 15 pinned, sibling idle).
* The tests were run by a scratch script that calls `perf stat` on the model the harness built (`ONLY_BUILD=1`), not by the harness
  run stage, to avoid regenerating a 30-minute model; the pass criterion is the harness's (stdout equal, post-hook grep), checked by hand
  (the post-hook `grep 'Hit Good Trap' _execute/stdout.log` run on our output for each test).
* Build steps could not respect the 10-minute step rule for the first build: one generated crate (`n_c86` for chisel6, `n_c51` for
  chisel3) takes 28-40 minutes in `rustc` and cargo does not resume a crate mid-compile, so builds ran with a 40-100 minute limit.
* `linux` (2000-2150 s) and the `default-*` configs were not run. Whether four registers are the only X roots (v9-xsx) is now moot for
  these tests: a zero start of every register and memory runs all of them to a correct result.
