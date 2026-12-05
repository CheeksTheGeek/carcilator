<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SD Host Controller: version history 3.00 -> 4.00 -> 4.10 -> 4.20

Source: SD Host Controller Simplified Specification **4.20** (`/root/hw-specs/sd-card/PartA2_SD_Host_Controller_Simplified_Specification_Ver4.20.pdf`, text extract
`/mnt/ssd/carc-models-specs/sd-full/PartA2_SD_Host_Controller_Simplified_Specification_Ver4.20.txt`, 13,454 lines): Table 1-1 "Supported Registers" (1.2), the Host
Controller Version register (2.3.16, Table 2-63: 00h 1.00, 01h 2.00, 02h 3.00, 03h 4.00, 04h 4.10, 05h 4.20) and every sentence of the form "from Version 4.xx" / "added from
Version 4.xx" found by `grep` on the extract. Short quotes only. `Applied` = checked by the listed rules of `rules.md` (column `HC since` = the revision that introduced
the rule, `sdx::sdhci::v4::rule_since`); the controller model is a 3.00, 4.00, 4.10 or 4.20 controller (`Sdhci::with_version`, `+SDX_HCVER=` in the Carcilator runs), the
Version 4 driver program (`Driver::run_v4`) uses exactly what the version has.

| Feature | 3.00 | 4.00 | 4.10 | 4.20 | Source | Status |
|---------|------|------|------|------|--------|--------|
| Host Control 2: Host Version 4 Enable (bit 12), 64-bit Addressing (bit 13) | - | new | | | 2.2.25; "Version 4.00 ... support of 64-bit System Addressing is modified" | SDX-H19 (64-bit Addressing against the capability), H21 |
| Host Control 2: CMD23 Enable (bit 11), ADMA2 Length Mode (bit 10) | - | - | new | | 2.2.25 | SDX-H21 (a 4.10 bit written on a 4.00 controller is not stored and is reported) |
| Capabilities: 64-bit System Address Support for V3 (bit 28) | v2 / v3 meaning | for V3 and V4 | for V3 only | | 2.2.26, Table 2-35 | model: 4.00 reports bit 28, 4.10+ bit 27 |
| Capabilities: 64-bit System Address Support for V4 (bit 27) | - | - | new | | 2.2.26 | SDX-H19 |
| Capabilities: ADMA3 Support (bit 59 = offset 044h bit 27) | - | - | new, optional | | 1.13.4, 2.2.26 | model: set from 4.10 (`with_caps`) |
| DMA Select in Version 4 mode: 00b SDMA, 01b "Not Used", 10b ADMA2, 11b ADMA2 or ADMA3 | 11b = 64-bit ADMA2 (96-bit descriptor) | changed | | | 2.2.11 | SDX-H20 |
| SDMA: system address in the 64-bit ADMA System Address register (not offset 000h); 64-bit SDMA | 32-bit only | new | | | 2.2.1 (2), 2.2.31 | SDX-H29 |
| 128-bit ADMA2 descriptor lines for 64-bit addressing (96-bit optional) | 96-bit | new | | | 1.13.2, 1.13.3.1 | SDX-H31 |
| 32-bit Block Count register (offset 000h) for Auto CMD23 only | - | new | | | 2.2.1 (2) "In version 4.00, ... only for Auto CMD23" | (V3 rules H12 .. H18) |
| 32-bit Block Count for all data transfers, 16-bit / 32-bit selection | - | - | new | | 1.15.1, 2.2.3 | SDX-H30, SDX-H34 |
| ADMA2 26-bit data length (Tables 1-12 / 1-13, mandatory from 4.10) | 16-bit | 16-bit | new | | 1.13.3.1 | SDX-H32 |
| Act0 = 1 descriptors, ADMA3 (Integrated Descriptor, Command Descriptor, ST3 state machine) | - | - | new, optional | | 1.13.2, 1.13.4, 2.2.33 | SDX-H22 .. H28, H35 .. H39 |
| ADMA3: SD command without data transfer as the last operation (CDEnd and IDEnd -> ST3_STOP) | - | - | last op must be a data command | allowed | 1.13.4.1 Table 1-15 (a) / (b) | SDX-H28 (< 4.20), SDX-H40 (4.20) |
| Auto CMD Auto Select (Auto CMD Enable 11b) | 11b reserved | reserved | new | | 2.2.5 | SDX-H33, SDX-H13 (11b before 4.10) |
| Auto CMD12 with the 32-bit Block Count | - | - | new | | 2.2.5 (1) | SDX-H34 |
| Response error check: Response Interrupt Disable (bit 8), Response Error Check Enable (bit 7), Response Type R1 / R5 (bit 6); Response Error (Error Interrupt Status bit 11) | - | new | | | 2.2.5, 1.13.4.4, 1.17.3 | SDX-H41, SDX-H42 |
| Command Inhibit (CMD) held while a response error status or a Command Not Issued By Error is set; cleared by Software Reset For CMD Line | - | - | new | | 1.17.1, 2.2.9, 2.2.17 | SDX-H43 |
| Sub Command Flag (Command bit 2) and Sub Command Status (Present State D28); Command Not Issued By Error (D27); Command Not Issued By Auto CMD12 Error (Auto CMD Error Status D07) | - | - | new | | 1.17.2, 2.2.6, 2.2.9 | SDX-H44 (D27 / Auto CMD D07: modelled as the hold, no separate rule) |
| Any command that needs no DAT line may be issued during a data transfer (CMD52 of SDIO 4.10) | abort only | abort only | abort only | new | 2.2.6, 1.17.4 | n/a: the host engine carries one SD transaction at a time (`sdhc-audit.md`) |
| PLL Enable (Clock Control bit 3), Host Regulator Voltage Stable (Present State D25), FX Event (Normal Interrupt Status D13) | - | - | new | | 2.2.15, 2.2.9, 2.2.18 | n/a: clock generator / regulator / platform registers (`sdhc-audit.md`) |
| Suspend / Resume | optional | not supported | | | 1.6, 3.12 | n/a (removed) |
| UHS-II registers 080h .. 0FFh, 100h .. 1FFh, UHS-II Command Descriptor (Act = 011b) | - | optional | optional | optional | 2.3, 2.4, 1.13.4.2 (2) | n/a: no UHS-II host register interface in this crate (`uhs2.rs` is the link model) |
| Host Controller Version register | 02h | 03h | 04h | 05h | 2.3.16 Table 2-63 | model + driver check (no rule) |

**Defined here** (the text leaves it open; `sdhci4.rs` header): a Command Descriptor is exactly four 64-bit lines (003h-000h, 007h-004h, 00Bh-008h, 00Fh-00Ch) with CDEnd on the
fourth; an Integrated Descriptor line needs Act = 111b and a Command Descriptor line Act = 001b, anything else is an ADMA Error in ST_FDS; ADMA2 lines with Act0 = 1 are skipped like
Nop; single block commands in a Command Descriptor use Auto Command Disabled (2.2.5 says the field is 00b for them; 1.13.4.2 (4) names "memory data transfer command" and is read as the
multiple block ones that need a stop); a no-data Command Descriptor waits for its response (and the busy of an R1b) before ADMA3 goes on; the response check covers the R1 error bits
named in 2.2.5 (31, 30, 29, 26, 25, 23, 21, 20, 19) and the R5 flags COM_CRC_ERROR / ERROR / FUNCTION_NUMBER / OUT_OF_RANGE (bits 15, 11, 9, 8 of the argument field).
