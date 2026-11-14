# v9-c906hot: C906 steady state 2.48x -> 1.70x Verilator's cycles (memcpy), 1.75x -> 1.33x (cmark)

Base 5e628f7a (integ/v90). XuanTie-C906:default (`NATIVE_ONLY=1 RTLMETER_COMPAT=0`, LRM default four-state), against Verilator 5.053 two-state (the RTLMeter `Vsim`). Cycles are `cycles:u`,
**min / median of 11-15 interleaved runs on CPU 5** (21 idle), Verilator in the same set; instructions are `instructions:u` (exact). Stdout md5 (without the `$finish` line, which prints the
model's relative source path) is equal in every row and equal to Verilator's. Builds: one harness build per design for the controls (C906 from v9-c906boot, EH2 asic here), then
`tools/bench/v9hot/genv.sh` (the harness's native `--binary` command, same flags, own pool) for every variant. Scratch `/mnt/ssd/carc-lanes/v9-c906hot` (deleted at hand-back).
Tools (new, `tools/bench/v9hot/`): `ss.c` (ptrace single-step census of every executed instruction address, per window of one iteration), `fpx.py` (footprint by symbol class from it),
`copies.py` (copies up to digits among the *executed* functions), `gaps.py` (unexecuted gaps inside executed functions), `census.py` (source census), `genv.sh`/`gen.py`, `meas.py`.

## 1. The executed footprint per steady-state iteration (exact, not sampled)

LBR sampling (v9-c906c) sees a fraction of the ranges; this lane single-steps the model instead (`ss.c`: fork, `PTRACE_O_TRACECLONE`, let the boot run, then `PTRACE_SINGLESTEP` the simulation thread
for 4 windows of 46 M steps = one memcpy iteration each, 10 us per step, 8.5 minutes per window) and counts executions per instruction address. `fpx.py` adds the instruction lengths from
`objdump`, so bytes are exact; "lines" are 64-byte lines that hold at least one executed byte.

**Iterations are identical: 98 % of the executed code is executed in every iteration** (instruction addresses per window 201 810 / 198 562 / 204 548 / 198 908, union of the four 206 115, in all four 197 233).
Per iteration the model executes 45.9 M instructions over 200 k distinct addresses: every instruction runs 229 times per iteration, and the sweep over the whole footprint repeats every simulated clock
cycle (the dirty walk visits clusters in schedule order), a cyclic access pattern over code that is larger than the L2: LRU gets no hits from it.

| class (base) | exec KB / iteration | 64 B-line KB | functions | % of dyn. instr | text KB |
|---|---:|---:|---:|---:|---:|
| `dw<w>` (dirty walk; the `dc` clusters are `inline(always)` into it) | 326.8 | 399.4 | 31 | 30.0 | 2 792 |
| `cra<w>_<b>` (clocked arms) | 226.5 | 345.0 | 382 | 17.2 | 1 490 |
| `u<d>_<u>_s` (four-state bodies, not shared by v9-sshare) | 85.6 | 123.9 | 372 | 9.6 | 2 222 |
| `dc<N>_x` (unknown-value clusters, out of line) | 56.7 | 73.3 | 73 | 3.6 | 6 594 |
| `u<d>_<u>` | 50.3 | 56.1 | 52 | 5.4 | 162 |
| `dc<N>` (not inlined) | 37.8 | 46.5 | 54 | 3.4 | 621 |
| other (`xat`/`xaa`, runtime, `crun`, `ccm`, `static_eval`, `shs`, `u_f`) | ~110 | ~160 | ~800 | ~21 | |
| **total** | **882** | **1 193** | | | |

Of the executed bytes, 99 % are covered by 718 KB, 50 % of the dynamic instructions by 175 KB. Against the 1 MB L2 (which also holds the data of the sweep: L1d misses 17 per 1 000 instructions)
the footprint is 1.2x the cache. v9-c906c's 1.2 MB (LBR) is this number.

**Copies up to digits, among the executed functions** (`copies.py`: names from the trace, class = the function's source with every number replaced; `dc` measured on a build with
`CARC_NO_DC_INLINE=1` so that the clusters are symbols, one 1-window trace, same classes otherwise):

| class | executed functions | exec KB | distinct (all digits) | exec KB saved if each class kept one copy |
|---|---:|---:|---:|---:|
| `cra` | 382 | 226.5 | 239 | 95.7 (42 %) |
| `u_s` (unshared) | 372 | 85.6 | 55 | 71.7 (84 %) |
| `dc_x` | 73 | 56.7 | 40 | 19.9 (35 %) |
| `u` | 52 | 50.3 | 32 | 20.5 (41 %) |
| `dc` (666 clusters executed of 3 255, 306.6 KB) | 667 | 306.6 | 529 | 44.5 (15 %) |
| `_f` | 20 | 12.5 | 20 | 0 |
| `crun` | 16 | 12.3 | 12 | 0.2 |

All the executed functions are inside the hottest 2 000 (there are 1 500). The `dc` clusters are unique logic (only 15 % copies): the 327 KB of dirty walk is not shrinkable by sharing. What
is: 272 of the 372 executed `_s` bodies, which v9-sshare had left unshared, and the clocked arms.
Gaps (`gaps.py`, `dc` build): inside the executed `dc` functions 306 KB executed against 412 KB never executed, 316 KB of it as the tail after the last executed instruction (cold blocks at the
end), 80 KB as gaps between executed code (<256 B: 62 KB). Line waste is 1 193 KB of lines for 882 KB of bytes (1.35x); cra 1.52x.

## 2. What landed (default-on for designs of at least 64 MB of generated source: C906, EH2 asic; the size rule is v9-sshare's)

### 2.1 The queues `s.q<N>` of indexed non-blocking writes are places (commit 75457cf8)

272 of the 373 executed `_s` bodies were `u0_52x_s`-like (527 bytes): the body of `mem[i] <= v` with a possibly unknown index pushes onto a queue field of its own (`s.q1607.push((p as usize, ..))`),
and `place_name` knew `v n qv qx nv nx` only, so every unit's text differed by its queue name and no two bodies were one class (the 110 KB of text those 272 take is their binary size).
Rule: `q<digits>` is a place like the others (`(*sh_p9).push(..)`). `CARC_NO_SSHARE_Q=1` (generation time) turns it off.
Reducer `the_queues_of_indexed_writes_are_places_of_the_shared_four_state_bodies` (`tests/xspec.rs`, `tests/sv/xspec_sshare_q.sv`: four instances of a module writing an array element at a possibly
unknown index): native == interpreter with `CARC_XB_CHECK=1` with the rule on and off, the source holds `(*sh_p<N>).push(` on and none off (red when the rule is off), and the unsafe variant (every unit
passes the first unit's queue offset) differs from the interpreter.

### 2.2 The clocked arms `cra<w>_<b>` of instances of one module are one function `shc<K>` (commit 915fce24)

The same normaliser (v9-sshare's token pass), extended for arms (`ext`): the words of the arrays `s.xb[N] s.dm[N] s.cm[N] s.om[N] s.qp[N] s.cx[N]` and `xbw(&s.xb, N)` become `sh_t` entries, the unit called
(`u<d>_<u>[_s](s)`) an entry of the callee table `sh_c`, the labels `'ux<d>_<u>` are renamed by order, and `0..s.q5.len()` is no longer taken for a field access (the second dot of `..`). `shc<K>(s, k, &T, &K, &C)`
is `#[inline(never)]`, each arm keeps its name as an `#[inline(always)]` wrapper with its three `static` tables, so `crun` is unchanged. C906: 484 of the 908 arms are shared, in 67 functions (the other 424 are
singletons: census groups of copies unify, 39 of 40 sampled pairs have equal normalised text, the 40th is a different shape). `CARC_NO_SSHARE_ARMS=1` turns it off.
Reducer `the_clocked_arms_of_instances_of_one_module_are_one_function` (`tests/sv/xspec_sshare_arms.sv`: four instances on four clocks, so four arms; `CARC_CRUN_OUTLINE_BYTES=0`): native == interpreter
with `CARC_XB_CHECK=1` on and off, `shc` functions in the source on and none off, and the unsafe variant (first arm's tables for every arm) differs.

### 2.3 Result (C906 memcpy `+iterations=101`, cmark `+iterations=2`; min / median; instructions exact; ratio = cycles / Verilator in the same set)

| | memcpy cycles G min / med | memcpy instr G | memcpy cycles / Ver | cmark cycles G min / med | cmark instr G | cmark cycles / Ver |
|---|---|---:|---:|---|---:|---:|
| base (5e628f7a) | 6.928 / 7.063 | 6.139 | 2.48x | 54.11 / 55.51 | 59.19 | 1.754x |
| + queues are places | 5.301 / 5.440 (-23.5 % / -23.0 %) | 6.539 (+6.5 %) | 1.90x | 45.51 / 46.47 (-15.9 % / -16.3 %) | 61.46 (+3.8 %) | 1.475x |
| **+ clocked arms shared (landed)** | **4.756 / 4.820 (-31.4 % / -31.8 %)** | 6.967 (+13.5 %) | **1.70x** | **41.09 / 41.89 (-24.1 % / -24.5 %)** | 64.24 (+8.5 %) | **1.332x** |
| Verilator (same sets) | 2.794 / 2.881 | 6.210 | 1 | 30.85 / 31.64 | 66.26 | 1 |

Footprint per iteration (single-step, exact): base 882 KB executed / 1 193 KB of lines; queues 822 / 1 097; queues + arms 765 / 985 (`cra` 226 -> 112 KB executed + the `shc` bodies in "other"; `_s` 86 -> 22 KB).
Top-down (memcpy `+iterations=41`, v9-cyc `td.py`, per 1 000 instructions, base -> queues -> Verilator): L1i fills from beyond L2 71.3 -> 49.2 -> 1.0; branch mispredicts 9.2 -> 5.8 -> 2.2; `bp_de_redirect` 13.9 -> 6.2 -> 1.7;
front-end-bound slots 73.0 -> 66.0 -> 41.9 %; IPC 1.04 -> 1.34 -> 2.16.
The cycle gain is far larger than the 8 % of lines taken by the first rule (-23 % cycles): the sweep is cyclic, so what matters is how far the footprint (plus the data) is over the L2, not its size.
Instructions go up (+13.5 % on memcpy, +8.5 % on cmark) for the table loads and the call; the cycles go down 31 % and 24 %.

### 2.4 Other designs (the rules apply from 64 MB of generated source)

| design | generated source | effect |
|---|---|---|
| EH2 asic dhry `+iterations=300` (v9-cyc testbench copy) | 98 MB | 14.146 / 14.604 G cycles (base) -> 13.737 / 13.998 (queues) -> **13.711 / 13.896** (arms): **-3.1 % / -4.9 %**; instructions 22.509 -> 22.545 G (+0.2 %); stdout md5 equal to base and Verilator (17.30 / 19.11 G, ratio 0.82x -> 0.79x min, 0.76x -> 0.73x median) |
| E902 cmark, EL2 dhry | 31 MB, 47 MB | below the size rule: the generated crates are byte-identical to the base (`diff -r` of the two workspaces differs only in the `carcilator-rt` path of the `Cargo.toml`s), so no code changes; not slower by construction |

## 3. Negative / small experiments (C906 memcpy, 11 interleaved, on the queues build unless said)

| variant | cycles min / med | verdict |
|---|---|---|
| `CARC_SSHARE_S_MIN=200` (share `_s` bodies of 200 bytes or more, default 400) | 5.340 / 5.382 G vs 5.333 / 5.466 | no gain (+0.0 %), +0.3 % instructions: not adopted |
| `CARC_XARM_BIT_BUDGET=500000` (X-free arm copies: 680 of 884 arms dropped, default 483) | 5.372 / 5.452 vs 5.310 / 5.450 | no gain: not adopted |
| `CARC_XARM_BIT_BUDGET=1` (all copies dropped) | 5.259 / 5.318 vs 5.310 / 5.450 (-1.0 % / -2.4 %) | small; instructions +0.2 %; not changed (below the noise of the other rules; v9-c906c's rule stays) |
| `dc<N>_x` sharing | not built | needs the one-line `dc<N>_x(..) -> u64 { body }` head of the generator split from its body; 20 KB of 765 (2 %) is the most it takes |
| (queues + arms build) `CARC_XARM_BIT_BUDGET=1`, all X-free arm copies dropped | 4.696 / 4.746 vs 4.777 / 4.790 G (-1.7 % / -0.9 %) | small again (+0.2 % instructions): not adopted |
| dirty-walk bit-scan dispatch | not built | would change the order in which a word's clusters run after a cluster re-dirties a lower bit: not a pure size change |

## 4. What is left (C906 memcpy 1.70x Verilator, cmark 1.33x)

* 765 KB executed / 985 KB of lines per iteration against Verilator's footprint of about a tenth (L1i fills from beyond L2 1.0 per 1 000 instructions against 49).
* `dw` with its inlined `dc` clusters is 327 KB (43 %) and unique (15 % copies): only a smaller code shape (fewer bytes per cluster) shrinks it; 460 bytes of executed code per cluster at the median.
* 424 of the 908 arms and 40 of the executed `_s` bodies are singletons.
* The remaining front-end stall is capacity: 66 % of the slots at the first rule, still 6x Verilator's mispredicts and 4x its decoder redirects.

## 5. Gates

fmt clean; clippy `-D warnings` clean (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets, release); `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --no-fail-fast`: 802 passed, 0 failed (the three failures v9-c906c listed pass here); the sshare unit tests and the three reducers (`the_queues_of_indexed_writes_are_places_of_the_shared_four_state_bodies`, `the_clocked_arms_of_instances_of_one_module_are_one_function`, `the_four_state_bodies_of_instances_of_one_module_are_one_function`) are in that run. No regress was run (SPEED OVERRIDE).
