# UCIe checker mutation report

Command: `CARGO_TARGET_DIR=<outside the repo> tools/ucie/mutate.sh out.tsv "1 2 3 4"` (every mutant run under `prlimit --as=8589934592 -- timeout 900`).

Mutants: 23 numeric limits hooked with `limu` / `lim_ui` (`docs/ref/ucie/limits.tsv`), each shifted by +1 and -1 (46), plus every one of the 95 rules switched off (95): **141 mutants, 139 killed, 2 survived, 0 not reached**. The census (every test binary passes without a mutation) ran first; every mutant ran under `prlimit --as=8589934592 -- timeout 900` on four worker cores. The four limits added in round 3 (`shp_flits`, `shp_consec`, `shp_expl`, `shp_acks`) and the rules UC-SH, ST, CX, MG, MX are all killed; the two survivors are the same equivalent mutants as before.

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
