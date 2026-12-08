# PIPE (PHY Interface for PCI Express, SATA, USB 3.2, DisplayPort, USB4): PCIe-mode extraction

Source: Intel, "PHY Interface for the PCI Express*, SATA, USB 3.2, DisplayPort*, and USB4* Architectures Specification",
**Revision 7.1, September 2025, Reference Number 643108** (downloaded from
`https://cdrdv2-public.intel.com/643108/643108_PIPE_Arch_Spec_Rev_7_1.pdf` to `/mnt/ssd/carc-models-specs/pipe/pipe71.pdf`,
outside git; text via `pdftotext -layout`). Rev 7.1 is the newest public revision found (the search did not surface a separate
Rev 6.x PDF; 7.1 supersedes it and covers PCIe up to 64 GT/s, with 128 GT/s rows). Citations are `§section`, `Table n-m`,
`p.N` (the page number printed in the footer of the PDF). The document licence allows internal reproduction only, so this file is an
extraction in our words, not a copy; `rules.md` holds the testable statements.

> Other PHY modes, the SerDes architecture, MacCLK, deep power management, near-end loopback and pair switching are in `crates/pipe71`: rules `rules-modes.md` (`P71-*`),
> version history `versions.md`, design and specification inconsistencies `docs/design/pipe71.md`, resume note `wip/STATE.md`, mutation `mutation-report71.md`.

## 1. Architectures (§2.6, §4.1, §4.2)

* **Original PIPE** (§4.1, Fig 4-4..4-7): the PHY holds the 8b/10b (2.5/5 GT/s) or 128b/130b (8/16/32 GT/s) encoder/decoder, the
  receive elastic buffer (SKP add/remove), symbol and block alignment, receiver detect, electrical-idle detect, polarity inversion
  and loopback. Per lane: `TxData[7:0|15:0|31:0]` + `TxDataK`, `RxData` + `RxDataK`, `TxDataValid`, `RxDataValid`,
  `TxStartBlock`/`TxSyncHeader[1:0]`, `RxStartBlock`/`RxSyncHeader[1:0]`.
* **SerDes architecture** (§4.2, Fig 4-8/4-9): the PHY is only a serializer/deserializer; `TxData` is 10/20/40/80/160 bits of
  already-encoded line data, `RxCLK` is the recovered clock, loopback and elastic buffer live in the MAC. Required for PCIe 64/128 GT/s
  (Table 3-1 lists those rows with SerDes widths only).
* **Scrambling is in the MAC in both architectures** (Figure 2-1, p.17, partitioning of the PHY layer for PCIe, places "Scrambling/Descrambling" in the MAC
  layer): the PHY never scrambles or descrambles PCIe data. `TxData` carries already-scrambled bytes. (Consequence here: the PHY
  model only encodes and decodes; the MAC model owns the scrambler.)

## 2. Signals, PCIe mode (Tables 6-1..6-25)

Input/output is from the PHY's point of view. Rev 7.1 moved several older pins (TxDeemph, TxMargin, TxSwing, RxPolarity,
BlockAlignControl, EncodeDecodeBypass, RxEqEval, LocalFS/LF, ...) into message-bus registers (§7).

### Data (Tables 6-1..6-4, 6-19, 6-20)
| signal | dir | notes |
|---|---|---|
| `TxData` | in | 8/16/32 bits (original); byte 0 = bits [7:0] is first on the wire (Table 6-1, p.46) |
| `TxDataK` | in | one bit per byte, 1 = K symbol; unused at >= 8 GT/s (Table 6-19, p.72) |
| `TxDataValid` | in | 0 = PHY ignores the data this PCLK; MAC keeps it 1 in modes that do not need it; **required at 8 GT/s and above** and in the "1 in N PCLKs" rows of Table 3-1 (p.46) |
| `RxData`, `RxDataK` | out | symmetric; first symbol received in the low byte (Tables 6-4, 6-20) |
| `RxDataValid` | out | 0 = MAC ignores the data this PCLK; must not assert while `RxValid`=0 where it is required (Table 6-20, p.73) |
| `TxStartBlock`, `TxSyncHeader[1:0]`, `RxStartBlock`, `RxSyncHeader[1:0]` | | 8/16/32 GT/s only; a block starts on byte 0 (Tables 6-19..6-22) |

### Command and status (Tables 6-5..6-8, 6-21)
| signal | dir | notes |
|---|---|---|
| `PHY mode[3:0]` | in | 0 = PCIe; changed only during reset |
| `SerDesArch` | in | 1 = SerDes architecture; changed only during reset |
| `Reset#` | in | async, low; PHY goes to its lowest power state, message bus idle (Table 6-5 sheet 2, p.50) |
| `PowerDown[3:0]` | in | PCIe: 0 P0, 1 P0s, 2 P1, 3 P2, 4..15 PHY specific (Table 6-5 sheet 3, p.51) |
| `TxDetectRx/Loopback` | in | receiver detect (P1/P2, `TxElecIdle`=1) or loopback (P0, `TxElecIdle`=0) (§8.23 Table 8-5) |
| `TxElecIdle[3:0]` | in | original PIPE uses bit 0; sampled together with `TxDataValid` (p.50) |
| `TxCompliance` | in | negative running disparity for the byte of this cycle; P0 only (§8.18, p.142) |
| `Rate[3:0]` | in | PCIe 0 2.5, 1 5.0, 2 8.0, 3 16, 4 32, 5 64, 6 128 GT/s (p.57) |
| `Width[2:0]` | in | original: 0 = 8 bit, 1 = 16 bit, 2 = 32 bit; SerDes 0..4 = 10,20,40,80,160 (p.59) |
| `PCLK Rate[4:0]` | in | PCIe 0 62.5 MHz ... 6 4000 MHz, x2 per step (p.60) |
| `RxStandby` | in | PCIe: receiver active (0) / standby (1) in P0 and P0s (p.62) |
| `RxTermination` | in | receiver terminations present |
| `PhyStatus` | out | completion of: stable PCLK after reset, power change, rate change, receiver detect (Table 6-8, p.64) |
| `RxValid` | out | symbol lock (8b/10b), block aligner state (8+ GT/s), recovered-clock-stable (SerDes) |
| `RxElecIdle` | out | receiver idle; at >= 5 GT/s the MAC must use its own idle-entry detection (p.64) |
| `RxStatus[2:0]` | out | 000 ok, 001 SKP added, 010 SKP removed, 011 receiver detected, 100 decode error (and optionally disparity), 101 EB overflow, 110 EB underflow, 111 disparity error (Table 6-8 sheet 2, p.65) |
| `RxStandbyStatus` | out | mirrors the receiver state (p.63) |
| `PclkChangeOk`/`PclkChangeAck` | out/in | PCLK-as-PHY-input rate-change handshake (§8.4.1, Table 8-3) |
| `AsyncPowerChangeAck` | in | transitions between states without PCLK (L1 substates) |
| `SRISEnable`, `ShortChannelPowerControl`, `RxEIDetectDisable`, `TxCommonmodeDisable`, `DeepPMReq#/Ack#`, `Restore#` | | optional low-power signals; not modelled |

### Message bus (§6.1.4, Tables 6-9..6-14, §8.29)
`M2P_MessageBus[7:0]` (MAC to PHY) and `P2M_MessageBus[7:0]` (PHY to MAC), PCLK synchronous, idle = all zeroes. Commands (4 bit):
0 NOP (1 cycle), 1 write_uncommitted (3 cycles: cmd+addr[11:8], addr[7:0], data), 2 write_committed (3), 3 read (2), 4 read
completion (2: cmd, data), 5 write_ack (1). A transaction starts on idle-to-non-idle and runs in contiguous cycles; the next may
follow back-to-back. Writes are buffered (minimum depth 5) and applied atomically by the write_committed; the initiator waits for
the write_ack; one read outstanding per direction; reads and writes are not mixed.

PHY registers (12-bit space, MAC writes; §7.1): `0h/1h` Rx Margin Control0/1; `2h` Elastic Buffer Control; `3h` Rx Control0 (bit1
RxPolarity, bit0 elastic buffer mode); `4h` Rx Control1 (RxInPhase01Equalization, IORecal, RxEqTraining); `6h` Rx Control3 (bit2
InvalidRequest, bit1 RxEqInProgress, bit0 RxEqEval); `7h` EB location update frequency; `8h` Rx Control4 (bit1 ElasticBufferResetControl,
bit0 BlockAlignControl); `402h/403h/404h` TxDeemph[5:0]/[11:6]/[17:12] (C-1, C0, C+1); `405h` GetLocalPresetCoefficients + LocalPresetIndex;
`406h/407h` FS/LF of the link partner; `408h` TxSwing/TxMargin; `409h` TxDeemph_Cminus2; `800h` bit0 EncodeDecodeBypass; `801h` near-end loopback.
MAC registers (PHY writes; §7.2): `0h..2h` margin status; `3h/4h` elastic buffer status/location; `5h` IORecalDone/RxEqTrainDone; `Ah/Bh/Eh/Fh`
link-evaluation feedback (figure of merit / direction change); `400h..402h` LocalTxPresetCoefficients; `403h/404h` LocalFS/LF (8 GT/s);
`405h/406h` 16 GT/s; `Ch/Dh` 32 GT/s; `408h/409h` 64 GT/s; `40Bh/40Ch` 128 GT/s.

## 3. Data width and PCLK (Table 3-1, pp.28-30)
Any (rate, PCLK, width) row is legal as long as `TxDataValid`/`RxDataValid` strobe at the "1 in N" rate that matches the serial bandwidth.
Rows used in this library (PCIe, original PIPE, PCLK as PHY output): 2.5 GT/s with 500 MHz x 8 bit and strobe 1 in 2; 5.0 GT/s with 500 MHz x 8 bit,
no strobe; 2.5 GT/s 250 MHz x 8 bit (no strobe) and 5.0 GT/s 250 MHz x 16 bit (no strobe) for the width-change flow. 8.0 GT/s needs 8-bit 1000 MHz or 16-bit
500 MHz with the 128b/130b backlog strobe (N = 4/8/16 blocks for 8/16/32 bit, §8.27).

## 4. Behaviour (§8)
* Reset (§8.2, p.116): hold Reset# until power and CLK are stable. While asserted the MAC drives TxDetectRx=0, TxElecIdle=1,
  TxCompliance=0, PowerDown=P1, Rate=2.5 GT/s. PhyStatus deassertion after Reset# deassertion = PCLK stable and default power state reached.
  No operational sequence before that.
* Power (§8.3.1, pp.116-118): P0 normal; P0s only with an idle transmitter; P1 selected clocks off, PCLK on, only with both directions idle
  (Detect, Disabled, L1.Idle without L1 substates); P2 PCLK off, asynchronous. Legal MAC requests: P0<->P0s, P0<->P1, P0<->P2. Each transition
  completes with a one-cycle PhyStatus; the MAC starts nothing until then.
* Rate / width / PCLK change (§8.4.1, p.126): only in P0 or P1 with TxElecIdle=1 (and RxStandby=1 in P0). One-cycle PhyStatus when done; the
  MAC must not deassert TxElecIdle/RxStandby, change power or rate again before it. A rate and a power change at once: change the rate first
  (unless the PHY supports the combination). PCLK-as-input uses PclkChangeOk/PclkChangeAck.
* Receiver detect (§8.7, p.130): P1 (optionally P2), TxElecIdle=1, MAC asserts TxDetectRx, PHY answers with a one-cycle PhyStatus and RxStatus 011
  (present) or 000 (absent); the MAC holds TxDetectRx until PhyStatus, then drops it before the next detect, power change or rate change.
* Electrical idle (§8.19, p.143; Table 8-5, p.153): TxDataValid must be 1 whenever TxElecIdle toggles. TxElecIdle=0 is illegal in P0s and P1.
  P0: {Detect/Loopback, TxElecIdle}: 00 transmit, 01 idle, 10 loopback, 11 illegal. P1: 01 idle, 11 detect. P2: x0 beacon, 01 idle, 11 detect.
  Data transferred before TxElecIdle asserts is sent before the lane goes idle. The EIOS COM must sit on the low-order byte.
* Elastic buffer (§8.14, pp.134-136): nominal half-full: the PHY adds/removes SKP symbols (one at 2.5/5 GT/s, four at 8+ GT/s) and reports RxStatus
  001/010 for one cycle with the COM of the SKP OS (8b/10b); nominal empty: the PHY removes all SKP symbols and uses RxDataValid.
* Errors (§8.15): decode 100, disparity 111 (or 100), overflow 101, underflow 110. Loopback §8.16. Polarity §8.17: inverted data within 20 PCLKs
  of RxPolarity. Negative disparity §8.18.
* 128b/130b (§8.27, pp.156-157): the PHY adds 2 bits per 128; TxDataValid/RxDataValid deassert for one PCLK exactly every N blocks.
* Link equalization evaluation (§8.21, p.145; §9.10): MAC sets RxEqEval (with RxEqInProgress), PHY answers by writing LinkEvaluationFeedback*,
  MAC clears RxEqEval, may abort by clearing early (then PHY completes quickly and the result is ignored).
* Message bus: §8.29.1 (pp.158-159), Table 8-8 posted-to-posted writes, Table 8-9 register groups, §8.29.2 (LocalFS/LF updated before the rate-change PhyStatus).

## 5. What this library implements of it
`rules.md`: every rule has a stable ID, a citation, the side that must obey it and the status of its executable check
(`crates/pcie-pipe/src/rules.rs`) and negative test.
