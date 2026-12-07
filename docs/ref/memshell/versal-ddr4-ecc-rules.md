# Versal Soft DDR4 (PG353 v1.0) ECC register file: rule catalogue

Generated from `crates/versal-ddr4-ecc/src/lib.rs`. Clauses cite PG353 v1.0 (2025-06-25). History: PG353's Revision History (2021-11-03, 2023-10-18, 2024-11-13, 2025-06-25) has no entry that names the
ECC register map, so every rule is dated by the earliest revision on disk, 2021-11-03, and unchanged since. Each rule has the fault(s) listed; `tests/rules.rs` proves each is reported by exactly its rule.

| ID | clause | limit | fault(s) | rule |
|---|---|---|---|---|
| V4-ECC-1 | Table 35 and the sentence above it | offsets 0x00-0x0C, 0x100-0x10C, 0x180, 0x1C0-0x1C4, 0x200-0x20C, 0x280, 0x2C0-0x2C4, 0x300-0x30C, 0x380 | ReservedReadsZero, StatusSetByWrite | reads of reserved or write-only registers return 0xDEADDEAD; writes to read-only or reserved registers are ignored |
| V4-ECC-2 | Table 36 (ECC_STATUS) | bit 1 CE_STATUS, bit 0 UE_STATUS | StatusWritesZeroClear | each status bit is set by the first occurrence of its error type and cleared only by writing 1 to it; a write cannot set it |
| V4-ECC-3 | Table 37 (ECC_EN_IRQ) | bit 1 CE_EN_IRQ, bit 0 UE_EN_IRQ | IrqIgnoresEnable | the Interrupt output is (CE_STATUS and CE_EN_IRQ) or (UE_STATUS and UE_EN_IRQ) |
| V4-ECC-4 | Table 38 (ECC_ON_OFF) | reset value = C_ECC_ONOFF_RESET_VALUE | OnOffResetWrong, OffStillRecords | with ECC_ON_OFF = 0 an error is neither corrected-and-counted nor recorded on read (generation on write stays on); with 1 every error is captured |
| V4-ECC-5 | Table 39 (CE_CNT), "CE_CNT" text | 8 bits, saturating at 0xFF | CntWraps | CE_CNT counts correctable errors, does not wrap at its maximum and can be cleared or preset by a write |
| V4-ECC-6 | Tables 40-47 (CE_FFA, CE_FFD, CE_FFE) | address bits [55:0], ecc_single in [63:56] | CeFirstOverwritten, CeNotRearmed | the first correctable error's address, ecc_single, corrected data and ECC are held until CE_STATUS is cleared, which re-arms the capture |
| V4-ECC-7 | Tables 48-51 (UE_FFA, UE_FFD, UE_FFE) | address bits [55:0], ecc_multiple in [63:56] | UeFirstOverwritten | the first uncorrectable error's address, ecc_multiple, uncorrected data and ECC are held until UE_STATUS is cleared, which re-arms the capture |
| V4-ECC-8 | Table 35 note 2 | ECC_TEST = 1 | InjectAlwaysThere | FI_D* and FI_ECC exist only when the ECC_TEST parameter is 1: write-only, otherwise reserved |
| V4-ECC-10 | Chapter 5, ECC Enable/Disable | ECC_ON_OFF = 0 | FiWritableWhenOff | FI_D0-FI_D3 are not writable while ECC_ON_OFF = 0 (FI_ECC is, as the sentence names the data registers only) |
| V4-ECC-11 | Tables 56-61 (FI_D*, FI_ECC), Fault Injection | after the injection | FiNotCleared | FI_D and FI_ECC clear themselves after the fault has been injected into the datapath, not before |
| V4-ECC-9 | Table 35 note 1, Tables 44-47 | DQ width 72 or 144 | WideAlwaysThere | data bits 64-127 (CE_FFD / UE_FFD [127:64], FI_D [127:64]) and the 16-bit ECC field exist only for a 144-bit DQ width |
