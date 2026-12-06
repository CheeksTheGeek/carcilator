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

## OPEN: behaviour the text makes mandatory that is still missing

These are **not** implemented in round 5 (the lane stopped after items 1 .. 4 and the review; `wip/STATE.md` lists them as the work that is left). Each row carries the sentence of the
text that makes it mandatory (read in the 4.0 dump for this review); each needs the full bar (model, checker rule, negative / at-limit / ps test, SV reference, Carcilator run, fault run,
mutation) before it can be called done.

| Clause | Missing behaviour | Why it is not optional (text) |
|---|---|---|
| 3.5, 3.6, 10.1.7 | **Adapter LSM power management negotiation**: {LinkMgmt.Adapter0.Req / Rsp.L1 / L2} (and PMNAK) between the Adapters before the RDI PM handshake; the models run the RDI handshake of 10.1.7 only | 3.5: "Adapter LSM state transitions are coordinated with remote Link partner using {LinkMgmt.Adapter*} sideband messages"; 3.6: "Power management states are mandatory for PCIe and CXL protocols" (Streaming may always answer PMNAK) |
| 3.9, 9.5.3.9 .. 9.5.3.13 | **Runtime Link Testing using Parity**: parity bytes every 256 * 256 * N bytes, {ParityFeature.Req / Ack / Nak} in Retrain / L1, parity logs; the registers are storage only | "When this mechanism is enabled, the Adapter inserts 64*N Bytes ..."; no capability bit gates it (no "parity" in the Link Capability register tables 9.5.1.4); not in the compliance chapter |
| 7.1.3.1, 7.1.3.2 | **Sideband parity errors**: the Receivers of RDI / FDI and of the sideband link check Data and Control Parity; the error is a UIE and takes the RDI to LinkError. The Rust PHY and the module accept a packet with a wrong parity (the checker only reports a transmitter that sends one: UC-SB5) | "All Receivers associated with RDI and FDI must check received messages for data or control parity errors, and these errors must be mapped to Uncorrectable Internal Errors (UIE) and transition RDI to LinkError state" |
| 9.5.1.6, 9.5.3.2 .. 9.5.3.8 | **Hardware-driven register bits**: Link Status (speed, width, training status), error status and header logs set by events; the Link Control flit-format enables (bits 13 .. 17, 19, 20) and Target Link Speed / Width do not gate {AdvCap.Adapter} / MBINIT.PARAM (the models advertise through harness plusargs) | Table 9-9: "If set, enables ... advertisement if the corresponding capability is supported" (RW for every role); status registers are hardware-set by definition. Link Control bits 10 (Start UCIe Link training) and 11 (Retrain UCIe Link) are RW for RP / DSP only and RsvdP for "Others": not applicable to the endpoint role modelled (so not in this row) |
| 8.2.5.1.3, 8.2.4.4 | **Management Transport on the sideband: Heartbeat and Init Done timeout flows**: the MPG sends an MPM at most 4 ms apart (a credit return of VC0 with cr_ret 0 when idle), the receiver's 8 ms Heartbeat timer, de-assertion of `mp_mgmt_up` after 16 ms, a control parity error on an MPM invokes the flow; the sideband PM messages (7.1.2.5.5, 8.2.5.1.4) | "the Management Port Gateway (MPG) must guarantee an MPM transmission of no more than 4 ms apart"; the Management Transport path itself is optional (8.1.1) but its rules apply once it is negotiated, which the models do |
| 4.6 | **Runtime Recalibration responder**: the partner of a {RECAL.track pattern init req} sends {RECAL.track pattern init resp} and the Track pattern of 5.5.1 while ACTIVE (and the done handshake); the messages are in the vocabulary only. The requesting Receiver is the option ("can be used by the Receiver"), TARR is optional | "The UCIe Module Partner sends a {RECAL.track pattern init resp} sideband message and enables its Track signal Transmitter" |
| 10.3.2, 10.3.3 | RDI / FDI **stall handshake** (`pl_stallreq` / `lp_stallack`) on graceful exits from Active; the clock gating handshakes (`pl_clk_req` / `lp_wake_req`) | "On RDI, the Stallreq/Ack mechanism must be used when exiting Active state to Retrain, PM, LinkReset or Disabled states" (10.3.2); the interface samples carry the signals, the models never raise them |
| 4.3.4, 4.3.5, 4.3.6, 9.5.3.39 | **Advanced Package clock / track / Valid repair**: MBINIT.REPAIRCLK / REPAIRVAL run the Standard Package flow of one pattern check, no `{apply repair}`, and the Clock, Track, Valid and Sideband Repair register holds no result; the data lane repair itself is done | 4.3.4: "The specification supports remapping of one broken Lane for TCKP_P/RCKP_P, TCKN_P/RCKN_P and TTRK_P/RTRK_P" (a capability of the interface; whether a module must implement it was not established from the text, so it is listed rather than called optional) |
| 4.5.3.2, 9.5.3.39 | Advanced Package **sideband repair** (redundant sideband clock / data pair, RXDATASBRD / TXDATASBRD) | same: mandatory status not established from the text read |
| 3.3.2, Table 3-2 | **Format 2 without Retry** (68B flits with the Retry bypass) is not negotiated (the header decode of `fmt2` exists) | the table exists in the text; whether a module without Retry must be supported was not established |

Not in the list although the models do not do it: Selective Nak ("must not be implemented"), NAK_WITHDRAWAL (3.8: "NAK_WITHDRAWAL_ALLOWED is always cleared to 0"): absent by design; segmentation of Management Port Messages
(8.2.4.2 defines it across several RxQ-IDs only, see Out of scope).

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
| 8.2.4.2 | Management Port Message segmentation | 8.2.4.2 defines it only across several RxQ-IDs ("send the individual segments across multiple RxQ-IDs"); one module with one stack has one RxQ-ID |
| 3.8 | NAK_WITHDRAWAL, Selective Nak | absent by design: "NAK_WITHDRAWAL_ALLOWED is always cleared to 0"; Selective Nak "must not be implemented" |
| 11.3, 9.5.4.5 | PHY compliance **effects** of the PHY Compliance Control registers (BER counters, margining, pattern generation) | 11.3 lists them as DUT **capabilities** (`cts-map.tsv`, kind "capability"); the registers exist for the four module instances (`gen_regs.py`) and hold values only |
| 3.1, 3.2.1.2 | Enhanced Multi_Protocol (a different protocol per stack), per-stack Link state machines beyond bring-up | a different configuration (several protocol stacks of different protocols); stack multiplexing of identical stacks is modelled |
