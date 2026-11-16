# v9-crun: the X-free branch of the clocked-unit arms, and the executed footprint

Base 540cf868 (= v9-c906 tip: xsched2 + widet + C906 boot rules). Every figure is a count (`instructions:u`, `branch-misses:u`, `perf stat` on CPU 1, other lanes on the machine) unless it says
cycles; cycle figures are the minimum of 11 interleaved runs on CPU 1 and are **noisy** (load average 25-30 during the lane). stdout of every build equals the base's (md5 of the output without
the `- ` lines, as the harness compares). Models: `/mnt/bulk/carc-bench/v9-crun/{r1,r2,r3}` (C906), `EH1r1/r3`, `E902r1/r3`, `EL2r1/r3`; r1 = arm guard + commit guard, r2 = r1 + the slow
branch calls `_s` directly, r3 = r2 + one guard per dispatch bit. Base models: `/mnt/bulk/carc-bench/v9-c906/{c906f,EH1on,e902f,EL2on}` (v9-c906 rules 1+2 = this lane's base).
Scripts (kept in `/mnt/ssd/carc-lanes/v9-crun/work`, not committed): `st.sh`, `cyc.sh` (interleaved cycles), `cls.py` (symbol classes), `pb.sh`/`pb2.sh` (probes).

## 1. The extra per-arm constructs, `--x-initial 0` against `--two-state` (same schedule)

C906 and EH1 generate the same arm shape as the probe `v9b_crun_x.sv` (300 X-free enable flops, one X register elsewhere; 500 000 clock edges): `crun`+`ccm` are 80 % of its
instructions at the LRM default (`--x-initial 0` is identical: 9.761 G both; `--two-state` 3.861 G). The two-state arm of a unit is
`{ let b = s.v; u(s); { let uf = s.v != b; if uf { marks } } }`; the four-state arm adds, per unit and edge (source constructs, instructions from the probe deltas in section 3):

| construct in the four-state arm | where | what it is | cost |
|---|---|---|---|
| `let bg = xl((s.xb[w] & m) != 0); let bx = if bg { xld(&s.qx) } else { 0 }` | before the call, per scalar output | X-present test + conditional load of the unknown plane | ~5 (byte load, and, branch, select/load) |
| `\| ((bg \| xl((s.xb[w] & m) != 0)) && xld(&s.qx) != bx)` | after the call, per output | second test of the same bit, second load, compare | ~6 |
| `if xl((xbw & mask) != 0) { u_s(s) } else { u_f(s) }` | unit wrapper | tests of the inputs (merged by word) and a second inlined copy of `u_f` in every arm | ~4 + text |
| `/*XS*/ if xbc(s, bit) { s.qx = 0; }` | in `u_f`, per whole store | store check of the output (the third test of the same bit) | ~3 per output |
| `s.nv = s.qv; if xl((s.nb[w] \| s.xb[w]) & m != 0) { s.nx = s.qx; nb_put(..) }` | NBA copy-in of a target the unit reads after storing it (merged units: `if (c) a <= x; b <= a;`) | the two-plane shadow: copy plus X test | ~7 |
| `s.nv = v; if xl(s.nb[w] & m != 0) { s.nx = 0; nb_put(..) }` | `u_f` store into the shadow | shadow-X check | ~4 |
| `ccm` commit line: `ch = (qv != nv) \| (xl((nb\|xb) & m) && xld(qx) != xld(nx)); qv = nv; if xl((nb\|xb) & m) { qx = nx; xbp(..) }` | per NBA target | two more tests of the same bits, plane compare and copy | ~14 against 6 for the value plane |

Two-state has no commit for these units at all (the writer stores through a local `nbs_` and writes back at its end): a four-state target with a read after a store on some path
(`plan_dq`) cannot do that, so it keeps `nv/nx` + `ccm` (not changed here, section 5). Per-unit instruction counts on the probe: 65 four-state, 25.7 two-state.

## 2. Rules (all default-on with an off switch; reducer `tests/xspec.rs`, design `tests/sv/xarm.sv`)

| # | rule | off switch | unsafe variant | reducers |
|---|---|---|---|---|
| 1 | **X-free branch of the arm**: one test (`merged_guard`: bitmap bits merged by 8-byte word) of the X-present bits of everything the unit reads (the wrapper's tests) and every variable its fast body stores (`xmarked`), plus the `nb`/`xb` bits of the NBA shadows it copies in and stores into. Pass: the unit's fast body is inlined with its store checks cut (`strip_xmarks`, new `strip_nbmarks` for the shadow-X checks, marked `/*XN<v>*/` in `store_qk_nshadow`), the value planes are snapshotted and compared and no unknown plane is read; the copy-in is `nv = qv`. Fail: the arm as before, but the unit's four-state body is called directly (`u_s`, the guard has seen the inputs) | `CARC_NO_XARM=1` (all), `CARC_NO_XARM_S=1` (wrapper in the slow branch), `CARC_XARM_OPS=<n>` (largest unit, default 150 ops) | `CARC_XARM_UNSAFE=noguard`: the checks are cut but the stored variables are not in the guard | `clocked_unit_arms_have_an_x_free_branch_behind_one_guard` (native == interpreter with `CARC_XB_CHECK=1`; X in inputs and outputs; `q` starts X and gets a known value; the output has `'ux` blocks with the rule and none with `CARC_NO_XARM=1`); red with the off switch: the `on >= 3 && off == 0` assertion; red with the unsafe variant: `an_x_free_branch_that_ignores_its_outputs_fails_the_arm_reducer` (`q` keeps its X: native != interpreter) |
| 2 | **X-free commit**: a `ccm` bit whose targets are all split two-plane variables commits behind one test of their `nb`/`xb` bits; pass: `ch = qv != nv; qv = nv; marks` (the value planes alone) | `CARC_NO_XARM=1` | (the guard's bits are the rule's soundness: `noguard` leaves them in; the reducer's `q` is an NBA target) | same reducer |
| 3 | **One guard per dispatch bit** when every unit (two or more) of the bit has an X-free branch: the union of the unit guards in front of the X-free branches in order; fail: the per-unit arms of rule 1 | `CARC_NO_XARM_BIT=1` | - | same reducer: native == interpreter with it off; `on > nobit` (the guard over a bit repeats the X-free branches) |

Soundness (LRM 6.8: a four-state variable is X until written; 11.4: operators on known operands give known results): the bitmap bit of a variable is clear only while its unknown plane is
zero (the invariant `CARC_XB_CHECK` verifies after every evaluation); with every input bit and every stored variable's bit clear, the fast body stores known bits over a zero plane, so
the unknown plane stays zero, the bit stays clear, and the change flag is the value-plane compare. A unit that may leave its fast body (`bail`), a unit with a pending-report flush
(`pend_warn`), split units, silent-skip units and units over 150 ops keep the old arm.

## 3. Measurements

Probe `v9b_crun_x.sv` (instructions, G): base 9.761; rule 1 arm guard 8.703; + shadow bits folded into the guard 8.338; + rule 2 7.699; + rule 3 6.733 (**-31 %**; `--two-state` 3.861).
Branch misses on the probe 7 M -> 0.1 M. A probe with half the units reading the X register (`probe2`): off 4.838, rules 1+2 4.441, with rule 3 4.567 (+2.8 % against rules 1+2: an X-live unit
drags the X-free ones of its bit through the second guard).

C906 memcpy (`+iterations=N`, steady state = slope per iteration; boot is the N=1 run):

| build | N=1 (G) | N=301 (G) | slope M/iter | N=700 (G) | br-miss N=301 (M) | min cycles N=101 (G, noisy) |
|---|---:|---:|---:|---:|---:|---:|
| Verilator | 2.062 | - | 41.5 | 30.030 | 57.7 (N=700) | 2.90 |
| base | 1.723 | 17.346 | 52.08 | 38.073 | 253.7 | 7.66 |
| r1 (rules 1, 2) | 1.691 | 16.800 | 50.36 | - | 253.2 | 8.31 (noise) |
| r2 (+ `_s` call) | 1.645 | 16.290 | 48.82 | - | 205.1 | 7.14 |
| **r3 (+ per-bit guard)** | **1.636** | **16.165** | **48.43 (-7.0 %)** | **35.441 (-6.9 %)** | **185.8 (-27 %)** | **6.93 (-9.5 %)** |

C906 memcpy N=700 is 1.27x -> **1.18x** Verilator in instructions; cmark (N=1 / N=3, G): base 37.277 / 100.323, **r3 34.658 / 93.238 (-7.0 %)**, slope 31.52 -> **29.29 G** against Verilator 28.9
(**1.01x**; N=1 0.93x; its branch misses N=1 351 M -> 245 M); cycles remain 2.4x Verilator (IPC 0.94 against 2.14).

Other designs (same TRST testbenches as v9-chgst; slope of two iteration counts, G per iteration; stdout identical):

| design / test | base | r1 | r3 | change | cycles min of 11 (base -> r3, noisy) |
|---|---:|---:|---:|---:|---|
| EH1 asic dhry N=1 / N=301 | 2.029 / 12.826 G | 1.990 / 12.580 | 1.969 / 12.437 | -3.0 % (slope 35.99 -> 34.89 M) | 4.823 -> 4.510 G (-6.5 %), br-miss 14.2 -> 13.3 M |
| E902 cmark N=1 / N=3 | 17.429 / 48.311 G | 17.004 / 47.123 | 16.837 / 46.650 | -3.4 % (slope 15.44 -> 14.91 G) | 6.374 -> 6.194 G (-2.8 %) |
| EL2 dhry N=1 / N=301 | 1.6627 / 10.235 G | 1.643 / 10.117 | 1.628 / 10.018 | -2.1 % (slope 28.57 -> 27.97 M) | 4.134 -> 4.071 G (-1.5 %, noise) |

E902 cmark at `+iterations=2` is now about 1.05x Verilator (30.209 G; was 1.088x). `--two-state`: the generated code is unchanged by construction (the rules need a two-plane unit or a
`nb`/`xb` bit; the two-state build has none).

## 4. Executed footprint (LBR, `tools/bench/lbr_lines.py`, 41 iterations of memcpy, 64-byte lines that execute, KB)

| class | base | r1 | r3 |
|---|---:|---:|---:|
| `crun` + `cra` arms (`crunN` 373 + `gen:other` 189 in base) | 562 | 545 | **479 (-15 %)** |
| `dc` (comb clusters) | 392 | 403 | 406 |
| `_s` (four-state unit bodies) | 214 | 215 | 220 |
| `dc_x` | 86 | 88 | 89 |
| `u_f`, `ccm`, `static_eval`, `dw`, runtime, rest | ~92 | ~92 | ~94 |
| **total executed** | **1 346** | **1 343** | **1 288 (-4.3 %)** |
| lines carrying 90 % of the line visits | 630 | 620 | 579 |

(Verilator ~250 KB, two-state 645 KB; the L2 is 1 MB.) The arm guards do not grow the executed text (the slow branch of an X-free unit never runs; the duplicated fast body is in the cold
side) and the per-bit guard removes the per-unit guards of the clusters that run X-free. What stays: `dc` 406 KB (13.6 % of 2.98 MB of text executes), `_s` 220 KB (1 000 distinct four-state unit
bodies of the constant-X cones: the v9-xconst lane's), `dc_x` 89 KB. None of those is code that is "not needed in the X-free case": they run because the X is persistent in C906's never-reset datapath.

## 5. Not done, and why

* **Direct staging of NBA targets for units that read a target after storing it** (the `ccm` shadow): the largest remaining four-state-only cost in the probe (`ccm` 1.45 G of 6.7 G; two-state has
  none). It needs the unit emitter to write a local and store it back on every exit for the two-plane fields (`with_direct` does it for the one-plane ones); `ccm` is 0.3 % of C906's steady
  state and 1.4 % of E902's, so it is not what stands between those designs and Verilator.
* The slow branch of a unit that shares a bit with an X-live unit still pays one extra guard (probe 2: +2.8 %); a per-bit guard that adapts at run time (a sticky "this bit is X-live" flag) would
  avoid it and was not tried.
* Cycles stay 2.4x Verilator on C906: the remaining executed text (`dc` and `_s`) is not arm code.


---

# Round 2 (2026-11-16, base e5bea6b0): direct-branch dispatch instead of the `match b` jump table: three negatives, nothing landed

Lane v9-crun, branch `lane/v9-crun` reset to e5bea6b0. CPUs 0-3,16-19, measured on CPU 3 (19 idle, neighbours busy: base saxpy spread 62.5-65.4 G between sets), `perf stat` cycles:u / instructions:u / branch-misses:u, Vortex mini saxpy `+iterations=1`, base built with the same binary family; stdout md5 equal in every variant.

Where the misses are (`perf record -e branch-misses:u`, base): `dw` walks ~35 %, `crun1` 4.9 %, `crun2` 3.4 %, `crun0` 2.0 %, `ccm0` 1.8 %, `ccm2` 0.9 %: the arm dispatch is ~13 % of 518 M misses (~65 M, ~1.3 G cycles, ~2 % of the run at most). The hot samples of `crun1` sit on the `movslq (table,%r12,4); add; jmp *%rcx` after `tzcnt`. Of crun0's 65 arms 53 are already out-of-line `cra0_k` calls, so the table hop is `jmp` then `call`.

| variant (saxpy, 1 iteration) | cycles min | instructions | branch misses | vs base |
|---|---:|---:|---:|---|
| base (`match b` table) | 62.5-63.1 G (65.4 G in one loaded set) | 108.22 G | 513-519 M | |
| `CARC_DISPATCH_SEQ=1` (existing opt-in: an `if bit` per arm, in bit order) | 65.22 G | 108.47 G | 572.6 M | +3.6 % (single run) |
| binary tree of direct compares on `b` after the `tzcnt` loop (`b < k` ranges, `b == k` leaves, arms in bit order; crun and ccm) | 65.53 G | 109.04 G | 610.7 M | **+3.9 %** (single run, base 63.08 G in the same set) |
| bit tests behind a test of their group of 8 bits (the `dw` form) | 63.81 G min / 65.19 G med | 107.14 G (-1.0 %) | 556.9 M | **+1.7 % min / +3.8 % med** (6 interleaved runs, base 62.72 / 62.81 G) |

All three variants cut instructions or leave them within +0.8 %, and all three add 40-95 M branch misses: the conditional branches that replace the indirect jump are predicted worse than the jump (the Zen 4 indirect predictor with its history picks the arm of a stable sequence better than the 2-6 data-dependent conditional branches per arm run, whose outcomes depend on which clock groups fired). This agrees with v8-bpperf3, v9-bp2s and v9-chgst, which measured the bit-test `crun` negative on BlackParrot, E902/C906-class designs and OpenTitan; Vortex is no exception. The code for the tree and group variants was not kept (reverted; the existing `CARC_DISPATCH_SEQ=1` stays opt-in). Stopped after three negatives as the brief says: the upside was bounded at ~2 % of the cycles by the miss census above, and every direct-branch shape measured is slower.

Not tried: always-run arms (`clk_always` bits, 5 of crun1's) as unconditional straight-line calls between the table picks; gated by `fw` they are tests again, and their share of the misses is below 1 % of the total.
