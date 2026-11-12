# v9-xfoot: the executed code footprint of EL2 at the LRM default

Base 7d5559c6 (= lane/v9-xdcx). VeeR-EL2 `dhry +iterations=100`, TRST-fixed testbench `work2` of v8-xlive (read only), native-only, `--x-initial` unset (the LRM default). Every number is a free rebuild
of the generated crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build -p n_top` with `-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true`). Counts (`instructions:u`,
`ic_cache_fill_*:u`, `branch-misses:u`, LBR lines) are `perf stat`/`perf record` on CPU 27 (Zen 4). **Cycles are `cycles:u`, minimum of 15 interleaved runs, Verilator 5.053 two-state (`Vsim` of RTLMeter, 1.08 MB of text)
re-measured in the same set.** The host carried a load average of 40-64 for most of the lane (SMT siblings of CPUs 24-31 and the L2 they share belong to other lanes); the quiet windows (load 15) are the
sets quoted as results, and where a median is quoted it is the median of the same interleaved set (it is what a loaded host sees). stdout of every run is the base's (md5 f07dfcb0 of the EL2 output without the
finish line, 95466345 of E902 cmark).

## Result

**The target (EL2 at the LRM default below 1.0x of Verilator two-state cycles) is not met, and nothing in this lane moves the minimum cycles by more than the noise (+-1 %):** base 1.7818-1.8004 G (1.135x-1.151x of
Verilator, two sets), final 1.7890-1.8017 G (1.144x-1.148x). The exact delta to the target is -0.22 G cycles (-12.5 %). Two profile-free static rules land, both default-on for big designs, both with a reducer:

1. **The whole text on huge pages, deterministically** (`hugetext::plan`, `-z max-page-size=0x200000` in the generated `build.rs`): L1 instruction-TLB misses 9.8 M -> 0.0005 M per run (E902: 10.4 M -> 24 K). It explains the
   `bp_l1_tlb_fetch_hit.if2m` variance of the brief (section 4). Cycles: inside the noise (-0.6 % in one quiet set, +0.5 % in another).
2. **The cold generated functions in a section of their own** (`coldsec.rs`: `dc<N>_x` 3.1 MB, `u<d>_<u>_s` 2.8 MB, `.carc_cold`): `ic_cache_fill_sys` median 27.2 -> 18.3 M and 23.1 -> 18.1 M (two quiet sets), median cycles
   -2.1 % and -0.8 % (-3 % to -7 % in the loaded sets of the lane); minimum cycles -0.6 % and +1.1 %: **not a result at the minimum**, a modest one under load.

What the lane establishes instead (sections 1-3): the default executes 949 KB of 64-byte lines against 247 KB for Verilator (453 KB for our own two-state build); only 14 KB of it runs in every evaluation, and
**405 KB of it (48 %) runs less than once in ten evaluations**. Those rarely used lines are 7 % of the instruction fetches, the same 7 % that is served from beyond L2 (`ic_cache_fill_sys`, 25 M of 375 M
L1i fills): the L2 holds the frequent code and loses the rare one. `ic_cache_fill_sys` falls off a cliff with the footprint (table 1: 0.1 M at 453 KB, 6-9 M at 873 KB, 16-27 M at 949 KB), and
about 23 cycles per fill (regression over 30 runs, corr 0.89, confounded by the sibling's load) would put the floor at 1.3-1.4 G cycles (0.85x-0.9x) if the fills were gone. No static rule found here removes
footprint at that scale (section 5).

## 1. Step 1: the footprint, measured

Method. `perf record -j any,u -e ex_ret_brn_tkn:u -c 10007` (LBR v2, 16 branches per sample, 16 000 samples per run) of the binary under `setarch -R` and `CARC_NO_HUGE_TEXT=1` (perf cannot name the remapped text; the
layout is the same); every LBR block is a range of executed bytes (`tools/bench/lbr_lines.py`: 64-byte lines; `lbr_granules.py` + `lbr_classes.py` + `lbr_rates.py`: 16-byte granules of a
`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` build, classified by symbol class and by the generated source text at the frame's column or by the runtime file of an inlined frame). The visit counts are
sampled, so "executed" misses lines that run a few times in a run; both sides of every comparison are sampled the same way (blocks per run: 236 000-244 000).

### 1.1 Executed code, our builds and Verilator

| build (EL2 dhry +iterations=100) | text of the `r-x` segment | executed lines (64 B) | lines of 99 % of the line visits | instr:u | L1i fills from L2 (`ic_cache_fill_l2`) | `ic_cache_fill_sys` min / median of 15 | branch misses (min) |
|---|---:|---:|---:|---:|---:|---:|---:|
| Verilator two-state | 0.98 MB | 3 946 (**247 KB**) | 3 239 (202 KB) | 4.248 G | 263 M | 0.1-0.5 / 0.1-0.7 M (0.43-0.47 M in the brief's loaded runs) | 1.6-1.9 M |
| ours `--two-state` | 2.39 MB | 7 243 (453 KB) | 5 729 (358 KB) | 3.626 G | 225 M | 0.1 / 0.1-0.2 M (1.8 M in a loaded run) | 0.9 M |
| ours x0 (`--x-initial 0`) | 9.75 MB | 13 974 (873 KB) | 11 340 (709 KB) | 4.636 G | 315-326 M | 5.1-6.7 / 6.6-9.1 M | 2.0 M |
| **ours LRM default** (base) | 9.80 MB | 15 179 (**949 KB**) | 12 196 (762 KB) | 4.516 G | 364-375 M | 14.5-16.0 / 23.1-27.2 M | 4.3 M |
| ours LRM default, final | 9.82 MB | 15 200 (950 KB) | 12 260 (766 KB) | 4.516 G | 371-372 M | 16.2-16.8 / 18.1-18.3 M | 4.3 M |

The default has 3.8x Verilator's executed footprint and 2.1x our own two-state build's. L1i fills (one line per 12 instructions for ours, 16 for Verilator's 247 KB loop-free-in-effect code) are 35-42 % more than
Verilator's, and **none of that is the difference**: both stream a few hundred KB from the L2 per evaluation. The difference is the fills that miss the L2. Instruction bytes: Verilator 4.58 bytes per
instruction over its whole text (235 075 instructions), the default about 5.

### 1.2 By class (default, base, 848 KB of 16-byte granules; text of the class in brackets)

| class (text) | executed KB | of which (KB): unit logic / cluster marks / `quad` guards and X loads / `track` snapshots and diffs / flag accumulation / no source line | share of `ic_cache_fill_sys` samples (IP at overflow, skid to the cluster entry) |
|---|---:|---|---:|
| `dw<N>` dirty walks with the cluster functions inlined (1 120 KB) | 371 | 212 / 54 / 30 / 26.5 / 18 / 19 | 45.9 % |
| `dc<N>_x` slow sequences (3 107 KB) | 130 | 71 (the units' fast bodies a second time) / - / 32 / 2.6 / 2 / 12.6 | 12.3 % |
| `u<d>_<u>_s` four-state bodies (2 840 KB) | 91 (+13 in other `_s`) | plane arithmetic 45, inlined std 46 | 8.6 % |
| `dc<N>` not inlined (181 KB) | 76 | 41.5 / 10.6 / 5.5 / 5.6 / 4.4 / 1.3 | 11.5 % |
| `crun<N>` clocked group runners (725 KB) | 68 | 20.6 / 14.7 / 12 / 0.3 / - / 2.8 (+ unit calls 10.5, guards 4.8) | 7.4 % |
| `u<d>_<u>_f` not inlined (85 KB) | 33 | 29 / - / 2.4 / - / - / 1.1 | 1.9 % |
| other (the rest of the text, 683 KB: runtime, std, `xflip`, `_x`, `_f` helpers) | 79 | | 9 % |

Totals: unit logic about 390 KB (46 %, of which 71 KB is a second copy inside `dc<N>_x`), the per-cluster machinery (marks 80, `quad` 79, `track` 35, flags 24, no source line 37) about 255 KB (30 %), the four-state
bodies 104 KB (12 %). **No single item is large**: the hot (99 % of visits) 713 KB is spread over 3 750 functions (the top 10 are 26 %, the top 100 45 %, the top 400 70 %); `xbc` call sites, the largest generated
helper, are 16.6 KB. The labelled-block units (`'uN: {`, 163 KB of the executed bytes) are in 6 230 distinct shapes of 12 930 blocks (62 % of the blocks in shapes that occur twice or more, field numbers normalised):
sharing the executed copies of a shape would save 56 KB of those 163 KB; there is no shared-function form in the generated code (the design is one flattened definition, 18 744 units, 9 071 distinct bodies: v6-codesize), and
a body parametrised by a base offset would turn every field access into a computed address.

### 1.3 How often the lines run: the footprint is mostly rare code

Executions per evaluation (visits x 10 007 / 15 / 98 352 evaluations; the period is the sampling period, the evaluations are 2 x the 49 176 simulated cycles of the run; an estimate, shown as a shape):

| rate per evaluation | >= 1 | 0.3-1 | 0.1-0.3 | 0.03-0.1 | 0.01-0.03 | < 0.01 |
|---|---:|---:|---:|---:|---:|---:|
| executed KB | 14 | 210 | 219 | 184 | 142 | 79 |
| share of the line visits | 16.2 % | 53.8 % | 22.6 % | 5.5 % | 1.5 % | 0.3 % |

The lines below 0.1 per evaluation are 405 KB (48 % of the executed bytes: `dw` 154, `dc_x` 82, `_s` 59, other 46, `crun` 33, `dc` 20, `u0_f` 9) and 7.3 % of the line visits. That is the share of
the L1i fills that comes from beyond the L2 (25 M of 375 M = 6.7 %): **the L2 keeps what runs every evaluation or every few, and loses the rarely running clusters' lines, each use of which is a miss to the L3.**
Verilator evaluates all of its code in every evaluation; it has no rare lines. The activity-driven structure (a cluster runs only when an input changed: 15 % of the 1 224 clusters per evaluation) is the
cause and the benefit at the same time.

Set conflicts make it sharper. With the text on 2 MB pages (the physical index bits equal the virtual ones) the executed lines per L2 set (2 048 sets, 8 ways) are: mean 7.5, standard deviation 2.4, **33 % of the sets above 8**
(29 % after the cold section); the lines that run at least every ten evaluations are 4.0 per set (maximum 10-11, 0-1 % of the sets above 8). A set with more than 8 live lines thrashes under LRU; the data
(L1d fills from L2: 52 M against Verilator's 1 M) and the SMT sibling's lines are on top. Equalising the lines per set is a layout problem that needs the lines' hotness (section 5).

### 1.4 `ic_cache_fill_sys` against cycles

Thirty runs of one binary on CPUs 24-31 under a load of 40+ (the sibling's pressure on the shared L2 and L3 varies from run to run): cycles = 1 355 M + 23.0 M per million fills (correlation 0.89). Adding the branch misses and
decoder redirects to the regression moves the weight to the branch misses (sys 4.1, branch-miss 220): the two are confounded and the slope is a bound, not a measurement. The cycle gap of the default to
Verilator is 0.22 G, the 16-27 M fills times 23 cycles are 0.4-0.6 G: most of the fills' latency is hidden, and the part that is not is what is left. v8-front measured 40 cycles per beyond-L2 fill on BlackParrot.

### 1.5 The `if2m` variance of the brief (explained)

`CARC_HUGE_TEXT_LOG=1` on 10 runs of the base binary: the replaced window is 6 291 456 or 8 388 608 bytes. The binary is a PIE loaded at a 4 KB-granular random address, the part of its 9.8 MB text that is 2 MB-aligned is 6 or 8 MB
(`Ok(...)` in the log), and the hottest code is in the first two megabytes of the text (the first MB holds 39 % of the line visits, the second 14 %): with an 8 MB window the head is on huge pages half of the time. The
`bp_l1_tlb_fetch_hit.if2m:u` count follows (28-57 M with a 6-8 MB window, 0.6-1.2 M in runs where it did not), and so do the L1 iTLB misses (9.8 M per run in the base, 18 M without the remap). With the
whole text on huge pages (`AnonHugePages` 12 288 kB, window 12 582 912 bytes in every run) the L1 iTLB misses are 0.0005 M. (The `if2m` counter itself stays small in the final build: the hits of a 2 MB page are counted
in `if4k` by the hardware here (357 M of `if4k` against 0.6-4 M of `if2m` with 8 MB of huge text in the process's `smaps`); use `bp_l1_tlb_miss_l2_tlb_hit` as the iTLB measure.)

## 2. What landed

| # | rule (switches) | what | EL2 default | other designs | reducer |
|---|---|---|---|---|---|
| 1 | whole text on huge pages (`CARC_NO_TEXT_ALIGN=1` off, `CARC_TEXT_ALIGN_MIN=<bytes>` threshold, default 4 MB of generated source; `CARC_NO_HUGE_TEXT=1` off) | the generated `build.rs` links with `-z max-page-size=0x200000`: the kernel loads the image at a 2 MB boundary and the `r-x` segment starts 2 MB after the read-only one; `hugetext::remap` widens its window over the holes on both sides (`plan`: only where no other mapping intersects) and calls `MADV_COLLAPSE` when the faults gave 4 KB pages | L1 iTLB misses 9.8 M -> 0.0005 M; window 12 MB in every run; min cycles -0.6 % / +0.5 % (noise) | E902 (counts, rule 1 alone): iTLB misses 10.4 M -> 24 K, instructions equal; two-state, x0: same code, link layout changes; BlackParrot: not run | `a_big_design_is_linked_with_two_megabyte_segment_alignment` (xspec; red with `CARC_NO_TEXT_ALIGN=1`), `the_window_is_widened_over_holes_and_not_over_neighbours` (hugetext tests) |
| 2 | cold functions in `.carc_cold` (`CARC_NO_COLD_SECTION=1` off, `CARC_COLD_SECTION_MIN=<bytes>`) | `#[unsafe(link_section = ".carc_cold")]` on every `dc<N>_x` and `u<d>_<u>_s` of a big design (a text pass before the crate split, `coldsec.rs`; ELF only); the linker puts the orphan section after `.text`, the cluster code is contiguous | `ic_cache_fill_sys` median -33 % / -22 % (27.2 -> 18.3 M, 23.1 -> 18.1 M), median cycles -2.1 % / -0.8 %, min cycles -0.6 % / +1.1 % | E902 (both rules, +iterations=2, min of 7): 37.9526 G -> 37.9516 G instructions, 13.9314 -> 13.9508 G cycles (+0.14 %, noise); x0: n = 30 min 1.5789 -> 1.5879 G (+0.6 %), median 1.6088 -> 1.6074 G; two-state and BlackParrot: no such functions, generated code unchanged | `the_cold_functions_of_a_big_design_get_a_section_of_their_own` (xspec; red with `CARC_NO_COLD_SECTION=1`), `coldsec::tests` |

## 3. Measured and not kept

| experiment | result |
|---|---|
| xs crates (`_s` bodies) at `opt-level = "s"` instead of 1 | text -1.6 %, **instructions +36 %** (6.13 G): the `_s` bodies depend on LLVM inlining the plane arithmetic |
| whole design at `-C opt-level=s` | text 9.1 MB (-17 %), instructions 6.48 G (+43 %), branch misses 77 M |
| software prefetch (`prefetcht1`, two lines) of the code of the next dirty cluster of the walk word, clusters not inlined (`CARC_NO_DC_INLINE=1` + a function-address table) | `ic_cache_fill_sys` 25-31 M -> 34 M (no reduction), instructions 4.661 G -> 4.803 G: the next dirty cluster in the word is not what misses (fills are spread over the cluster bodies: `dw` 46 %, `dc_x` 12 %, `dc` 12 %, `_s` 9 %, `crun` 7 %) |
| `GLIBC_TUNABLES=glibc.malloc.hugetlb=1` (data on huge pages) | no effect: the state is a 3.5 MB `.bss`, not malloc memory (`smaps`); the data's dTLB misses are 0.15 M anyway |
| `CARC_XFLOOR_PROBE=noxo` (unsound ablation: no unknown-plane compare of the non-epilogue outputs, the code `xld`/`xne` of the slow sequences) | -0.3 % instructions; min cycles -1.0 % against the final in the quiet set (1.7836 against 1.8017 G), median -1.1 %; a first noisy set had shown -3.6 %: the dc_x snapshot and compare code is not a lever |
| dc_x only in the cold section (without the `_s` bodies) | median cycles -3 % in the loaded sets, `ic_cache_fill_sys` median 28.2 -> 20.5 M; the full rule is 1-3 points better in the same sets |

## 4. Why the target is not met, and what would be needed

The two-state build of the same flattened design runs 0.708x of Verilator at 3.63 G instructions; the default needs 4.52 G and runs at IPC 2.5 instead of 3.3. x0 (no persistent X, 32-step clusters) is at 1.009x
(1.5789 G against 1.5637 G, quiet set). The cycles between the default and x0 are the front end (`no_ops_from_frontend` 5.0 G slots against 4.0 G) and the beyond-L2 fills; the footprint cliff (table 1.1) says
that **a footprint of about 450-500 KB gives no fills and 870-950 KB gives 6-27 M**, so the default is on the steep part, and any cut that moves a few tens of KB of hot lines moves the fills a lot
(x0, 76 KB smaller, has a third to a half of them). What was found shows no such cut that is profile-free:

* the machinery (marks, snapshots, guards, flags: 250 KB) is 30 % of the executed lines but every item is 3-8 % of that (section 1.2) and most are shared with x0 and two-state (v8-xlayout section 4, v9-xdcx section 3: hints,
  branch-free marks, table dispatch, tail duplication all neutral);
* the unit logic (390 KB) is the design: Verilator's whole text is smaller than our unit logic alone, because it shares one function per module between all instances and evaluates everything in every evaluation, while the
  flattened per-instance code is 9 071 distinct bodies in 18 744 units;
* the rare code (405 KB at < 0.1 per evaluation) is the code of rarely active clusters, which only a profile can name (v8-xlive recall 0.53, precision 0.04 for the static cone).

## 5. What is left, ranked

1. **Layout by line hotness (set colouring).** With the text on 2 MB pages every code line's L2 set is its virtual address (bits 6-16): 29-33 % of the 2 048 sets hold more than 8 executed lines (mean 7.5), the frequent lines
   4.0 per set. Packing the hot lines evenly (and the rare ones into the sets with room) removes the conflict part of the fills without removing a line. It needs a profile (PGO is 1.0x for exactly this reason); a
   static proxy for "rarely active cluster" is the missing piece. The tools are `tools/bench/lbr_*.py`.
2. **Shared code across identical instances**: the executed copies of repeated labelled units are 34 % of those units' bytes (56 of 163 KB); the whole flattened design has 9 071 distinct bodies in 18 744 units. A form with a
   per-instance base (units as functions of a field-offset table) would cut the hot footprint by an estimate of 10-15 % (extrapolated from the labelled units) at the cost of an address computation per access. Not attempted.
3. **A smaller four-state slow path for the rarely slow clusters**: `dc_x` + `_s` + inlined `_s` frames are 234 KB executed (28 %), 141 KB of it at < 0.1 per evaluation; the 553 clusters without an always-X guard variable run it
   in 2.5 % of their runs (v8-xlive). A compact form (a loop over plane limbs instead of the inlined arithmetic) shrinks the footprint and costs instructions only in the rare runs; `opt-level = "s"` is not that (section 3).
4. Cold-by-name functions beyond the two families (`icochunk_N`, `setchunk_N`, `icoloop`: 380 KB of run-once text between the hot code): a few hundred KB of text, no executed lines; expected under 1 %.
5. `branch-misses`: 4.3 M against Verilator's 1.6-1.9 M (x0 2.0 M, two-state 0.9 M); the attribution is v9-xdcx's (`dw` 43 %, `dc_x`+`_s` 27 %, `dc` 10 %, `crun` 10 %); no new rule here.

## 6. Verification

* Gates (final tree 9c6f5423 = the code of 36acf23c, formatting only):
  * `tests/xspec.rs` with `CARC_XB_CHECK=1`: **126 passed, 0 failed, 2 ignored** (the two new reducers included); `cargo test --release --no-fail-fast -p carc-codegen-native` with `CARC_XB_CHECK=1`: **697 passed,
    0 failed, 4 ignored**; `carcilator-rt`: 123 passed, 0 failed, 1 ignored (the new `plan` test included). Each new reducer is red with its switch (`CARC_NO_TEXT_ALIGN=1`: "a big design is not linked with 2 MB segment
    alignment"; `CARC_NO_COLD_SECTION=1`: "not every cold function is marked").
  * Scheduling-filter regress (401 tests), native and interpreter, with and without `CARC_REGRESS_LRM=1`, base 7d5559c6 run once: pass counts 258 / 290 (native LRM / compat) and 248 / 274 (interpreter LRM /
    compat); the final binary: the same, **0 pass->fail, 0 fail->pass** in all four configs.
  * `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings`: clean. `cargo fmt --all --check`: the first gate run
    failed on the formatting of my new test (fixed in 9c6f5423), clean after.
  * NOT RUN: `carc-schedule` tests (the crate is untouched); BlackParrot run (below); `--two-state` and x0 regress (the generated Rust of two-state is unchanged and x0 differs only by the section attribute lines).

* The final EL2 binary: `.carc_cold` is a section of the same `R E` segment as `.text` (`readelf -SW`: `.text` 3.6 MB at 0x3303c0, `.carc_cold` 6.3 MB at 0x699120; one `LOAD` of 9.8 MB), so `hugetext` replaces both:
  `CARC_HUGE_TEXT_LOG=1` says `Ok(12582912)`.
* x0, stated as measured: minimum cycles 1.5789 -> 1.5879 G (+0.6 %, n = 30 over two sets), median 1.6088 -> 1.6074 G (-0.1 %), `ic_cache_fill_sys` median 9.1 -> 6.6 M, instructions equal. "No worse"
  holds for the counts and the median, not for the minimum, which is inside the noise (+-1 %) in the wrong direction.
* Builds: 0 harness builds; every number is a free rebuild of a generated crate of one generator output (EL2: base, no-huge-text, line-tables, x0, two-state, final, the opt-level and no-inline and prefetch and noxo
  variants, the two cold-section prototypes; E902: base, rule 1, final; BlackParrot two-state: base, rule 1, final). **BlackParrot was NOT RUN**: in this scratch the BlackParrot `dhry` binary of the *base* (7d5559c6) and the final one both do not finish in 40 s with `+iterations=1`
  (empty stdout, 50 % CPU) where v8-xlive's ran 5 s at a8de2158 with `+iterations=1500`; identical behaviour, so it is not caused by this lane, cause undetermined (not chased; the integrator should check the BlackParrot run at HEAD). The
  generated Rust is identical to the base's; the link differs (`-z max-page-size=0x200000`: the remap window grows from 2 MB to the whole text), `Cargo.toml`/`build.rs` differ.
* Generated code: EL2 two-state, BlackParrot 1x1 two-state: Rust identical to the base, only `Cargo.toml` (`build = "build.rs"`) and the new `build.rs`; EL2 default, x0, E902: that plus the attribute line before every `dc<N>_x` and
  `u<d>_<u>_s` (the crate split moves items between modules because the bytes changed, the text of the items is the same).
* Generated-crate build cost (clean build of the generated crate, compiler `instructions:u` of the whole `cargo build`, load 14-17): EL2 default 972.71 G -> 970.60 G (-0.2 %), wall 83.3 -> 83.0 s;
  E902 848.02 G -> 847.78 G (-0.03 %), wall 81.0 -> 80.3 s. (Only attribute lines and a `build.rs` are added; the crate split moves items between modules.)
* Tooling kept out of the repository (scratch under /mnt/ssd/carc-lanes/v9-xfoot, deleted at hand-back): `ab.sh`/`abx.sh` + `ab.py` (interleaved runs, min/median), `stat.sh`, `genbx.sh`, `chain*.sh`.
