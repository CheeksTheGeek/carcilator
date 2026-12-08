<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Mutation of `crates/versal-ddr4/src/chk.rs` (the Versal Soft DDR4 port monitor)

Command (tools/mutate/mutate.py, region `chk.rs:241-748`, the whole monitor; 8 workers, `--cap-as 8589934592`, stage 1 = the monitor test binaries, then the whole suite):
`python3 tools/mutate/mutate.py --pkg versal-ddr4 --files crates/versal-ddr4/src/chk.rs --region crates/versal-ddr4/src/chk.rs:241-748:chk --workers 8 --cargo-args=--release --stage1 "chk.rs=clean,monitor,monitor_rules[,monitor_regs,monitor_regs2]"`.
`chk.rs` was not edited during the whole closure (line numbers are stable); only tests were added.

Debug-baseline check (the false-kill trap): `cargo test -p versal-ddr4` (debug) FAILED before this round: `tests/common/mod.rs:17` `i as u8 * 7` overflowed in debug for 5 of the monitor tests. In release it wrapped, so the
earlier partial run (release) was not poisoned, but the trap was real; fixed with `wrapping_mul` in the helper (a test-only change, committed first). After the fix `cargo test -p versal-ddr4` passes in debug. The mutation was run with
`--cargo-args=--release` (the debug suite takes ~9 minutes per full run); the baseline is green in both profiles. No result is `cap-timeout`.

## Result

| | mutants | killed | do not compile | survived |
|---|---|---|---|---|
| round 0 (partial run of the previous lane, `round0-partial-142.tsv`) | 142 | 127 | 9 | 6 |
| round 1 (the remaining mutants, `round1-new-mutants.tsv`) | 381 | 285 | 6 | 90 |
| **total** | **523** | **412** | **15** | **96** |

The 96 survivors were closed in rounds 2-4 (`--only` reruns): **60 killed by new cited tests** (`tests/monitor_regs.rs` 11 tests, `tests/monitor_regs2.rs` 12 tests), **36 equivalent** (arguments below; the final survivor list is
`round4-final-survivors.tsv`). Unexplained survivors: **0**.

The survivor that the previous lane left unexplained, `267 &&->||` (`if o.bvalid && a.bready` decrementing `b_due`), is a real gap: with `||` a `bvalid` held without `bready` (or `bready` alone) decremented the due count and refreshed the settle
timer, so the register compare happened while a write response was still owed. Killed by `b_valid_or_ready_alone_is_not_a_response_handshake`.

## Killed by new tests (60)

AXI4-Lite response protocol: LITE-2 `bvalid` without a write (500), `rvalid` without a read (506), `rvalid` dropped (509), LITE-1 `bresp` (514), the due count (493, 512 x2, 267); register decode ignoring the low two bits (529, 571, 575, 585);
FI registers (567 x3, 572 x2, 571 x2, 575); zero-write bookkeeping (531, 534 x2, 549); EN_IRQ / ON_OFF shadows after a mismatch (557, 625 x4, 635 x4, 636 x3, 643 x2, 646); counter / status attribution (605, 611, 655, 660, 667, 671, 674, 705 x2, 710 x2);
capture registers (590, 719:31, 722, 730 x3, 740, 440). Each test states the rule it pins in its name.

## Equivalent (36), with the argument

| lines | mutants | why no test can tell them apart |
|---|---|---|
| 296, 443 | `or_insert(([0;64],0))` / `unwrap_or(([0;64],0))` 0->1 (4) | the literal shadow's initial byte values or known-mask bit 0 are only read through `lit(i)`, which returns 0 for an unknown byte and the stored byte for a known one; the initial bytes are 0 or unknown-and-read-as-0 either way, and every strobed byte overwrites value and mask |
| 343 | `hold != 0 \|\| fi_hold.2 != 0` 0->1 (2) | with hold = 0 and FI_ECC = 0 the mutant builds a `Kind::Other` poison, which predicts the clean word (never reached: the alternative is consulted only when the clean prediction does not fit); with FI_ECC = 1 (one check-bit flip, a correctable error) the never-cleared hypothesis is unobservable: the corrected data is the clean data and the count / status attribution (INJ-3 for an over-count) does not use it (`tests/monitor_regs2.rs::the_never_cleared_hypothesis_does_not_depend_on_which_register_holds_the_flip` pins that the three spellings give the same reports) |
| 364, 374, 476 | `+= 1` -> `+= 2` of `reads`, `rmws`, `off_reads` (5) | the three counters are only ever compared with 0 (`reads == 0`, `rmws > 0`, `off_reads > 0`) |
| 420 | `==` -> `!=` in the CE-with-ECC-off arm (1) | both arms report V4-DEC-1 |
| 463, 467 | `find(\|i\| known(i) && rdata[i] != w.data[i])` and the 8-byte window of the dump (4) | only the text of the diagnostic changes; the rule id and the decision are the same |
| 518 | `l_ar.pop_front().unwrap_or(0)` 0->1 (1) | the address only reaches `reg_read`, which masks the low two bits (`a & !3`): 0 and 1 are the same register |
| 534 | `v & 1 == 0` 1->0 (1) | makes `zero_written` true while the bit is being written 1, and the next statement (`if v & 1 != 0`) resets it |
| 550, 616 | `rmws = 0` 0->1 (2) | `rmws` is only tested as `> 0` together with `reads == 0`, and every event adds 1 to `reads` or to `rmws`: after a reset to 1 an event through reads has `reads > 0` (false either way) and one through a read-modify-write has `rmws >= 1` (true either way) |
| 615, 609 x2 | `reads = 0` 0->1 and `sup[..]` index in the lost-error branch (3) | after the branch `lost_seen` is true for good, and every use of `reads == 0 && rmws > 0` is guarded by `!lost_seen`; both captures are cleared in the same branch and, with `lost_seen`, no later injection produces a poisoned word, so no capture exists to be suppressed |
| 571 | `matches!(..) && self.ecc_test` `&&` -> `\|\|` (1) | the block recomputes `fi` from `fi_d` / `fi_e`, which is idempotent before a consumption and gives `None` after it (the consumption zeroes both); with `ecc_test` off the FI registers do not exist |
| 652, 688, 689 | `v < want` `<=`; `w && !g` `\|\|`; `rmws > 0` `>=` (3) | 652: `v != want` is already true; 688: both are only reached with `g != w`, where `w && !g` and `w \|\| !g` agree; 689: a status bit that is set implies an event that added to `reads` or `rmws` (the counters are reset together with the status), so `reads == 0` already implies `rmws > 0` there |
| 718, 719 x3 | `a & 0xff` -> `& 0xfe`; the address high word `0x00ff_ffff` -> `0x00ff_fffe` / `0x0100_0000`, `>> 32` -> `>> 33` (4) | `a` is word aligned (bit 0 is 0); the AXI address is 32 bits, so `addr >> 32` is 0 and every mask or shift of it is 0 |
| 730 | `want & 0x00ff_ffff` -> `0x00ff_fffe` (1) | `want`'s low bit is `addr >> 32`'s bit 0 = 0 |
| 731, 732 | `v >> 24` -> `>> 23` / `>> 25`; `want >> 24` in the message (4) | 732: message text only. 731: `gm == 0` decides CAP-2 against INJ-1; `>> 23` doubles the value (same zero test); `>> 25` differs only for the mask byte 1 and requires the shadow's captured mask to be something else than 1, and it never is: the second-beat hypothesis changes the read verdict, not `Cap.mask` (`a_capture_mask_of_the_wrong_beat_is_the_injection_rule_not_the_zero_mask_rule` shows the shadow holds mask 1 there) |

The 15 mutants that do not compile are literal changes of array lengths (`[0;64]` -> `[0;65]`, `64 -> 65` in `[u8; 64]` positions, `[0; 2]` -> `[0; 3]` ...): rustc rejects them.
