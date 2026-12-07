<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# PCIe configuration-space conformance audit (PCI Express Base Specification 6.0)

Audit of the configuration space `crates/pcie4-carc` presents (`cfgspace.rs`: PF0 and the images of PFs 1.., `multifn.rs`: PFs 1.. and
SR-IOV VFs) against PCIe Base 6.0, chapter 7 (registers), 6.6.2 (FLR) and 9.3 (SR-IOV). The specification is licensed and is not
reproduced: rules are cited by clause with at most a few quoted words. Verdicts: **confirmed**, **corrected** (fixed, with a test),
**model definition** (deliberate, outside the Base Specification's rules for an Endpoint), **not modelled**.

The checker `crates/pcie4-carc/src/cfgrules.rs` is a pure function over an image (`(offset, reset value, read-only mask)`, the form
`image_pf` / `image_vf` produce) plus `check_flr` over the registers before / after an FLR. Its catalogue `RULES` has 25 rules; the unit
test `every_rule_has_a_negative` mutates a clean image per rule and requires exactly that rule to fire, and `the_seeded_images_conform`
requires no violation on single-function, multi-function (PF0, PF1, a VF) and minimal configurations.

## Corrections

| # | register | clause | before | now |
|---|---|---|---|---|
| 1 | Header Type, Multi-Function Device (0Eh bit 7) | 7.5.1.1.9 | 0 in a core with several PFs | Set when there are several PFs (SR-IOV: only non-VFs count) |
| 2 | VF Device ID register | 7.5.1.1.2 ("For VFs, this field must return FFFFh") | the VF Device ID | FFFFh (software reads the PF's VF Device ID register, 9.3.3.11) |
| 3 | VF Command | 7.5.1.1.3 (I/O Space, Memory Space, Interrupt Disable VF ROZ; Parity Error Response, SERR# VF RsvdP) | Bus Master and INTx Disable writable | only Bus Master Enable writable |
| 4 | VF Device Control | 7.5.3.4 (every bit VF RsvdP except Initiate FLR) | reset 2810h, low half writable | reads 0, only Initiate FLR writable |
| 5 | PF Device Control bits 8, 9, 10 | 7.5.3.4 ("Functions that do not implement this capability hardwire this bit to 0b") | writable | Phantom Functions Enable and Aux Power PM Enable hardwired 0; Extended Tag Field Enable writable only when Device Capabilities advertises it |
| 6 | Device Control 2 | 7.5.3.16 (bits tied to capabilities in Device Capabilities 2 are RsvdP; here that register is 0) | all 16 bits writable | only AtomicOp Requester Enable and the two IDO enables (RW permitted); 10-Bit Tag Requester Enable (bit 12) is RW only when Device Capabilities 2 bit 17 (10-Bit Tag Requester Supported, 7.5.3.15) is set, which the Intel P-tile (Port 0, x8/x16 endpoint) and R-tile configurations advertise (`CoreCfg::tag10_req`; PT-ID-06, RT-ID-04) |
| 7 | Link Capabilities bit 22, ASPM Optionality Compliance | 7.5.3.6 ("must be set to 1b in all Functions") | 0 | 1 |
| 8 | PM Control/Status PowerState | 7.5.2.2 ("the data is discarded and no state change occurs") | any value stored | a write of the unsupported D1 / D2 leaves the state (PF0 by `filter_power_state` each engine clock, PFs 1.. in `Space::write`) |
| 9 | Status bit 3, Interrupt Status | 7.5.1.1.4 | never set | follows the INTx line the application asserts, independent of Interrupt Disable |
| 10 | SR-IOV Control bit 4, ARI Capable Hierarchy | 9.3.3.3.5 ("RW in the lowest-numbered PF and hardwired to 0b in all other PFs") | writable in every PF | writable in PF0 only |
| 11 | FLR | 6.6.2 | the whole image was re-seeded: Max_Payload_Size, ASPM Control, RCB, CCC, Extended Synch, ECPM, Hardware Autonomous Width / Speed Disable and the Link Status registers returned to their initial values | those bits are kept (`seed_flr`, `FLR_KEEP_*`), also for PFs 1.. |

Observable result lines: none of the `PCIE4:` / `CHK-TL:` lines depend on these words; `programs.rs` checks (cache line size, Command, BAR0,
MSI-X enable, Device Control 2810h with MPS untouched, DSN after the FLR) hold unchanged.

## Confirmed (no change)

Vendor / Device / Revision / Class / Subsystem IDs read-only (7.5.1.1.1, .2, .5, .6, 7.5.1.2.3); Command bits 3, 4, 5, 7, 9 hardwired 0
and bits 0, 1, 2, 6, 8, 10 writable (7.5.1.1.3); Status Capabilities List bit (7.5.1.1.4); Cache Line Size RW with no effect (7.5.1.1.7);
BAR type encodings (memory 00b / 10b, prefetchable bit 3, I/O bit 1 reserved, size = power of two with the low bits read-only, 7.5.1.2.1);
Expansion ROM BAR read-only 0 (not implemented, 7.5.1.2.4); Capabilities Pointer and capability chaining (7.5.1.1.11, 7.9.1); Interrupt Pin
read-only, Interrupt Line RW (7.5.1.1.12, .13); PM capability version 011b, No_Soft_Reset Set (7.5.2.1, 7.5.2.2); MSI 64-bit capable,
Enable and Multiple Message Enable the only writable control bits, address[1:0] and data[31:16] read-only (7.7.1.2 to 7.7.1.5); PCI Express
capability version 2 and Endpoint type (7.5.3.2); Device Capabilities (MPS supported, Extended Tag, Role-Based Error Reporting, FLR
Capable) and Device Control reset value 2810h (7.5.3.3, 7.5.3.4); Link Capabilities speed / width encodings (7.5.3.6); Link Capabilities 2
Supported Link Speeds Vector (7.5.3.18); Link Status RW1C bits 14 and 15 (7.5.3.8); Link Control 2 Target Link Speed and Hardware Autonomous
Speed Disable (7.5.3.19); MSI-X Message Control, Table / PBA offset and BIR (7.7.2.1 to 7.7.2.4); extended capability list header, Next
Offset and alignment (7.6.3); DSN (7.9.3); ARI Next Function Number chain and read-only control (7.8.8); SR-IOV header, TotalVFs / InitialVFs,
NumVFs, VF Enable / VF MSE, Function Dependency Link, First VF Offset / Stride, Supported Page Sizes (the six required sizes), System Page
Size default 4 KB, VF BAR encodings (9.3.3.1 to 9.3.3.14); FLR initiates through Device Control bit 15 which reads 0 (7.5.3.4).

## Model definitions

* **Endpoint Link registers stand in for the root port's** (Retrain Link, Link Training, Link Bandwidth Management Status, Link Autonomous
  Bandwidth Status, DL Link Active, Hardware Autonomous Width / Speed Disable): the Base Specification makes these reserved or Downstream-Port
  registers for an Endpoint (7.5.3.6 to 7.5.3.8); the model keeps them in the endpoint's capability so the host can drive link retraining
  (`pcie-downshift.md`, S2).
* Maximum Link Speed values 8 (Gen7/Gen8 are beyond Base 6.0, `pcie-gen8.md`) and Maximum Link Width 12 (the x12 option) are model
  extensions of 7.5.3.6.
* A VF's PCI Express capability repeats the PF's Device Capabilities (MPS, Extended Tag, FLR Capable); the VF has no PM, MSI or link
  registers.
* System Page Size accepts any value: the clause makes zero, several bits, or an unsupported bit "undefined" (9.3.3.13), so no behaviour is
  required.
* PFs 1.. repeat PF0's header, BARs and capabilities with Device ID + 100h x PF (a QDMA / multi-PF choice, no clause).

## Not modelled (gaps)

* **AER** (7.8.4), Resizable BAR, ACS, TPH, PASID, ATS, LTR, DPC, L1 PM Substates, Physical Layer extended capabilities: absent from the image.
  Their absence is legal (all optional for an Endpoint); nothing to check.
* **ASPM Support / Link Capabilities exit latencies** read 00b / 0: "No ASPM Support" is an encoding of 7.5.3.6; whether Base 6.0 requires L1
  in every Port was not found in the text and is left open.
* **Max_Payload_Size / Max_Read_Request_Size writes beyond the supported range** and the reserved codes 110b / 111b are stored: the clause
  says "Values permitted to be programmed are indicated by the Max_Payload_Size Supported field" without stating the register's behaviour
  for others (7.5.3.4); a write filter in the PF0 engine path would be needed and is outside `pcie4-carc`.
* **Power states**: D3hot does not stop the Function responding to memory / I/O requests (5.3.1.4.1) and PME_Status / PME_En are inert (PME
  Support is 0).
* **Status error bits** (Master Data Parity Error, Signaled / Received Target and Master Abort, Detected Parity Error, Signaled System
  Error) and Device Status error bits are RW1C in the Base Specification and are never set; the image keeps them read-only 0.
* **MSI Multiple Message Enable above Multiple Message Capable**, MSI-X Function Mask semantics for pending vectors, VF Migration: the
  clauses leave the first undefined, the rest are outside the registers.
* **Reset classes**: Conventional Reset's treatment of sticky (RWS / RW1CS) registers does not arise (no sticky registers are modelled);
  FLR of a VF re-creates the VF image (its Link / MPS registers are RsvdP).

## Gates

`cargo test` in `crates/pcie4-carc` (`tools/pcie4/test.sh`: composed path and the fast-path rerun; `cfgrules::tests`, `cfgspace::tests`),
the shell tests `tools/{xdma,qdma}/test.sh`, which link the same crate, and the single-function before/after diff
`tools/pcie4/run_all.sh <dir> 64 512` (sorted `PCIE4:` / `CHK-TL:` lines identical to main).
