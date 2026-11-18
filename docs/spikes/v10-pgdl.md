# v10-pgdl: profile-guided data layout from the training run: exact, works end to end, and does NOT pay (Vortex saxpy L1d misses -1 %, twin -5 %, cycles unchanged), so opt-in (`CARC_PGDL=1`)

Lane v10-pgdl (2026-11-18), branch `lane/v10-pgdl` from 291e025c. CPUs 6-7,22-23, interleaved min of 3 on CPU 7 (23 idle), machine load 25-40, so cycles are +-1 % noisy; the L1d-miss counts are the reliable column. Scratch `/mnt/ssd/carc-lanes/v10-pgdl`.

## 1. Where the Vortex L1d misses are (IBS-op, saxpy `+iterations=1`, 125-130 k samples each)

| share of L1d-miss samples | twin | default LRM |
|---|---:|---:|
| `qv` value planes | 32.6 % | 27.4 % |
| `qx` unknown planes | 25.4 % | 20.8 % |
| rest of `World` / stack | 13.9 % | 12.9 % |
| heap (memories, `BitVec`) | 9.6 % | 22.3 % |
| `n<i>` shadows 4.3 %, `xb` 1.5 %, `cx` 1.1-1.7 %, `v` (wide) 5.6 % | | |

* D0 is 156 KB. Lines holding 90 % of the D0 accesses: 804 (twin), 776 (LRM); 1 600 / 1 500 lines are touched in all.
* Hot fields (sampled at least once): twin `qv` 3 748 fields = 34 KB in 693 lines (537 if packed), `qx` 2 193 fields = 27 KB in 570 lines (417 if packed). **Packed perfectly the hot set is still about 950 lines against the 512-line L1d**: layout can lower the line count by about a quarter, it cannot make the set fit. The unknown planes are 40 % of it on Vortex (X is structural there: 1 944 of 7 331 weighted variables held X in the training run), unlike EL2 (4.7 %).
* The backend is not what separates us from Verilator: backend-stall slots are 13-21 G of about 210 G dispatch slots (6-10 %), the frontend has 111-116 G empty slots (53 %). The most that removing every L1d miss could give is the 2-4 G stall slots above Verilator's 9.3 G = about 0.5 G cycles (1.5 %). v8-l1d and v9-dlayout found the same.

## 2. What was built (default off, `CARC_PGDL=1`)

* `pgdl.rs` + generator hooks (`stat.rs`): the instrumented model (`--cfg carc_pgdl`, added to the generate step by `selfpgo.rs`) counts runs of every comb cluster (`PGC[c]`, first statement of `dc<c>`) and the calls of the dirty-walk driver (evaluations), samples `xb | nb` every 64th evaluation into two doubling-window accumulators (the window is the later 1/4-1/2 of the run), and writes `CARC_PGDL_OUT` at exit. All of it is `#[cfg(carc_pgdl)]`: the profile-use source has none of it, no function changes (the existing test `the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash` passes; `crates.rs` imports cfg-gated names with their own attribute for both cfgs).
* `selfpgo.rs`: the training run gets `CARC_PGDL_OUT`; after the merge the profile is parsed and the workspace is regenerated once (together with the X region when `CARC_XRES_REGEN` asks for it) before the profile-use build. A profile for another cluster count is ignored.
* `fieldorder.rs` `sort_fields(.., prof)`: variable weight = summed runs of the clusters whose reads/writes name it (clocked-unit variables: every evaluation); key `(region, nonscalar, weight bucket, block of 24 consecutive clusters, cold, widest first, rank, ..)`: heaviest first, the fields of consecutive clusters adjacent, no padding inside a block; the unknown plane `qx`/`nx` of a variable that held X and has weight >= evals/256 is placed right behind its value plane (same region); the other unknown planes stay a region of their own in the same order. Buckets: first version eight-fold relative to evals (`CARC_PGDL_COARSE=1`), now half-octaves of the weight. Without a profile the order is unchanged (unit-tested).
* Tests: `fieldorder` (3 new: buckets, profile order and plane pairing, block order), `pgdl` (3: profile text round trip, plan-size guard, bad files), `tests/selfprofile.rs::the_layout_profile_is_used_by_the_profile_build_and_changes_no_output` (output equal to the build without, log says the profile was used); the 13 tests of `selfprofile.rs` pass.

## 3. Measurements (Vortex mini saxpy, trained on `hello`, stdout md5 identical in every run, 633 X-assertion lines)

| build | cycles G (min of 3) | instr G | ic_fill G | branch-miss G | backend stall slots G | L1d-load-miss G |
|---|---:|---:|---:|---:|---:|---:|
| LRM base (same binary, feature off) | 38.18-38.22 | 77.8 | 0.77-0.81 | 0.243 | 21.2-21.9 | 1.800-1.802 |
| LRM, eight-fold buckets | 38.49 | 78.06 | 0.75 | 0.246 | 21.5 | **1.781 (-1.1 %)** |
| LRM, half-octave buckets | 38.61 | 78.26 | 0.81 | 0.251 | 20.9 | **1.782 (-1.1 %)** |
| twin base | 36.75 | 73.5 | 0.58 | 0.227 | 14.5 | 1.911 |
| twin, eight-fold buckets | 36.52 | 74.3 | 0.53 | 0.222 | 15.0 | **1.818 (-4.9 %)** |

IBS on the LRM model with the profile order: hot `qv` fields now sit in 851 lines (670 before): the weight-from-cluster-runs profile does not separate the hot fields, because nearly every variable is touched by some cluster that runs in a large share of the evaluations; the accesses by 8 KB of struct are spread over 60 KB instead of concentrating in the first 8 KB (40 % there in both).
Build-time cost (Vortex): regeneration 12.6 s wall (13.5 s CPU), instrumented build unchanged within noise (136 s), training 0.4 s.

## 4. Verdict

Three experiments (eight-fold buckets on LRM and twin, half-octave buckets on LRM) = -1 % to -5 % L1d misses and no cycle change; handed back as instructed (no other design was measured, because there is nothing to protect with a feature that does nothing and costs 12 s per build; it is opt-in). The next layout step would need an access (not cluster) profile and still could not fit the 950-line hot set into 512 lines; the front end is the gap.
