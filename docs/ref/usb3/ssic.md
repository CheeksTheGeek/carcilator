<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# SuperSpeed Inter-Chip (SSIC) supplement 1.02: what is modelled

Generated from `usb3::ssic::SECTIONS` by `crates/usb3/tests/ssic.rs` (`USB3_WRITE_CATALOGUE=1`); the test checks that every numbered heading of the supplement (`superspeed_inter-chip_supplement_1_02_19may2014.txt`) has a row. SSIC is USB 3.0 over the MIPI M-PHY: the M-PHY (electrical layer, LS-MODE / HS-BURST / STALL / HIBERN8 state machine, attribute tables) and the PHY Adapter's symbol mapping are not USB link behaviour and are not modelled. What the supplement specifies as a digital protocol of its own is the Remote Register Access Protocol (RRAP, 2.5.2): packet codec, a Target, the checker with rules `SSIC-1 .. SSIC-6` (`ssic_rules.md`), and the Table 3-2 timers as a Gen 1 timing profile. They run at the Rust level (negatives in `tests/ssic.rs`) and in Carcilator (`tb_ssic.sv`: an SV RRAP Master and Target over a serial interface that is **defined here**, one bit per 1 MHz clock, byte 0 first, bit 0 first, watched by the checker, with fault runs for SSIC-1 .. SSIC-6; the PIPE testbench itself has no M-PHY). The packet layout of Figure 2-1 was **verified against the rendered figure** (page 23 of the PDF: P = byte 3 bit 7, Rsvd, Data = byte 2, LowerAddr = byte 1, UpperAddr = byte 0 bits 7..4, Rsvd bits 3..2, type bits 1..0), `the_packet_bit_layout_is_the_one_of_figure_2_1`.

Classes: **modelled** (here), **reused** (the USB 3.x model or rule applies unchanged), **gap** (digital and specified, not modelled: the note says why), **M-PHY** (physical layer / M-PHY, nothing for a USB link model), **info**.

| Section | Title | Class | Rules | Note |
|---|---|---|---|---|
| 1 | Introduction | info | - | overview of SSIC, M-PHY as the physical layer, hubs out of scope |
| 1.1 | SSIC Significant Features | info | - | feature summary |
| 1.2 | SSIC and Standard SuperSpeed Comparison | info | - | what changes against SuperSpeed: physical layer, link training mapping, RRAP |
| 1.3 | Related Documents | info | - | references |
| 1.4 | Terminology | info | - | shall / should |
| 1.5 | Acronyms and Terms | info | - | definitions |
| 2 | M-PHY Configuration | M-PHY | - | chapter heading |
| 2.1 | M-PHY for SSIC Overview | M-PHY | - | M-PHY features, LANE / SUB-LINK / LINK architecture |
| 2.1.1 | M-PHY Architecture and the Definition of PAIRs | M-PHY | - | a PAIR is the M-TX / M-RX LANE pair of one direction pair; PAIR0 carries the configuration traffic; no USB link behaviour |
| 2.2 | M-PHY MODULE Capabilities | M-PHY | - | profiles SSIC-Ggr-Ll, multi-LANE capabilities, Tables 2-1 .. 2-3 of M-TX / M-RX capability attributes: values of M-PHY attributes, electrical |
| 2.2.1 | Profile Definitions | M-PHY | - | HS-GEAR 1 / 2, series A / B, 1 / 2 / 4 lanes: the speed is carried at the link layer by the Port Capability LMP (4.1) |
| 2.2.2 | Multi-LANE Capabilities | M-PHY | - | LANE-to-LANE skew by MK0, Table 2-1: PHY parameters (the USB 3.x lane layer models Gen 1x2 skew, rule U3-W1; x4 is not modelled) |
| 2.2.3 | M-TX and M-RX Capabilities | M-PHY | - | Tables 2-2, 2-3: M-PHY capability attribute values |
| 2.3 | M-PHY Configuration Attributes | M-PHY | - | Table 2-4: M-PHY TX configuration attributes |
| 2.4 | M-PHY State Machine | M-PHY | - | the Type-I M-PHY state machine (LS-MODE, HS-BURST, STALL, SLEEP, HIBERN8): states of the PHY, observable at the RMMI and the line, not at PIPE |
| 2.5 | LS-MODE Support | gap | - | PWM-BURST mode and its use for RRAP; the M-PHY burst mechanics are M-PHY |
| 2.5.1 | PWM-BURST Entry in Rx.Detect | gap | - | the order in which DSP and USP start PWM-BURST on PAIR0 and the other PAIRs' SLEEP state: M-PHY state transitions of the PHY Adapter, no pin of the models carries them |
| 2.5.2 | Remote Register Access Protocol (RRAP) | modelled | SSIC-1, SSIC-2, SSIC-3, SSIC-4, SSIC-5, SSIC-6 | Figure 2-1 packets, parity, reserved fields, response pairing and the Table 2-5 address map (reserved registers); the bit extents were checked against the rendered figure (page 23); Carcilator: `tb_ssic.sv` |
| 2.5.3 | PWM-BURST Closure | gap | - | the closure sequence and the re-configuration trigger (RCT) applying the shadow bank: M-PHY configuration state, not a USB packet exchange |
| 2.5.4 | RRAP Timing Parameters | modelled | SSIC-4, SSIC-5 | Table 2-6: tRRAPTargetResponse 50 ms, tRRAPInitiatorResponse 60 ms |
| 3 | Link Layer | reused | - | chapter heading: the USB 3.0 link layer over the M-PHY, with the changes of 3.1 .. 3.8 |
| 3.1 | Bit and Byte Ordering | M-PHY | - | big-endian bit order and byte-to-LANE mapping of 1, 2 and 4 LANEs (Figures 3-1 .. 3-4): the PHY Adapter's serialisation; the two-lane striping of the Gen 1x2 model is the same mapping |
| 3.2 | Logical Idle and FLR non-insertion | reused | U3-C2 | Logical Idle is D0.0 scrambled whenever no packet is sent (U3-C2); no FLR is inserted in HS-BURST (an M-PHY symbol) |
| 3.3 | Line Coding | M-PHY | - | Table 3-1: the SuperSpeed K symbols map to M-PHY markers (MK0, FLR for SKP, a different K code for SDP); a PHY Adapter mapping below PIPE |
| 3.4 | Clock Compensation | gap | U3-C4, U3-C7 | the SKP rules for 1, 2 and 4 LANEs (the same count on every lane, Y/354 per lane): x1 and x2 are the Gen 1 rules U3-C4 / U3-C7 of the models; x4 is not modelled |
| 3.5 | Data Scrambling | reused | U3-C2, U3-W3 | per-lane scrambling with the Gen 1 LFSR, MK0 resetting it: the Gen 1x2 lane layer (U3-W3); the MK0 reset is the M-PHY marker |
| 3.6 | PowerOn Reset and Inband Reset | reused | - | chapter heading |
| 3.6.1 | PowerOn Reset | gap | - | the LTSSM enters Rx.Detect on PowerOn Reset and the modules the M-PHY DISABLED state: a power-on input of the PHY Adapter |
| 3.6.2 | Inband Reset (Hot Reset and Warm Reset) | reused | U3-T4, U3-P10, U3-P11 | Hot Reset and Warm Reset keep the USB 3.0 meaning |
| 3.6.2.1 | Hot Reset | reused | U3-T4 | TS2 ordered sets with the Reset bit, as USB 3.0 (U3-T4); a failed Hot Reset escalates to Warm Reset |
| 3.6.2.2 | Warm Reset | gap | U3-P10 | signalled by the M-PHY LINE-RESET on PAIR0 after tResetDIFN (60 .. 80 ms of DIF-N): the LINE-RESET is an M-PHY line state, not the LFPS of U3-P10 |
| 3.7 | Link Layer Timing Requirements | modelled | - | Table 3-2 (`ssic::LINK_TIMERS`, `ssic::ssic_timing`): PENDING_HP_TIMER 100 us, PM_LC_TIMER 100 us, PM_ENTRY_TIMER 120 us, tPollingActiveTimeout 58 ms, tPortConfiguration 110 us in the model timing; tRetrain, tResetDIFN and tPollingSTALLResidency belong to the M-PHY mapping |
| 3.8 | SSIC Link Training and Status State Machine (LTSSM) | gap | - | the SSIC LTSSM (Figure 3-7) is the SuperSpeed LTSSM with SS.Disabled, Rx.Detect (.Reset, .Active, .LS-MODE), Polling (.STALL), U0 with a STALL sub-state, MPHY.TEST: every difference is a mapping onto M-PHY states (HIBERN8, STALL, LS-MODE); the SuperSpeed states are modelled by the Mac |
| 3.8.1 | SS.Disabled | gap | - | the M-PHY DISABLED state; the exit conditions are the USB 3.2 eSS.Disabled ones (U3-P16) |
| 3.8.1.1 | SS.Disabled Requirements | M-PHY | - | modules in DISABLED |
| 3.8.1.2 | Exit from SS.Disabled | gap | U3-P16 | when directed the LTSSM goes to Rx.Detect.Active (the HIBERN8 exit is M-PHY) |
| 3.8.2 | RX.Detect | gap | - | Rx.Detect.Reset / Active / LS-MODE sub-states: DIF-N / DIF-Z detection and HIBERN8 exit are M-PHY line states |
| 3.8.2.1 | RX.Detect.Reset Requirements | M-PHY | - | RESET, DISABLED state of the RX on all PAIRs |
| 3.8.2.2 | Exit from RX.Detect.Reset | M-PHY | - | HIBERN8 entry |
| 3.8.2.3 | RX.Detect.Active Requirements | M-PHY | - | DIF-N driven on all PAIRs, HIBERN8 exit |
| 3.8.2.4 | Exit from RX.Detect.Active | M-PHY | - | Tactivate before LS-MODE |
| 3.8.2.5 | RX.Detect.LS-MODE Requirements | gap | SSIC-1 | RRAP traffic of PWM-BURST (2.5.2) |
| 3.8.2.6 | Exit from RX.Detect.LS-MODE | gap | - | the CONFIGURE_FOR_HS write and the PWM-BURST closure lead to Polling; a TEST_MODE write to MPHY.TEST: RRAP register effects on M-PHY state |
| 3.8.3 | Polling | gap | - | Polling.STALL then Polling.Active / Configuration / Idle with the tRetrain timer: the USB 3.0 Polling sub-states over an HS-BURST that must be trained (M-PHY) |
| 3.8.3.1.1 | Polling.STALL Requirements | M-PHY | - | M-PHY STALL residency (tPollingSTALLResidency); numbered 3.8.3.1.1 in the supplement |
| 3.8.3.2 | Exit from Polling.STALL | M-PHY | - | HS-BURST entry |
| 3.8.3.3 | Polling.Active/Configuration/Idle Requirements | reused | U3-T6 | no TSEQ and no LFPS handshake; the TS1 / TS2 exchange and the idle symbols are the USB 3.0 ones, tPollingActiveTimeout 58 ms (3.7) |
| 3.8.4 | U0 | gap | - | U0 with a STALL sub-state (Figure 3-11): the M-PHY STALL / HS-BURST toggling is below the link layer |
| 3.8.4.1 | Exit from U0 | gap | - | the order of PWM-BURST, HIBERN8 and LAU / LPMA steps of a U1 / U2 / U3 entry: M-PHY |
| 3.8.5 | U1 | reused | - | chapter |
| 3.8.5.1 | U1 Requirements | reused | U3-P8, U3-P9 | U1 as USB 3.0 (M-TX in STALL) |
| 3.8.5.2 | Exit from U1 | gap | - | exit by an M-PHY burst instead of LFPS |
| 3.8.6 | U2 | reused | - | chapter |
| 3.8.6.1 | U2 Requirements | reused | - | U2 as USB 3.0 (HIBERN8) |
| 3.8.6.2 | Exit from U2 | gap | - | exit through HIBERN8 exit and a burst: M-PHY |
| 3.8.7 | U3 | reused | - | chapter |
| 3.8.7.1 | U3 Requirements | reused | - | U3 as USB 3.0 |
| 3.8.7.2 | Exit from U3 | gap | - | exit through HIBERN8 exit and a burst: M-PHY |
| 3.8.8 | Recovery | gap | - | Recovery with the tRetrain timer over STALL: M-PHY |
| 3.8.8.1 | Recovery.Active Requirements | gap | - | as 3.8.5.2 exit |
| 3.8.8.2 | Recovery.Active/Configuration/Idle Requirements | reused | U3-T6 | as Polling.Active / Configuration / Idle (3.8.3.3) |
| 3.8.9 | Hot Reset | reused | U3-T4 | implemented as specified in USB 3.0 |
| 3.8.9.1 | Hot Reset Requirements | reused | U3-T4 | as USB 3.0 |
| 3.8.10 | SS.Inactive | gap | - | the error state: the link is non-operational and the PHY issues a LINE-RESET on PAIR0 (M-PHY); the SuperSpeed eSS.Inactive of the Mac is modelled |
| 3.8.11 | MPHY.TEST | gap | - | the M-PHY test state, entered by a TEST_MODE write over RRAP (chapter 6) |
| 4 | Protocol Layer | reused | - | chapter heading: the USB 3.0 protocol layer |
| 4.1 | Port Capability Link Management Packet (LMP) | reused | U3-N7 | the link speed field carries the SSIC profile (2.2.1); the LMP format is USB 3.0's |
| 4.2 | Timing Parameters | gap | U3-X7 | Table 4-1: tIsochTimestampGranularity and the relaxed ITP timestamp accuracy: the ITP window of the models is the USB 3.2 8 us one (U3-X7) |
| 5 | Dynamic Attachment and Removal | gap | - | chapter heading |
| 5.1 | Dynamic Attachment and Removal | gap | - | disconnect and reconnect signalled with LINE-RESET and the DSP_DISCONNECT register (Table 2-5) |
| 5.1.1 | USP Disconnect | gap | - | an M-PHY LINE-RESET sequence with RRAP (Figure 7-8): M-PHY line states |
| 5.1.2 | DSP Disconnect | gap | - | DSP_DISCONNECT write over RRAP and LINE-RESET (Figure 7-9) |
| 5.1.3 | Disconnect Timing Parameters | gap | - | Table 5-1: timings of the LINE-RESET sequences |
| 6 | MPHY.TEST | gap | - | chapter heading: the test state and its register block, entered by a TEST_MODE write over RRAP |
| 6.1 | Overview | gap | - | MPHY.TEST block, registers behind UpperAddr EH (Table 6-1) |
| 6.2 | Entering MPHY.TEST | gap | - | TEST_MODE write over RRAP from Test Equipment |
| 6.3 | Loopback Testing | gap | - | HS loopback of a PAIR under test with at least one SKP every 354 symbols: the M-PHY lane loopback, not the USB loopback of 7.5.11 |
| 6.4 | Receive Burst Testing | gap | - | RX counters of bursts and errors |
| 6.5 | Tx Compliance Mode | gap | - | M-PHY Annex B.1.2 compliance pattern |
| 6.6 | Analog Loopback Mode | M-PHY | - | analog loopback of the M-RX to the M-TX |
| 6.7 | MPHY.TEST Block Registers | gap | - | Table 6-1: the register map of the test block behind RRAP address EH (reserved writes ignored, reads zero as 2.5.2) |
| 7 | State Transition Diagrams | info | - | chapter heading: informative timelines |
| 7.1 | SS.DISABLED TO RX.DETECT | info | - | informative figure |
| 7.2 | RX.DETECT TO POLLING | info | - | informative figure |
| 7.3 | POLLING TO U0 | info | - | informative figure |
| 7.4 | U0 TO U1 | info | - | informative figure |
| 7.5 | U1 TO U0 | info | - | informative figure |
| 7.6 | U0 TO U2/U3 | info | - | informative figure |
| 7.7 | U2/U3 TO U0 | info | - | informative figure |
| 7.8 | USP Disconnect | info | - | informative figure |
| 7.9 | DSP Disconnect | info | - | informative figure |

91 sections: 3 modelled, 18 reused, 35 gap, 19 M-PHY, 16 info.
