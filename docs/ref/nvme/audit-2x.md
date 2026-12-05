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
| Identify Controller IEEE OUI (73..75), CNTLID, RTD3R / RTD3E, OAES, CTRATT | Figure 338 (M fields) | zero | zero (no rule can check a registered OUI; the other values 0 mean "not reported") | listed, not ruled |

Left out on purpose (optional, not required by the support-requirement figures): Namespace Management / Attachment, Firmware Commit, Device
Self-test, Directives, Virtualization Management, Doorbell Buffer Config, Sanitize, Security Send / Receive, Telemetry, Persistent Event,
Host Memory Buffer, Timestamp, Keep Alive, Reservations, Flexible Data Placement, the I/O Command Set Profile (CC.CSS = 110b), Controller
Ready Independent of Media (CAP.CRMS.CRIMS = 0).
