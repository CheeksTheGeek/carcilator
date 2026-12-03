# UCIe checker mutation report

Command: `CARGO_TARGET_DIR=<outside the repo> tools/ucie/mutate.sh out.tsv "1 2 3 4"` (every mutant run under `prlimit --as=8589934592 -- timeout 900`).

Mutants: 15 numeric limits hooked with `limu` / `lim_ui`, each shifted by +1 and -1 (30), plus every one of the 62 rules switched off (62): **92 mutants, 91 killed, 1 survived, 0 not reached**.

A mutated-limit mutant that no test reached would be reported `na`; there are none.

## Survivor, explained (equivalent mutant)

| Mutant | Why it cannot be killed |
|---|---|
| `postamble_ui:-1` (postamble limit 15 instead of 16 UI) | The two limits differ only for a clock that stops exactly 15 UI after the last frame. An odd postamble ends with the clock high and the park to differential low is one more clock edge, so a 15 UI postamble is observed as 16 edges after the frame; the checker, which sees pins on a 125 ps tick grid, never observes 15. 14 UI is the first value it can tell apart and is covered by `tests/boundary.rs::the_clock_runs_16_ui_after_the_last_frame`. The mutant is behaviourally equivalent to the original on every input the model can produce. |

## Survivors fixed by a new test during this run

| Mutant | Survived because | Killed by |
|---|---|---|
| `sb_word_ui:+1` | the word-length comparison at the start of the next word only runs when the next word begins within 3 UI of the previous one, a path no test had reached with a correct 64 UI word | `tests/boundary.rs::words_closer_than_3_ui_are_judged_by_their_length_and_gap_only` |
