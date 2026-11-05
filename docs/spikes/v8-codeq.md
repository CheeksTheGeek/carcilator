# v8-codeq: generated-code quality against Verilator's C++ (VeeR-EH1 asic dhry)

Lane v8-codeq, 2026-11-05, base main 04f0257. All numbers: pinned single CPU, `perf stat -e instructions:u,cycles:u`, `+iterations=1500`
(461,507 simulated cycles) unless noted. Same machine, same run window for both sides.
Verilator reference = `/mnt/bulk/carc-bench/rtlmeter/work/VeeR-EH1/asic/compile-0/obj_dir`. It is built **`-Os`** (the RTLMeter `make` default),
not `-O2` as the lane brief said.

## 1. Where the gap is (exact counters)

| counter (EH1 asic, dhry 1500 it) | ours | Verilator | ours / Verilator |
|---|---:|---:|---:|
| instructions:u | 55.08 G | 39.07 G | 1.41 |
| cycles:u | 18.74 G | 11.48 G | 1.63 |
| IPC | 2.94 | 3.40 | |
| branches | 2.31 G | 1.73 G | 1.34 |
| branch-misses | 47.5 M | 5.8 M | 8.2 |
| L1d load misses | 79.4 M | 7.6 M | 10.5 |
| L1i load misses | 88.1 M | 56.6 M | 1.56 |
| ls_bad_status2.stli_other (store-to-load interlock) | 562 M | 73 M | 7.7 |
| instructions per simulated cycle | 119 k | 84.7 k | 1.41 |
| cluster-function runs per simulated cycle | 243 of 308 | all | |

Cycle gap 7.26 G = instructions (+16 G at Verilator's IPC: about 4.7 G) + branch misses (+42 M x ~18: about 0.75 G) + L1d misses
(+72 M x ~12: about 0.85 G) + L1i misses (about 0.4 G). Branch misses: half of them are in the clocked-unit dispatchers
`m*crun*` (`match b` over the set bits of `cm & fw`), 8% in `static_eval`.

Sampling note: `perf record -e instructions:u` is skid-biased (samples collect on instructions that retire after a long stall), so the
per-line and per-opcode shares below are time-like, not retired-instruction shares. Use them to locate, not to count.
The cycles profile and the instruction profile agree to within 1.5 points on every class, so the locations are sound.

## 2. Per-statement comparison

### 2.1 Whole program, by generated-source line class (cycles profile, debug line tables, `base.c.data`)

| class | share of cycles | what it is |
|---|---:|---|
| `track.rs:32` (inlined `track::diff`) | 27.0 % | cluster output change detection: 16-byte `pcmpeqb`/`pmovmskb` over the snapshot of the output block |
| cluster function bodies (`dcN`) other than the diff lines | 28.7 % incl. diff-line text | unit statements (and/or/shift/mux, state stores, bit inserts) |
| `static_eval` | 9.9 % | trigger sampling (449 `tN` edge detects x (>= 2 rounds)), group flags, `fw` words, dispatch |
| `uN_N` separately called units | 9.4 % | same statements, not fused into a cluster |
| `dwN`/`rmvN` | 5.7 % | clocked units of the register banks |
| `m*crunN` dispatchers | 2.3 % | `loop { m = cm & fw & (MAX << pos); trailing_zeros; match b }` |
| `selb`/`setb`/`w_put` helpers | 2.6 % | variable-index bit select / insert (fixed here, section 4) |
| std equality (`[u8] ==`) | 1.5 % | loop-array snapshot compare |

Verilator on the same program (instruction samples): `eval_triggers_vec__act` 31 %, `nba_comb__TOP__*` 28 %, `eval_body__nba` 20 %,
`nba_sequent__TOP__*` 15 %. Verilator has no per-cluster change detection at all: it evaluates every comb function every cycle
and pays only for the trigger vector (12 G instructions).

### 2.2 Classification of the extra work (EH1 asic)

| class | evidence | estimated size |
|---|---|---|
| snapshot / change-mark code (`rbN` snapshots, `track::diff`, the `rm -> group flag -> dm bit` mapping) | `track.rs:32` = 27 % of cycles; 112 M cluster runs, 47 % of them change nothing (52.7 M of 112.3 M with a change, `CARC_PROF_CL`); stli_other 562 M | the largest class (>= 30 % of cycles), see section 3 for why four alternatives did not shrink it |
| trigger sampling in `static_eval` | 449 edge samplers, about 8 x86 instructions each (load c, `cmpb tp`, 2 `set` spills, `test dfr`, conditional store) | ~10 % of cycles; Verilator pays 31 % for its equivalent, so this is not a loss |
| clocked-unit dispatch (`crun`) | 24 M branch misses (about 0.45 G cycles, 2.4 %) | 2-3 % |
| variable-index bit select/insert via `u128` helpers (`selb`/`setb`, per-bit loop, bounds checks) | 2.6 % of cycles in helpers + call lines | 2-3 %: fixed (section 4) |
| L1d misses (state is 1 MB+, dm/cm/fw words, snapshots) | 79 M vs 7.6 M | ~4.5 % (layout lane's area) |
| masks / width normalisation | `(v >> k) & 1`, `& 0xf`, `if x != 0 {0xf} else {0}`: LLVM folds these to shl/sar/and, 3 instructions; micro table 2.2 shows andor/repmask/cmp within +-1 instruction per statement of Verilator | none worth a generator change |
| four-state on two-state values | none in EH1 asic (all two-state natives) | 0 |
| bounds checks / `Vec` / `BitVec` indirection | none in the unit bodies; `selb` range tests were the only ones | 0 beyond the helpers |
| calls / inlining | `uN_N` are `#[inline(never)]` units called from `static_eval`/dispatch: push/pop of 6 callee-saved registers each (pushpop 2.7 % of sampled instructions vs 1.3 %) | ~1 %; not attacked |
| wires stored to state then reloaded | LLVM forwards the store, so the reload costs register pressure and spills (u0_529: ~35 stack spills for 20 bit inserts) rather than loads: loads are 20 % of Verilator's instructions and 10 % of ours | spill cost not separable; not attacked |

### 2.3 Per-statement instruction counts, micro designs (exact, `perf stat`, 200,000 cycles, 32 replicas per class)

Each design has 32 replicas of one statement class over rotating 64-bit LFSR slices, xor-reduced into a register. Cost per statement =
(instructions per cycle of the design - instructions per cycle of the `c0_base` design) / 32. Outputs of both simulators identical for all ten.
Sources: `/mnt/ssd/carc-lanes/v8-codeq/micro/gen.py`. Base design (xor of three slices, no extra statement): ours 2935 instr/cycle, Verilator 2613.

| class (statement per replica) | ours instr/stmt | Verilator instr/stmt | ours cycles/stmt | Verilator cycles/stmt |
|---|---:|---:|---:|---:|
| c1 andor `(a & b) \| c` (32-bit) | 0.00 | 0.12 | 0.9 | -0.5 |
| c2 repmask `{32{a[0]}} & b` | -8.39 | -2.59 | -1.3 | 0.0 |
| c3 mux `c[3] ? a : b` | 0.11 | -1.17 | 18.4 | 27.1 |
| c4 bitins (8 const-index single-bit inserts into one 32-bit vector, 8 statements) | 78.28 | 54.87 | 45.4 | 12.3 |
| c5 dynsel (variable-index read + write, 5-bit index) | 17.31 | 15.47 | 2.7 | 2.6 |
| c6 cmp `{a == b, \|c}` | 5.13 | 6.09 | 1.7 | 20.9 |
| c7 add 33-bit with carry | 7.34 | 7.84 | 17.2 | 8.4 |
| c8 narrow 8-bit `(a & b) \| c` | 4.62 | -0.06 | 12.4 | 19.2 |
| c9 shift by variable `(a << c[2:0]) \| (b >> c[6:4])` | 8.06 | 5.06 | 14.1 | 19.7 |

(Cycle columns are noisy: the box was running other measurements; the instruction columns are exact.) Instructions per cycle of the base design:
ours 2935, Verilator 2613 (+12 %), which is the fixed overhead of 32 `assign` units, the xor reduction, the LFSR flops and the dispatch.

Reading: the plain bitwise classes are within one instruction per 32-bit statement of Verilator (both compilers fold them into the reduction).
Constant-index single-bit inserts into a vector are the visible loss (ours: each `assign y[k] = ...` is its own unit doing a read-modify-write of the state word:
`s.y = (s.y & !m) | ((v as u32) << k)`, 9.8 instructions per bit against 6.9). Variable-index select/insert is about even once the narrow helpers are used.

### 2.4 One hot cluster, static: `m75dc245` (EH1 asic cluster 245, IFU alignment logic, 32 units, 607 x86 instructions, 1.7 % of all instructions)

| part | x86 instructions | notes |
|---|---:|---|
| entry: 6 callee-saved pushes, `sub rsp`, 5 x (`movaps` load + `movaps` store) snapshot of the 64-byte output block + 16-byte block | ~35 | |
| unit bodies (all 32 units straight-line) | ~375 | byte-lane mask selects: `if v3 != 0 {0xf} else {0}` -> `shl/sar/and`; every cross-unit wire is also stored to state (`mov %dl,0xc7e1(%rbx)` ...) |
| diff: 5 x (`movdqa` + `pcmpeqb mem` + `pmovmskb` + `not/xor` + `shl` + `or`) | ~30 | 75 % of the function's cycle samples sit on these instructions (the compare waits for the narrow stores just made) |
| mapping rm -> 13 group flags -> 3 `dm` words (`test`/`setne`/`shl`/`or`/`or %r,mem`) | ~70 | skipped when no output byte changed (`je`) |
| epilogue | 8 | |

## 3. Experiments that did not pay (all on EH1 asic dhry, same binary, cycles, min of 3)

| experiment (switch) | instructions | cycles | verdict |
|---|---:|---:|---|
| baseline (region compare) | 55.08 G | 18.43 G | |
| `CARC_NO_REGION=1` (scalar flags per output) | 60.18 G | 19.78 G | +9 % instr, +7 % cycles: the existing region compare is the better of the two |
| outputs stored in the last 1/3/8 steps compared as scalars (to avoid the store-to-load interlock) | 55.26 / 55.63 / 56.48 G | 18.80 / 18.92 / 18.92 G | stli_other fell 562 M -> 355 M but cycles rose: the interlock is not what limits the compare |
| scalar compare for clusters with < 2 / 4 / 8 output variables | 55.08 / 55.06 / 55.32 G | 18.41 / 18.38 / 18.37 G | within noise: most clusters have many outputs |
| `CARC_TG=1` (sample only marked trigger sources) | 55.14 G | 20.98 G | +14 % cycles (already documented off by default) |

The two generator switches added for the experiments (`CARC_REGION_TAIL`, `CARC_REGION_MIN`) were not committed: no gain.

## 4. Change 1: 64-bit variable-index selects (`CARC_NO_NARROW_IDX=1` restores the 128-bit helpers)

`x[i +: w]` reads and `x[i +: w] = v` writes with a non-constant index were emitted as `selb(x as u128, wv, l, w)` / `setb(x as u128, wv, l, w, v as u128)`:
a `u128` shift by a variable amount, a per-bit loop for `setb`, three range tests. For a vector of at most 64 bits the generator now emits
`selb64`/`setb64`: the old helpers' branches in `u64` arithmetic (an index inside the vector is one shift and one mask; a negative or partially outside index takes the
same per-bit path as before, inline), so semantics are unchanged. Generator sites: `fast.rs` (`bits_stmt`, `sel_expr`), `body.rs` (`sel_typed`).
Test: `crates/carc-codegen-native/tests/narrowidx.rs` (reads and writes with in-range, out-of-range and negative indices, native equals interpreter, no
128-bit helper call in the generated source; red with `CARC_NO_NARROW_IDX=1`, green without).

Same-binary A/B (`CARC_NO_NARROW_IDX=1` at generation time = A, default = B; same carcilator binary, same session, A/B/Verilator interleaved x5 on one
pinned CPU, `perf stat`, min of 5 and median; iteration counts reduced from the RTLMeter defaults so that 5 interleaved rounds fit). All runs: stdout identical to Verilator
(harness `post-hook ok; stdout identical from Verilator` for every config and stream).

| config (test, iterations) | A instr | B instr | B/A instr | B/A cycles min | B/A cycles median | cycles / Verilator, A -> B |
|---|---:|---:|---:|---:|---:|---|
| EH1 asic (dhry, 4000) | 143.64 G | 142.01 G | 0.9886 | 1.0058 | 1.0058 | 1.592 -> 1.601 |
| EH1 hiperf (dhry, 4000) | 139.76 G | 138.67 G | 0.9922 | 0.9854 | 0.9810 | 1.352 -> 1.332 |
| EH1 default (dhry, 4000) | 91.43 G | 90.08 G | 0.9853 | 0.9914 | 0.9932 | 1.191 -> 1.180 |
| EL2 asic (dhry, 3000) | 175.05 G | 172.39 G | 0.9848 | 0.9780 | 0.9762 | 1.027 -> 1.005 |
| EH2 default (dhry, 3000) | 150.87 G | 147.32 G | 0.9765 | 0.9656 | 0.9517 | 0.924 -> 0.893 |
| C906 default (memcpy, 3000) | 93.24 G | 91.68 G | 0.9833 | 1.0176 | 1.0127 | 0.681 -> 0.693 |
| E902 default (cmark, 20) | 313.25 G | 313.25 G | 1.0000 | 1.0041 | 1.0080 | 1.053 -> 1.057 (no variable-index select: identical code, this row is the noise floor) |
| OpenTitan default (hello, full run) | 20.382 G | 17.634 G | 0.8652 | 0.9121 (8.066 -> 7.357 G) | 0.9235 (2 runs: 8.107 -> 7.488) | not measured against Verilator |

Reading: on OpenTitan (many variable-index selects) instructions fall 13.5 % and cycles 8.8 % (stdout of A and B identical; one build of each). Instructions fall 1.2-2.4 % wherever the design has variable-index selects (none in E902). Cycles fall 1-3.5 % on EH1 hiperf/default, EL2, EH2;
EH1 asic (+0.6 %) and C906 (+1.8 % min, +1.3 % median) are inside the run-to-run spread: two runs of the *same* C906 binary gave 40.18 and 40.59 G cycles
(1 %), and the E902 control, whose generated code is identical, differs by 0.4-0.8 %. On C906 the L1i misses fell from 0.26 G to 0.09 G.

Two earlier forms of the helper were measured and rejected, same method: (v1) in-range fast path with a `#[cold] #[inline(never)]` call for everything else:
EH1 hiperf +5.5 % cycles (instructions -0.9 %), C906 +1.1 %; (v2) fully branch-free (`checked_shl/shr` + select): EH1 default +1.8 %, hiperf +1.3 %, C906 +4.3 %
(a longer dependent chain than the well-predicted range branch). The committed form keeps the old helper's branch structure and only narrows the arithmetic to `u64`.

## 5. Not done, and leads

- The cluster output tracking (>= 30 % of cycles on EH1) is where the gap is. Four ways of making the same detection cheaper (section 3) did not move it.
  What would: fewer clusters that run and change nothing (53 % of runs), i.e. activity, not code; or detection at the producing unit's store
  with the new value already in a register, merged per group, with the unit bodies held in locals (a large generator change: the fused-locals mechanism would
  have to cover the block outputs).
- `crun*` dispatch: `match b` over set bits mispredicts (24 M, 2.4 % of cycles); a straight `if bit` chain per 64-cluster word is the candidate.
- Trigger sampling in `static_eval`: store all 449 `t` bits into `tf` words with mask tests in the group flags (the `CARC_TG` path already has that shape);
  estimated 1-3 %, touches the split units and `evalsplit`, not attempted.
- Constant-index single-bit inserts (micro `c4_bitins`, +43 % instructions per statement): merge the per-bit `assign y[k]` units of one vector into one unit.
