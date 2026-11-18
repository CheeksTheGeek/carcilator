# Profile-tiered four-state: beating two-state Verilator while staying LRM-exact

Status: design, 2026-11-17 (integrator). Supersedes the per-construct footprint lanes, whose conclusions are summarised in section 1.

> **Correction (2026-11-18).** The ceiling builds that reached 29.8 / 26.1 / 23.7 G on Vortex saxpy (v10-ceil, v10-light, v10-light2)
> were NOT faithful four-state: v10-ceil started every unknown plane at 0 and printed none of the base's X-assertion lines, and FOLD
> zeroed the unknown plane of region variables that are genuinely X (written only by clocked arms). They measure a two-state-leaning
> design, not this one. The exact model (v10-tiers, v10-tiers2) is ~38 G on Vortex saxpy (unchanged from the default) and -7 % on
> BlackParrot cmark. The section 3 projection (20-21 G) is withdrawn. From now on a ceiling build is valid only if its stdout is
> byte-identical to the base INCLUDING every X-assertion line.

## 0. Goal and acceptance

The default build must beat Verilator two-state on every RTLMeter test in cycles, measured on one core and trained on `hello` only. It must also stay exactly four-state per IEEE 1800-2023: native equals the interpreter, and `CARC_XB_CHECK` passes.

The scheme below is accepted when Vortex mini saxpy and BlackParrot 1x1 cmark/dhry are under 1.0x of Verilator, and no other RTLMeter test gets slower beyond noise.

## 1. What the measurements say (Vortex mini saxpy `+iterations=1`, CPU 5, main 63ac1339 binary)

| build | cycles G | instr G | IPC | ic_fill_miss G | branch-miss G |
|---|---:|---:|---:|---:|---:|
| Verilator (two-state) | 26.5 | 76.3 | 2.88 | 0.00-0.02 | 0.04 |
| ours LRM four-state, trained on `hello` | 39.4 | 81.7 | 2.07 | 0.73-0.78 | 0.25 |
| ours `--two-state`, trained on `hello` | 18.4 | 38.7 | 2.10 | 0.01 | 0.11 |

- Our two-state build is 0.69x Verilator on Vortex. Other designs:
  - BlackParrot dhry 400: 5.78 vs 7.13 G cycles, **0.81x**.
  - VeeR-EH1 dhry 300: 2.22 vs 2.09 G cycles, **1.06x**.
- The event-driven engine is therefore not the problem on Vortex or BlackParrot; the four-state tax is.
- LRM four-state executes only 1.07x Verilator's instructions. It loses on IPC: front-end misses (L2 instruction fills about 50x) and branch misses (6x).
- Cycles by function class (LRM, `perf record cycles:u`):
  - comb fast path: `dw` 25.9 %, `dc` 1.0 %
  - **slow path: `u_s` 16.3 %, `dc_x` 12.2 %, `shs` 7.0 %, `xflip` 3.0 % = 38.5 % = 15.1 G**
  - other: `crun` 12.8 %, `static_eval` 3.8 %, kernel 2.7 %, `ccm` 2.1 %
- In the two-state build the same comb work is `dc`+`dw` = 54.9 % of 18.4 G = 10.1 G, and `crun` is 5.3 G.
- So the fast-path classes already cost about two-state's 19 G. **The whole gap to Verilator (12.9 G) sits in the slow path (15.1 G).**
- Slow runs in steady state: about 171 M per saxpy iteration in a few hundred units. That is about 88 cycles and about 250 instructions per slow run, counting the `dc_x` wrapper (snapshot, compare, marks) and the out-of-line, table-indirected `shs`/`u_s` bodies.
- Example: `shs14` computes ONE bit (`valid[k] & (id != tbl[k]) & (~next[k] | c)`, an MSHR entry) with about 120 instructions, 17 table loads, a call frame and an `xbp` update.
- Executed bytes (v9-codeden): ours 1057 KB vs Verilator 260 KB.
  - The plain logic of our fast path is 300 KB, which is Verilator-sized.
  - The rest is machinery:
    - X-present bit updates: 151 KB
    - plane ops: 134 KB
    - X snapshot/compare: 128 KB
    - marks: 82 KB
    - entry guards: 47 KB
  - The slow path is 450 KB on its own.

Every lever tried so far changed one class:
- sharing (v9-share, v9-perdef)
- outlining (v9-bpfoot, v9-xcompact, v9-xbk)
- encoding (v9-codeden)
- dominance tests (v9-vx4)
- single-plane-everywhere (v9-plane: +23 % instructions on Servant)
- slow-only hot clusters with the heavy slow shape (v9-xhot oracle: -5 %)

Each moved the total by under 5 %. The gap is the product of two things: **every cluster pays dual-path machinery, and every slow run pays the heavy slow shape.** Only removing both at once can close it.

## 2. The decisive fact: the training run predicts where X lives

Census build (`CARC_XSPEC_STATS=3`, untrained) of Vortex mini, run on `hello` and on saxpy `+iterations=1`:
- `hello` has 2437 units with a slow run. Those units hold **99.9 % of saxpy's 172.9 M slow runs**.
- With a 10 % slow-rate cut on `hello`, 2076 units are selected. In saxpy they hold 172.6 M slow runs and 39.2 M clean runs. The units outside the set have 137.9 M clean runs and **0.24 M slow runs** over the whole run, including start-up. The steady-state figure (`+iterations=2` minus `=1`) is pending.
- Variables X at the end of the run: 475 after `hello`, 409 after saxpy, 5 X only in saxpy (`data_in`, `shift_reg`, `dispatch_data`, `data_out`, `data`).
- In Vortex, X is structural: unreset pipeline data registers of idle slots, and never-allocated MSHR/table entries. It is the same in every program. This is why a short different program trains it.
- Steady state (saxpy `+iterations=2` minus `=1`): there are 178.3 M clean and 171.1 M slow unit runs per iteration.
  - The 2076 `hello`-hot units hold 170.9 M of the slow runs and 40.4 M clean runs.
  - **Outside the set, 213 K slow runs per iteration fall in 13-25 units.** All of them read the FPU dispatch path (`fpu_unit.dispatch_unit.dispatch_data`, `fpu_unit.per_block_execute_if[0].data`, `issue_slices[0].per_issue_dispatch_if[3].data`, `buffer.data_out`).
  - `hello` never uses the FPU, so those units never ran during training and the run census cannot see them. Their variables are X during all of `hello` (unreset, never written).
  - **So the X region must be chosen per VARIABLE, not per unit run.** A variable holding an unknown bit at the end of training (a full scan of the state planes, not entry-test observations) is in the region, and its readers are hot, whether or not they ran.
  - Unit runs alone would deopt on every FPU instruction.
- BlackParrot 1x1 census (`hello` vs cmark, steady state = `+iterations=2` minus `=1`): there are 101.9 M clean and 35.9 M slow unit runs per iteration.
  - Every unit slow in `hello` (4828) covers **100 % of cmark's steady slow runs** (0 outside). Those units have 56.8 M clean runs.
  - With a 10 % slow-rate cut (4156 units), they cover all but 54 K slow runs (in 3 units), with 11.6 M clean runs.
  - `hello` trains BlackParrot's X region as well as it trains Vortex's.

## 3. The scheme: two compiled tiers, a profile-chosen X region, exact switching

From the training run (already part of `--binary`, train on `hello`), the generator gets a per-variable **X-region** set: the variables that hold an unknown bit after the start-up window. A cluster is **hot** when it reads or writes an X-region variable, or contains an X-introducing operation (section 4); otherwise it is **cold**.

**Tier S (specialised), the steady-state tier.**
- **Cold clusters** are the two-state fast body only:
  - no entry guard, no `xb`/`cx` maintenance, no X snapshot/compare, no `xbp`/`xflip`;
  - change detection and marks on the value plane only, exactly as `--two-state` does.
  - By construction they cannot create X (section 4), and their inputs are X-free while tier S runs (the tier invariant).
- **Hot clusters** are one inline plane body each:
  - no fast copy, no guard, no table-indirected shared body, no `xbp` (`xb` is not maintained in tier S);
  - change detection on both planes.
  - The light shape is the `Qn` formulas inlined in the cluster, about 3-6 instructions per 1-bit op. Target: **≤ 40 instructions, ≤ 15 cycles per hot run**, L1i-resident.
- **Clocked arms** follow the same split:
  - arms that write X-region variables keep plane form;
  - the others are two-state.
  - An NBA commit from a plane arm into a cold variable checks the unknown plane at commit.

**Tier G (generic)** is today's dual-path code, unchanged. It runs from time 0 (reset: everything is X), after any violation, and for any design or step where tier S may not run.

**Switching.**
- **G → S:** at a quiescent time-step boundary (no dirty bits pending), every N steps (exponential back-off after failed attempts). Test: `xb` words AND the static cold-variable mask == 0. This costs a few hundred word ops, and only in tier G, which maintains `xb`.
- **S → G (deopt):**
  - Only three things can put X into a cold variable in tier S:
    1. a hot cluster or plane arm storing a value with a non-zero unknown plane into a cold variable (checked at that store: one test, cold branch);
    2. an external writer (section 4);
    3. an X-introducing operation, which by construction sits only in hot clusters.
  - On detection, the storing cluster finishes (it is exact plane code). The kernel rebuilds `xb`/`cx` from the planes (one scan of the state, a rare event) and resumes in tier G from the same dirty marks: they are shared by both tiers, so the generic walk continues where tier S stopped.
  - Clusters that ran earlier in the step read values that were correct at that time, and any reader of the newly-X variable is marked dirty by the store.
- **Exactness argument:** in tier S every cold cluster's inputs are X-free. The invariant holds at entry by the G → S test. It is preserved because every store that could break it is either checked (hot → cold, external) or impossible (cold clusters cannot generate X). Two-state evaluation of an X-free input is the four-state result (LRM operator tables restricted to 0/1). Hot clusters are evaluated in full four-state. So tier S computes the four-state result exactly.

Expected Vortex saxpy:
- cold part at two-state cost: about 19 G minus the slow-path share, around 17 G;
- hot part: 171 M runs at ≤ 15 cycles, about 2.6 G;
- tier-check overhead: ≈ 0.

That was estimated at about 20-21 G (0.8x); **withdrawn, see the correction at the top**. Executed bytes: two-state's set plus about 2000 small inline hot bodies, predicted ≤ 700 KB (two-state fits L2 today).

## 4. Exactness inventory (each needs a test)

**X-introducing operations.** A unit containing one is hot, i.e. emitted in plane form:
- `'x`/`'z` literals and casts that produce them
- out-of-range reads of four-state arrays and selects (LRM 7.4.6, 11.5.1)
- division/modulo by zero (11.4.2)
- reads of never-written memory words (6.8)
- `$readmem` gaps
- undriven or tri-stated nets and resolution of conflicting drivers (6.6, 28)
- four-state results of system functions (`$fread`, `$sscanf`, `$fgetc` errors)
- `--x-initial`-dependent initialisation
- real → integral conversion of NaN/Inf
- `$isunknown`-style queries (they must see planes)

**External writers.** Each either checks the unknown plane on entry or forces tier G:
- Rust testbench port writes
- DPI arguments and returns of four-state types
- VPI `vpi_put_value`
- `$deposit`, `force`/`release`, `$readmem` at run time, plusarg-driven loads

**Event semantics.**
- Edge detection on a variable in tier S is on the value plane. This is exact because a cold variable cannot hold X.
- Hot-variable edges (0→x, x→1 are edges, LRM 9.4.2) use the plane form.

**Assertions and coverage** read X through `$isunknown` and implicit `!==` checks. Assertion units reading hot variables are hot.

**Tests:**
- Differential: the same design with tier flips forced at random steps (`CARC_TIER_FUZZ`) must equal the tier-G run and the interpreter bit for bit.
- `CARC_XB_CHECK` after every re-entry.
- Hand tests: X entering a cold variable through each route above, and a cold variable that becomes hot and then cold again.

## 5. Cost of the scheme

- **Generated code:** two tiers about doubles the comb source. Mitigations:
  - tier G clusters that are cold in the profile can be compiled at -O1 / `.carc_cold` (they run only during reset and after rare deopts);
  - tier S cold clusters share their bodies with tier G's fast bodies through one inline function, so the source stays near 1.3x.
- **Build time:** today Vortex is 270 s wall (3 jobs, instrumented + profile builds) against Verilator's 6 s verilate + 50 CPU-s C++. The scheme must not grow it by more than 20 %.
- Build time is a separate gap of its own: about 20x wall, CPU-seconds to be measured. Independent build-time levers (one PGO build instead of two through sampled profiles, crate split, lower opt for cold code) need their own lane.

## 6. What tiering does not fix

- VeeR-EH1 dhry is 1.06x Verilator even in two-state. Its cost is the event-driven machinery: about 385 cluster runs per clock, 41 % of which change nothing (v9-eh1c-post), and change compare/marks are about 30-48 of 120 instructions per run.
- That needs its own lever: profile-chosen dense (always-evaluated, no compare/marks) regions, now trainable because tiering brings a per-cluster activity profile from the same training run. v9-dense failed because its activity profile from `hello` picked the wrong clusters; the activity rate, unlike X residency, is program-dependent. The design for that is a separate document.

## 7. Plan (lanes, in order; each number says trained on `hello` or untrained census)

- **M1, ceiling build (go/no-go):**
  - One Vortex mini build with a text-level, inexact approximation of tier S: hot clusters (from the `hello` census) are plane-only inline, cold clusters are stripped of guards, `xbp`, snapshot and compare.
  - Requirements: stdout equal on saxpy; cycles, instructions, ic fills and executed bytes measured.
  - **Kill criterion:** saxpy not ≤ 26 G cycles.
- **M2, BlackParrot census:** does `hello` predict cmark/dhry's X region? This decides the threshold and whether BP needs a longer training run.
- **M3, exact implementation** behind `CARC_TIERS=1`: tier S codegen, the deopt store check, the G → S test, the `xb`/`cx` rebuild, external-writer checks, and the X-introducing-op classification.
- **M4, tests:** differential tier fuzz, the section 4 list, xspec under `CARC_XB_CHECK`. Then measure every RTLMeter design and make it default if nothing is slower.
- **M5, EH1-class event overhead** (section 6), and the build-time lane (section 5).

## 9. Integrator analysis 2026-11-18 (exact twin build, Vortex saxpy `+iterations=1`)

- Top-down (dispatch slots): twin retiring 24.6 %, frontend latency 39.8 %, frontend bandwidth 17.0 %, backend memory 4.7 %, bad speculation 3.5 %; our two-state 26.3 / 33.3 / 14.6 / 7.2; Verilator 32.4 / 31.2 / 18.4 / 4.8. Every build is frontend-bound; **data-cache misses are not the gap** (backend-memory ~5 % everywhere).
- Not the gap either: taken branches (twin 1.94 G vs Verilator 5.14 G), L1i misses (6.5 G vs 8.1 G), op-cache misses (similar).
- The gap: instruction fetches that miss L2 (`ic_fill_miss` 0.49 G vs Verilator ~0.001 G) and mispredicts (0.20 G vs 0.04 G).
- L2 code misses by class: `dw*_t` 52 %, `cra*_t` 10 %, `crun*_t` 9.5 %, `u*_s` 7.1 % + `dc*_x` 5.1 % (tier-G code still executed inside tier S: 12 %), `static_eval` 3.3 %.
- Hot executed code (LBR, >= 50 visits): twin 644 KB (`dw*_t` 385 KB) vs our two-state 304 KB (`dc` 177 KB) vs Verilator ~260 KB total.
- Per-step counts: four-state 716 M step runs vs two-state 593 M; 195 M four-state runs (27 %) are in steps that change < 5 % of the time, dominated by wide variables written field by field (every field write wakes every field reader) -> lane v10-rwake.
- Consequence: the remaining lever is tier-S CODE FOOTPRINT (fit hot code + hot data in the 1 MB L2): remove tier-G code from S, make the twins as dense as two-state, fewer clusters/wake-ups.
