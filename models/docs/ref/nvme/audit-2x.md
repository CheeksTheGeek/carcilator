<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# NVMe 2.x mandatory-behaviour audit (lane nvme2, 2026-12)

Source: NVM Express Base Specification 2.4 (ratified 2026-07-31), the "Support Requirements" figures for an **I/O controller** of a
memory-based (PCIe) transport: Figure 28 (Admin commands), 30 (common I/O commands), 31 (log pages), 32 (features), 336 (Identify CNS
values), 338 (Identify Controller fields), 57 (CRTO). NVM Command Set requirements (Read, Write, Flush are mandatory) are from the NVM
Command Set Specification 1.3. "M" = mandatory, "O" = optional; only M rows and the rows whose absence broke a mandatory row are listed.
The round-1 model claims VS 2.1.0; everything below is mandatory for a controller compliant with revision 2.0 or later.

| Item | Spec | Round-1 model | Now | Rule / test |
|------|------|---------------|-----|-------------|
| Admin: Delete / Create I/O SQ / CQ, Get Log Page, Identify, Abort, Set / Get Features, Asynchronous Event Request | Figure 28 (M) | present | present | catalogue A / Q / V rules |
| Admin: Keep Alive | Figure 28 (prohibited without the Keep Alive Timer feature) | Invalid Opcode | unchanged | - |
| I/O: Flush, Write, Read | Figure 30, NVM 1.3 (M) | present | present | N / V rules |
| Log page 01h Error Information, 02h SMART / Health, 03h Firmware Slot | Figure 31 (M) | present | present | A8, V14 |
| **Log page 00h Supported Log Pages** | Figure 31 (M from 2.0, O up to 1.4) | missing | implemented | V23 |
| **Log page 05h Commands Supported and Effects** | Figure 31 (M from 2.0) | missing | implemented | V23 |
| **Log page 12h Feature Identifiers Supported and Effects** | Figure 31 (M from 2.0) | missing | implemented | V23 |
| Log page 04h Changed Attached Namespace List | Figure 31 (O); the Namespace Attribute Changed event the model raises points at it | missing (the event named a page the controller rejected) | implemented | V10 (a valid Get Log Page that fails) |
| Log page 13h NVMe-MI Commands Supported and Effects | Figure 31 (M only with NVMe-MI Send / Receive) | n/a | n/a | - |
| Features 01h 02h 04h 07h 0Bh; 08h and 09h (PCIe); 05h 0Ah (NVM) | Figure 32 (M) | present | present | A6, A7, I4 |
| Feature 0Fh Keep Alive Timer | Figure 32 note 7 (only with Keep Alive) | n/a | n/a | - |
| Identify CNS 00h 01h 02h 03h 05h 06h 07h | Figure 336 (M) | present | present | V11, A5 |
| **Identify CNS 08h I/O Command Set Independent Identify Namespace** | Figure 336 (M), Figure 346 | missing (Invalid Field) | implemented | V22 |
| **Identify Controller CNTRLTYPE (byte 111)** | Figure 338 (M); 0h reserved from 1.4 | 0h (not reported) | 1h I/O controller | V21 |
| **CRTO (offset 68h)** | Figure 57 (M from 2.0) | read 0 | CRWMT = CAP.TO, CRIMT = 0 | V24 |
| VS | Figure 38 | 2.1.0 | 2.1.0 (the checker accepts up to 2.4) | V6 |
| **Identify Controller IEEE OUI, CNTLID, VER, RTD3R / RTD3E, OAES, CTRATT, RPMBBPWPS, LPA, FRMW, power state 0, SUBNQN, ...** | Figure 338 (every M field of the I/O controller column) | zero | the values of the field table below | V25 .. V46 (round 3, lane nvme3) |

Left out on purpose (optional, not required by the support-requirement figures): Namespace Management / Attachment, Firmware Commit, Device
Self-test, Directives, Virtualization Management, Doorbell Buffer Config, Sanitize, Security Send / Receive, Telemetry, Persistent Event,
Host Memory Buffer, Timestamp, Keep Alive, Reservations, Flexible Data Placement, the I/O Command Set Profile (CC.CSS = 110b), Controller
Ready Independent of Media (CAP.CRMS.CRIMS = 0).

## Identify Controller: every mandatory field (lane nvme3, rules NVME-V25 .. V46)

Re-derived from Base 2.4 Figure 338: every row whose I/O controller column ("I/O", first of the three) is `M`. "Reports" is the value both the Rust
model and the SV reference controller report (the SV reference copies them; values marked "defined here" are the specification leaving the number
open). "Rule" is the rule that judges the field, or `no rule` with the reason. Reserved bits and bytes of the figure are covered by NVME-V45.

| Field (bytes) | Reports | Rule |
|---------------|---------|------|
| VID (01:00) | 1D1Dh | no rule: it has to equal the PCI header ID register, which a host program cannot see here |
| SSVID (03:02) | 1D1Dh | no rule: any value is valid and has to equal the PCI header SS register, which is not visible here |
| SN (23:04) | "CARC0001" space padded | V25 (ASCII 20h to 7Eh, not all spaces) |
| MN (63:24) | "Carcilator NVMe model" space padded | V25 |
| FR (71:64) | "1.0" space padded | V25; V26 (equals FRS1 of the Firmware Slot Information log page, slot named by AFI bits 2:0) |
| RAB (72) | 6 | no rule: any value is valid |
| IEEE OUI (75:73) | 5E A3 C4 (an unregistered placeholder, defined here) | V28 (nonzero; a registry lookup is impossible) |
| MDTS (77) | cfg.mdts (3: 8 pages) | P5 (the transfer limit) |
| CNTLID (79:78) | 1 (defined here) | V29 (not FFF0h .. FFFFh), V30 (named by Identify CNS 12h and 13h) |
| VER (83:80) | 0002_0100h = VS | V27 (equals VS, nonzero), V6 (VS is a defined version) |
| RTD3R (87:84) | 2 us (defined here) | V32 (CSTS.RDY within RTD3R of CC.EN, judged on the reads) |
| RTD3E (91:88) | 2 us (defined here) | V31 (CSTS.SHST = 10b within RTD3E of CC.SHN = 01b) |
| OAES (95:92) | 0000_0100h (NSAN) | V33 (reserved bits; NSAN set when the notice is sent), V34 (notice only after Set Features 0Bh bit 8) |
| CTRATT (99:96) | 0 | V35 |
| RPMBBPWPS (102 bits 1:0) | 01b (not supported) | V36 |
| CNTRLTYPE (111) | 1 (I/O controller) | V21 |
| NVMSR (253) | 0 | V45 (reserved bits); no rule on the value: 0 = no NVMe-MI |
| VWCI (254) | 0 | V45 (VWCR is 0 while VWCRV is clear) |
| MEC (255) | 0 | V45 (reserved bits) |
| OACS (257:256) | 0002h (FNVMS) | V46 (FNVMS = Format NVM works), V45 (bits 15:14) |
| ACL (258) | 3 (four Abort commands) | V40 (should be at least four) |
| AERL (259) | 3 (four requests) | V40, A3 (the limit is enforced) |
| FRMW (260) | 02h (one slot) | V38 |
| LPA (261) | 26h (MLPS, CSES, LPEDS) | V37 |
| ELPE (262) | 63 | no rule: any value is valid |
| NPSS (263) | 0 | V41 |
| AVSCC (264) | 0 | V45 |
| WCTEMP (267:266) | 0157h | V39 |
| CCTEMP (269:268) | 0166h | V39 |
| FWUG (319) | 0 (no granularity reported) | no rule: any value is valid |
| KAS (321:320) | 0 (no Keep Alive; a Keep Alive command stays Invalid Command Opcode) | V45 (defined here: the controller offers none) |
| CQT (387:386) | 0 | V45 (defined here) |
| SQES, CQES (512, 513) | 66h, 44h | V11 |
| MAXCMD (515:514) | 0 (not used for PCIe) | no rule: optional for PCIe, any value is valid |
| NN (519:516) | 2 | no rule here: the namespace commands are judged by N2 and A5 |
| ONCS (521:520) | 000Dh (Compare, Dataset Management, Write Zeroes) | N4 (the opcodes), V45 (bits 15:13) |
| FUSES (523:522) | 0 | V45 (bits 15:1) |
| FNA (524) | 00h (FNVMBS clear: Format NVM accepts NSID FFFFFFFFh) | V44, V45 (bits 7:4) |
| VWC (525) | 07h (FB = 11b, VWCP = 1) | V43 (Flush with NSID FFFFFFFFh, Feature 06h), V45 (bits 7:3) |
| AWUN (527:526), AWUPF (529:528) | 0 (one logical block) | no rule: any value is valid |
| ICSVSCC (530) | 0 | V45 |
| NWPC (531) | 0 | V45 (bits 7:3) |
| CDFS (535:534) | 0 | V45 (bits 15:5) |
| SUBNQN (1023:768) | "nqn.2026-12.io.carc:nvme-model", NUL padded | V42 |
| CCRL (1807) | 0 | V45 (defined here: no cross-controller reset) |
| PSD0 (2079:2048) | MP = 900 (MXPS = 0: 0.01 W units), ENLAT = EXLAT = 1 us, everything else 0 | V41 |

Not in the I/O column as mandatory, kept as the model had them or zero: CMIC (O, 0), SGLS (O, reported as before; reserved bits V45), RAB above.
A reserved range of the figure that is an optional field (byte 110 PLSI, 143:136 CIRN, 252:240 NVMe-MI, 358 .. 362, 383:368) is not checked.

Model bugs found by this audit (fixed in the model, not papered over): SUBNQN was padded with spaces (the field is a NUL terminated string, 1.4.2 and 4.7:
V42 caught it); VER did not follow VS under the `BadVersion` defect (V27 would have raised two rules); CNTLID was 0 in the Controller Lists of CNS 12h and 13h
and the lists ignored CDW10.CNTID; the Namespace Attribute Changed notice was sent although the host never enabled it (Set Features 0Bh bit 8: V34);
the AER limit (AERL) was a constant instead of the value Identify Controller reports.
