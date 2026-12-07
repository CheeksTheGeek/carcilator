# Versal Soft DDR4 shell (PG353 v1.0, 2025-06-25): rule catalogue

Generated from `crates/versal-ddr4/src/rules.rs` (the shell, `V4-*`; the ECC register file's `V4-ECC-*` are in `versal-ddr4-ecc-rules.md`). History: PG353's Revision History
(2021-11-03, 2023-10-18, 2024-11-13, 2025-06-25) has no entry that names these clauses, so every rule is dated by the earliest revision on disk, 2021-11-03, unchanged since.
"defined here" marks a limit the guide does not give. Each rule has the fault(s) listed; `tests/faults.rs` proves each is reported at the pins by exactly its rule.

| ID | clause | limit | fault(s) | rule |
|---|---|---|---|---|
| V4-AXI-1 | Table 32 (s_axi_awburst, s_axi_arburst) | awburst / arburst 0 (FIXED) and 3 (reserved) | FixedKept, ReservedAsFixed | only INCR and WRAP are supported: any other burst type is executed as INCR (the beats walk up the addresses; the MIG's FIXED does not exist here) |
| V4-AXI-2 | Chapter 5, ECC ("SLVERR response is seen on the read response bus") | rresp = 2 (SLVERR) on an uncorrectable error, ECC_ON_OFF = 1 | CeAsSlverr, UeOkay | a read beat whose word has an uncorrectable error is answered SLVERR and its data is not modified; every other read beat (clean, correctable, or any beat while ECC_ON_OFF = 0) is OKAY (defined here: the guide names only the SLVERR case) |
| V4-DATA-1 | Table 32 (AXI4 slave) | none | DataFlip | read data is what the last write left in the word (a write with strobes changes only the strobed bytes) |
| V4-DEC-1 | Chapter 5, ECC Enable/Disable | ECC_ON_OFF | DecodeIgnoresOnOff | ECC_ON_OFF = 1 asserts correct_en: a correctable error is corrected in the returned data; = 0 the data is returned as read from the DRAM, errors uncorrected and unrecorded |
| V4-INJ-1 | Chapter 5, Fault Injection; Table 33 (C_ECC_TEST) | first data beat | FiBeat1 | an injected error lands in the first beat of the next write only (ecc_single / ecc_multiple bit 0, CE_FFA[24] / UE_FFA[24]) |
| V4-INJ-2 | Chapter 5, Fault Injection | after the encoding | FiBeforeEncode | the XOR is placed after the ECC encoding: the check bits are those of the uncorrupted data, so the flipped bits are seen as errors on read |
| V4-INJ-3 | Tables 56-61 (FI_D*, FI_ECC) | one write | FiRepeats | an injection corrupts the next write only; later writes are clean |
| V4-CAP-1 | Fault Collection (CE_FFA converts ecc_err_addr to a byte address) | byte address of the 64-byte word | CapAddrWords | CE_FFA / UE_FFA[55:0] hold the byte address of the failing word (defined here: the word's byte address; Table 41's text says decoded DRAM address, the Fault Collection text says byte address) |
| V4-CAP-2 | Tables 41, 49 (CE_FFA[63:56], UE_FFA[63:56]) | 8 bits | CapMaskDropped | CE_FFA[63:56] holds ecc_single and UE_FFA[63:56] ecc_multiple of the logged access: bit 24 is the first beat |
| V4-CAP-4 | Tables 42-47, 51-53 (CE_FFD, CE_FFE, UE_FFD, UE_FFE) | first erroring beat | CapDataZero | CE_FFD holds the (corrected) data and CE_FFE the check byte of the first beat with a correctable error, UE_FFD the data as read and UE_FFE the check byte of the first beat with an uncorrectable error (Table 42 says corrected; Fault Collection says undecoded: the table is followed) |
| V4-CAP-3 | Chapter 4, Read-Modify-Write Flow | RMW read phase | RmwErrorDropped | an error found by the read phase of a wr_bytes read-modify-write is signalled (status, counter, capture) although no data is returned |
| V4-LITE-1 | Table 34 (s_axi_ctrl_bresp, s_axi_ctrl_rresp); Table 35 | resp = 0 | LiteSlverrReserved | every control access, including reserved registers (which read 0xDEADDEAD), is answered OKAY (defined here: the guide gives no error response) |
| V4-LITE-2 | AXI4-Lite (IHI0022 A3.2.1 handshake) | none | LiteBDrops | bvalid / rvalid only after the request's handshakes (AW and W / AR), one response per request, held until bready / rready (defined here: the guide gives no timing) |
| V4-LITE-3 | Tables 35-39 (register read/write) | none | LiteWriteOnAw | a write takes effect with its own W data once AW and W have both handshaken, in either order, and reads back |

Register file faults forwarded to the E2E bench (`+V4_FAULT=<n>`): ReservedReadsZero, StatusWritesZeroClear, IrqIgnoresEnable, OnOffResetWrong, OffStillRecords, CntWraps, CeFirstOverwritten, CeNotRearmed, UeFirstOverwritten.

At the pins the monitor (`crates/versal-ddr4/src/chk.rs`) attributes a disagreement with its shadow to a rule by the hypothesis the observation fits (the burst type executed literally, the
injection never cleared, the error in the second beat, the error lost before the encoding); once a fault is diagnosed the shadow adopts the shell's behaviour so that one fault is one report.
