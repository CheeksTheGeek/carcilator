<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sdx lane state (after round 3, lane sd3)

Rounds 1 - 3 are complete; nothing is half done. What a next round could do (none of it is required by a bar):

* Command issuing during a data transfer (SD Host Controller 4.20: any command without the DAT line, CMD52) needs two concurrent SD transactions in `HostEng`; the Sub Command Flag / Status and the Command Inhibit (CMD) hold that make it usable are modelled (SDX-H43, SDX-H44).
* UHS-II Command Descriptors, the UHS-II register file (080h .. 1FFh) and PLL Enable / Host Regulator Voltage Stable / FX Event are audited as not modelled (`sdhc-audit.md`, `hc-versions.md`).
* The ADMA2 `Int` attribute (DMA Interrupt per descriptor line) and Stop At Block Gap / Continue inside ADMA2 / ADMA3 are not modelled (as in rounds 1 and 2).
* SD Express and the base-bus runs have no seed support in their host programs beyond the card timing (`sdx_sx` is excluded from the sweep).
