# UCIe checker mutation report

Command: `CARGO_TARGET_DIR=<outside the repo> tools/ucie/mutate.sh out.tsv "1 2 3 4"` (every mutant run under `prlimit --as=8589934592 -- timeout 900`).

Mutants (round 4 final tree): 25 numeric limits hooked with `limu` / `lim_ui` (`docs/ref/ucie/limits.tsv`), each shifted by +1 and -1 (50), plus every one of the 103 rules switched off (103): **153 mutants, 151 killed, 2 survived, 0 not reached**. The census (all 20 test binaries pass without a mutation) ran first; every mutant ran under `prlimit --as=8589934592 -- timeout 900` on six worker cores. The two limits added in round 4 (`acm_resend_flits`, `lsi_requests_per_enable`) and the rules UC-CP1 .. CP5 are all killed (`tests/negatives.rs`, `tests/acm.rs exactly_one_request_per_enable_is_legal_a_second_is_not_until_the_enable_is_written_again`); the two survivors are the same equivalent mutants as before.

A mutated-limit mutant that no test reached would be reported `na`; there are none.

## Survivors, explained (both equivalent mutants)

| Mutant | Why it cannot be killed |
|---|---|
| `postamble_ui:-1` (postamble limit 15 instead of 16 UI) | The two limits differ only for a clock that stops exactly 15 UI after the last frame. An odd postamble ends with the clock high and the park to differential low is one more clock edge, so a 15 UI postamble is observed as 16 edges after the frame; the checker, which sees pins on a 125 ps tick grid, never observes 15. 14 UI is the first value that is killed. |
| `f2_idle_ui:-1` (a pause in a 68B data stream is reported from 15 UI instead of 16) | Valid frames stay on the 8 UI grid (UC-MB1), so the gap between two frames is a multiple of 8 UI: 0, 8, 16, 24 ... A limit anywhere in 9 .. 16 reports exactly the same gaps, so 15 and 16 cannot be told apart; the +1 mutant (17) is killed by `tests/boundary.rs::a_gap_in_a_68b_stream_is_allowed_up_to_16_ui`, which pins the 8 UI / 16 UI step. |

## Survivors fixed by a new test during this run

| Mutant | Survived because | Killed by |
|---|---|---|
| `sb_word_ui:+1` | the word-length comparison at the start of the next word only runs when the next word begins within 3 UI of the previous one, a path no test had reached with a correct 64 UI word | `tests/boundary.rs::words_closer_than_3_ui_are_judged_by_their_length_and_gap_only` |

## Round 8 survivors, explained

| Mutant | Why it cannot be killed |
|---|---|
| `rlt.rs:57 lit 1->0` (`self.acc[x] ^= b & 1 == 1`, the parity accumulator of a retimer data stream; the survivor is the one that complements the contribution of every byte: `== 0`) | `acc[x]` is compared with a received parity byte only when `due()` holds, that is after a full interval of `DATA_PER_N * n` = 1,024 * n bytes (`interval()`), and every parity class `x` (index `count % acc.len()`) has then collected exactly `1024 * n / acc.len()` bytes; `acc.len()` divides 1,024 (a power of two), so that number of bytes per class is even. The mutant xors the complement of each byte's bit 0, i.e. it adds `1` per byte to the class parity, and an even number of such additions cancels (`b ^ 1 ^ 1 = b`). The compared value is therefore unchanged for every input; the only difference is in the intermediate value of an unfinished interval, which no output reads (`parity()` returns `None` unless `due()`, and the counters restart after the last parity byte). |

## Hand mutants of `lr_decide` (rtl/ucie_ref/ucie_die.sv, round 8, lane uciemut2)

Each mutant was built and run against the adv / advr data lane repair runs (`RUN_FILTER=UCIE_STUCK` 26 runs, then `UCIE_LATE` 6 runs of `tools/ucie/run_all.sh adv advr`); the unmutated tree passes all of them (`ucie runs: 26, match: 26`).

| # | Mutant | Result |
|---|---|---|
| H1 | the Transmitter reversal undone is dropped (`fp[q]` for `fp[tx_rev ? N-1-q : q]`) | killed: advr runs `UCIE_STUCKSV=5`, `UCIE_STUCKSV=3,4 +UCIE_STUCKRUST=33,60`, `UCIE_LATESV=3` |
| H2 | a second repair in MBINIT.REPAIRMB is accepted (`if (1'b0) lr_res = 2`) | killed: adv / advr `UCIE_STUCKSV=5 +UCIE_RETESTSV=40` (round 10) |
| H3 | `c > 2` becomes `c > 3` (three failed lanes in a group announced as a repair of two) | killed: adv / advr `UCIE_STUCKSV=3,4,5 +UCIE_HEALSV=1` (`id_windows` 9 > 8, 13 > 12; round 10) |
| H4 | `c > 2` becomes `c > 1` | killed: adv `UCIE_STUCKSV=5,20`, `3,4,33,62`, `5 +LATESV=20` |
| H5 | repairs are not cumulative (`nm = fp`) | killed: adv `UCIE_STUCKSV=5 +UCIE_LATESV=20` |
| H6 | the second repaired lane is the third failed one (`c == 3`) | killed: adv `UCIE_STUCKSV=5,20`, `3,4,33,62` |
| H7 | empty marker 0x00 instead of 0xFF | killed: adv `UCIE_STUCKSV=32`, `63`, ... |
| H8 | `lr_applied` never set | killed: adv / advr `UCIE_STUCKSV=5 +UCIE_RETESTSV=40` (round 10) |
| H9 | only the first group of 32 is decided | killed: adv `UCIE_STUCKSV=63`, `32` |

Round 10 (lane uciehm) killed the three survivors; all nine mutants re-run on the final tree (`hm.py`, `RUN_FILTER=UCIE_STUCK` 30 runs and `UCIE_LATE` 6 runs of adv / advr, unmutated tree 30 / 30 and 6 / 6 match):
* H2 / H8: `+UCIE_RETESTSV=n` (`+UCIE_RETESTRUST=n`): lane n of the module's (Rust die's) Transmitter sticks once the Rust die is in MBINIT.REPAIRMB (state 0x25) and the repair of that direction has been applied (`Phy::lane_repairs`), so only the test repeated after the repair fails. UCIe 4.0 4.5.3.3.6 step 6: "If post repair Lane errors are logged in Step 5, the UCIe Module must exit to TRAINERROR after performing the TRAINERROR handshake." Runs `adv|advr +UCIE_STUCKSV=5 +UCIE_RETESTSV=40`: `trainerrors>=1,dlrep_sv_tx>=2`. A second repair accepted (H2) or `lr_applied` unset (H8) means no TRAINERROR, `trainerrors<=0`: mismatch.
* H3: `+UCIE_HEALSV=1` (`+UCIE_HEALRUST=1`): the `+UCIE_STUCKSV` lanes heal at the first TRAINERROR. Three failed lanes in a group of 32 (4.5.3.3.6 step 4: more failures than the repair capability) go to TRAINERROR at once; the mutant announces a repair of two lanes first and goes to TRAINERROR only after the repeated test, so `dlrep_sv_tx` (a snapshot at the end of the run, after the retry) is 0 in both. The observable that differs is the number of Per Lane ID windows: adv 8 / advr 12 on the correct decision, one more with the mutant; runs `adv|advr +UCIE_STUCKSV=3,4,5 +UCIE_HEALSV=1` with `trainerrors>=1,trainerrors<=2,dlrep_sv_tx<=0,id_windows<=8` (advr `<=12`). The window counts are measured values of the correct tree.
