# v9-xcen: why so much of Vortex mini runs the four-state slow path, and how much of that X the LRM requires

Lane v9-xcen (2026-11-15), branch `lane/v9-xcen` from main b1f32fb3. CPUs 8-11,24-27, measurements on CPU 11 (27 idle), **min / median of interleaved runs** (`+iterations=1`, 5-9 runs per set), instructions exact. LRM default (four-state). Vortex mini = RTLMeter harness flow built with `tools/bench/v9hot/gen.py` (the harness `--binary` command), base = b1f32fb3 compiler, new = this lane's. Harness builds used: 3 (census, attribution, attribution after the instrument fix); every other build is a `gen.py` rebuild.

## 1. Census (Vortex mini saxpy, base compiler, `CARC_XCENSUS=1 CARC_XUNIT=1`, `CARC_XSPEC_STATS=2`)

* 3 863 175 evaluations; **10 335 variables are X in some evaluation**, mean X population 4 240 variables, **no evaluation is X-free**; 4 035 variables are X in at least 95 % of the evaluations; 639 turn on/off more than twice.
* Dual units (fast body + four-state body behind one entry): **319.9 M of 494 M unit runs (65 %) take the four-state body** (fast 174.0 M). 17 % of those slow runs run with no input changed since the unit's previous run (`slow_same` 55.6 M); none of them is a run in which only an unknown plane changed (`slow_unk_only` 0).
* **Stale flags (class c, a bitmap bit set while the plane is zero): none.** `CARC_XC_FROM=3000000` ORs the unknown planes of every X-present variable over the steady state: all 4 247 variables with a set bit have a non-zero plane (0 with a zero mask).
* A census trap: variables the schedule forwards (`assign valid_d = valid_q_prev`, copy targets) are never stored, keep their time-0 X, and show as "persistent X" in `XCVAR` (`mem_rsp[1].valid_d`, 4 035 persistent in all); no unit tests them (readers read the forwarding source), so they cost nothing and are not counted below. The attribution below counts the tests a unit actually makes.
* Instrument bug fixed (commit 659bb6d9): `CARC_XSPEC_STATS=2` (`xs_run`) keyed variables by the address of the tested temporary, which for a split variable is a stack slot shared by many variables (the attribution of the earlier lanes named the wrong variables). It is keyed by name now.

## 2. Slow-path executions by variable (top 20, base) and the class

"Slow runs" = unit runs whose entry test named the variable as set (shared evenly when several were), `XSRUN` of `CARC_XSPEC_STATS=2`; the last column is the same count with this lane's change.

| variable (under `dut.clusters[0].cluster.sockets[0].socket.`) | bits | slow runs (base) | with change | class | RTL line, LRM clause |
|---|---:|---:|---:|---|---|
| `cores[0].core.issue.issue_slices[0].issue_slice.operands.genblk6[0..3].gpr_ram.ram` (4 arrays, 16.0 / 16.0 / 15.9 / 15.9 M) | 64 x 4 x 32 | 63.9 M | 0 | **c** (over-wide guard) fixed | VX_dp_ram.sv:190 (`ram_n`), :222 (`rdata_w = ram[raddr]`), VX_operands.sv:286: words never written are X (LRM 6.8, a `reg` array is X until written, genuine), but the guard tested the array's one X-present bit, so every read, of a written word too, took the four-state body (LRM 7.4.6: an element select reads the element) |
| `dcache.caches[0].cache_wrap.genblk3.cache.banks[0..3].bank.cache_data.line_wdata` (12.8 / 12.6 / 12.6 / 12.2 M) | 512 x 4 | 50.3 M | 66.8 M | **a** | VX_cache_data.sv:129 `(fill ? fill_data : write_data)`: the selected arm is X when the line data / store data is X (fills of unwritten lines, `wren` lanes of store data X); the unselected-arm form of this (b) was tried, section 4 |
| `icache...banks[0].bank.cache_mshr.addr_table` (7.9 M) and the four `dcache` mshr `addr_table` (5.3 / 4.8 / 4.7 / 4.4 M) | 16 x 26 | 27.2 M | 25.2 M | **a** (+ a pessimism, see below) | VX_cache_mshr.sv:119 `reg [..] addr_table [MSHR_SIZE-1:0]`: unallocated entries are X; :139 `addr_matches[i] = valid_table[i] && (addr_table[i] == lookup_addr)`: with `valid_table[i]` known 0 the LRM (11.4.9) value is 0, known; our unit tests `addr_table[i]` at its entry whatever the first operand is: **b (an `&&` with a dominating 0)**, not fixed (needs lazy tests of `&&`/`&` right operands, section 5) |
| `icache...mshr.write_table` (7.6 M), `dcache` mshr `write_table` x4 (3.6 / 2.8 / 2.0 / 1.8 M) | 16 | 17.8 M | 17.8 M | **a** | VX_cache_mshr.sv:124 `reg [MSHR_SIZE-1:0] write_table` never reset, :258 `assign lookup_rw = write_table` copies the X (LRM 6.8) |
| `dcache...banks[0..3].bank.cache_data.data_store.dp_ram.ram` (5.8 / 5.7 / 5.7 / 5.5 M) | 64 x 512 | 22.7 M | 0.8 M | **c** fixed | same as the register files: reads of written lines took the four-state body for the array's unwritten lines |
| `cores[0].core.issue.issue_slices[0].per_issue_decode_if.data` (5.5 M), `cores[0].core.decode_if.data` (4.9 M), `issue_slice.operands_if.data` (3.9 M), `execute.lsu_unit.per_block_execute_if[0].data` (3.7 M), `execute.sfu_unit.csr_execute_if.data` (2.6 M) | 64-100 | 20.6 M | 20.6 M | **a** | the decoded-instruction payload: decode of an invalid / unwritten instruction word (unreset pipeline registers, LRM 6.8; by name and pattern); the X sits in bits 25..61 of `decode_if.data` while no instruction is valid (X 75 % of the evaluations, 67 k turns) |
| `scoreboard...staging_if[0..3].data`, `pipe_buffer.genblk1.data`, `ibuffer_if[0].data` (1.1-1.8 M each) | 40-100 | 14 M | 14 M | **a** | `VX_pipe_buffer` data registers with no reset |
| the divsqrt control `Qcnt_three_*`, `fpnew` operand pipes (the FPU opgroups saxpy never fills) | | 18 M | 18 M | **a** | `fpnew` registers: unreset flops (LRM 6.8) |

Result of the census: of the 320 M slow unit runs, **86.6 M (27 %) were class c** (the array-grain guard: 63.9 M register files + 22.7 M cache data RAMs) and are gone (slow runs 319.9 M -> 237.8 M, fast 174.0 M -> 187.0 M). The other rows of the top 20 (class a, about 148 M, 46 %) are X the LRM requires: unreset registers and RAM words and the X payload of invalid pipeline stages; the remaining ~85 M (27 %) is a long tail of small rows not classified one by one. The one class b candidate in the top 20 is the MSHR `&&` (about 25 M, 8 %, not fixed). `ram_n = wren ? wdata : ram[waddr]` (VX_dp_ram.sv:190) is X exactly when the selected word is X, so it is a, not b (negative experiment 1). The RTL lines of the payload rows (decode / scoreboard / pipe buffers) were identified by name and by the X pattern (X while no instruction is valid), not read to the register that is never written; the VX_cache_mshr / VX_dp_ram / VX_cache_data / VX_fpu_fpnew lines were read.

## 3. The change (class c)

A combinational unit that reads a four-state array at a run-time index (`gpr_ram.ram[raddr]`, `ram[waddr]`) now tests the element it selects in its fast body, not the array's X-present bit at its entry: `fast.rs` (read of `Root::Arr` with `Off::Dyn`, in a body that can leave for the four-state body, `unit_redo_why`) emits

```
if <array bit> != 0 && !matches!(<index>, Some(p) if p >= 0 && p < len && <element's unknown limbs are zero>) { u<d>_<u>_s(s); return; }
```

and records the read as `XSpan::Dyn`, which `stat.rs dual_unit` leaves out of the entry test (an array read only at constant positions keeps its element tests; reads at both keep both). The unit then takes the four-state body only when the selected element has an unknown bit, the index is unknown or outside the array (LRM 7.4.6: X). Clusters use the same unit tests, so the cluster guards lose the array bit as well and the fused fast bodies carry the bail (existing `bail` machinery: `{name}_s(s); return;`).
Soundness: the test reads the planes of the element, never the bitmap, so it cannot say "known" for an X element; the array's bit being stale-set only costs a test.
Switches: `CARC_NO_XARR_ELEM=1` (off), `CARC_XARR_ELEM_MAX=<units>` (default 19 500, below).
Reducer: `xspec.rs::readers_of_a_dynamic_array_element_test_the_element_not_the_array` (`tests/sv/xspec_array_elem.sv`: a 16-word 32-bit and a 16-word 96-bit memory, words 8..15 never written, word 5 with unknown bits, reads at a 4-bit index, a 5-bit index that runs outside the array and a sum of two reads; native equals the interpreter with `CARC_XB_CHECK=1`; the structural check, element tests in the fast bodies, fails with `CARC_NO_XARR_ELEM=1`).

### The size window

BlackParrot 1x1 got **slower** with the rule on (cmark, 5-9 interleaved runs: min +2.2 % / +2.6 % / +1.6 %, med +2.0 % / +2.5 % / +1.7 %; instructions -0.8 %; branch misses 0.315 G -> 0.337 G (+7 %), L1i misses -24 %): its 1 177 readers of 64-word RAMs (1 177 of the 2 982 units that got an element test) see known and X elements alternately, so the branch that used to be always "slow" (predictable) now follows the data. Vortex's reads are mostly known words (register files, cache lines in use). A static measure of the hit rate does not exist, so, like v9-xslow's size window, the rule applies to designs of at most `CARC_XARR_ELEM_MAX` units (the last schedule of the design: Vortex mini 17 061, EL2 18 276, BlackParrot 1x1 21 736; default 19 500, in the gap). It is a proxy measured on those three designs. With the limit BlackParrot's generator output is byte-identical to the base's (md5 of `main.rs`), so its numbers are the base's by construction.

## 4. Experiments

| experiment | result |
|---|---|
| element test of array reads (this change) | Vortex -13 % cycles; BlackParrot +2 % without the window (kept with the window) |
| **negative 1: `?:` arms that are plain reads tested at the select for the arm it picks** (`XSpan::Lazy`, `CARC_NO_XMUX_LAZY`; reducer green, reverted `c4a0bcf6`) | saxpy instructions 123.21 G -> 123.57 G (+0.3 %), cycles 69.10 -> 70.58 G (+2.1 %): the 64 `line_wdata` readers (`ram_n = wren ? wdata : ram[waddr]`) pick the RAM arm when `wren` is 0 and the word it holds is X as often (unwritten lines; inferred from the unchanged instruction count, not measured per arm), so the unselected arm's X was not what sent them slow |

## 5. Measurements (min / median cycles:u, interleaved, CPU 11; instructions exact; stdout md5 equal to base in every row)

| workload | base cycles | new cycles | change | base instr | new instr | change | Verilator cycles (ratio base -> new) |
|---|---:|---:|---:|---:|---:|---:|---|
| Vortex mini saxpy (5 runs) | 78.83 / 79.12 G | **68.65 / 69.14 G** | **-12.9 % / -12.6 %** | 139.957 G | 123.211 G | -12.0 % | 26.58 G: 2.97x -> **2.58x** (instr 1.835x -> 1.616x) |
| Vortex mini saxpy (second set) | 78.06 / 78.66 G | 69.10 / 69.85 G | -11.5 % / -11.2 % | | | | |
| Vortex mini sgemm (6 runs) | 88.72 / 88.99 G | **82.89 / 82.98 G** | **-6.6 % / -6.8 %** | 139.962 G | 127.335 G | -9.0 % | 29.6 G: 3.04x -> 2.80x |
| Vortex mini hello (7 runs) | 1.373 / 1.388 G | **1.234 / 1.238 G** | **-10.1 % / -10.8 %** | 2.704 G | 2.457 G | -9.1 % | 0.840 G: 1.63x -> 1.47x |
| EL2 dhry 300 (7 runs, `work2` TRST-fixed testbench) | 3.4502 / 3.4647 G | 3.4488 / 3.4623 G | -0.04 % / -0.07 % | 8.8996 G | 8.8961 G | -0.04 % | 3.679 G: 0.938x -> 0.937x |
| BlackParrot 1x1 cmark 1 | 39.64 / 39.82 G | = base (generator output byte-identical with the window) | 0 | 65.779 G | = | 0 | 14.09 G: 2.83x |

stdout: md5 `d5ae9e0a` (saxpy), `fbe15e57` (sgemm), `baef82bd` (hello), `fcc54e85` (EL2), `e5febd77` (BlackParrot) are the same for base and new. (One sgemm set showed two md5s and a lower instruction count for `new`: a leftover process of a killed measurement chain ran in the same run directory at the same time; 12 clean runs, 6 of them under `perf stat`, are all equal to the base's md5 and the instruction count of `new` is 127.335 G in every one. Run directories are shared state: one measurement at a time.)

Vortex stays at 2.58x Verilator's cycles / 1.62x its instructions: the rest is class a, X that the LRM requires (unreset FPU, cache and pipe state), plus the front-end bound of v9-vxx.

## 6. What is left (not done)

* `&&` / `&` / `||` right operands that a known dominating left operand masks (VX_cache_mshr.sv:139, ~25 M slow runs, 8 % of the base's): needs the same lazy-test machinery as the `?:` attempt, for `Op::LogAnd`-like ops and for constant array elements; the `?:` version measured negative here, and the MSHR case is half the share of the array case.
* A runtime measure of the hit rate would replace the unit-count window (BlackParrot's 64-word RAM readers would then be switched per array); the generator has none and a profile build is not part of any flow.
* Class a (51 % of the slow runs): `logic` registers and RAM words nothing writes. They are X by IEEE 1800-2023 6.8 / 7.4.6 and stay. Verilator's two-state model has 0 there, which is why its instruction count is 0.69x ours two-state.

## 7. Tests and gates

`readers_of_a_dynamic_array_element_test_the_element_not_the_array` (new). `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native -p carcilator-rt` once: the lib and integration suites pass, `xspec` 221 of 222 with one red, `a_rescan_that_clears_without_looking_fails_the_wide_ram_reducer` (its `blind` rescan runs from the four-state bodies the array's bit sends readers to, which the element tests bypass; the test now runs with `CARC_NO_XARR_ELEM=1`, green on its own; xspec not rerun whole); `carcilator-rt` suite green; fmt; clippy `-D warnings` on both crates green. No regressions run (lane rules).
