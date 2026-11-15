# v9-vtx: Vortex mini is 3.4-3.8x Verilator's cycles at 1.3x its instructions: the code does not fit the L2

Lane v9-vtx (2026-11-14), branch `lane/v9-vtx` from 8aba2822 (main + v9-bpx). CPUs 4-7,20-23, measurements on CPU 5 (21 idle), **min / median of 11 interleaved runs** (7 for the variant sweep), Verilator 5.053 (RTLMeter's `Vsim`) in every set; instructions exact.
Workload: RTLMeter Vortex mini `+verilator+quiet +iterations=1` (3.4 s of Verilator on saxpy), LRM default (four-state). Builds: Vortex mini 1 harness build (`tools/bench/rtlmeter_carc.py`), then `tools/bench/v9hot/gen.py VX|EL2|E902` rebuilds (`VX` added). Scratch `/mnt/ssd/carc-lanes/v9-vtx` (deleted at hand-back).
Vortex stdout differs from Verilator's by construction (the reset-time X assertions of `VX_cache_bank.sv:397` etc. print at the LRM default, v9-vortex); base and new stdout md5 are equal.

## 1. Where the cycles go (saxpy, `perf stat`, base 8aba2822 vs Verilator)

| | Verilator | base | base / Verilator |
|---|---:|---:|---:|
| cycles:u | 26.60 G | 102.59 G | **3.86x** |
| instructions:u | 76.25 G | 97.01 G | 1.27x |
| IPC | 2.87 | 0.95 | |
| slots retiring / bad-spec / frontend / backend (`PipelineL1`) | 50.7 / 1.6 / 41.7 / 6.0 % | 16.3 / 4.5 / **75.6** / 3.4 % | |
| frontend latency / bandwidth | 10.2 / 31.5 % | **59.3** / 16.3 % | |
| L1i fills that miss the L2 (`l2_cache_req_stat.ic_fill_miss`) | 2.2 M | **6 312 M** | 2 900x |
| L1i misses served by the L2 (`ic_hit_in_l2`) | 6 444 M | 7 246 M | 1.1x |
| L1d misses served by the L2 (`dc_hit_in_l2`) | 87 M | 1 914 M | 22x |
| L1d load misses | 69 M | 2 072 M | 30x |
| branch misses | 44 M | 1 125 M | 26x |
| page faults | 295 | 2 971 | |
| text | 1.68 MB | 12.69 MB | |

The 2.8 cycles/instruction ratio is not data side (backend bound 3.4 %, `ex_no_retire.load_not_complete` 0.8 %) and not the heap: it is **the front end, 59 % latency slots, because the executed code is larger than the L2** (1 MB): 65 L1i fills per 1 000 instructions go beyond the L2 (Verilator 0.03), the same
picture as v9-c906hot and v9-bphot. L1d misses and mispredicts are 14-30x Verilator's but cost little each (L2 hits, overlapped; 1.1 G mispredicts = 4.5 % of the slots).

Instruction profile by class (`perf record -F 999 -e instructions:u`, 24 466 samples, `tools/bench/v9/cls2.py`): `dw` dirty walks 20.7 %, other 18.2 %, `_s` slow units 17.6 %, `dc_x` X dispatch 15.1 %, `crun` 11.7 %, static_eval 4.0 %, event kernel 3.6 %, `dc` 3.2 %,
libc/sys 2.1 %, `xl` X tests 1.2 %, `carcilator-rt` helpers (BitVec/mem) **1.1 %**, std/alloc **0.4 %**.
Text by class (`nm -S`): `_s` 16 875 functions 3.1 MB, `dc_x` 1 248 / 2.9 MB, other 3 303 / 1.8 MB, `dw` 21 / 0.9 MB, `cra` 390 / 0.45 MB, `dc` 256 / 0.18 MB, `_f` 41 / 0.17 MB.

## 2. Heap path census (generator output of the base, `CARC_GEN_ONLY=1`, 48.9 MB of source)

`BitVec::` 39 sites (`all_x` 17, `zero` 9, `placeholder` 4, `from_u64` 4, `from_planes` 3, `from_i64` 2), `ops::concat` **0**, `ops::extract` 3, `ops::fit` 193, `.to_bv()` 295, `from_bv` 19, `ops::addo` 51, `ops::init_bitvecs` 32, `vec![`/`Box<` 0.
The wide four-state values are stack planes: 1 736 `Qn<L<..>>` sites. So after v9-vortex (pass A), v9-otfast (`Qn` up to 2048 bits, word-shift selects) and v9-bpx the heap path is gone from the Vortex profile
(1.5 % of the samples incl. the allocator): **no static rule left there**; the variable-position select from a concatenation that v9-vortex found does not occur any more.

## 3. The change: the shared-body size rule covers Vortex (`sshare.rs`, `MIN_BYTES` 56 MiB -> 49 000 000 bytes)

v9-sshare turns the four-state unit bodies of instances of one module into one function (tables of field offsets, bits, literals, callees) when the generated source is at least `MIN_BYTES`, because the pass costs 5-15 % instructions
and only pays when the executed footprint exceeds the L2. The size stands for the footprint. Vortex mini generates **50.15 MB** of source (EL2 48.09, BlackParrot 62.9): above EL2, which loses 6.9 % cycles with the pass, and below the old 56 MiB (= 58.7 M bytes) limit.
With the pass on, 9 956 of 17 235 units go into 754 functions (11.45 -> 6.15 MB of source), the `_s` text 3.1 -> 0.8 MB + 0.7 MB shared, total text 12.69 -> 12.29 MB (the `dc_x` clusters and `dw` walks, 4 MB, are not copies of each other).
The new limit is the middle of the gap between the two measured designs (48.09 and 50.15 M bytes; the old comment's "48 and 63" is decimal MB, the constant was binary: 56 << 20 = 58.7 M). No other generator log in the scratch tree has a size between 49.0 and 58.7 M bytes
(sizes seen 46.6, 46.7, 46.9, 48.0, 48.09, 50.15), so Vortex is the only design the rule moves. Off switch `CARC_NO_SSHARE=1` (unchanged), `CARC_SSHARE_MIN=<bytes>`. Unit test `sshare::tests::the_size_rule_follows_the_measured_designs` gains the Vortex row
(red with the old constant); the structural reducers of the pass (`xspec_sshare*.sv`, `the_four_state_bodies_of_instances_of_one_module_are_one_function`: native == interpreter with `CARC_XB_CHECK=1`, off switch, unsafe variant `CARC_SSHARE_UNSAFE`) pass.
No check is skipped: the pass moves values through tables, it does not change them, and Vortex stdout md5 is equal to the base's in every run.

## 4. Numbers (min / median cycles:u of interleaved runs; instr = min)

| Vortex mini | Verilator | base 8aba2822 | **new (shared bodies)** | change | new / Verilator |
|---|---:|---:|---:|---:|---|
| saxpy cycles (11 runs) | 26.45 / 26.62 G | 99.75 / 100.21 G | **89.35 / 89.98 G** | -10.4 % / -10.2 % | **3.38x** (was 3.77x) |
| saxpy instructions | 76.25 G | 97.01 G | 135.36 G | +39.5 % | 1.78x (was 1.27x) |
| sgemm cycles (11 runs) | 28.83 / 29.16 G | 98.13 / 98.39 G | **92.19 / 92.72 G** | -6.1 % / -5.8 % | **3.20x** (was 3.40x) |
| sgemm instructions | 83.47 G | 106.06 G | 133.49 G | +25.9 % | 1.60x (was 1.27x) |

Variant sweep on saxpy (7 runs, cycles min): base 100.27 G, pass on 89.82, bodies of 1000+ bytes only (`CARC_SSHARE_S_MIN=1000`, 225 functions) 89.51 (instr 125.3 G), bodies of 200+ bytes (`S_MIN=200`, 1 089 functions) 88.80 (136.2 G):
within noise of each other, so the 400-byte default stays.

| other designs (11 runs, new binary) | stdout vs Verilator | new cycles min / med | Verilator cycles min / med | new / Verilator | new / Verilator instr |
|---|---|---|---|---|---|
| EL2 dhry 300 (`EL2_tb_top.sv`) | identical | 3.485 / 3.508 G | 3.628 / 3.679 G | 0.961 / 0.954 | 0.905 |
| E902 cmark 2 | identical | 10.652 / 10.741 G | 10.685 / 10.817 G | 0.997 / 0.993 | 0.944 |

EL2 (48.13 M bytes) and E902 (32.10 M) are under the limit: their generator output is the base's (no "shared four-state bodies" line in either log), so they are unchanged and not slower; they are already at or below Verilator.

## 5. What is not done

* Vortex mini stays at 3.2-3.4x Verilator's cycles. The pass shrinks the `_s` text only: 12.3 MB of text remain, of which `dc_x` (3.0 MB, 1 248 cluster functions of unit-call sequences with the X guards) and `dw` (0.9 MB) are the executed bulk. A rule that cuts the executed footprint of `dc_x`/`dw`
  (sharing needs identical call sequences; they differ in every callee) or the 59 % front-end latency by layout (v9-front's 128-byte alignment is already default) is the next lever; not tried here (budget).
* The size rule is a proxy for the executed footprint: the Vortex point sits 2 M bytes above EL2 and the measured gain is 10 %, but a design in 49-58.7 M bytes that fits the L2 would lose 5-7 %. None is known; an executed-footprint measure at generation time does not exist.
* Cycles were measured with other lanes running on the neighbouring cores (spread inside a set under 1.5 % here); instruction counts are exact.
