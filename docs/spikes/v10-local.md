# v10-local: local (per-twin) demotion instead of a global deopt: EH2 dhry_mt 1.118x -> 1.048x of Verilator (0 deopts), BlackParrot and Vortex unchanged

Lane v10-local (2026-11-18), branch `lane/v10-local` from 722af472. Code: `crates/carc-codegen-native/src/tiers.rs` (the recorder of twin dependencies, the dispatch, the runtime), two one-line edits in `tiers_hot.rs`, one hook in `stat.rs` (`xb_check`).
Tests: `tests/tiers.rs` (15), `tests/sv/tiers_local.sv`, `tiers::tests::each_twin_depends_on_the_cold_bits_it_folds`. Scratch `/mnt/ssd/carc-lanes/v10-local` (`bld.sh`, `bld2.sh`, `cmp.sh`, `meas.sh`, `sum.py`, `ms.py`).

## 1. Result (twin builds, `CARC_TIERS=1 CARC_TIER_HOT=twin`, region = the `hello` recording, same binary otherwise; CPU 15 with 31 idle, 4 interleaved runs, minimum)

| test | Verilator | base (722af472) | local demotion | change | deopts base -> local | taint events |
|---|---:|---:|---:|---:|---|---:|
| EH2 `dhry_mt` +iterations=1500, cycles G | 31.34 | 35.05 (1.118x) | **32.84 (1.048x)** | **-6.3 %** | 1 895 / 300 it -> 0 | 76 573 / 300 it |
| EH2 `dhry` +iterations=1500, cycles G | 27.01 | 24.59 (0.911x) | **23.15 (0.857x)** | **-5.8 %** | 1 865 -> 0 | 80 535 / 300 it |
| BlackParrot 1x1 cmark, cycles G | | 17.744 | 17.714 | -0.2 % | 75 -> 0 | 163 |
| Vortex mini saxpy, cycles G | | 32.06 | 32.18 | +0.4 % (noise) | 0 -> 0 | 0 |

Instructions: dhry_mt 84.14 -> 81.64 G, dhry 59.30 -> 56.74 G, BlackParrot 46.65 -> 46.99, Vortex 67.62 -> 67.94 (+0.5 %, the dispatch load). Branch misses and `ic_fill_miss` of EH2 fall with the time spent in tier G (dhry_mt ic_fill_miss 2.27 -> 1.81 G).
The v10-eh2t reference with a `dhry`-recorded region (the region that has no miss) was 32.70 G / 1.047x (`dhry_mt`) and 0.874x (`dhry`): the local scheme with the `hello` region reaches the same speed (1.048x / 0.857x) without knowing the program.
stdout equal to the base build's on all four (md5: EH2 equal to Verilator's modulo the `$finish` source path, BlackParrot `9d8249c6`, Vortex `8066e12a`, as in v10-fine); `G->S 1 / S->G deopt 0` everywhere, tier S 99.5 % of the static evaluations on EH2 (the 1 008 evaluations in G are the start-up).

## 2. The model

v10-eh2t: on EH2 the region misses 19 variables (the DCCM load-data register and the 18 variables behind it). Six times per Dhrystone loop the first load puts X into them for about 17 cycles and every time the WHOLE design left tier S (37 % of the run time in tier G, 31 % slower per evaluation).

Now there is no unforced S -> G switch:

* A **twin** (cold cluster twin `dc<N>_t`, a changed arm of `crun<W>_t`, a commit twin `ccm<W>_t`, the folded shadow initialisation of `static_eval`) is tier G's text with guards of cold bits turned into constants. The text pass **records the cold bits each twin's constants assume clear**: `subst`, `subst_nb`, `mask_fold`, `drop_cold_nx` add them to the scope of the twin being made (the whole bitmap word of a folded `s.xb[W]` / `xbw` / `s.nb[W]`, the (byte, mask) set of a folded `s.cx[K]`, a folded `xbc(s, B)`, a dropped `nx` copy); a callee twin's bits are merged into every caller (memo hits included).
* Every twin is a **dispatch entity**: a cluster is its own number, arms / commits / the initialisation are numbered after the clusters (cap `ENTCAP = 8192`; past it the twin depends on every cold bit). The generator emits the table bit -> entities (`DEPO`/`DEPL`, CSR) and `HOT0M`, the mask bits of the entities that depend on every cold bit (the hot-cluster / hot-arm twins of `tiers_hot`/`tiers_arm`, whose FOLD / WC / checked-store reasoning the recorder does not follow).
* Run time: `s.ttb` = taint bitmap of the cold bits (taint = `xb | nb`), `s.tdc[e]` = number of tainted bits of entity `e`, `s.tdk[e >> 6] >> (e & 63)` = "entity e is demoted" (counter != 0), `s.tdc0` = number of tainted bits (the hot twins' condition). Every change of an unknown-plane bit already goes through `xflip` (hook), every change of the shadow-X bit of a cold target through the checked `nbp`; both call `tt_set`, which updates exactly the entities that depend on the bit and raises/clears their mask bits on the 0 <-> 1 transitions. **The state is exact after every store; nothing is queued.**
* Dispatch is **one load and a bit test** (the same cost class as the old `s.tdeopt` test): a cluster is `if s.tdk[W] & BIT != 0 { dcN(s,k) } else { dcN_t(s,k) }` (the table form `DT<W>[b]` tests `(s.tdk[W] >> b) & 1`: the entity of entry b of word W is cluster 64W+b), an arm of `crun<W>_t` is its twin text or, demoted, tier G's own arm through the G `crun<W>` with `fw` = the arm's bit, the commit and the shadow initialisation test their bit next to `s.tier_s`. A demoted twin is tier G's text, exact for any bitmap state. When the unknown bit leaves, the counter returns to 0, the mask bit clears and the very next dispatch runs the twin again: **re-promotion needs no quiescent point**.
* Transitivity is free: a demoted cluster runs G text, whose `xbp` stores taint what it writes, which demotes their readers in turn.
* Still global: the entry G -> S (`tier_try`: every cold bit clear; unchanged) and the fuzzer's forced S -> G.

## 3. Exactness: the invariant per twin instead of per design

Before: "every cold variable is X-free while S code runs". Now, per twin T:

> **I(T): every cold bit in D(T) has `xb = 0` and `nb = 0` whenever T runs.**

* D(T) is the set recorded in section 2. A twin is tier G's text plus constants; it differs from G's only where a constant stands, and a constant stands for a bit of D(T); text that was not folded stays a real test of an exact bitmap.
* The mask bit of T is set exactly while some bit of D(T) is tainted. `tier_verify` (run by every `CARC_XB_CHECK` check) recomputes the taint bitmap from `xb | nb`, every counter from the dependency table, the global count and the mask, and asserts equality (the corpus runs it at every check).
* Two writers change the taint of a cold bit: `xflip` (every change of `xb`; exact in both tiers) and `nbp` (every `nb_put` of a cold bit, rewritten by `check_nb_put`; hot bits keep the plain call). Both call `tt_set`.
* The dispatch tests the mask bit immediately before choosing the text, so T runs only when I(T) holds at its entry. During T's run a bit of D(T) can only become tainted by a store inside T or the code it calls: a cold twin cannot make X (a cluster or arm whose text can make an unknown bit, `can_x`, is never twinned with constants), and a hot twin (entity depends on every bit) keeps the existing rule that the storing cluster finishes in its checked-store code (`if ux != 0 || s.tdc0 != 0`, a superset of the old `s.tdeopt`).
* Otherwise the text that runs is tier G's, exact for every state. Each twin evaluation is therefore either G's text or G's text with constants equal to the true values of their bits. The old argument is the special case in which every counter is 0.

The four cases of the brief: (a) a cold variable going X demotes exactly the twins whose D(T) holds its bit (`each_twin_depends_on_the_cold_bits_it_folds` checks the table: byte 0 -> `dc0`, byte 2 -> `dc1`, the counter set of `dc2`, nothing else; the granularity is the bitmap word a fold names, an over-approximation that costs locality, never exactness); (b) transitive: the demoted twin runs G text and taints what it writes; (c) re-promotion: the counter returns to 0 with the last tainted bit; (d) X reaching a variable read by a still-promoted twin demotes it before it runs: the demotion is part of the store (`xflip`/`nbp`) and every later dispatch reads the mask.

## 4. The experiments that led to this form (BlackParrot cmark / Vortex saxpy / EH2 dhry_mt, same-session minima)

The first version (counters `Vec<u32>`, dispatch `if s.tdc[id] != 0`, 1 load + length check) was exact and fast on EH2 but slower elsewhere:

| dispatch form | BlackParrot (base 17.74) | Vortex (base 31.9) | EH2 dhry_mt (base 34-35) |
|---|---:|---:|---:|
| counter `Vec` | 18.18 (+2.8 %, +2.9 % instr) | 33.27 (+4.6 %) | 33.2 (1.052x) |
| counter in an inline `[u32; 8192]` of the state struct | **20.06 (+13 %, +17 % instr)** | 32.59 (+2.2 %) | |
| counter `Box<[u32; 8192]>` | 17.84 (+0.6 %) | 32.98 (+3.4 %) | |
| scalar `tdc0 != 0 &&` in front of the `Box` counter | 17.69 (0 %) | 32.26 (+0.2 %) | **38.1 (1.20x, +11 %)**: branch misses x2 (0.188 G), ic fills +35 % |
| **bit mask `tdk` (final)** | **17.71 (-0.2 %)** | **32.18 (+0.4 %)** | **32.84 (1.048x, -6.3 %)** |

* An inline 32 KB array in the state struct made BlackParrot execute 17 % more instructions (the struct layout moved hot fields; `perf` showed the plane-unit and `xflip` paths executing more, not memcpy). Do not put big arrays in `D`; the mask is 1 KB.
* Two dependent tests per dispatch (`tdc0` then a counter) beat the single-load forms on BlackParrot/Vortex but cost 11 % on EH2, where the taint windows are 37 % of the time and the second test is data dependent: the form that matches the old flag (one load, one bit test per dispatch) is the only one that was neutral on all three.
* The first attempt to keep a pending flag and process events at safe points was dropped on paper: `xflip` has the state and `nbp` can be given its disjoint fields, so the counters can be exact at every store, which removes the flag from the dispatch.

## 5. Tests

* `tests/tiers.rs`, 15 tests, all green (native == interpreter, `CARC_XB_CHECK=1` with `tier_verify`, X and 0 initial values, fuzz seeds 1-3, regions `allcold`, `hot:h`, `rand:4`, `rand:9`, `allhot`; hot twins on and off): the routes of design section 4 (hot cluster store, NBA commit, hot arm shadow-X bit, out-of-range read, division by zero, force, mid-cluster store, mid-arm store, re-entry). `route()` now requires tier S entered, taint events >= 1 and **no unforced S -> G switch**.
* `a_cold_variable_going_unknown_demotes_its_readers_and_they_are_promoted_again` (`tests/sv/tiers_local.sv`: a comb chain `a -> b -> c`, a register `q` fed by `b`, a register `r` fed by `q` whose arm is promoted at its dispatch and must be demoted when `q` turns X one cycle later, an unrelated chain `u -> v`; X comes and goes every 8 cycles): transitive demotion, re-promotion, X into a promoted arm's input, demoted dispatches > 0.
* The fuzzer (`CARC_TIER_FUZZ`) now forces random demotions at 1 of 8 dispatches (tier G's text is always valid) besides the forced S -> G / G -> S switches, so every twin is exercised in both texts at arbitrary points.
* `tiers::tests::each_twin_depends_on_the_cold_bits_it_folds`, `twins_and_dispatch` (the dispatch text, the dependency tables), `nb_put_of_a_cold_bit_is_checked`.
* xspec corpus under `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1 CARC_TIER_CLUSTER=4 CARC_TIER_FLOW=seqcomb`: **237 passed, 16 failed, 2 ignored** (2 630 s). No output divergence (native != interpreter) anywhere; the 16 are the source-shape tests that count guards, shared bodies or arm copies (12 as in v10-carm section 3, plus `level_events_on_array_elements_run_once_per_change`: "the switch no longer restores the unguarded cluster") and the 4 mutation reducers that sabotage a rule and expect a different output (`without_the_epilogue_the_cluster_reducer_fails`, `without_the_outputs_in_the_guard_the_clean_reducer_fails`, `without_the_counters_rising_the_cluster_reducers_fail`, `without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails`: left == right, both correct, "the reducer cannot see the defect": the twins and the demotion make the sabotaged path unreachable under these knobs, as in v10-eh2t). `cargo fmt --all --check` and `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` are clean; `cargo test --release -p carc-codegen-native --test tiers`: 15 passed, 1 ignored; lib `tiers::`: 22 passed.

## 6. Not done / limits

* Granularity: a fold names a whole bitmap word (8 or 64 variables), so X in one variable demotes every twin that folds that word, not only the readers of the variable. The measured EH2 run is within 0.1 % of the build with the `dhry`-recorded region (1.048x against 1.047x), so on this design the word granularity is not the limit; a masked-read analysis would make the sets exact per bit.
* The hot twins (`CARC_TIER_HOT=twin`, ids = every cold bit) run G text while ANY cold bit is tainted. On EH2 they are 22 hot arm twins and the hot clusters; a per-variable dependency record of `tiers_hot`'s FOLD/WC would localise them too.
* The shadow initialisation is one entity: any tainted cold NBA target runs its G text (every clock group). Splitting it per clock group is the next local step if a design keeps a cold NBA target unknown for long.
* Entry G -> S still needs every cold bit clear: a design that starts with a cold X that never clears never enters tier S (unchanged).

## 7. Integration with main 3ae04c3c (v10-m4, v10-arms2, v10-div, v10-foot)

* `tier_deopt` / `tier_on` / `s.tdeopt` / `s.tpos` are gone (local demotion replaces the unforced S -> G). v10-m4's re-entry hysteresis lived only in `tier_deopt` (it read `s.tenter`, set by `tier_try`), so it is moot: the only S -> G left is the fuzzer's forced switch, which re-enters through `tier_try` with the plain `tnext` back-off (`CARC_TIER_EVERY` pins it in the tests). `tenter` was removed. The `CARC_TIERS=auto` flow and the dual default hot form are untouched (they do not depend on the deopt).
* `xflip_hook` under `CARC_TIER_DUMP` (v10-div's `CARC_XTRACE`) prefixes the trace call to the local-demotion hook text instead of the old `tdeopt` text.
* v10-arms2's `INLINE_OK` / `arm_inlined` and `CARC_TIER_ARMINL`, v10-div's fused-local clean and v10-foot's strip are kept as merged; their stats lines sit beside `dep_ids` / `dep_pairs`.
