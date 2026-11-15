# v9-foot: executed code per cluster on C906, E906 (and Vortex): census, one rule landed (the epilogue's X bits join the cluster guard), one negative

Base 5ffebe79 (main). LRM default (four-state), harness command lines (`tools/bench/v9hot/gen.py`, `RTLMETER_COMPAT=0`). Cycles `cycles:u`, **min / median of 11 interleaved runs on CPU 9** (25 idle), Verilator 5.053 (the
RTLMeter `Vsim`) in every set; instructions exact; stdout md5 equal in every row (and to Verilator's). CPUs 8-11,24-27. Builds: 1 harness build each for C906, E906, EL2, Vortex mini (base binary), then free
generated-crate rebuilds (`gen.py`, 85-135 s). Scratch `/mnt/ssd/carc-lanes/v9-foot` (deleted at hand-back).
New measurement tools (scratch only, not committed: they are small variants of `tools/bench/v9hot/dwcensus.py` for crates split over many files): `census.py` (perf samples by source region of a `CARC_NO_DC_INLINE=1` build with line tables),
`dwc2.py` / `shapes.py` / `dumpdc.py` / `topfn.py` (ss.c single-step windows -> executed bytes and dynamic instructions per region, instruction shapes per region, annotated asm of one cluster, executed bytes per function class).

## 1. Census (exact: `ss.c` single-steps 2 windows of 8 M instructions of the steady state; `CARC_NO_DC_INLINE=1` build so the clusters are symbols; regions as in v9-dwshape)

### C906 memcpy (base): class level, inlined build (`fpx2.py`, per window)

| class | exec KB | 64 B-line KB | functions | % dyn instr | text KB |
|---|---:|---:|---:|---:|---:|
| `dw<N>` (clusters inlined) | 315.5 | 374.0 | 31 | 27.1 | 2 745 |
| `cra<w>_<b>` (clocked arms) | 99.0 | 139.7 | 212 | 9.0 | 628 |
| other (`shc`, kernel, `run_dirty`, ...) | 72.5 | 99.7 | 159 | 24.0 | 3 630 |
| `dc<N>_x` | 42.4 | 55.3 | 53 | 3.0 | 6 656 |
| `u<d>_<u>` | 48.2 | 54.0 | 52 | 4.9 | 162 |
| `dc<N>` (not inlined) | 24.5 | 29.9 | 47 | 2.4 | 609 |
| `u_s`, `xat`, `u_f`, `crun`, `shs`, `static_eval`, `ccm` | 80 | 118 | | 29 | |
| **total** | **682** | **876** | | | |

L1i fills from beyond the L2 are still 38 per 1 000 instructions (262 M per 6.9 G; Verilator about 1): the sweep is still over the cliff, 50 % of the dynamic instructions are in 97 KB, 90 % in 407 KB.
IPC 1.46 against Verilator's 2.1, instructions only 1.115x Verilator's: C906 memcpy is a footprint problem, not an instruction-count one.

### The cluster shell by region (executed bytes per window; dynamic instructions of the `dc` functions)

| region | C906 memcpy exec KB | % exec | % dyn | E906 cmark exec KB | % exec | % dyn |
|---|---:|---:|---:|---:|---:|---:|
| body (fused unit bodies) | 114.1 | 37.9 | 37.5 | 78.2 | 36.4 | 33.9 |
| slow sequences `dc<N>_x` | 34.9 | 11.6 | 9.8 | 13.9 | 6.5 | 5.4 |
| chg (`let rm = diff(&rb, &snap(..))`, flag mapping) | 33.0 | 11.0 | 11.6 | 26.7 | 12.4 | 12.5 |
| xepi (unknown-plane epilogue after the body) | 32.7 | 10.9 | 10.8 | 35.3 | 16.4 | 18.0 |
| marks (`s.dm[w] \|= (f as u64) << b`) | 31.1 | 10.3 | 9.3 | 28.1 | 13.0 | 11.2 |
| guard (`if xl(cx[k] != 0) { dc_x }`) | 27.8 | 9.2 | 8.3 | 9.9 | 4.6 | 3.6 |
| frame (pushes/pops: gone when `dc` is inlined into `dw`) | 16.8 | 5.6 | 8.4 | 13.8 | 6.4 | 10.0 |
| prologue (`rb` snapshot, flag inits) | 10.7 | 3.5 | 4.4 | 9.2 | 4.3 | 5.3 |
| **total** (609 + 51 `_x` clusters / 480 + 16) | **301** | | | **215** | | |

The shell (everything but the body and the slow sequences) is 50 % of the executed bytes of the `dc` clusters on C906 and 55 % on E906: 150 KB, 20 % of the whole footprint. Per cluster: guard 46 B, chg 54 B, marks 51 B, xepi 54 B, prologue 18 B.
The generated code of each part is already tight (`dc2880`, 3 outputs: 56 executed instructions in all, the diff is `movdqu/pcmpeqb/pmovmskb/xor`, the marks `or reg, [dm]`).
Instruction shapes of the shell (`shapes.py`, bytes executed): guard = `jne` 19 %, `cmpb $0,cx(%rdi)` 15 % (a 13-byte test per cluster, disp32); xepi = `mov $0,reg` 24 % (the flags `f0..` held in registers across the cold chain)
and `jne` 14 %; marks = `or reg,[dm]` 24 %, `shl` 16 %, `movzbl` 15 % (flag -> bit), `cmov` 8 %.

Top clusters (exact dynamic instructions per window; full lists in the scratch `prof/*.top`): C906's 30 hottest are 583 k of 8 M instructions (7 %), E906's 898 k (11 %). Two shapes, not one:
* C906: 10 of the 12 hottest are slow sequences `dc<N>_x` (persistent X in the register file: 17 KB of the 35 KB executed are the 5-byte unit calls `u<d>_<u>(s)`, 5 KB `_f`, `xld`/`xne` snapshots 2.4 KB) and fast clusters of 5-6 KB executed.
* E906: the 12 hottest (dc1937-1946, 1837, 1922, 2293-2303) are 4-5 KB each; the largest are sequences of 20-24 inlined dual-unit wrappers (a test of the X bit per unit, then the `_f` body) with 20 unknown-plane snapshots
  (`ox<i>`) and compares; 281 of 522 executed instructions per run are the unit bodies, 40 the snapshots and compares.

By cycles (`perf record -e cycles:u`, C906 memcpy, `dc` is 30 % of all samples) the change compare `chg` holds 54 % of the `dc` samples, against 11 % of its executed bytes: the first lead, see 3.

## 2. What landed: the unknown-plane bits of the epilogue join the cluster guard (`CARC_NO_XEPI_GUARD=1` keeps the epilogue)

A cluster's fast branch ends with an epilogue (`if xl(cx[k] != 0) { if xbc(s, b) { s.qx<v> = 0; f<g> = true; xf = true; } ... }`) that clears the unknown planes and bitmap bits of the variables the bodies store whole,
because the bodies' own store checks were cut. A fast branch runs only when the cluster's guard (`xl(cx[a] | .. != 0)` over the bits of its inputs) is false, and its bodies store known values only, so a run that starts with all epilogue bits clear
cannot set one: the epilogue test is false. The rule moves the epilogue's bit set into the guard (one counter test at the entry: the union of the two sets is one counter `cx[k]`, where there were two); a run that starts with one of them set takes the
slow sequence `dc<N>_x`, which compares and clears every unknown plane itself (exact for known inputs too: the slow path is the general four-state sequence). Applies to clusters that have a guard (`plan.tests` non-empty) and no field-grain gate
(`plan.xf`); the others keep the epilogue. C906: 2 165 clusters lose it (12 keep), E906 1 579 (19 keep); the fast branch has no cold chain of `xbc` calls and no `f`/`xf` flags live across it.
Code: `stat.rs` (the epilogue block and the guard block of the cluster emitter). Text: C906 30.34 -> 29.24 MB (-3.6 %), L1i fills from beyond the L2 258.9 -> 238.6 M (-8 %).

## 3. Negative experiment: scalar change compares (`CARC_CHG_SCALAR`, reverted)

Hypothesis: the post-body `movdqu` of the 16-byte output block loads bytes that the body has just stored with narrow stores (a store-forwarding failure: `ls_bad_status2.stli_other` 73 M per run), and the samples pile up on its consumer.
Variant: the block diff replaced by one compare per variable at its own width (`ne_part`, loads that forward), same `rm` mask. C906 memcpy: STLI events 73.4 -> 46.6 M, but instructions +5.7 % and cycles
**+6.8 % / +6.2 %** (4.799 / 4.826 G against 4.494 / 4.547 G). Negative: the cycles at the `chg` instructions are the wait for the body's results (and the mispredicted `rm != 0` branch), not a forwarding stall; a per-output form costs
more than it saves, as v9-chgst's bound said.

## 4. Measurements: base 5ffebe79 -> new, against Verilator (min / median of 11 interleaved runs)

| row | Verilator cycles min / med | base cycles min / med | **new** cycles min / med | change min / med | new / Verilator (base) | instr base -> new (Verilator) | text MB base -> new |
|---|---|---|---|---|---|---|---|
| C906 memcpy `+iterations=101` | 2.911 / 2.975 G | 4.539 / 4.631 G | **4.491 / 4.585 G** | **-1.1 % / -1.0 %** | 1.543x (1.560x) | 6.923 -> 6.881 G (6.210) | 23.54 -> 22.44 |
| C906 cmark `+iterations=2` | 32.29 / 32.86 G | 39.67 / 40.66 G | **39.16 / 40.11 G** | **-1.3 % / -1.4 %** | 1.213x (1.229x) | 64.13 -> 63.60 G (66.26) | |
| E906 memcpy `+iterations=100` | 2.589 / 2.607 G | 4.505 / 4.686 G | **4.397 / 4.481 G** | **-2.4 % / -4.4 %** | 1.698x (1.740x) | 9.247 -> 9.190 G (6.719) | 16.61 -> 15.88 |
| E906 cmark `+iterations=1` | 8.856 / 8.926 G | 14.281 / 14.592 G | **14.245 / 14.380 G** | **-0.3 % / -1.5 %** | 1.609x (1.613x) | 29.10 -> 28.89 G (22.56) | |
| EL2 dhry `+iterations=300` (`EL2_tb_top.sv`) | 3.661 / 3.688 G | 3.459 / 3.518 G | **3.380 / 3.394 G** | **-2.3 % / -3.5 %** | 0.923x (0.945x) | 8.984 -> 8.912 G (9.927) | 12.43 -> 11.92 |
| Vortex mini saxpy `+iterations=1` | 26.60 / 26.79 G | 81.14 / 82.16 G | **80.62 / 81.41 G** | **-0.6 % / -0.9 %** | 3.031x (3.050x) | 137.42 -> 137.02 G (76.25) | 10.75 -> 10.54 |

None slower; stdout md5 of base and new equal in every row (and equal to Verilator's in the five that print the same text; Vortex's reference prints other text: base and new share one md5, as in v9-vtx2).
The text column is `size` of the binary (text+rodata of the generated crates). The other designs of the size rules (E902, BlackParrot) were not rebuilt: the rule is a text rule of the cluster emitter and shrinks the generated code of every design that has clusters with guards.

## 5. Tests

* `xspec.rs::the_epilogue_bits_join_the_guard_of_the_cluster` (`xspec_cluster_epi`: whole stores on every path, conditional, partial, cluster-local, input walking through known, X and Z): native == interpreter with `CARC_XB_CHECK=1` with the rule and with
  `CARC_NO_XEPI_GUARD=1`; the number of `{ if xbc(s, N)` epilogues in the generated source falls with the rule (red with the off switch). `without_the_epilogue_the_cluster_reducer_fails` (existing, `CARC_XEPI_OFF=1`) still proves the reducer sees a missing clear.
* `a_bailing_cluster_wakes_only_the_readers_of_what_changed` sets `CARC_NO_XEPI_GUARD=1`: with the epilogue bits in the guard the first runs (which start with X) take the slow sequence with its exact flags, and the old-flags run no longer shows the spurious wake-ups the reducer counts.

## 6. What is not done

* The hottest clusters of E906 and C906 are not fast-branch clusters: sequences of dual-unit wrappers (E906) and slow sequences (C906). The next lever is the `dc<N>_x` call sequences (5-byte `u<d>_<u>(s)` calls, 17 KB executed on C906) and the per-unit X test of the unfused clusters;
  the unknown-plane snapshots of the outputs (`ox<i>`: the qx planes of one cluster are nearly contiguous in the struct, `qx3552..qx3638` of E906's dc1939 span 31 bytes for 14 outputs) could be one block snapshot + `diff`, but the offsets are known only after
  `tidy::split_state` (a post-split text pass like `sshare`, `offset_of!` for the adjacency); 40 of 522 instructions of the hottest E906 cluster, so a few tenths of a percent each; not built.
* The marks mapping (`f |= (rm & mask) != 0`, then `(f as u64) << b`: 4-5 instructions per group, 10 % of the shell) and the 13-byte guard test per cluster are the other shapes the census names; merging groups over-marks (a spurious cluster run), which the reducers count.
* The slow-path increase: clusters whose epilogue variables start a run with X (rewritten every cycle by another writer) now take `dc<N>_x` where the epilogue was a handful of instructions; the rows above include that cost (the slow sequences are 14 % of C906's executed `dc` bytes against 11.6 % before in the two exact windows, which start at different simulated times), and all are faster.
