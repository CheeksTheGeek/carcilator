<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UHS-II audit

Generated from `sdx::rev::UHS2_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the table of contents of the UHS-II Simplified Addendum 1.02 against the models (the addendum has one revision in the set).

| Section | Source | Status |
|---------|--------|--------|
| Topologies (point to point, ring, hub), multi-device broadcast | UHS2 3.2 | n/a: one host and one device (point to point); the ring bypass / hub forwarding is not modelled; broadcast packets are checked (SDX-L2) |
| UHS-II packet, transaction layers: CM-TRAN, SD-TRAN, aborting a transaction | UHS2 3.3, 3.4, 6, 7 | applied: SDX-L1, SDX-L5, SDX-L6, SDX-L7, SDX-L13 |
| Initialisation flow: PHY wakeup, device initialisation, enumeration, configuration | UHS2 3.5, 6.2.3, 6.2.6 - 6.2.9 | applied: SDX-L10, SDX-L12 |
| Physical layer: lanes, range definition, electrical specification, eye mask, jitter, return loss, power supply | UHS2 4.1 - 4.3 | n/a: electrical (differential signalling, eye mask); the model works on decoded link symbols |
| EIDL state and wakeup timing | UHS2 4.4, 4.7 Time A | applied: SDX-L12 |
| Symbol coding (8b/10b), loopback, PHY test mode | UHS2 4.5 - 4.7 | n/a: 8b/10b coding, the symbol table and the test mode sequences are drawings that the Simplified text does not carry; the link symbols are defined here (uhs2.rs) |
| Link layer: LSS, packet header, MSG (FCREQ / FCRDY / STAT, duplication), error identifiers, framing, CRC16 | UHS2 5.2.1 - 5.2.6 | applied: SDX-L1, SDX-L2, SDX-L3, SDX-L4, SDX-L8, SDX-L9 |
| PLSM, DLSM (dormant, wakeup, config, active) | UHS2 5.2.8, 5.2.9 | applied: SDX-L11, SDX-L12 |
| Dormant state, hibernate mode, reset (FULL_RESET) | UHS2 6.2.4, 6.2.5 | applied: SDX-L11 |
| DATA burst retry, N_FCU, block / byte mode framing, fractional bursts | UHS2 5.2.6 figures | n/a: the framing figures and the retry procedure are not in the Simplified text; the burst is a plain sequence of DATA packets after FCRDY |
| CFG_REG, ST_REG, INT_REG, CMD_REG register content | UHS2 6.2.9 - 6.2.12, Appendix D | n/a: only the CFG_REG window and the CMD_REG command addresses are modelled; register field semantics (capability bits, interrupts) are not checked |
| SD-TRAN encapsulation of SD commands (CMD / RES / DATA over UHS-II) | UHS2 7 | n/a: the native DCMD / RES / DATA path is modelled; the SD-TRAN encapsulated command formats are not |
| Boot code loading, UHS-II card interface selection and voltage switching, test mode | UHS2 3.5.2, 7.2.3, 8, 9 | n/a: sequences on the legacy SD pins and boot memory; outside the link model |
