# v8-clj: dispatch-cluster policy as a default

Lane v8-clj, 2026-11-08, branch `lane/v8-clj` from integ/v61 (a7022773) with `lane/v8-guard` merged in. Harness
`tools/bench/rtlmeter_carc.py` `NATIVE_ONLY=1`; A/B runs pinned to CPU 21, `perf stat -e instructions:u,cycles:u`, models
interleaved per round, min of N. The box carried a load of 12-20 for the whole lane: **instructions are exact, cycles move by
+-4 % between sessions for the same binary (E902 base: 408 G and 557 G cycles in two sessions)**, so a cycle difference under
about 4 % is not a result; where it mattered the cell was repeated with more rounds. Every measured model printed the same stdout
as Verilator (BlackParrot with `COMB_NBA_BLOCKING=blackparrot`, as the harness needs).

## 0. Result

Dispatch clusters now join a unit to the open cluster when **its reads overlap the first member's by >= 50 % (`CARC_CLJ`) OR both
units are small (<= 32 body values, `CARC_CLS`)**. Both are on by default; `CARC_CLJ=0` (any unit joins) restores the old rule.
XiangShan mini-chisel6 keeps the whole v8-guard gain (-6.7 % instructions, -10.8 % cycles at 100 iterations), mini-chisel3 gains,
OpenTitan stays on the old numbers (v8-guard's plain `CARC_CLJ=50` lost 17-25 % cycles there; it was a real loss, section 1) and
nothing else moves beyond the noise. The guard wake (`CARC_GUARD_WAKE=1`) stays opt-in: this lane did not change its verdict.

## 1. Why OpenTitan lost cycles at equal instructions

Same binary, ot-base (clusters of 4, 3 631 dispatch bits) against `CARC_CLJ=50` (about 12 000 bits; `crun` words 58 -> 187), hello,
min of 3-7 interleaved rounds, perf counters (millions):

| counter | clusters of 4 | CLJ=50 | |
|---|---:|---:|---|
| instructions | 15 738 | 15 983 | +1.6 % |
| cycles (min of 7) | 6 539 | 7 657 | +17 % (+25 % in other sessions) |
| branch misses | 18.8 | 36-39 | x2 |
| indirect branches / their misses | 74.4 / 8.2 | 77.2 / 12.6 | the dispatch itself is not the cost (3.7 % more) |
| conditional branches | 812 | 872 | +59 M: one `fw[w] != 0` test per extra `crun` word per group fire |
| `bp_de_redirect` | 8.3 | 34.9 | x4 (front-end re-steers) |
| `ic_cache_fill_sys` (code from L3/memory) | 177 | 279 | +58 % |
| `stalled-cycles-frontend` | 1 734 | 4 364 | x2.5 |
| iTLB misses | 7.5 | 18.8 | x2.5 |

Diagnosis: OpenTitan's skippable units are tiny (cluster census: 13 805 units, 3.0 reads/unit, body p50 7 / p90 14 values) and
sit next to units that share one or two reads (the clock enable or reset): the overlap of a joiner with the first member is
10-40 % in 90 % of the cases (Jaccard of {a,b} and {a,c} is 33 %). A 50 % overlap rule therefore splits almost every cluster
(13 805 units in 12 000 bits). That costs no instructions (a spurious run of a 7-value unit is cheaper than a dispatch), it costs
**code locality**: 187 `crun` functions instead of 58, each woken word runs its prologue, jump table and arms in cold lines, and a
design with 67 MB of code and about 150 k instructions per simulated cycle fetches that code from beyond L2 (frontend stalls,
re-steers, iTLB). It is not the branch predictor of the dispatch (indirect mispredicts +4 M of +12 M) and not the instruction
count. XiangShan mini-chisel6 is the opposite case: 2 873 units with 68.7 reads/unit and body p75 45 / p90 416 values, and 55 %
of the joiners overlap < 10 % with the first member: unrelated, large units that the old rule ran together.

So the quantity that decides is the **size of the unit that would run spuriously**, not only the read overlap:
a spurious run costs about the body size, a bit of its own costs a dispatch plus cold lines. The rule joins whenever either side of
that trade is cheap.

## 2. The rule

Per group, in schedule order, a unit joins the open cluster (up to `CARC_CLCLK`=4 members, same fire/always/guard class as before)
iff `overlap(reads) >= CARC_CLJ` (default 50, percent of the union) **or** `body values of the unit <= CARC_CLS` and the
cluster's first member `<= CARC_CLS` (default 32). `CARC_CLS` was chosen between 16 and 32 from data: with 16, E902 (units up to 21
values, p75 15) split 224 -> 442 bits and cost +0.9 % instructions; with 32 it keeps 252 bits (+0.6 %), and mini-chisel6 gains the
same (33.904 G vs 33.916 G instructions). `CARC_NATIVE_LOG=1` prints a **cluster census** per build (units, bits, reads/unit, body
percentiles, histogram of joiner overlap) which is how the two thresholds were read off.

## 3. Before / after (exact instructions and cycles)

"before" = integ/v61 (a7022773; the generated code is identical to this branch with `CARC_CLJ=0`, checked on EL2, mini-chisel6 and
OpenTitan by comparing the generated `main.rs`). "after" = this branch, defaults. Min of N interleaved rounds (N in the table),
CPU 21. Verilator = the harness's reference build on the same CPUs, taken from the v8-guard/v8-xs4 tables where this lane did
not rerun it (marked *).

| design (test) | N | instr before | instr after | change | cycles before | cycles after | change | cycles / Verilator after |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| XiangShan mini-chisel6 (dhry 100 it) | 3 | 36.354 G | 33.916 G | **-6.7 %** | 42.06 G | 37.50 G | **-10.8 %** | 0.43x* (V 86.3 G) |
| XiangShan mini-chisel3 (dhry 150 it) | 3 | 56.721 G | 56.093 G | **-1.1 %** | 81.49 G | 80.25 G | **-1.5 %** | 0.83x* (V 97.1 G) |
| OpenTitan (hello) | 5 | 15.738 G | 15.732 G | 0 | 6.469 G | 6.490 G | +0.3 % | ~ unchanged |
| VeeR-EL2 (dhry) | 3 | 389.133 G | 388.614 G | -0.1 % | 129.23 G | 130.13 G | +0.7 % (noise) | |
| Vortex mini (sgemm) | 3 | 223.421 G | 223.271 G | -0.1 % | 102.69 G | 103.49 G | +0.8 % (noise) | |
| XuanTie-E902 (cmark) | 3 | 1201.903 G | 1209.122 G | +0.6 % | 407.49 G | 415.04 G | +1.9 % | |
| OpenPiton 2x2 (token) | 7 | 191.629 G | 191.307 G | -0.2 % | 121.77 G | 122.07 G | +0.2 % (noise) | |
| BlackParrot 1x1 (dhry) | 7 | 323.491 G | 324.309 G | +0.3 % | 137.76 G | 139.02 G | +0.9 % (noise) | |
| XiangShan default-chisel6 (dhry 100 it) | 3 | 70.358 G | 65.328 G | **-7.1 %** | 165.38 G | 148.68 G | **-10.1 %** | 0.46x* (V 320.3 G) |

(mini-chisel6 at the full 975 iterations, `CARC_CLS=16`: 217.30 G -> 204.20 G instructions, 249.17 G -> 230.33 G cycles.)

Honest reading of the last rows: E902 is the one cell where the new rule is not at least equal (+0.6 % instructions is exact; the
cycle sign flipped between sessions: +3.2 %, -5.8 %, +1.9 %). BlackParrot and OpenPiton showed +4 % in the first N=3 pass and
+0.2-0.9 % when repeated with seven rounds: layout noise. It is therefore "never worse beyond layout noise", not "never worse".

## 4. Checks

* Generated code with every switch off equals the base: `CARC_CLJ=0` gives byte-identical `main.rs` (EL2, mini-chisel6, OpenTitan; the
  merge with lane/v8-guard also left the default output identical to a7022773 before the rule changed).
* Reducer `tests/static_path.rs::cluster_rule_changes_bits_not_results` on `tests/sv/clusterjoin.sv`: native == interpreter with the
  default rule, `CARC_CLJ=0` and `CARC_CLS=1000`; the default source differs from the old rule (four big units with disjoint reads
  get separate bits) and `CARC_CLJ=0` equals `CARC_CLS=1000`. Red-first: with the old default (`CARC_CLJ` 0) the `assert_ne` fails.
  v8-guard's `guarded_data_reads_wake_only_while_the_guard_holds` still runs `CARC_CLJ=50` and the guard.
* Scheduling filter (401 tests), xtask comparator against v8-vx2's TSVs: interpreter 268 pass, native 284 pass, native with
  `CARC_GUARD_WAKE=1 CARC_GD_MIN=1` (new rule is the default) 284 pass; 0 pass -> fail in all three.
* `cargo test --release -p carc-codegen-native -p carc-analyze`: 76 binaries, 561 tests, 0 failed (after the reducer fix); fmt and clippy `-D warnings` clean.

## 5. Not done / what would pay

* A big unit between tiny ones still fragments the cluster around it ([t t t][B][t t t] instead of [t t t B][t t t]); BlackParrot
  goes from about 440 to 678 bits that way. Keeping the open tiny cluster across a big unit would need the cluster members to be
  non-contiguous in bit order; not attempted.
* The code-locality cost model above is read off six counters; a per-design wake-rate model (`CARC_PROF_UNITS`) would only matter
  if the thresholds mispredict on a design not in the table.
