<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# nvme mutation report (round 3)

Two drivers, both run on the tree of round 3 (re-cite to Base 2.4, V25 to V48):

1. `tools/nvme/mutate.sh` (`tools/nvme/mutation-results.tsv`): the 40 numeric limits hooked with `lim("<name>", ..)` in `crates/nvme/src`, each shifted by +1 and by -1
   (80 mutants), and every one of the 119 rules of `docs/ref/nvme/rules.md` switched off (`off:<id>`, V25 to V48 included): **199 mutants, 198 killed,
   1 equivalent, 0 unexplained** (the run prints `unexplained: 0`).
2. `tools/mutate/mutate.py --pkg nvme --cap-as 8589934592` over every file of `crates/nvme/src` (13 files; 674 mutants built and run, 1 more did
   not compile): the source mutants disable / cond / invert / lit / cmp / logic at every rule-emission site. The first run (suite without the
   `20_seeds` tests, which `mutate.sh` skips too; debug profile) gave **593 killed, 80 survived, 1 CFAIL** (`0xffff_ffff -> 4294967296` does not fit a `u32`, not
   counted). The survivors were closed by new cited tests (below) or are equivalent mutants (below); the final reruns of the survivors ran the whole suite
   including the `20_seeds` tests.

Final state: **0 unexplained survivors.**

## `mutate.sh`: the one equivalent mutant

| Mutant | Why no test can tell it apart |
|--------|-------------------------------|
| `mdts:+1` | a transfer is a whole number of logical blocks (at least 512 bytes), so MDTS + 1 byte and MDTS bound the same legal sizes (`tools/nvme/mutation-explained.tsv`). |

## Source mutants closed by new tests (`crates/nvme/tests/boundaries.rs`)

Every survivor of the first run was a place the test suite did not probe at the exact limit or per bit. Each is now killed by a test that sits on the
limit, one beyond it, and the neighbouring field.

| Site (`crates/nvme/src/checker/...`) | Rule | Closed by |
|--------------------------------------|------|-----------|
| `ident.rs` 198 (`ver == 0`) | NVME-V27 | `identify_version_zero_is_wrong_even_when_vs_reads_zero` |
| `ident.rs` 239 (`lpa & 0x80`) | NVME-V37 | `lpa_bit_7_is_the_only_reserved_bit_checked_statically` |
| `ident.rs` 251 (`vs >= 1.2`) | NVME-V39 | `wctemp_and_cctemp_must_be_reported_from_revision_1_2_exactly` |
| `ident.rs` 351 / 353 (LPA after the three log pages, served set) | NVME-V37 | `lpa_with_mlps_and_cses_but_no_other_bits_is_accepted_after_the_three_log_pages` |
| `ident.rs` 359 (VWC.FB against Flush, `fb != 0`, `\|\|`, `!=`) | NVME-V43 | `flush_of_all_namespaces_is_checked_against_fb_in_every_revision` |
| `ident.rs` 467 (`min(2047)`) | NVME-V30 | `the_last_identifier_of_a_full_controller_list_is_checked_for_order` |
| `mod.rs` 544 (`v >> 16`) | NVME-V24 | `crto_needs_a_nonzero_crwmt_and_a_zero_crimt_without_crims` (bit 15 of CRWMT and bit 31 of CRIMT added) |
| `mod.rs` 587, 582 (PBA dword and bit of a held vector, 65-vector table) | NVME-I7 | `the_pba_of_a_held_vector_is_checked_at_its_own_bit_in_its_own_dword` |
| `mod.rs` 594, 595, 601 (CAP reserved bits 23:19, 63:62) | NVME-V5 | `cap_reserved_bits_each_raise_nvme_v5_and_their_neighbours_do_not` (CAP[61] NSSES and CAP[18:17] stay legal) |
| `mod.rs` 604 (`mpsmin > mpsmax`) | NVME-V5 | `mpsmin_equal_to_mpsmax_is_legal_above_it_is_not` |
| `mod.rs` 610 (the eleven defined VS values) | NVME-V6 | `vs_must_be_one_of_the_eleven_defined_versions` (every value, one below, one above) |
| `mod.rs` 633, 641 (RDY clear and shutdown windows, `>` vs `>=`) | NVME-V2, V3 | `rdy_may_stay_set_for_the_whole_window_plus_the_margin_after_en_is_cleared`, `shutdown_may_take_the_whole_window_plus_the_margin` |
| `mod.rs` 651, 658, 660 (AQA / ASQ / ACQ read back) | NVME-V4 | `aqa_asq_and_acq_read_back_what_was_written` |
| `mod.rs` 733 (CC fields frozen while enabled) | NVME-R6 | `cc_mps_css_and_ams_are_each_frozen_while_enabled` |
| `mod.rs` 747 (ASQS / ACQS each at least two) | NVME-R3 | `the_two_admin_queue_sizes_are_each_at_least_two` |
| `mod.rs` 752 (`mpsmin <= mpsmax`) | NVME-R5 | `mps_may_be_the_only_page_size_when_min_equals_max` |
| `mod.rs` 758 (`w % page != 0`, `\|\|` with the 4 KiB test) | NVME-R4 | `admin_queue_base_addresses_are_aligned_to_the_selected_page` |
| `mod.rs` 780 (EN cleared with RDY 0) | NVME-R8 | `clearing_en_while_rdy_is_still_0_is_the_enable_toggle_rule` |
| `mod.rs` 891 (CQ head doorbell of a missing queue) | NVME-D5 | `a_doorbell_of_a_queue_that_does_not_exist_is_nvme_d5_for_both_kinds` |
| `mod.rs` 951 (LSUPP / CSUPP / FSUPP dword counts) | NVME-V23 | `the_supported_lists_hold_zero_or_bit_0_in_every_dword_of_their_own_length` |
| `mod.rs` 982 (SMART read of 96 bytes) | NVME-V14 | `smart_counters_are_compared_for_a_read_of_96_bytes_or_more` |
| `mod.rs` 1039 (SQES / CQES each) | NVME-V11 | `either_entry_size_alone_is_nvme_v11` |
| `mod.rs` 1513, 1603 (valid command that fails, admin and I/O) | NVME-V10 | `a_valid_admin_or_io_command_that_fails_is_nvme_v10` |
| `mod.rs` 1560 (Compare judged only for a valid command with data) | NVME-V8 | `a_compare_whose_data_was_never_seen_is_not_judged` (null PRP1; deliberately invalid Compare with its data) |
| `mod.rs` 1731 (INTMS covers vectors 0 to 31) | NVME-I2 | `pin_and_msi_interrupt_masking_covers_vectors_0_to_31_only` |

## Source mutants that are equivalent (written arguments)

| Mutant | Argument |
|--------|----------|
| `ident.rs:359` `vs >= VS_1_4` -> `>` | When `fb == 0` and the version is at least 1.4 the static check of NVME-V43 (VWC.FB 00b from revision 1.4) has already reported the same rule at Identify time; the recheck at the Flush adds a second report of the same rule, which `rules()` de-duplicates. The set of rules raised cannot differ. |
| `mod.rs:731` `Cap::decode(0)` -> `decode(1)` | The decoded CAP is used there only for MPSMIN and MPSMAX (`write_cc`); the mutation flips MQES bit 0, a field that is not read in that function. |
| `mod.rs:582` PBA range `8` -> `7` | A read of the PBA is a 4-byte aligned dword (offsets 0 and 4 of each quadword); both are inside a range that ends at +7 as well as at +8. |
| `mod.rs:582` PBA range `8` -> `9` | The extra offset is one dword past the table; the held-vector filter `x / 32 == word` selects vectors `x < vectors <= 64 * n`, so the extra word selects none. |
| `mod.rs:582` PBA range `64` -> `63` | The range only grows (`ceil(vectors / 63) >= ceil(vectors / 64)`); the added dwords lie beyond the last vector of the table and select no held vector, as above. |
| `mod.rs:758` the five mutants of the inner `w & 0xfff != 0` (`0xfff` -> `4094` / `4096`, `!=` -> `==`, `0` -> `1`) and of the inner `w % page != 0` (`0` -> `1`), and `&&` -> `\|\|` | The condition is `A && (X \|\| A)` with `A = w % page != 0` and `X = w & 0xfff != 0`. `X` implies `A` (a page is at least 4 KiB), so the condition is `A`, and `A || X` is `A` as well. A mutation of `X` alone, or of the second `A` (with `A` already true in the outer conjunct, the 4 KiB-aligned case makes `w % page != 1` true as well), cannot change the value. (The mutants that do change it, `\|\|` -> `&&`, `!=` -> `==` at the second `A` and `0` -> `1` of the outer `A`, are killed by `admin_queue_base_addresses_are_aligned_to_the_selected_page`.) |
| `mod.rs:1389` `sct > 2` -> `sct > 3` | `Status::is_defined()` is false for every SCT above 2, so the left operand of `\|\|` already covers the case: the two forms are the same predicate. |
| `mod.rs:1658` `v & 0xf` -> `v & 14` | The value is compared with `> 3` (PMRSZU 0h to 3h); bit 0 never changes whether a 4-bit value exceeds 3, so masking it changes nothing. |

## Counts

* `mutate.sh`: 199 mutants, 198 killed, 1 equivalent, 0 unexplained.
* `mutate.py` over `crates/nvme/src`: 674 built and run + 1 not compiled. First run 593 killed / 80 survived. After the new tests, a rerun of the
  80 left 14 survivors; the whole suite (release, including the `20_seeds` tests, no `--skip`) on those 14 killed 1 (`mod.rs:1560`, by
  `a_compare_whose_data_was_never_seen_is_not_judged`) and left the 13 equivalent mutants above alive. Total: 661 killed by tests, 13 equivalent
  with the arguments above, 0 unexplained, 1 not compiled. (A run of the same 14 under the debug profile hit the 3000 s cap; the tool reports
  that as `cap-timeout`, which is not counted as a kill here.)
* New tests of this round for the mutation closure: 25 test functions in `crates/nvme/tests/boundaries.rs` (each with a comment naming its
  rule), plus the extended `crto_needs_a_nonzero_crwmt_and_a_zero_crimt_without_crims`.

## Reproduce

```
CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane>-lim tools/nvme/mutate.sh /tmp/out.tsv "11 12 13 14 15"
MUT_CORES="1-15" CARGO_TARGET_DIR=/mnt/bulk/carc-target/<lane>-mut tools/mutate/mutate.py --pkg nvme \
    --files $(find crates/nvme/src -name '*.rs') --out src.tsv --workers 10 --cap-as 8589934592 --cargo-args "-- --skip 20_seeds"
# survivors, with the whole suite:  ... --only src.tsv --timeout 3000
```
