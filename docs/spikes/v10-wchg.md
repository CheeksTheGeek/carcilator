# v10-wchg: wide-variable change detection on Vortex: census, three negative experiments, no code landed

Lane v10-wchg (2026-11-18), branch `lane/v10-wchg` from cd2146f4. Result: **no lever that wins; nothing committed except this note.** Handed back after three negative experiments
(rule of the lane brief). All numbers: Vortex mini saxpy `+iterations=1`, CPU 5, perf `:u`, default LRM build unless stated, trained on `hello`.

## 1. Census (default LRM build, `CARC_PROF_WIDECHG`, one saxpy iteration)

| kind | sites | runs M | changed M | runs x bytes G |
|---|---:|---:|---:|---:|
| block (<= 128-bit variables, 16-64 B) | 885 | 126.9 | 68.7 (54 %) | 2.19 |
| whole value, no pieces (`ne_all`) | 421 | 108.8 | 55.8 (51 %) | 5.39 |
| whole, `self_remark` (end compare) | 159 | 15.2 | 6.3 | 0.05 |
| narrowed ranges (`ne_range` on the written part) | 79 + 5 | 18.4 | 9.5 | 1.0 |
| slice pieces, byte compare | 319 | 26.8 | 18.7 (70 %) | 1.28 |
| slice pieces, byte mask (`diff_t`) | 284 | 37.4 | 16.3 (44 %) | 1.59 |

About 207 M wide compare runs per iteration (plus 127 M block compares). Whole-value sizes of the value plane: 122 sites of 256 bit (36.6 M runs, 64 % changed), 25 of 384, 39 of 1024, 20 of 1152-1280.
The change rate is high (45-70 %), so most compares do find a change and "skip when unchanged" ideas have little to gain. Sites that never ran in the saxpy run: 58 blocks, 80 + 95 pieces.
The writers are out-of-line unit calls (`u0_N_s(s)`), not fused text: the existing store-time scanner (`widechg.rs`, `CARC_WRITE_CHG=1`) finds no store to rewrite on Vortex
(experiment 3: byte-identical instruction count, 77.931 G both). A store-time scheme would need the unit functions to return the changed flag, an ABI change of every unit.

## 2. How much can the compare be worth

Sampling by generated (line, column) gave 10 % of cycles and 10.5 % of instructions to `ne_all` (default build), 24 % to all change-detection constructs (v10-comb: 16.5 % in the twin).
That attribution is inflated: the disassembly of the hottest `ne_all` site (a 16-byte variable) is 8 instructions (`movdqa` snapshot, `pxor`, `pcmpeqb`, `pmovmskb`, `setne`), and the debug locations of
hoisted/merged neighbours carry the compare's column. Counting directly: 207 M wide compares x (about 8-12 instructions of compare + 4-6 of snapshot) is at most 3-4 G instructions, 4-5 % of the 77.9 G,
and a fused store-and-compare could remove only the snapshot copy and the second read (about a third of that, 1-1.5 %). The cycle share is a stall share: 1.14 G L1 misses are served by L2 per iteration
(`ls_dmnd_fills_from_sys.local_l2`), and the first consumer of a missed or forwarded value (the compare) is where the sample lands.

## 3. The three experiments (all reverted)

| # | change | result |
|---|---|---|
| 1 | `track::ne_bytes` with 8-byte loads instead of 16-byte vector loads (`ls_bad_status2.stli_other` is 1.0-1.1 G per iteration: a 16-byte load that spans two 8-byte `w_put` stores cannot be forwarded) | default: stli 1.09 -> 0.96 G (-13 %), instructions +0.1 G, cycles 38.03-38.11 vs 38.02-38.39 G (equal); twin: instructions 69.40 -> 70.56 G (+1.7 %), cycles 32.7-35.0 vs 33.7 G (equal, noise) |
| 2 | `track::pf(&s.v)` prefetch of every late-snapshot wide output at cluster entry (`CARC_WCHG_PF`), so the old-value misses of one cluster overlap | cycles 38.24-38.54 -> 38.56-38.65 G (+0.5 %, worse), instructions +0.16 G, stli equal |
| 3 | store-time detection of the existing `CARC_WRITE_CHG=1` | no effect on Vortex (writers not fused), see section 1 |

A fourth probe (compare only the first 8 bytes, to bound the compare's cost) breaks the simulation (X-assertions, run diverges), so it cannot bound anything.

## 4. What this means for the next lane

* Change detection of wide variables is not a stall the compare creates: two changes to its load pattern (width, prefetch) leave the cycle count where it was. The L2-hit stream (1.14 G fills per
  iteration, 1.8 G L1 misses) is the cost, and it belongs to the state footprint and layout (fewer cache lines touched per cluster), not to the compare form.
* The only remaining compare-side saving is the instruction count (<= 1-1.5 % of Vortex), bought with a unit-ABI change (units return "changed" for single-writer wide outputs).
* Method warning: do not read line/column attribution of inlined helpers as a cost of the helper. Check the disassembly and a direct count (runs x instructions) before sizing a lever.

Scratch: `/mnt/ssd/carc-lanes/v10-wchg` (`census.py` summarises `CARC_PROF_WIDECHG=<file>` map + `.wc`; `meas.sh` is the interleaved perf-stat loop on CPU 5).
