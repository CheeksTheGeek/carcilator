<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UFS version history, UFS 3.1 to 4.0 (and UFSHCI)

Texts on disk: JESD220E UFS 3.1 (January 2020), JESD220F UFS 4.0 (August 2022); JESD223C UFSHCI 2.1 and JESD223G UFSHCI 5.0 (February 2026).
The UFS 4.0 text is JESD220F: its Annex E lists the differences to JESD220E; the UFSHCI 5.0 text's Annex A lists the differences back to
JESD223D (3.0) and names 223E (4.0, August 2022) as the revision that added MCQ.

## Differences that change a modelled rule (`rev.rs`, `Rev`)

| Item | 3.1 | 4.0 | Rule |
|------|-----|-----|------|
| Total EHS Length | always 0 ("Extra Header Segments are not used in this standard") | 0 - 3 in COMMAND and RESPONSE (Annex E.1.3) | UFS-U4 |
| Byte 7 of COMMAND, byte 5 of RESPONSE | reserved | EXT_IID in bits 7:4 (Annex E.1.1) | UFS-U5 |
| bEXTIIDEn (attribute 2Ah) | not defined (FDh) | defined, write once | UFS-Q8 |
| wSpecVersion (Device Descriptor) | 0310h | 0400h | UFS-Q16 |
| Interconnect Descriptor | UniPro 0180h, M-PHY 0410h | UniPro 0200h, M-PHY 0500h (Table 14.17) | UFS-Q16 |
| bRefClkFreq default | 01h (26 MHz) | 03h (52 MHz, "reintroduced, now as default", Annex E.1.3) | UFS-T8 |
| VCC supply | 3.3 V and 2.5 V rows, tPRUH 35 ms | 3.3 V option dropped (Annex E.1.3), tPRUH 35 ms | UFS-T5 (same limit) |
| READY TO TRANSFER / DATA IN Hint fields | reserved | HintControl, HintIID, HintLUN, HintTaskTag, Hint Data Buffer Offset / Count (10.7.14) | not modelled (HintControl 0) |
| Out of order data (bOutOfOrderDataEn) | 2 mentions (attribute exists) | 9 mentions, hinting | attribute modelled, ordering not |

Evidence (occurrences of a phrase in the text of each revision, `grep -c`): HintControl 0 / 19; bEXTIIDEn 0 / 5; Advanced RPMB 0 / 70; qTimestamp 0 / 4;
BARRIER 0 / 24; wHostHintCacheSize 0 / 6; "Unit Attention Condition" 4 / 4; "Data out transfer rules" 9 / 9; "Parameter not readable" 1 / 1; Flags.D 4 / 4;
bMaxNumOfRTT 8 / 8; bDeviceRTTCap 6 / 6; tRSTW / tRSTH / tRSTF identical (1 us, 1 us, 100 ns); tPRUH / tPRUL / tPRUV identical (35 / 25 / 20 ms).

## New in 4.0 and not modelled (Annex E.1.1)

LSS signal, ESD characteristics, M-PHY HS reference clock requirements, REF_CLK detection in HS-LS, optional RZQ, AC noise, BARRIER command,
qTimestamp in error log entries, Vendor Specific Descriptor / Flags / Attributes, wHostHintCacheSize.
RPMB Purge and Advanced RPMB (EHS) are modelled since round 2 (UFS-R13 - UFS-R16; absent from the 3.1 text: 0 mentions of "RPMB Purge" and "Advanced RPMB" there);
the Secure Write Protect Configuration Block is in both texts (53 mentions in 3.1; UFS-R9 - UFS-R12).

## UFSHCI (JESD223 Annex A of the 5.0 text)

| Revision | Added |
|----------|-------|
| 223C (2.1) | the register set modelled here (UTRIACR, UTRLCNR, UTRLCLR, run-stop, UIC commands, UCDBA, PRDT 4DW): every `HCI-*` rule is present in the 2.1 text |
| 223D (3.0) | UniPro 1.8, M-PHY 4.1, HS-G4 with Adapt, QoS |
| 223E (4.0) | HS-G5, MCQ mode and its registers / CQ entry, NUTRS for MCQ, OODDS revision, wHostHintCacheSize, AH8ITV for MCQ, EXT_IID, ResetMode in UICCMDARG1, crypto capability range 127, 2DW PRDT, LDBC and CDS in UTRD DW2, EHS in COMMAND / RESPONSE |
| 223F (4.1) | CQ entry with I_T_L_Q information, crypto capability index range, interrupt wording for MCQ, queue size clarification, EHS length restriction |
| 223G (5.0) | UniPro 3.0, M-PHY 6.0, HS-G6, TX equalization training, ESIVB, SHA-256 / SHA-512 inline hashing |

Modelled from the 5.0 text (the 2.1 text has `AHIT` / `CAP.AUTOH8`: 7 mentions; no MCQ): auto-hibernate (`HCI-H14`, `HCI-X14` - `X16`, since 2.1) and multi-circular queue
mode (`HCI-H15` - `H17`, `HCI-X17` - `X21`, since 4.0). Rules with a revision note are in `rules.md` (column "Revision differences"); `tests/golden/versions.txt` pins the
first revision of every rule.
