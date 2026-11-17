# v9-xfield: X-present tracking finer than one bit per variable

Lane v9-xfield (2026-11-13), branch `lane/v9-xfield` from 652c938f (= integ/v87). CPUs 0-1,16-17, scratch `/mnt/ssd/carc-lanes/v9-xfield`. Counts are `instructions:u` / `branch-misses:u` (`perf stat`, one run: they do not move run to run
beyond the layout noise of branch misses), cycles are `cycles:u`, min / median of 11 interleaved runs on CPU 0 (CPU 1 had another lane's 2-hour EH2 run on it, CPU 16 idle), noisy. Models: the RTLMeter harness flow
(`rtlmeter_carc.py`, LRM defaults, `CARC_GEN_ONLY=1` generator output, then `cargo build -p n_top` with the flags of a real split-crate build); stdout of every pair is byte-identical.

## 1. Step 1: how many slow runs are "X the reader does not read"?

Instruments (this lane, generation-time `CARC_XCL_STATS=1` + `CARC_XCENSUS=1`, runtime `CARC_RT_STATS=1`): `XCLRD <cluster> <var> <lo-hi,..|W>` (the bits of the variable the cluster's units read: the narrowed read sets of
`carc_analyze` (`Unit::reads_narrow`, constant part selects and struct fields), `W` = whole variable), `XCLSET <cluster> <n> <vars>` (per cluster, how often each *set* of variables fired together in a slow run: a run becomes fast only if
every one that fired is refinable), `XCMASK <var> <limbs>` (the unknown plane of every X-present variable, OR-ed over the steady-state samples: `CARC_XC_FROM=<sample>`, `CARC_XC_EVERY=<k>`). `tools`: the join is a 40-line script
(slow runs of the second run minus the first = the steady-state slope; a fired variable is "disjoint" when no X bit of its mask lies in the cluster's read ranges).

| design, run | slow runs (slope) | all fired vars disjoint | blocked: read part overlaps X | blocked: cluster reads the whole var (incl. clean outputs) | blocked: array / unsampled |
|---|---:|---:|---:|---:|---:|
| OpenPiton 1x1 dhry, 60 -> 120 iterations | 975 896 (16.3 k / iteration) | **29.6 %** | 52.5 % | 10.0 % | 7.9 % |
| BlackParrot 1x1 cmark, 1 -> 2 iterations | 45.76 M | **58.7 %** | 27.0 % | 12.0 % | 2.4 % |
| Vortex mini saxpy, whole run (union over reset too: conservative) | 196.2 M | 0.0 % | 77.2 % | 3.6 % | 19.2 % |

The count is a bound on what a finer guard can win (a fast run still costs its body, and a "clean output" test is counted as a whole-variable read here, which the rule below does better). OpenPiton: the `dcache_req_i_t` port arrays
(`address_tag` X, `data_req` known), BlackParrot: the `bsg_encode_one_hot` `v` wires (a 1 024-bit variable that twelve units store 3-4 bits of: the *output* is partly X for ever) and the register-file read cones. Vortex: its
slow runs are the FPU pipes, which read the X (the reader really sees it), so the bound is 0 there and the rule cannot win much.

## 2. The rule (default on, `CARC_NO_XFIELD=1` off at generation time)

Not extra X-present bits (they would need every writer of a variable, 15 k lines of emitter, to keep one bit per read range) but the plane itself: for a variable a cluster reads, and for an output it stores in part ("clean outputs"),
the guard tests the unknown plane over the bits the cluster's steps read or write, `s.qx<v> & MASK` (limbs for a wide plane), in place of the one X-present bit of the whole variable. LRM 6.8 / 11.4: a result is X only where an
operand bit it depends on is X or Z; a store of known bits into a plane that is zero over the stored bits leaves the whole plane as it was, so a clean output needs no more. The test reads the planes, so it can never say "known"
while a read or stored bit holds X or Z, whatever the bitmap says (nothing to keep in step: `CARC_XB_CHECK=1` has no refined bit to verify, and the bitmap and its counters are untouched).

* Ranges (`stat.rs xf_ranges`): per variable, the union over the cluster's steps of the narrowed read sets and the write intervals of the analysis (dynamic selects give the interval of their static prefix: a superset). A step that
  is not a unit of the top instance, a unit that reads the whole variable (or the narrowed set is absent: `CARC_NO_SLICE_MARKS=1`), a variable the fast bodies mark but that is not a clean output, a variable stored whole on every path
  (`dset`) or kept in a local: no refinement.
* Shape (`FastCl::xf`): the guard is `if <counter of the bitmap bits of every variable it names> != 0 { <the remaining bit tests> | <plane tests> } else { 0 }`: while no variable of the cluster is X (the common case everywhere
  but the persistent-X designs) it is the same one counter load as before; only when one is X do the plane tests decide, and then a cluster whose X sits outside its read and stored bits takes its fast branch.
  (A first version OR-ed the plane tests unconditionally: BlackParrot +0.6 %, E902 +0.8 %, because a plane test per variable costs more than the merged bitmap bit. The gate removed that.)
* Reducer (`tests/xspec.rs field_grain_guards_test_the_read_bits_of_the_unknown_plane`, `tests/sv/xfield.sv`, one cluster per step): a packed struct with a never-written `tag`, a vector whose upper half is never written and whose
  written half turns X in some cycles (bit 5), a 96-bit variable read in one limb, a comb output that stores a struct field. Native equals the interpreter with `CARC_XB_CHECK=1`; the source holds plane-masked tests, none with
  `CARC_NO_XFIELD=1` (same output); the unsafe variant `CARC_XFIELD_UNSAFE=lowbit` (only the lowest bit of a range is tested: a "range bit" cleared wrongly) loses the X of bit 5, so the output differs from the interpreter's.

## 3. Measurements (instructions:u, v87 base = `CARC_NO_XFIELD=1` against the rule; Verilator 5.053 two-state)

| workload | base | with the rule | change | Verilator | with the rule / Verilator | branch misses (min of the 11 interleaved runs, whole run) base -> rule |
|---|---:|---:|---:|---:|---:|---|
| BlackParrot cmark 1 iteration | 79.317 G | **64.304 G** | **-18.9 %** | 40.586 G | 1.58x (was 1.95x) | 531 M -> 394 M |
| OpenPiton dhry, per iteration (slope 60 -> 120) | 71.50 M | **69.80 M** | **-2.4 %** | 54.30 M | 1.29x (was 1.32x) | 16.7 M -> 16.9 M (dhry 60) |
| Vortex mini saxpy +iterations=3 | 308.040 G | **300.482 G** | **-2.45 %** | 228.749 G | 1.31x (was 1.35x) | 3.124 G -> 3.140 G |
| XuanTie-E902 cmark 2 iterations | 30.430 G | 30.392 G | -0.12 % | 30.209 G | 1.006x | 21.3 M -> 20.7 M |
| VeeR-EL2 dhry 100 (TRST-fixed `work2`, with fix 4755e99c) | 3.9997 G | 3.9768 G | -0.57 % | 4.247 G | 0.94x | 4.06 M -> 4.05 M |

Cycles (`cycles:u`, min / median of 11 interleaved runs on CPU 0, rule / base; noisy, the host was loaded by other lanes):

| workload | base min / median | rule min / median | min ratio | median ratio |
|---|---:|---:|---:|---:|
| BlackParrot cmark 1 | 58.076 / 58.383 G | 45.368 / 46.920 G | **0.781** | 0.804 |
| OpenPiton dhry 60 iterations (whole run) | 3.249 / 3.319 G | 3.202 / 3.292 G | 0.986 | 0.992 |
| Vortex mini saxpy 3 | 292.450 / 295.264 G | 288.831 / 292.415 G | 0.988 | 0.990 |
| XuanTie-E902 cmark 2 | 11.627 / 11.832 G | 11.487 / 11.702 G | 0.988 | 0.989 |
| VeeR-EL2 dhry 100 (with 4755e99c) | 1.587 / 1.596 G | 1.597 / 1.607 G | 1.006 | 1.007 |

Only BlackParrot is far outside the noise; EL2 is the one design whose cycles are not below the base (+0.6 % min, +0.7 % median, with 0.66 % fewer instructions: a layout effect of the added guard text, as in v9-xslow).

stdout of every pair identical (md5 of the whole stdout). (The single count runs of the first measurements ran beside builds on the SMT sibling and are not the branch-miss figures; the table gives the clean interleaved ones.)

### EL2 and the base's non-convergence

The base integ/v87 (EL2 `default`, TRST-fixed `work2`, LRM default) stopped with `DIDNOTCONVERGE` at `ifc.dma_stall`: v9-xslow's fast-arm change flag (`xq.rs`). The coordinator's fix 4755e99c (lane v9-conv) is cherry-pointed into this branch (17a12bac) and the EL2 numbers above were re-measured with it, change flags on both sides:
dhry 100 3.9997 G -> 3.9768 G (-0.57 %), cycles min 1.5874 -> 1.5971 G (+0.6 %, median +0.7 %: layout noise), branch misses 4.06 M -> 4.05 M, stdout identical (and equal to the `CARC_NO_XCHG=1` runs earlier). Before the cherry-pick only the
rule's build converged (3.977 G), because its settle loop no longer went through the slow sequence.

## 4. Gates

fmt; clippy -D warnings; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native`: see the hand-back.

## 5. Lane v9-xfield2: field-grain entry tests of the unit wrappers (2026-11-16, from 511c078a)

Rule (default on, `CARC_NO_XF2=1` or `CARC_NO_XFIELD=1` off at generation time): the entry guard of a dual unit wrapper `u<N>` tests, for a top variable with a never-written bit outside the unit's
narrowed read ranges (`unit_reads_of`, same gate `xf_pays` as the cluster rule), `if <bitmap bit> != 0 { qx & MASK } else { 0 }` instead of the whole-variable bit. Exact by LRM 6.8 / 11.4 as for clusters; the plane
is read, so it cannot say "known" while a read bit is X. The recorded `DualRec::tests` stay bit tests (cluster fast branches refine over their own union); `DualRec::wtests` carry the wrapper's tests and are used by the
slow-sequence `xq_guard`, plain cluster guards and clocked-arm guards (the guards that stand for the unit's own entry). Reducer: `unit_wrappers_test_the_read_bits_of_the_unknown_plane` (`xfield.sv`, `CARC_NO_XCLUSTER=1`,
native == interpreter with `CARC_XB_CHECK=1`; `CARC_XF2_UNSAFE=lowbit` loses the X of bit 5).

BlackParrot 1x1 cmark 1 it (`CARC_XSPEC_STATS=3` + `CARC_RT_STATS=1 CARC_XSPEC_ALL=1`): slow wrapper runs 90.73 M -> 51.57 M; with a known output 27.00 M -> 21.70 M. Instructions 55.014 G -> 50.309 G (-8.55 %), cycles min 29.17 -> 27.34 G (-6.3 %),
stdout identical. What is left (top: `ptw.count_r`, `l1_lrsc.load_reserved_*_r`, `command.dirty_*`, `clints.data_li`, `frf_rs1/3`) are whole-variable reads of registers that are X outright: X dominance (v9-xdom), not read-bit.

Not better: Vortex mini saxpy 3 it: instructions -0.01 %, cycles +1.8 % (layout; slow runs 237.82 M -> 237.83 M, the gate admits nothing useful there: the X sits in bits that some unit writes). `CARC_XFIELD_ALL=1` (no write gate)
drops Vortex slow runs to 180 M and instructions -1.56 % / cycles -2.0 %, but v9-xfgate measured the ungated rule +6 % cycles on EH1 hiperf, so it stays off. EL2 dhry 100: instr +0.09 %, cycles +1.2 % (3 runs), E902 cmark: 0.0 % / -0.4 %,
EH1 dhry 3000: -0.12 % / +0.2 %, Servant qerv dhry: identical instructions. All stdout identical (md5) to the rule off.
