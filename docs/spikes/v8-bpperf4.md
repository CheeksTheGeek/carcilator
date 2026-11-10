# v8-bpperf4: unconditional hot clusters, and where the BlackParrot / Vortex cycle gap really is

Lane v8-bpperf4, 2026-11-10, branch `lane/v8-bpperf4` from `lane/v8-bpperf3` 1737f071. CPUs 16-23, everything under
`/mnt/ssd/carc-lanes/v8-bpperf4`. Builds: BlackParrot:1x1 4 (base, counted, profile policy, wide-copy forwarding), Vortex:mini 4 (the
same), VeeR-EL2 4 (base, counted, two policies), OpenTitan 2 (counted, final).

## 0. Result

**Neither target is reached, and the hypothesis of the brief is refuted by measurement.** Running the clusters that are dirty on most
rounds without their dirty-bit test changes no cycle count and no branch-miss count on any of the four designs, because (a) there are
almost no such clusters in BlackParrot and Vortex, and (b) the dirty tests are not where the misses are. What the lane did establish:

| design | ours cycles | Verilator cycles | ratio | target |
|---|---:|---:|---:|---:|
| BlackParrot dhry (1000 it.) | 13.79 G (min of 3; 13.8-14.4) | 10.5 G (10.5-10.9) | 1.31x | <= 0.9x |
| Vortex mini sgemm | 29.7-30.8 G | 30.2-30.7 G | 0.98-1.02x | <= 0.85x |
| VeeR-EL2 dhry (2000 it.) | 13.7 G | 21.4 G | 0.64x | not worse |
| OpenTitan hello | 6.33 G | 42.5 G | 0.15x | not worse |

(Pinned to one core, `perf stat`, three interleaved runs; the host moves cycle counts by 2-4 % between runs, so differences under 4 %
are not claimed.)

* **The cycle gap of BlackParrot is the data cache, not branch misses** (section 3). Ours: 350 M L1d load misses, 384 M L2 data
  accesses, 180 M demand fills from beyond L2; Verilator: 75 M, 74 M, 49 M. Branch misses cost about 0.4 G of the 3.3 G cycle gap
  (21 M extra misses x about 20 cycles).
* The policy and its machinery are in (`hot.rs`, opt in), with the profile workflow documented, a unit-tested cost model and an
  end-to-end test. Default off.
* Wide-copy forwarding (item 4) is in, opt in: the *final* plans of BlackParrot and Vortex are byte-identical with it.

## 1. Counted builds (`CARC_PROF_CL`), per design

`CARC_PROF_CL=<prefix>` now also writes `<prefix>.words` (the passes over each dirty word: the number of tests of each cluster's bit
in the bit-test dispatch). Dirty rate of a cluster = its runs / passes over its word. The counted run is the harness workload (BlackParrot
dhry 7x the iterations of the perf measurement, VeeR 5x); rates are properties of the design, the counts below are of that run.

| design | clusters (safe) | cluster runs | runs that change nothing | clusters with rate >= 0.9 | runs in rate 0.1-0.7 |
|---|---:|---:|---:|---:|---:|
| BlackParrot | 1 655 (1 501) | 731 M | 29 % | 29 (16.0 M runs, 2 %) | 650 M (89 %) |
| Vortex | 491 (254) | 337 M | 22 % | 2 (3.7 M) | 274 M (81 %) |
| VeeR-EL2 | 453 (411) | 968 M | 37 % | 42 (258 M, 27 %) | 620 M (64 %) |
| OpenTitan | 4 436 | 25.9 M | 32 % | 727 (8.0 M, 31 %) | 11.8 M (46 %) |

("safe" = the cluster is a pure function of what it reads, see section 2.) BlackParrot and Vortex are not bimodal: their runs are in
clusters that are dirty 10-70 % of the time. OpenTitan is (665 clusters dirty on 99 % or more of the passes, 2 562 on under 1 %).

Cost of the dirty tests in BlackParrot: 0.67 G tests per 1000-iteration run, 35 % of its 1.9 G conditional branches; but the whole
run mispredicts only 40 M branches, so at most 6 % of the tests miss. The tests are history-predictable (the same rounds repeat).

## 2. The policy (`crates/carc-codegen-native/src/hot.rs`)

A cluster runs unconditionally when `(1 - p) * cost <= K * min(p, 1 - p) + T` (p = dirty rate, cost in instructions of one run, K =
instructions one mispredicted test costs, 60, T = instructions of the test, 3): the left side is the work done for nothing, the right
side what a predictor that follows the majority outcome loses. For p > 0.5 that says "cost <= K, or p near 1". Where p comes from:

* **profile** (`CARC_HOT_PROFILE=<prefix>` of a `CARC_PROF_CL=<prefix>` run of the same design and options; a profile of another
  clustering is refused with a message: the planner generates a trial plan first, with another cluster count, so the *last*
  `carc-native: unconditional clusters:` line of the build log says whether it fitted the plan that was built);
* **static** (`CARC_UNCOND=static`): activity propagation over the cluster graph (a variable no comb cluster writes changes with
  probability `q0`, a variable of a cluster that runs with `r` times the cluster's rate). **It does not work**: the correlation of the
  estimate with the measured rate is 0.15 on BlackParrot (0.3 for the best single feature: reads, size, writes), the mean estimate 0.73
  against a measured 0.12. Do not enable it. (`CARC_HOT_LOG=<file>` writes the per-cluster estimate beside the measured rate.)

Safety (what makes running a clean cluster the same as skipping it, `stat.rs`): every step is a plain combinational unit (not latch, not
level), no side effects, suspension, DPI, force, fork or finish, no non-blocking write, no loop, no array output (those mark their readers
on every run), no memo bit, no output read before its last writer. 91 % of BlackParrot's, 52 % of Vortex's, 91 % of VeeR's clusters
qualify. Only the bit-test words (up to 2 048 clusters) take it; OpenTitan keeps its tables.

Policy outcome with the measured rates (cost from the function sizes in the counted binary):

| design | K=60 | K=240 | K=480 |
|---|---|---|---|
| BlackParrot | 15 clusters, 0.4 M of 670 M tests | 80 clusters, +0.6 G instr | 179, +6 G instr |
| Vortex | 0 | 1 | 12, +8.4 G instr |
| VeeR-EL2 | 15 | 60 | 144 |

## 3. Measurements

Interleaved, pinned, min of 3; instructions G / cycles G / branch misses M.

| build | instr | cycles | misses |
|---|---:|---:|---:|
| BlackParrot base (shipped) | 33.7 | 13.79 | 40.1 (ind. 7.0) |
| BlackParrot, 87 clusters unconditional (K=240, profile) | 34.5 (+2.4 %) | 14.0 | 40.2 |
| BlackParrot, Verilator | 29.7 | 10.5 | 18.0 |
| Vortex base | 69.9 | 29.7 | 111 (ind. 34) |
| Vortex, 19 clusters unconditional (K=480, profile) | 76.9 (+9.9 %) | 32.6 (+9 %) | 117 |
| Vortex, Verilator | 83.5 | 30.2 | 50.5 |
| VeeR-EL2 base | 45.0 | 13.7 | 8.9 |
| VeeR-EL2, 15 clusters (K=60) | 45.0 | 13.8 | 8.7 |
| VeeR-EL2, 18 clusters (K=120) | 45.2 | 13.8 | 9.3 |
| OpenTitan hello (tables, policy not applied) | 15.33 | 6.33 | 11.1 |

The model predicted +12 % instructions for the Vortex experiment and a saving only for the removed tests; the measurement agrees (+9.9 %
instructions, +9 % cycles, no change in misses): **a mispredicted dirty test is not what costs cycles.** The shipped K=60 selects
15 clusters of BlackParrot and none of Vortex, which no measurement could resolve.

Where BlackParrot's cycles go (`perf stat`, one core, same workload):

| counter | ours | Verilator |
|---|---:|---:|
| instructions / cycles | 33.7 G / 14.4 G (IPC 2.34) | 29.7 G / 10.7 G (IPC 2.77) |
| L1d load misses | 350 M | 75 M |
| L2 data accesses (hit in L2) | 384 M (373 M) | 74 M (73 M) |
| demand fills from beyond L2 (`ls_dmnd_fills_from_sys`) | 180 M | 49 M |
| iTLB misses | 4.6 M | 0.06 M |
| frontend stall cycles | 3.2 G | 1.4 G |
| L1i load misses | 37 M | 45 M |
| text / bss | 7.8 MB / 1.3 MB | 1.7 MB / 6 KB |

310 M extra L1d misses at about 10 cycles each is the 3.3 G cycle gap. The L1d-miss samples are diffuse (no function above 7 %, no site
above 1 %: crun1 6.9 %, dc1377 2.6 %, dc1110 2.5 %, then thousands of cluster bodies), so it is the working set the cluster bodies touch
per round, not one structure. The field layout is already use-ordered (`fieldorder.rs`). `perf mem` is not supported on this host and
`ibs_op` records are not decoded by this perf, so the data addresses are not available; the next step would be a cache-line census of
one cluster run (lines touched per run, from the generated field offsets) against Verilator's.

## 4. The 35 % of cluster runs that change nothing (item 3)

By body size (the share of cluster-body instructions): BlackParrot 28 %, Vortex 20 %, VeeR-EL2 31 %. They are not concentrated:
in BlackParrot the 40 clusters wasting the most runs hold 42 % of the waste (the worst waste 1-3.6 M runs each, a few of them
never change an output at all); clusters that never change an output hold 1 % of the instructions, clusters that change in under 10 % of their runs 2.3 %.
VeeR-EL2 is the exception: 5.3 % of its instructions are in clusters that never change an output when run and 17.7 % in clusters that
change in under 10 % of their runs. Those are the candidates for a narrower wake (v8-wake territory), not for this pass.

## 5. Copy forwarding of wide and struct copies (item 4)

`carc-schedule/src/fwd.rs` rejected copies wider than 64 bits (packed structs are `Bits` with a view, so they were rejected only by
width). `CARC_FWD_WIDE=1` lifts the limit (equal types are bit-identical at any width, the exactness argument does not mention width):
the trial plan of BlackParrot forwards 2 214 variables instead of 1 955, of Vortex 1 476 instead of 1 288. The *final* plan (the one
that is built) forwards 34 and 4 variables either way and the generated `main.rs` is byte-identical (md5) for both designs: the 1 988
copies the bpperf2 census counted are gone by the final plan, and `dc1377` is made of something else. Opt in, with
`fwd.rs::wide_and_struct_copies_are_forwarded_and_leave_the_schedule` (native equals the interpreter; 130-/200-bit chains and a packed
struct copy leave the schedule with it on).

## 6. Tests and checks

* `hot::tests` (5): always-dirty runs whatever the size, a big cluster at 90 % keeps its test, a cheap one at 70 % does not, the
  activity propagation, unsafe clusters are never chosen.
* `static_path::clusters_without_a_test_keep_the_result` (`tests/sv/hot_clusters.sv`: assign chain, `case`, an `always_comb` that
  prints, a latch, an array output): with the model forced to say yes, 5 clusters lose the test and the print/latch/array cluster keeps
  it; native equals the interpreter in both forms. Red with the pass off (`CARC_UNCOND=off`: no unconditional cluster).
* `fwd::wide_and_struct_copies_are_forwarded_and_leave_the_schedule`.
* Final-commit gates: see the hand-back.

## 7. What would help (ordered)

1. **The L1d working set of BlackParrot** (the whole gap, section 3). A per-cluster census of cache lines touched per run against the
   Verilator model; candidates: the change-detection snapshots and `track::snap` copies of wide outputs, the `n<i>` shadows, narrower
   reads of wide vectors (a cluster that reads one field of a 500-bit struct touches all its lines in our layout), the size of `s`.
2. Code size: text is 4.5x Verilator's (7.8 MB), 4.6 M iTLB misses against 0.06 M, frontend stalls 1.8 G cycles higher.
3. A narrower wake for the clusters that never change an output (VeeR-EL2 5 %).
4. OpenTitan is bimodal (665 clusters dirty on >= 99 % of the passes): hot clusters inside the table-dispatched words would remove
   about 20 % of its indirect dispatches; not needed (0.15x Verilator), not done.
