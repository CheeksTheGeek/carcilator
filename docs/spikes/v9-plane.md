# v9-plane: single-path two-plane code (opt-in `CARC_PLANE=1`) -- measured, negative

Question (`v9-fourstate-gap.md` section 7): does a design that runs ONE body per unit, always on both planes (`Qn`), with no
dual path at all (no `xb`/`cx`/`xflip`/guards/`dc_x` choice), beat the dual path (two-state fast body + guarded four-state
body) and Verilator?

## What was built

`crates/carc-codegen-native/src/plane.rs`, enabled by `CARC_PLANE=1` (generation time), run on the finished source after the
state split and before the shared bodies. It is a text pass, not a new emitter: every guard of the dual path becomes the
constant "unknown bits may be present" (`s.xb[<n>]` -> `0xffu8`, `xbw(&s.xb, <n>)` -> all ones, `s.cx[<n>]` -> `1u8`), so each
cluster takes its slow sequence (`dc<N>_x`), each clocked arm its four-state arm and each unit its `Qn` body; `xflip`/`xbp`
are empty and `xbc` is false (nothing reads the bitmaps any more); the `_s` bodies are `#[inline(always)]`. The compares of
the slow sequences already detect change on both planes (`value != old || x != oldx`), so change detection is as the brief
asks. The fast bodies stay in the source as dead code (generated source size is unchanged: Servant 854.7 KB vs 858.7 KB).
This measures exactly the architecture's cost (the plane bodies, the plane snapshots and compares, no guards) with the
existing, already-tuned `Qn` forms; it does not include a rewrite of the forms themselves (add/sub/compare as value op plus
`x != 0` smear are already what `Qn` does; mux with X select as masks likewise, `qp.rs`).

Exactness: NOT established, and the text pass is known to be inexact. stdout is identical to the default build on Servant dhry
(1500 and 300 iterations) and EL2 dhry (4000 iterations), but `tests/xspec.rs` with `CARC_PLANE=1` (the `xb` invariant check is
skipped in this mode, `stat.rs`) gives 207 passed / 35 failed of 244. about 15 of the failures are `native differs from the
interpreter` (gnet_tree4s, gnet_tree_elem, xfield, xfield_wr, xfwdwake_x, xfwdredo, xpers_clusters, xthru_local_array,
xthru_wide_var, xarr_narrow_long, xgap_loop_ok, xspec_array_read/store, xarr_wide_ram, slice_quad): the native model keeps a stale
value, i.e. misses a change. Cause: the dual path's change detection of wide/sliced/array variables uses the flip of the
X-present bit (`xbp`/`xb_after_put`) as the signal of an X-only change; the pass empties `xbp`, so an X-only change of such a
variable wakes nobody. A faithful implementation would replace those signals by plane compares (more instructions, so the
numbers below are if anything optimistic for plane mode). The other 25 failures assert the dual-path structure (epilogue
counts, counters, static partition text), not values.

## Numbers (CPU 15, `perf stat`, user mode; LRM default; base = this tree without `CARC_PLANE`)

Servant qerv dhry, `+iterations=1500` (instructions are deterministic; cycles and misses are min of 5 interleaved runs, median in
brackets: dual 45.13 [45.21] G cycles, plane 49.78 [49.84] G):

| build | instr G | cycles G | branch misses M |
|---|---:|---:|---:|
| `--two-state` | 81.9 | 20.4 | 29 |
| LRM default (dual path) | 147.2 | 45.7 | 63 |
| **LRM `CARC_PLANE=1`** | **181.3** | **49.8** | 34 |
| Verilator (integrator, 1500 it) | 107.9 | 32.0 | |

(First hack, `_s` bodies out of line: 198.1 G / 63.2 G cycles; inlining them is worth 13 G instructions and 13 G cycles.)

Plane mode removes about half the branch misses and loses on both instructions (+23 %) and cycles (+10 %). Per category
(`perf record -e instructions:u`, 300 iterations, G instructions; the dual path is mixed fast/slow):

| part | two-state | dual (LRM) | plane |
|---|---:|---:|---:|
| comb clusters (`dw` + `dc_x` + `_s`) | 9.8 | 22.3 | 27.8 |
| clocked arms (`crun` + `cra` + `ccm`) | 4.1 | 9.5 | 12.9 |
| kernel | 2.5 | 4.0 | 4.1 |
| `static_eval` + `dirty_scan` | 4.3 | 4.4 | 4.4 |

So the plane form costs about 2.8x two-state on comb clusters and 3.1x on arms (the brief estimated 2x). The arithmetic is
not the problem alone: every read loads two planes and every store writes two, the 1-bit `and`/`or` of the LRM table are 4-6
instructions per op where two-state is 1, and each cluster/arm still snapshots and compares the unknown planes of its outputs.
The dual path's fast path (two-state cost plus a guard) is cheaper than that on every run it takes, and on Servant it takes 48 %
of them; the slow runs cost the same in both architectures (the slow sequence is already the plane form), so plane mode
only removes the guards and the maintenance (`xflip` 0.7 G, bitmap tests) while taxing the fast runs.

VeeR-EL2 default dhry, `+iterations=4000` (single runs, not min/median of five): dual 97.7 G instr / 34.6 G cycles / 0.067 G
misses; **plane 244.7 G / 78.9 G / 0.109 G** (2.5x instructions, 2.3x cycles; stdout identical). A first EL2 measurement (284.6 G / 214.8 G)
was wrong: the pass had not inlined the four-state bodies (they sit between `#[inline(never)]` and a `#[unsafe(link_section =
".carc_cold")]` line, so they ran out of line from the cold section; 0 of 17136 inlined). Fixed in `plane.rs` (it now drops the
cold-section attribute too); `CARC_NO_SSHARE=1` is a no-op there (the shared bodies are off for EL2 at 4.6 MB of distinct body
source). EL2's plane code is still all-inlined per-unit bodies for 17k units, so some of the cycle loss (IPC 3.1 vs 2.8 for the dual
path is no worse, the cycles follow the instruction count) is the instruction count itself: 2.5x per evaluation, not a front-end effect.

Not measured (the mode loses on the two designs it supports and the EL2 gap is a factor, not a percentage): VeeR-EH1, E902,
BlackParrot 1x1.

## Verdict

Negative. Single-path two-plane code is 1.23x (Servant) to 2.5x (EL2) the instructions of the dual path and 1.10x-2.3x the cycles; it does not approach Verilator's 107.9 G / 32.0 G on Servant (the one design where X traffic is heavy) and is
a large loss where X is rare. What it removes (guards, `xflip` = 1.7 % of Servant's instructions, the bitmap tests) is small against the 2-3x tax on every operation. The gap of `v9-fourstate-gap.md` is therefore not the
dual-path machinery as such; it lies in the number of cluster runs and in the NBA shadow/commit and arm snapshots (section 4),
which stay with the other lanes. `CARC_PLANE=1` stays opt-in as the reproducible experiment (`plane.rs` unit tests: guards
become constants, maintenance is neutered, bodies inline).

Reproduce: build with `CARC_PLANE=1` in the environment (`tools/bench/rtlmeter_carc.py Servant:qerv`, `ONLY_TESTS=dhry`,
`FILE_SUBST=servant_sim.v=tools/bench/v9/Servant_servant_sim.v`), `perf stat -e instructions:u,cycles:u,branch-misses:u
nat/Vsim +iterations=1500`.
