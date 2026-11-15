# v9-calperf: Caliptra at 3.2-3.4x Verilator's instructions (LRM default four-state): 1.76-1.92x after the fix

Lane `v9-calperf` (2026-11-15), base main 35bc9eb1, CPUs 8-11,24-27 (measurements on CPU 11, 27 idle). Scratch `/mnt/ssd/carc-lanes/v9-calperf`.
Workload: RTLMeter `Caliptra:default`, harness `rtlmeter_carc.py` (`NATIVE_ONLY=1`, which passes `--legacy-random-stream --no-lrm-strict`), the five tests the harness lists, Verilator 5.053 `Vsim` from the same work dir.
**Builds: 4 harness builds of Caliptra** (`def` = base LRM default, `x0` = `RTLMETER_COMPAT=x0`, `two` = `RTLMETER_COMPAT=two-state`, `fix` = this lane's code), plus six free `CARC_GEN_ONLY=1` generations (Caliptra before/after, Servant serv and VeeR-EL2 with and without the rule). The two census knobs of the brief (`CARC_XCL_STATS`, `CARC_XCENSUS`) need an instrumented build of their own, a fifth build: not run, see section 2.

## 1. Four-state tax or base code quality (hello, harness command line)

| variant | instructions:u | / Verilator | cycles:u (min of 3) | / Verilator | branch misses (min of 3) |
|---|---:|---:|---:|---:|---:|
| Verilator 5.053 | 18.397 G | 1.00 | 12.09 G | 1.00 | 124.5 M |
| ours `--two-state` | 19.343 G | **1.05** | 10.87 G | 0.90 | 91.6 M |
| ours `--x-initial 0` | 60.85 G | 3.31 | 31.45 G | 2.60 | 169.5 M |
| ours LRM default | 62.13 G | **3.38** | 31.64 G | 2.62 | 170.7 M |
| ours LRM default + this lane | 35.37 G | 1.92 | 22.80 G | 1.89 | 162.3 M |

The base code is as good as Verilator's (two-state 1.05x instructions, fewer cycles). The whole gap is the four-state representation of **dynamic code**, not the persistent X: `--x-initial 0` removes only 2 % of the instructions
(1.3 G of 62.1 G), where BlackParrot's initial X cost 35 % (v9-bp4s). Caliptra has almost no persistent X in the hot path; `dc<N>_x` + `_s` slow sequences are 1.1 % of the instructions.

## 2. Where the 43 G of tax is (hello, `perf record -c 4000000 -e instructions:u`, every sample 4 M instructions)

| class | LRM default | x0 | two-state | LRM default + fix |
|---|---:|---:|---:|---:|
| `BitVec::sel` | **13.85 G (22.3 %)** | 12.08 G | 0.20 G | 1.08 G |
| `SmallVec` `Index`/`IndexMut` (out of line, the limb accesses of `sel`) | **5.21 G (8.4 %)** | 5.47 G | - | small |
| `BitVec::from_planes` | 1.77 G | 1.49 G | 0.33 G | 1.46 G |
| libc (malloc/free/memcpy/memset) | 16.8 G (27 %) | | | 10.4 G (29 %) |
| `crun` clocked arms | 4.93 G | 9.55 G | 2.26 G | 5.02 G |
| `proc` (the `p<N>` event-kernel process functions) | 2.90 G | 3.15 G | 2.00 G | 2.04 G |
| total | 62.12 G | 60.88 G | 19.23 G | 35.35 G |

Call graph (dwarf, 100 M period): `ops::extract` is **34.6 % inclusive** (`BitVec::sel` 33 % inclusive), reached from `run_thread`/`run_batch` of the event kernel (`run_thread` is 43 % inclusive): the threads are the concurrent
assertions of `caliptra_top_sva.sv` (`kv_hmac_tag_*: assert property (@(posedge clk) disable iff (..) ant |-> KEY_ENTRY[wr][dword].data.value == ...)` in generate loops, 118 `assert` statements in that file, one thread each). A thread evaluates the whole
consequent at every clock edge, antecedent true or not.

### Cause 1 (fixed): a wide four-state variable read into a `BitVec`, then windowed by `BitVec::sel`

The thread reads a 12 818-bit key-vault bus (326 sites; 13 923-, 5 993-, 3 188-bit buses elsewhere), and selects `[2 +: 12288]` (the struct member `KEY_ENTRY`) and then 512 bits at a variable offset and 32 bits of those:

```
v30 = bvq_wide(12818, &qpack::<402>(qv, qx)).clone();       // 2 x 201 limbs copied twice, 2 allocations
v32 = ops::extract(&v30, Some(2), 12288, 12288, true);      // 192 limbs x 2 planes, a limb index call per access
v37 = Qn::<L<8>,512>::from_bv(&ops::extract(&v32, v36.index(true), 512, 512, true));
```

The window copies alone are tens of thousands of instructions per evaluation (an estimate from the limb counts); the `extract` subtree is 21.5 G = 4.4 M instructions per simulated cycle (4 870 cycles). The two-state build does not pay it: a two-state wide field is read in place by the lazy windows of `body.rs` (`lazy_wide`, `lazy_win`,
`extract_words`); the four-state counterpart existed only in the static four-state bodies (`plan_qsel`), not in the event-driven (`body.rs`) path, and the lazy read analysis (`lazy_reads`) is off in any body that suspends.

### Cause 2 (not fixed): libc copies of wide state in the clocked commit arms: 10.4 G = 29 % of what is left

After the fix `libc` is 29 % of the instructions; its callers (dwarf, first frame in generated or runtime code): `ccm96`, `ccm41`, `ccm97`, `ccm24` (the clocked-arm commits) 37 of 172 samples, `crun100`/`crun99` 27, `stq_wide`
(`BitVec` -> planes stores) 7, `RawVec::try_allocate_in` 10, `spc_0` 5. These are `memcpy`/`memset` of wide registers and arrays in the clocked machine (`crun` itself is 5.0 G, 2.2x the two-state build's 2.26 G).

### Cause 3 (not fixed): `BitVec` locals of wide dynamic code

`from_planes` 1.46 G, `BitVec::zero` 0.61 G, `from_u64` 0.4 G, the 20 reads that still end in `bvq_wide(..).clone()` and the 1 054 `Qn::from_bv(&ops::extract(..))` constants selects (the initial blocks and other
bodies that never take the lazy path), `notify_now`/`push_run` of the kernel. Flat: no item above 1.5 G.

`CARC_XCL_STATS`/`CARC_XCENSUS` were not run: they are generation-time instruments of a build of their own (a fifth Caliptra build, over the budget of four), and the variant table already answers what they are for (x0 is 2 % below the
default, the slow sequences are 1.1 % of the instructions).

## 3. The fix (default on): block-local windows on the planes, `CARC_NO_LAZY_QWIN=1` off

* `body.rs` `qlazy_reads` (new): in a body that suspends (or not), a whole read of a split wide four-state variable (`w.sd.v<N>`, width over `MAX_QUAD`, not forced) whose every use is an `Extract` of the **same block**, with no op
  that can change a variable (write, call, system task, trigger, ...) between the read and the last select, is not built. The selects of it that are only selected from in turn are windows; the final select reads the planes in place:
  `qsel_wide_pl(&w.sd.qv<N>, &w.sd.qx<N>, qw, base + l, width)` when the composed select lies in every window, else the exact `ops::extract` chain of the old code (selects past a window read X, LRM 11.5.1). LRM: a select of a vector is the bits of it
  (or X outside, 11.5.1), the same value whether it is made from the variable now or from a copy taken a few operations before it with no store between.
* `carcilator-rt`: `qsel_wide_pl` builds its `BitVec` in place (no limb `Vec`s); `BitVec::sel` copies over the limb slices (the `SmallVec` indexing of the old loop stayed an out-of-line call per access: 8.4 % of the instructions). Both
  help every wide select, not only these.
* Not touched: the static four-state bodies (already windowed), forced variables (their read has a merge and does not match the plain form), `asyn`/frame bodies.

Generated code (Caliptra, `CARC_GEN_ONLY=1`, before -> after): `ops::extract(&v..)` 2 313 -> 1 065, `bvq_wide(..qpack..).clone()` reads 762 -> 20, 934 windows (`qsel_wide_pl(&w.sd.`).

**Identity on EL2 and Servant serv** (`CARC_GEN_ONLY=1`, rule on vs `CARC_NO_LAZY_QWIN=1`, `diff -r` of the generated workspaces): the sources are byte-identical (only the package-name hash of `Cargo.toml` differs: VeeR-EL2 default 45 MB,
Servant serv 816 KB), so no short test is needed. The dynamic bodies of those designs have no such wide four-state variable.

## 4. Caliptra:default, before / after (all five tests)

`perf stat -e instructions:u,cycles:u,task-clock`, one test run alone on CPU 11 (27 idle, the xspec run and clippy of this lane on 8-10,24-26), ours `def` and `fix` three times, Verilator once (hello three times). Instructions
are exact to 4-5 digits (three runs equal), cycles are the min of 3. stdout of `fix` equals `def` byte for byte in every run (15 of 15) and every test prints `TESTCASE PASSED`; against Verilator the four known lines differ
(v9-calip, `$urandom_range` stream), unchanged.

| test | ours G insn before -> after | change | Verilator G insn | ratio before -> after | ours G cyc (min 3) before -> after | change | Verilator G cyc | ratio before -> after |
|---|---|---:|---:|---|---|---:|---:|---|
| hello | 62.13 -> 35.37 | -43.1 % | 18.40 | 3.38x -> **1.92x** | 31.64 -> 22.80 | -27.9 % | 12.09 | 2.62x -> 1.89x |
| hmac | 891.60 -> 490.87 | -44.9 % | 276.92 | 3.22x -> **1.77x** | 464.93 -> 333.41 | -28.3 % | 183.93 | 2.53x -> 1.81x |
| sha3 | 1130.57 -> 621.82 | -45.0 % | 350.12 | 3.23x -> **1.78x** | 594.80 -> 422.86 | -28.9 % | 232.87 | 2.55x -> 1.82x |
| trng | 1443.03 -> 794.18 | -45.0 % | 450.54 | 3.20x -> **1.76x** | 769.36 -> 530.81 | -31.0 % | 296.08 | 2.60x -> 1.79x |
| mlkem | 3720.32 -> 2107.99 | -43.3 % | 1112.26 | 3.34x -> **1.90x** | 2031.16 -> 1494.76 | -26.4 % | 758.97 | 2.68x -> 1.97x |

(Seconds, task-clock min of 3: hello 8.9 -> 6.5 vs Verilator 3.3; hmac 127 -> 91 vs 50; sha3 162 -> 116 vs 63; trng 210 -> 145 vs 81; mlkem 554 -> 408 vs 209.)

Instructions 1.76-1.92x and cycles 1.79-1.97x Verilator, from 3.2-3.4x and 2.5-2.7x. The target of 1.0x is not met: cause 2 and 3 are what is left (the clocked commits' libc copies 10.4 G, `crun` 5.0 G).

## 5. Reducer and gates

* `crates/carc-codegen-native/tests/sv/xspec_qwin.sv` + `xspec.rs::selects_of_a_wide_four_state_variable_read_the_planes_in_place`: a 12 818-bit packed struct and bus written by clocked logic, read by concurrent assertions in a generate loop
  (member at bit 2, variable index, 32 bits of it), by an `always @(negedge clk)` process (variable-offset selects, selects past the member and past the bus, whole copy), with X and Z in both; native == interpreter with `CARC_XB_CHECK=1`;
  the source holds `qsel_wide_pl(&w.sd.` with the rule and none with `CARC_NO_LAZY_QWIN=1` (red without the rule).
* `cargo fmt --all`; `cargo clippy -p carc-codegen-native -p carcilator-rt --all-targets --release -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 213 passed, 0 failed, 2 ignored;
  `cargo test --release -p carcilator-rt`: all pass (80 unit + the integration tests). No regression suites run (SPEED OVERRIDE).

## 6. Next lane

1. The clocked commit arms (`ccm<N>`) and `crun99/100`: which wide registers/arrays they copy per edge (`memcpy` 10.4 G); a dirty-bit or in-place write of the planes instead of a whole copy.
2. The 20 remaining `bvq_wide(..).clone()` reads, `from_planes` (1.46 G): reads of wide variables in bodies the block-local rule does not cover (a read used across blocks, or by a non-select).
3. Concurrent assertions evaluate the consequent when the antecedent is false (every edge, 118 threads): a short-circuit of the consequent behind the antecedent (the reads are side-effect free) would remove the work instead of making it cheaper; not looked at here.
