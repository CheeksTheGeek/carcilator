# v9-eh2: VeeR-EH2 after the self-profile -- what still loses to Verilator (lane v9-eh2, 2026-11-17)

Base df97fb9e. Fixture: `tools/bench/rtlmeter_carc.py VeeR-EH2:default`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `FILE_SUBST=tb_top.sv=tools/bench/v9/EH2_tb_top.sv`,
every build has `self-profile:` in native.build.log and is trained on the `hello` test (never the measured test) unless a row says otherwise. Reference:
`RTLMETER_COMPAT=two-state` (`--two-state`, also profile-trained). `perf stat`, CPU 3 (19 idle), dhry_mt `+iterations=1500` unless stated, stdout md5 identical in
every row (def = ts = Verilator after dropping the harness lines; the md5 printed is of our stdout and equal across all variants of a run). Result: **no lever landed**
(one flag-level candidate, `CARCILATOR_SPLIT_OPT=3`, wins on EH2/EH1/EL2 and loses on BlackParrot, so it is not default). The census below is the deliverable.

## 1. Where EH2 stands (dhry_mt 1500)

| | cycles G | instr G | branch miss G | ic_fill_miss G | no-ops-from-frontend slots G |
|---|---:|---:|---:|---:|---:|
| Verilator | 32.64 | 77.10 | 0.041 | 1.100 | 67.1 |
| ours, LRM default, PGO (hello) | 42.0 (42.0-44.6 over 6 runs) | 106.41 | 0.116 | 2.89 | 119.3 |
| ours `--two-state`, PGO | 25.28 | 77.83 | 0.059 | 0.128 | 60.0 |

(`+iterations=1000`, quiet machine: def 28.3-29.9 G, same instructions 72.09 G.) The gap to two-state (16.7 G cycles) is **instructions 28.6 G (-> ~9 G cycles at
two-state IPC) plus the front end (~7 G)**: IPC 2.53 vs 3.08. L1i misses per 1000 instructions are almost the same (73 vs 67); the difference is L2: 1.46 G vs 0.06 G
instruction fills beyond L2 (`+iterations=700`: L1i misses 3.77 G vs 2.52 G, `ic_fill_miss` 1.46 G vs 0.061 G). iTLB is not it (huge-text remap is on, L2-TLB misses 0).

## 2. Why PGO helps EH2 so little (LBR, `perf record -j any,u -e ex_ret_brn_tkn:u -c 10007`, `CARC_NO_HUGE_TEXT=1`, `setarch -R`; exact executed bytes from the LBR blocks)

| | executed bytes | executed 64 B lines | 50 % of visits | 90 % | 99 % |
|---|---:|---:|---:|---:|---:|
| ours LRM + PGO | 1326 KB | 1448 KB | 272 KB | 795 KB | **1087 KB** |
| ours `--two-state` + PGO | 974 KB | 1045 KB | 203 KB | 556 KB | 741 KB |
| Verilator | 692 KB (lines) | | | 360 KB | 543 KB |

* **The layout is already packed**: 91.5 % of the bytes of every executed line are executed (96-98 % inside the hot lines). PGO has nothing left to pack; the hot set is
  real instruction bytes. The HOT executed set (99 % of visits) is 1.09 MB against a 1 MB L2 that also holds the data; two-state's is 0.74 MB and fits. That is the
  cliff: code run cyclically every simulated cycle thrashes an LRU-like L2 once it is bigger than the cache (BlackParrot dropped under it with PGO, -25 %; EH2 did not, -7 %).
* **Class split, executed bytes (KB)**: comb `dw` 571 (of 1095 KB text), `dc` 302, unit fast bodies `u_f` 102 = 975 (two-state: `dc` ~850 incl. its few `dw`);
  clocked arms `cra` 156 + `crun` 37 = 193 (two-state `crun` 70 + unit calls ~100); slow path `u_s` 58 + `dc_x` 56 + `shs` 8 + `fi` 9 = 131 (two-state: 0).
  So the +352 KB over two-state is three roughly equal parts: comb fast path +178 (1.21x), clocked arms +83, X slow path +131 (executed only for the persistent-X clusters).
* **Cycles / ic_fill samples** (perf record, 2999 Hz): `dw` 42.4 % of cycles and 48.0 % of beyond-L2 instruction fills, `dc` 21.7 / 22.3 %, crun/ccm 6.2 / 5.4 %, `_f` 6.2 / 5.3 %,
  `u_s` 3.4 / 4.3 %, `dc_x` 2.9 / 3.4 %. Two-state: `dc` 73 / 77 %. **The fast path is the cost; the X slow path is under 8 % of the fills.**
* **Is the training run (`hello`) unrepresentative?** No. A second build trained on the 10 s budget of the real `dhry` test (single-thread dhrystone, a different
  non-measured test; `SELF_PROFILE_TRAIN=dhry`): cycles 42.2 / 43.4 / 42.3 G vs 44.6 / 42.7 / 43.9 G for the hello-trained build (same noise band), instructions 106.34 vs 106.41 G,
  ic_fill 2.94-2.98 vs 3.05-3.26 G. The profile is not the limit; the hot set is.
* Executed text is not data-light either: data requests in L2 are 0.36 G (ours) vs 0.14 G (two-state), data L2 misses 0.088 G vs 0.007 G.

## 3. Experiments (all on dhry_mt `+iterations=1000` unless noted; every model built once and kept for the whole lane)

1. **Training on `dhry` instead of `hello`**: no change (section 2). Negative.
2. **`CARCILATOR_SPLIT_OPT=1`** (hot crates at -O1): 33.7-34.0 G vs 28.5 G (**+19 %** cycles), instructions +6.6 %, ic_fill +35 %. Negative (as in v8-front).
3. **`-C llvm-args=-unroll-threshold=1000` on split designs** (they get none today; only single-crate designs are marked; temporary `unroll-split` manifest marker, reverted):
   EH2 instr 72.09 -> 71.77 G (-0.4 %), cycles inside noise (28.4-29.8 vs 29.2-30.0 G); EH1 -0.1 % instr; BP -1.4 % instr, cycles -0.3 % (3 pairs). Negative: split designs have
   few wide-value loops. It is also not what makes -O3 faster.
4. **`CARCILATOR_SPLIT_OPT=3`** (hot crates at -O3; the env switch already exists, nothing to merge). Instructions (G) / cycles G, min of 3-5 interleaved runs, md5 equal:

   | design test | -O2 base | -O3 | change |
   |---|---|---|---|
   | EH2 dhry_mt 1000 | 72.09 / 28.26-28.57 | 67.60 / 27.39-28.70 (median 27.65 vs 28.57) | -6.2 % instr, **-3.1 % cycles** (min; bimodal 27.4 / 28.4 in -O3) |
   | EH1 dhry 3000 | 70.55 / 24.49 | 67.99 / 23.63 | -3.6 % instr, **-3.5 %** cycles (5 pairs, tight) |
   | EL2 dhry 3000 | 70.57 / 24.00 | 68.70 / 23.29-23.72 | -2.7 % instr, -1.2 .. -2.9 % cycles (3 pairs) |
   | BlackParrot 1x1 cmark 2 | 81.61 / 32.00-32.10 | 81.05 / 32.46-32.76 | -0.7 % instr, **+1.2 .. +2.3 % cycles** (3 pairs) |

   Executed footprint of EH2 is unchanged (1329 vs 1326 KB; 99 % set 1068 vs 1087 KB), text +4 % (+1 % BP). The gain is instruction count (-O3's inliner), not footprint. **Not made
   default: BlackParrot loses beyond noise** (the brief's "none slower" rule), and there is no static rule that separates the winners from BlackParrot (BP source 60 MB / text
   4.4 MB vs EH1 34 MB / 2.3 MB, EL2 45 MB / 2.6 MB, EH2 89 MB / 5.1 MB). `CARCILATOR_SPLIT_OPT=3` remains the per-design switch (builds took the same wall time: EH2 3.6 min vs 3.5 min).

## 4. What would be left (not tried, with the bound from section 2)

* The needed reduction is about 300 KB of 1326 KB executed bytes (99 % set to ~0.8 MB, two-state's size) in three equal buckets (comb fast +178, clocked +83, slow +131).
  Every static shape lever for the comb bucket has a measured result in v9-dwshape (the non-body 37 % of a cluster is the cluster contract), v9-chgreg, v9-xhot, v9-bpfoot,
  v9-fastfoot, v9-xcompact; the clocked bucket in v9-armeh (arms already unshared; sharing costs +8 % cycles). The remaining unmeasured option is per-hart sharing of the two
  identical thread pipelines (v9-perdef measured sharing negative on BlackParrot because units are inlined into mixed-instance clusters; EH2 has only two instances, so the
  best case is bounded by the duplicated share of the 975 KB comb bucket).
* The PGO training data is not the limit (section 2), so a better training workload will not close EH2.

Scratch: `/mnt/ssd/carc-lanes/v9-eh2` (models, perf data, scripts; build trees deleted at hand-back). No code change in this lane; nothing merged but this document.
