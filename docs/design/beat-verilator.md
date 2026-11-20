# Beating two-state Verilator while exact four-state and LRM-compliant: the redesign plan

Status 2026-11-19. Supersedes nothing; builds on `docs/design/fourstate-tiers.md`. Every trick below keeps
output byte-identical to the exact four-state model (including the X-assertion lines). A trick that is not
exact is not allowed, however fast. Training is always on `hello` (or a short bounded non-benchmark run).

## The six obstacles (measured)

| # | obstacle | evidence |
|---|---|---|
| O1 | hot code too big for L1i/L2 (front-end bound) | Vortex tier-S hot text 633 KB vs Verilator 260 KB; L2 code misses 40-225x two-state's (v9) |
| O2 | real designs hold X, and every op on a maybe-X value pays planes or a guard | 69 % of BlackParrot's plane-unit runs have known inputs (v10) |
| O3 | wrong hot form per design (twin vs dual) | twin E203 +33 %, dual worse on Vortex/OpenPiton (v10-formsel) |
| O4 | tiered build is not the default | OpenTitan/C910/Caliptra only measured untiered |
| O5 | optimiser debt independent of four-state | ~~OpenTitan 0.17-0.30x~~ (that ratio is ours/Verilator: OpenTitan is 3.3-5.7x FASTER, see `docs/spikes/v11-ot.md`) |
| O6 | build ~10x Verilator; tiers build the design 3-4 times; XiangShan/NVDLA time out | v10-m4, sweep14 |

## Tricks

### T1 Shared definition code under tiers (O1, O6)
Tiering turns `sshare` (one body per definition, instance state by pointer) off, so every instance gets its
own hot copy (v10-m4). Verilator emits one function per module. Make the X region a property of the
definition: a definition's unit is tier-S if it is X-free in the union of its instances' recordings; an
instance whose recording disagrees gets its own twin only if it is hot; otherwise all instances share one
body. Expected: hot text toward Verilator's size on multi-instance designs (Vortex, OpenPiton, HammerBlade,
OpenTitan), and much less Rust to compile.

### T2 BOLT in the default flow instead of the instrumented rebuild (O1, O6)
Today: recorder O0 build -> regenerate -> instrumented build -> train -> profile-use build. Replace the last
two builds with: one optimised build (with `-C link-arg=-Wl,--emit-relocs`) -> run `hello` under `perf record
-b` (LBR; Zen 4 has it, `codeden.py` already uses it) -> `perf2bolt` -> `llvm-bolt -reorder-blocks=ext-tsp
-reorder-functions=cdsort -split-functions -split-all-cold -icf`. BOLT is in /mnt/bulk/toolchains/llvm-22
(`tools/bench/bolt.sh` exists, opt-in: -6.5 % BlackParrot from block layout alone, before function
reordering). One optimised build instead of two halves the build, and BOLT's function splitting moves cold
blocks out of hot pages, which LLVM PGO without function splitting does not. Keep the profile-use path as
a fallback where `perf` with LBR is unavailable.

### T3 Partition-level tiering: one branch per partition, not per unit (O1, O2)
Per-unit guards cost a branch each and keep both bodies near each other. Instead, guard at the cluster
(partition) entry with one test of a per-partition "X live" word (a bitset of X-carrying variables the
partition reads, maintained by writers that can produce X); inside, pure two-state code identical to what a
two-state compiler would emit. On a hit, the partition runs its tier-G body (out of line, cold pages).
This is the coarse version of what `tt_set`/`DEPO` do per twin; the point is fewer branches and hot code with
no plane arithmetic at all.

### T4 Sparse X for memories and permanent-X registers (O2)
Memories with a few never-written X words (Vortex, BlackParrot) force planes on every read. Store memories
two-state plus a per-memory X-word count and a sparse set of X word indices. Read fast path: `if xcount==0`
(predictable once the memory is initialised) else look the index up. Writes of known data to an X word
decrement the count. Registers that stay X all run: treat the same way (a known-value array plus an X
membership bit consulted only where the value is read).

### T5 Observability (X-liveness) analysis (O2)
An X plane only has to be computed where some observable sink can depend on it (display/strobe/monitor,
`===`/`!==`/case-equality, `$isunknown`, X in a condition/case selector, ports of the top, VPI/DPI/trace,
assertions). Backward dataflow from sinks marks which planes are live; a plane that never reaches a sink is
not computed (its value plane still is). Typical win: X data in pipeline registers masked by a known valid bit
feeds only further data paths that end in a write masked by the same valid. Must be conservative and exact.

### T6 Run-time form selection inside one binary (O3)
Both hot forms are exact, so the choice can be made at run time: emit both forms for the clusters where the
recording does not decide (out of line, cold pages for the one not chosen), run the first N evaluations
alternating, measure with `rdtsc` per cluster, then patch a function-pointer table to the faster form. Exact
by construction; removes the need for a predictive statistic. Complement to v10-mixform (per-cluster choice
from the corrected recorder counts).

### T7 Activity-gated partitions (ESSENT-style) (O5; beats Verilator outright)
Verilator evaluates every combinational partition every eval. ESSENT (Beamer) skips acyclic partitions whose
inputs did not change and measured 2-5x over Verilator on low-activity RTL. Our static schedule already has
clusters and activity estimates (`fuse::activity_order`, `mincut`). Add per-partition dirty bits set by
writers that change a value (compare-on-write of the outputs), and skip clean partitions. Exact by
construction (a partition with unchanged inputs produces unchanged outputs). This is the trick that pays
for the four-state guards with margin, and it shrinks the executed (not the static) code, which is O1's
real metric.

### T8 Profile-guided value speculation (O5)
Registers that held one value through the whole training run (mode/config CSRs, parameters set by software,
debug enables) are compiled as constants in the hot code, guarded on the write side: a write of a different
value demotes the dependent partitions to the generic body (the T3/tier-G machinery). Exact. Wins on SoCs with
large CSR spaces (OpenTitan, Caliptra, C910).

### T9 OpenTitan / event-heavy designs on the static schedule (O5)
**Closed (v11-ot): OpenTitan's 0.17-0.30x is ours/Verilator, i.e. already 3.3-5.7x faster; no gap. See `docs/spikes/v11-ot.md`.**
Profile OpenTitan first (perf + `CARC_PROF_CL`): find whether the time is in the dynamic scheduler, in
per-instance code (T1), in plane work, or in DPI/tracing. Then move what is dynamic onto the static schedule
(the DPI precedent cut 1.43 s -> 0.11 s).

### T10 Build: cold code at low optimisation, Cranelift for cold crates, cached crates (O6)
* Cold crates (the training run says cold; tier-G bodies) at `opt-level=1` or with the Cranelift backend
  (nightly per-package `codegen-backend`; s1 measured Cranelift saves 30-45 % build CPU and runs 5-20x slower,
  which is irrelevant for code that runs < 0.1 % of the time).
* Content-addressed cache of compiled definition crates across builds and designs (with T1 the crates are
  per definition, so library modules (OpenTitan prims, Chisel stdlib) hit the cache).
* Do the recording in the interpreter or an `opt-level=0` build reused from cache.

## Order

1. T1 (shared definitions under tiers) and T2 (BOLT replaces the rebuild): biggest code-size and build-time
   levers, both mostly plumbing.
2. T9 (OpenTitan profile) in parallel: the largest unexplained gap.
3. T7 (activity gating): the redesign that beats Verilator outright.
4. T3 + T4 + T5: the plane cost.
5. T6 if v10-mixform does not reach tie-or-win.
6. T8, T10.
Each lane: exactness gate (stdout md5 = default build, incl. X lines), 12-design sweep at the end, training
stated.
