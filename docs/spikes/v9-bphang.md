# v9-bphang: "BlackParrot 1x1 dhry no longer finishes" is a recipe error, not a regression

v9-xfoot saw BlackParrot 1x1 `--two-state` dhry with `+iterations=1` run past 40 s at 7d5559c6 and later, where v8-xlive had run `+iterations=1500` in about 5 s.

## Root cause

The runs that hang omit the plusarg `+init_mem=prog.mem`. RTLMeter's execute command for this design is
`Vsim +verilator+quiet +init_mem=prog.mem +iterations=N` (`work/BlackParrot/1x1/execute-0/dhry/_execute/cmd`); `bp_nonsynth_dram.sv` loads the program only when
`$value$plusargs({mem_str_p,"=%s"}, ...)` matches (`mem_str_p` defaults to `"init_mem"`). Without it the DRAM stays empty, the core never fetches a program, and the testbench
(`stall_cycles_p=100000` does not end it, `max_cycle_p=10000000` is far away) runs on with no output beyond the reset banner. v8-xlive's stdout begins with
`BSG-INFO: Initalizing mem with mem_str_p=prog.mem`, which the hanging runs never print (a pty run shows the banner stopping at the reset release, `1->0 time = 200`).

The reference does the same: Verilator 5.053's binary (RTLMeter `compile-0/obj_dir/Vsim`) without `+init_mem` also prints only the banner and is still running at 100 s; with it, it finishes
one iteration in 1.7 s.

## Bisect

None is needed: with the right recipe nothing is broken. Generator built at each point, `CARC_GEN_ONLY=1 --binary --x-initial 0 --two-state` (v8-xlive's `genel2.py` recipe), generated crate
built with the harness flags, run `+verilator+quiet +init_mem=prog.mem +iterations=1500` in a directory holding the dhry `prog.mem`:

| commit | result | stdout md5 (first 8) |
|---|---|---|
| a8de2158 (v8-xlive base) | exits 0, `[BSG-PASS]`, 570205 Dhrystones/s, 4.9 s | 6dd994f2 |
| 41cf06ad (v76 before v8-xlive) | exits 0, same | 6dd994f2 |
| 0442e844 (v78) | exits 0, same, 5.1 s | 6dd994f2 |

All three also hang identically (banner only) without `+init_mem`, so the without-it behaviour did not change either. No simulator change was made.

## BlackParrot 1x1 `--two-state` dhry cycles, 0442e844 against Verilator 5.053

`+iterations=800`, `cycles:u`, min of 9 interleaved runs on CPU 4 (load average about 30, other lanes on the SMT siblings: noisy, a difference below about 5 % is not a result):

| | min cycles | instructions:u |
|---|---:|---:|
| ours `--two-state`, free generated crate with the harness flags | 10.70 G | 28.4 G |
| Verilator 5.053 (RTLMeter build) | 9.26 G | 26.6 G |
| ratio | 1.155 | 1.07 |

(v8-xlive measured 10.55 G for the same crate at the end of its lane: unchanged.)
