# v10-eh1two: constant-trip `always_comb` loops unroll in two-state designs (EH1 dhry two-state -3.5 % instructions, -1.1 % cycles; not yet past Verilator)

Lane v10-eh1two (2026-11-17), branch `lane/v10-eh1two` from 830b513d. CPUs 10-12,26-28: builds on 10,11,26,27, every measurement on CPU 12 (28 idle), `perf stat`
`instructions:u` / `cycles:u`, interleaved base/new, min of 3-5. Every build is the harness build (`tools/bench/rtlmeter_carc.py`, `NATIVE_ONLY=1`, `SELF_PROFILE_TRAIN=hello`,
EH1/EL2/Servant testbench substitutions as `tools/bench/v9/sweep.py`); the `self-profile:` line of every build reads "instrumented build 22-271 s, training 0.1-0.2 s
(4 profile file(s)), merge+profile build ..." (trained on `hello`). The stdout md5 (without the `- ` lines) of base, new and Verilator is equal on every pair below.
Scratch `/mnt/ssd/carc-lanes/v10-eh1two`.

## 0. Result

**Verdict: one exact generic lever landed (default on), a real but small gain; our two-state EH1 dhry is still 1.03-1.05x Verilator's cycles.** The brief's target (beat Verilator
on EH1 two-state) is not reached; section 3 says what the remaining 0.25 G cycles are made of and why no lever in reach is above 2 %.

| EH1 dhry `+iterations=300` | instr G | cycles G (min) |
|---|---:|---:|
| Verilator (obj_dir `Vsim`, min of 3) | 6.0716 | 2.0869 |
| ours `--two-state`, base (cap 2000, comb loops rolled) | 6.8396 | 2.1838 (min of 3), 2.2001 (min of 4) |
| ours `--two-state`, new | **6.6013 (-3.5 %)** | **2.1592 (-1.1 %)**, 2.1760 (-1.1 %) |
| ours LRM default, base | 7.4423 | 2.5749 |
| ours LRM default, new | **7.3424 (-1.3 %)** | 2.5814 (+0.3 %, noise: a second pair read 2.5967 / 2.5925) |

Other designs (LRM default, `hello`-trained, base and new built from the same tree, the switch `CARC_NO_UNROLL_COMB2S=1 CARC_UNROLL_MAXOPS=2000` is the base):

| pair | base instr G | new instr G | base cycles G | new cycles G |
|---|---:|---:|---:|---:|
| EL2 dhry (300) | 7.6274 | 7.6274 (+44 instr) | 2.5998 | 2.6073 (+0.3 %, noise) |
| E902 cmark (2) | 22.5257 | 22.5257 | 7.5003 | 7.4731 (-0.4 %) |
| BlackParrot 1x1 cmark (1) | 44.9186 | 44.9186 | 18.4353 | 18.4477 (+0.1 %) |
| Servant qerv dhry (1000) | 88.2475 | 88.2497 | 23.9143 | 23.5908 (-1.4 %, instructions equal: build noise) |

The four other designs have no constant-trip comb loop above the old cap, so they are unchanged (instruction counts equal to within 300 of tens of G); nothing is slower.

## 1. The lever

`traceunroll.rs` fully unrolls constant-control loops (a partial evaluation of one run of the body, as Verilator's `V3Unroll` + `V3Const`). Two limits kept it away from VeeR's
`dec_gpr_ctl` register-file decode (the unit `u0_8751`/`u0_8952` of the brief: two bank iterations x 31 registers x four read ports, one `always_comb`):

* the `always_comb` candidates were taken only in **four-state** designs ("the two-state emitter leaves this to LLVM"). LLVM does not: the body was a `loop` over a 992-bit table with four
  `w_sel::<16>` (a 16-limb copy, the same select four times per iteration) and a checked dynamic index per port, 4.36 % of all instructions (298 M);
* the result was dropped above `max_ops = 2000`; this unit unrolls to 3 118 ops (steps 3 692). It is the only body of EH1 above 1 600 ops, so the cap was the second blocker in the
  LRM build too. New default `max_ops = 8000` (Verilator's `--unroll-stmts` is 30000 ops executed, kept as the executed-steps bound).

Now `Config::comb_two_state` (default on; `CARC_NO_UNROLL_COMB2S=1` at generation time restores the rolled loops), `CARC_UNROLL_MAXOPS=<n>` sets the cap and `CARC_UNROLL_LOG=1` prints
`unroll: <ops> ops (steps <n>, limit <n>)` for every body that finished the trace (EH1: 14 bodies, 8 to 3 118 ops). After the change `u0_8952` is 2 195 straight-line instructions, 2.14 %
(141 M instructions) of a run that is 3.5 % shorter. Generated source +2 % (9.62 -> 9.82 MB with the cap at 20 000, the same text at 8 000), build time unchanged.

## 2. Test and gates

* `tests/unroll.rs::a_two_state_always_comb_loop_unrolls_and_equals_the_interpreter`: a `--two-state` design with VeeR's read-port shape (`for j in 1..32: r |= {16{ra == j}} & tab[j]`
  in an `always_comb`, two ports, table written by a counter): native equals the interpreter with the pass on (and no `'L<n>: loop` is left in the generated tree) and with
  `comb_two_state: false` (negative control: `unroll_const_loops` returns 0 and the loop is still in the source, so the test does not pass on a design with nothing to unroll).
* Gates: see section 5.

## 3. Where the two-state gap is (step 1, what could be ranked)

Cycle IPC is 3.0-3.1 on both sides, branch misses are 0.6 % of branches (2.6 M, about 1 % of cycles), L1i misses 2.7 M: the gap is instructions, not stalls. After the unroll
(6.60 G against 6.07 G, +8.7 %; 50.0 K against 46.0 K instructions per design clock; 132 K clocks):

* by function class (instruction samples, new build): cluster functions `dc<N>` 71.9 %, out-of-line units `u*` 9.9 %, clocked arms `crun<N>` 8.8 %, dirty walks `dw<N>` 4.3 %, the dynamic
  testbench kernel and `BitVec` helpers about 3 % (`set_steps_in` 0.50, `static_eval` 0.49, `BitVec::zero/from_i64/from_u64` 0.9; the EH1 testbench is event-driven code, Verilator
  compiles it to C++), `run_dirty_go`/`dirty_scan_go` 0.6. No single function is above 2.9 % (`crun2`) and the top 40 are all between 0.7 and 2.9 %: the profile is flat, there is no
  second `dec_gpr_ctl`.
* instruction mix at the sampled IP: vector compare ops (`pxor`/`pcmpeqb`/`por`, the block compare of `track::diff`) 10 %, loads 12 %, `test`/`cmp` 6 %, `jcc` 5 %, stores 5 %; with the
  `pmovmskb`/flag arithmetic that is the 25-35 % of the cluster fixed cost of v9-dense / v9-eh1c-post (385 runs per clock, 41 % change nothing), which v9-cmp, v9-chgreg, v9-dwsf and v9-dense
  each attacked from one side. Nothing profile-free and above 2 % is left there; the dense-region lever stays trained-on-the-workload only (v9-dense).
* the other generic things looked at in the source of the hot clusters: per-byte lane merges (`if sel { a } else { b }` over byte loads) become `lea`+`test`+`cmov` pointer selects
  (LLVM's load-select fold, 4-5 instructions where two loads and a `cmov` would be 4: neutral); the clocked arms `crun` (jump-table dispatch on `cm & fw`, per flop a read, the unit, a compare and
  `dm |= mask` marks): the cost is spread over about 300 arms (crun2 3.2 % of samples, no hot instruction).

## 4. Negative experiments

1. `RUSTFLAGS="-C target-cpu=znver4"` on the two-state EH1 build (BMI/AVX2 compare and select forms): **-9.4 % instructions (5.982 G) but +2.2 % cycles (2.232 G against 2.185 G, min of 3)**:
   the wider ops retire fewer but slower; and it is not portable. Not pursued.
2. Op cap above 8000: nothing to gain on EH1 (one body above 1 600 ops); the cap stays a safety bound for the generated size.

Two experiments of the three allowed were spent; the lane hands back with the gain it has (the remaining levers of the brief, cheaper change detection and per-run fixed cost, are the ones
v9-cmp/chgreg/dwsf/dense already measured: each neutral or workload-trained).

## 5. Gates

`cargo fmt --all` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native`
(every test binary): lib 133 passed, unroll 12 passed (the new test included), xspec **250 passed, 0 failed, 2 ignored** (the first run hit the 3 600 s timeout at 206 passed on the
shared CPUs; the remaining 44 ran in a second invocation with the 206 passed ones `--skip`ped with `--exact`, all passed).
