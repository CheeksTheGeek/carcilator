<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SD commands and card state transitions

Generated from `periph::sd::cmds::CMDS` and `next_state` by `crates/periph/tests/sd_catalogue.rs` (`PERIPH_WRITE_CATALOGUE=1`).
The rows are transcribed from SD-PM Tables 4-3 to 4-10, 5-2 and 5-3; `ext` rows are not in the manual (defined here).
Reserved indices are not listed: a command that is not in the table is not defined and is illegal (SD-PM 4.7.1). `impl` = the card model
implements the command (`no`: listed in the manual without a usable definition, answered as an illegal command).

| CMD | Name | Type | Argument | SD resp | SPI resp | Class | impl | ext | Source |
|-----|------|------|----------|---------|----------|-------|------|-----|--------|
| CMD0 | GO_IDLE_STATE | bc | [31:0] don't care | - | R1 | 0 | yes |  | Table 4-3, 5-2 |
| CMD1 | SEND_OP_COND | bcr | none | R3 | R1 | 0 | yes |  | Table 5-2 (SPI only; reserved in SD bus mode) |
| CMD2 | ALL_SEND_CID | bcr | [31:0] don't care | R2 | not in SPI mode | 0 | yes |  | Table 4-3 |
| CMD3 | SEND_RELATIVE_ADDR | bcr | [31:0] don't care | R6 | not in SPI mode | 0 | yes |  | Table 4-3 |
| CMD4 | SET_DSR | bc | [31:16] DSR | - | not in SPI mode | 0 | yes |  | Table 4-3 (DSR_IMP = 0: accepted, no effect), 4-11 |
| CMD7 | SELECT/DESELECT_CARD | ac | [31:16] RCA | R1 | not in SPI mode | 0 | yes |  | Table 4-3 |
| CMD9 | SEND_CSD | ac | [31:16] RCA | R2 | R1 | 0 | yes |  | Table 4-3, 5-2 |
| CMD10 | SEND_CID | ac | [31:16] RCA | R2 | R1 | 0 | yes |  | Table 4-3, 5-2 |
| CMD11 | READ_DAT_UNTIL_STOP | adtc | [31:0] data address | R1 | not in SPI mode | - | no |  | Table 4-3 (not in Table 4-2 or 4-11: not implemented) |
| CMD12 | STOP_TRANSMISSION | ac | [31:0] don't care | R1b | R1b | 0 | yes |  | Table 4-3, 5-2 |
| CMD13 | SEND_STATUS | ac | [31:16] RCA | R1 | R2 | 0 | yes |  | Table 4-3, 5-2 |
| CMD15 | GO_INACTIVE_STATE | ac | [31:16] RCA | - | not in SPI mode | 0 | yes |  | Table 4-3 |
| CMD16 | SET_BLOCKLEN | ac | [31:0] block length | R1 | R1 | 2 | yes |  | Table 4-4, 5-2 |
| CMD17 | READ_SINGLE_BLOCK | adtc | [31:0] data address | R1 | R1 | 2 | yes |  | Table 4-4, 5-2 |
| CMD18 | READ_MULTIPLE_BLOCK | adtc | [31:0] data address | R1 | R1 | 2 | yes |  | Table 4-4, 5-2 |
| CMD24 | WRITE_BLOCK | adtc | [31:0] data address | R1 | R1 | 4 | yes |  | Table 4-5, 5-2 |
| CMD25 | WRITE_MULTIPLE_BLOCK | adtc | [31:0] data address | R1 | R1 | 4 | yes |  | Table 4-5, 5-2 |
| CMD27 | PROGRAM_CSD | adtc | [31:0] don't care | R1 | R1 | 4 | yes |  | Table 4-5, 5-2 |
| CMD28 | SET_WRITE_PROT | ac | [31:0] data address | R1b | R1b | 6 | yes |  | Table 4-6, 5-2 |
| CMD29 | CLR_WRITE_PROT | ac | [31:0] data address | R1b | R1b | 6 | yes |  | Table 4-6, 5-2 |
| CMD30 | SEND_WRITE_PROT | adtc | [31:0] write protect data address | R1 | R1 | 6 | yes |  | Table 4-6, 5-2 |
| CMD32 | ERASE_WR_BLK_START | ac | [31:0] data address | R1 | R1 | 5 | yes |  | Table 4-7, 5-2 |
| CMD33 | ERASE_WR_BLK_END | ac | [31:0] data address | R1 | R1 | 5 | yes |  | Table 4-7, 5-2 |
| CMD38 | ERASE | ac | [31:0] don't care | R1b | R1b | 5 | yes |  | Table 4-7, 5-2 |
| CMD42 | LOCK_UNLOCK | adtc | [31:0] don't care | R1 | R1 | 7 | no |  | Table 4-8 (SDA optional command, format not in the manual: not implemented) |
| CMD55 | APP_CMD | ac | [31:16] RCA | R1 | R1 | 8 | yes |  | Table 4-9, 5-2 |
| CMD56 | GEN_CMD | adtc | [31:1] stuff bits, [0] RD/WR | R1 | R1 | 8 | no |  | Table 4-9 (no defined usage in the manual: not implemented) |
| CMD58 | READ_OCR | ac | none | - | R3 | 0 | yes |  | Table 5-2 (SPI only) |
| CMD59 | CRC_ON_OFF | ac | [31:1] don't care, [0] CRC option | - | R1 | 0 | yes |  | Table 5-2 (SPI only) |
| ACMD6 | SET_BUS_WIDTH | ac | [31:2] stuff bits, [1:0] bus width | R1 | not in SPI mode | 8 | yes |  | Table 4-10 |
| ACMD13 | SD_STATUS | adtc | [31:0] stuff bits | R1 | R2 | 8 | yes |  | Table 4-10, 5-3 |
| ACMD22 | SEND_NUM_WR_BLOCKS | adtc | [31:0] stuff bits | R1 | R1 | 8 | yes |  | Table 4-10, 5-3 |
| ACMD23 | SET_WR_BLK_ERASE_COUNT | ac | [31:23] stuff bits, [22:0] number of blocks | R1 | R1 | 8 | yes |  | Table 4-10, 5-3 |
| ACMD41 | SD_APP_OP_COND | bcr | [31:0] OCR without busy | R3 | R1 | 8 | yes |  | Table 4-10, 5-3 |
| ACMD42 | SET_CLR_CARD_DETECT | ac | [31:1] stuff bits, [0] set_cd | R1 | R1 | 8 | yes |  | Table 4-10, 5-3 |
| ACMD51 | SEND_SCR | adtc | [31:0] stuff bits | R1 | R1 | 8 | yes |  | Table 4-10, 5-3 |
| CMD6 | SWITCH_FUNC | adtc | [31] mode, [3:0] function group 1 (high speed) | R1 | R1 | 10 | yes | ext | defined here (layer 1.10 / 2.00; CMD6 is reserved in the manual) |
| CMD8 | SEND_IF_COND | bcr | [11:8] VHS, [7:0] check pattern | R7 | R7 | 0 | yes | ext | defined here (layer 2.00; CMD8 is reserved in the manual) |
| CMD23 | SET_BLOCK_COUNT | ac | [15:0] block count | R1 | R1 | 2 | yes | ext | defined here (layer 3.01; CMD23 is reserved in the manual) |

## State transition table (SD-PM Table 4-11, SD bus mode)

The state a command that is legal in the column's state leads to; `-` = the command is illegal in that state (no response, ILLEGAL_COMMAND set).
CMD7 is listed twice: the card is addressed (its RCA in the argument) or not. ACMD41's result (ready, still busy, voltage range not compatible) is decided by the card.

| Command | Idle | Ready | Ident | Stby | Tran | Data | Rcv | Prg | Dis | Ina |
|---------|------|------|------|------|------|------|------|------|------|------|
| CMD0 | Idle | Idle | Idle | Idle | Idle | Idle | Idle | Idle | Idle | - |
| CMD1 | - | - | - | - | - | - | - | - | - | - |
| CMD2 | - | Ident | - | - | - | - | - | - | - | - |
| CMD3 | - | - | Stby | Stby | - | - | - | - | - | - |
| CMD4 | - | - | - | Stby | - | - | - | - | - | - |
| CMD6 | - | - | - | - | Data | - | - | - | - | - |
| CMD7 (card addressed) | - | - | - | Tran | - | - | - | - | Prg | - |
| CMD7 (card not addressed) | - | - | - | Stby | Stby | Stby | - | Dis | - | - |
| CMD8 | Idle | - | - | - | - | - | - | - | - | - |
| CMD9 | - | - | - | Stby | - | - | - | - | - | - |
| CMD10 | - | - | - | Stby | - | - | - | - | - | - |
| CMD12 | - | - | - | - | - | Tran | Prg | - | - | - |
| CMD13 | - | - | - | Stby | Tran | Data | Rcv | Prg | Dis | - |
| CMD15 | - | - | - | Ina | Ina | Ina | Ina | Ina | Ina | - |
| CMD16 | - | - | - | - | Tran | - | - | - | - | - |
| CMD17 | - | - | - | - | Data | - | - | - | - | - |
| CMD18 | - | - | - | - | Data | - | - | - | - | - |
| CMD23 | - | - | - | - | Tran | - | - | - | - | - |
| CMD24 | - | - | - | - | Rcv | - | - | - | - | - |
| CMD25 | - | - | - | - | Rcv | - | - | - | - | - |
| CMD27 | - | - | - | - | Rcv | - | - | - | - | - |
| CMD28 | - | - | - | - | Prg | - | - | - | - | - |
| CMD29 | - | - | - | - | Prg | - | - | - | - | - |
| CMD30 | - | - | - | - | Data | - | - | - | - | - |
| CMD32 | - | - | - | - | Tran | - | - | - | - | - |
| CMD33 | - | - | - | - | Tran | - | - | - | - | - |
| CMD38 | - | - | - | - | Prg | - | - | - | - | - |
| CMD42 | - | - | - | - | - | - | - | - | - | - |
| CMD55 | Idle | - | - | Stby | Tran | Data | Rcv | Prg | Dis | - |
| CMD58 | - | - | - | - | - | - | - | - | - | - |
| CMD59 | - | - | - | - | - | - | - | - | - | - |
| ACMD6 | - | - | - | - | Tran | - | - | - | - | - |
| ACMD13 | - | - | - | - | Tran | - | - | - | - | - |
| ACMD22 | - | - | - | - | Tran | - | - | - | - | - |
| ACMD23 | - | - | - | - | Tran | - | - | - | - | - |
| ACMD41 | Ready | - | - | - | - | - | - | - | - | - |
| ACMD42 | - | - | - | - | Tran | - | - | - | - | - |
| ACMD51 | - | - | - | - | Data | - | - | - | - | - |
