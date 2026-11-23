# The cost of exact X: every idea, with its exactness argument and the measurements behind it (2026-11-22)

Context: `docs/spikes/v11-analysis.md` (all measurements), `docs/bench/rtlmeter-2026-11-22.md` (scoreboard). The remaining losses to
two-state Verilator (BlackParrot 1.26-1.50, Vortex 1.41-1.58, Servant 1.06-1.15, EH1 cmark_iccm 1.01 / dhry 1.07) are the cost of
computing exact X at run time; our own two-state builds tie or beat Verilator on the same designs (BlackParrot 0.84-0.87, EH1
0.96-1.01). LRM compliance costs nothing measurable.

## What a run costs today (measured)

* A cluster runs as a whole when its dirty bit is set; a guard tests the X-present bits of everything it reads; any X sends the whole
  cluster down its slow sequence.
* The slow sequence snapshots the unknown planes of the cluster's outputs, runs every unit through a per-unit guard (`_qn` + `_qx`
  calls for units with an X input, the fast body otherwise), compares the planes, and sets the change flags that wake readers.
* BlackParrot dhry: 16 % of 955 M cluster runs are slow; ~565 extra instructions per slow run vs ~150 for a fast run; half of the
  instructions in the out-of-line slow sequences are vector moves and SIMD compares of wide planes; 36 % of slow runs change nothing.
* Servant cmark: 51 % of runs slow, 23.5 % of those change nothing.
* Vortex, BlackParrot: also front-end bound (L2 instruction misses 138x Verilator's on Vortex), from the size of the code.

## Constraints every idea must keep

1. Exact LRM four-state semantics at every observable point ($display/$strobe/$monitor, ===, case, conditions, ports, VPI, DPI,
   traces, assertions).
2. The change flags: a reader must be woken when any plane of what it reads changed (removing them is unsound: 17x slower, wrong output).
3. No reliance on the benchmark (training on `hello` only), no per-design tuning by hand.

## The ideas

### A. Smaller wake units for X logic

A cluster is a scheduling unit chosen for two-state cost (fusion, change detection amortised over many units). For X-heavy logic the
same grouping makes one X input drag every unit of the cluster through the slow sequence's per-unit guard, snapshot and compare.
Split clusters so that the units that read a given X source sit together and the rest stay in clusters that never go slow.
- Exactness: scheduling only; every unit still runs when an input changed.
- Data needed: per slow cluster run, the share of its units that take their four-state body (`CARC_XSPEC_STATS` per-unit counts against
  `CARC_XCL_STATS` cluster counts). If most units of a slow run are fast, A is the lever.
- Existing machinery: the typed cold/hot cluster cut of the tiered build (capped at 25 % hot), `mincut` segmentation, `fuse::activity_order`.

### B. Cheaper slow runs

The same flags with less work per slow run:
- plane operations fused into the cluster text like the value path (no `_qn` / `_qx` calls, the compiler merges plane loads);
- a snapshot only of the outputs whose writers can take a four-state body in this run (a per-output "written by a four-state body"
  bit set by the unit's dispatch), the compare only for those;
- outputs written only by plane-closed units keep the existing write-time flags (`_qc`).
- Exactness: the same flags are set for the same plane changes; a skipped compare is one whose plane no four-state body wrote, and a
  fast body's store of a known value clears the plane through the existing `XS` path, which already flags.
- Data needed: instructions per slow run per cluster (clusters out of line, `CARC_DW_FFS_MIN=0`, `perf` per symbol against run counts).
- Prior negative result: compare-at-every-whole-store measured dearer on BlackParrot (`xq.rs`); B is a per-run mask, not that.

### C. Masked-X early exit per unit

Many slow runs change nothing (36 % BlackParrot) because the moved input is masked (a one-hot mux whose select for it is 0, an enable
that is 0). A unit whose inputs that can reach its output did not change can skip its four-state body.
- Exactness: a unit is a pure function of its inputs; if no input changed since its last run, its outputs are the same. The change
  marks per input variable exist (`dm`/`cm` words, the region snapshots); a per-unit "inputs changed" test is a mask test.
- Data needed: per unit, the share of slow-sequence runs whose own inputs did not change (an extension of the counters above).
- Risk: the per-unit test costs a branch per unit; worth it only where the four-state body is expensive.

### D. Byte-granular X summaries for wide payloads

BlackParrot's and Vortex's X is in wide payloads (crossbar data ~192 bits, cache lines) and is unknown in whole bytes. A per-byte
X-summary (one bit per byte) instead of a full bit plane shrinks plane moves and compares by up to 8x on those variables, and a
summary of zero proves a payload X-free with one test.
- Exactness: the full plane stays the truth for any bit-level consumer; the summary is a cache of "which bytes have any unknown bit".
- Cost: a representation change in the two-plane emitter; after A-C.

### E. Footprint of the X machinery

Two tiers, dual paths and slow sequences roughly double the code; Vortex and BlackParrot are L2-bound on it. Put tier-G functions,
`_s`/`_qn`/`_qx` bodies and slow sequences in cold sections (separate crates or link sections) so tier S's hot pages hold no X code.
B's fusion also shrinks the slow code.
- Exactness: layout only.

### F. Constant-X folding (built: the recorder part; generator part not built)

Recorder `F` records (1de0ad55) mark scalars X in every bit at every sample. Folding them as constants in tier S would remove only
14 % of BlackParrot's slow runs (the other 86 % involve partly-X, changing values). Kept as data, not pursued.

### G. Static observability (not pursued)

Skipping X planes the design can never observe is exact, but in CPUs nearly every data path reaches a decision (FP register file ->
FP pipe -> compare -> branch), so a static analysis would mark almost everything observed. The X is dropped by dynamic valid bits,
which C handles.

### H. Hot form choice (measured; at most ~10 %)

twin / dual / mix per cluster: BlackParrot best with mix or twin, EH1 with dual, Vortex mixed by test. A chooser from training
statistics does not separate them (`hello` does not represent the benchmarks: EH1 289 of 1083 clusters on opposite sides of 50 %
dirty). Leave the default (dual) until A-C change the costs.

### I. Rejected by measurement

Dropping the X-change flags (unsound, 17x slower), BOLT on top of PGO (+2-4 %), late sharing of four-state bodies (0 / +2 %),
X-free start (+34 %), final-window region (+22 %), unconditional clusters (-1..-3 %), mark-always without change detection (+9 %),
per-unit range guards in the dual form (no effect: already guarded per unit).

## Order

1. Measure A and B's shares (the per-unit counter run, the per-cluster instruction split).
2. Build the larger of A / B behind a switch; exact (interpreter equality on the xspec suite with `CARC_XB_CHECK=1`, the tier suite);
   measure on BlackParrot, Servant, Vortex, EH1 against the clean scoreboard.
3. C on the clusters A/B leave expensive.
4. E (footprint), then D.
