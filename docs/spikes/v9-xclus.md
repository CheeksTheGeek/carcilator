# v9-xclus: comb clusters / static_eval on the no-X Servant (negative result, handed back early)

Fixture: Servant qerv dhry `+iterations=1500`, no-X RF RAM variant, CPU 7. Baseline reproduced: LRM no-X 116.0 G instr /
30.7 G cycles; `--two-state` 81.9 G / 20.4 G.

## Findings

1. **Cluster size is not the lever (nox, instructions):** CARC_CLUSTER 6 113.6 G, 8 114.8 G, 12 (default) 116.0 G, 16 119.8 G,
   24 129.7 G, 32 139.6 G. Larger clusters get slower because more clusters contain a reader of one of the persistent X bits
   (cluster slow share at 32 steps 64 % of runs, at 12 steps 32 %), not because the slow body is expensive: `dc*_x` in total
   is ~3 % of the instructions. The "no-X" variant still has ~171 persistent X-present bits (uninitialised `ram.mem`,
   `rf_ram.memory`, undriven wb nets, `pc_adr`, ...); four clusters (0, 6, 8, 11 at 12 steps) are always slow
   (keys 463, 466/467, 468/473: single bits read by one unit each). Exact attribution of the 16 vs 7 clusters /
   1008 M vs 585 M runs: it is the XCLUSTER_STEPS=12 split alone; per run the four-state fast path is cheaper
   (~45 instr/run vs ~70), so the extra runs cost less than the 1.7x run count suggests.
2. **Fast X-free cluster path is already two-state-like.** `dc<N>` = `cx[k]` test, per-output `qv` snapshot, inlined `_f`
   bodies with all store X-clear checks already stripped (`strip_xmarks`, epilogue), a per-variable compare, dirty marks.
   The 319 `/*XS<n>z*/ if xbc(..)` sites (integrator item) all live in `u0_N_f` bodies; the only place they remain
   executed is the slow-cluster path `dc<N>_x` (the arms' fast text is stripped). Their dynamic cost on no-X Servant is
   a fraction of the 3 % `dc_x` share (< 0.3 G): not worth a change.
3. **static_eval (+2.1 G over two-state) is entirely the NBA shadow group copy** `s.nv<v> = s.qv<v>` (28 vars) plus two
   `xb|nb` multi-word guards at every clock edge (~115 instr/clock, matches 10.3 vs 8.2 G). 22 of the 28 are
   targets of one unit (`serv_immdec`-style shift/hold registers, `u0_185`) that reads its own targets, 6 more
   are other self-reading flops. Root cause is the integrator's defect 1 (`Fast::plan_dq` refuses a two-plane target the
   unit reads; reason printed by the new `CARC_DQ_WHY=1`: "cfg read-after-store" for 20+ vars, "straight
   read-not-before-write" for 3). Removing the shadow (unit-local `nbs_` copy of the planes, as the two-state path does) removes
   this static_eval cost, `ccm` (4.3 G) and the nv writes in `crun`; that is v9-xarm item 1, so no static_eval-only change was made.
4. Dirty-walk `dw0`: 16 tests vs 7 (~1.2 G, 1 %); a ctz dispatch would recover about half and changes cluster execution
   order; not attempted.

## Code
`CARC_DQ_WHY=1` (generation time, default off) prints why `plan_dq` gives up or drops each two-plane direct target.

## Not done / recommendation
No default-on speedup landed in this lane: the remaining comb gap (~12 G) is spread over per-run overhead of 16 vs 7 clusters,
wider per-variable change compares and the dirty walk, each 1-2 %. The big recoverable item (shadow elimination: ~6 G
across static_eval + ccm + crun) belongs to v9-xarm.
