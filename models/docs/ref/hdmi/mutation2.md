<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation of the HDMI 2.0 / 2.1 models and checkers (`HDMI2-*`, `HDMI21-*`)

This report merges the per-slice reports (the FRL slice, the ALLM / EMP / VRR / FVA / eARC slice, the TMDS / SCDC lead slice). Two drivers, two kinds of mutant. Every mutant is built and run in a private copy of the tree under
`prlimit --as=8589934592` and a timeout (LANE-RULES); a mutant is **killed** when a test fails, **survives** when every test passes, and is **CFAIL** when it does not compile (never counted as killed; the type or the
shape of the code pins it).

| Driver | What is mutated | Mutants |
|--------|-----------------|---------|
| `tools/hdmi2/mutate.sh` (feature `mutation`, `crates/hdmi/src/mutation.rs`) | every numeric limit read through `lim("V20.*" / "V21.*", v)` is moved by +1 and -1 (one unit of the limit: ps, character, line ...); every rule id `HDMI2-*` / `HDMI21-*` is switched off | 351 |
| `tools/hdmi2/mutate_src.sh` (`tools/mutate/mutate.py`) | the source of the checkers and models: every rule emission site (disable / condition false / guard inverted / literal +-1 / comparison to its boundary twin / `&&` <-> `||`), and the model files without an emission call (SCDC register file, descrambler, scrambler, 4:2:0 mapping) token by token over their non-test lines | see below |

Groups of `mutate_src.sh`: `lead` (`link20 scdc descr scramble ycc420 hf_vsdb`), `frl`, `ext`, `earc`. Every survivor is closed by a new test that cites the clause, or by a written equivalence argument below. **No unexplained survivor
remains.** The first source-mutation pass of the lead group left 328 survivors; the tests written for them are `tests/link20_mut.rs`, `tests/scdc_mut.rs`, `tests/hdmi20_mut2.rs` and additions to `tests/frl_neg.rs`.

## 1. Limit and rule-off mutants (`mutate.sh`)

Run on the final tree (rule: a mutant is killed when any test binary of the `hdmi` crate fails; `na` = the mutated value was never consulted).

| Target kind | Mutants | Killed | Survived (equivalent) | `na` |
|-------------|---------|--------|-----------------------|------|
| `V20.*` limits (15), +1 and -1 | 30 | 28 | 2 | 0 |
| `V21.*` limits (75), +1 and -1 | 150 | 149 | 1 | 0 |
| rules `HDMI2-*` / `HDMI21-*` switched off | 171 | 171 | 0 | 0 |
| total | 351 | 348 | 3 | 0 |

Equivalent mutants (the three survivors):

* **`V21.max_len` + 1** (Map Length upper limit 1023 -> 1024): the Map Length is a 10 bit field (6.5.1: "10-bit FRL Packet Length field"), so a parsed length is at most 1023 and `len > 1024` can never be true. The test
  `the_map_length_field_cannot_exceed_1023` pins the field width. The -1 mutant (1022) is killed.
* **`V20.char_rate_limit_hz` +1 and -1** (the 340 Mcsc boundary of 6.1.2 / 6.1.3.2, in Hz): the rate is derived from an integer period in ps, `k * 1e12 > limit * period`; the nearest integer period to the limit rate is at least 6e7 away
  (`k` = 1) or 1e8 away (`k` = 4) in this inequality, so a limit moved by one Hz (one period in the product) never changes a verdict for any period an integer ps can express. The exact boundary (a 2941 ps period is 340.02 Mcsc, 2942 ps is below)
  is tested by `r1_r2_the_340_mcsc_boundary_in_ps` in `tests/link20_limits.rs`.

Slice history of the limit runs: the FRL slice reported 62 targets (30 `V21` limit mutants + 32 rule switches, 61 killed, the `max_len` +1 equivalent); the ext slice 207 (60 `V21.*` limits x 2 + 87 `HDMI21-*` switches: 207 killed; its first run left one survivor,
`V21.dm_ppm_div` -1 (the 1000 ppm accuracy divisor read as 999 let a sub-frame error of 1001 .. 1006 ppm through), killed by `tests/dmac_neg.rs::bit_rate_error_is_judged_at_ps_resolution_around_1000_ppm`); the lead slice's `V20.ced_threshold`,
`ced_window_ps`, `hpd_reset_ps`, `rr_holdoff_ps`, `rr_tbuf_ps` and `rr_timeout_ps` were survivors / `na` in the early slice runs and are all killed and reached now (`tests/scdc_mut.rs`, `tests/link20_limits.rs`).

## 2. Source mutants (`mutate_src.sh`)

Final state of each group after the tests of section 3 (every mutant of the group was run; the survivors of a pass were rerun after the tests for them were written; ids are `file:line:kind:detail`, the rows are kept in the lane scratch directory and are reproducible with `tools/hdmi2/mutate_src.sh <out> <group>`):

| Group | Files | Mutants | Killed | Equivalent (section 4) | CFAIL (section 5) | Unexplained |
|-------|-------|---------|--------|------------------------|-------------------|-------------|
| `lead` | `link20.rs` | 252 | 248 | 1 | 3 | 0 |
| | `scdc.rs` | 369 | 322 | 16 | 31 | 0 |
| | `descr.rs` | 176 | 129 | 15 | 32 | 0 |
| | `scramble.rs` | 117 | 85 | 3 | 29 | 0 |
| | `ycc420.rs` | 45 | 35 | 0 | 10 | 0 |
| | `hf_vsdb.rs` | 46 | 45 | 1 | 0 | 0 |
| | **total** | **1005** | **864** | **36** | **105** | **0** |
| `frl` | `frl/check.rs` | 165 | 157 | 8 | 0 | 0 |
| `ext` | `ext/allm.rs`, `ext/emp.rs`, `ext/vrr.rs` | 248 | 245 | 3 | 0 | 0 |
| `earc` | `earc.rs`, `earc/dmac.rs` | 223 | 222 | 1 | 0 | 0 |

The first pass of the lead group (run before this report) had 573 killed, 328 survived, 104 CFAIL. Of its 55 `link20.rs` survivors 54 were killed by `tests/link20_mut.rs` (re-verified here with `MUT_ONLY`: one survivor remains, `link20.rs:668`, equivalent); of the 273 others, 231 were killed by `tests/scdc_mut.rs` / `tests/hdmi20_mut2.rs` in the second pass and 6 more by the two tests added after it (`p5v_loss_clears_exactly_the_ced_register_bytes_0x50_to_0x5a`, `a_trailing_island_guard_band_with_a_damaged_channel_0_is_relabelled_as_nibble_0xc`); one CFAIL appeared (`scdc.rs:465`, section 5).

## 3. Survivors closed by tests (what kills what)

| Area | New tests (all cite the clause they hold the code to) | Survivors they closed |
|------|-----------------------------------------------------|-----------------------|
| SCDC register file, Read Request machine (`scdc.rs`) | `tests/scdc_mut.rs`: the register map of Table 10-15 and the update flag bits of 10-18, power-on state, TMDS / FRL configuration bits, update flag log and Read Request events, status and pattern request nibbles per lane, Valid bit clears on 0 -> 1 only, the 4-errors-in-1-second window to the picosecond for CED and RS, saturation at 0x7FFF, 15 bit counts on lane 3 and RSCC, checksum with 3 and 4 lanes, every reserved offset, the update flag read stamp, writable bits, the manufacturer block, +5 V loss (all CED bytes, nothing around them), the RR_Enable-survives defect, the 100 ms HPD reset, TestReadRequest to the picosecond, `ScdcTarget` auto-increment and the Update Read, `ReadRequest` tBUF / 1 ms time-out / 10 ms hold-off to the picosecond, STOP-only acknowledge, not-acknowledged transfer, acknowledged transfer | 147 of the 164 `scdc.rs` survivors (16 equivalent, 1 CFAIL) |
| descrambler, scrambler (`descr.rs`, `scramble.rs`) | `tests/hdmi20_mut2.rs`: the XOR masks of Tables 6-11, 6-12, 6-16 bit for bit over all 65536 LFSR states, Tables 6-13 / 6-14 / 6-15, `classify`, data islands through scrambler and descrambler for all four hs / vs guard band combinations, damaged leading and trailing guard bands, SSCP completed by exactly the 8th character, the two clock lag, a 9 character run, partial channel control characters, a scrambled control code after an unscrambled period | 44 of the 59 `descr.rs` survivors, 25 of the 28 `scramble.rs` survivors |
| 4:2:0 test picture (`ycc420.rs`) | `the_4_2_0_test_picture_is_the_defined_pattern` (the formulas pinned over a grid and by spot values; the SV source writes the same formulas) | all 19 |
| HF-VSDB (`hf_vsdb.rs`) | RR_Capable / LTE_340Mcsc_scramble each alone, each DC_xx_420 bit alone | 2 of 3 |
| `link20.rs` | `tests/link20_mut.rs` (bf21a182) | 54 of 55 |
| FRL checker (`frl/check.rs`) | `tests/frl_neg.rs`: a Super Block with no marker on any lane, every CED byte alone for 3 and 4 lanes, both RSCC bytes bit for bit and at a count of 256, the guard band once per line and for a 6 byte line, ReadyFirst for every rate | 23 of 31 |
| ALLM / EMP / VRR (`ext/*.rs`) | `tests/ext_neg.rs`: an HF-VSIF shorter than PB5, the EMP first packet Sequence_Index / reserved bits / DS_Type 3, vendor OUI 0 at exactly 3 bytes, two byte vendor sets, continuation packets (no open set, Last flag, FAPA of every packet), every VTEM field with VRR off, the Base_Refresh_Rate rounding at 59.499 / 59.500 Hz, FVA without the sink bit, an irregular timing, MMAX with VRRMIN = 1, negative MVRR needing CNMVRR and FVA together | 31 of 34 |
| eARC CMDC / DMAC (`earc.rs`, `earc/dmac.rs`) | `tests/earc_neg.rs`, `tests/dmac_neg.rs`: every bit of the packet frame, COMMA ON bit and toggle times, the 50 ms end of a discovery attempt to the picosecond, a Master that starts over the Slave, a Slave that issues a command / uses an unknown op code / answers out of phase, the EARC_TX_STAT reserved bits, a status read is no capabilities read, a lost preamble, a format change signalled by channel status bit 0 | 19 of 20 |

## 4. Equivalent mutants (written arguments)

An equivalent mutant is one whose behaviour is identical for every input the code can receive. Each argument is about the code as it stands (file and line of the mutated source).

**`scdc.rs`** (the SCDC register file)

| Line | Mutant | Why it cannot change a result |
|------|--------|-------------------------------|
| 96 | `ced_times: [Vec<Ps>; 4]` -> 5 | the array is indexed by the lane (0 .. 3) only; the fifth vector is never touched |
| 322 | `hpd_low_since = Some(u64::MAX / 2)` -> `/ 3` | the value only marks "reset done": `tick` compares `t >= s + 100 ms`, unreachable for either marker (t is far below 2^62 ps), and `wake()` ignores every value of `MAX/4` or more, which both `MAX/2` and `MAX/3` are. (`/ 1` makes `s + 100 ms` wrap and is killed by `hpd_low_for_100_ms_resets_to_the_picosecond`.) |
| 352 | `s < u64::MAX / 4` -> `<=`, `/ 3`, `/ 5` | `hpd_low_since` is either a real time (below 2^62) or the marker `MAX/2`; neither the boundary `MAX/4` itself nor the choice of 3, 4 or 5 as the divisor separates them |
| 369 | `[0u8; 11]` -> `[1u8; 11]` | `s[6]` is the only byte the snapshot never writes, and nothing reads it: offset 0x56 is the computed checksum, and the checksum sums `s[..6]` |
| 370 | `for lane in 0..3` -> `0..4` | the extra pass writes `s[6]` and `s[7]`; `s[7]` is overwritten by the next statement and `s[6]` is never read (see 369) |
| 387 | `for b in &s[..6]` -> `[..7]` | adds `s[6]`, which is always 0 (see 369) |
| 405 | `0x50..=0x55` -> `0x51..=0x55`, `0x4F..=0x55`, `0x50..=0x54` | the offset falls to the last arm, `s[(o - 0x59 + 9) as usize]`, whose `u8` arithmetic wraps in the release build the gate runs (`0x50 - 0x59 + 9` = 0x100 -> 0): the same index `o - 0x50` of the original arm. The mutants are killed in a debug build, where the subtraction panics (overflow checks) |
| 407 | `0x57 \| 0x58` -> `0x56 \| 0x58`, `0x58 \| 0x58`, `0x57 \| 0x57`, `0x57 \| 0x59` | the same wrap-around: the offset that leaves the arm reaches `s[7]` / `s[8]` / `s[9]` by the wrapping `_` arm, which is the index the original arm computes (0x56 is matched by an earlier arm; 0x59 by the `_` arm gives the same `s[9]`) |
| 469 | `for i in 0..8` -> `0..9` | the ninth pass writes `regs[0xDB]`, which the next statement overwrites with the hardware revision |

**`descr.rs`** (the descrambler)

| Line | Mutant | Why it cannot change a result |
|------|--------|-------------------------------|
| 104, 198 | `cnt: [0; 3]` / `self.cnt = [0; 3]` -> 1 | `itoggle` treats every count other than +-2 alike (Table 6-15: only +2 and -2 are special), and the count a descrambler starts from is not +-2 either way |
| 110 | `isl_n: 0` -> 1 | `isl_n` is set to 1 by the leading guard band before it is read, and only `isl_n == 1` is tested |
| 208 | `run > 8` -> `>= 8`, `> 7`, `> 9`; `enabled && ..` -> `enabled \|\| ..` | the branch only reloads the LFSR seeds. A run of exactly 8 with Scrambling_Enable is taken by the branch above it (SSCP complete); run 9 with scrambling is the SscpLength fault of the branch before; and no clock between the plain characters advances the LFSR (it moves only in video, island and scrambled control periods), so reloading the seeds again changes nothing observable: every later use of the LFSR follows an SSCP that loads them |
| 259, 260 | `self.track(1, raw[1])` -> `(0, ..)` / `(2, ..)`, `(2, raw[2])` -> `(1, ..)` | in a data island `track` only updates the video encoder state of the channel, and that state is discarded (`self.enc = [VideoEnc::new(); 3]`) at the first control character after the island, before any video period can read it |
| 270 | `self.isl_n += 1` -> `+= 2` | only the value 1 is tested; 2 and 3 are equally "not 1" |
| 294 | `let mut d = [0u8; 3]` -> `[1u8; 3]` | every element is assigned in the loop that follows |
| 316 | `raw[2] == VIDEO_GUARD[2]` -> `!=` | without scrambling the `Video` and `Island` states behave identically (`scrambled` is false, so neither arm touches the data and `relabel_trailing_guard` returns at once) and `scrambled` cannot become true inside a period |
| 322 | `else { 0 }` -> `{ 1 }` in `dec` | `dec` is compared with 0xAB / 0x55 (the guard values), never with 0 or 1 |
| 365 | `0..2.min(n)` -> `0..3.min(n)` | at that point the delay line holds exactly two items (`drain` leaves at most two), so `min(n)` is `n` for both |

**`scramble.rs`**: lines 112 and 125 (`cnt: [0; 3]` / `self.cnt = [0; 3]` -> 1): the same as `descr.rs` 104, `itoggle` does not distinguish a count of 1 from 0. Line 118 (`let mut out = [0; 3]` -> 1): every element is assigned in both branches before `out` is returned.

**`hf_vsdb.rs`** line 186 (`(7..=31).contains(&n)` -> `(7..=32)`): `n` is the length of a CEA data block, a 5 bit field (at most 31); 32 cannot occur.

**`link20.rs`** line 668 (`depth_bits > 24` -> `> 25`): the colour depths are 24, 30, 36 and 48 bits per mapped pixel, so no value lies between 24 and 25.

**`frl/check.rs`**

| Line | Mutant | Why it cannot change a result |
|------|--------|-------------------------------|
| 335 | `max_len` 1023 -> 1024 (default literal) | the Map Length is a 10 bit field (6.5.1), at most 1023 (the limit mutant of section 1) |
| 366 | `self.line.len() >= 6` -> `>= 5` | the line is filled two bytes at a time (a 16 bit word per push), so its length is even and `>= 5` is `>= 6` |
| 623 | `is_rs = matches!(a.off, 0x59 \| 0x5A)` (the four `0x59 -> ..` / `0x5A -> ..` mutants) | `is_rs` is computed and dropped (`let _ = is_rs;` at the end of the function): the RSCC bytes are judged by their own `if a.off == 0x59` / `0x5A` statements |
| 623 | `0x50..=0x55` -> `0x4F..=0x55` | offsets below 0x50 return before this line (`_ => return` of the index match) |
| 625 | `a.off < 0x57` -> `a.off < 0x56` | `is_ced` already excludes offset 0x56 (the checksum has its own statement), so 0x56 is never judged here whichever way the bound goes |


**`ext/emp.rs`, `ext/vrr.rs`, `earc/dmac.rs`**

| Line | Mutant | Why it cannot change a result |
|------|--------|-------------------------------|
| `emp.rs:248` (twice) | `ds.length >= 3` -> `>= 2`, `payload.len() >= 3` -> `>= 2` | both guard the same indexing `payload[..3]`: the payload is never longer than the declared length, so `payload.len() >= 3` already implies `length >= 3`; and a payload of exactly 2 bytes needs a length of 2, which the first operand (`length >= 3`) excludes before the second is evaluated |
| `vrr.rs:356` | `vrrmin > 0` -> `>= 0` | with VRRMIN = 0, `mmax_v` is `i64::MAX` (line 354) and `m > MAX` is never true |
| `dmac.rs:588` | `self.gap.unwrap_or(0)` -> `1` | a missing gap is 0 ps or 1 ps, and both are below the 100 ms the next statement compares against |

## 5. Not compiled (CFAIL)

`CFAIL` mutants are mutants of types and array lengths that no longer compile (for example `[u8; 3]` -> `[u8; 4]` of a parameter whose callers pass three octets), of suffixes and of shifts whose operand type changes; they are
not counted as killed and have nothing to kill. `scdc.rs:465` (`set_manufacturer(oui: [u8; 3] ...)` -> 4) is such a mutant: the new test `manufacturer_block` calls the function with a three octet array, so the mutant cannot be built.

## 6. Model and testbench bugs found on the way

* **`earc/dmac.rs` `DmacChecker::block_done` panicked on a stream that loses a sub-frame** (`copy_from_slice` of a channel status block shorter than 192 bits, after the preamble of a sub-frame was missing and the sub-frame count slipped by one). Found while writing the test for the `DmPreamble` source mutant at the end of a stream. Fixed in the model (a block that is not complete is not judged and is no reference for the next one); the E2E bench `dmac` and `earc_cm` were rebuilt and rerun on the fixed tree.
* **`rtl/hdmi2_ref/scdc_master.sv` kept clocking after a not-acknowledged address** (fault 18, "SCDC accessed although the sink has no SCDC", also fired `I2C-P7`, so the run was not caught by exactly its own rule). Testbench defect, fixed: the master sends STOP after a NACK of the address (UM10204 3.1.6).
* **`crates/hdmi2-carc/src/tmds20.rs`**: the sink EDID of the `nosc` config declared `LTE_340Mcsc_scramble` without `SCDC_Present`, which rule `HDMI2-E3` correctly reported (the clean `nosc` run failed). Testbench defect, fixed in the EDID generator (10.3.2).
* FAULT=15 (a clock outage that overruns 6.1.3.2 step 3) fires exactly `HDMI2-R13` (one defect, one rule; decision of the earlier lane, `link20.rs` `ratio_resume_late`).
