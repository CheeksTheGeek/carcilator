# PIPE version history and what this repository implements

Source: the revision history table of Intel PIPE Rev 7.1 (643108, September 2025), pages 12-15 of the PDF (`/mnt/ssd/carc-models-specs/pipe/pipe71.txt`, lines 440-700),
in our words. **Only Rev 7.1 is on disk** (`/root/hw-specs/phy-interfaces/Intel-PIPE-Spec-Rev7.1.pdf`; no 5.x or 6.x file exists anywhere under `/root/hw-specs` or
the extract directory), so the history below is what 7.1 says about its predecessors, not a diff of two documents. Where the printed table centres a revision label in a cell that
holds several bullets, the attribution of a bullet to one of two neighbouring revisions is ambiguous; those rules say "6.1 or 6.1.1" in their `since` column
(`rules-modes.md`) and rules the table never mentions say "not attributable".

## Revisions (oldest first)

| rev | date | what it changed |
|---|---|---|
| 0.1 .. 0.95 | 2002-2003 | drafts: operational detail, timing diagrams, receiver detect sequence, multilane suggestions |
| 1.0 | June 2003 | stable PCIe 1.0a PIPE |
| 1.7 .. 1.9 | 2005-2007 | first generation-2 (5 GT/s) pass, CLKREQ#, TxMargin and selectable de-emphasis, editorial |
| 2.0 | July 2007 | stable |
| 2.7 .. 2.9 | 2007-2008 | USB 3.0 (SuperSpeed): PHY power states, SKP handling, 32-bit data path, receiver equalization training, non-8b/10b compliance patterns |
| 3.0 | March 2009 | final PCIe 2.x / USB 3.0 revision |
| 4.0 drafts | 2011 | PCIe 3.0 (128b/130b, equalization signals), SATA added |
| 4.1 | 2011-2012 | PCLK as PHY input, per-lane clocking, PCIe 3.0 timing examples |
| 4.2 | July 2013 | USB 3.1 (10 GT/s, 128b/132b) |
| 4.3 | Jan 2014 | PTM, L1 substates, PCIe 4.0 (0.3) |
| 4.4 | Nov 2016 | message bus (Rx margining, elastic buffer depth), nominal-empty elastic buffer, Gen 4 rates / FS / LF, SRIS, RxStandby for USB |
| 4.4.1 | Jan 2017 | PCLK-as-input no longer required for the message bus; L1 substates via PowerDown or via RxEIDetectDisable / TxCommonmodeDisable |
| 5.0 | Nov 2017 | SerDes architecture, low pin count (all non-critical signals into message-bus registers), Converged I/O (USB4 predecessor), DisplayPort, 64-bit PCIe SerDes width, RefClkRequired#, elastic buffer error recovery |
| 5.1 | March 2018 | PCIe 5.0 rates; PclkChangeOk / PclkChangeAck required for every rate change; L1 substate PowerDown clarifications; USB LFPS / P1 -> P0 timing; eDP rates; message-bus write rules; sample clocking topologies |
| 5.1.1 | July 2018 | register clean-up (Rx Status0-3 contents moved) |
| 5.2 | Feb 2019 | short reach (MCP), DisplayPort 2.0 rates 10 / 13.5 / 20 Gbps, RxEqTraining, Rx recalibration (IORecal) |
| 5.2.1 | Feb 2020 | Table 3-1 is a sample list; 4-symbol options at 1 GHz |
| 6.0 | June 2020 | PCIe 6.0 (prelim 0.5): SerDes required, 8-bit coefficients, 3-eye timing margining; DP rate override; deep power management (DeepPMReq# / DeepPMAck# / Restore#); RxTermination required for PCIe |
| 6.1 | Aug 2021 | Reset# at any time, PHY mode / DP_mode_Tx_Rx / SerDesArch change only in reset; PCIe 6.0 (0.71) 6-bit coefficients; USB4 power states; MAC-transmitted LFPS for USB4 / DP; digital near-end loopback; MaxRxClkFrequency and RxCLK constraints; RxValid2 |
| 6.1.1 | March 2022 | PAM4RestrictedLevels, SRISEnable clarification, L0p clarification |
| 6.2 | Jan 2023 | USB4 v2 (56-bit PAM3 interface, asymmetric mode), second-pair signals (TxDetectRx2, TxElecIdle2, RxStandby2, ...), lane enable / ready fields, MacCLK lane, USB4 LFPS detection (8.13), DisplayPort power states (8.3.5) |
| 6.2.1 | May 2023 | RxInPhase01Equalization, Rx / Tx direction switching (8.35), link-evaluation feedback format parameter |
| 7.0 | July 2024 | PCIe 7 (prelim 0.7): 160-bit data width, 128 GT/s rate, LocalPresetIndex update, LocalG7FS / LG7LF; error count 8 bits for USB4; RxStatus 101b definition restored; 31.25 MHz PCLK row removed |
| 7.1 | Sept 2025 | 2 GHz PCLK rows in Table 3-1, a typo (precursor / cursor), clarifications to Section 8.30 and Table 8-10 (ErrorCount / SampleCount only if supported), BlockAlignControl address in Figure 9-17 |

There is no "flit" in Rev 7.1 (zero occurrences): PCIe 6.0 Flit Mode needs no pin of its own on PIPE. The 64 GT/s and 128 GT/s rows exist only on the SerDes architecture (Table 3-2: `Rate` 5 and 6,
10 / 20 / 40 / 80 / 160-bit words, `TxElecIdle` one bit per four symbols), the MAC does the 1b/1b framing and the flit; `crates/pcie-flit-bind/tests/flit_over_pipe.rs` carries a flit
stream over the 128b/130b words the original architecture does have.

## Which revision each piece of this repository implements

| piece | revision | notes |
|---|---|---|
| `crates/pcie-pipe`, `docs/ref/pipe/rules.md` (`PIPE-*`) | 7.1 | PCIe, original architecture, 8/16/32 bit, 2.5 .. 32 GT/s; message-bus equalization and margining; elastic buffer; loopback; beacon; L1-substate PowerDown 4 / 5 |
| `crates/usb3-pipe`, `docs/ref/usb3/pipe_rules.md` (`U3-PIPE-*`) | 7.1 | USB mode, original architecture, 8 bit, 5 / 10 GT/s. Divergences from 7.1 found by this lane: see `wip/STATE.md` findings 1 and 2 |
| `crates/pipe71`, `rules-modes.md` (`P71-*`) | 7.1 | all five PHY modes, both architectures: tables generated from the text, configuration and reset, power per mode, rate / width / PCLK change per mode, receiver detect, LFPS and OOB, SerDes rules, deep power management, MacCLK, NELB, pair switching, USB 10 GT/s block cadence, PCLK and synchronous timing |
| `rtl/pipe_ref`, `rtl/usb3_ref` | 7.1 | SystemVerilog MACs for the two original-architecture crates |

## Rule history

`rules-modes.md` carries one row per `P71-*` rule with the revision of the specification that introduced or last changed what it judges (`since`). The `PIPE-*` rules of
`rules.md` and the `U3-PIPE-*` rules carry their section / table cites; their revision attribution follows the same table (message bus 4.4, equalization over the bus 5.0 / 5.1,
USB 10 GT/s 4.2, PCLK as input 4.1) and is not repeated per rule there.
