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


---

# Round 2 (2026-11-16, base fa330212)

## Vortex mini at fa330212 is 2.55x Verilator's cycles: stdout is X-assertion text only; the wide plane compare goes inline (-1 %); the rest is front-end footprint

Lane v9-vtx (2026-11-16), branch `lane/v9-vtx` from fa330212 (the 2026-11-14 branch of the same name was already merged, so the branch was reset to the new base). CPUs 0-3,16-19, measurements on CPU 3 (19 idle), min / median of interleaved runs, Verilator 5.053 (RTLMeter `Vsim`) in every set, LRM default (four-state). Vortex mini `+verilator+quiet +iterations=1`. Scratch `/mnt/ssd/carc-lanes/v9-vtx`.

### 1. "stdout differs from Verilator" is assertion text, not a value difference

`hello` (ours 658 lines, Verilator 24): after `grep -v '%Error'` the two outputs are identical except the `$finish` source path (`../../../../../../../bulk/.../tb.sv:134` against `verilogSourceFiles/tb.sv:134`, a harness path difference). The 634 `%Error` lines are all `VX_*.sv` `RUNTIME_ASSERT`s (`VX_fifo_queue.sv:94/95`, `VX_dp_ram.sv:61/226`, `VX_cache_mshr.sv:220/223/226`, `VX_cache_bank.sv:397`, `VX_pending_size.sv:82`, `VX_scoreboard.sv:265/270`, `VX_lsu_slice.sv:190`, `VX_ipdom_stack.sv:53`) at times 5..65 (reset: X in registers and RAM that Verilator's two-state model reads as 0; an assertion on an X condition fails at the LRM default), plus one `VX_dp_ram.sv:226` "read after write hazard" at t=83565 (`rdata_w == ram[raddr]` against a RAM line written in part: the compare of a partly-X line is X). Same class as v9-bench section 3 item 3 / v9-vtx (2026-11-14). The post-hook passes and the program output is Verilator's. No correctness bug; nothing to fix.

### 2. Where the cycles go (saxpy, base fa330212, CPU 3)

| | Verilator | base | base / Verilator |
|---|---:|---:|---:|
| cycles:u | 26.77 G | 68.01 G | **2.54x** |
| instructions:u | 76.25 G | 124.00 G | 1.63x |
| IPC | 2.85 | 1.82 | |
| branch misses | 42 M | 512 M | 12x |
| slots retiring / bad-spec / backend / frontend (`PipelineL1`) | 50.5 / 1.6 / 6.1 / 41.7 % | 30.5 / 5.4 / 8.3 / **55.7** % | |
| frontend latency (`cmask=6` slots) | 10.4 % | **37.9 %** | |
| L1 iTLB misses (`bp_l1_tlb_miss_l2_tlb_miss`) | | 0.1 M | text is on huge pages (v9-xfoot) |

Harness wall (3 iterations): saxpy 56.2 s against 21.8 s (2.58x), sgemm 62.8 s against 23.8 s (2.64x). The gap is 1.63x instructions times 1.57x IPC, and the IPC is the front end (latency 38 % of the slots, ex-bandwidth). `perf record -e cycles:u` (18 735 samples) is flat: top symbol 5.3 % (`shs103`, a shared variable-select body), `dw` dirty walks 21.9 %, shared bodies `shs*` ~25 %, `crun/ccm` 10.6 %, `dc_x` 10.5 %, libc 6.1 % (of which `bcmp` 3.7 %), event kernel 2.4 %, `static_eval` 2.3 %, `xflip` 1.8 %, BitVec/alloc 1.5 %. The census of v9-vtx2 (836 KB executed per window against a 1 MB L2 shared with the data) still describes it.

### 3. The libc compares: 133 M `bcmp` calls per saxpy iteration, 53 % from one helper

`LD_PRELOAD` shim counting return addresses (`bc.c`; 132.8 M calls, 99 % from `n_top`): `quad::ne_pl` (the change compare of a wide split variable's planes with its packed shadow: two `[u64]` slice compares = two `bcmp` of 64 bytes) **70.5 M**, `ccm0`/`cra*`/`crun*` `[u64; 5]`/`[u64; 9]` `!=` of locals (40, 72 bytes) ~50 M, `AssertState::eq` (96 bytes) 5.1 M.

* **Landed (`quad::ne_pl`)**: an XOR-OR fold over the limbs (`k` is a constant after inlining: unrolled, vectorised) up to 16 limbs, the old slice compare above; `ne_pl_bcmp` is the old form, selected at generation time by `CARC_NO_NE_PL_INLINE=1`. Saxpy cycles -1.1 % (see section 5), instructions -0.4 %. Test: `ne_pl_tests::ne_pl_matches_the_slice_compare_at_every_limb` (every limb count 1..=20, a bit flipped in each limb of each plane, both forms agree); xspec `wide_*` (32 reducers, native == interpreter with `CARC_XB_CHECK=1`) pass.
* **Negative (not landed)**: `-C llvm-args=-max-loads-per-memcmp=16` for the generated crates (x86's default of 2 loads leaves every constant compare of 40 bytes or more a libc call). It removes the other 62 M calls too (`bcmp` calls 132.8 M -> 131 k, 28 call sites left in the binary) and the cycles do not move (67.38 G against 67.68 G min, 5 runs; instructions -0.04 G): the 19 cycles a call costs are the first load of the cold `n`/`b` line, and the inline compare waits for the same line. The flag is not kept (it would grow the text of every design for no measured gain).
* The same holds for the library calls in general: instruction count and call count are not the cost here; the data and code lines are.

### 4. Not done, and why

* Dominant cost (front-end latency from a 12.3 MB text whose executed 0.84-1.0 MB cycles through a 1 MB L2): every cheap lever has a measured result in v9-front, v9-xfoot (huge text), v9-sshare/v9-vtx (shared bodies: 56 -> 49 MB rule), v9-vtx2 (slow sequences call `_s`), v9-dwshape (dw), v9-bp2s and v8-front (`target-cpu` -2 % instructions, refused as non-portable). What is left needs the next structural step named in v9-vtx2 section 6: the unknown-plane snapshots of the `dc_x` sequences as a table-driven loop, or sharing the plane-closed `_qn/_qx` bodies; and `sshare.rs` (v9-shs1) is another lane's file.
* The unconditional `qpack::<16>` snapshots at the top of the clocked arms (`cra2_38..42`: four 128-byte copies per arm per edge, 26 M arm runs per iteration) could be the value plane only on the X-free path (~1 % of the instructions); not tried (budget; three more emission sites).
* `AssertState::eq` is called 5 M times per iteration (96 bytes, derived `PartialEq`); a per-cycle compare of assertion control state is only a symptom of the assert-control poll, not measured as a cost of its own.

### 5. Numbers (7 interleaved runs, CPU 3; cycles:u min / median; stdout md5 equal to base)

| Vortex mini | Verilator | base fa330212 | new (`ne_pl` inline) | change | new / Verilator |
|---|---:|---:|---:|---:|---|
| saxpy cycles | 26.50 / 26.79 G | 68.23 / 69.78 G | 67.73 / 68.14 G | -0.7 % / -2.4 % | 2.56x / 2.54x (base 2.58x / 2.60x) |
| saxpy instructions | 76.25 G | 124.00 G | 123.55 G | -0.4 % | 1.62x |
| sgemm cycles | 29.23 / 29.37 G | 76.93 / 77.53 G | 76.32 / 77.11 G | -0.8 % / -0.5 % | 2.61x / 2.63x (base 2.63x / 2.64x) |
| sgemm instructions | 83.47 G | 126.50 G | 126.07 G | -0.3 % | 1.51x |

An earlier 5-run set measured -1.1 % / -1.6 % on saxpy; the honest figure is about -1 %, inside the run-to-run spread of the neighbouring lanes. Other designs: EL2 dhry 300 (16 `ne_pl` sites; 7 runs): instructions identical (8.693 G), cycles 3.028 / 3.074 G base against 3.028 / 3.058 G new, Verilator 3.733 / 3.815 G (0.81x), stdout md5 equal; E902 cmark: 0 `ne_pl` sites, generator output unchanged. One experiment landed (`ne_pl`), one negative (`max-loads-per-memcmp`); stopped there: nothing left that a generator-local change can reach without the structural `dc_x`/`dw` footprint work of section 4.


---

# Round 3 (2026-11-16, base 85e270ee): lane v9-vfoot, executed footprint of the arms and dc_x

Branch `lane/v9-vfoot` from 85e270ee. CPUs 0-3,16-19, measurements on CPU 3 (19 idle, other lanes on the neighbouring cores), `perf stat` cycles:u / instructions:u, min / median of interleaved runs, Verilator 5.053 (`Vsim`) in the Vortex sets, LRM default (four-state), harness commands of `tools/bench/v9hot/gen.py`. stdout md5 of base and new is equal in every set. Scratch `/mnt/ssd/carc-lanes/v9-vfoot` (deleted at hand-back).

## 1. Landed: the X-free branch of a clocked arm snapshots and compares the value plane of a wide output alone (`CARC_NO_WSNAP_X=1` off)

At the top of the arms that store wide split outputs (`cra2_38..42`: 512-bit blocking outputs read by comb steps) the generator emitted `let b<v> = qpack::<16>(qv, qx)` (128 bytes: both planes) for every such output, hoisted over BOTH branches of the arm by `hoist_wide_snaps` (it needs two copies of a snapshot per variable: the four-state and the X-free branch), and compared with `ne_pl` (128 bytes) after the unit. In the X-free branch (one test of the X-present bits of everything the unit reads and every variable it stores) the narrow outputs were already value-plane snapshots (`bq<v>`, v9-crun); the wide ones were not, because the narrow rule is `wrap_q` (<= 64 bits).
`wrap_w` (stat.rs, next to `wrap_q`): a non-array wide split output (> 64 bits) with a bit in the X-present bitmap that is in the `marks` of the unit's fast body (so in the guard: `xarm_fast` records them in `fast_marks`) has a zero unknown plane before and after the X-free branch, so its snapshot there is `let bq<v> = s.qv<v>;` (64 bytes for 512 bits) and its compare `track::ne_all(&s.qv<v>, &bq<v>)`. The four-state branch keeps its `qpack` + `ne_pl`; with the X-free branch no longer holding a copy, the hoist does not fire and the snapshot is taken inside the four-state branch only, i.e. not at all on the X-free path. Vortex mini: 433 value-plane compares, `qpack` snapshot sites 88 -> 89 (all in the four-state branches). Reducer `tests/sv/xarm_wide.sv` + `xspec::the_x_free_arm_of_a_wide_output_compares_the_value_plane_alone` (130- and 200-bit blocking outputs of clocked units read by comb steps through a static consumer, narrow inputs carrying X and Z at a different bit every cycle; native == interpreter with `CARC_XB_CHECK=1`, same output with the switch on and off, more value-plane compares in the source with the rule than without). The 20 `xspec` tests of the family (`the_x_free*`, `clocked_unit_arms*`, `wide_*`) pass. (Wide NBA targets and wide arithmetic units have no X-free arm: the reducer had to be built from narrow NBA inputs and bitwise/concat units to reach the rule.)

| min / median cycles:u (5 interleaved runs, instr = min) | Verilator | base 85e270ee | new | change | new / Verilator |
|---|---:|---:|---:|---:|---|
| Vortex saxpy cycles | 26.32 / 26.64 G | 62.60 / 63.26 G | **62.04 / 62.36 G** | **-0.9 % / -1.4 %** | 2.357x (base 2.379x) |
| Vortex saxpy instructions | 76.25 G | 108.80 G | 108.22 G | -0.5 % | 1.419x |
| Vortex sgemm cycles | 29.05 / 29.08 G | 72.31 / 73.88 G | 72.51 / 72.84 G | +0.3 % / -1.4 % | 2.496x (base 2.489x) |
| Vortex sgemm instructions | 83.47 G | 112.92 G | 112.61 G | -0.3 % | 1.349x |
| EL2 dhry 300 (7 runs; 6 sites change) | 3.710 / 3.739 G | 3.019 / 3.050 G | 3.010 / 3.039 G | -0.3 % / -0.4 % | 0.811x |
| BlackParrot 1x1 cmark (5 + 7 runs; 113 sites change) | 13.82 / 14.02 G | 31.66 / 31.83 G; 31.69 / 31.98 G | 32.14 / 32.54 G; 31.71 / 31.82 G | +1.5 % / +2.2 % (5 runs, loaded neighbours); **+0.06 % / -0.5 %** (7 runs) | 2.32x |
| E902 | | generator output byte-identical to base (md5 of every crate source equal) | | 0 | |

The first BlackParrot set was +1.5 %; the repeat of 7 interleaved runs is neutral (the instruction count is -0.08 % in both), so that set was neighbour load, not the change. The gain is the size one expects (-0.5 % instructions, about -1 % cycles on saxpy), not the "tens of percent" of the front-end gap.

## 2. dc_x: where the bytes and the cycles are, and why no change was landed

Vortex mini at 85e270ee (`perf record -e cycles:u`, 25 s of saxpy, classes by symbol): `dw` 23.9 %, `u*_s` 15.6 %, **`dc*_x` 12.5 % (159 executed functions of 1 186, 1.54 MB of text: no function above 0.4 %)**, `shs*` 11.4 %, `crun*` 9.1 %, `cra*_*` 8.6 %, `ccm` 2.7 %. Flat: the largest `cra` is 0.38 % and the largest `dc_x` 0.39 %.
* A `dc<N>_x` is `if cx != 0 { ... }` of the cluster entry (`dc`: `if xl(cx[k] != 0) { dc_x } else { the fused fast body }`), so it runs while an OUTPUT of the cluster holds an X. In it the units' `_f`, `_qn` and `_qx` bodies are all `#[inline(always)]` copies (`dc442_x`: 23 units, 6.7 KB, of which the entry snapshot `xld` x 23 and the exit `xne` x 23 are about 1 KB); the guard-false path runs the `_f` copies, which exist nowhere else (each `u*_f` has exactly one call site, the one in its `dc_x`), so out-of-lining them shares nothing and saves no executed bytes. The only machinery that is pure overhead on the X-free path is the zero-initialisation of the `ox<k>` locals (23 stores at entry: the exit compare reads them behind `xo1 | cx`), about 1 % of a `dc_x` call; not measurable, not attempted.
* The `crun`/`ccm` hot spot is the arm dispatch: `match b` over the set bits of the runnable word is a jump table (`tzcnt; mov; add; jmp rcx`), 26 M indirect jumps per saxpy iteration; the top samples of `crun0` are the `movsxd`/`add` after the table load, i.e. the indirect-jump latency and mispredict, not the arms' bodies. A direct-branch dispatch (the dw form) is the lever there; it needs the arm bodies to stay out of line and was not tried.
* The `[u64; 5]` / `[u64; 9]` compares are `track::ne_all` inline already (v8-bpperf2); 141 `bcmp` call sites remain in the binary and v9-vtx round 2 measured that removing them (`-max-loads-per-memcmp`) moves no cycles.

## 3. Not done

* No shared out-of-line helper for the `dc_x` snapshot/compare machinery: the machinery is 15 % of the bytes of a `dc_x` here (the inlined unit bodies are the rest), the shape differs per cluster (plane types u8..u64 and wide, region fields at fixed offsets), and a table-driven loop adds instructions on the path that runs; with a flat 159-function profile it cannot be measured against the 1 % noise of the neighbouring cores. v9-xplane measured the same for BlackParrot (instruction count of the slow bodies is not what limits them).
* Direct-branch arm dispatch instead of the `crun` jump table, and sharing the `_f` bodies between `dc` (fused) and `dc_x` (per unit): the next structural steps; both change more than the emitted snapshots and need a per-design code-size rule like `sshare`'s.
