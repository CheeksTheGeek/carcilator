# v9-vx4: Vortex mini slow path after pass C -- census, and why restoring the dominance tests does not pay

Lane v9-vx4 (2026-11-17), branch `lane/v9-vx4` from df6dd13f. CPUs 4-7,20-23, measured on CPU 7 (23 idle), interleaved, perf stat, min of 3.
Every Vortex build is the RTLMeter harness flow (`tools/bench/rtlmeter_carc.py Vortex:mini`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0 ONLY_TESTS=saxpy`,
`SELF_PROFILE_TRAIN=hello`) and **every build log says `self-profile: instrumented build ~84s, training 0.4s (5 profile file(s)), merge+profile build ~84s`**
(base, e1, e2). The census build is the same without self-profile (`SELF_PROFILE_TRAIN=none`, `CARC_XSPEC_STATS=3`).
Base (df6dd13f, trained) saxpy `+iterations=3`: **116.56 / 116.84 / 117.08 G cycles, 247.71 G instructions**, ic_fill_miss 1.9-2.3 G (the base moved from vx3's 119.1 G between days; compare only within this document).

## 1. Census (steady state: the second iteration of `+iterations=2` minus the whole of `+iterations=1`; scripts `tools/bench/v9/xcen_steady.py`, `xcen_known.py`, `xcen_clean.py`)

171.1 M slow unit runs per iteration (349 M unit runs in total, so 49 % of runs are slow) in **664 units** (of 16.5 k); 73.6 M (43 %) leave a fully known output.
By unit (a unit is `known` when at least 99 % of its slow runs leave no unknown bit in anything it writes): **41 % of the slow runs are in known-output units
(289 units), 49 % in always-unknown-output units, 10 % mixed.** Also: a unit that runs slow runs slow almost always -- the units whose entry test would pass
at least half the time (`fast / (fast + slow) >= 0.5`) are 36 units with 0.65 M slow runs against 9.6 M fast ones. There is no population of "usually clean" units
that a per-unit entry test could win back; the slow runs sit in units whose inputs are X almost permanently.

Top 20 variables by slow runs (attribution = the census' test name; `known~` = share of those runs in known-output units; `zero_obs`/`unk_obs` = entry observations with a
zero / non-zero unknown plane; `tb.dut.clusters[0].cluster.sockets[0].socket.` stripped):

| slow runs | known~ | zero_obs / unk_obs | variable | class |
|---:|---:|---|---|---|
| 7.62 M | 7.62 | 0 / 15.2 M | icache bank0 `cache_mshr.write_table` | unreset, written only on allocate: never fully known (see below) |
| 7.29 M | 7.29 | 4.5 / 14.6 M | icache bank0 `cache_mshr.addr_table` | unreset array, entries never allocated stay X |
| 5.54 M | 3.70 | 3.1 / 11.1 M | `issue_slices[0].per_issue_decode_if.data` | X data of idle valid/ready bus |
| 4.89 M | 1.34 | 2.4 / 9.8 M | `core.decode_if.data` | same |
| 4.72 / 4.69 / 3.97 / 3.51 M | all | 1.2-2.2 / 7-9.5 M | dcache banks 2 / 0 / 1 / 3 `cache_mshr.addr_table` | as icache |
| 3.94 M | 2.47 | 2.1 / 7.9 M | `issue_slice.operands_if.data` | X data bus |
| 3.72 M | all | 0 / 7.4 M | `lsu_unit.per_block_execute_if[0].data` | never fully known |
| 3.03 / 2.52 / 2.35 / 2.16 M | all | 0 / 4-6 M | dcache banks 0 / 2 / 3 / 1 `cache_mshr.write_table` | as icache |
| 2.56 M | all | 0 / 5.1 M | `sfu_unit.csr_execute_if.data` | never fully known |
| 2.06 M | 1.89 | 0.9 / 4.5 M | `dcache.mem_bus_cache_if.req_data` | X data bus |
| 1.85 / 1.70 M | 0.26 | 0.1 / 3.5 M | scoreboard `staging_buf ... pipe_buffer.data` | genuine X data |
| 1.61 M | 1.28 | 0 / 3.2 M | `lsu_unit.dispatch_unit.dispatch_data` | never fully known |
| 1.55 M | 1.39 | 0.5 / 3.1 M | `alu_unit.per_block_execute_if[0].data` | X data bus |

**What keeps the MSHR group slow.** The census prints `write_table` for the group of units `u0_300 .. u0_307` (icache bank 0), but the units' bodies read `valid_table[i]`, a
4-bit id and `next_table_x[i]` (one entry-test word of the bitmap, so the test name of the merged test is the first variable of the word). `next_table`
(`VX_cache_mshr.sv`: `reg [MSHR_SIZE-1:0] next_table`, no reset, `next_table <= next_table_n`, only the allocated entry is ever written known) is X for every
never-allocated entry for the whole run (`zero_obs = 0`, 1.78 M unknown observations of 1.78 M). The unit is `addr_matches[i] & ~next_table_x[i]`-shaped:
`valid_table[i]` (a reset register, always known, 0 for an unallocated entry) `&& X` = **dominated, output known**. `addr_table[i]` is the same story one level up:
`valid_table[i] && (addr_table[i] == lookup_addr)` with element `i` never written. These two (MSHR `addr_table`, `write_table`/`next_table`, 5 banks) are
about 25 % of all slow runs, all of them known-output. The bus `data` variables (issue / decode / operands / execute / csr) are partly X because the idle
slot's data register is never written known, and are read whole by units whose result is only used when `valid` is set: part dominated (known-output), part real X.
Written-ness: `write_table`, `next_table`, `per_block_execute_if.data`, `csr_execute_if.data`, `dispatch_data` are never observed fully known (`zero_obs = 0`);
no variable of the list is *never written at all* (every one is written by some process and reaches known values in some entries), so a "constant-X variable" fold (brief,
item 2) has no candidate: the X is per entry / per field, not per variable.

## 2. How this differs from v9-xfgate2 / v9-xdom / XFEXTRA (v9-fourstate-gap section 9: neutral before pass C)

Those levers change the *entry test* of a unit (field / element guards, lazy dominance in the fast body). Since v9-vtx2 (`xslow.rs`) the slow sequences `dc*_x` call the
four-state body `u*_s` directly, so a unit in a slow cluster never makes its entry test and those levers could not reach 289 known-output units: the wrapper that holds the
test is not called. v9-vx3 measured the opposite (`CARC_NO_XSLOW_S=1`, every wrapper back): -2.3 % instructions, +1.8 % cycles. This lane keeps the direct calls and puts the
wrapper back **only for named units** (`CARC_XSLOW_KEEP=<file of unit names>`, generation time, off by default; `CARC_XSLOW_LAZY=1` keeps the units that have a dominated read
under `CARC_XDOM=1`: that is 7 907 units, too many, so it was not measured), so that the dominated runs of the known-output units take the fast body, whose lazy tests
(`CARC_XDOM=1`, `XSpan::Lazy`: `0 && x`, `0 & x`, `1 || x` decided by the known operand, LRM 11.4.7 / 11.4.8) decide it. Exactness: the wrapper and the lazy fast bodies are the
existing, tested ones; only which slow-sequence calls use them changes. A kept unit that is not dominated simply pays the entry test and runs `_s` as before.

## 3. Experiments (trained, interleaved, min of 3 cycles; stdout of every Vortex run identical to the base's)

| build | cycles (3 runs) | min | instructions | ic_fill_miss | |
|---|---|---:|---:|---:|---|
| base | 116.56 / 116.84 / 117.08 (+118.36 / 117.57 in the later pairs) | 116.56 | 247.71 G | 1.9-2.3 G | |
| e1: `CARC_XDOM=1` + keep the 289 known-output units | 117.79 / 116.01 / 115.96 | **115.96 (-0.5 %)** | 243.22 G (**-1.8 %**) | 2.14 G | noise |
| e2: `CARC_XDOM=1` + keep the 75 busiest known-output units (58 % of their runs) | 116.78 / 117.10 / 116.70 | **116.70 (-0.1 %)** (vs base min of the same pairs 116.84) | 244.89 G (-1.1 %) | 2.2-2.3 G | noise |

Instructions fall by what the dominated runs cost (4.5 G for e1, about 64 per saved run), but
the front end does not give the cycles back: the no-op-from-frontend slots rise (341-350 G -> 350-358 G) with the inlined fast bodies in the slow sequences. This is the same trade
v9-vx3 found for the plain wrappers, now in the favourable direction for instruction count and still ~0 for cycles. Two experiments; both within noise, so **neutral/negative, not landed on by default**.

## 4. What the census says about the remaining gap

* The bound of "every known-output slow run takes the fast path" is 73.6 M runs x ~100 instructions = 7 G of the 106 G instructions of one iteration (7 %); the best exact
  implementation reaches 4.5 G (-1.8 % instructions) and zero cycles because Vortex is front-end bound (ic_fill_miss 2 G, 350 G no-op slots).
* The other 49 % of the slow runs are real X (unreset pipeline `data`, FPU): their four-state bodies are already ~120 instructions (`shs14` disassembled: 17 table loads, 9 pushes/pops,
  25 plane operations; dynamic `sel` / `set_slice` indices are one compare each), no waste to remove.
* `xflip` is 2.0 % of the instructions and is called from the fast dirty walks (`dw*`, `run_dirty_go`: 80 % of the samples), i.e. by fast bodies that write a known value into a variable whose bitmap
  bit is set: real known<->X flapping of the unreset `data` registers, each flip updating the `cx` group counters.
* The profile of `dw*` is 25.7 % of the instructions and `crun*` 13.7 %: fast code, outside this lane.

## 5. Not done / leads

* The lever needs a per-design list (the 289 units) that only a run knows; a default-on rule would need the self-profile training run to emit the per-unit clean/dominated counts and a second
  generation from them, and the training test (`hello`) is idle for exactly these units (the measured test is `saxpy`). No static rule tried separates the 289 from the 7 907 units with a dominated read.
* BlackParrot / EH1 / E902 pairs were not run: the switch is off by default and the generated text without it is the old text (the change is a set lookup in `slow_calls_to_four_state`).
* Tests: `xslow::tests::a_kept_unit_keeps_its_wrapper` (a kept unit keeps `u0_2(s);` while the other becomes `u0_1_s(s);`); the semantics of the wrapper and of the lazy bodies are covered by the existing `xspec`
  tests (run once at the end with `CARC_XB_CHECK=1`).
