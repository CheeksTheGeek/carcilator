Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

# The Versal Soft DDR4 shell (PG353 v1.0, 2025-06-25)

A user design that instantiates the Versal Soft DDR4 Memory Controller with the AXI4 interface runs under Carcilator with no vendor model: the port-exact shell
`ddr4_0` (`tools/memshell/gen_shell.py versal_x72_axi`, 76 ports from Tables 32 and 34 and the guide's Figure 1) contains the controller of `crates/ddr4-mig`, the AXI4 slave and
the ECC register file of `crates/versal-ddr4`, the DFI PHY of `crates/ddr4-dfi` and, on the pins, the DDR4 device models. It is the MIG shell (docs/design/ddr4-mig.md)
with the three differences the guide states:

| | MIG (PG150) shell | Versal Soft DDR4 (PG353) shell |
|---|---|---|
| burst types | FIXED / INCR / WRAP | "Only INCR/WRAP supported", an unsupported awburst / arburst "defaults to an INCR burst type" (Table 32): FIXED (0) and the reserved 3 are executed as INCR (V4-AXI-1) |
| uncorrectable error | `ecc_multiple` only | rresp SLVERR on the beat (Chapter 5, ECC), data not modified (V4-AXI-2) |
| control port | a stub | AXI4-Lite ECC registers (`crates/versal-ddr4-ecc`, `V4-ECC-1..11`) wired to the controller: status, counter, first-error capture (address, data, check bits, burst mask), interrupt, ECC on/off driving `correct_en`, fault injection (FI_D / FI_ECC) |

## Layers

```
AXI4 (s_axi_*) --> remap FIXED/3 -> INCR --> AxiAdapter --> Controller (x72, SECDED) --> DFI --> PHY --> ddr4_comp x9
AXI4-Lite (s_axi_ctrl_*) --> EccRegs <-- ecc_single / ecc_multiple / ecc_err_addr / first-error data+check byte (also from the RMW read phase)
                                |--> correct_en (ECC_ON_OFF), FI_D / FI_ECC --> Controller.fi (XOR after the encoding, first beat of the next write, then cleared)
                                `--> interrupt
```

The controller needed four changes (all in `crates/ddr4-mig`, MIG behaviour unchanged, `cargo test -p ddr4-mig` green): `AppOut.ecc_ce / ecc_ue` (the first erroring beat's data and check byte), the
read phase of a `wr_bytes` read-modify-write now signals its errors (PG353 "Read-Modify-Write Flow": "an ECC error signal is asserted at the native interface" although no data is
returned; the model dropped them: a model bug found by this work), `Controller::fi` / `fi_done` (fault injection hook), `AxiAdapter::{correct_en, ue_slverr}` and per-beat `rresp`.

## Decisions where the guide is silent or contradicts itself (written down, tested)

* CE_FFD: Table 42 says "(corrected) failing data", the Fault Collection text says "undecoded data". The table is followed (V4-CAP-4).
* CE_FFA: Table 41 says "decoded DRAM address", the Fault Collection text says it "converts it to a byte address". The byte address of the 64-byte word is stored (V4-CAP-1).
* The injection lands in the first beat of the next write that reaches the DRAM, after the encoding; a partial write (RMW) is injected into its merged write.
* A read-modify-write whose read phase finds an error logs it (status, counter, capture) and then writes a word with fresh check bits: an uncorrectable error becomes silent data, which is
  why the guide has the signal; a later read of that word reports nothing.
* ECC off: no status / counter / capture update, data returned as read (correct_en low), no SLVERR, FI_D not writable (FI_ECC is: the sentence names the data registers only).
* Control port handshake and responses (OKAY everywhere, reserved registers read 0xDEADDEAD with OKAY) are "defined here": the guide gives no timing and no error response.

## Checking

* `crates/versal-ddr4/src/chk.rs`: the port monitor (AXI4, AXI4-Lite, interrupt pins) with its own shadow of the memory contents, the poisoned words, the registers and the alternative behaviours
  (FIXED executed literally, injection never cleared, error in the second beat, error lost before the encoding). 13 rules `V4-*` + the register file's 11 `V4-ECC-*`
  (`docs/ref/memshell/versal-ddr4-rules.md`, `versal-ddr4-ecc-rules.md`).
* `crates/versal-ddr4/src/fault.rs`: 25 model faults, each caught at the pins by exactly its own rule (`tests/faults.rs`: one run of the directed ECC scenario and one of random traffic per fault).
* `rtl/versal_ddr4/tb_versal.sv`: the independent SV reference (byte model, hand-derived register values, SECDED encoder of its own), run end to end under Carcilator.
* `tools/memshell/run_all.sh <scratch>`: port check, build, clean runs (composed and fast), the 25 fault runs (`+V4_FAULT=<n>`), the 20-seed sweep.

Gates: `cargo test --release -p versal-ddr4 -p versal-ddr4-ecc -p ddr4-mig`, `python3 -I tools/memshell/test_check_ports.py`, `tools/memshell/run_all.sh <scratch>`.

## Results (final tree)

`tools/memshell/run_all.sh <scratch>` (raw output: `docs/ref/memshell/versal-ddr4-e2e-results.txt`): shell ports 76 compared / 0 differences, `test_check_ports.py` 5 damages detected; clean runs
composed and fast: `V4REF: PASS` (1191 checks), Rust monitor `V4: PASS`, 53 register compares, 307 correctable and 3 uncorrectable errors logged, 0 DDR4 / DFI / MIG violations;
25 fault runs, each reported by the Rust monitor as exactly its rule and failed by the SV reference; 24 sweep runs (20 seeds fast, 4 composed), 0 failed. 51 Carcilator runs in all.

Two model bugs found by the bench and fixed in the model (not papered over in the bench): the read phase of a read-modify-write did not signal its errors; the fault injection was applied when
the write reached the DRAM (a register write between the write response and the DRAM write changed the injected bits) instead of when its data was accepted. The benches also had two defects of their
own (strobes outside the valid lanes of an unaligned first beat; a `rready` not re-drawn while waiting), fixed there.

## Version history

PG353's Revision History (2021-11-03, 2023-10-18, 2024-11-13, 2025-06-25) names none of the clauses above; every rule is dated 2021-11-03 (the earliest on disk) and unchanged since. The
model's own history: v0.1 register file (`versal-ddr4-ecc`, V4-ECC-1..9); v0.2 FI_D write gating and self-clearing (V4-ECC-10, 11), the shell core, the monitor, the faults.
