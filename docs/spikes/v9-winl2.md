# v9-winl2: why selection forwarding loses on E902, and why no exact fix landed

Base d053ab80 (integ/v105). Scratch `/mnt/ssd/carc-lanes/v9-winl2`, CPU 13 for single runs, LRM default (four-state) harness builds, E902 cmark `+iterations=2`,
EL2 `EL2_tb_top.sv` dhry 300, Servant serv dhry 20. All figures `instructions:u` (exact) or per-cluster counters (`CARC_PROF_CL`); no cycle table because nothing landed.
Result: **no code change landed** (3 negative experiments, then hand-back as the brief asks). The group-count guard `CARC_SELFWD_MAX_GROUPS=64` stays.

## 1. Census: E902 with forwarding everywhere (394 forwards, 95 clocked groups) vs the base (`CARC_NO_SELFWD=1`)

| quantity | base | forward all, copy units dead | forward all, copy units kept alive (`keep`, measurement hack) |
|---|---:|---:|---:|
| clusters / units | 900 / 11882 | 878 / 11491 | 898 / 11882 |
| comb cluster evaluations | 107.35 M | 107.33 M | 107.39 M |
| unit evaluations (cluster evals x units) | 1181.0 M | 1182.3 M | 1196.5 M |
| cluster runs with a changed output | 63.15 M | 60.69 M | 59.79 M |
| instructions (profile builds, perf) | 28.89 G | 29.44 G (+1.9 %) | 29.19 G (+1.0 %) |
| `crun*` (clocked group runs) | 2.21 G | 2.23 G | 2.54 G (+15 %) |

Non-profile builds: base 27.710 G, all 28.315 G (+2.2 %).

Findings:
* The comb wake count does **not** grow: cluster evaluations are equal. The extra instructions are not "more cluster wakes" in aggregate.
* Unit evaluations are flat although 391 copy units are gone: the dropped units sat in cold clusters; the excess (32.7 M unit evals) is concentrated in 8 hot clusters of the
  LSU/PMP address path (c750-764: readers of `lsu_comp_adder`, `lsu_addr_ge_bottom`, 33-bit adder results of which one carry bit is selected) which run 25-35 % more often.
* With the copy units kept (same units, same partition in 764 of 898 clusters) the loss is +1.0 % and shows in the **clocked** side (`crun` +15 %): a clocked reader of a select is
  marked by every change of the whole source. Removing the units on top adds another +0.9 % that is not wake-related: the cluster partition changes (900 -> 878 clusters, 134 clusters
  with another membership) and unit evals do not fall.
* So the cause is two parts: (a) loss of wake precision (readers wake on the source, not on their bits; hot wide comb sources, clocked readers), about half; (b) re-partitioning
  of the clusters once the units leave the order, about half. Guards (`guard.rs`) are opt-in (`CARC_GUARD_WAKE`), so "lost guard" is not a cause.
* Selection sources are two-plane (four-state) in all three designs (E902 307 of 394 segments read a 32-bit two-plane bus), and narrow two-plane variables are never slice-marked
  (`stat.rs` slice marks: `is_quad && !quad_ok`), so bit-range marks for forwarded reads would need a new masked compare of both planes in every mark path (cluster
  flags, region blocks, X-present bitmap, clocked commits). Not attempted.

## 2. Negative experiments

1. **Exact wake-precision criterion** (forward a segment only when the forwarded segments cover every bit of the source, or every reader reads the source anyway; then a change of the
   source is a change of the select and the wake set cannot grow). Exact by construction, but it keeps 3 of 394 forwards on E902, 43 of 1320 on EL2, 5 of 33 on serv: the gain
   of EL2/serv comes from partial selects. Reverted.
2. **Reader class** (`CARC_SELFWD_KIND` clk / comb, instructions, base -> variant):

   | | E902 | EL2 | serv |
   |---|---:|---:|---:|
   | base | 27.710 G | 8.896 G | 58.113 G |
   | clocked readers only | +1.8 % | -0.1 % | +1.4 % |
   | comb readers only | +0.6 % | -0.7 % | -6.1 % |
   | all | +2.2 % | -0.2 % | -9.0 % |

   No per-class rule separates E902 from serv (a copy unit dies only when all its readers forward, so the class-limited builds also lose the saving). Reverted.
3. **Drop the suspected hot sources** (forwards whose source name contains `comp_adder` / `addr_ge_bottom`, the hot wide adder results): E902 28.386 G vs 28.315 G with
   all forwards: no recovery, the loss is diffuse. Reverted.

## 3. What would fix it (not done)

* Bit-range dirty marks for forwarded reads incl. two-plane sources and the clocked `cm` bits (new masked compare per mark site), and
* keeping the cluster partition of the base while dropping the units (order the clusters before the dead units are removed).
  Until then the design-size guard is the only measured safe rule.

## 4. Possible latent issue to verify (not reproduced)

`stat.rs` slice marks (two-state sources > 16 bits) build a reader's byte/bit intervals from `reads_narrow` of the source slot only; a reader that reads the source narrow
**and** a forwarded select of it (copy or selection forward) gets only the narrow intervals, so the forwarded bits would not wake it. A two-state reducer
(`bit [31:0] a; wire [3:0] b = a[7:4]; wire [3:0] r = b ^ a[23:20];`, `CARC_CLUSTER=1 CARC_SLICE_WIDE_MIN=1`) produced identical output with and without forwarding, so it is
unconfirmed (the reader may have been marked through another path). Worth a dedicated check before extending forwarding.
