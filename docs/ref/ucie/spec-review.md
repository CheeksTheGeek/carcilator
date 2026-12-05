<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UCIe 4.0: review of the specification against the models (round 5)

Method: the text dump of UCIe 4.0 (`/mnt/ssd/carc-models-specs/ucie/UCIe_Specification_rev4p0_ver1p0_final_2026Nov12_public_clean.txt`) was walked chapter by chapter for chapters 3 (Adapter),
4 (Logical PHY), 7 (sideband), 8 (management), 9.5 (registers), 10 (RDI / FDI) and 11 (compliance); every "must" / "required" behaviour that a single Standard Package or Advanced Package
module with one Adapter has to show on its pins, sideband or registers was looked for in `README.md`, `rules.md`, `cts-map.tsv` and the code. Quotes are short.
Status: **done** (modelled, rule + negative + at-limit test + SV reference + Carcilator run), **done in round 5**, **out of scope** (with the clause that makes it optional, or
the configuration it belongs to), **OPEN** (mandatory behaviour that is still missing; stated plainly, not hidden).

## Closed in round 5

| Clause | Behaviour | Where |
|---|---|---|
| 4.3.7, 4.5.3.3.6, Table 4-9 | "Transmitters of the disabled Lanes are tri-stated": judged in the Per Lane ID pattern, in **every LFSR pattern test** and in **ACTIVE**, after a degrade of MBINIT.REPAIRMB or of MBTRAIN.REPAIR (UC-LN3; round 4 judged the ID windows only) | `chk.rs` (`tri_exp`), `tests/lane_map.rs`, fault 140 with `+UCIE_LATESV` / `+UCIE_LATERUST` |
| 9.5.4.4.1 | Force Link Reset (bit 2 of the Adapter Compliance Control): RDI to LinkError, the Link goes through TRAINERROR; the Compliance Mode **field** decides: 01b / 10b "does not reset any registers", 00b "reinitializes to normal mode"; the Adapter does not repeat the parameter exchange in a compliance mode (UC-CP6, UC-CP2, UC-RG1) | Rust Adapter (`reinit`), `ucie_die.sv` (`flr_reinit`), checker (shadow reset at RESET), `tests/flr.rs`, `+UCIE_COMP=5 / 6 / 7`, faults 180 .. 183 |
| 10.3.3.7, Figure 10-6 | the RDI and the FDI of a Link that was up go **Active -> LinkError -> Reset** on TRAINERROR (the PHY used to show Active -> Reset: **model bug found and fixed**, both in the Rust PHY and in the module) | `phy.rs` (`enter_trainerror`), `ucie_die.sv` (`mon_ifc`), `tests/flr.rs the_interfaces_go_through_linkerror...` |
| 3.5, 10.3.3.5, 10.3.3.6, 10.3.3.8, 4.5.3.8 | Adapter LSM **LinkReset / Disabled** negotiation ({LinkMgmt.Adapter0.Req / Rsp.LinkReset / Disable}), the RDI handshake that follows, the Link going down through TRAINERROR to RESET, training held until the Adapter asks for Active, a second batch over the retrained Link (UC-LD1 order, UC-LD2 "Link down within 8 ms") | `d2d.rs` (`ld_step`), `phy.rs` (`ld_active`), `ucie_die.sv` (`ld_step`), `tests/linkdown.rs`, `+UCIE_LD=1 .. 4`, faults 190 .. 192 |
| 4.5.3.8 | the 8 ms of the TRAINERROR handshake run from the start of the request word; the checker counts from the decoded word and now allows the 64 UI word time (a false UC-LT8 on a legal timeout entry) | `chk.rs`, `tests/linkdown.rs the_trainerror_timeout_...` |

## Already modelled (earlier rounds): not repeated here

Sideband packets and the whole LTSM of 4.5.3 (RESET .. ACTIVE, PHYRETRAIN, TRAINERROR, L1 / L2), lane reversal, Advanced Package data lane repair, Standard Package width degrade (x16,
x8), Valid framing, clocking, the Adapter parameter exchange, Formats 1 .. 6, Retry with the Sequence Number Handshake Phase, stack multiplexing, CXL flit mapping, RDI / FDI state arcs,
RDI PM (L1 / L2 / PMNAK), register access over the sideband, the Test / Compliance register block with effect (flit injection, retry injection, Link State Injection, Adapter Compliance
Mode), the Sideband Mailbox, the Management Transport (sideband and mainband paths), chapter 11 mapped in `cts-map.tsv`.

## OPEN: mandatory behaviour that is still missing

These are not optional in the specification text and are **not** implemented; each needs the full bar (model, checker rule, negative / at-limit / ps test, SV reference, Carcilator run,
fault run, mutation) and is the list for the next round.

| Clause | Missing behaviour |
|---|---|
| 3.6, 10.1.7 | **Adapter LSM power management negotiation**: {LinkMgmt.Adapter0.Req / Rsp.L1 / L2} (and PMNAK) between the Adapters before the RDI PM handshake; the models run the RDI handshake of 10.1.7 only. 3.6: "Power management states are mandatory for PCIe and CXL protocols"; Streaming may always answer PMNAK. |
| 3.9, 9.5.3.9 .. 9.5.3.13 | **Runtime Link Testing using Parity**: parity bytes inserted every 256 * 256 * N bytes, {ParityFeature.Req / Ack / Nak} negotiation in Retrain / L1, parity logs; the registers are storage only. No capability bit gates it, so it is not "optional" in the text (the compliance chapter does not test it). |
| 9.5.1.5, 9.5.1.6, 9.5.3.2 .. 9.5.3.8 | **Hardware-driven register bits**: Link Status (speed, width, training status), error status / header logs set by events, `Remote Register Access Threshold` escalation; the Link Control flit-format enable bits (13 .. 17, 19, 20) and the Target Link Speed / Width do not gate {AdvCap.Adapter} / MBINIT.PARAM (the models advertise through the harness plusargs). The Link Control bits 10 (Start UCIe Link training) and 11 (Retrain UCIe Link) are RsvdP for "Others" and RW only for RP / DSP (Table 9-9): not applicable to the module role modelled (an endpoint). |
| 4.6 | **Runtime Recalibration responder**: a Transmitter that receives {RECAL.track pattern init req} must send the Track pattern while ACTIVE; the messages are in the vocabulary, the Track pattern in ACTIVE and the sequence are not modelled (the requester side is the Receiver's option; TARR is optional). |
| 4.3.4, 4.3.5, 4.3.6, 9.5.3.39 | **Advanced Package clock / track / Valid repair** ("The specification supports remapping of one broken Lane for TCKP_P/RCKP_P, TCKN_P/RCKN_P and TTRK_P/RTRK_P", 4.3.4): MBINIT.REPAIRCLK / REPAIRVAL run the Standard Package flow of one pattern check, no `{apply repair}`, and the Clock, Track, Valid and Sideband Repair register (9.5.3.39) holds no result. The data lane repair itself is done. |
| 4.5.3.2, 9.5.3.39 | Advanced Package **sideband repair** (the redundant sideband clock / data pair, RXDATASBRD / TXDATASBRD): not modelled; whether a UCIe-A module "must" support it was not established from the text read, so it is listed here and not as optional. |
| 10.3.2, 10.3.3 | RDI / FDI **stall handshake**: "On RDI, the Stallreq/Ack mechanism must be used when exiting Active state to Retrain, PM, LinkReset or Disabled states" (10.3.2); the interface samples carry `pl_stallreq` / `lp_stallack`, the models never raise them. The clock gating handshakes (`pl_clk_req` / `lp_wake_req`) are not modelled either. |
| 3.3.2 / Table 3-2 | **Format 2 without Retry** (68B flits with the Retry bypass) is not negotiated. |
| 3.8 | Selective Nak is "must not be implemented" (so absent by design); NAK_WITHDRAWAL and the up to six Explicit flits after a replay timeout inside the Handshake Phase are not modelled. |
| 8.2.4.2, 8.2.5.1.4, 7.1.2.5.5, 8.2.4.4 | Management Transport: segmentation across several RxQ-IDs, the sideband PM messages, the Heartbeat / 'Init Done' timeout flow (the sideband path is single RxQ, one stack). |
| 11.3 | PHY compliance **effects** of the PHY Compliance Control registers (pattern generation, lane test, BER counters): the registers exist for the four module instances (`gen_regs.py`) but drive no PHY behaviour. |

## Out of scope (with the reason)

| Clause | Item | Reason |
|---|---|---|
| 8.1 (all of 8.1.x, 8.3 UDA) | Manageability: Management Capability Directory, Chiplet Capability Structure, access control, UMAP, circular buffers, lifecycle states, DFx hubs | "UCIe Manageability is optional" (8.1.1); the Management Transport path (8.2) that it uses is modelled |
| 4.7, 4.8, 1.3 | Multi-module Links, retimers and their credits | a different configuration (several modules / a retimer die), not a property of one module |
| chapter 6, 12, 13 | UCIe-3D, UCIe-Co-op, UCIe.mem | other product definitions |
| chapter 5 | electrical signalling, eye sweeps, equalisation, Vref | analog; the handshakes are modelled, the electrical behaviour has no pin-level meaning on the 125 ps grid |
| 4.1.5.1, 4.1.5.2 | Sideband Performant Mode Operation, Priority Sideband Packet Transfer | negotiated features with a capability bit and a Link Control enable (9.5.1.5 bits 21, 22); the models negotiate them off |
| 4.5.3.9.1 | L2 Sideband Power Down | negotiated feature (capability bit, Link Control bit 23), negotiated off |
| 4.5.3.4.14 | MBTRAIN Stall | negotiated feature (Link Control bit 24), negotiated off |
| 4.6 | Tx Adjustment during Runtime Recalibration (TARR) | "optional feature" (4.6) |
| 5.3.3, 11.3 | TX equalisation, voltage / timing margining | electrical (listed na in `cts-map.tsv`) |
| rates above 8 GT/s | 12 .. 64 GT/s | their UI is not a multiple of the 125 ps tick (README section 2) |
