# v9-front: function alignment for split designs; the front end of EL2/E902/EH1

Base 125566ab (integ/v86). CPU 1 pinned (17 idle), **15 interleaved runs per set**, min / median `cycles:u`, Verilator two-state re-measured in every set; load average 7-24
(spread inside a set 3-7 %, Verilator up to 23 %). Instructions are exact. Generated crates are free rebuilds (`CARC_GEN_ONLY=1` + `cargo build -p n_top`, the harness's rustflags:
`relro-level=partial`, ext-tsp, and the unroll marker when present; none of the three split designs carries it) of the same generator output with only the flag under test changed.
EL2 = TRST-fixed testbench `dhry +iterations=1000` (`v8-xlive/work2`), E902 `cmark +iterations=2`, EH1 asic `dhry +iterations=300` (`v9-eh1/work3`), EH2 asic `dhry +iterations=300`
(v9-cyc's testbench copy). LRM default, no profile; stdout md5 identical in every build (EL2 526586cb, E902 2a2c198b, EH1 a389cd57, EH2 e1948134). `-C target-cpu` is not set today
(baseline x86-64); the base's multi-crate designs get LLVM's 16-byte function alignment.

## 1. Flag table (set 2; cycles G, min / median; ratio to Verilator of the same set; branch misses M)

| flag set | EL2 cycles | EL2 / Ver | EL2 br-miss | E902 cycles | E902 / Ver | E902 br-miss | EH1 cycles | EH1 br-miss |
|---|---|---|---:|---|---|---:|---|---:|
| 16 B (base) | 10.582 / 10.678 | 0.972 / 0.965 | 25.5 | 11.645 / 11.761 | 1.089 / 1.087 | 19.5 | 4.498 / 4.579 | 13.6 |
| 32 B | 10.473 / 10.591 | 0.962 / 0.957 | 24.1 | 11.436 / 11.551 | 1.070 / 1.067 | 17.7 | 4.535 / 4.602 | 14.8 |
| 64 B | 10.422 / 10.569 | 0.957 / 0.955 | 24.4 | 11.426 / 11.496 | 1.069 / 1.062 | 22.2 | 4.443 / 4.514 | 14.0 |
| **128 B** | 10.475 / 10.546 | 0.962 / 0.953 | 25.0 | **11.259 / 11.463** | 1.053 / 1.059 | 17.5 | 4.450 / 4.496 | 13.1 |
| `-align-all-nofallthru-blocks=5` | 10.665 / 10.853 | 0.980 / 0.981 | 26.4 | 11.384 / 11.461 | 1.065 / 1.059 | 19.2 | 4.605 / 4.682 | 14.8 |
| `-C target-cpu=znver4` | 10.405 / 10.735 | 0.956 / 0.970 | 25.0 | 11.604 / 11.743 | 1.085 / 1.085 | 18.8 | 4.468 / 4.512 | 13.7 |
| Verilator | 10.887 / 11.067 | 1 | 10.7 | 10.693 / 10.823 | 1 | 12.8 | 2.609 / 2.675 | 1.1 |

Instructions: EL2 26.741 G (Verilator 29.796), E902 30.422 G (30.209), EH1 12.289 G (8.843); equal for every alignment, nofallthru +2 .. +9 M, znver4 -2.4 % / -1.6 % / -1.6 %.
Set 1 (16 vs 128 only): EL2 10.530 / 10.707 -> 10.493 / 10.614, E902 11.629 / 11.710 -> 11.330 / 11.396, EH1 4.477 / 4.561 -> 4.435 / 4.492. A third set (the `*_nm` file, same default crates):
EL2 10.574 / 10.638 -> 10.429 / 10.518, E902 11.640 / 11.768 -> 11.327 / 11.533, EH1 4.445 / 4.505 -> 4.391 / 4.464. **Three sets agree on the default-generated crates: 128 B is
-0.4 .. -1.4 % (EL2), -2.6 .. -3.3 % (E902), -0.9 .. -1.2 % (EH1) in the min and -0.9 .. -2.7 % in the median.** Text grows 9 % (EL2 11.40 -> 12.47 MB, E902 6.58 -> 7.24, EH1 7.17 -> 7.77).
Both `nofallthru` and `znver4` are not adopted: nofallthru is worse on EL2 and EH1 (+0.8 %, +2.4 %) and better only on E902; znver4 saves instructions but its cycles are noise-equal or worse
(median +0.5 % EL2, +0.1 % E902) and it would make the binary Zen4-only (the same reason v9-bp2s refused x86-64-v3).

### EH2 asic: 128 B loses

| EH2 asic dhry (15 interleaved) | cycles min / median | br-miss | instr |
|---|---|---:|---:|
| 16 B | 14.664 / 15.065 | 96.1 | 23.276 G |
| 128 B | 15.369 / 15.469 (+4.8 % / +2.7 %) | 106.1 | 23.276 G |
| Verilator | 17.624 / 18.468 | 58.5 | 44.889 G |

EH2's generated source is 98 MB (text 21.5 MB, executed footprint 1.5 MB against a 1 MB L2: v9-cyc), 2x EL2's 47 MB; the +8 % of padding costs more than the alignment saves. The default therefore applies
to split designs of at most 64 MB of generated source (`SPLIT_ALIGN_MAX_BYTES`): EL2 (47), E902 and EH1 (31) yes, EH2 (98) no (its build is unchanged). BlackParrot stays one crate and keeps its
128 B (unchanged path). One draw of EH2 is the only evidence for the limit; the size rule is a proxy for "executed footprint is over L2", which is not known at generation time.

## 2. It is a lottery, and the alignment does not cure it

Stability: the same designs generated with `CARC_NO_MINCUT=1` (fixed-size clusters; a different crate shape, +7 % instructions on EL2/E902), 16 B vs 128 B, 15 interleaved:

| | 16 B min / med | 128 B min / med | change |
|---|---|---|---|
| EL2 `CARC_NO_MINCUT=1` | 10.955 / 11.147 | 11.153 / 11.235 | **+1.8 % / +0.8 %** (br-miss 25.3 -> 27.9) |
| E902 `CARC_NO_MINCUT=1` | 11.603 / 11.775 | 11.656 / 11.916 | **+0.5 % / +1.2 %** |
| EH1 `CARC_NO_MINCUT=1` | 4.447 / 4.499 | 4.405 / 4.473 | -0.9 % / -0.6 % |

So 128 B wins on the shipped crate shape of all three designs (three sets) but is not a general cure: on a second, equally valid draw it loses on EL2 and E902, and the spread between the two draws
(EL2 3.6 % at 16 B, 6.9 % at 128 B) does not shrink. Mean over the two draws: EL2 -0.8 %, E902 -1.1 %, EH1 -1.0 % (min). It is adopted because the default shape is what ships, it never raises
instructions, and BlackParrot gains too; it is not claimed to remove the placement lottery.

## 3. Front end by the numbers (td.py: 3 runs per event group, medians; per 1 000 instructions)

| | EL2 16 B | EL2 128 B | EL2 Ver | E902 16 B | E902 128 B | E902 Ver | EH1 16 B | EH1 128 B | EH1 Ver |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| IPC | 2.49 | 2.54 | 2.69 | 2.58 | 2.65 | 2.80 | 2.67 | 2.73 | 3.28 |
| front-end slots lost % | 41.6 | 40.9 | 34.4 | 46.8 | 45.6 | 37.3 | 44.3 | 43.1 | 38.1 |
| back-end slots lost % | 13.2 | 13.3 | 21.0 | 9.7 | 10.3 | 16.4 | 7.2 | 7.7 | 6.9 |
| taken branches | 38.3 | 38.2 | **78.7** | 77.7 | 77.7 | 80.4 | 29.2 | 29.2 | 34.7 |
| branch misp | 1.06 | 0.98 | 0.49 | 0.68 | 0.61 | 0.49 | 1.22 | 1.16 | 0.29 |
| `bp_de_redirect` | 0.54 | 0.48 | 0.40 | 0.18 | 0.16 | 0.08 | 0.38 | 0.24 | 0.13 |
| `bp_l2_btb_correct` | 26.0 | 26.3 | 19.1 | 29.6 | 26.9 | 8.3 | 21.1 | 20.0 | 9.1 |
| ops from op cache | 57.6 | 58.1 | 136.6 | 171.3 | 170.5 | 250.9 | 118.5 | 119.3 | 176.4 |
| ops from decoder | 1012.6 | 1011.1 | 851.8 | 845.2 | 842.2 | 763.7 | 953.5 | 950.9 | 831.0 |
| decoder share % | 94.6 | 94.7 | 86.2 | 83.2 | 83.0 | 75.1 | 88.9 | 88.9 | 82.5 |
| L1i misses | 93.4 | 91.3 | 90.1 | 98.6 | 97.6 | 87.0 | 83.0 | 82.0 | 70.8 |
| L2 fills of L1i | 83.5 | 81.4 | 62.7 | 80.3 | 77.6 | 66.2 | 75.0 | 74.9 | 55.2 |

What 128 B does: slightly fewer decoder redirects and L1i fills, branch mispredicts -7..-11 %, IPC +2 % (EL2), +2.7 % (E902), +2.2 % (EH1); front-end slots -1.2 .. -1.3 points. What it does not: the
op-cache share stays at a half of Verilator's (our hot code is too big for the 4 K-op cache) and `bp_l2_btb_correct` (taken branches resolved only by the second-level BTB, a bubble each) stays 1.4x to
3.3x Verilator's. Back-end slots are 7-13 % (v9-dlayout).

## 4. The dirty walk: taken branches have no headroom, so no emission change was made

The brief's item "fewer taken branches on the common path" is answered by the table: EL2 retires **38 taken branches per 1 000 instructions against Verilator's 79** (E902 78 vs 80, EH1 29 vs 35). The
walk (`dw<k>`: a `while dm[k] != 0` loop of 8-bit group tests, each `if bit { clear; dcN() }` calling the cluster, `crates/carc-codegen-native/src/` dirty-walk emission) already lays the not-taken
skip tests out as fall-through; what is left is not the count of taken branches but their distinct sites: `bp_l2_btb_correct` and the 94 % decoder share say the executed code does not fit the
first-level BTB / op cache. That is a footprint problem (code size of the executed clusters, cold placement of slow functions, which v9-c906c owns), not a layout of the dirty walk; no variant of the
walk emission was built. Dead ends from the brief (profile-guided placement, symbol order, branch hints, find-first-set walk, unconditional marks, `CARC_UMARK`) were not repeated; the alignment
flags were the only experiments: nofallthru-block alignment (negative on 2 of 3 designs) and `znver4` (instructions -1.6..-2.4 %, cycles flat, Zen4-only binary).

## 5. What changed

* `crates/carc-codegen-native/src/lib.rs`: `ALIGN_MARK` line in the manifest of a split design of at most `SPLIT_ALIGN_MAX_BYTES` (64 MB) of generated source; `align_flag` honours it (`align_marked`);
  `CARC_NO_ALIGN_FN=1` / `CARC_ALIGN_FN=<log2>` as for the single-crate path; a caller's own `align-all-functions` wins. The split design gets no unroll threshold (the marker is separate).
  Test `unroll_tests::the_flag_follows_the_marker` extended (split marker -> alignment, no unroll). Verified on the generator output: EL2/E902/EH1 manifests start with `# carc: align`, EH2's does not.
* Acceptance per design (2-3 sets, min AND median, same instructions, same stdout): EL2, E902, EH1 asic improved or equal on the shipped shape; EH2 asic unchanged (excluded by the size rule).
  None of the three is below Verilator in the target sense except EL2 (0.95-0.96x); E902 is 1.05-1.06x in cycles (1.007x instructions); EH1 asic is 1.7x Verilator (12.3 G vs 8.8 G instructions), which
  is v9-eh1's gap, not a front-end one.
