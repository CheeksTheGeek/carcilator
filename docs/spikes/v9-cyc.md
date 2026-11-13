# v9-cyc: EH2 asic below Verilator two-state in cycles; EL2 and E902 not yet

Base 36a74496. CPU 1 pinned (sibling 17 idle), 11 interleaved runs, Verilator re-measured in the same set; load average 20-35 (cycles noisy, instructions exact).
Tools: `tools/bench/v9cyc/` (`cyc.py` interleaved min/median, `td.py` Zen 4 top-down groups, `fp.py` LBR executed footprint by symbol class, `cls.py` perf symbol classes).

## 0. Two defects found on the base
1. **EH2 asic dhry did not converge at the base** (`DIDNOTCONVERGE ... ic_data_inst.PACKED_0.any_bypass_up`). Bisect by off switches: `CARC_NO_WIDET_SPLIT=1` fixes it.
   Cause: v9-widet narrowed the compare of a split value plane with `write_ranges`, which mirrors the ranges into the "upper half" for two-plane variables. A split
   variable has two separate planes, so for a 16-byte plane the mirrored range (16..17) was an out-of-bounds read (`ne_at(&qv, 17)`). Fix: size = plane bytes
   (`fast::plane_bytes`), no mirror. Reducer `a_narrow_split_plane_is_compared_inside_its_own_bytes` (128-bit net, offsets < 16; not verified red without the fix).
2. **Wide local accumulator** (`qacc.rs`, v8-xbody): EH2's I-cache read mux accumulates 284-bit parts of one 2272-bit variable; the local was `Qn<L<36>, 2272>`
   and each `u0_275xx_s` unit (8 of them, 1.4-29 KB of code) was ~4 200 instructions, 70 % movaps spills of by-value 36-limb values: 17.7 % of all instructions.
   Rule: when every access is a constant-offset part (`qsel_pl`/`qput_pl`) and the hull is at most half of a variable wider than 256 bits, the local is the
   window (`qsel_pl` load, one `qput_pl` + bit update at every exit). `CARC_NO_QACC_WIN=1` off. Reducer `a_wide_variable_filled_in_one_window_accumulates_the_window`
   (native == interpreter, `CARC_XB_CHECK=1`, X/Z pieces, untouched X ways; red with the switch) + unit test in `qacc.rs`.

## 1. Result (min / median of 11 interleaved, cycles:u)
| EH2 asic dhry +iterations=300 | instr | cycles min | cycles med | br-miss | ratio to Verilator (min, med) |
|---|---:|---:|---:|---:|---|
| base (with fix 1) | 28.013 G | 18.234 G | 18.745 G | 106 M | 1.022, 1.006 |
| **window rule** | 23.143 G | **15.679 G** | **15.976 G** | 100 M | **0.879, 0.858** |
| Verilator | 44.889 G | 17.842 G | 18.626 G | 55 M | 1 |
stdout md5 equal. Spread between sets 7 % (Verilator 15 %).

## 2. Top-down (before the window rule, fix 1 models; per 1 000 instructions)
| | EH2 ours | EH2 Ver | EL2 ours | EL2 Ver | E902 ours | E902 Ver |
|---|---:|---:|---:|---:|---:|---:|
| cycles/Ver (min of 11) | 1.022 | | 1.041 | | 1.094 | |
| instr/Ver | 0.62 | | 0.973 | | 1.046 | |
| IPC | 1.49 | 2.48 | 2.53 | 2.69 | 2.66 | 2.76 |
| slots lost: frontend % | 67.0 | 47.8 | 43.5 | 34.2 | 46.9 | 36.8 |
| branch misp | 4.02 | 1.33 | 1.05 | 0.52 | 0.75 | 0.52 |
| bp_l2_btb_correct | 19.9 | 24.3 | 27.9 | 17.5 | 27.8 | 7.6 |
| L1i fills from beyond L2 | 58.6 | 6.7 | 3.6 | 0.016 | 0.05 | 0.008 |
| L1d fills from L2 | 6.1 | 0.5 | 8.0 | 0.3 | 4.4 | 0.3 |
| L1d load misses | 7.5 | 0.7 | 7.8 | 0.3 | 3.7 | 0.2 |
EH2: executed footprint 1.5 MB (LBR; dw 519 KB, `u_s` 336 KB, dc 236 KB, dc_x 136 KB) against a 1 MB L2: that, plus the spill-bound `u_s` units, is the IPC gap.
Cycle classes (perf, cycles:u): EH2 dw 31 %, u_s 18.5 % (the 8 wide units), dc 12 %; EL2 dw 50 %, dc 14.5 %, dc_x 12 %; E902 dw 45 %, crun/cra 14.6 %, kernel+bitvec+real_main
~11 % of instructions (event-kernel testbench processes: `BitVec::from_planes`, `push_back_mut`, `notify_now`; not attributed further).
Mispredicts by class: dw 38-45 % in every design (data-dependent dirty-bit tests).

## 3. Not done
EL2 (1.04x) and E902 (1.09x): no single hot site like EH2's; the remaining levers are dw mispredicts/BTB pressure, and for E902 the testbench kernel path (11 % of
instructions). Not attempted: qx-plane field order (qx fields are in variable order, not use order: candidate for L1d), call-graph attribution of E902's `from_planes`.
EL2/E902 models were built with the fix-1 binary (the window rule changes none of their hot units).
