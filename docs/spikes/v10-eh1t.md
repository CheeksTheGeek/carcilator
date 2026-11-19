# v10-eh1t: VeeR-EH1 on the tiered model: the typed cold/hot cluster cut and the entry with tainted cold bits (EH1 dhry -15.6 %, cmark_iccm -5.5 %, EH2 dhry_mt -8.6 % cycles; `CARC_TIERS=auto` now beats the LRM default on EH1)

Lane v10-eh1t (2026-11-19), branch `lane/v10-eh1t` from 982614be. Code: `crates/carc-codegen-native/src/tiers.rs` (`clus_hot`, the generated `tier_try`), tests `tests/tiers.rs` + `tests/sv/tiers_entry.sv`.
Scratch `/mnt/ssd/carc-lanes/v10-eh1t` (`bld.sh`, `meas.sh`, `chain*.sh`). Every build is the harness build (`tools/bench/rtlmeter_carc.py`, `NATIVE_ONLY=1`, `SELF_PROFILE_TRAIN=hello`, EH1/EH2/EL2
testbench substitutions as `tools/bench/v9/sweep.py`), `CARC_TIERS=auto` where tiered; Verilator = the RTLMeter `obj_dir/Vsim` of the machine (PGO-trained on `hello`). Measured on CPU 7 with 23 idle
(builds on 6 and 22), `perf stat` `cycles:u`/`instructions:u`, interleaved, min of 3. stdout md5 (without the `- ` lines) equal to Verilator's on every row.
(Cycle numbers taken while a build ran on CPU 23 were 40 % high and were discarded; instruction counts are exact.)

## 1. Measurements on main 982614be (step 1)

EH1 `default`, dhry `+iterations=300`; cmark_iccm `+iterations=4`; cmark `+iterations=2`:

| build | dhry cycles G | instr G | branch miss M | cmark_iccm cycles G | cmark cycles G |
|---|---:|---:|---:|---:|---:|
| Verilator | 2.108 (1.00) | 6.072 | 1.0 | 18.24 (1.00) | 22.5 |
| LRM default | 2.549 (1.21) | 7.307 | 7.6 | 19.33 (1.06) | 16.51 |
| `--two-state` | 2.171 (1.03) | 6.553 | 2.8 | 17.79 (0.98) | 14.97 |
| `CARC_TIERS=auto` (dual) | **2.786 (1.32)** | 7.235 | 13.7 | 19.53 (1.07) | 17.44 |
| `CARC_TIERS=auto CARC_TIER_HOT=twin` | 2.832 (1.34) | 7.208 | 14.0 | 19.63 | 17.61 |
| **new default of this lane** (auto, typed cut, entry with taint) | **2.359 (1.12)** | 6.992 | 4.4 | **18.83 (1.03)** | **15.95** |

(cmark is a case where we are already faster than Verilator in every build; it is in the table because the lane must not make it slower.)

Top-down (`perf stat -M PipelineL2`, dhry 150 iterations; retiring / frontend bandwidth / frontend latency / bad speculation / backend memory, % of slots):
Verilator 47.4 / 17.9 / 8.5 / 0.9 / 21.3; LRM 45.8 / 32.6 / 11.8 / 3.3 / 5.0; two-state 46.8 / 28.2 / 11.6 / 2.8 / 7.1; auto 42.0 / 32.8 / 15.4 / 4.4 / 4.0; new 46.1 / 28.9 / 11.3 / 2.8 / 7.3.
L2 code misses are not the story on EH1 (`ic_fill_miss` per 300 iterations: Verilator 0.2 M, two-state 0.4 M, LRM 4.3 M, auto 4.6 M, twin 10 M), the L1i misses (`ic_tag_hit_miss`, per 150 iterations: Verilator 293 M,
two-state 274 M, LRM 332 M, auto 341 M) all stream from L2: EH1 touches 390-490 KB of code lines per clock in every build, Verilator included. Text size: Verilator 1.0 MB, two-state 2.7 MB, LRM 8.8 MB, auto 11.1 MB.

## 2. Where tiered EH1 exceeded two-state (step 2)

* `CARC_TIERS=auto` was **worse than the LRM default** on EH1 (2.786 vs 2.549) although it runs 1 % fewer instructions: bad speculation 3.3 -> 4.4 %, frontend latency 11.8 -> 15.4 %, branch misses 7.6 -> 13.7 M. The cost is flat
  (cycles by class, 150 iterations, LRM -> auto: cluster walk+bodies 1.080 -> 1.120 G, clocked arms +0.04 G, plane/slow code +0.03 G, `xflip`/`tt_set` +0.02 G): no function above 7 %.
* **The cluster count is the difference to two-state.** `stat.rs::cluster_steps` gives a design with two-plane variables and X initial values 12-step clusters (`XCLUSTER_STEPS`, "a cluster that takes its slow sequence runs the
  four-state body of every unit it holds"), the two-state build 32 steps: EH1 has **1083 clusters in LRM / auto against 553 in two-state**. In tier S a cold cluster never takes the slow sequence; it runs the two-state twin,
  and every extra cluster adds a dirty test, a snapshot/compare, marks and (here) a mispredicted any-changed branch: two-state's mispredicts are 2.8 M against 13.7 M. The twin text itself is already two-state-shaped
  (`dc192_t`: plain value-plane statements, branch-free mark merge); it is the partition that is four-state-shaped. `CARC_TIER_CLUS=1` (v10-foot) cuts cold steps with their own bounds (`CARC_TIER_CMIN/CMAX` 10..64, the
  mincut cost model) and hot steps with the build's size. v10-foot measured it slower on Vortex saxpy (47 % of the steps hot) and left it opt-in; on EH1 4 % of the steps are hot (453 of 10 666; EH2 5 %).
* **Tier S was not even entered by cmark_iccm** (`G->S 0`, 478 400 evaluations in tier G: the unknown bits of `bridge.wsel` and the I-cache `parcheck.*` wires, X in that program and not in `hello`'s region, block every
  entry attempt: up to 43 cold bits). That is v10-tiers2's "profile miss" again and it also made the hello training run of the auto flow stay in tier G for 1 598 of 2 094 evaluations (now 16 of 2 094).
* Two-state vs Verilator (dhry 1.03x): unchanged from v10-eh1two (instruction count +8 %, flat profile); the extra 0.2 G cycles of this lane's tiered result over two-state are the same flat tier cost (+7 % instructions, crun dispatch).
  `CARC_DEBUG_LINES=1` line attribution was not run: the class-level split above already shows no single class above 7 %, the remaining levers were measured by v10-eh1two/v9-eh1c-post.

## 3. The two levers (generic, exact, default on under tiers)

1. **Typed cluster cut on by default** (`tiers::clus_hot`; `CARC_TIER_CLUS=0` off): hot steps (read/write an X-region variable) keep the 12-step clusters, cold steps get 10..64 and never share a cluster with hot ones.
   Gated by `CARC_TIER_CLUS_MAXHOT=<percent>` (default 25): above it the fixed cut stays (Vortex mini 47 % hot, the design v10-foot measured slower). Partitioning only changes which steps run together; it cannot change a value.
   EH1 dhry (twin-less auto build): 7.235 -> 6.999 G instr, 2.786 -> 2.439 G cycles (-12.4 %), branch misses 14.0 -> 7.9 M; clusters 1083 -> 621. Other settings, same build, dhry cycles / instr:
   fixed 32 for every step (`CARC_CLUSTER=32`) 2.581 / 7.650; cold 24..128 2.612 / 8.034; cold 32..64 2.470 / 7.516; cold 6..32 2.696 / 7.056; cold 10..40 with hot 2..12 2.550 / 7.134: the default 10..64 is the best of the six.
2. **Entry into tier S with a few tainted cold bits** (the generated `tier_try`; `CARC_TIER_ENTRY_MAX=<n>`, default 256, 0 = the old rule): v10-local made every twin a dispatch entity with its own dependency counter
   (`tt_set`), so a cold bit that is unknown for good only demotes the twins that fold it. The entry (the only global switch left) still demanded every cold bit clear. Now the tainted bits (at most 256) are entered into
   the taint tables at entry (`tt_set(.., true)` per bit, exactly what a store of that bit in tier S would have done), the counters/mask start consistent and `tier_verify` (every `CARC_XB_CHECK`) checks them.
   cmark_iccm: `G->S 0` -> 1, 478 384 of 478 400 evaluations in S (3 tainted bits, 0 demoted dispatches), 19.53 -> 18.83 G (-3.6 % over auto, -5.5 % over auto in the same session). dhry also gains because the
   entry no longer waits for the start-up to settle: 2.475 -> 2.359 G (-4.7 %) on top of the cut.

## 4. Result (all rows: tiered auto build before = main, after = this branch; stdout md5 equal to before and to Verilator)

| test | Verilator cycles G | before | after | change |
|---|---:|---:|---:|---:|
| EH1 dhry 300 | 2.108 | 2.796 | **2.359** | **-15.6 %** (LRM default 2.549: -7.5 %) |
| EH1 cmark_iccm 4 | 18.24 | 19.92 | **18.83** | -5.5 % |
| EH1 cmark 2 | 22.5 | 17.65 | **15.95** | -9.7 % |
| EH2 dhry_mt 1500 | 31.67 | 32.71 | **29.90** | -8.6 % (0.94x Verilator) |
| EL2 dhry 3000 | 31.69 | 22.25 | **21.29** | -4.3 % |
| E902 cmark 2 (no typed cut: no recorded region) | 10.80 | 7.616 | 7.539 | -1.0 % (noise) |
| BlackParrot 1x1 cmark | 13.89 | 17.94 | 18.01 | +0.4 % (noise) |
| Vortex mini saxpy 1 (typed cut gated off: 47 % hot; entry only) | 26.91 | 36.74 | 36.39 | -0.9 % (noise); md5 equal to before (Verilator prints none of the documented X-assertion lines) |

Instructions: EH1 dhry 7.235 -> 6.992 G, cmark_iccm 58.23 -> 57.14, EH2 dhry_mt 81.41 -> 81.68 (+0.3 %: the gain there is IPC), EL2 65.10 -> 65.02, E902/BP equal.
EH1 dhry is still 1.12x Verilator (two-state 1.03x); cmark_iccm is 1.03x; every other row here is below Verilator.

## 5. Tests and checks

* `tests/tiers.rs::tier_s_is_entered_while_a_cold_variable_stays_unknown` (`tiers_entry.sv`: a register that is X for the whole run feeds a cold chain, a merge and a register; regions `allcold` and `hot:cnt`, forced switches
  (fuzz seeds 1-3, X and 0 initial values), hot twins on and off; native == interpreter with `CARC_XB_CHECK=1`; tier S entered with the unknown bit present and never left; negative control `CARC_TIER_ENTRY_MAX=0`: never entered).
  `a_fused_local_does_not_keep_the_unknown_bit_of_the_start_up` and its mutation control now run under the old entry rule (they prove the stale-bit fix, which the new entry no longer needs to be seen).
* `cargo test --release -p carc-codegen-native --test tiers`: 24 tests (23 + 1 ignored helper) pass (two were adapted as above); every tiers test now also runs the typed cut.
* fmt, `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean.
* xspec corpus under `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1` (one run, 4 909 s): **237 passed, 16 failed, 2 ignored** (the same counts as v10-local). No native != interpreter
  divergence anywhere. The 16 are source-shape tests that count guards, shared bodies or arm copies, and mutation reducers that sabotage a rule and expect a different output. One of them is new with this lane:
  `a_rescan_that_clears_without_looking_fails_the_wide_ram_reducer` ("breaking the `blind` rule changed nothing": both outputs are correct, the entered tier S with the unknown bit demotes the path that the sabotage broke; passes with
  `CARC_TIER_ENTRY_MAX=0 CARC_TIER_CLUS=0`), the same class as the four mutation reducers v10-local lists. `the_entry_tick_of_an_array_reader_is_inline_and_made_by_the_wrapper_of_a_shared_body` fails identically with
  `CARC_TIER_ENTRY_MAX=0 CARC_TIER_CLUS=0` (not caused by this lane).

## 6. Not done

* EH1 dhry stays 1.12x Verilator on the tiered default: the remaining gap to two-state (+7 % instructions, 2.36 vs 2.17 G) is the flat tier cost (dispatch bit tests in 621 clusters, `crun_t` 12 %, `dc_x`/`u_f_t` tier-G code
  still run); the entry cap of 256 and the 25 % gate are single measured points, not tuned per design.
* No `CARC_DEBUG_LINES` line attribution (section 2); the executed-bytes (LBR) census was not repeated.
