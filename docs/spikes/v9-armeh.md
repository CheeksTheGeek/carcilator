# v9-armeh: clocked arms on X-light designs (lane v9-armeh, 2026-11-17)

Base 0e3b1acc. Starting point `v9-fourstate-gap.md` sections 4, 5, 11. Fixture: VeeR-EH2 default dhry_mt (the v9 testbench copy `tools/bench/v9/EH2_tb_top.sv`), built with
the harness (`rtlmeter_carc.py`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`), `+iterations=1000`; measured on CPU 11 (27 idle), interleaved, `perf stat`
`instructions:u,cycles:u,branch-misses:u`, min and median of 5 (8 for the first decision). `--two-state` of the same build for the reference.

## 1. What the X-free path of an arm costs over two-state (item 1)

Call-graph profile (`perf record --call-graph dwarf`, 300 iterations): the samples under `crun` are `cra`/`crun` self 8.97 % of the run (unshared build) against
5.46 % for two-state `crun`; the X slow path is not it (`shs` 0.81 %, `u_s` 0.02 % under `crun`). Reading the X-free text of a hot four-state arm (`cra12_21`, four
flops) against two-state:

| extra over two-state | count per arm run |
|---|---|
| unit guard `cx[k] != 0` (`xl(..)` cold path): one byte load, compare, not-taken branch | 2 instructions per unit |
| outlined arm: six pushes / pops, call, return (`cra<w>_<b>` over 4096 source bytes; two-state arms are inline) | about 15 per arm |
| value snapshot / compare / marks | identical to two-state (`qv != bq` + `dm|=` masks) |
| unknown-plane work (`bx`, `qx` compares, `xbp`) | none on the X-free branch (v9-xarm, v9-qbody already removed it) |

So the unshared four-state arm is within a few instructions per unit of the two-state arm, and the whole clocked excess at EH2 is ~3 % of the run. The rest of the
`crun`+`cra`+`shc` 12.1 G of the brief (3.3x of two-state's 3.7 G) was **the shared arms `shc`** (sshare, `CARC_NO_SSHARE_ARMS`). A shared arm reads its field
offsets, bitmap words, constants and callees from tables: per dirty mark `s.dm[sh_t[i]]` is a table load plus a bounds check (`cmp; ja panic`) and the mask is a load
that LLVM puts behind a branch on the "value changed" test (`jne; xor; jmp; mov mask`), where the unshared arm has an immediate mask and a `cmov`; the 199-member class
(the reset-enable flop) runs one set of branches for 199 different flops, so their outcomes alias in the predictor.

## 2. What landed

1. **Arms are shared only from 10.5 MB of distinct four-state bytes** (`sshare::ARMS_MIN_UNIQUE_BYTES`, `CARC_SSHARE_ARMS_MIN=<bytes>`, 0 = whenever the pass is on;
   `CARC_NO_SSHARE_ARMS=1` still turns them off). `s_unique` (v9-shsz): EH2 default 8.06 MB, EH2 asic 8.78 MB, C906 12.29 MB. Measured at this base:

   | | instr G | cycles G min / median | branch misses G |
   |---|---:|---|---:|
   | EH2 dhry_mt, arms shared (base) | 72.566 | 32.716 / 33.221 | 0.091 |
   | EH2, arms unshared (**new**) | **71.137 (-2.0 %)** | **30.213 / 30.369 (-7.6 % / -8.6 %)** | **0.074 (-19 %)** |
   | EH2 `--two-state` (1500 iterations scaled to 1000, other load) | 51.2 | 19.7 | 0.027 |
   | C906 memcpy `+iterations=300`, shared (base, 5 pairs) | 15.184 | 8.365 / 8.445 | 0.049 |
   | C906, arms unshared (`CARC_NO_SSHARE_ARMS`) | 13.956 (-8.1 %) | 8.786 / 8.862 (**+5.0 %**) | 0.046 |

   C906 keeps sharing (its executed code is over the L2, v9-c906hot), EH2 does not: sharing the hot arms of an X-light design costs 2 % instructions and 8 % cycles.
   The earlier EH2 asic measurement of v9-c906hot (-3 % cycles with sharing) was taken before the xarm/qbody/xseq work on the arms.
2. **Cheaper shared arms** (`CARC_NO_ARMEH_SSHARE=1` restores the old text), which is what C906 runs: the table indices of `s.xb/dm/cm/om/qp/cx[..]` and `xbw` go through
   `carcilator_rt::native::quad::ix(len, i)` (`assert_unchecked(i < len)`: no bounds check, no panic path), and the dirty mask `ch & (sh_k[N] as u64)` through
   `quad::msel(ch, m)` (`select_unpredictable`: a conditional move instead of a branch). C906 memcpy: 15.184 -> 14.904 G instructions (-1.8 %), cycles 8.487 -> 8.452 (-0.4 %,
   5 pairs, min; median 8.547 -> 8.461), misses 0.049 -> 0.047.

## 3. Whole-set check (base = 0e3b1acc binary, new = this branch; 5 interleaved pairs, min cycles; stdout of base, new and the reference Verilator at the same `+iterations` agree after dropping the harness timestamps and `- ` lines)

| design, test | instr base -> new G | cycles base -> new G (min) | misses G |
|---|---|---|---|
| VeeR-EH2 default dhry_mt 1000 | 72.566 -> 71.137 (-2.0 %) | 32.716 -> 30.213 (-7.6 %) | 0.091 -> 0.074 |
| VeeR-EH1 default dhry 3000 | 70.037 -> 70.037 (generated code identical) | 22.862 -> 22.658 (noise) | 0.027 -> 0.024 |
| VeeR-EL2 default dhry 2000 | 48.378 -> 48.378 (identical) | 15.956 -> 15.940 | 0.016 -> 0.016 |
| XuanTie-E902 cmark 10 | 126.557 -> 126.557 (identical) | 45.781 -> 45.634 | 0.082 -> 0.078 |
| BlackParrot 1x1 cmark 2 | 93.888 -> 93.490 (-0.4 %) | 45.639 -> 45.435 (noise) | 0.212 -> 0.212 |
| Servant qerv dhry 1500 | 139.041 -> 139.041 (identical) | 41.827 -> 42.102 (noise; the Vsim is the same code) | 0.054 -> 0.055 |
| XuanTie-C906 memcpy 300 | 15.184 -> 14.904 (-1.8 %) | 8.487 -> 8.452 | 0.049 -> 0.047 |

EH1, EL2, E902 and Servant are below the sharing pass: their generated crates do not change. BlackParrot 1x1 (`s_unique` 6.5 MB) no longer shares its arms.

## 4. Negative experiments (code removed or not landed)

1. **Inline all arms of a `crun<w>` whose arms total <= 256 KB** (no outlined `cra`, no prologue / epilogue per arm): EH2 unshared 71.137 -> 70.567 G (-0.8 %), cycles
   within noise (30.04 vs 29.78 G min, the unshared build is not slower); not landed: inline arms are never shared, so the rule would silently switch sharing off on C906
   (the pass shares the outlined `cra` functions of the text).
2. **`CARC_XARM_BIT_BUDGET=0`** (the X-free per-bit arm copies for every arm, not 1 MB): EH2 70.708 G (-0.6 % instructions) but 31.740 vs 30.423 G cycles (**+4.3 %**), misses
   0.085 vs 0.074; EH1 identical (its copies fit the budget). Not landed.
3. Keeping the arms shared on EH2 with the new indices / masks (arm sharing forced by `CARC_SSHARE_ARMS_MIN=0` semantics, build of the intermediate compiler): 72.213 G, cycles 30.609 vs 30.186 unshared: the cheaper shared
   arm recovers a third of the loss (instructions 72.566 -> 72.213, misses 0.084 -> 0.073) but sharing stays behind not sharing on EH2.

## 5. Not done

* The clocked excess left on EH2 (about 3 % of instructions, ~2 G of the 10 G cycles gap to two-state) is spread over hundreds of arms (hottest `crun9` 0.8 %); it is the unit guard plus
  the outlined arm. The rest of the EH2 gap is comb clusters (`dw`/`dc`/`u_f` 62 % of cycles against two-state `dc` 79 % of a run 1.5x shorter) and the X slow path: other lanes.
* A wide (> 64 bit) output of an arm compares with a 16-byte SSE load over two 8-byte stores (store-forwarding stall; `cra12_21`: 85 % of its cycles on that compare). The cluster
  version is v9-chgreg; the arm version (compare limb-wise for 16-byte values, or in registers at the last store) was not tried here.

## 6. Verification

`tests/xspec.rs::the_clocked_arms_of_instances_of_one_module_are_one_function` (reducer `xspec_sshare_arms`) now also checks, native == interpreter with `CARC_XB_CHECK=1`:
the shared arms carry the bound-known indices (`quad::ix(s.`) and `CARC_NO_ARMEH_SSHARE=1` has none and still equals the interpreter; with the distinct-bytes rule forced on
by a tiny `CARC_SSHARE_FP_MIN` the arms stay unshared (no `shc`) and `CARC_SSHARE_ARMS_MIN=0` shares them. Unit tests in `sshare.rs`: `the_arms_rule_follows_the_measured_designs`
(EH2 default / asic unshared, C906 shared, the old size rule keeps them) and `a_shared_arm_has_unchecked_indices_and_cmov_masks`.
