# v9-text: where BlackParrot's machine code goes (static, executed, fetched beyond L2), and the one rule that landed

Lane v9-text (2026-11-15), branch `lane/v9-text` from 22fedfe6 (main 35bc9eb1 + lane/v9-bp16). CPUs 12-15,28-31 (builds 12-14,28-30, measurements on CPU 15, 31 idle), scratch `/mnt/ssd/carc-lanes/v9-text`
(deleted at hand-back). LRM default (four-state), harness command lines (`RTLMETER_COMPAT=0`, BlackParrot with `--comb-nba-blocking`), `cmark +init_mem=prog.mem +iterations=1`.
Cycles are `cycles:u`; "interleaved" = the variants alternate inside every repetition. Simulated cycles of the cmark run (`_rtlmeter_cycles.txt`): 1x1 460 535, 2x2 548 109, 4x4 873 831.
**BlackParrot harness builds: 1x1 as often as needed (8), 2x2 two of four allowed (base, rule), 4x4 one of one (rule).**

## 1. Result

| | 1x1 cmark | 2x2 cmark | EL2 dhry (1000 it.) | Servant serv | 4x4 cmark |
|---|---|---|---|---|---|
| change | -2.4 % / -3.0 % min / median (9 interleaved), -2.0 % / -2.3 % (second set of 9) | +0.17 % min, -1.0 % median (5 interleaved): neutral | -0.08 % / -0.23 % (11 interleaved): neutral | generated source identical (below 4 MB of source, rule off) | 5.71x Verilator's cycles (section 6) |
| instructions | 66.170 G -> 66.146 G | 303.498 G -> 303.496 G | 26.318 G both | | 1.925 T (1.77x Verilator) |
| L2 code misses (`l2_cache_req_stat.ic_fill_miss`) | 1.59 G -> 1.40 G (**-12 %**, 3 of 3 pairs) | 124.5 -> 124.0 per 1 000 instructions (no change) | | | 134.7 per 1 000 (whole run) |

Rule (default on, `CARC_NO_COLD_STARTUP=1` off, in `coldsec.rs`): the run-once functions of a big design (`static_settle`, `setchunk_<n>`, `setcchunk_<n>`, `setloop<n>`, `setsnap<n>`, `winit_<n>`,
`wi<i>_init_<j>`, `init<n>`, `start`) get the `.carc_cold` link section that v9-xfoot gave the slow sequences and four-state bodies. They never run after time 0. BlackParrot 1x1: hot `.text` 5.7 -> 4.9 MB,
`.carc_cold` 6.9 -> 7.8 MB; stdout md5 equal to the base and to Verilator in every row. Read the effect with the caveat of section 5: it is a placement effect, it is clear on 1x1 and absent on 2x2.

## 2. Attribution of the text (BlackParrot 1x1, 16.57 MB `size` text)

`size`'s "text" (what the earlier docs call `.text`) is not code only. BlackParrot 1x1 base: `.rodata` 2.36 MB (constant tables), `.eh_frame` + hdr 0.74 MB, `.rela.dyn` 0.77 MB, `.text` 5.74 MB (hot), `.carc_cold` 6.89 MB. The
executable code is **12.6 MB**, Verilator's whole `Vsim` is 1.74 MB.

Symbol bytes by class (`nm -S`; 12.00 MB of symbols, 0.78 MB of alignment padding between them: the 128-byte function alignment of designs of at most 64 MB of source):

| class | symbols | MB | section | what it is |
|---|---:|---:|---|---|
| `dc<N>_x` | 1 478 | 4.24 | cold | guarded slow sequences: each re-runs a whole cluster's units (the fast bodies inline again, the four-state ones by call) |
| `u<d>_<u>_s` | 9 437 | 1.35 | cold | four-state bodies, one per unit that has X |
| `shs<N>` | 894 | 0.77 | cold | the shared four-state bodies (sshare, 10 331 units) |
| `dw<N>` | 26 | 1.29 | hot | dirty walk, 1 610 of the 1 620 clusters `dc<N>` inlined |
| `crun<N>` + `ccm` + `cra` | 14 + 14 + 107 | 0.82 + 0.13 + 0.16 | hot | clocked-arm runners |
| `dc<N>` not inlined, `u_f`, `u` | 131 + 31 + 13 | 0.18 + 0.21 + 0.06 | hot | |
| run-once code (`icochunk`/`icoloop`/`setchunk`/`setloop`/`static_settle`/`start`, `wi*_init_*`, `init<n>`, `D0::new`) | about 800 | 1.7 | hot | **before this lane all of it sat in hot `.text`: 30 % of it** (`static_eval`, 29 KB, is in this count and does run every cycle) |
| runtime + std | 2 450 | 0.83 | hot | |

Where one unit's body is emitted (census of the generated source, digits normalised): every one of the 19 978 units exists as `_f` (9.9 MB of source), as `_s` (9.7 MB), as the dual `u` wrapper (5.5 MB, `if xb bit { _s } else { _f }`),
as 35 262 plane-closed variants `_qn/_qx/_q/_qc` (6.0 MB), then **inlined (`#[inline(always)]`) once into its cluster's fast branch (`dw`) and once more into the cluster's slow sequence (`dc<N>_x`)**. So the fast body is compiled twice (hot `dw`
1.29 MB and cold `dc_x` 4.24 MB), the four-state body once (shared or not), plus the start-up copies (`ico*`/`set*` chunks call the same units: `static_settle` is a 29 KB function, `icochunk_*` 288 KB, `setchunk_*` 248 KB).
Wide-op expansion and panics: the 4097-bit register-file selects are loops in 49 shared bodies (`shs378..382`: 20 % of the dynamic instructions in 5 KB of code), no bounds-check or panic code is executed in a window (no `panic` symbol in the executed set).
Alignment padding: 0.78 MB at 1x1 (6.5 % of the symbol bytes, 128 B alignment, not fetched). At 2x2 the hot `.text` is 27.7 MB and the cold section 58.9 MB, aligned 16: **11.4 MB of the 27.7 MB hot text is run-once code**
(startup 6.7 MB, `D0::new` 3.1 MB, `wi*_init_*` 1.2 MB, `init<n>` 0.4 MB); 2x2 classes: `dc_x` 41.8 MB, `u_s` 14.0 MB (136 830 functions), `dw` 7.7 MB, `crun` 3.1 MB, `shs` 1.6 MB, `dc` 1.1 MB. Verilator: 5.41 MB.

## 3. What executes (1x1; `ss.c` single-step census, exact instruction addresses)

Footprint of the instructions executed in 1 simulated cycle (about 150 000 instructions of ours, 90 000 of Verilator's; windows of 50 k steps, unions of consecutive windows):

| window | ours exec / lines | Verilator exec / lines |
|---|---:|---:|
| 100 k instructions | 291 KB / 372 KB | 265 KB / 377 KB (saturated: one cycle) |
| 200 k | 432 / 544 | 266 / 378 |
| 400 k | 498 / 620 | 267 / 378 |
| 1.2 M (9 cycles) | 590 / 729 | 277 / 387 |

Verilator executes the same 378 KB every cycle. Ours is 544 KB in a cycle and keeps growing (729 KB over 9 cycles: the clusters, arms and X patterns that only some cycles run). **Per cycle that is 1.4x, not 9.5x.** By class
(KB executed / KB of lines, 500 k-instruction windows, 4 windows; % of dynamic instructions; % of the instruction fetches beyond L2 = samples of `perf record -e ic_cache_fill_sys:u -c 20000`, 85 k samples):

| class | exec KB | lines KB | dyn % | fills beyond L2 % | static KB |
|---|---:|---:|---:|---:|---:|
| `dw` (clusters inlined) | 235 | 269 | 37.4 | 38.2 | 1 258 |
| `crun` | 42 | 65 | 6.4 | 13.7 | 800 |
| `dc_x` | 43 | 62 | 6.4 | 7.9 | 4 140 |
| `dc` (not inlined) | 52 | 58 | 7.2 | 8.1 | 177 |
| `u_s` + `shs` (four-state) | 48 | 58 | 25.4 | about 12 | 2 100 |
| `u_f`, `cra`, `ccm`, `u` | 47 | 67 | 7.8 | 8.4 | 550 |
| `static_eval`, runtime, `xflip`, kernel | 23 | 31 | 8 | 6 | |
| **total** | **492** | **612** | | | **12 000** |

Of 12.0 MB of symbol bytes **0.5 MB (4 %) executes in a window**; the executed lines are 87 % hot bytes (line waste 20 %: `dc_x` 1.44 lines per byte, `dw` 1.14). Mix of the executed bytes (589 KB of instructions over 4 windows): `mov` 25 %, `movzbl` 8.6 %,
`and`/`or` 14 %, `movabs` 6.4 % (10-byte mask constants), `jne`/`je` 6 % (6-byte rel32), stack-relative (spill/reload) 8.3 %: ordinary scalar code with no outlier.

Duplicates among the executed bytes: none worth a rule. A `CARC_NO_DC_INLINE=1` build (clusters as symbols) over 6 windows of 400 k steps: a cluster that runs its slow sequence in a window executes in `dcN` only its
prologue/guard/epilogue (10-41 KB for 37-98 clusters, against 36-119 KB of `dc_x`); the fast body is not executed in that window. The two compiled copies of a unit body do not both live in one window.

Why 22.9 fills per 1 000 instructions beyond L2 at 1x1 against Verilator's 0.25: the 1x1 footprint of ours (0.55-0.73 MB of code lines per cycle, plus the data lines the same cycle touches: 1.26 G L2 data requests per run, 14 % missing)
cycles through a 1 MB L2 and the replacement thrashes; Verilator's 0.38 MB does not. Code misses are 8 of 9 L2 misses (1.49 G code against 0.18 G data). Bytes fetched beyond L2 per simulated cycle: **1x1 221 KB -> 194 KB** (1.59 G ->
1.40 G lines over 460 535 cycles; Verilator 1.4 KB), 2x2 4.4 MB (124.5 per 1 000 instructions, 303.5 G instructions, 548 109 cycles; unchanged by the rule), 4x4 19.4 MB (v9-bp16).

## 4. The cause of the 9.5x, in one paragraph

Most of the text is not executed and costs nothing per cycle: 6.9 MB of `.carc_cold`, 1.7 MB of run-once code and the 3 MB of every-unit-twice copies are never fetched. What is fetched is the per-cycle footprint, 1.4x Verilator's at 1x1, and it is
the work of the design: 58 % of it is cluster bodies (28 B of fused unit bodies per step, 172 B of fixed cluster protocol, see v9-dwshape), 18 % the persistent-X slow path (`dc_x` + `u_s` + `shs`: the register file and one-hot wires that
hold X), 13 % the clocked arms. The excess over Verilator's 378 KB is about the size of the four-state paths. Nothing in it is a duplicate, an alignment gap or a bounds check; the cut has to come from doing less work per cycle
(instructions are 1.63x Verilator's), not from emitting less text. At 4x4 the per-cycle footprint is replicated per tile (16 x 0.5 MB, fetched twice per cycle: posedge and negedge evaluation) against an L3 that does not hold it.

## 5. Experiments

| | variant | 1x1 cycles min / median | instructions | verdict |
|---|---|---|---:|---|
| base | 22fedfe6 | 38.572 / 39.161 G (set 1), 39.017 / 39.501 G (set 2) | 66.170 G | |
| **e1** | run-once functions in `.carc_cold` (the rule) | 37.665 / 38.005 G (**-2.35 % / -2.95 %**), 38.255 / 38.588 G (**-1.96 % / -2.31 %**) | 66.146 G | landed |
| e2 | e1 + `icochunk/icoloop/icosnap` (`ico` chunks) + `D0::new` | 39.418 / 39.987 G (+1.0 % / +1.2 % against the base, +3.0 % against e1) | 66.241 G (+0.1 %) | **negative**: the `ico*` chunks run in some cycles (+75 M instructions) and the layout moves back; not committed |

e1 -> e2 moves 3 % in the wrong direction for a change that only removes more never-run bytes from the hot section, which is the size of the layout noise (v9-dwshape: +-2 % for layout alone). So e1 is read as a placement effect that
the counters support on 1x1 (L2 code misses -12 % in 3 of 3 pairs, branch misses -1.5 %) and that does not carry to 2x2 (fills unchanged, cycles within noise). It is committed because it is free (no instruction changes, 0.9 MB less in the
hot section at 1x1, 11 MB at 2x2 and more at 4x4 when the same names apply) and measured not worse on EL2 and 2x2; it is not a 4x4 fix.

Not run (nothing in the data points at them): moving `ico*`/`D0::new` (e2, negative); the thunk-free sharing of v9-bp16 section 5 (its 1x1 cost was +22 % cycles and 2x2 +28-38 % for 13-16 % fewer L2 code misses: the call
and the table load per unit are the price, removing the 16-byte wrapper does not remove that); `opt-level=s` (v8-front, v9-xfoot, v9-xsplit: +16-43 % instructions); per-unit alignment (no stable attribute).

## 6. 4x4 (one build, one run each; the budget allows no 4x4 base build)

Rule build, `cmark +iterations=1`, whole run on CPU 15 (`perf stat`): **6.565 T cycles, 1.925 T instructions, IPC 0.293**, `l2_cache_req_stat.ic_fill_miss` 259.3 G, branch misses 44.4 G; Verilator in the same session: 1.150 T cycles, 1.089 T
instructions (IPC 0.95), 65.5 G fills, 26.1 G branch misses. **5.71x Verilator's cycles** at 1.77x its instructions (v9-bp16 reported 6.11x for the base; that is another day's single run, so the 6.6 % is not a measured effect of the rule).
stdout equal to Verilator's. **Bytes fetched beyond L2 per simulated cycle (873 831 cycles): 259.3 G x 64 B / 873 831 = 19.0 MB** against v9-bp16's 19.4 MB for the base window (-2 %) and Verilator's 4.8 MB (74.9 k lines): the rule does not
touch what the 4x4 stalls on. Binary: 378.66 MB `size` text, hot `.text` 82.0 MB, `.carc_cold` 200.4 MB (aligned 16: the 128-byte alignment is off above 64 MB of source); symbol bytes by class: `dc_x` 155.5 MB (41 000 functions, all cold),
`u_s` 19.4 MB (190 000), `dw` 27.7 MB, `crun` 9.5 MB, `dc` 4.8 MB, run-once code left in hot `.text` 16.8 MB (mostly the `ico*` chunks) + `D0::new` 11.0 MB (the part that e2 would move; it lost 3 % at 1x1).

## 7. Left open

* The 1.4x per-cycle footprint and the 1.63x instructions are the same quantity: the cut is fewer instructions per cycle, specifically the persistent-X slow path (`dc_x`, `u_s`, `shs`: 18 % of the executed bytes, 32 % of the dynamic
  instructions at 1x1, 41 % of the 4x4 binary as static text) and the 35 % of cluster runs that change nothing (v9-dwshape).
* The 4x4 per-cycle fetch is the per-tile footprint (about 0.5 MB, run on both clock edges) replicated 16 times against an L3 that cannot hold it; only one shared copy of the tile code with a per-tile state base
  (v9-bp16 section 5 (b)) cuts it by the tile count, and that is a state-layout change, not a text rule.
* Placement is worth up to 2-3 % on 1x1 in either direction (e1 / e2); any future text rule at 1x1 needs two interleaved sets and the L2 code-miss counter, not cycles alone.
