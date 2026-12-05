<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UHS-II Addendum 1.02: tables and figures, page by page

Item d of the SD follow-ups asked for the UHS-II tables "taken from the spec figures". Evidence base: `Part1_UHS-II_Simplified_Addendum_Ver1.02.pdf` (113 pages), the text extract, and the PDF pages **rendered to PNG at 100 - 110 dpi and looked at**
(`pdftoppm`, scratch `/mnt/bulk/carc-scratch-models/sd2/uhs2`). "PDF p." is the page of the PDF, the printed number is PDF p. - 12.

**Result: the tables that round 1 listed as "drawings the text does not carry" (Table 5-1, Table 5-2, the framing figures, the 8b/10b coding) are not in the Simplified Addendum at all.** The rendered pages carry the captions and the sentence
*"Section 5.2.2 is a blank in the Simplified Addendum"* (PDF p. 45), *"Section 5.2.6 to Section 5.2.7 is a blank in the Simplified Addendum"* (PDF p. 49), *"Section 4.4 to Section 4.5 is a blank in the Simplified Addendum"* (PDF p. 32). Nothing can be
read from them, so the link symbol code points, the framing details and the CRC16 polynomial stay **defined here** (`crates/sdx/src/uhs2.rs`, README). No code point was taken from memory of 8b/10b or of the UHS-II specification.

The tables and figures that ARE present and were not used in round 1 are transcribed in `crates/sdx/src/uhs2_tab.rs` and drive the rules SDX-L14 .. SDX-L17 and the CMD_BASE correction below.

## Chapters 4 - 6: what each table / figure holds

| Item | PDF p. | Content | Status |
|------|--------|---------|--------|
| Table 4-1 Range Definition for Data Rate | 28 | data rate ranges (electrical) | present, not modelled (electrical layer) |
| Figures 4-1 .. 4-12 | 26 - 32 | PHY overview, eye masks, jitter, return loss, power delivery | present, electrical: not modelled; the notes of Figures 4-6 / 4-7 are blank |
| Figure 4-13 Line states and timing in the recovery from EIDL | 32 | EIDL / STB.L timing | present; the 200 us EIDL length (Time A) is rule SDX-L12 |
| Figure 4-14 Diagram of Symbol Coding, sections 4.4 - 4.5 | 32 | symbol coding, loopback, test mode | **blank in the Simplified Addendum** (the caption only) |
| Figures 4-15 .. 4-24 | 33 - 44 | loopback locations, PHY test sequences | present, PHY test mode: not modelled |
| Table 5-1 Special Symbols for Link Layer, Table 5-2 Link Symbol Set | 45 | the code points of EIDL, STB.L, STB.H, SYN, LIDL, SOP, EOP | **blank (section 5.2.2): caption only** |
| Figure 5-2 Header Format, Table 5-3 packet types | 46 | header fields | present: SDX-L1, SDX-L2 |
| Figure 5-3 MSG Format, Tables 5-4 .. 5-6 | 47 - 48 | MSG, FCREQ / FCRDY / STAT codes | present: SDX-L3, SDX-L4 |
| Figures 5-4 .. 5-12 framing and symbol encoding | 49 | packet framing, DATA burst framing | **blank (sections 5.2.6 - 5.2.7): captions only** |
| Figure 5-13 PLSM, Table 5-7 PLSM state definition | 50 | states I/F Power Off, OFF, EIDL, STB, VLD (LSS, PKT); Notes 1 and 2 | present: `PLSM_STATES`; Note 2 (STB.H on VLD to EIDL, STB.L on EIDL to VLD) is SDX-L11 / SDX-L12; the detailed transitions are "Figure 5-22", which is blank |
| Figure 5-15 DLSM | 51 | states Dormant, Wakeup, Config, Active and six arcs | present: `DLSM_ARCS`, tracked by the checker, SDX-L17 |
| Table 6-1 I/O Address Space Map | 56 | CFG_REG IOADR 000h - 0FFh, INT_REG 100h - 17Fh, ST_REG 180h - 1FFh, CMD_REG 200h - 2FFh, reserved 300h - EFFh, VU_REG F00h - FFFh | present: `IOSPACE_MAP` |
| Figure 6-5 CCMD, Figure 6-6 payload transmission order | 56 - 57 | byte 4 carries DWORD bits [31:24] | present: payload byte order (Config Completion position) |
| Table 6-6 CFG_REG Map | 76 | Generic / PHY / LINK-TRAN Capabilities 000h - 005h, Settings 008h - 00Dh, Preset 040h - 041h | present: `CFG_MAP` |
| Table 6-10 Generic Settings Register | 81 | bit 63 Config Completion (Config to Active) | present: SDX-L17 |
| Table 6-20 Command Register | 87 | FULL_RESET, GO_DORMANT_STATE, DEVICE_INIT, ENUMERATE, TRANS_ABORT: IOADR offset, PLEN, category | present: `NATIVE`, SDX-L14, SDX-L15 |
| Chapters 7 - 9, appendices | 95 - 113 | power, boot, test mode, register details | "Following of Chapter n is a blank" / appendices blank |

## What changed in the models because of the tables

* **Model bug found and fixed: `CMD_BASE`.** Round 1 placed CMD_REG at IOADR 100h ("the layout figure gives no numbers: defined here"). Table 6-1 (PDF p. 56) puts INT_REG at 100h and CMD_REG at **200h** (`crate::uhs2_tab::CMD_BASE`). Every native command moved with it (FULL_RESET 200h, GO_DORMANT_STATE 201h, DEVICE_INIT 202h, ENUMERATE 203h, TRANS_ABORT 204h, Table 6-20).
* New rules, each with a fault run, a negative / at-limit unit test (`tests/uhs2_tables.rs`) and a mutation target: **SDX-L14** PLEN of a native command (Table 6-20), **SDX-L15** its category (broadcast / P2P), **SDX-L16** a write to a Capabilities / Preset register is acknowledged and changes nothing (6.2.9.2, Table 6-6),
  **SDX-L17** DEVICE_INIT is accepted in Config only; Config Completion (bit 63 of the Generic Settings register) moves the Device from Config to Active (Figure 5-15, Table 6-10).
* The device model has a DLSM (`Uhs2Dev::dlsm`): Dormant, Wakeup on STB.L, Config when its SYN burst is out, Active on Config Completion, Dormant on GO_DORMANT_STATE. The checker tracks the same state from the lanes (`UhsChecker::dlsm`).
* The scenario (`Uhs2Host`) now runs the initialisation of Figure 3-11 in order: DEVICE_INIT, ENUMERATE, CFG_REG read, an RO write and a re-read, the Settings write, the Config Completion write, then a DEVICE_INIT in Active (a NACK).

## Still defined here (the Addendum is blank)

Link symbol code points and the symbol time, the CRC16 polynomial, DATA burst framing and retry, the PLSM transition detail, 8b/10b, the electrical layer: `docs/ref/sdx/README.md` (UHS-II section) and `uhs2-audit.md`.
