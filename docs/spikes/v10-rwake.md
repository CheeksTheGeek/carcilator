# v10-rwake: range-precise wake-ups for wide variables written field by field: the mechanism is real but almost all of it is gone at the default cluster plan; narrow four-state slice marks, E902 cmark -2.3 % cycles, everything else unchanged (default on, `CARC_NO_SLICE_NQUAD=1` off)

Lane v10-rwake (2026-11-18), branch `lane/v10-rwake` from b4225afa. Code: `crates/carc-codegen-native/src/stat.rs` (slice marks), `crates/carcilator-rt/src/native/track.rs` (`ne_bits`),
test `tests/xspec.rs::narrow_four_state_variables_are_sliced_by_reader` + `tests/sv/slice_nquad.sv`. Scratch `/mnt/ssd/carc-lanes/v10-rwake` (scripts `scr/wake.py`, `scr/wake2.py`: census join).
CPUs 6-7,22-23, measurement on CPU 7 with 23 idle, interleaved, min of 5 (EH1/EL2: 7), every stdout md5-identical between the compared builds (Vortex 633 `%Error` lines, `TEST PASSED`).

## 1. The mechanism (item 1)

* The variable of the brief's example (`qv2097`, numbering is the same in my build) is
  `...icache.caches[0].cache_wrap.genblk3.cache.banks[0].bank.cache_mshr.allocate_sel.genblk1.find_first.d_n`: **`VX_find_first`'s tree**,
  `wire [TN-1:0][DATAW-1:0] d_n;` (and `s_n`), written by one continuous assignment per tree node in a generate loop
  (`assign d_n[2**j-1+i] = s_n[..] ? d_n[2**(j+1)-1+i*2] : d_n[2**(j+1)-1+i*2+1]`): every node writes one field of the 124-bit packed array
  and reads two fields of the same array. Same code in the two-state build (there the variable is a plain `u128`).
* **Why the census needs care.** `CARC_PROF_WAKE` classified a run as "slice only" (woken by a change of bits no step of the cluster reads) with the read intervals of
  `reads_narrow` **plus `Unit::trigger`**. The trigger set of a continuous assignment is its whole read set (`d_n[a]` reads all of `d_n`), so with it NO change of a
  wide variable was ever "slice only": the first census here showed 0 slice-class runs on every design, which was an artefact. New switch
  `CARC_PROF_WAKE_NARROW=1` (generation time, measurement only) takes the narrowed reads alone.
* Census (untrained build, LRM four-state unless noted, `+iterations=1`, runs of the comb clusters; "slice-only" = changed + wasted runs of class slice):

| design / plan | cluster runs | slice-only runs | share |
|---|---:|---:|---:|
| Vortex saxpy, `CARC_CLUSTER=1` (the integrator's census; 716.09 M runs as there) | 716.09 M | **226.6 M** | 31.6 % |
| Vortex saxpy, default plan (1204 clusters, the plan of the trained, twin and tiers builds: identical `.map`) | 152.20 M | 9.34 M | 6.1 % |
| Vortex saxpy two-state, default plan (622 clusters) | 104.73 M | 2.46 M | 2.3 % |
| BlackParrot 1x1 cmark | 158.24 M | 14.74 M | 9.3 % |
| VeeR-EH1 dhry | 5.38 M | 0.41 M | 7.7 % |
| VeeR-EL2 dhry | 4.83 M | 0.17 M | 3.5 % |
| E902 cmark | 56.44 M | 3.91 M | 6.9 % |

  So the 195 M low-change runs of the per-step census are real wake-ups of unread fields (226 M of the 355 M wasted runs), but the default plan fuses the tree levels of a `find_first`
  into 12-step clusters in which the field-by-field writes and reads are internal: at the default plan only 6 % of Vortex's runs remain, **an upper bound of 9 M runs
  (about 2 % of the cycles at the measured ~100 cycles per such run)**. Splitting the variables per field would not change that, and a finer mark on the per-step plan is moot
  (nobody runs that plan).
* What remains at the default plan (Vortex, after this lane's rule): sliced variables 8.9 M slice events (5.5 M wasted), mostly **NBA-written registers** (`muldiv prod_r`,
  `serial_div.working`, `mul_shift_reg.entries`, `operands_if.data`, `valid_table`): the commit of a non-blocking target marks every reader (`ccm`), which this lane does not touch;
  the unknown plane of a sliced variable is compared whole (X-only changes wake everything: 2.0 M events, 0.56 M wasted); 4-bit variables below the 16-bit slice floor.

## 2. What was built (default on)

Slice marks existed for wide four-state variables (> 128 bit) and for two-state ones above 16 bit; a **narrow four-state variable** (logical width 9..128 bit, plane of one integer or `[u64; 2]`)
was excluded (`is_quad && !quad_ok`). Now it is sliced in bits like a narrow two-state one: value plane by bit pieces (masked xor `(s.qv ^ o) & mask`, or
`track::ne_bits` for the `[u64; 2]` plane), unknown plane compared whole and marking every reader (as for wide ones, so X-only changes stay exact). Selection:

* at least `CARC_SLICE_WIDE_MIN` (8) reader entries over the pieces and, new, at least **`CARC_SLICE_NQ_FAN` (16) distinct reader clusters**; `CARC_SLICE_NQ_MIN` (9) is the smallest logical width.
* `CARC_NO_SLICE_NQUAD=1` restores the old rule.

Why the fan-out bound (the measurements that fixed it):

| Vortex saxpy trained on hello | cycles G | instr G | note |
|---|---:|---:|---|
| `CARC_NO_SLICE_NQUAD=1` (= main) | 37.82 | 77.84 | 152.20 M cluster runs |
| rule with 8 reader entries only (104 more sliced variables) | 38.20-38.61 | 78.54 | 149.69 M runs (-1.6 %): the saved runs are cheap, the per-run snapshot/compare/mark groups of the writers cost more: **+1.0 % cycles** |
| + `CARC_SLICE_NQ_MIN=2` | 37.99 | 78.30 | 149.01 M runs: still slower |
| **fan-out >= 16 (default)** | 37.77 | 77.84 | generated source byte-identical to main (no Vortex variable qualifies) |

Results with the default rule (trained on `hello`, same binary, switch off vs on):

| test | cycles G | instr G | cluster runs |
|---|---:|---:|---|
| E902 cmark `+iterations=2` | 7.521 -> **7.346 (-2.3 %)** | 22.555 -> 22.255 (-1.3 %) | 56.44 M -> 52.77 M (-6.5 %), changed runs equal (33.229 M) |
| Vortex saxpy (4-state default, two-state, twin `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_XRES_IN`) | unchanged | unchanged | generated source md5-identical in all three |
| BlackParrot 1x1 cmark | unchanged | unchanged | generated source identical |
| EH1 dhry 300 | 2.593 -> 2.562, 2.564 -> 2.594 (noise) | 7.379 -> 7.400 | |
| EL2 dhry 300 | 2.569 -> 2.581 (noise) | 7.650 -> 7.647 | |

The E902 gain is one variable: `x_cr_clic_top.busif_kid_wdata` (32-bit, written by one cluster, read bit by bit by about 70 reader clusters): 3.6 M of the 3.9 M slice-only runs.
BlackParrot's 14.7 M slice-only runs are spread over hundreds of variables of 3-13 readers each (struct casts `*_cast_i`, `decode_tv_r`, ..); slicing them
(`CARC_SLICE_NQ_FAN=4 CARC_SLICE_WIDE_MIN=4`) gives -0.4 % instructions, -0.7 % cycles (18.114 -> 17.991 G): too little, and the same setting costs Vortex, so it is not the default.

## 3. Tests

* `tests/xspec.rs::narrow_four_state_variables_are_sliced_by_reader` (`tests/sv/slice_nquad.sv`: `w` 48 bit and `h` 100 bit written in three fields by three blocks, X in one field only, never-written
  X fields, a negative control read whole): native == interpreter under `CARC_XB_CHECK=1` with the rule and with `CARC_NO_SLICE_NQUAD=1` (same output), more piece compares with the rule (15 vs 5, both
  the integer masked xor and `ne_bits`), the default fan-out bound leaves the 4-reader design alone, clusters of 1 and 8 steps give the same output,
  `CARC_SLICE_QUAD_UNSAFE=noxgroup` (the unknown plane marks nobody) differs from the interpreter. Restores its switches on failure (a first version left `CARC_CLUSTER` set and made two unrelated tests fail).
* Run: full `xspec` (255 tests, 2283 s): 250 passed, 3 failed, all three caused by the first version of the new test leaving its switches set; after the fix the new test and the 20 neighbouring slice/four-state tests pass (re-run, 21 passed); `tests/tiers.rs` 12 passed; `static_path` 127 passed; `carcilator-rt` 81 + doc tests passed; fmt; clippy `-D warnings` on carc-codegen-native (all targets) and carcilator-rt (lib).
* Not mine: lib test `tiers_carm::tests::a_unit_block_becomes_a_function_and_foreign_names_stay` fails (a text-only unit test of a file this lane does not touch; not re-run on the base commit); clippy `-D warnings` on `carcilator-rt --all-targets`
  stops at `tests/qp_diff.rs` (hex literal grouping).

## 4. Not done

* Slice marks at the **commit of non-blocking targets** (`ccm`, the largest class left at the default plan: registers read field by field) and at the clocked-unit wrappers: several commit variants (`xcommit_guard`, shadow queues, the X-free fast commit) each mark by variable.
* The unknown plane in pieces (X-only changes wake every reader: 2.0 M events on Vortex).
* A profile-driven choice per variable (the training run could record slice-only wakes per variable): the static fan-out bound cannot tell BlackParrot's cheap wakes from Vortex's.
