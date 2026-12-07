<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SPD rule catalogue

Generated from the `Rule` enums by `tests/catalogue.rs` (`SPD_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is the JESD406-5D (release 1.3) clause the rule is taken from, or `defined here` (README.md says why). The spec text is not reproduced.

## Image rules

Validity of a 1024-byte SPD image (`spd::rules::Rule`, `spd::check`). Every rule has a clean twin and an exact negative per module kind (`tests/rules.rs`). `defined here` rules are explained in README.md.

| ID | Name | Source | Rule |
|----|------|--------|------|
| SPD-S1 | SizeCodeDefined | Byte 0 | bits 6~4 are one of 001 (256), 010 (512), 011 (1024), 100 (2048); 000 is undefined and all others reserved |
| SPD-S2 | SizeHoldsMap | defined here (Table 1: the map runs to byte 1023) | the SPD size code is at least 1024 bytes, the size of the 16-block address map |
| SPD-S3 | RevUndefined | Byte 1 | the base revision byte is not 0xFF (undefined) |
| SPD-S4 | RevEncodingKnown | defined here (Section 5 step 3: encoding level) | the base revision encoding level (byte 1 bits 7~4) is 0 or 1, the levels this standard defines |
| SPD-S5 | Crc | Section 7, block 7 (bytes 510~511) | bytes 510 (LSB) and 511 (MSB) hold the CRC-16 (polynomial 0x1021, initial 0) of bytes 0~509 |
| SPD-S6 | Block2Zero | Table 7 (block 2), Introduction | block 2 (bytes 128~191) is reserved for future use and coded as 0x00 |
| SPD-S7 | Block7Zero | Section 7, block 7 | bytes 448~509 are reserved and must be programmed as 0 |
| SPD-S8 | BaseReservedBytes | Table 9 | every reserved byte of the base section (7, 8, 10, 11, 14, 15, 20~23, 25, 33~119, 126, 127) is coded as 0x00 |
| SPD-S9 | BaseReservedBits | Bytes 5, 9, 12, 13, 17 | every reserved bit of a defined base byte is coded as 0 |
| SPD-S10 | CommonReservedBytes | Table 10 | the reserved common bytes (214~228, 236~239) are coded as 0x00 |
| SPD-S11 | CommonReservedBits | Annex A.0 (bytes 193, 196~213, 229, 230, 233, 234) | every reserved bit of a defined common byte is coded as 0 |
| SPD-S12 | AnnexReserved | Annexes A.1, A.8, A.9 | the reserved bytes and bits of the module-specific section (240~447) are coded as 0 |
| SPD-K1 | DramKey | Section 8.1 (Byte 2) | key byte 2 is 0x13 (LPDDR5) or 0x15 (LPDDR5X) for the base section defined here |
| SPD-K2 | ModuleTypeHasAnnex | Byte 3, Section 3 and Annexes A.1, A.8, A.9 | key byte 3 bits 3~0 select an annex this revision defines: 0x8 CAMM2, 0x9 SOCAMM2, 0xB solder down (A.2~A.7 are reserved) |
| SPD-K3 | HybridCoding | Byte 3 | hybrid media (bits 6~4) is 000, 001 or 010, and bit 7 is set exactly when the media is not 000 |
| SPD-D1 | DensityCode | Byte 4 | the density code (bits 3~0) is 0010 .. 1011; 0000 and 0001 and 1100 .. 1111 are reserved |
| SPD-D2 | BankGroupBits | Byte 4 | bank group bits (7~6) are 00, 01 or 10; 11 is reserved |
| SPD-D3 | BankAddrBits | Byte 4 | bank address bits (5~4) are 00, 01 or 10; 11 is reserved |
| SPD-D4 | RowBits | Byte 5 | row address bits (5~3) are 000 .. 110 (12 .. 18 rows); 111 is reserved |
| SPD-D5 | BankColBits | Byte 5 | bank/bank group + column bits (2~0) are 000 or 001; all others are reserved |
| SPD-D6 | PkgDqRatio | Byte 6 | total package DQs divided by die data width (bits 3~1) is 000, 001, 010, 100 or 110; 011, 101, 111 are reserved |
| SPD-D7 | MonolithicOneDie | Byte 6 (NOTE 2, package type) | a monolithic device (bit 7 = 0) is one die (bits 6~4 = 000) and codes bit 0 (signal loading index) as 0 |
| SPD-D8 | PprCode | Byte 9 | post package repair bits (7~6) are 00 or 01; 10 and 11 are reserved |
| SPD-D9 | DieWidthCode | Byte 12 | DRAM die data width (bits 2~0) is 000 .. 011 (4, 8, 16, 32 bits); all others reserved |
| SPD-D10 | PkgRanksCode | Byte 12 | package ranks per sub-channel (bits 5~3) is 000 .. 011 (1 .. 4); all others reserved |
| SPD-D11 | RanksAgree | Byte 12 ("should" be the same value as byte 234 bits 5~3) | the package ranks per sub-channel of byte 12 equal those of byte 234 |
| SPD-D12 | SubChWidthCode | Byte 13 | system sub-channel bus width (bits 2~0) is 001 (16) or 010 (32); 000 and all others reserved |
| SPD-D13 | LoadingCodes | Byte 16 (matrix 1) | when byte 6 bit 0 = 1: data loading (7~6) is 00 .. 10, command/address loading (5~3) and chip select loading (2~0) are 000 .. 011 |
| SPD-D14 | LoadingUnused | Byte 16, Introduction (unused entries are 0x00) | when byte 6 bit 0 = 0 (loading not specified) byte 16 is 0x00 |
| SPD-T1 | TimebaseCoding | Byte 17 | the medium timebase code is 00 (125 ps) and the fine timebase code 00 (1 ps); all others reserved |
| SPD-T2 | TimingNonZero | Bytes 18, 19, 24, 26, 27, 28, 29~30, 31~32 | tCKAVGmin, tCKAVGmax, tAAmin, tRCDmin, tRPabmin, tRPpbmin, tRFCabmin and tRFCpbmin are not 0 in MTB units (0 is reserved) |
| SPD-T3 | TckMaxCoding | Bytes 19, 124 ("should", NOTE) | tCKAVGmax is the maximum code: byte 19 = 0xFF and byte 124 = 0x7F (JESD209-5 gives 200 ns for every bin) |
| SPD-T4 | FtbNotPositive | Relating the MTB and FTB (algorithm: the correction is a negative offset) | the FTB offsets of tCKAVGmin, tAAmin, tRCDmin, tRPabmin and tRPpbmin are not positive (the MTB part is rounded up) |
| SPD-T5 | FtbWithinMtb | defined here (Relating the MTB and FTB: the correction is less than one MTB) | the FTB offsets of tCKAVGmin, tAAmin, tRCDmin, tRPabmin and tRPpbmin are at least -124 ps (less than one 125 ps MTB) |
| SPD-C1 | AnnexRevUndefined | Byte 192, Byte 1 | the annex revision byte is not 0xFF (undefined) |
| SPD-C2 | AnnexEncodingKnown | defined here (Byte 192: coded as byte 1) | the annex revision encoding level (byte 192 bits 7~4) is 0 or 1 |
| SPD-C3 | HashSeq | Byte 193 | the serial number hashing sequence (bits 2~0) is 000 or 001; all others reserved |
| SPD-C4 | DeviceTypeCode | Module Device Information, Annex A.8 | device type codes: SPD 0000 or 0001, PMIC 0000 .. 0110, thermal sensor 0000 .. 0011, CAMM2 clock driver 0000; all others reserved |
| SPD-C5 | NotInstalledZero | Module Device Information, Introduction (unused entries are 0x00) | a device that is not installed has every other byte and bit of its entry coded as 0 |
| SPD-C6 | MfrIdParity | Bytes 512~513 (JEP-106 coding, also 194~213, 240~255) | the first manufacturer ID byte of an installed device (and of the module and DRAM IDs of bytes 512 and 552) has odd parity in bit 7 over bits 6~0 |
| SPD-C7 | MfrIdLastByte | Bytes 512~513, 552~553 | the second manufacturer ID byte is the last non-zero JEP-106 byte, so it is not 0 (installed devices, module and DRAM IDs) |
| SPD-C8 | DeviceRevBcd | Module Device Information (device revision) | the device revision of an installed device is BCD: both nibbles are 0 .. 9 |
| SPD-C9 | RawCardCode | Byte 232 | reference design 11110 is reserved and design revision 111 is reserved, except that 0xFF is ZZ (no reference raw card) |
| SPD-C10 | TempRangeCode | Byte 233 | operating temperature range (bits 7~4) is 0000 .. 1000; all others reserved |
| SPD-C11 | DramRowsOnCamm | Byte 233 (NOTE: CAMM2 and SOCAMM2 contain 1 row of DRAMs) | a CAMM2 or SOCAMM2 module codes 01 (1 row) in byte 233 bits 1~0 |
| SPD-C12 | BusWidthCodes | Byte 235 | sub-channels (7~5) 000 .. 011, bus width extension (4~3) 00 .. 10, primary bus width (2~0) 000 .. 011; all others reserved |
| SPD-C13 | CammSubchannels | Bytes 13, 234, 235 (LPDDR5/5X CAMM2 and SOCAMM2: eight 16-bit sub-channels) | a CAMM2 or SOCAMM2 module codes eight sub-channels (byte 235 bits 7~5 = 011) of 16 bits (byte 235 bits 2~0 = 001, byte 13 = 001) |
| SPD-C14 | WidthAgree | defined here (Byte 13: the system sub-channel bus width, Byte 235) | for a solder-down module the sub-channel width of byte 13 equals the primary bus width per sub-channel of byte 235 |
| SPD-A1 | VddqCapacitance | Annex A.8 byte 262 | the nominal VDDQ capacitance code (bits 4~0) is 00000 .. 10011; all others reserved |
| SPD-A2 | VrRailCoding | Annex A.9 (LPDDR5/5X Power Rail Sourcing) | a voltage regulator that sources the combined VDD2 rail (bit 3 = 1) codes VDD2L and VDD2H (bits 2 and 1) as 00 |
| SPD-M1 | DateBcd | Bytes 515~516 | the module manufacturing year and week are BCD: every nibble is 0 .. 9 |
| SPD-M2 | PartNumberChars | Bytes 521~550, Table 8 | the module part number uses only the ASCII subset of Table 8 (blank, ( ) - . 0-9 A-Z _ a-z) |

## Device rules

Behaviour of the SPD memory device as a host probes it (`spd::hub::DeviceRule`). JESD406-5D defines the protection blocks; how a device refuses a write is defined here.

| ID | Name | Source | Rule |
|----|------|--------|------|
| SPD-P1 | ProtectedBlocks | Section 7 ("must set the write protect bits for SPD device blocks 0 through 8"); NACK of the data byte defined here | a data byte written into blocks 0 through 8 of a delivered module is refused (not acknowledged) and the byte keeps its value |
| SPD-P2 | UserBlocksOpen | Section 7 and Blocks 10~15 ("should not assert write protect on blocks 10~15") | a data byte written into blocks 10 through 15 is accepted (acknowledged) unless the customer asked for protection |
