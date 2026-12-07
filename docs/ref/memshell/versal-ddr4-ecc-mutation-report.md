<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# versal-ddr4-ecc mutation report

`tools/mutate/mutate.py --pkg versal-ddr4-ecc` on `crates/versal-ddr4-ecc/src/lib.rs`, token region `128-238` (the whole `EccRegs` impl), each mutant built and tested with
`cargo test --release -p versal-ddr4-ecc` (8 workers, 8 GiB cap, 900 s timeout). Raw rows: `versal-ddr4-ecc-mutation-results/`.

| run | what | killed | survived | does not compile |
|---|---|---|---|---|
| run1 | 167 mutants | 143 | 20 | 4 |
| run2 | the 20 survivors after `tests/mutants.rs` | 12 | 8 | |
| run3 | `lib.rs:203` after the odd-offset write test | 1 | 0 | |

Final: 156 killed, 7 survivors (all in the fault-injection branches, below), 4 do not compile.

## Closed by tests (`tests/mutants.rs`)

UE_FFD[95:64] / [127:96] offsets and data indices and the 16-bit UE_FFE (`lib.rs:189-191`), word addressing of reads and writes (`off & !3`, `lib.rs:176, 203`),
independent clearing of CE_STATUS and UE_STATUS (`lib.rs:209`), FI_D[127:96] needing ECC_TEST as well as a 144-bit width (`lib.rs:232`).

## Equivalent survivors (mutants of the injected faults themselves)

The seven survivors sit inside the branches that implement a `Fault` (`lib.rs:137` `IrqIgnoresEnable`, `196` `ReservedReadsZero`, `206` and `220` `StatusWritesZeroClear` / `StatusSetByWrite`). They change
how the injected defect misbehaves, not the model: a fault-free build never reaches them (`fault()` is `None` without the `fault` feature), and under the fault the mutated defect is still caught by the same rule
(a reserved register that reads 1 instead of 0 is still not 0xDEADDEAD; a status bit cleared by a write whose bit 1 and bit 0 are both clear is still cleared by `write(0x00, 0)`; and so on), so the test
verdict is unchanged by construction.

## Update after V4-ECC-10 / V4-ECC-11 (FI_D gating, `injection()` / `injected()`; the region is now `lib.rs` 135-262)

| run | what | killed | survived | does not compile |
|---|---|---|---|---|
| run4 (`run4-after-eccFI.tsv`) | all 187 mutants of the new region | 169 | 8 | 10 |
| run5 (`run5-injection.tsv`) | `lib.rs:150` after `mutants.rs::injection_is_pending_with_either_register_alone` | 1 | 0 | |

Final: 170 killed, 7 survivors (the same seven equivalents as above: the branches that implement a `Fault`, `lib.rs:144, 220, 231, 245`), 10 do not compile (not counted).
The one new survivor was real: `&&` -> `||` in `injection()` (an injection pending with only one of FI_D / FI_ECC set was invisible to the first test); closed by the test named in run5.
