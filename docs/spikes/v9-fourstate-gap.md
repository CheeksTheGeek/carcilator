# v9 four-state gap: where LRM four-state loses to two-state Verilator (integrator analysis, 2026-11-16)

Goal: the default build (LRM four-state) beats Verilator two-state on every RTLMeter design. This note is the
integrator's own measurement; lanes v9-xarm, v9-xclus and v9-xdom start from it.

## 1. Cross-design (fresh sweep sweep2, binary integ-v122, `perf stat` same CPU)

Losing designs differ from winning ones by **branch misses**: BP1x1 15.7x Verilator's, E906 18.3x, Servant qerv
14.2x, Vortex mini 11.6x, EH1 10.8x, OP1x1 8.7x; every winning design is <= 1.5x. Misses alone explain only part:
at Verilator's miss rate BP1x1 dhry would still be 2.65x (3.05x now), Vortex mini 2.37x (2.70x). The rest is
instruction count (1.1-1.6x) times lower IPC (front end: the executed footprint).

## 2. Servant qerv dhry (+iterations=1500, CPU 30, instructions / cycles)

| build | instr G | cycles G | vs our 2s |
|---|---:|---:|---:|
| ours `--two-state` | 81.9 | 20.4 | 1.00 |
| ours LRM, RF RAM `'x` replaced by 0 (no X anywhere; measurement only) | 116.1 | 32.7 | 1.60 |
| **Verilator** | 107.9 | 32.0 | 1.56 |
| ours LRM default | 156.3 | 48.1 | 2.36 |
| ours LRM `--x-initial 0` | 158.6 | 48.4 | same as LRM: the X is not initial-value X |
| ours LRM `CARC_CLUSTER=32` / `=6` | 167.9 / 152.4 | 51.7 / 49.2 | cluster size is not the lever |

**X source (LRM-required, not removable):** `rtl/serv_rf_ram.v:25` `rdata <= i_ren ? memory[i_raddr] : {width{1'bx}};`
-- the designer drives X on every non-read cycle; it flows into `rf_ram_if.rdata0`, `alu.add_cy_r`, `alu.rs1_sx`,
`alu_rd`, `csr.mcause`, `csr.mstatus`. The X-present bits of those flip ~1 time per clock (300 iterations: 3.6 M
flips of `add_cy_r`, 3.3 M of `rdata0`, ~4 M clocks); 53 X-present bits stay set for the whole run.

So the gap has two halves of ~16 G cycles each:
- **A. four-state overhead with no X** (32.7 vs 20.4): alone it is level with Verilator.
- **B. the RTL's legitimate X traffic** (48.1 vs 32.7).

### A, by function kind (no-X build vs `--two-state`, instructions)

| part | no-X 4s | 2s | ratio |
|---|---:|---:|---:|
| comb clusters (`dw` + `dc_x` vs `dc` + `u_`) | 53.1 | 40.7 | 1.30 |
| **clocked arms (`crun` + `cra` + `ccm`)** | 29.3 | 13.8 | **2.12** |
| `static_eval` | 10.3 | 8.2 | 1.26 |
| `dirty_scan` | 7.4 | 6.9 | 1.07 |

A clocked arm (`cra0_2`) on the no-X path first ORs masked loads of 6 words of `s.xb` plus `s.nb` for its guard,
then per unit a second guard, then snapshots `qv`, an X-present flag and the X plane of each target (`bq`/`bg`/`bx`),
then after the body compares both planes (`qv != bq | (bg|xl(..)) && xld(qx) != bx`). Two-state is the body plus
`qv != bq`.

### B: cluster runs (CARC_PROF_CL, 8000 iterations, 108.5 M clocks)

| | clusters | runs | per clock | slow (four-state) runs |
|---|---:|---:|---:|---:|
| 2s | 7 | 585 M | 5.4 | 0 |
| LRM | 16 | 1008 M | 9.3 | 521 M (52 %) |

A cluster goes slow when any variable it reads has its X-present bit set, even when the unit's result is decided by a
known operand (mux select, `& ~{regzero}`): the same pattern lane v9-gnet2 found in NVDLA `pp_fp16_*_sft`.

## 3. Directions (lanes)

1. **v9-xarm** (A, clocked): one maintained X counter per clocked arm (as `cx` for comb clusters, via `xflip`'s
   fan-out lists) instead of the multi-word `xb` OR; on the X-free branch snapshot/compare the value plane only.
2. **v9-xclus** (A, comb + static_eval): the X-free path of comb clusters and `static_eval` down to two-state cost.
3. **v9-xdom** (B): X-dominance guards -- a unit may run its fast body when the X-present inputs cannot reach the
   result under the known controls (unselected mux arm, AND with known 0, OR with known 1); exact by construction.

Fixture: Servant qerv builds in ~13 s (`tools/bench/rtlmeter_carc.py Servant:qerv`, FILE_SUBST as in
`tools/bench/v9/sweep.py`; the no-X variant adds `serv_rf_ram.v=<copy with 1'b0>`), so a lane can iterate freely.
