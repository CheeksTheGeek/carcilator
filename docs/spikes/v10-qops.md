# v10-qops: cheaper plane operations in hot units: NEGATIVE (the `qp.rs` primitives are already near their floor; two default-on candidates measured, neither faster; reverted)

Lane v10-qops (2026-11-18), branch `lane/v10-qops` from af3761e2. Twin build (`CARC_TIERS=1 CARC_TIER_HOT=twin CARC_XRES_IN=xres.vortex.txt`), Vortex mini saxpy `+iterations=1`, CPU 15 (31 idle), 4 interleaved runs,
machine load 6-10 (instructions exact, cycles +-1 %). stdout md5 8066e12a (633 `%Error` lines) in every build.

## 1. Attribution (base twin build with `CARC_DEBUG_LINES=1`, `perf record cycles:u -c 2000003`, 15.9 K samples, IP -> inline frames -> `qp.rs` line -> function)

Innermost frame in `qp.rs`: 21.0 % of cycles; any frame: more (inlined callers). Flat, as v10-comb found (951 plane units hold 25.8 %, the largest 0.8 %).

| primitive (innermost / any frame) | % cycles | note |
|---|---:|---|
| `to_planes` | 4.45 / 4.58 | the 2K limb stores of wide hot targets (`L<3>`..`L<10>`, `u128`); a plane copy `from_planes`+`to_planes` compiles to plain loads/stores (asm checked: 8 instructions for 176 bits), so this is the store traffic, not a temporary |
| integer `and`/`or`/`not`/`shl`/`shr` (narrow plane formulas) | 2.45 / 0.94 / 0.4 / 0.3 / 0.5 | the formulas themselves |
| `qsel_limb` / `qsel_pl` | 1.9 / 3.1 | 7 192 of 7 330 `qsel_pl` call sites have a constant offset (fold); 138 dynamic |
| `qput_pl` | 1.7 / 1.8 | 4 162 constant, 4 212 dynamic-offset sites |
| `from_limbs` (L<K> closures) | 1.3 / 2.3 | |
| `Qn::sel` / `new` / `mux` | 0.8 / 1.8 / 0.3-0.45 | |
Branch misses (`branch-misses:u -c 50021`) by the same attribution: `qsel_limb` 2.0 %, `qput_pl` 1.4 %, `mux` 0.5 % of 0.195 G: the primitives are not where the 0.195 G miss budget is.

Machine code (scratch crate, same opt-level 3): `L<3>` plane copy 8 instructions; a typical unit (`u0_3407_p650`: and, sel, add, put, qsel_pl, mux, qput_pl of 32 bits at a straddling offset) 71 instructions with the stores merged by SSE; a dynamic `qsel_pl::<u8,8>` 43 lines, `qput_pl` 79 (branch-free form).
No zero-initialised stack arrays survive in the hot code (LLVM drops the dead `Qn::zero()` locals), no bounds checks (the asserts at entry fold), limb loops are fully unrolled for fixed K; the visible cost for `L<8>` binary ops is register spilling (all limbs of all planes loaded first), a scheduling effect, not redundant work.

## 2. Experiments (each: exact, `qp_diff` 12/12 incl. the new every-offset test, Vortex twin rebuilt; both measured, both not faster)

| build | cycles G (min of 4 / all) | instr G | md5 |
|---|---:|---:|---|
| base af3761e2 | 31.85 (31.85-32.14) | 67.619 | 8066e12a |
| q1: `qsel_pl` / `qput_pl` / wide `Qn::sel` as branch-free clamped funnel windows (no per-limb range/straddle branches) | 32.14 (32.14-32.62) | 68.073 (+0.67 %) | same |
| q2: q1 without `qput_pl` + a branch-free `mux` for values of at most 128 bits | 32.28 (32.28-32.50) | 67.511 (-0.16 %) | same |

q1: the window store executes two RMWs per plane per limb where the old straddle branch is well predicted for the (mostly constant, 4 162 of 8 374) offsets; q2: removing the select-kind branch of `mux` saves 0.1 G instructions and no cycles.
The primitives were committed as reverted (not default); what stays is the test `branch_free_windows_equal_the_bitvec_ones_at_every_offset` (`qsel_pl` / `qput_pl` / wide `Qn::sel` against `BitVec` at every offset, fields 1..257 bits, types `u8`..`L<8>`), which any later window form can use.

## 3. Why no third experiment

The remaining candidates are bounded by the table: a fused per-limb `L<K>` and/or/xor (spill relief) touches ~1.5 % of cycles; a value that stays in plane form across statements is already what the unit text does (`v` locals, one store at the end); narrow masks are immediates. The 21 % is the plane formulas and the wide-variable store traffic, i.e. inherent four-state work. A real lever has to remove units from plane form (v10-tiers2 section 3: 3 750 plane units read a hot variable), not make the plane operations cheaper.
