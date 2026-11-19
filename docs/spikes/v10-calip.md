# v10-calip: Caliptra's stdout differs from Verilator in four lines per test: all documented, none a bug; the harness now says so

Lane v10-calip (2026-11-19), branch `lane/v10-calip` from 051c0ee8. Sweep14 (main 04753ea6, LRM default build, `--no-lrm-strict`, `--legacy-random-stream`) reported `stdout_same=False` for all five
Caliptra tests (hello, hmac, sha3, trng, mlkem) while they pass the post-hook at 0.77-1.03x.

## 1. Classification of every differing line

Sweep14 deleted its run outputs, so the five tests were rerun: Caliptra:default built by the harness (`NATIVE_ONLY=1`, no self-profile, 1020 s), each test run with its RTLMeter plusargs and compared with the reference
`execute-0/<test>/_execute/stdout.log` (timestamps and `- ` lines removed). Scratch `/mnt/ssd/carc-lanes/v10-calip`.

| test | our lines | Verilator lines | differing lines | TESTCASE PASSED |
|---|---:|---:|---|---|
| hello | 51 | 48 | the four below | yes |
| hmac | 74 | 71 | the four below | yes |
| sha3 | 66 | 63 | the four below | yes |
| trng | 81 | 78 | the four below | yes |
| mlkem | 108 | 105 | the four below | yes |

```
ours only:      SoC: Polling Flow Status...
                  >>> SoC: Ready for Fuses deasserted after polling           1 times
                SoC: Writing BootGo register
Verilator only: SoC: Breakpoint not set; skipping BOOTFSM_GO step
```

Cause (known from v9-calip, now pinned down): `caliptra_top_tb_soc_bfm.sv:211` `BootFSM_BrkPoint = $urandom_range(1,0)`. Verilator draws 0, we draw 1. Both are valid outcomes; the BFM takes a different
branch and both runs finish with `TESTCASE PASSED` and the same program output afterwards. The class is **random-stream position**, listed in docs/divergences.md ("Number of `$urandom` draws before a given draw (RTLMeter
Caliptra)"). New facts verified here:

* Not a seeding or algorithm difference: with a reducer (two `initial` blocks drawing `$urandom()` then `$urandom_range(1,0)`), `--interp --legacy-random-stream` and Verilator print identical values
  (1604469840, 1).
* Verilator draws 46 values at time 0 in `Vsim___024root___eval_initial__TOP__2` (gdb on `vl_rand64`); the generated code shows 16 of them are `force ... = $urandom()` right-hand sides (key-vault test-vector forces, never executed
  in these tests) evaluated once at initialisation. Reducer: `task t; force x = $urandom(); endtask` never called, then `a = $urandom()` prints 612369497 in Verilator (second stream value) and 1604469840 here (first). The LRM evaluates
  a force's right-hand side when the force runs, so ours is the LRM behaviour and the difference is Verilator's.
* No other differing line in any of the five tests: no wrong value, no X-versus-0 line, no assertion message. No simulator bug was found; nothing to fix.

Matching Verilator would need its exact hoisting and dead-draw rules (the hoist exists unmerged on `archive/lane/v8-cal5`, see divergences.md). Not done: it is an LRM deviation to emulate a Verilator artifact.

## 2. Harness

* `tools/bench/stdout_diff.py` (new): `classify(cfg, ours, ref)` -> `same` / `documented` (every differing line matches a documented pattern of that design; label names the cause) / `differs` (the unexplained lines).
  Rules: Caliptra (the four lines above; blank lines ignored), Vortex and HammerBlade (assertion / `%Error` / `%Warning` lines: reset-time X assertion messages, v9-bench section 3 item 3; these two patterns are a conservative
  guess from that note, not re-verified in this lane).
* `rtlmeter_carc.py` detail now reads `stdout identical to Verilator`, `stdout differs from Verilator only in documented lines (<cause>)`, or `stdout differs from Verilator in UNDOCUMENTED lines (first: ...)`;
  a run without a post-hook fails only on undocumented lines. `v10/sweep_m4.py` rows gain `stdout_kind`, `stdout_doc`, `stdout_undocumented` (`stdout_same` unchanged).
* `tools/bench/test_stdout_diff.py` (5 tests, `python3 -I`): same, the four Caliptra lines documented, any other line (also a wrong value next to the documented lines) is a difference, rules are per design.
