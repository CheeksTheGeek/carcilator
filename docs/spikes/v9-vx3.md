# v9-vx3: Vortex mini, the worst remaining design -- a wire read once by a clocked process is computed there (saxpy -12 % cycles, -16 % instructions)

Lane v9-vx3 (2026-11-17), branch `lane/v9-vx3` from 19eb046c. CPUs 8-9,24-25, measurements on CPU 9 (25 idle), interleaved, **min of 3**, `perf stat`.
Every build is the RTLMeter harness flow (`tools/bench/rtlmeter_carc.py Vortex:mini`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0 ONLY_TESTS=saxpy`, `SELF_PROFILE_TRAIN=hello`,
`CARC_LLVM_PROFDATA` set) and **every build log says `self-profile: instrumented build ..s, training 0.4s (5 profile file(s)), merge+profile build ..s`**; the
reference is the RTLMeter `Vsim`. The two-state reference is the same flow with `RTLMETER_COMPAT=two-state` (trained too: 0.2 s, 5 files). saxpy / sgemm `+iterations=3`.

## 1. Measure first (the trained build of 19eb046c)

| saxpy `+iterations=3` | cycles | instructions | `l2_cache_req_stat.ic_fill_miss` | `no_ops_from_frontend` slots |
|---|---:|---:|---:|---:|
| LRM, trained (base) | 134.3-136.0 G | 299.87 G | 2.85-3.2 G | 383-395 G |
| `--two-state`, trained | 57.1 G | 122.52 G | 0.021 G | 142.5 G |
| Verilator | 79.6 G | 228.75 G | 0.005-0.011 G | 198.8 G |

**Is it still fetch-bound after the profile-guided layout? Yes, and it is also a work problem.** The L2-missing instruction fills are still 140x the two-state build's
(and 300x Verilator's), the front end delivers nothing in 48 % of the issue slots (two-state 42 %); and the instruction count is 2.45x the two-state build's at the
same IPC (2.2), so about half of the 77 G cycle gap to two-state is starved fetch and half is instructions. By symbol class (`perf record`, `cycles:u` / `instructions:u`,
% of the run): fast dirty walks `dw*` 23.6 / 21.1, **slow path 43 / 48** (`shs*` shared four-state bodies 13.8 / 21.7, `u*_s` 13.5 / 11.7, slow sequences `dc*_x` 12.1 / 12.5,
`xflip` 2.6 / 1.7), `crun*` 10.5 / 11.0, `cra*` 7.5 / 5.6, `static_eval` 3.2. **One shared body, `shs35`, is 14.2 % of all instructions (42.6 G)** and 252 units use it.

### Which variables cause the unnecessary slow runs, and why the guards do not catch them

`CARC_XSPEC_STATS=3` (no self-profile, `+iterations=1`; summariser `tools/bench/v9/xsum.py`; the census of v9-fourstate-gap section 9): 237.8 M slow unit runs, 135.0 M of them with a fully known
output (the integrator's figures, reproduced). Largest groups (slow runs, share known): dcache `cache_data.line_wdata` 66.8 M (60.1 M known), dcache mshr `addr_table`
25.3 M and `write_table` 17.9 M (all known), `per_issue_decode_if.data` 5.5 M, scoreboard `staging_if.data`, `decode_if.data`, `operands_if.data`, `lsu` / `csr` `execute_if.data`
(each 2-5 M). Reasons the existing guards miss them:

* **Whole-variable bits on a bus whose X is in a part nobody reads.** `line_wdata` (512 bits) is read byte-wise by 64 units per bank (`ram_n[i*8 +: 8] = wren[i] ? wdata[..] : ram[waddr][..]`,
  VX_dp_ram.sv:190). Every bit of it is written by some unit, so v9-xfield2's narrowed entry test is not emitted (`xf_pays`: "some bit nobody writes"), and v9-xfgate2's opt-in
  `CARC_XFEXTRA` stops at 256 bits and 32 partial readers. With every cap lifted (`CARC_XFEXTRA=1 CARC_XF_QW=1024 CARC_XF_CAP=1000 CARC_XF_NOTAINT=1 CARC_XFALL_UE=1`) the slow runs fall
  238 -> 180 M (`line_wdata` 66.8 -> 50.1 M) and cycles by only **-1.4 %** (132.5 / 134.6 / 133.3 vs 134.4 / 135.6 / 135.1; instructions -1.5 %).
* **The rest is a dominated operand** (`valid_table[i] && (addr_table[i] == a)` with `valid_table[i]` known 0; a mux whose unselected arm is X): `CARC_XDOM=1` on top of the widened
  guards changes nothing (133.1 / 133.5 vs 132.5 / 132.4).
* **The census counts wrapper entries, the binary does not make them.** v9-vtx2's pass (`xslow.rs`) makes the slow sequences `dc*_x` call the four-state body `u*_s` directly, so a unit
  in a slow cluster runs its four-state body whatever its own inputs are, and no per-unit test can matter. Putting the entry tests back (`CARC_NO_XSLOW_S=1`) removes only 2.3 % of the
  instructions (292.8 G) and **costs 1.8 % cycles** (137.6 / 136.8 / 136.7; ic_fill 3.0 -> 3.55 G): few of the units in slow clusters have clean inputs.
* **So the lever is not a better guard but the amount of work: the 252 units of `shs35`.** They are the byte drivers of `ram_n`, run in every cycle in which the cluster is dirty
  (about 1 G calls over the run, estimated from 42.6 G instructions at ~40 per call), although `ram_n` is read only by `if (write) ram[waddr] <= ram_n;`.

## 2. The change: bitlane pass C (`crates/carc-codegen-native/src/bitlane.rs`, `fold_seq_wires`)

A wire of at least 8 constant-slice drivers (continuous assignments of pure expressions: selects, bitwise and arithmetic operators, `?:`, reads of unpacked arrays at a run-time
index) that is read once, by a clocked process that never suspends, has its drivers' expressions cloned in front of the read (in the block that holds it) and the driver
processes removed. Verilator does the same (V3Gate substitutes a single-consumer wire). Selected like pass A (`Wires::Auto`: single-instance designs of 64 KB .. HUGE state; `CARC_NO_BITLANE_C=1`
off, `CARC_SEQWIRE_MIN=<n>` least parts, `CARC_BITLANE_NAMES=1` lists the wires).

Exactness, in the module doc: the clone evaluates the same IR on the same values the wire saw. Every variable the drivers read is written only by continuous assignments,
combinational processes and non-blocking writes (a blocking write, call or task of a clocked / initial / shared body is excluded: it could change a source between the wire's last
evaluation and the read), is not the wire, is not hierarchically referenced; the wire is a plain net/variable, not observable (no port, trace, force, initialiser, event term); a traced
design does not run the pass (as pass A). A clocked process reads a combinational wire only after the static schedule settled the combinational logic, so the wire holds the function of the
sources' current values, which is what the clone computes. In Vortex mini it moves 8 wires: the data store `ram_n` of the 4 dcache banks (64 byte drivers) and of the 4 GPR RAMs
(16 drivers), 320 units fewer (16 992 -> 16 676 static units).

**Tests.** `tests/bitlane.rs::a_wire_read_once_by_a_clocked_process_is_computed_there` (dp_ram-shaped reducer, two- and four-state, X write data, X byte enable, X write address;
native == interpreter, `seq_wires >= 1`, 16 processes gone, design verifies); `a_wire_whose_source_a_clocked_process_writes_blocking_stays_a_wire` (the negative control: the same design
with a blocking write to a source keeps the wire, same output).

### Measurements (base = the same binary with `CARC_NO_BITLANE_C=1`; stdout identical to base in every run, `cmp`)

| | base | pass C | change | Verilator |
|---|---:|---:|---:|---:|
| **Vortex saxpy cycles** (3 runs) | 136.19 / 135.71 / 136.97 G | 119.37 / 119.48 / 119.13 G | **-12.2 %** (min) | 79.6 G (**1.70x -> 1.50x**) |
| Vortex saxpy instructions | 299.87 G | 250.40 G | **-16.5 %** | 228.75 G (1.31x -> 1.09x) |
| Vortex saxpy ic_fill_miss / no-op slots | 3.17 G / 395 G | 2.34 G / 357 G | -26 % / -10 % | |
| **Vortex sgemm cycles** (3 runs) | 166.21 / 166.53 / 165.54 G | 151.54 / 152.29 / 151.09 G | **-8.7 %** | 87.9 G (**1.88x -> 1.72x**) |
| Vortex sgemm instructions | 315.18 G | 288.44 G | -8.5 % | |
| BlackParrot 1x1 cmark `+iterations=2` (3 runs) | 32.14 / 32.34 / 32.20 G | 31.95 / 32.55 / 32.25 G | -0.6 % (min), noise | |
| BlackParrot instructions / ic_fill | 81.50 G / 0.314 G | 79.95 G / 0.262 G | -1.9 % / -17 % | |
| EH1 hiperf dhry, E902 cmark | | | **0**: no wire qualifies, generator output byte-identical (md5 of every generated `.rs`: 255e55db / 4eee3f1a, with and without the pass) | |

BlackParrot qualifies 12 wires (tag-memory `data_n`, `bypass_data_n`, the BHT's `w_data_li`, 8..184 parts); its stdout is identical and the cycles are within noise (min -0.6 %).

## 3. Other experiments (all with the same method)

| experiment | result |
|---|---|
| `CARC_NO_XSLOW_S=1` (slow sequences call the wrappers again) | **+1.8 % cycles**, instructions -2.3 %: negative |
| `CARC_XDOM=1` over the widened field guards | 133.1 / 133.5 vs 132.5 G: negative (+0.5 %) |
| widened field guards (`CARC_XFEXTRA` + caps + `CARC_XFALL_UE`) | -1.4 % cycles on Vortex; opt-in only (v9-xfgate2: other designs lose) |
| part select of a wide array element reads only its limbs (`fast.rs plan_qasel`, `qp.rs qsel` uses the two-limb window; commit 8c90236d) | instructions -0.4 %, cycles -0.5 % (134.65 / 134.76 / 134.98 vs 135.96 / 135.09 / 134.89): kept (test `xspec.rs::a_part_select_of_a_wide_array_element_reads_only_its_limbs`, native == interpreter with `CARC_XB_CHECK=1`); the cost of `shs35` was not the element copy |
| `CARC_SEQWIRE_MIN=1` (every single-reader wire of a clocked process: 56 more units gone) | -0.5 % cycles, -1.0 % instructions over MIN=8 (119.0 vs 119.6 G): not adopted, the rule stays on the shape that is measured |

## 4. What is left

After pass C the profile is flat: slow path 37 % of instructions (`u*_s` 14.3, `dc*_x` 12.6, `shs*` 8.7), `shs14` (the MSHR `valid && (addr == ..)` units, 80 users, 2.4 %) the largest single body;
what remains is X the LRM requires (unreset pipeline registers, FPU) plus the dominated-operand cases that need a per-unit test the slow sequences no longer make.
Vortex saxpy is 1.50x Verilator's cycles (two-state 0.72x). The fetch cliff is still there (ic_fill 2.3 G).
