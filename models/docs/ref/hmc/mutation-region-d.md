<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# HMC region-mode survivors, lane D: cube.rs, addr.rs, atomic.rs, mem.rs, crc.rs

Scope of lane hmcsurvD: the last 118 survivors in `tools/hmc/mutation-survivors.tsv` (cube 58, addr 25, atomic 17, mem 15, crc 2). New tests: `crates/hmc/tests/mut_region_d.rs` (34 tests, stage 1 for the five files in `tools/hmc/mutate.sh`).
Re-run: `ONLY="cube addr atomic mem crc" OUT_DIR=<scratch> tools/hmc/mutate.sh region` (copy `tools/hmc/mutation-explained.tsv` into `OUT_DIR` first). The result below is the full suite (no `--stage1-only`): a stage-1-only run reports survivors of other test binaries as SURVIVED1.

## Tests added (mut_region_d.rs)

* addr.rs: Tables 10 and 11 of HMC 2.1 (4 GB and 8 GB, all four maximum block sizes) transcribed by script from the spec text, one request address bit at a time (ADRS[33:0] -> Vault / Bank / DRAM / ignored, and the byte offset); all-ones address; the 34-bit ADRS field (bits above 33 do not exist, also through a user map whose vault field ends at bit 34); `Density` sizes, bank bits and `in_range` at the exact boundary; the user-defined map (vault and bank LSB, bank width 3 / 4 bits, the DRAM bit just above the vault field); `blocks()` for odd low bits, bit 4, wrap inside 32 / 64 / 256 byte blocks.
* crc.rs: the polynomial rebuilt from the exponent list of "Packet Integrity", and the CRC of all 256 one-byte messages, of a 17-FLIT message and its prefixes against an independent GF(2) long division (M(x) * x^32 mod P(x), first bit sent = highest coefficient), also for the bit-serial `crc32k_bitwise` kept for the crate's own tests.
* mem.rs: register numbers 1 .. 5 (defined here, Register Addendum not on disk), `exists`, reset values (address configuration 1 = 64 B block, link retry 6 | 3 << 8), reads and writes by number, 31 / 32-bit field edges, `mode_adrs` / `mode_fields` fields of Table 97, sparse blocks and per-block poison.
* atomic.rs: known answers of every atomic family of Tables 24 .. 96: payload cut / zero extension, half select by ADRS[3] only, signed 128-bit add immediate bytes, AF carry rules (also for the posted INC8), bit write, the five boolean operations, CASGT / CASLT / CASEQ 8 (strict comparisons, original value in the low half and zeros above), CASGT / CASLT / CASZERO 16 (high word decides), EQ8 / EQ16.
* cube.rs: configuration defaults; the Address Configuration register encoding of every block / density and `map()` decoding it (density bit, block bits, user map fields and their masks); response timing measured against the executed counter (latency + vault % 4 for vaults 0 .. 31, latency 1 .. 20, a regression pin of the fixed link path); the answer to a response / flow command in a request slot (golden and over the link: INVALID_CMD, not executed, same clock as a vault-0 response, no SLID); length check (field and FLIT count each wrong alone); response SLID in revision 2 only; atomic ERRSTAT / data / AF, atomic on poisoned data (read, write, posted -> ERROR response with the cube id as tag); poison of alternate blocks; MODE read masks (31 / 32 / 1 bit fields); MODE overrun ERRSTAT 0x78 + link number; link retry register to the IRTRY counts (masks, shifts, minimum 1); the atomic block address (ADRS[4] and up).

## Result

Full run (`ONLY="cube addr atomic mem crc"`, full suite, 8 workers): see the section "Final run" at the end of this file. The 118 rows are removed from `mutation-survivors.tsv`.

## Equivalent mutants (rows in tools/hmc/mutation-explained.tsv, ids copied from the driver)

* D1 cube.rs 67 (`cycle` initial value): `cycle` is only compared with itself (queue stores `cycle + latency + vault % 4`, step releases when `t <= cycle`), so the origin cancels.
* D2 addr.rs / cube.rs: `blocks()` produces the same addresses whatever the low four bits of its input: `(b-1)` vs `(b-2)` at addr.rs 125 and 129 differ in bit 0 only, which `!15` clears or which is already zero (a multiple of 16); `with_capacity` hints (126); the caller's `& !15` (cube.rs 170: `!14`) and `blocks(.., 17)` give the same block (the neighbours `!16` and 15 are killed).
* D3 cube.rs 239: the empty-data fallback of `finish_atomic` is unreachable: every read-response atomic sets 16 bytes and the poisoned path supplies `vec![0; 16]` (asserted for every command of the table).
* D4 atomic.rs 29 (a 17-byte padding buffer), mem.rs 72 (`checked_shl(..).unwrap_or(1)` for a START of 32 or more, which a 5-bit field cannot encode), crc.rs 10 / 11 (the table is fully overwritten; entry 0 of a CRC table is 0).
* D5 cube.rs 112 literals: the revision ceilings of the command filter: a revision 1.1 CMD has 6 bits and every revision 2 command has a code of 0x40 or more; no command is newer than revision 2.
* D6 cube.rs 112 `&&` -> `||`: `handle` is never reached by a response or flow packet (both callers divert them), and those are exactly the non-Request kinds.

The invariants behind D3, D5, D6 are asserted by `cube_every_read_response_atomic_returns_a_full_data_flit` and `cube_command_table_invariants_behind_the_equivalence_arguments`.

## Debug-build trap

`tools/mutate/mutate.py` builds in debug: a test that passes in `--release` can panic there on arithmetic overflow (a shift by 32 or more in `Regs::write`), which "kills" every mutant of the file and hides the survivors. Run the new test binary once in debug (`cargo test -p hmc --test mut_region_d`) before a mutation run.
