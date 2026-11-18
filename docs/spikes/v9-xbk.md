# v9-xbk: structural cut of the four-state bookkeeping bytes -- no exact structural lever above 2 % exists; two wide-helper outlinings are negative

Lane v9-xbk (2026-11-17), base 888b2d22, CPUs 4-7,20-23, measured on CPU 7 (23 idle), interleaved base/new, min of 3. Fixture: Vortex mini saxpy, `tools/bench/rtlmeter_carc.py`,
`NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `SELF_PROFILE_TRAIN=hello`, `CARC_DEBUG_LINES=1` for every model (base `dbg`, `e1`, `e2`); every build log says
`self-profile: instrumented build 77.7-78.6s, training 0.4s (5 profile file(s)), merge+profile build 79.4-80.2s`. Executed bytes: LBR (`tools/bench/v9/xbk_lbr.sh`, the
codeden method) and shapes (`codeden_shapes.py`, `xbk_sites.py`). Result: **nothing landed; handed back after two negative experiments and a census that bounds the rest.**

## 1. Why the three candidates of v9-codeden do not give -15 %

All numbers are from the generated source of the base model (Vortex mini, 18.6 k static units) and its LBR coverage (1051 KB executed with line tables).

* **(b) batch the `xb` updates of one unit: nothing to batch.** Of 16 566 four-state unit bodies `u*_s`, 9 345 hold no `xbp` (their maintenance already sits in a run tail, `xq.rs`),
  6 978 hold exactly one, 213 hold more than one (104 + 25 + 7 + 10 + 67 with 2 .. 6+ distinct bits). A per-unit, per-`xb`-byte batch can only touch the 213; the others have one
  bit. A per-cluster batch would need every reader inside the sequence (`cx` counter tests of later steps, `u0_1497_qn`-style `if cx[N] != 0 { _qn } else { _f }`) to see current bits,
  so the bits their guards read must be updated eagerly anyway; what is left to defer is one `xbp` per output, i.e. the same number of sites in a different function: no bytes.
  The check itself (`xbp`'s inline `(xb[b>>3] & m != 0) != on`) is 31.5 KB + `xbc` 5.7 KB executed = 3.5 % of all bytes; a cheaper exact encoding was already measured (v9-codeden e1:
  -1.1 % bytes, +0.9 % cycles).
* **(a) X snapshot/compare without the snapshot: the store-time compare costs the same bytes.** 3 645 of the 4 203 `ox` snapshots of the 1 174 `dc*_x` functions are planes of at most 64
  bits (2 611 `u8`). A narrow snapshot is one load + one spill + (at the end) one load, `cmp`, `setne`, `or`; the compare at the single writer's store (the `_qc` form of v9-xslow, which
  covers the part stores of wide planes already) is one load, `cmp`, `setne`, `or`: the same instructions, which is why v9-xslow measured it dearer on BlackParrot. A conservative change
  flag (flag whenever an X plane is non-zero) is not exact: `cm` marks wake event controls and a variable that is X forever would wake its readers on every run. The first-writer rule
  saves the entry gate only (one `xl` branch + a zero-initialisation per cluster), about 10 B per cluster, 12 KB of the 126 KB class.
* **(c) direct-write wide `to_planes`: bounded by 38 KB (3.6 %)** (sites whose line holds a `to_planes`, all widths) and see E1/E2 below: the helpers are not the bytes, the ops around them are.
* **Dead bits.** `xbk_deadbits.py` (`tools/bench/v9/xbk_deadbits.py`) over the generated text: of 11 072 bitmap bits, 4 251 are in no counter set and in no directly tested word (the sets
  `XF4`/`XFL` are the only readers besides the guards). Their `xbp` sites are 2 347 of 30 233 (7.8 %) and `xbc` sites 1 327 of 9 489, but `xbc` is how a fast store learns it must clear the
  unknown plane, so those variables would need an unconditional `qx = 0` in the fast store instead; the census is an upper bound (the scan knows only the forms it matches), the executed
  bytes it could save are about 10-15 KB (1-1.5 %). Not implemented: the saving is under the layout noise and the removal is a text rewrite over every emitter of `xb` reads.

### Where the 1051 KB are (LBR, base; classes as v9-codeden)

`dw` 321 KB (fast clusters inlined), `u*_s` 290 KB (O1 crates), `dc*_x` 144 KB, `cra` 93 KB, `crun` 50 KB. Bytes on generated lines that name a wide plane (`L<K>`, `[u64; K]`, planes of
more than 100 bits): 231 KB; the innermost carcilator-rt frames (inlined helpers) hold only 220 KB in total (`xl` 25, `ne_bytes` 24, `qsel_limb` 21, `shl` 19, `is_zero` 18, `and` 16, `xld` 13,
`or` 12, `mux` 10), so no runtime helper is a hog; the cost is the sum of thousands of 10-60 B sites. Four unrolled 64-way `u_s` bodies (`u0_1622_s` and three more, 11.3 KB each, 36 % of
them prologue zero-initialisation of 128-byte temporaries) are 45 KB, 4.3 %: a loop shape, not xb machinery.

## 2. Experiments (saxpy `+iterations=3`, base 116.75-118.59 G cycles / 244.579 G instructions)

| build | executed KB | cycles (3 runs, G) | min | instructions | ic_fill_miss | verdict |
|---|---:|---|---:|---:|---:|---|
| base (`dbg`) | 1051 | 118.59 / 117.79 / 117.27 and 116.81 / 117.20 / 116.75 | 116.75 | 244.579 G | 2.13-2.52 G | |
| e1: wide (>= 256-bit) `plane_nz`, `xld`, `xne`, `Qn::to_planes` as shared out-of-line loops with a runtime limb count | **1033 (-1.7 %)** | 124.31 / 124.34 / 124.34 | 124.31 | 264.519 G (+8.2 %) | 2.09-2.27 G | **+6.0 % cycles: negative** |
| e2: the same, one fully unrolled copy per limb count (4-10, 12, 16 via `const K`) | **1040 (-1.0 %)** | 120.09 / 119.39 / 119.74 | 119.39 | 251.3 G (+2.8 %) | 2.04-2.15 G | **+2.3 % cycles: negative** |

Exact by construction (the helpers copy/scan the same limbs; e2 built and ran, stdout of the saxpy run unchanged is not claimed beyond a completed run). Reverted; the e2 diff is kept as
`/mnt/ssd/carc-lanes/v9-xbk/e2-wide-outline.patch` (scratch, not committed). Bytes fall 1-2 % and the call + the lost vectorisation of a per-site unrolled copy cost more cycles than the
fills they save (ic_fill_miss moves by less than the +-8 % run-to-run spread): the same trade as v9-xcompact.

## 3. Verdict

No exact change of the xb update, the snapshot/compare or the wide helpers removes more than 2-3 % of the executed bytes, and each such cut costs instructions in a front-end-bound run
that is already at 2.2 G fills. The classes are 10-15 % each only because each is thousands of unit-local sites of 10-60 B whose instructions are the minimum for their job (one load,
one compare, one store, one flag); the machine-code view of v9-codeden (loads 4.7x, `jcc` 6.5x Verilator) is the dual-path's price, not an encoding. What is left to reach 1 MB is
removing sites (fewer slow units, v9-vx4 / v9-xhot: -0.5 % / -2..5 %), not shrinking them.

Scratch: `/mnt/ssd/carc-lanes/v9-xbk` (models `b/{base,dbg,e1,e2}`, LBR data `m/lbr*`). Committed: `tools/bench/v9/xbk_lbr.sh`, `xbk_sites.py`, `xbk_deadbits.py` and this note; no code
changes (no xspec / fmt / clippy runs needed).
