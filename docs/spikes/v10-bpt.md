# v10-bpt: why tiers barely move BlackParrot 1x1, and the one exact lever built (`_qc` commit groups in hot twins: -1.6 % instructions, cycles flat)

Lane v10-bpt (2026-11-19), branch `lane/v10-bpt` from dfb1bd42. Code: `crates/carc-codegen-native/src/tiers_hot.rs` (`qc_then`, `Piece::Owned`), `tiers.rs` (`const_guard` made `pub(crate)`),
test `tests/tiers.rs::a_hot_cluster_that_commits_wide_pieces_runs_the_plane_group_in_its_straight_twin`. Scratch `/mnt/ssd/carc-lanes/v10-bpt` (`bld.sh`, `m.sh`, `rec.sh`, `cls.py`, `hotcls.py`, `ins.py`, `constr.py`).
All numbers: BlackParrot 1x1, `+init_mem=prog.mem`, cmark `+iterations=1` and dhry `+iterations=300`, self-profile trained on `hello`, `perf stat :u` on CPU 7 (23 idle), 3-4 interleaved runs, minimum.
Builds: `def` = LRM default; `dual` = `CARC_TIERS=1` (default hot form); `twin` = `CARC_TIERS=1 CARC_TIER_HOT=twin`; `ts` = `--two-state`; the tiered ones with the `hello` X-region recording
(`x.bp.hello.e8` = `rec/bp.xres`). stdout md5 is identical in every build (cmark `1e8cf167`, dhry `4f33f6e3`).

## 1. Where the build stands

| cmark 1 it | cycles G | vs Verilator | instr G | IPC | branch-miss G | ic_fill_miss G |
|---|---:|---:|---:|---:|---:|---:|
| Verilator | 13.73 | 1.00 | 40.59 | 2.96 | 0.015 | 0.002-0.006 |
| def (LRM) | 18.34 | 1.34 | 45.23 | 2.47 | 0.046 | 0.16-0.20 |
| dual | 18.42 | 1.34 | 43.92 | 2.38 | 0.056 | 0.18-0.22 |
| twin | 18.16 | 1.32 | 46.70 | 2.57 | 0.037 | 0.13-0.15 |
| two-state | 11.38 | 0.83 | 31.28 | 2.75 | 0.022 | 0.007 |

dhry 300 it: Verilator 6.51 G, def 9.26 (1.42x), dual 9.39 (1.44x), twin 8.50 (1.31x), two-state 5.34 (0.82x).

Tier S is entered once and stays: 99.7 % of the static evaluations run in S (1 379 787 of 1 383 867), 0 deopts, 163 taint events (`fwd_mux_oh.data_o/data_masked` 66 times, FP regfile bypass 13, a few pump `state_n`), 0 demoted dispatches.
**Tiers are not failing to engage; the exact tier-S code simply is not cheaper than the default's code on this design.** Twin changes cycles by -1 % (cmark) / -8 % (dhry, mostly ic fills) and instructions by +3 %.

## 2. Top-down (`perf stat -M PipelineL2`, cmark; % of dispatch slots)

| | retiring | bad spec | frontend latency | frontend bandwidth | backend |
|---|---:|---:|---:|---:|---:|
| Verilator | 48.8 | 1.3 | 11.9 | 23.8 | 13.7 |
| def | 40.9 | 4.2 | 16.2 | 28.2 | 10.2 |
| dual | 39.0 | 4.2 | 18.9 | 29.1 | 8.5 |
| twin | 42.6 | 3.5 | 13.9 | 31.1 | 8.5 |
| two-state | 44.8 | 3.9 | 12.9 | 27.4 | 10.5 |

All builds are frontend-bound (backend memory 7-11 % everywhere: data misses are not the gap). In cycles the 4.6 G gap def - Verilator is: instructions 0.8, bad speculation 0.6, frontend latency 1.3, frontend bandwidth 1.9, backend 0.
**Against our own two-state build the gap is the instruction count**: twin executes 46.7 G at IPC 2.57; at two-state's IPC (2.75) those instructions alone are 17.0 G of the measured 18.2 G.

## 3. Instruction fetch misses and executed code

`l2_cache_req_stat.ic_fill_miss`, sampled, by function class (% of fills; total 222 M def, 170 M twin, 13 M two-state, 1 M Verilator):

| def | | twin | | two-state | |
|---|---:|---|---:|---|---:|
| `dw` (dirty walk, clusters inlined) | 43.5 | `dw_t` | 49.7 | `dc` | 61.3 |
| `dc` | 11.2 | `crun_t` | 17.6 | `crun` | 18.7 |
| `crun` | 10.9 | other | 9.4 | other | 6.2 |
| `dc_x` + `u_s` + `shs` + `xflip` | 22.2 | `ccm` | 7.1 | `dw` | 5.9 |
| other, `u_f`, `ccm` | 9.9 | `dc_t` / `dc_x` / `dc` | 4.6 / 4.6 / 2.4 | | |

Executed hot bytes (LBR, `tools/bench/v9/codeden.py`, instructions visited >= 50 times): def 552 KB (`dw` 260, `crun` 61, `u_s` 50, `dc_x` 50, `dc` 46, other 37, `u_f` 22, `shs` 10), dual 561 KB, **twin 544 KB**
(`dw_t` 302, other 63, `crun_t` 55, `dc_t` 43, `dc_x` 29, `u_s` 14), **two-state 333 KB**, Verilator 237 KB. The fill count follows the hot footprint across the 1 MB L2 (v9-xfoot's cliff between 450 and 870 KB): 0.007 G at 333 KB, 0.13-0.2 G at 544-561 KB.

## 4. Where the twin's time and instructions go (line-table build, `CARC_DEBUG_LINES=1`; sampled `cycles:u` / `instructions:u`, symbolizer inline chain, generated line + column)

Cycles (18 G): **cold cluster twins 34.6 %, hot cluster twins 31.3 %, everything else 34.1 %** (clocked arms `crun_t` 8.5 + `crun` 2.2, `u*_s` 4.6, kernel/`n_c*` 3.1, `dw_t` own 2.6, `static_eval` 1.6).
Cold clusters are two-state sized; **hot clusters (345 twinned of 1 400 clusters, 391 with plane units, 7.5 units each) are the excess**: in them plane arithmetic (`qp`) is 11.0 points of the 31.3, change detection (`track::snap/diff/ne`) 10.4, `quad` (xld/xne/xl) 1.8, unit logic 3.5.

Instructions, twin vs two-state (both line-table builds), G:

| | twin | two-state | difference |
|---|---:|---:|---:|
| all | 46.5 | 30.7 | +15.8 |
| clusters | 30.8 | 21.4 | +9.4 |
|  change detection (`track`) | 11.3 | 11.8 | -0.5 |
|  unit logic | 6.2 | 6.2 | 0 |
|  plane arithmetic (`qp`) | 5.95 | 0 | **+5.95** |
|  flag merging (`f \|=`) / marks | 2.9 / 1.35 | 1.6 / 0.8 | +1.3 / +0.5 |
|  unknown-plane compares (`quad`) | 0.97 | 0 | +1.0 |
| outside clusters and `crun` (`u_s`, `static_eval`, kernel, `xflip`, ..) | 9.7 | 4.6 | **+5.1** (plane arithmetic 2.6) |
| `crun` / `dw` own / `cra`+`ccm` | 4.0 / 1.25 / 0.8 | 3.2 / 1.0 / 0.5 | +1.4 |

So the excess over two-state is plane arithmetic (8.6 G, 18 % of all instructions), the machinery around hot outputs (flags, marks, unknown compares, 2.8 G) and out-of-line four-state code that still runs in S (below).
The wide-variable change detection (`track`, 26 % of the twin's cycles) is the same code and the same instruction count as in the two-state build: it is not the tier gap (v10-wchg and v9-chgst closed that road).

**Tier-G text running inside tier S: 7.7 G instructions (16.5 %).** 113 clusters keep tier G's text because `xseq` gave up on `_qc` units (group-level commits of pieces of a wide variable, `cu |= u_qc(s); ..; u_qx(s)`): `dc` fast branch 3.4 G, `dc_x` 1.6 G,
their `u*_s` bodies 2.7 G (one cluster, `dc1242`, calls three plane units of a 474-bit variable for 1.2 + 0.5 + 0.4 G). Every one of the 113 has a `_qc` group.

### Census of the plane units (`CARC_FINE_CENSUS=1` build, twin, same flow)

368 M plane-unit runs per cmark iteration in 391 hot clusters; scalar-class units (347 M runs): inputs all known in 239 M (69 %) by variable, 298 M (86 %) by bit range; 153 M runs are units whose bit ranges lie outside the recorded unknown mask
(their range guard passes 100 %). Plane bodies cost 7.3 G instructions (16 %), **4.8 G of them in units whose range guard passes >= 90 % of the runs**. That is the v10-fine lever (`CARC_FINE=1`: BlackParrot -3.7 % instructions, -2.2 % cycles; Vortex +8 % cycles).

## 5. Answer

Tiers barely move BlackParrot because
1. the default LRM build's cold clusters already run the two-state fast text, so tier S's cold twins save little (instructions 45.2 G -> 46.7 G); the straight plane form of the hot clusters costs about what the guarded dual form did (dual 43.9 G at IPC 2.38, twin 46.7 G at IPC 2.57: equal cycles);
2. the excess over two-state is the hot clusters' real four-state work (unreset caches, the FP register file and the one-hot bypass muxes put X data on wide buses all the time; 69 % of the plane runs read known data, but the X sits in the same variables, so a variable-granular region cannot say so)
   and the code that work occupies: 544 KB of executed hot code against 333 KB, which is the L2 cliff (ic fills 20-30x two-state);
3. 16.5 % of the instructions are tier-G text of `_qc` clusters.
Profile quality is not the limit: training on cmark itself (upper bound) gives -2.2 % cycles (18.15 -> 17.81 G) and -1 % on dhry (8.51 -> 8.44 G).

## 6. The lever built: `_qc` commit groups in the straight twin (exact; twin form only)

`xseq` returned "qc unit" for any cluster with a `_qc` statement. `qc_then` now accepts the group `if <guard> { cu |= u_qc(s); ..; u_qx(s); } else { <fast arm> }` when every `_qc` unit stores a HOT wide variable (a cold one needs the checked store):
if the guard folds to true (a hot bit: hot bits are always set in S) the twin runs THEN only; a run-time guard (unknown planes of the group's inputs, a `cx` counter) keeps the whole group as tier G's text (exact: the units are G's own functions and the
hot bits are set). `CARC_TIER_LOG` now says why a cluster is still not twinned (BlackParrot: `qc: other statement in the group` 67, `qc: guard false` 34, `no units` 31, `qc: stores a cold variable` 3).
Hot twins on BlackParrot 499 -> 542 (190 -> 147 given up).

| twin vs twin + `_qc` (min of 3-4) | cycles G | instr G | stdout |
|---|---:|---:|---|
| BlackParrot cmark | 18.12 -> 18.11 | 46.70 -> 45.94 (-1.6 %) | md5 equal |
| Vortex mini saxpy | 31.79 -> 31.85 | 67.87 -> 67.52 (-0.5 %) | md5 equal |
| EH2 dhry_mt 1500 | 31.97 -> 31.73 | 79.62 -> 79.46 (-0.2 %) | md5 equal |
| E902 cmark 2 (`CARC_TIERS=auto`, twin) | 8.69 -> 8.69 | 26.85 = 26.85 | md5 equal |

No design is slower beyond noise; the BlackParrot cycle gain is 0.0 %: the 16.5 % of instructions that are tier-G text is mostly slow-arm work that the twin only makes straight, not cheaper (plane code has the higher IPC, the guarded G text the lower: the
same trade as dual vs twin), and 132 more clusters stay in G. The three experiments of the lane: (1) this lever: -1.6 % instructions, flat cycles; (2) the profile bound above: -2.2 % cycles at best; (3) none further built: every remaining item is bounded at <= 3 % (section 7).

## 7. What is left (ranked by the numbers above)

1. Plane arithmetic with known inputs: 4.8 G instructions in units whose inputs are known >= 90 % of the runs (v10-fine's unit guard gets 0.65 G of it on BlackParrot, nothing on Vortex). A cluster-level guard with the two-state sequence out of line, or a bit-range region
   made exact by a checked store of hot bit ranges (153 M runs are static-cold at bit granularity), would take the rest.
2. The other `_qc` shapes (counter-guard groups with `_qn` pieces: 67 clusters; `guard false`: 34) and clusters with no unit statement (31): up to about 3 % more instructions, probably no cycles.
3. Footprint: 544 KB hot against 333 KB two-state; the fill count (0.13-0.2 G) is what separates 1.3x from the 0.83x of two-state. Any cut has to remove executed bytes of the hot clusters, not instructions of the cold ones.

## 8. Tests

* `cargo test --release -p carc-codegen-native --test tiers`: 21 passed, 1 ignored (the new one included: native equals the interpreter under `hot:w1..w8`, `allcold`, `rand:4`, `hot:w3`, `hot:w1,w8`, fuzz seeds 0-3, X and 0 initial values, `CARC_XB_CHECK=1`; the source must hold a `_xt` twin that runs `_qc(s);`). `--lib tiers`: 30 passed.
* `xspec` subset (`xchg qc slow wide`) under `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1`: 37 passed, 3 failed, all three the known source-shape / mutation tests of the twin model
  (`part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms`: sshare is off under tiers; `the_slow_sequences_of_a_big_design_call_the_four_state_bodies`: counts `dc*_x` calls of `_s` bodies, v10-carm section 3;
  `without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails`: the sabotaged path is unreachable under the knobs, v10-local section 5). No native != interpreter divergence.
* `cargo fmt --all` and `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean.
