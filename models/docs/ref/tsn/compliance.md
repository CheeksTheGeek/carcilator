<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Compliance map: PICS proformas of the standards -> rules and tests

IEEE 802.1Q-2022 Annex A and IEEE 802.1AS-2025 Annex A are the official conformance statements (PICS proformas). Item names are those of the extracts. "Checked by" names the rules whose violation a design that
answers "Yes" would show; the PICS items about management entities and MIB modules (SCHED2, SCHED3, PSFP2, PSFP3, YANG A.47) are configuration objects, covered only by the ranges of the configuration rules.

| PICS item | Feature (shortened) | References | Checked by |
|---|---|---|---|
| FQTSSE1 | two traffic classes, one strict priority and one SR class | 5.4.1.5, 8.6.8.1, Clause 34 | TSN-C4 (class order), TSN-S1 |
| FQTSSE2 | credit-based shaper on all Ports for the SR class | 8.6.8.2, Clause 34 | TSN-C1, C2, C3, C6, C7 |
| FQTSSE3 | SRP domain boundary priority regeneration (6.9.4, Table 6-5) | 6.9.4 | TSN-V4 covers only the default Table 6-4; Table 6-5 (override) is not modelled |
| FQTSSE4 | priority to traffic class tables of 34.5 | 34.5 | TSN-V5 |
| FQTSSE5 / E6 | more SR classes, override values | 8.6.8.2, 34.6 | TSN-C5 (reservable bandwidth), TSN-E1 .. E4 (Talker) |
| SCHED1 | the state machines of 8.6.9 | 8.6.8, 8.6.9 | TSN-G1, G2, G4, G5, G10; tests/gcl.rs (tick execution of Figures 8-19 .. 8-21) |
| SCHED2, SCHED3 | management entities 12.29, IEEE8021-ST-MIB | 12.29, 17.7.22 | ranges only: TSN-G6 .. G9 |
| PRE1 | frame preemption 6.7.2 and 8.6.8 | 6.7.2, 8.6.8 | TSN-P1 .. P5 over `eth::merge` (ETH-V1 .. V6) |
| PSFP1 | the state machines of 8.6.10 | 8.6.5, 8.6.10 | TSN-F1 .. F8 |
| PSFP2, PSFP3 | management entities 12.31, IEEE8021-PSFP-MIB | 12.31, 17.7.24 | not modelled |
| 802.1AS MINTA, MIPERF | a Port with minimal requirements, the performance requirements | 10.2.13, Annex B | TSN-A8, A9, A12, A14, A15, A17 |
| 802.1AS MDFDPP | full-duplex point-to-point links (Clause 11) | 5.5, Clause 11 | TSN-A1 .. A16, A18 |
| 802.1AS GMCAP, BRDG | grandmaster capable, PTP Relay | 10.2.13, 5.4.2 | TSN-B1 .. B5 (selection), A10 (Follow_Up pairing); relay residence / correction propagation not modelled |
| 802.1AS SIG, MITT, EXT, DRFTRK, MDDOT11, MDEPON, MDGHN, MDMOCA, MDCSN, DOMADD, CMLDS | Signaling, interval request TLV, external port configuration, drift tracking, other media, extra domains | | not modelled |
