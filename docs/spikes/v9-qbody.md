# v9-qbody: four-state unit bodies and clocked arms (lane v9-qbody, 2026-11-16)

Branch `lane/v9-qbody` from 688e0dde. Starting point: `v9-fourstate-gap.md` (Servant qerv dhry LRM, `+iterations=1500`, 148.5 G instructions).
Measured on CPU 14 (30 idle), interleaved base/new, five pairs for Servant. Base = the same binary with `CARC_NO_QWRAP2=1`
(generation time) or the Vsim built from 688e0dde (Servant; identical instruction count, 148.52 G).

## 1. The four-state runtime ops are already near the plane minimum (item 1 of the brief)

Instruction counts of `Qn` ops compiled alone (`opbench`, staticlib, objdump; return marshalling of the struct included): `and` u64/64 bits 10
instructions (minimal two-plane form: `u = au|bu; v = av&bv&!u; ux = u & (av|au) & (bv|bu)`, 9 ALU ops), `not` 5-6, `add` 7-9 (the known-operand
test plus the add), `eq` 16-18, `lt` 11-14, `sel` of a constant bit 4-7, `rep` of a bit 4-9 (a single `neg` per plane for `WP == 1`), `mux` with a known
select 22-35 (conditional moves per plane; the merge for an X select is a second path). None of them calls, none recomputes a mask (`Qn::new` masks once;
`and`/`or`/`xor` are plane-closed since lane v9-xplane). Whole units agree: `u0_266_s` (24 ops: four `eq`, four `mux`, `not`, `and`, `or`) is ~130
static instructions, ~38 executed per call on average. **There is no worst op to fix.**

Per-call arithmetic (Servant, 100 iterations, uprobe counts on every `_s`, `dc*_x`, `cra*`): 75.9 M `u*_s` calls = 19.8 per clock for 12.6 % of the
instructions, i.e. ~16.5 instructions per call. `dc*_x` 20 M calls, arms' slow `_s` calls 22 M (5.9 per clock; 12.8 arm dispatches per
clock, the same dispatch count as `--two-state`: `UFIRE` 82.8 M vs 81.8 M). So the cost of a slow run is not in the body but around it.

## 2. What was around it: the arm snapshot and compare (landed, default on)

The four-state branch of a clocked arm (`cra*`, inlined in `crun*`) snapshotted each narrow (<= 64 bit) split output as
`bq = qv; bg = xl(xb & m != 0); bx = if bg { xld(&qx) } else { 0 }` and compared `qv != bq | ((bg | xl(xb & m)) && xld(&qx) != bx)`: two bitmap
loads and tests, two data-dependent branches per output and a conditional plane load. The gate was written to keep the unknown plane's cache line
out of the common case, but the arm body stores into that plane anyway, and the branches mispredict (the X-present bit of the persistent-X variables flips
about once per clock). A clear bitmap bit means a zero plane (every known store clears it), so both planes are read unconditionally:
`bq = qv; bx = qx` and `(qv != bq) | (qx != bx)`.

`stat.rs` `wrap_snap` / `wrap_ne`, `qwrap2` (`CARC_NO_QWRAP2=1`, generation time, restores the gated form). Wide (> 64 bit) outputs and the X-free
branch (value plane alone) are unchanged.

| design (test) | instr base -> new | cycles base -> new | branch misses |
|---|---:|---:|---:|
| Servant qerv dhry 1500 (5 pairs, min / median) | 148.52 -> 145.72 G (-1.9 %) | 46.15 -> 44.33 G (-3.9 %) / 46.17 -> 44.53 G (-3.6 %) | 64.9 -> 62.3 M (min) |
| VeeR-EL2 default dhry 17500 (2 pairs, min) | 514.06 -> 513.46 G (-0.1 %) | 183.2 -> 179.7 G (-1.9 %) | 322.9 -> 289.9 M (-10 %) |
| XuanTie-E902 cmark 120 (1 pair) | 1690.9 -> 1683.9 G (-0.4 %) | 618.2 -> 615.5 G (-0.4 %) | 1173 -> 1106 M (-6 %) |
| BlackParrot 1x1 cmark `+iterations=2` (1 pair) | 95.35 -> 94.47 G (-0.9 %) | 53.85 -> 50.09 G (-7.0 %) | 365 -> 299 M (-18 %) |

Stdout of every new run equals the base run's and, with the harness's timestamp prefix and `- ` lines dropped, Verilator's (EL2, E902; BP ran 2
iterations against the reference's 8, only that line differs).

Verification: `tests/xspec.rs::four_state_arms_compare_both_planes_of_narrow_outputs_unconditionally` (reducers `xarm`, `xarm_self`: X entering, leaving and
moving between bits of the unit's inputs and outputs every cycle) native == interpreter with `CARC_XB_CHECK=1`, with and without `CARC_NO_QWRAP2=1`;
the gated `let bg<N>` snapshots are gone from the source with the rule on. The four neighbouring arm reducers pass.

## 3. Negative experiments (code removed)

1. **Inline the small `_s` bodies** (`CARC_SINLINE=<n statements>`, `#[inline]` instead of `#[inline(never)]` for the four-state body into the arm slow
   path): 12 and 60 statements, instructions +0.02 %, cycles within noise (-0.5 % at 60, one pair). The call, prologue and return of a medium `_s` are
   not what a slow run costs.
2. **Unconditional write-back of the in-place locals of an X-free arm** (`lv<N> = s.qv<N>` at entry, `s.qv<N> = lv<N>` at the return, no `lw<N>` flag,
   for the 22-target `serv_decode` arm `cra0_4`): +0.9 % instructions (145.72 -> 147.00 G). With the flags LLVM folds the stores per path; unconditional stores
   of 22 values spill.

## 4. Where the clocked arms' remaining gap is (not done)

After the change the arm functions are `crun0` 13.4 %, `cra*` ~6 %, `ccm0` 1 % of Servant LRM (~29 G) against 16 G for `--two-state`. Of that
`crun0` is mostly the dispatch loop (the same 12.8 dispatches per clock as two-state; 56 % of its samples sit on the `cm` load / indirect jump),
and the slow arms are slow because a legitimately X variable is read (xdom showed dominance guards do not remove it). What is left is spread:
the nb|xb gated commit of the ten remaining shadows (`ccm0`), the per-target `lv/lw` store-back, `cx` counter tests. The larger share of the
four-state gap is in the comb clusters (`dw0` 30 %, `dc*_x` 15 %, `static_eval` 6 % of the new Servant profile), which is lanes v9-xclus / v9-xdom.
BlackParrot's `shs*` shared four-state bodies (5.5 % of cycles) are `qsel_pr` / `qput_prc` plane windows with run-time offsets (already
funnel-shift forms).
