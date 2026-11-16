# v9-pinst: per-instance state layout (BlackParrot 2x2: layout and sharing built and statically verified; the fixed model is not yet measured)

Lane v9-pinst (2026-11-16), branch `lane/v9-pinst` from main 493a63b8. CPUs 8-11,24-27 (measurements on CPU 11, 27 idle), scratch `/mnt/ssd/carc-lanes/v9-pinst` (deleted at hand-back).
Workload as v9-bp16 / v9-bp4: RTLMeter BlackParrot 2x2 `cmark` (`+iterations=1 +init_mem=prog.mem +verilator+quiet`), LRM default, `tools/bench/v9hot/gen.py BP2`, `--no-comb-nba-blocking`.
**2x2 harness builds: 3 of 3 used** (1 base, 2 `CARC_PINST=1`, 3 `CARC_PINST=1 CARC_NO_SSHARE=1`). Builds 2 and 3 both produced a model with a wrong result (section 5: change tracking by address),
found with build 3; the fix is committed and checked statically (section 6) but **no model with the fix was built, so there are no cycle numbers for the layout**. Section 7 is the one build the next step needs.
Other builds: BlackParrot 1x1 x2 (no replicated family there: nothing to test), HammerBlade 2x1 x2 (below).

## 1. What the layout is

`CARC_PINST=1` (opt in, `crates/carc-codegen-native/src/pinst.rs`) lays the state out the way Verilator does it. The flattened state is one `struct D0` whose fields are in the order the schedule uses them,
so the offsets of the same variable in two tiles have nothing in common (this is what made bp16 / bp4 carry one offset per field in a table). With the pass on:

* **Finding the instances.** `stat.rs` hands the pass the hierarchical name of every variable of the top Definition (`set_names`, called where the field order is chosen). The name is cut after the first run of indexed
  components: `wrapper.processor.m.multicore.cc.y[1].x[0].tile_node.core.fe.pc` -> instance `...cc.y[1].x[0]`, name inside it `tile_node.core.fe.pc`. Instances with the same indices-stripped prefix
  (`...cc.y.x`) form a family; the family with the most variables is laid out (`CARC_PINST_PICK=<n>` takes the n-th). A name inside the instance that every instance has, with the same field type, is
  *common*; the instances' variables with that name are *the same field*. A name two variables of one instance share is ambiguous and left out. (The same criterion bp16 2.2 measured: the step sequences of the
  four tiles differ at 2 of 44 024 positions.)
* **State split** (`pinst::tile_state`, before `tidy::split_state`): the common fields of instance i go into `#[repr(C)] struct D0t` (one type; field names are the first instance's names, in the first instance's use order),
  `D0` holds `t0..t3: D0t` where the first of them was, every access `s.qv123` / `w.sd.qv123` of instance i is rewritten to `s.t<i>.<field of instance 0>` (the grammar of `split_state`), and the `new()` literal is rebuilt
  per instance from that instance's own initial values (all zero -> `mem::zeroed()`).
* **Shared bodies** (`sshare.rs`, a few lines in `normalise`/`field_types`): a body names fields `s.t<i>.f`. The first instance it names is the body's own; its base is **one** place of the body
  (`let sh_p0 = sh_b.add(sh_t[n]) as *mut D0t`, so the pointer is derived from `s`), and the fields are `(*sh_p0).f`: offsets that are constants of the text. The class key is the text, which holds the field
  names, so two bodies are one class only if they use the same fields of their instance; the unit passes `offset_of!(D0, t<i>)`. Fields of another instance (a crossing access) and of the plain state stay
  places with their own table entry, as before. The default `_s` + clocked-arm sharing and `CARC_SSHARE_INST=1` both use it.
* What is not touched: the scheduler's state (`xb`, `nb`, `cx`, `dm` bitmaps, the clock words) and everything outside the family stay `s`-relative.

## 2. Census (BlackParrot 2x2, gen-only; `CARC_NATIVE_LOG`, `CARC_PINST_DUMP`, `CARC_PINST_STATS`)

| | |
|---|---:|
| variables of the top Definition | 454 077 |
| in the family `...multicore.cc.y.x` (4 instances) | 399 100 (**88 %**) |
| outside: `multicore.ic` 48 830, the wormhole converters `mem_{fwd,rev}_stream_to_wormhole` ~1 400, dram 394, `cc` / `cac` / `mc` / `sac` ~850, the rest | 54 977 |
| fields of the state struct (after the dead ones are dropped) | 207 998 |
| of them in a region block (`rs<k>..re<k>`, 6 733 blocks; section 5) | 25 250 (stay in `D0`) |
| moved: per instance 36 963, four instances | **147 852 (71 % of the fields)** |
| generated source before sharing | 557.8 MB -> 548.1 MB (shorter field paths) |

Crossing accesses, counted over the bodies `sshare` normalises (accesses of the own instance / of another instance / of the plain state):

| kind (CARC_SSHARE_INST=1) | normalised bodies | own-instance accesses | **other-instance accesses (bodies)** | plain-state accesses |
|---|---:|---:|---:|---:|
| `shs` four-state units | 71 925 | 442 827 | **0 (0)** | 127 549 |
| `shf` fast units | 184 124 | 712 454 | **0 (0)** | 238 333 |
| `shu` dual units | 172 297 | 736 933 | **0 (0)** | 200 045 |
| `shd` clusters | 12 023 | 209 490 | 47 (9) | 161 297 |
| `shx` slow sequences | 11 655 | 78 104 | 44 (4) | 12 288 |
| `shc` clocked arms | 498 | 24 705 | 117 (6) | 9 389 |
| `shb` | 39 057 | 132 700 | 0 | 29 480 |

The tiles touch each other's variables in **208 accesses of 19 bodies out of 492 000**: the mesh links are in `multicore.ic` (the plain state), not in the neighbour's fields. The plain-state accesses (a quarter
of the accesses of the units, half of those of the clusters) are the `ic` variables and the scheduler's words: they stay table places. So a tile is, for all practical purposes, a closed subtree that touches the
parent through the plain state; the "explicit pointers" the brief asks for are the table places that already exist.

Classes (what the key now holds):

| | units shared | shared functions | source before -> after |
|---|---:|---:|---|
| default (`_s` + arms), base | 74 225 | 1 736 | 57.6 -> 37.4 MB |
| default, `CARC_PINST=1` | 70 399 | **13 467** | 53.8 -> 35.8 MB |
| `CARC_SSHARE_INST=1` (bp16, 2x2) | 490 757 | 18 624 | 306.9 -> 221.6 MB |
| `CARC_SSHARE_INST=1`, `CARC_PINST=1` | 483 991 | **91 935** | 298.7 -> 228.3 MB |

The classes grow 5-8 times. The old key abstracted every field, so the bodies of the **replicas inside one tile** (the bsg modules instantiated several times per tile: a cache way, a fifo, a lane) were one
class as well; the new key names the fields of the tile, so the replicas of one tile are different classes and only the four tiles share. This is the price of one level of instance structs: Verilator has one struct
per module instance at every level. The next step (section 7) is the recursive version.

## 3. What breaks, and how each is handled

* **Cross-instance hierarchical references**: a field of another instance is an ordinary table place (`offset_of!(D0, t2.f)`); 208 accesses in 19 bodies (above). A reducer with a neighbour link is
  `tests/sv/xspec_pinst2.sv`.
* **Force / release, VPI names, tracing**: the pass is off whenever the design has `--vpi` or a trace (`!opts.vpi && opts.trace.is_none()`), i.e. those designs keep today's layout. The VPI table and the
  trace code name fields by `s.v<N>` text; they would be rewritten by the same grammar, but nothing was tried. Force/release is a statement in the generated text (rewritten like any access).
* **`CARC_XB_CHECK`**: both reducers run with `CARC_XB_CHECK=1`, layout on, off, and on without sharing: native == interpreter. The X-present bitmap is indexed by variable, not by address, and is untouched.
* **Contiguous blocks compared by address** (`region.rs`): the one thing that does break, found on BlackParrot, section 5.
* **The vector trigger sampler** (v9-trig, `trigv_init`) needs its sources contiguous; it checks that at start-up and falls back to the scalar text if they are not. A family that holds trigger sources would
  make it fall back: they should be kept out of the instances (not done; the sampler is not active on BlackParrot).
* **Other address-dependent code**: the generated text of BlackParrot has no `from_raw_parts` / `copy_nonoverlapping` / `transmute` / `as *const u8` outside the pieces above (checked on the text).
* **Instances that differ**: a name that is not in every instance, or has another type, is not laid out; the rest of the instance is.

## 4. Checks that need no build

* Gen-only BlackParrot 2x2 with `CARC_PINST=1 CARC_NO_SSHARE=1` against the base: the generated text of every function, with the instance fields mapped back to the original names, equals the base's line for line
  (16.68 M lines; the 337 / 578 distinct lines left on the two sides are `use` name lists, struct headers and chunk headers of the crate partition, no code); every initial value of the 196 503 fields in `new()` equals the base's after the mapping; the 171 440 renames are injective (before
  the region fix; 147 852 after).
* Shared build: for each of the 70 234 `_s` wrappers the unit's own-instance base (`offset_of!(D0, t<i>)`) and its table places are exactly the ones the unshared body names, in order of first use (0 mismatches).
* The default off state: gen-only EL2 and BlackParrot 1x1 give byte-identical crates against main 493a63b8 (`diff -rq`: only the binary-name hash in `n_top/Cargo.toml` differs).
* HammerBlade 2x1 (the family there is `testbench.io_rtr_x`, 2 instances, 864 fields each; `CARC_SSHARE_MIN=0 CARC_SSHARE_S_MIN=0` to force the sharing): stdout identical to the base's (md5 754c0f9d).

## 5. What the first two 2x2 builds showed (and why they are not numbers)

Build 2 (`CARC_PINST=1`, `_s` + arms shared) printed `Invalid address Xx ... btb_mem` at t=220 and `fifo error: deque empty / enque full` from t=240 in tiles (0,1) and (1,0), and never finished (killed after 11 min;
stdout of the base: the CoreMark result, md5 e1b32ed0). Build 3 (`CARC_NO_SSHARE=1`) did the same, so the layout, not the shared bodies, was wrong, and the text checks of section 4 had all passed.
The cause: `region.rs` puts the cross-cluster outputs of a cluster into **contiguous blocks at the front of `D0`** (`rs<k>: [u8; 0]` .. fields .. `re<k>`: 6 733 blocks, 25 250 fields on BlackParrot 2x2); the cluster
function copies a block before it runs and compares it after, by address. The pass took those fields into the instance structs, so the blocks held other bytes and changes were not seen. The fix (`pinst.rs`: the
fields between `rs<k>` and `re<k>` stay in `D0`; a name that is in a block in any instance is left out of all of them) is committed; the block sequence of the fixed gen is byte for byte the base's (6 733 blocks,
25 250 fields), and `pinst::tests::fields_of_a_region_block_stay_in_the_state` holds it. The small reducers pass with and without the fix (their change tracking is not sensitive to the blocks), so this class of
bug is only caught on the big design.

Numbers that exist (cmark, 1 run each, CPU 11): base (main 493a63b8, build 1) 349.22 G cycles, 282.206 G instructions, 36.52 G fills beyond L2, stdout md5 e1b32ed0 (v9-bp4's base: 346.35 / 353.60 G, 282.207 G:
reproduced). Exec text (`.text` + `.carc_cold`) base 86.54 MB; build 2 (wrong result) 92.89 MB: with one level of instances the shared text is larger, not smaller (13 467 functions against 1 736).

## 6. Tests

* `xspec.rs::the_fields_of_replicated_instances_are_one_struct_type_with_constant_offsets` (`tests/sv/xspec_pinst.sv`: four instances `g[i]` of a generate block, other constants and X states each): native == interpreter
  with `CARC_XB_CHECK=1`, layout on and off; the source holds `pub t3: D..` and `(*sh_p0).`, the off source holds neither; red with `CARC_SSHARE_UNSAFE` (the wrong instance's base).
* `xspec.rs::a_mesh_of_nodes_runs_the_same_with_the_instance_layout` (`tests/sv/xspec_pinst2.sv`: a 2x2 mesh with reset, a fifo, a memory, neighbour links and unreset registers, `CARC_CLUSTER=3` so that region blocks exist):
  native == interpreter with the layout on, with and without the shared bodies, and off.
* `pinst::tests` (the cut of a name into instance and field, the region block).
* Unchanged: 126 `carc-codegen-native` lib tests, the seven neighbouring xspec tests (sshare, arms, instances, slow sequences), fmt, clippy -D warnings on the crate.

## 7. What the next step is

1. **One 2x2 build with the fixed binary, then interleaved full runs** (min / median of at least 3 against the base): `CARC_PINST=1` and `CARC_PINST=1 CARC_SSHARE_INST=1` (two builds of ~9.5 min; this lane was out of
   its three). `perf stat` cycles, instructions, `ic_cache_fill_sys`, `ic_cache_fill_l2`, `.text`, stdout md5 e1b32ed0. Decision as in the brief: default-on only if positive at 2x2 and neutral where off.
2. What the layout can and cannot change, from v9-bp4's table (not measured here): the instruction bill of the shared bodies (+10.9 % after the uniform positions, +32.5 % before) is offsets loaded per field
   (removed by the layout: one base load per body, then displacements), literals / bitmap bits / callees loaded from the entry (not removed), and calls where the base inlines the unit into the dirty walk (not removed).
   So the layout is a necessary part and not the whole: on top of main it removes the per-field loads of bp16's tables; it should be combined with bp4's entries and uniform positions
   (`lane/v9-bp4`, not merged: a lane does not copy another's commits), where the offsets are the biggest remaining table.
3. **Nested instance structs**: apply the same cut inside the instance (the first indexed run of the *rest* of the name: `slices[0]`, `tag[0]`, `r[3]`), so that the replicas of one tile are one type again and the
   classes fall back from 91 935 to about the 18 624 of bp16, with `(*sh_p0).sub.f` offsets. Without it the shared text is not smaller than the base's.
4. Keep trigger sources and the plain-state fields that bodies read most (the clusters' 161 k plain accesses) out of the way: a second family (`multicore.ic`, 48 830 variables, probably one router per tile) can
   be laid out the same way (`CARC_PINST_PICK=1` shows the ranking).

## 8. v9-pinst2 (2026-11-16): the fixed single level measured, and the nested layouts (both negative at gen-only; opt-in)

Lane v9-pinst2, branch `lane/v9-pinst` on 623b137e. CPUs 8-11,24-27, runs on CPU 11. Builds used: 1 of 2 (the second was not spent: the gen-only gate failed, below).

**Build 1: `CARC_PINST=1`, default sharing, region fix, BP 2x2, cmark.** Correct and slower.

| | cycles (G, user) | instructions (G) | `ic_cache_fill_sys` (G) | `.text` + `.carc_cold` |
|---|---:|---:|---:|---:|
| base (predecessor's run, main 493a63b8; no base binary exists on disk, so no interleave) | 349.22 | 282.206 | 36.52 | 86.54 MB |
| `CARC_PINST=1`, 3 runs | 376.55 / 374.76 / 377.60 | 278.384 (all three) | 40.14 / 40.07 / 40.14 | 23.15 + 69.87 = 93.02 MB |
| | **+7.3 %** (spread of the three 0.8 %) | -1.35 % | +9.7 % | +7.5 % |

No `fifo error` / `Invalid address` line in any run; the region-block fix holds. The stdout (62 lines, `- ` lines dropped) is **line for line identical to Verilator's reference**
(`work/BlackParrot/2x2/execute-0/cmark/_execute/stdout.log`, timestamps stripped; ticks 337116, CoreMark 11.865352). The predecessor's md5 `e1b32ed0` could **not** be reproduced: the same
`grep -v "^- " | md5sum` rule (v9-bp4's `meas.sh`) gives `e349dc2d` here, and four other hashing rules gave other values; without a base binary there is no way to tell where the difference
is. Treat "md5 equals the base's" as unverified, "equals Verilator's output" as verified. The binary is kept at `/mnt/ssd/carc-lanes/v9-pinst2/bin/p1` for an interleave.
So one level of instance structs alone is a loss, as the predecessor's 13 467-function census predicted: -1.35 % instructions (the per-field offset loads) bought +9.7 % instruction fills.

**Nesting (gen-only BP 2x2, `CARC_PINST=1`, default sharing).** Two designs, both behind `CARC_PINST_DEPTH=<n>` (default 0 = the single level, so `CARC_PINST=1` still means what build 1 measured):

1. *Indexed replicas* (commit "nested instance structs"): the first run of indexed components of the name inside a tile (`l[2].u.acc` -> struct for `l[k]`) is a nested struct type, `m<node>_<k>` fields.
2. *Scope signatures* (this commit): the scope tree of instance 0 is signed bottom-up (names of the leaves and the signatures of the child scopes); a scope whose signature occurs at least twice in the
   instance (`CARC_PINST_MINF` leaves, default 2) is a struct type of its own, wherever it sits (`fe.fifo_a`, `be.fifo_b`: no index needed); the other scopes flatten into the struct around them.
   Replicas, tiles and instances map onto each other by name (instance 0 decides).

`sshare` takes the base of any instance struct as one place (`(*sh_p0).f`), fields of the other structs named by a body are their own places.

| | shared fns | units shared | shared part before -> after | total source before sharing | crate total | distinct four-state body bytes |
|---|---:|---:|---|---:|---:|---:|
| base | 1 736 | 74 225 | 57.6 -> 37.4 MB | 557.8 MB | 527 MB | 72.2 MB |
| `PINST` single level (build 1) | 13 467 | 70 399 | 53.8 -> 35.8 MB | 548.1 MB | 520 MB | not logged |
| nesting 1 (indexed replicas) | 4 992 | 136 214 | 92.8 -> 52.1 MB | 567.5 MB | 517 MB | 43.0 MB |
| nesting 2 (scope signatures) | 3 172 | 165 708 | 118.8 -> 63.0 MB | 605.2 MB | 538 MB | 28.2 MB |

Fields moved (of 169 300 not in a region block): 134 500 (nesting 1), 112 860 (nesting 2): the type-equality filter drops a canonical field from **all** its members when one replica differs (a dead field,
another width), so more nesting moves fewer. Classes do come back (13 467 -> 4 992 -> 3 172, base 1 736) and the share of units in a shared body rises from 35 % to 78 %.
Neither reaches the brief's gate (shared part at or below 57.6 -> 37.4 MB): the shared part grows with the number of units in it, the wrappers carry `offset_of!(D0, t1.m3_2.m5_0)` paths, and the source before
sharing grows with the long access paths of the unshared text (+47 MB for nesting 2). Build 2 was **not** spent. Note for whoever picks this up: the gate itself is a poor proxy: the single level passed it
(35.8 < 37.4) and still lost 7.5 % exec text, and nesting 1 shrinks the crate total (527 -> 517 MB) while failing it. A gate that predicts text needs the shared-function count, the wrapper count and
the bytes of unshared text together (or a `size` of the built `.text`, i.e. a build).

Tests: `pinst::tests::replicas_inside_an_instance_are_a_nested_struct`; `xspec.rs::replicas_inside_replicated_tiles_are_nested_instance_structs` (`tests/sv/xspec_pinst3.sv`: 2x2 tiles of three lanes with a fifo, a memory
and unreset registers, `CARC_XB_CHECK=1`: native == interpreter with `CARC_PINST_DEPTH=1` with and without the shared bodies, with the single level, and off; the source holds `pub m1_2: D..` and `(*sh_p0).`).

**Decision: opt-in, not default-on.** Default off is byte-identical to main (the pass does nothing without `CARC_PINST=1`; the EL2 / BP 1x1 gen-only diff was not repeated, nothing in the off path changed).

**Exact next step.** The layout removes the table loads (-1.35 % instructions on the single level) but every variant so far grows the executed text or the number of classes, and the text is what costs cycles
(fills +9.7 %). To get the text under the base's: (a) build nesting 2 once (`CARC_PINST=1 CARC_PINST_DEPTH=1`, 9.5 min) and look at `size` before anything else: if `.text` + `.carc_cold` is not below 86.5 MB the
direction is closed; (b) if it is, shorten the long paths (give a nested struct a short field name, or access through the tile base pointer in the unshared text) and make the type-equality filter per
replica instead of all-or-nothing so more fields move; (c) combine with `lane/v9-bp4` (entries, uniform positions) which attacks the remaining table.
