# v9-chgreg: the cluster "nothing changed" branch is a coin flip; cheap clusters run their marks unconditionally (EH1 dhry -6..-7.5 %, BlackParrot cmark -4.5 %, EL2 -2.2 %)

Lane v9-chgreg (2026-11-16), branch `lane/v9-chgreg` from main 2fa5c1fa. CPUs 0-3,16-19 (measured on CPU 3, 19 idle, no builds running), scratch `/mnt/ssd/carc-lanes/v9-chgreg`.
Numbers: `perf stat` `instructions:u` / `cycles:u` / `branch-misses:u`, interleaved base/new runs, min (median) of 5-7, LRM default (four-state). Stdout of every build is identical to the Verilator `Vsim`
(md5 of the output without the `$finish` source-location line, equal for base, new and Verilator on all five designs). EH1 uses the TRST-fixed testbench `tools/bench/v9/EH1_tb_top.sv`.

## 0. Result

One change, default on (`CARC_NO_ANYSKIP_FREE=1`, or `CARC_ANYSKIP_FREE=0`, at generation time restores the old form; `CARC_ANYSKIP_FREE=n`, default 16, is the largest mark cost without the branch):

| | base | new (16) | change |
|---|---:|---:|---:|
| EH1 dhry 2000: cycles G, min (median), two sets | 17.162 (17.197), 17.099 (17.406) | **15.883 (16.153), 16.071 (16.267)** | **-7.5 % / -6.0 %** |
| EH1: instructions G / branch misses M | 47.500 / 65.3 | 47.465 / 26.3 | -0.1 % / **-60 %** |
| EL2 dhry 300: cycles G | 3.012 (3.031) | **2.945 (2.961)** | **-2.2 % (-2.3 %)** |
| EL2: instructions G / branch misses M | 8.616 / 6.07 | 8.706 / 4.03 | +1.0 % / -34 % |
| E902 cmark 2: cycles G | 9.854 (9.869) | **9.767 (9.811)** | **-0.9 % (-0.6 %)** |
| E902: instructions G / branch misses M | 27.237 / 16.95 | 27.471 / 15.44 | +0.9 % / -9 % |
| BlackParrot 1x1 cmark 1: cycles G | 31.800 (31.843) | **30.354 (30.420)** | **-4.5 % (-4.5 %)** |
| BlackParrot: instructions G / branch misses M | 55.522 / 226.9 | 55.517 / 193.3 | 0 % / -15 % |
| Servant qerv dhry 1000: cycles G (two sets, order swapped) | 31.761 (31.839), 31.838 (31.948) | 32.052 (32.062), 31.998 (32.073) | **+0.9 % / +0.7 %, +0.5 % / +0.4 %** |
| Servant: instructions G / branch misses M | 103.888 / 42.4 | 103.965 / 41.5 | +0.07 % / -2 % |

Servant is the only row that is not better, and it is the one loss: +0.4..+0.9 % cycles at +0.07 % instructions (its comb clusters are a small part of the time; it is the layout / code
placement noise class the earlier lanes saw, but it was reproduced in both orders, so it is reported as a small loss rather than as noise).

## 1. What it is

The integrator's profile (EH1, `perf record -e branch-misses:u`) put the misses in the `dw*` walks: every cluster ends with `let rm<k> = <block compare>; f<g> |= (rm<k> & bits) != 0; ...; if rm<k> != 0 || xf { <marks> }`.
59 % of EH1's cluster runs change something, so `if rm != 0` is a near coin flip. The marks themselves are single `or` instructions per dirty word (`s.dm[w] |= (c1 & m1) | (c2 & m2) | ...`), so the work the branch
skips is small for most clusters; the mispredict it costs (about 20 cycles) is larger than a few ALU operations.

`stat.rs` (`anyskip_free`, next to `any_skip`): the skip is kept only when the cluster's mark cost exceeds the threshold, `mark_cost = dirty words written + groups + group parts` (the number of
statements the branch would skip). Cheap clusters (few words / groups) drop the branch; expensive ones keep it. The condition is per cluster by the static mark count, not per design.

## 2. Threshold sweep (EH1 dhry 2000, min cycles G, 5 / 3 runs interleaved; E902 / EL2 where marked)

| `CARC_ANYSKIP_FREE` | EH1 cycles G | EH1 branch misses M | EH1 instr G | EL2 / E902 / BP |
|---|---:|---:|---:|---|
| 0 (base) | 17.16 | 65.3 | 47.500 | |
| 6 | 17.18 | 67.8 | 47.565 | |
| 10 | 16.68 | 49.7 | 47.331 | |
| **16 (landed)** | **15.88 / 16.07** | 26.3 / 28.0 | 47.465 | EL2 -2.2 %, E902 -0.9 %, BP -4.5 % |
| 24 | 16.04 | 27.7 | 47.719 | |
| 40 | 16.15 | 21.7 | 47.737 | |
| 1000 (never skip, = `CARC_NO_ANY_SKIP`) | 16.04 | 21.2 | 47.746 | EL2 -1.6 %, **E902 +3.5 %** (28.614 G instr), BP -4.5 %, Servant +0.2 % |

The v9-chgst lane's experiment 4 (unconditional marks, no threshold) was a loss on E902 / EL2 and a wash on EH1; the threshold is what makes it a win: E902 has the large mark sets that make the unconditional
form +3.5 % instructions, and the threshold keeps the branch exactly there.

## 3. Item 1 (change detection in registers at the last store): not built, evidence against

* The store-forwarding premise on EH1: the per-variable compare (loads of the variable's own width, v9-dwsf) removes the stalls for the blocks it covers. `CARC_BLKSCALAR_MAX=8` on top of this change
  (EH1 dhry 2000): cycles 15.908 G against 15.909 G (identical), instructions +1.3 %; `CARC_BLKSCALAR_MAX=16`: cycles **+5.4 %**, instructions +6.4 %. So removing the stall for blocks of 5-8 / 9-16 variables does not
  gain cycles on EH1, and a register compare at the last store has the same per-output cost (a load of the entry value, a compare, a flag update: 3-4 instructions per output) as that form, minus the re-load of the
  stored value. The cost model of v9-chgst (per-output form loses whenever outputs > groups: 5.4 outputs / 4 groups per EH1 run) and the v8-widechg / v8-wmark measurements (write-time detection a loss on
  BlackParrot, opt-in) point the same way. The residual EH1 misses after this change are 26 M against 65 M; the `dw*` walks hold about 45 % of them, the rest is `crun*` / `u*_f` (clocked arms, lane v9-xarm's area).
* Not implemented, therefore: the last-writer analysis would also have to rewrite the text of every fused unit body (stores are `s.g<k>.qv<N> = (E) as T;` inside `'u<n>: { ... }` blocks), keep the
  block-vector compare for the unrewritten outputs and split `rm` masks per output; with the proxy above negative it was not worth the code.

## 4. Tests / gates

`tests/xspec.rs::cheap_cluster_marks_skip_the_nothing_changed_branch_and_equal_the_interpreter` (`tests/sv/xspec_region_x.sv`): native equals the interpreter with `CARC_XB_CHECK=1` with the change and with
`CARC_NO_ANYSKIP_FREE=1`; the default source has fewer `if rm0 != 0` branches than the switched-off one. The marks are computed from the same flags in both forms (the change only removes a guard), so no reducer
of the X cases (outputs written several times, written on some paths, X/Z arriving and leaving) changes meaning; the whole `xspec` binary is run once under `CARC_XB_CHECK=1` (section 5).

Builds: 1 carcilator binary (+2 incremental), generated-crate builds EH1 12, EL2 3, E902 3, Servant 3, BlackParrot 3.

## 5. Gates

`cargo fmt --all` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 242 passed, 1 failed, 2 ignored (1909 s); the one failure,
`without_the_unknown_plane_flag_the_cluster_change_reducers_fail`, is a negative control of the any-changed branch's `xf` condition (v8-xfwd) and cannot fail where the branch is gone: it now runs with `CARC_NO_ANYSKIP_FREE=1` and passes (rerun alone).
