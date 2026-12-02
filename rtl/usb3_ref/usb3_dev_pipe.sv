// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A small USB 3.x (Gen 1x1, SuperSpeed) device controller behind a PIPE 7.1 interface (USB mode, 5 GT/s, 8-bit, one symbol per PCLK): the upstream port's MAC
// (receiver detect, LTSSM: Rx.Detect, Polling.LFPS / RxEQ / Active / Configuration / Idle, U0, U1, U2, U3, Recovery; scrambler, framing, CRC-16 / -5 / -32, link
// layer: header sequence numbers, LGOOD / LCRD / LBAD / LRTY, LUP, LGO_Ux handshake, LFPS exit) and a function: the default control pipe (GET_DESCRIPTOR device /
// configuration, SET_ADDRESS, SET_CONFIGURATION, SET_SEL / SET_ISOCH_DELAY accepted, STALL for the rest) and a bulk loopback (endpoint 1 OUT -> 4 KiB, 4 packets ->
// endpoint 1 IN, bMaxBurst 0). Sources: USB 3.2 R1.1 ch. 6.4, 6.9, 7.2, 7.5, 8 and PIPE 7.1 (docs/ref/usb3/README.md). Choices the specifications leave open
// ("defined here"): one header packet outstanding at a time, an Rx queue of four header packets (four credits), one data payload buffer on the OUT side, a response is
// queued the cycle after the request is processed, loopback depth, descriptor contents, LFPS burst lengths (Polling 1 us / 10 us; exit answer 1.2 us from U1, 81 us from
// U2 / U3), PHY sequencing (P0 for every LFPS and for training; U1 = P1, U2 = P2, U3 = P3; the host always initiates low power entry and exit).
// Device-initiated power management (build-time parameters, all off by default): DEV_PM_IDLE (one LGO_U1 / LGO_U2 request after this many idle cycles once the host
// set U1_ENABLE / U2_ENABLE), ECHO_DELAY (loopback echo available this many cycles after its OUT packet), DEV_WAKE (leave U1 / U2 by LFPS when the echo is ready, the
// ERDY then follows in U0), U3_WAKE (remote wakeup from U3 after this many cycles: LFPS wakeup, then a FUNCTION_WAKE device notification).
// Inband reset: a TS2 with the Reset bit in Polling / Recovery.Configuration makes the upstream port go through Hot Reset.Active (TS2 with Reset, at least 16, then de-asserted) and
// Hot Reset.Exit (idle symbols) to U0 with the function reset (address 0, unconfigured, endpoint state cleared); WARM_DET (cycles, 0 = off) detects a Warm Reset (LFPS this long),
// answers it with LFPS until the downstream LFPS ends, resets the port configuration and starts again at Rx.Detect.
// Endpoint 2 IN (bulk with streams, active streams named by vendor request 51h, device IN Stream Protocol State Machine of 8.12.1.4.2) and endpoint 3 IN
// (isochronous, 1024 byte packets, PING / PING_RESPONSE, one or two data packets per service interval) are implemented; the Rust host drives them.
// SuperSpeedPlus (NEG = 1): Polling.LFPS with SCD1, Polling.LFPSPlus with SCD2, Polling.PortMatch / PortConfig with PHY Capability / PHY Ready LBPMs (7.5.4), then the matched rate:
// Gen 2x1 (CAP2 = 1 and a Gen 2 partner) switches the PHY to 10 GT/s (PIPE Rate, TxStartBlock / TxSyncHeader, one byte per PCLK of 825 ps) and uses the 128b/132b symbol layer: the
// 23-bit scrambler, SYNC / TSEQ / TS1 / TS2 / SDS / SKP ordered sets on block boundaries with the DC-balance symbols, idle symbols 5Ah, DPHSTART with the length replica, DPPABORT
// framing (END -> EDB), 4-bit header sequence numbers, Type 1 / Type 2 header buffer credits (LCRD1_x / LCRD2_x). The LTSSM, the link layer and the function are shared with Gen 1.
// Endpoint 4 OUT (isochronous OUT, never answered, report by vendor request C0h 52h) is implemented. Loopback slave (7.5.11: Gen 1 BERT, Gen 2 / Gen 2x2 block retransmission per lane), Compliance Mode CP0..CP8 (CP9..CP16 at 10 GT/s of a
// Gen 2 capable port), lane polarity inversion and Gen 2 block header errors (7.3.12) are implemented. Not implemented: a loopback master, stream OUT, a SuperSpeed (non-SSP) partner in NEG mode, Gen 2 isochronous / streams.
//
// fault[6:0] (each is caught by one rule of the host-side checkers, tools/usb3/run_all.sh; the list below is the first part, the later faults are named at their code):
//  58..63 lane faults of the dual-lane port (U3-W1..W5)    64..66 loopback slave faults (U3-B1, B3, B4)    67 no polarity correction (U3-PIPE-12)
//  68 Recovery after a corrected block header, 69 an uncorrectable header read as data (U3-PIPE-13)    70 / 74 a loopback symbol altered on lane 0 / lane 1 (U3-B6)
//  71 / 72 / 73 Compliance Mode CP9: a wrong scrambled symbol / CP10 skipped / SYNC only once (U3-Q1 / Q2 / Q1)    75 / 77 the LAU 14,000 / 7,000 clocks late (U3-P1)
//  76 a Warm Reset detected late but within the reset (U3-P11 at Gen 2 and in x2 operation)
//   1 the first bulk IN data packet header carries a wrong CRC-16        U3-K1
//   2 one LCRD is sent twice (one credit more than there are buffers)     U3-L5
//   3 a data packet header is sent with a skipped sequence number         U3-L1
//   4 the LFPS answer to a U1 exit lasts 400 ns instead of 1.2 us         U3-P4
//   5 the second TS2 of Polling.Configuration has TS1 identifier symbols   U3-T1
//   6 the device-initiated entry is LGO_U3 (an upstream port never requests U3)       U3-P8   (needs DEV_PM_IDLE)
//   7 the device leaves U1 at once, without the U1 minimum residency time            U3-P9   (needs DEV_PM_IDLE and DEV_WAKE)
//   8 the U3 wakeup LFPS lasts 40 us instead of 81 us                                  U3-P4   (needs U3_WAKE)
//   9 a FUNCTION_WAKE notification although function remote wake is not enabled        U3-X8   (needs U3_WAKE)
//  10 LGO_U1 requested while a header packet is not yet acknowledged                   U3-P2   (needs DEV_PM_IDLE)
//  11 a Hot Reset leaves the device address and a pending ERDY untouched               U3-X9
//  12 the Hot Reset TS2 ordered sets carry the Reset bit only four times               U3-T4
//  13 a Warm Reset is detected 8 times too late (never within the reset)               U3-P11  (needs WARM_DET)
//  14 LGO_U2 requested although only U1_ENABLE was set                                  U3-P12  (needs DEV_PM_IDLE, DEV_PM_UX=1)
//  15 the PING_RESPONSE names endpoint 2 although the PING was for another endpoint     U3-I1   (isochronous program)
//  16 the second isochronous data packet has sequence number 2                         U3-I3
//  17 the last isochronous data packet of a service interval has LPF 0                  U3-I4
//  18 a stream data packet carries Stream ID 0                                          U3-S1   (stream program)
//  50 the device answers an isochronous OUT data packet with an ACK TP                  U3-I7   (isochronous program)
//  51 wTotalLength of the configuration descriptor says 44 although 83 bytes follow        U3-D1
//  52 bNumInterfaces says 2 although one interface follows                                U3-D2
//  53 bNumEndpoints says 4 although five endpoint descriptors follow                      U3-D3
//  54 the companion descriptor of endpoint 1 IN has the wrong type                         U3-D4
//  57 the isochronous IN endpoint declares wMaxPacketSize 64 with bMaxBurst 1              U3-D5
//  19 a stream data packet is sent in Idle instead of the ERDY proposing a stream        U3-S2   (stream program)
//  20 one LCRD letter is skipped                                                          U3-L3
//  22 the Gen 1 form of the Port Capability LMP (speed bit, four buffers) at Gen 2        U3-X1   (NEG, Gen 2)
//  23 the first Gen 2 data packet header carries a wrong length replica                  U3-G6   (Gen 2)
//  24 the first Gen 2 bulk IN payload ends in DPPABORT although its CRC-32 is good        U3-G7   (Gen 2)
//  26 two SKP ordered sets within 128 TSEQ in Polling.RxEQ                                U3-G9   (Gen 2)
// 121 / 122 / 123 / 124 eSS.Disabled (ESS, README 7.49): leaves with no event / 3 us after the event / on a bus reset in eSS.Disabled.Error / does not leave when directed (the R1.0 text)   U3-P16 (R1.0: 124 is right)
// 125 / 126 firmware status (FWS, README 7.50): GET_FW_STATUS answers update state 02H / the FWStatus capability has a reserved bmAttributes bit   U3-X11
// (+OTGFAULT=n of the OTG role swap, README 7.52, is a plusarg of its own: OTG3-1 .. OTG3-5)
// 110 the receiver checks symbols 14 and 15 of a TS ordered set against the identifier: a TS1 with a re-timer's DC-balance pair is not counted   U3-T7   (Gen 2, host: +USB3_TSXODD)
//  78 after answering a host-initiated Ux exit the device sends nothing in Recovery          U3-P13  (host: +USB3_NOUXTIMER +USB3_UXEXIT=us)
//  79 the device keeps scrambling its data although the host's TS2 had Disable Scrambling      U3-G10 (Gen 1 and Gen 2, host: +USB3_NOSCR)
//  80 the device (LAU sender) answers an exit LFPS before its PM_ENTRY_TIMER ran out         U3-P14  (host: +USB3_NOLPMA)
//  27 an extra TxStartBlock in the middle of a data block                                  U3-PIPE-9 (Gen 2)
//  28 TxElecIdle is deasserted before the PhyStatus of the rate change                    U3-PIPE-10
//  30 an SCD1 unit of three logic values                                                  U3-N1   (NEG)
//  31 10 us of idle after an end-of-SCD burst                                                       U3-N2
//  32 SCD2 before any SCD of the partner was received                                     U3-N3
//  33 a logic 0 LBPM burst of 0.3 us                                                      U3-N4
//  34 a reserved bit set in the PHY Capability LBPM                                       U3-N5
//  35 the last PHY Capability announcement is Gen 1 although the first was Gen 2         U3-N6
//  70 / 74 the 3000th data symbol of lane 0 / lane 1 is sent back altered by the loopback slave                    U3-B6   (README 7.16, 7.39)
//  83 / 95 twenty extra SKP symbols (once) in the loopback slave's SKP ordered set on lane 0 / lane 1 (LOOP_SKP)         U3-B7   (README 7.37, 7.40, 7.46)
//  84 / 85 the loopback master's exit burst is 10 us / its 100th BDAT symbol is altered                                  U3-B5 / U3-B2   (LOOP_M, README 7.38, 7.45)
//  87 / 88 / 89 / 96 two-lane Compliance Mode: lane 1 ignores the Ping.LFPS / starts CP0 with the lane 0 seed / CP9 with the lane 0 seed / sends the pattern before the due one   U3-Q2 / Q1 / Q1 / Q2   (README 7.41, 7.46)
//  97 .. 106 faults of the hub: see usb3_hub.sv (97 U3-H1, 98 U3-H2, 99 U3-H3, 100 U3-H5, 101 + 104 U3-H6, 102 U3-H7, 103 / 106 U3-H4); 104 here: the CRC-32 of the first IN payload of a device is wrong   (README 7.47)
// Hub parameters: HUB (upstream port: hub controller on endpoint 0 for NDP downstream ports), DSP (downstream port: its own LTSSM and link layer, Hot Reset initiation, regenerated ITPs, Ux requests of the hub).
// (U3-N7, U3-G8 and U3-PIPE-11 come from the testbench / PHY model: +PCLK_FIXED keeps PCLK at 2000 ps at 10 GT/s, +USB3_PHYFAULT=3 marks one symbol of a data block as a control symbol on the line, +USB3_PHYFAULT=1 a bad RxSyncHeader.)
`timescale 1ps/1ps

module usb3_dev_pipe #(
  parameter integer TSEQ_SETS = 65536,
  parameter integer QUIET     = 6000000,   // Rx.Detect.Quiet in PCLK cycles (12 ms)
  parameter integer U2_TIMEOUT = 0,        // U1 -> U2 inactivity timer in cycles (0 = off)
  parameter integer DEV_PM_IDLE = 0,       // device-initiated U1 / U2 entry after this many idle cycles (0 = off)
  parameter integer DEV_PM_UX = 1,         // 1: LGO_U1, 2: LGO_U2
  parameter integer ECHO_DELAY = 0,        // cycles from a stored OUT packet to its echo being available on IN
  parameter integer DEV_WAKE = 0,          // leave U1 / U2 by LFPS when the echo is ready
  parameter integer U3_WAKE = 0,           // remote wakeup from U3 after this many cycles (0 = off)
  parameter integer WARM_DET = 0,          // Warm Reset detection time in cycles (0 = no detection)
  parameter integer WARM_TX  = 50000000,   // DSP: length of the Warm Reset LFPS a downstream port sends (BH_PORT_RESET, hub upstream reset), cycles (tReset 100 ms at 2 ns, scaled in the runs)
  parameter integer NEG      = 0,          // 1: SuperSpeedPlus port: Polling runs SCD1 / SCD2 / LBPM (7.5.4) and trains at the matched rate; 0: Gen 1x1 only, plain Polling.LFPS
  parameter integer POLL_TO  = 180000000,  // tPollingLFPSTimeout in PCLK cycles (360 ms); Polling.LFPS ends at this time: Compliance Mode (first attempt after power-on) or Rx.Detect
  parameter integer ACT_TO   = 6000000,    // tPollingActiveTimeout / tPollingConfigurationTimeout in PCLK cycles (12 ms); tPollingIdleTimeout is a sixth of it (2 ms)
  parameter integer NOTIFY_BURST = 0,      // after SET_CONFIGURATION send this many Device Notification (BUS_INTERVAL_ADJUSTMENT) header packets back to back: that many header packets are outstanding, bounded by the host's credits
  parameter integer CAP2     = 1,          // with NEG: highest PHY capability is Gen 2x1 (0: Gen 1x1, falls back to Gen 1)
  parameter integer X2       = 0,          // with NEG: the highest PHY capability is dual-lane (Table 7-13 b6): with CAP2 0 Gen 1x2
  parameter integer LOOP_LATE = 0,        // a loopback slave stays in Polling.Idle this many cycles longer before Loopback.Active (the race of README 7.16)
  parameter integer ISO_PKTS = 2,          // data packets per isochronous IN service interval (8.12.6.1: more than two take several ACK TPs; the last packet is 40 bytes, the others 1024)
  parameter integer LOOP_SKP = 0,          // Gen 1x1 loopback slave: clock tolerance compensation, 1 adds a SKP ordered set to every one received, 2 removes it, 3 alternates (6.8.4, 7.5.11.3.1; README 7.32)
  parameter integer NDP      = 1,          // HUB: number of downstream ports of the hub (1..8, README 7.43 / 7.47)
  parameter integer LOOP_M   = 0,          // loopback master (README 7.38): the Loopback bit in the Polling.Configuration TS2, a BERT program at Gen 1x1 (BRST, 500 BDAT, BERC, 400 BDAT, BERC, exit)
  parameter integer BH_ASSOC = 0,          // Gen 2x2: BH0 and BH1 are associated (7.3.13): one invalid header is replaced by the other lane's valid one (no Recovery), two invalid ones are Recovery (README 7.44)
  parameter integer HUB      = 0,          // README 7.43: the upstream port of a hub: hub controller on endpoint 0 (descriptors, class requests), header packets routed to a downstream port are handed to the forwarder
  parameter integer DSP      = 0,          // README 7.43: a downstream port (the link partner is the device behind the hub): no function, every transaction packet received is handed to the forwarder, ITPs
  parameter integer LDM      = 0,          // PTM (README 7.36): the device is the LDM Requester, LDM_MAX TS Requests LDM_GAP cycles apart once configured (8.4.8.3)
  parameter integer LDM_GAP  = 3000,
  parameter integer LDM_MAX  = 3,
  parameter integer LDM_CAL  = 0,          // HUB: the PIPE and port pipeline of the requester in cycles, subtracted from the measured round trip (the timestamp planes of Figure 8-16, README 7.48)
  parameter integer OTG      = 0,          // README 7.52: an RSP capable SS-OTG B-device (OTG and EH supplement 3.0): GET_DESCRIPTOR(OTG), SET_FEATURE(B3_RSP_ENABLE / NTF_HOST_REL), the HOST_ROLE_REQUEST device notifications; +OTGFAULT=n: 1 a reserved bit in the OTG descriptor (OTG3-1), 2 a reserved field in the notification (OTG3-2), 3 INITIATE before RSP is enabled (OTG3-3), 4 CONFIRM without NTF_HOST_REL (OTG3-4), 5 CONFIRM 15 us after it (OTG3-5)
  parameter integer FWS      = 0,          // README 7.50: the FWStatus capability of the BOS descriptor, GET_FW_STATUS and SET_FW_STATUS (ECN USB FW Update, rule U3-X11); faults 125 (update state 02H), 126 (a reserved bit in the capability)
  parameter integer ESS      = 0,          // README 7.49: the port starts in eSS.Disabled (7.5.1) and leaves it on the sideband events SBT<i> / SBC<i> (+SBT0=cycle +SBC0=code, i = 0..7; codes 1 VBUS valid, 2 VBUS invalid, 3 USB 2.0 bus reset, 4 directed, 5 directed into eSS.Disabled)
  parameter integer ESSK     = 0,          // ESS: 0 the exit table of a peripheral's upstream port (7.5.1.2, with tDisabledCount), 1 that of a hub's upstream port (7.5.1.1.2 as the ECN UFP Exit Condition Clarification has it)
  parameter integer FB       = 0           // with NEG: a Polling.Active / Configuration / Idle timeout of a Gen 2x2 port goes to Polling.PortMatch with the next capability of Table 7-15 (Gen 2x1)
) (
  input  logic        pclk,
  // PIPE: MAC to PHY
  output logic        reset_n,
  output logic [3:0]  power_down,
  output logic [7:0]  tx_data,
  output logic        tx_data_k,
  output logic        tx_elec_idle,
  output logic        tx_detect_rx,
  output logic        rx_termination,
  output logic        rx_polarity,
  output logic [3:0]  rate,
  // lane 1 (PIPE Table 10-1 per-lane pins; tied off unless X2 is set)
  output logic [3:0]  power_down1,
  output logic [7:0]  tx_data1,
  output logic        tx_data_k1,
  output logic        tx_elec_idle1,
  output logic        tx_detect_rx1,
  output logic        rx_termination1,
  output logic        rx_polarity1,
  input  logic        phy_status1,
  input  logic        rx_valid1,
  input  logic [7:0]  rx_data1,
  input  logic        rx_data_k1,
  input  logic        rx_elec_idle1,
  input  logic [2:0]  rx_status1,
  output logic        tx_start_block1,
  output logic [3:0]  tx_sync_header1,
  input  logic        rx_start_block1,
  input  logic [3:0]  rx_sync_header1,
  input  logic        rx_data_valid1,
  output logic        tx_start_block,
  output logic [3:0]  tx_sync_header,
  output logic        tx_data_valid,
  output logic        tx_ones_zeros,
  // PIPE: PHY to MAC
  input  logic        phy_status,
  input  logic        rx_valid,
  input  logic [7:0]  rx_data,
  input  logic        rx_data_k,
  input  logic        rx_elec_idle,
  input  logic [2:0]  rx_status,
  input  logic        rx_start_block,
  input  logic [3:0]  rx_sync_header,
  input  logic        rx_data_valid,
  input  logic [6:0]  fault,
  // hub forwarding interface (README 7.43): a header packet (and payload) this port received that belongs to the other port waits at fw_* until fw_done; fi_* hands this port a packet to send
  output logic        fw_req,
  output logic [95:0] fw_hdr,
  output logic [10:0] fw_len,
  output logic        fw_df, fw_dl,
  output logic [2:0]  fw_depth,
  output logic [3:0]  fw_port,           // the downstream port (1..NDP) the held packet is routed to (HUB); 0 for the upstream port (DSP)
  output logic [10:0] fw_avail,          // payload bytes of the held data packet received so far (cut-through: the forwarder copies behind the receiver), CRC-32 included
  output logic        fw_end, fw_err,    // the held packet's payload is complete (or it has none) / was received in error (CRC-32, length, EDB: forwarded as an aborted payload, 10.9.4.2)
  output logic [7:0]  fw_data,           // payload byte fw_addr of the held packet, one clock after fw_addr
  input  logic [10:0] fw_addr,
  input  logic        fw_done,
  input  logic        fi_abort,          // the payload being written ended in error at the source: this port ends it with EDB (10.9.2.4)
  input  logic        fi_valid,
  input  logic [95:0] fi_hdr,
  input  logic [10:0] fi_len,
  input  logic        fi_df, fi_dl,
  input  logic [2:0]  fi_depth,
  input  logic        fi_wr_en,
  input  logic [10:0] fi_wr_addr,
  input  logic [7:0]  fi_wr_data,
  output logic        fi_ready,
  // hub controller (HUB) / downstream port (DSP): link state of the downstream port in, port power / reset out, this port's link state out
  input  logic [7:0]  hub_conn, hub_en, hub_pen,
  input  logic [31:0] hub_pls,           // HUB: PLS of each downstream port (4 bits per port, 10.16.2.6.1)
  input  logic [7:0]  hub_rdone,         // HUB: the Hot Reset of a downstream link is complete
  output logic [7:0]  hub_power, hub_reset,   // HUB: port power / reset request (level) per downstream port
  input  logic        hub_hot,           // DSP: initiate a Hot Reset on this link (pulse)
  input  logic [2:0]  hub_go,            // DSP: link state to put the link into by an LGO (1 U1, 2 U2, 3 U3; 0 U0: leave U1 / U2 / U3), valid with hub_go_v (pulse)
  input  logic        hub_go_v,
  input  logic        hub_wake,          // DSP: a header packet is waiting for this link (it is in U1 / U2): initiate U0 entry; HUB: a packet is waiting for the upstream link
  input  logic        itp_v,             // DSP: an ITP received by the upstream port (pulse) to regenerate on this link
  input  logic [26:0] itp_ts,
  input  logic [13:0] itp_corr,
  input  logic [31:0] itp_rxc,
  output logic        itp_o_v,           // HUB: the upstream port received an ITP (pulse): its fields and the cycle of its last symbol
  output logic [26:0] itp_o_ts,
  output logic [13:0] itp_o_corr,
  output logic [31:0] itp_o_rxc,
  output logic [2:0]  hub_depth_o,       // HUB: the depth set by SET_HUB_DEPTH
  output logic [23:0] hub_go_o,          // HUB: PORT_LINK_STATE request per downstream port (3 bits each) with the pulses in hub_go_vo
  output logic [7:0]  hub_go_vo,
  output logic        rdone_o,           // DSP: the Hot Reset it initiated is complete (the link is back in U0)
  output logic [3:0]  pls_o,             // DSP: PLS of this link
  output logic        conn_o, en_o,      // DSP: the link left Rx.Detect / is enabled (U0, U1, U2, U3, Recovery after U0)
  output logic [4:0]  st_o,
  // hub command / event buses (README 7.48): DSP: commands of the hub (1 U2 Inactivity Timeout LMP with hub_cmd_d, 2 Warm Reset of this link, 3 wake-up (LFPS) of the link, 4 leave U3 (resume), 5 hold / release the link in U3 (hub_cmd_d[0])); HUB: the
  // controller's request of a feature of a downstream port (hub_req_v pulse, hub_req_port 0-based, hub_req_sel the feature selector, hub_req_d its parameter); both: ev_o events
  input  logic [7:0]  hub_full,          // HUB: bit p: the Tx queue of downstream port p + 1 holds three or more packets (README 7.48)
  output logic        fw2_v,             // HUB: a header-only packet moved ahead of packets for a blocked port (10.7.4: a packet for another port is routed at once)
  output logic [95:0] fw2_hdr,
  output logic [3:0]  fw2_port,
  output logic        fw2_df,
  output logic [2:0]  fw2_depth,
  input  logic        hub_hold,          // HUB: stay in Hot Reset.Exit (the upstream link does not go to U0 yet): the hub's downstream ports have not all started their Hot Reset (10.3.1.6)
  input  logic        hub_cmd_v,
  input  logic [3:0]  hub_cmd,
  input  logic [7:0]  hub_cmd_d,
  output logic        hub_req_v,
  output logic [3:0]  hub_req_port,
  output logic [7:0]  hub_req_sel,
  output logic [7:0]  hub_req_d,
  output logic [7:0]  ev_o
);
  // ---- constants ----
  localparam [7:0] K_COM = 8'hBC, K_SKP = 8'h3C, K_SDP = 8'h5C, K_EDB = 8'h7C, K_SHP = 8'hFB, K_END = 8'hFD, K_SLC = 8'hFE, K_EPF = 8'hF7;
  localparam integer S_RST = 0, S_RXD_Q = 1, S_RXD_A = 2, S_POLL_LFPS = 4, S_POLL_EQ = 5, S_POLL_ACT = 6, S_POLL_CFG = 7, S_POLL_IDLE = 8, S_U0 = 9,
                     S_UX = 10, S_REC_ACT = 11, S_REC_CFG = 12, S_REC_IDLE = 13, S_INACT = 14, S_UX_ENTER = 15, S_UX_EXIT = 17,
                     S_HOT_ACT = 18, S_HOT_EXIT = 19, S_WARM = 20, S_PNEG = 21, S_TO = 22, S_COMP = 23, S_LOOP = 24, S_LOOP_X = 25, S_LOOPM = 26, S_DIS = 27;
  localparam integer LOOPM_BLK = 920;   // Gen 1x2 loopback master: test blocks per lane (900 and 20 fillers that wait for the echoes)
  localparam integer U_NONE = 0, U_IDLE = 1, U_TS1 = 2, U_TS2 = 3, U_TSEQ = 4, U_SKP = 5, U_LC = 6, U_HP = 7, U_DPP = 8,
                     U_SYNC = 9, U_SDS = 10, U_PAD = 11, U_DPH = 12;   // Gen 2 units
  // Gen 2 symbol modes (scrambler handling of one symbol): scrambled, bypass, bypass + advance, TS symbol 14 / 15, last SYNC symbol (reseed), SKP seed symbols
  localparam integer M_DATA = 0, M_RAW = 1, M_RAWADV = 2, M_TS14 = 3, M_TS15 = 4, M_SYNCLAST = 5, M_SEED0 = 6, M_SEED1 = 7, M_SEED2 = 8;
  localparam [22:0] G2_SEED = 23'h1DBFBC, G2_SEED1 = 23'h0607BB;
  // the last Compliance Mode pattern (7.5.5.1): a Gen 2 capable port runs CP0..CP16 (CP9..CP16 at 10 GT/s), a Gen 1 port CP0..CP8
  localparam integer COMP_MAX = (NEG != 0 && CAP2 != 0) ? 16 : 8;
  localparam integer HUB_PHY_CYC = 10;
  localparam integer WHUB_UNITS = 50;   // wHubDelay 400 ns in units of 8 ns
  localparam [10:0] LC_GO1 = 11'h201, LC_LPMA = 11'h380;
  localparam [10:0] LC_GOOD0 = 11'h000, LC_LCRD0 = 11'h080, LC_LRTY = 11'h100, LC_LBAD = 11'h180, LC_LAU = 11'h280, LC_LXU = 11'h300, LC_LUP = 11'h400;

  // ---- state (all declared before use) ----
  integer st, cyc, t_st;
  // eSS.Disabled (README 7.49): the sideband script, VBUS, tDisabledCount, the sub-phase (0 entering P3, 1 waiting for PhyStatus, 2 disabled, 3 leaving to P2), pending entry, qualified exit, exit delay
  integer sb_t [0:7];
  integer sb_c [0:7];
  logic   fw_allowed, otg_en, otg_sent;
  integer otg_f, otg_st, otg_pend, otg_t, otg_cfg_t, otg_v;
  integer sb_i, sb_v, dis_cnt, dis_ph, ess_dly, ess_exits, ess_evs;
  logic   ess_vbus, ess_pend, ess_go;
  logic   pd_wait;
  integer det_state;
  integer lf_ph, lf_tx_n, lf_rx_n, lf_rx_len, lf_sent_at_first;
  logic   lf_rx_prev, lfps_now;
  integer ux_kind, ux_exit_len, ux_t;
  integer tseq_n;
  integer u_type, u_idx, u_len;
  logic [15:0] t_lfsr;
  integer skp_y;
  logic [7:0] hp_b [0:15];
  logic [7:0] tx_dpp [0:1023];
  integer     tx_dpp_len;
  logic [31:0] tx_dpp_crc;
  logic [7:0] lc_lo, lc_hi;
  logic [7:0] tx_linkfn;
  logic       tx_ts_bad;
  integer     n_ts2;
  logic [8:0] tsr [0:15];
  integer ts_consec, after_first, idle_consec;
  logic [7:0] ts_last_lf;
  logic       l_ctl, l_ctl1, fault75_done;
  integer     l_blk_n1, lau_at;
  logic [1:0] lau_ux;
  logic       l_lock2b, l_txei1;   // Gen 2x2 loopback slave: lane 1 has its own block lock (7.5.11.2: per lane) and its own electrical idle
  logic       l_lock2;          // Gen 2 loopback slave: a block start was seen (retransmission starts on a block boundary)
  integer     l_blk_n;
  logic       pol0, pol1;   // lane polarity inversion found in Polling.RxEQ (6.4.2.1, 6.13.7: per lane): RxPolarity of lane 0 / lane 1
  // Loopback slave (7.5.11, 6.8.4.1; Gen 1x1, loopback in the 8b domain, defined here as in crates/usb3/src/mac/loopback.rs)
  logic [7:0] l_ec, l_berc_ec, l_out_d;
  logic       l_out_k, l_bert, l_pend_com, l_lock, l_exit_peer;
  logic [1:0] l_berc_i;
  logic [15:0] l_lfsr;
  integer     l_bdat, l_bcnt, l_brst, l_exits;
  logic [8:0] lf_m [0:31];              // the loopback slave's elasticity buffer (LOOP_SKP): {K, symbol}
  integer     lf_n, lf_h, lf_t, sk_n, sk_os, sk_act, lf_pre;
  localparam integer GF_PRE = 8;          // Gen 2x1 loopback slave elasticity buffer (LOOP_SKP): symbols buffered before the transmitter starts
  logic [12:0] gfl_m [0:255];            // per lane (lane * 128 + i): {TxSyncHeader, TxStartBlock, symbol}
  logic [12:0] gf_e;
  integer     gfl_n [0:1], gfl_h [0:1], gfl_t [0:1], gfl_ex [0:1], gfl_act [0:1], gfl_os [0:1];
  logic       gfl_go [0:1], gfl_f [0:1];
  logic [7:0] gf_od;                     // output of gf_lane: the symbol, block flags, whether the lane drives a symbol, electrical idle
  logic       gf_osb, gf_wr, gf_ei;
  logic [3:0] gf_osh;
  // Loopback master (LOOP_M, Gen 1x1 BERT, defined here as the Rust master of crates/usb3/src/mac/loopback.rs): program step, symbols left in it, symbols since the last SKP ordered set,
  // BRST echo seen, BCNT receive state, BCNT count, BERC sent, filler wait, the master's own LFSR
  integer     m_cmd, m_seq, m_cnt, m_y, m_ph, m_skp, m_kc, m_dc, m_bcnt, m_berc, m_wait, m_nb, m_probes;
  logic       c_x2, lfps1_now, lf1_prev;   // Compliance Mode on two lanes (README 7.41): lane 1 sends the pattern too; LFPS on lane 1 (a Ping.LFPS) seen
  integer     lf1_len;
  logic       m_com_sent, m_k1;
  integer     gm_cnt, gm_idx, gm_kind, gm_y;   // Gen 2 loopback master (README 7.45): symbols left in the unit, index in it, its kind (1 pad, 2 data block, 3 SKP ordered set), data blocks since the last SKP ordered set pair
  logic [7:0] m_d1;
  logic       m_sync, m_pc, m_done, m_atomic, lx_master;
  logic [15:0] m_lfsr;
  logic [7:0] m_d;
  logic       m_k;
  logic       ts_last_two, ts_seen_any, first_seen;
  logic [15:0] r_lfsr;
  // ---- dual lane (Gen 1x2, USB 3.2 6.13): lane 1 has its own scrambler (seed 8000h), ordered sets go out on both lanes, packets are striped one symbol per lane, the receiver
  // aligns the lanes on the first COM / SKP and merges them (the lane-to-lane skew of up to 6400 ps = three lane ticks, Table 6-34, sits in two small FIFOs) ----
  logic        x2_on, x2_pwr, rx_aligned, rx_in_os, w2_unit, o_txdet_prev;
  logic [15:0] t_lfsr1, r_lfsr0, r_lfsr1;
  logic [16:0] rf0 [0:15];
  logic [16:0] rf1 [0:15];
  integer      rf0_n, rf1_n, rf0_r, rf1_r, rf0_w, rf1_w, os_cnt, os_len, skp_nth, idle_nth, lf1_n, dsel, di;
  logic [7:0]  x_d1;
  logic        x_k1;
  logic [14:0] dl1 [0:7];   // lane 1 delay line (fault 58 / 62): {TxSyncHeader, TxStartBlock, TxElecIdle, TxDataK, TxData}
  logic [14:0] dl_use;
  // Gen 2x2: lane 1 scrambler / DC balance (seed 0607BBh), receive descrambler and block state, header fault bookkeeping
  logic [22:0] t_scr1, r_scr1;
  integer      tx_dc1, tx_bal1, rg_idx1, hb_n, hdr_left;
  logic        rg_ctl1, x_sb1, fb_pend;
  logic [7:0]  rg_kind1;
  logic [3:0]  x_sh1;
  logic [3:0]  o_pd1;
  logic        o_txei1, o_txdet1;
  integer rp_st, rp_cnt;
  logic [7:0] rp_kind;
  logic [7:0] rxh [0:15];
  logic [7:0] rxl [0:3];
  logic [7:0] rx_dpp [0:1027];
  integer rx_dpp_n;
  logic   ev_hp, ev_lc, ev_dpp, rx_dpp_end_ok;
  // link layer
  logic [3:0] tx_seq, rx_seq, out_seq;
  logic   out_valid, out_has_dpp, out_resent, out_taken, need_tx, dpp_follow, tx_pend;
  logic [31:0] out_dw0, out_dw1, out_dw2;
  integer nb_left, nb_inflight, nb_ack;           // NOTIFY_BURST: packets still to send, header packets sent and not yet acknowledged, the sequence number the next LGOOD must carry
  logic   nb_started;
  logic   ever_poll_ok, comp_ping, o_toz, to_hit, fault44_done;   // the first Polling.LFPS handshake after power-on succeeded; Ping.LFPS received; TxOnesZeros; a polling timer expired
  integer comp_idx, comp_n, comp_sc, comp_per, comp_rc, comp_nxt, to_ph, n_timeouts;                 // Compliance Mode: current pattern CP0..CP8, cycles in it; polling timeout sequencing; timeouts taken
  logic   plain_mode;                              // NEG: the partner is a SuperSpeed port (no SCD seen): ordinary Polling.LFPS bursts, then Polling.RxEQ at Gen 1 (7.5.4.3.2)
  integer plain_tx, neg_rxb, n_fallbacks;          // ordinary bursts sent, LFPS bursts received since Polling.LFPS began, SuperSpeed fallbacks taken (reported once)
  integer fault_poll_done;
  integer fb_lvl, ldm_n, ldm_next;                 // fallback level taken (Table 7-15: 0 Gen 2x2, 1 Gen 2x1, 2 Gen 1x2, 3 Gen 1x1), LDM requests sent, cycle of the next one
  logic [1:0] ldm_seq;
  integer remote_credit, local_free, hp_fail;      // credit class 0 (Gen 1: the only class; Gen 2: Type 1)
  integer remote_credit1, local_free1;             // Gen 2: Type 2 (asynchronous data packets)
  logic [2:0] tx_cred_idx, rx_cred_idx, tx_cred_idx1, rx_cred_idx1;
  integer     ncred;                               // Rx header buffers / credit letters per class: 4 (A..D), 7 (A..G) in Gen 2x2 (7.2.4.1.2, Table 7-5)
  logic   got_adv, got_cred, got_cred1, rx_bad, want_rec, ever_u0;
  integer lcq_n;
  logic [10:0] lcq [0:15];
  integer rx_act_t, last_tx_t, pend_t;
  integer pm_state, pm_ux, pm_t;
  integer traffic_t, lb_ready_t, pend_go_ux;
  logic   tx_scr_off, rx_scr_off, rx_scr_off1;   // Gen 2: data blocks are not scrambled from the end of the SDS when the host's TS2 had Disable Scrambling (TS2 link function bit 3, 7.5.4.10.1); fault 79 keeps scrambling the TX
  logic   stuck_rec;   // fault 78: after answering a host-initiated Ux exit the device sends nothing in Recovery (a stuck partner, U3-P13)
  logic   pend_go, func_wake_en, wake_init, exit_peer_seen, wake_notif_pend, dev_pm_done, u1_en, u2_en;
  logic   fault6_done, fault7_done, fault8_done, fault9_done, fault10_done;
  integer hot_sent, hot_clean_seen, hot_clean_sent;
  logic   warm_armed;
  logic [10:0] lc_info;
  logic [15:0] lcw_w;
  // rx header queue
  logic [31:0] q0 [0:7];
  logic [31:0] q1 [0:7];
  logic [31:0] q2 [0:7];
  logic        q_dp [0:7];
  logic        q_ready [0:7];
  logic        q_bad [0:7];
  logic        q_cls [0:7];
  integer q_rd, q_wr, q_n, p_i;
  // function state
  logic [6:0] dev_addr, new_addr;
  logic       addr_pending, configured;
  integer     ctl_stage, ctl_which, ctl_len;
  logic [4:0] out_expect, in_next, in_inflight_seq;
  logic [7:0] lb [0:4095];
  integer     lb_len [0:3];
  integer     lb_rd, lb_wr, lb_cnt, lb_wptr, lb_rptr;
  logic       in_inflight, out_nrdy, in_nrdy;
  // stream endpoint 2 (device IN Stream Protocol State Machine: 0 Disabled, 1 Idle, 2 Start Stream, 3 Move Data) and isochronous endpoint 3
  integer     sp_state, sp_cs, sp_n, iso_n, iso_cur, iso_left, iso_p, iso_nseq;   // iso_left: packets still to send for the ACK TP being served, iso_p: the next packet number, iso_nseq: Seq of the next ACK TP of the interval
  // isochronous OUT endpoint 4 (Table 8-35): next expected sequence number, discard the rest of the interval, packets accepted, byte sum
  logic [4:0] io_expect;
  logic       io_skip;
  logic [31:0] io_pk, io_sum;
  // multi-packet IN stream of README 7.42 (vendor request 55h: the one Active stream spb_sid = 4 or 5, spb_sid - 1 packets); sp_state 4 is INMvData Burst End
  // hub (README 7.43): forwarder handshake, hub depth, port status of the one downstream port, marks (Deferred, Hub Depth) of the next header packet sent, ITP timer of a downstream port
  logic        fw_wait, fw_done_s, fw_req_r, fw_df_r, fw_dl_r;
  logic [7:0]  hub_power_r;
  logic [95:0] fw_hdr_r;
  logic [10:0] fw_len_r;
  logic [2:0]  fw_depth_r;
  logic [2:0]  hub_depth, tx_depth;
  logic        hub_depth_set, tx_df, hp_resetb;
  logic [7:0]  pc_conn, pc_reset, pc_link, hp_pconn, hp_pen, ps_rst;   // HUB: per downstream port: change bits, previous status, PORT_RESET in progress
  logic [3:0]  fw_port_r;
  integer      hp_port;                                                    // HUB: the port of the GET_PORT_STATUS in progress (0-based)
  logic        q_fwd [0:7];                                                // the queued packet is forwarded by the hub (HUB / DSP)
  logic        q_dend [0:7];                                               // its payload is complete (received)
  logic        hot_init, hot_pend, rdone_r;                                         // DSP: Hot Reset initiated by this port / requested and not yet started
  logic        warm_req, warm_tx, warm_init, ev_hot_r, ev_warm_r;                    // README 7.48: DSP: Warm Reset requested / being sent / initiated by the hub and not yet complete; HUB: Hot / Warm Reset detected (event pulses)
  logic [7:0]  pc_bh, ps_bh;                                                         // HUB: per downstream port: C_BH_PORT_RESET, the reset in progress is a BH_PORT_RESET
  logic [7:0]  sc_byte;
  logic        fw2_vr, fw2_dfr;
  logic [95:0] fw2_hdr_r;
  logic [3:0]  fw2_port_r;
  logic [2:0]  fw2_depth_r;
  logic        wake_hold, wake_ev_sent, ev_wake_r, rwake_req;                       // README 7.48: DSP: the hub holds the wake-up of a link in U3 (its upstream link is in U3), the remote wake seen is reported; HUB: remote wake of the upstream link requested
  logic        act_r, hub_req_vr, u2lmp_pend;                                         // README 7.48: packet activity (not ITPs) of the cycle, controller request pulse, U2 Inactivity Timeout LMP due (DSP)
  logic [3:0]  hub_req_pr;
  logic [7:0]  hub_req_sr, hub_req_dr, u2lmp_val;
  integer      act_cnt;
  integer      q_t [0:7];                                                            // README 7.48: cycle a queued header packet was received
  integer      ldm_cal;
  initial if (!$value$plusargs("LDM_CAL=%d", ldm_cal)) ldm_cal = LDM_CAL;                // +LDM_CAL=n overrides the calibration at run time
  integer      ldm_t1, ldm_u, ldm_dly, ldm_rd;                                       // HUB: cycle of the last LDM TS Request, the Link Delay of the exchange; DSP: the hub's LDM Link Delay in units (command 7)
  logic        ldm_v;                                                                // HUB: the first LDM exchange is done (LDM Valid, 8.4.8.4.1)
  logic [31:0] fi_crc;
  logic        tx_abort_f, fault104_done;
  logic        tx_dl, itp_pend, itp_pulse, wake_go0;
  logic [26:0] itp_p_ts, itp_f_ts;
  logic [13:0] itp_p_corr, itp_f_corr;
  logic [31:0] itp_p_rxc, itp_f_rxc;
  integer      itp_min_c, itp_wc, itp_d, itp_delta, itp_cor;
  logic [2:0]  go_pend;
  logic [23:0] hub_go_r;
  logic [7:0]  hub_go_vr;
  logic        fi_abort_s;
  logic [2:0]  q_hub [0:7];
  integer      itp_next, itp_n, hp_rst_t;
  logic       spb_on, spb_ready;
  integer     spb_sid, spb_prog;
  logic [2:0] sp_ready;
  logic [4:0] sp_seq;
  logic       sp_erdy_due, iso_more, iso_two;
  // bulk OUT stream endpoint 5 (device OUT Stream Protocol State Machine, 8.12.1.4.3: 0 Disabled, 1 Idle, 2 Start Stream, 3 Move Data): Ready streams, expected sequence number,
  // ERDY due, packets accepted in the current grant, report (packets, byte sum), the one injected retry done, deferred headers seen
  integer     so_state, so_cs, so_n;
  logic [2:0] so_ready;
  logic [4:0] so_seq;
  logic       so_erdy_due, so_retry_done;
  logic [3:0] so_run;
  logic [31:0] so_pk, so_sum;
  logic       q_df [0:7];
  integer     k_i;
  integer     in_inflight_len, in_inflight_off;
  logic       fault1_done, fault2_done, fault3_done, fault4_done, fault5_done;
  logic [3:0] o_pd;
  logic       o_txei, o_txdet, o_term, o_rst;
  // ---- SuperSpeedPlus: negotiation, Gen 2 symbol layer ----
  integer      st_prev, ng_prev;
  logic        dbg;
  logic        g2;                       // the PHY runs at 10 GT/s (128b/132b); the MAC uses the Gen 2 symbol layer, 4-bit sequence numbers, two credit classes
  logic [3:0]  o_rate;
  logic        o_sb, o_dv;
  logic [3:0]  o_sh;
  integer      skp_int, smask;
  logic [22:0] t_scr, r_scr;
  integer      blk_pos, u_ch0, u_ch1, tx_dc, tx_bal, ts_since_sync, tseq_since_sync;
  logic        sds_sent, tx_abort;
  logic [15:0] rep_len;
  integer      rg_idx, rg_kind;
  logic        rg_ctl;
  logic [7:0]  tp [0:15];
  logic [7:0]  rxrep [0:3];
  integer      dpp_len, dpp_need;
  logic        dpp_known, rxh_dph;
  integer      lf_rx_start, lf_idle_len, lfps_thr;
  // negotiation (7.5.4): segment queue of the LFPS transmit script, SCD / LBPM receivers, handshake counters
  integer      ng, sg_h, sg_t, sg_cnt, sg_left, sg_tagnow, neg_msgs, hold_t, ph_pend;
  integer      sg_n [0:31];
  logic        sg_on [0:31];
  integer      sg_tag [0:31];
  logic        sg_cur_on, end_scd_due, lbpm_open, cap_g2, cap_x2, hold_on, own_q_on, rate_wait, warm_ph;
  logic [3:0]  sc_win;
  integer      sc_n, sc_since, sc_prev, scd1c, scd2c, scd_tx_units, scd_tx_after_rx, scd2_tx_after_rx;
  integer      lb_n;
  logic [7:0]  lb_acc;
  logic        lb_synced;
  integer      pm_rx_match, pm_tx_after, cfg_rx_run, cfg_tx_after, cfg_extra;
  logic        fault25_done, fault26_done, fault27_done, fault30_done, fault31_done, fault33_done, fault34_done, fault35_done, fault20_done, fault23_done, fault24_done, fault28_done;

  // ---- helper functions ----
  function automatic [15:0] lfsr_adv(input [15:0] l);
    logic [15:0] o;
    begin
      o[0] = l[8];  o[1] = l[9];  o[2] = l[10]; o[3] = l[11] ^ l[8]; o[4] = l[12] ^ l[9] ^ l[8]; o[5] = l[13] ^ l[10] ^ l[9] ^ l[8];
      o[6] = l[14] ^ l[11] ^ l[10] ^ l[9]; o[7] = l[15] ^ l[12] ^ l[11] ^ l[10]; o[8] = l[0] ^ l[13] ^ l[12] ^ l[11];
      o[9] = l[1] ^ l[14] ^ l[13] ^ l[12]; o[10] = l[2] ^ l[15] ^ l[14] ^ l[13]; o[11] = l[3] ^ l[15] ^ l[14]; o[12] = l[4] ^ l[15];
      o[13] = l[5]; o[14] = l[6]; o[15] = l[7];
      lfsr_adv = o;
    end
  endfunction
  function automatic [7:0] lfsr_mask(input [15:0] l);
    integer i;
    logic [7:0] m;
    begin
      for (i = 0; i < 8; i = i + 1) m[i] = l[15 - i];
      lfsr_mask = m;
    end
  endfunction
  function automatic [15:0] crc16_byte(input [15:0] c, input [7:0] d);
    integer i;
    logic fb;
    logic [15:0] r;
    begin
      r = c;
      for (i = 0; i < 8; i = i + 1) begin
        fb = r[15] ^ d[i];
        r = {r[14:0], 1'b0};
        if (fb) r = r ^ 16'h100b;
      end
      crc16_byte = r;
    end
  endfunction
  function automatic [31:0] crc32_byte(input [31:0] c, input [7:0] d);
    integer i;
    logic fb;
    logic [31:0] r;
    begin
      r = c;
      for (i = 0; i < 8; i = i + 1) begin
        fb = r[31] ^ d[i];
        r = {r[30:0], 1'b0};
        if (fb) r = r ^ 32'h04c11db7;
      end
      crc32_byte = r;
    end
  endfunction
  function automatic [15:0] rev16(input [15:0] v);
    integer i;
    logic [15:0] r;
    begin
      for (i = 0; i < 16; i = i + 1) r[i] = v[15 - i];
      rev16 = r;
    end
  endfunction
  function automatic [31:0] rev32(input [31:0] v);
    integer i;
    logic [31:0] r;
    begin
      for (i = 0; i < 32; i = i + 1) r[i] = v[31 - i];
      rev32 = r;
    end
  endfunction
  function automatic [4:0] crc5_field(input [10:0] info);
    integer i;
    logic fb;
    logic [4:0] c, r, f;
    begin
      c = 5'h1f;
      for (i = 0; i < 11; i = i + 1) begin
        fb = c[4] ^ info[i];
        c = {c[3:0], 1'b0};
        if (fb) c = c ^ 5'h05;
      end
      r = ~c;
      for (i = 0; i < 5; i = i + 1) f[i] = r[4 - i];
      crc5_field = f;
    end
  endfunction
  localparam integer CFG_NEP = 6;
  localparam [15:0] CFG_TOTAL = 9 + 9 + 13 * CFG_NEP;
  function automatic [7:0] desc_byte(input integer which, input integer i);
    integer epn, epj;
    logic [3:0] pls4;
    logic [15:0] st16, ch16;
    begin
      desc_byte = 8'h00;
      if (which == 23) begin
        // OTG descriptor (OTG supplement 3.0 Table 5-1): bLength 5, type 9, bmAttributes (D3 RSP capable; fault 1: D4 set), bcdOTG 0300H
        case (i)
          0: desc_byte = 5; 1: desc_byte = 9; 2: desc_byte = (otg_f == 1) ? 8'h18 : 8'h08; 4: desc_byte = 8'h03;
          default: desc_byte = 0;
        endcase
      end else if (which == 20) begin
        // BOS descriptor with the FWStatus capability (9.6.2.8, Table 9-22): 5 + 8 bytes; bmAttributes bit 0 hash supported, bit 1 firmware update disallow supported (fault 126: bit 2 set too)
        case (i)
          0: desc_byte = 5; 1: desc_byte = 8'h0f; 2: desc_byte = 13; 4: desc_byte = 1; 5: desc_byte = 8; 6: desc_byte = 8'h10; 7: desc_byte = 8'h11; 8: desc_byte = 1; 9: desc_byte = (fault == 7'd126) ? 8'h07 : 8'h03;
          default: desc_byte = 0;
        endcase
      end else if (which == 21) begin
        desc_byte = (i == 0) ? ((fault == 7'd125) ? 8'h02 : {7'd0, fw_allowed}) : 8'h00;   // GET_FW_STATUS wValue 0: the update state (00H disallowed, 01H allowed)
      end else if (which == 22) begin
        desc_byte = (i * 7 + 3) & 255;   // GET_FW_STATUS wValue 1: the image hash, 32 bytes (a fixed pattern, as crates/usb3/src/proto.rs)
      end else if (which == 5) begin
        // the hub's device descriptor (class 9, protocol 3, MaxPacketSize0 2^9; crates/usb3/src/hub.rs `hub_device_descriptor`)
        case (i)
          0: desc_byte = 18;  1: desc_byte = 1;  3: desc_byte = 8'h03; 4: desc_byte = 9; 6: desc_byte = 3; 7: desc_byte = 9; 8: desc_byte = 8'h34; 9: desc_byte = 8'h12;
          10: desc_byte = 8'h78; 11: desc_byte = 8'h56; 13: desc_byte = 8'h01; 17: desc_byte = 1;
          default: desc_byte = 0;
        endcase
      end else if (which == 6) begin
        // the SuperSpeed hub descriptor (10.15.2.1) of a hub with one port: 12, 2Ah, 1 port, wHubCharacteristics 0009h, bPwrOn2PwrGood 50, wHubDelay 0
        case (i)
          0: desc_byte = 12; 1: desc_byte = 8'h2a; 2: desc_byte = NDP; 3: desc_byte = 8'h09; 5: desc_byte = 50; 8: desc_byte = 8'h90; 9: desc_byte = 8'h01;   // wHubDelay 400 ns (tHubDelay)
          default: desc_byte = 0;
        endcase
      end else if (which == 7) begin
        // GET_PORT_STATUS: wPortStatus (PORT_CONNECTION b0, PORT_ENABLE b1, PORT_RESET b4, PORT_LINK_STATE b8:5, PORT_POWER b9), wPortChange (C_PORT_CONNECTION b0, C_PORT_RESET b4, C_PORT_LINK_STATE b6)
        pls4 = hub_pls[4 * hp_port +: 4];
        st16 = {6'd0, hub_power_r[hp_port], pls4, ps_rst[hp_port], 2'b00, hub_en[hp_port], hub_conn[hp_port]};
        ch16 = {9'd0, pc_link[hp_port], pc_bh[hp_port], pc_reset[hp_port], 3'b000, pc_conn[hp_port]};
        case (i)
          0: desc_byte = st16[7:0];
          1: desc_byte = st16[15:8];
          2: desc_byte = ch16[7:0];
          3: desc_byte = ch16[15:8];
          default: desc_byte = 0;
        endcase
      end else if (which == 8) begin
        desc_byte = 8'h00;
      end else if (which == 4) begin
        // vendor request C0h 54h: the OUT stream report, packets accepted and byte sum, little endian
        desc_byte = (i < 4) ? so_pk[8 * (i & 3) +: 8] : so_sum[8 * (i & 3) +: 8];
      end else if (which == 3) begin
        // vendor request C0h 52h: the isochronous OUT report, packets accepted and byte sum, little endian
        desc_byte = (i < 4) ? io_pk[8 * (i & 3) +: 8] : io_sum[8 * (i & 3) +: 8];
      end else if (which == 1) begin
        case (i)
          0: desc_byte = 18;  1: desc_byte = 1;  2: desc_byte = 8'h00; 3: desc_byte = 8'h03; 4: desc_byte = 8'hff; 5: desc_byte = 8'hff; 6: desc_byte = 8'hff;
          7: desc_byte = 9;   8: desc_byte = 8'h34; 9: desc_byte = 8'h12; 10: desc_byte = 8'h78; 11: desc_byte = 8'h56; 12: desc_byte = 8'h00; 13: desc_byte = 8'h01;
          17: desc_byte = 1;
          default: desc_byte = 0;
        endcase
      end else begin
        // configuration descriptor set: configuration (9) + interface (9) + CFG_NEP x (endpoint 7 + companion 6); wTotalLength and bNumEndpoints are computed from CFG_NEP (9.6.3, 9.6.5)
        if (i < 9) begin
          case (i)
            0: desc_byte = 9; 1: desc_byte = 2; 2: desc_byte = (fault == 6'd51) ? 8'd44 : CFG_TOTAL[7:0]; 3: desc_byte = CFG_TOTAL[15:8];
            4: desc_byte = (fault == 6'd52) ? 8'd2 : 8'd1; 5: desc_byte = 1; 7: desc_byte = 8'hc0; 8: desc_byte = 8'h32;
            default: desc_byte = 0;
          endcase
        end else if (i < 18) begin
          case (i)
            9: desc_byte = 9; 10: desc_byte = 4; 13: desc_byte = (fault == 6'd53) ? (CFG_NEP - 1) : CFG_NEP; 14: desc_byte = 8'hff;
            default: desc_byte = 0;
          endcase
        end else begin
          // endpoint n at offset 18 + 13 n: 1 OUT bulk, 1 IN bulk, 2 IN bulk with streams (MaxStreams 2), 3 IN isochronous (1024 bytes, bMaxBurst 1, 1064 bytes per interval), 4 OUT isochronous (same)
          epn = (i - 18) / 13; epj = (i - 18) % 13;
          case (epj)
            0: desc_byte = 7; 1: desc_byte = 5;
            2: desc_byte = (epn == 0) ? 8'h01 : (epn == 1) ? 8'h81 : (epn == 2) ? 8'h82 : (epn == 3) ? 8'h83 : (epn == 4) ? 8'h04 : 8'h05;
            3: desc_byte = (epn == 3 || epn == 4) ? 8'd1 : 8'd2;
            4: desc_byte = (fault == 6'd57 && epn == 3) ? 8'd64 : 8'h00;
            5: desc_byte = (fault == 6'd57 && epn == 3) ? 8'h00 : 8'h04;
            6: desc_byte = (epn == 3 || epn == 4) ? 8'd1 : 8'd0;
            7: desc_byte = 6;
            8: desc_byte = (fault == 6'd54 && epn == 1) ? 8'h31 : 8'h30;
            9: desc_byte = (epn == 3 || epn == 4) ? 8'd1 : 8'd0;
            10: desc_byte = (epn == 2 || epn == 5) ? 8'd2 : 8'd0;
            11: desc_byte = (epn == 3 || epn == 4) ? 8'h28 : 8'd0;
            12: desc_byte = (epn == 3 || epn == 4) ? 8'h04 : 8'd0;
            default: desc_byte = 0;
          endcase
        end
      end
    end
  endfunction

  // the symbol {k, scramble, d} of unit `ut` at index `idx`
  function automatic [9:0] unit_sym(input integer ut, input integer idx);
    logic [7:0] d;
    logic k, sc;
    integer j;
    begin
      d = 8'h00; k = 1'b0; sc = 1'b0;
      case (ut)
        U_IDLE: sc = 1'b1;
        U_SKP:  begin d = K_SKP; k = 1'b1; end
        U_TS1, U_TS2: begin
          if (idx < 4) begin d = K_COM; k = 1'b1; end
          else if (idx == 4) d = 8'h00;
          else if (idx == 5) d = tx_linkfn;
          else d = (ut == U_TS1) ? 8'h4a : 8'h45;
          if (ut == U_TS2 && tx_ts_bad && idx == 8) d = 8'h4a;
        end
        U_TSEQ: begin
          if (idx == 0) begin d = K_COM; k = 1'b1; end
          else if (idx < 16) begin
            case (idx)
              1: d = 8'hff; 2: d = 8'h17; 3: d = 8'hc0; 4: d = 8'h14; 5: d = 8'hb2; 6: d = 8'he7; 7: d = 8'h02; 8: d = 8'h82; 9: d = 8'h72;
              10: d = 8'h6e; 11: d = 8'h28; 12: d = 8'ha6; 13: d = 8'hbe; 14: d = 8'h6d; default: d = 8'hbf;
            endcase
          end else d = 8'h4a;
        end
        U_LC: begin
          if (idx < 3) begin d = K_SLC; k = 1'b1; end
          else if (idx == 3) begin d = K_EPF; k = 1'b1; end
          else begin sc = 1'b1; d = (idx == 4 || idx == 6) ? lc_lo : lc_hi; end
        end
        U_HP: begin
          if (idx < 3) begin d = K_SHP; k = 1'b1; end
          else if (idx == 3) begin d = K_EPF; k = 1'b1; end
          else begin sc = 1'b1; d = hp_b[idx - 4]; end
        end
        U_DPP: begin
          if (idx < 3) begin d = K_SDP; k = 1'b1; end
          else if (idx == 3) begin d = K_EPF; k = 1'b1; end
          else if (idx < 4 + tx_dpp_len) begin sc = 1'b1; d = tx_dpp[idx - 4]; end
          else if (idx < 8 + tx_dpp_len) begin sc = 1'b1; j = idx - 4 - tx_dpp_len; d = tx_dpp_crc >> (8 * j); end
          else if (idx < 11 + tx_dpp_len) begin d = (fi_abort_s || tx_abort_f) ? K_EDB : K_END; k = 1'b1; end
          else begin d = K_EPF; k = 1'b1; end
        end
        default: ;
      endcase
      unit_sym = {k, sc, d};
    end
  endfunction

  function automatic integer unit_len(input integer ut);
    begin
      case (ut)
        U_SKP: unit_len = 2;
        U_TS1, U_TS2: unit_len = 16;
        U_TSEQ: unit_len = 32;
        U_LC: unit_len = 8;
        U_HP: unit_len = 20;
        U_DPP: unit_len = 12 + tx_dpp_len;
        default: unit_len = 1;
      endcase
    end
  endfunction


  // ---- Gen 2 (128b/132b) helpers ----
  function automatic [22:0] scr2_step(input [22:0] x);
    begin
      scr2_step = {x[21:0], 1'b0} ^ (x[22] ? 23'h210125 : 23'h0);
    end
  endfunction
  function automatic [22:0] scr2_adv8(input [22:0] x);
    integer i;
    logic [22:0] r;
    begin
      r = x;
      for (i = 0; i < 8; i = i + 1) r = scr2_step(r);
      scr2_adv8 = r;
    end
  endfunction
  function automatic [7:0] scr2_mask(input [22:0] x);
    integer i;
    logic [22:0] r;
    logic [7:0] m;
    begin
      r = x;
      for (i = 0; i < 8; i = i + 1) begin
        m[i] = r[22];
        r = scr2_step(r);
      end
      scr2_mask = m;
    end
  endfunction
  function automatic integer omz(input [7:0] b);
    integer i, n;
    begin
      n = 0;
      for (i = 0; i < 8; i = i + 1) if (b[i]) n = n + 1;
      omz = 2 * n - 8;
    end
  endfunction
  function automatic is_os(input integer ut);
    begin
      is_os = (ut == U_SKP || ut == U_SYNC || ut == U_SDS || ut == U_TS1 || ut == U_TS2 || ut == U_TSEQ);
    end
  endfunction
  // SuperSpeedPlus link layer: Gen 2 and Gen 1x2 (USB 3.2 7.1.1: the Gen 1x2 operation is based on SuperSpeedPlus USB): 4-bit header sequence numbers (7.2.2.1), Type 1 / Type 2
  // credits LCRD1_x / LCRD2_x (7.2.4.1.8), one good link command word is enough (7.3.5), reserved Port Capability fields (Table 8-7), the transfer type field (8.2)
  function automatic splus(input integer dummy);
    begin
      splus = g2 || x2_on;
    end
  endfunction
  // credit class of a header packet (Gen 2: Type 2 = control / bulk data packets, Type 1 = everything else)
  function automatic pkt_cls(input [31:0] d0, input [31:0] d1);
    begin
      pkt_cls = splus(0) && d0[4:0] == 5'b01000 && d1[14:12] != 3'b101 && d1[14:12] != 3'b111;
    end
  endfunction
  // a received header packet in rxh: CRC-16 and CRC-5 good
  // the route string nibble of this hub's depth (10.1.3.1): the downstream port a header packet is routed to (0: the hub controller)
  function automatic [3:0] fwd_nib(input [31:0] d0);
    logic [19:0] nb;
    begin
      nb = d0[24:5] >> (4 * hub_depth);
      fwd_nib = nb[3:0];
    end
  endfunction

  function automatic rxh_good(input integer dummy);
    logic [15:0] c, w;
    integer k;
    begin
      c = 16'hffff;
      for (k = 0; k < 12; k = k + 1) c = crc16_byte(c, rxh[k]);
      w = {rxh[15], rxh[14]};
      rxh_good = ({rxh[13], rxh[12]} == rev16(~c)) && (w[15:11] == crc5_field(w[10:0]));
    end
  endfunction
  // all credit classes in use are fully returned / all buffers free (power management preconditions)
  function automatic cred_full(input integer dummy);
    begin
      cred_full = (local_free == ncred && remote_credit == ncred && got_cred) && (!splus(0) || (local_free1 == ncred && remote_credit1 == ncred && got_cred1));
    end
  endfunction

  function automatic [2:0] cnext(input [2:0] i);
    begin
      cnext = (i + 3'd1 >= ncred) ? 3'd0 : (i + 3'd1);
    end
  endfunction
  // the type-2 series flag of LCRD1_x / LCRD2_x: b2 in x1 operation, b3 in Gen 2x2 (Table 7-5)
  function automatic [10:0] lc_c1(input integer dummy);
    begin
      lc_c1 = (g2 && x2_on) ? 11'h8 : 11'h4;
    end
  endfunction

  // the Gen 2 symbol {ctl, mode, d} of unit `ut` at index `idx`
  function automatic [12:0] unit_sym2(input integer ut, input integer idx);
    logic [7:0] d, id;
    logic ctl;
    integer md, j;
    begin
      d = 8'h5a; ctl = 1'b0; md = M_DATA; id = 8'h00;
      case (ut)
        U_SKP: begin
          ctl = 1'b1; md = M_RAW;
          if (idx < 20) d = 8'hcc;
          else if (idx == 20) d = 8'h33;
          else begin d = 8'h00; md = M_SEED0 + (idx - 21); end
        end
        U_SYNC: begin ctl = 1'b1; md = (idx == 15) ? M_SYNCLAST : M_RAW; d = (idx % 2 == 0) ? 8'h00 : 8'hff; end
        U_SDS: begin ctl = 1'b1; md = M_RAWADV; d = (idx < 4) ? 8'he1 : 8'h55; end
        U_TS1, U_TS2, U_TSEQ: begin
          ctl = 1'b1;
          id = (ut == U_TS1) ? 8'h1e : (ut == U_TS2) ? 8'h2d : 8'h87;
          d = id;
          if (idx == 0) md = M_RAWADV;
          else if (idx == 4) d = 8'h00;
          else if (idx == 5) d = (ut == U_TSEQ) ? 8'h00 : tx_linkfn;
          else if (idx == 14) md = M_TS14;
          else if (idx == 15) md = M_TS15;
          if (ut == U_TS2 && tx_ts_bad && idx == 8) d = 8'h1e;
        end
        U_LC: begin
          if (idx < 3) d = 8'h4b;
          else if (idx == 3) d = 8'h36;
          else d = (idx == 4 || idx == 6) ? lc_lo : lc_hi;
        end
        U_HP: begin
          if (idx < 3) d = 8'h9a;
          else if (idx == 3) d = 8'h36;
          else d = hp_b[idx - 4];
        end
        U_DPH: begin
          if (idx < 3) d = 8'h95;
          else if (idx == 3) d = 8'h36;
          else if (idx < 20) d = hp_b[idx - 4];
          else d = (idx % 2 == 0) ? rep_len[7:0] : rep_len[15:8];
        end
        U_DPP: begin
          if (idx < 3) d = 8'h96;
          else if (idx == 3) d = 8'h36;
          else if (idx < 4 + tx_dpp_len) d = tx_dpp[idx - 4];
          else if (idx < 8 + tx_dpp_len) begin j = idx - 4 - tx_dpp_len; d = tx_dpp_crc >> (8 * j); end
          else if (idx < 11 + tx_dpp_len) d = tx_abort ? 8'h69 : 8'h65;
          else d = 8'h36;
        end
        default: d = 8'h5a;
      endcase
      unit_sym2 = {ctl, md[3:0], d};
    end
  endfunction

  function automatic integer unit_len2(input integer ut);
    begin
      case (ut)
        U_SKP: unit_len2 = 24;
        U_TS1, U_TS2, U_TSEQ, U_SYNC, U_SDS: unit_len2 = 16;
        U_PAD: unit_len2 = (16 - blk_pos) % 16;
        U_LC: unit_len2 = 8;
        U_HP: unit_len2 = 20;
        U_DPH: unit_len2 = 24;
        U_DPP: unit_len2 = 12 + tx_dpp_len;
        default: unit_len2 = 1;
      endcase
    end
  endfunction

  // ---- tasks ----
  task automatic push_lc(input [10:0] info);
    begin
      if (lcq_n < 16) begin
        lcq[lcq_n] = info;
        lcq_n = lcq_n + 1;
      end
    end
  endtask
  task automatic push_lc_front(input [10:0] info);
    integer k;
    begin
      for (k = 15; k > 0; k = k - 1) lcq[k] = lcq[k - 1];
      lcq[0] = info;
      if (lcq_n < 16) lcq_n = lcq_n + 1;
    end
  endtask
  task automatic pop_lc();
    integer k;
    begin
      lc_info = lcq[0];
      for (k = 0; k < 15; k = k + 1) lcq[k] = lcq[k + 1];
      lcq_n = lcq_n - 1;
    end
  endtask

  task automatic build_hp(input [31:0] d0, input [31:0] d1, input [31:0] d2, input [3:0] seq, input dl, input badcrc);
    integer k;
    logic [15:0] c, f, w;
    logic [10:0] info;
    begin
      for (k = 0; k < 4; k = k + 1) begin
        hp_b[k] = d0 >> (8 * k);
        hp_b[4 + k] = d1 >> (8 * k);
        hp_b[8 + k] = d2 >> (8 * k);
      end
      c = 16'hffff;
      for (k = 0; k < 12; k = k + 1) c = crc16_byte(c, hp_b[k]);
      f = rev16(~c);
      if (badcrc) f = f ^ 16'h00ff;
      hp_b[12] = f[7:0];
      hp_b[13] = f[15:8];
      info = {tx_df, dl, tx_depth, 2'b00, seq};   // DF (bit 10), DL (9), Hub Depth (8:6): set for a packet a hub forwards (Table 8-2)
      w = {crc5_field(info), info};
      hp_b[14] = w[7:0];
      hp_b[15] = w[15:8];
    end
  endtask

  // emit one Gen 1 symbol of the current unit (starting `next` when the current one is finished); scrambles it
  task automatic emit1(input integer next);
    logic [9:0] s;
    logic [7:0] o;
    begin
      if (u_idx >= u_len) begin
        u_type = next;
        u_idx = 0;
        u_len = unit_len(next);
      end
      s = unit_sym(u_type, u_idx);
      u_idx = u_idx + 1;
      if ((u_type == U_HP && out_dw0[4:0] != 5'b01100) || u_type == U_DPP) act_r = 1;
      o = s[7:0];
      if (s[9] && s[7:0] == K_COM) t_lfsr = 16'hffff;
      else if (s[9] && s[7:0] == K_SKP) begin end
      else begin
        if (!s[9] && s[8] && !(ts_last_lf[3] && fault != 7'd79)) o = s[7:0] ^ lfsr_mask(t_lfsr);   // Gen 1 Disable Scrambling: the host's TS2 had bit 3 (7.5.4.10.1)
        t_lfsr = lfsr_adv(t_lfsr);
      end
      tx_data <= o;
      tx_data_k <= s[9];
      if (!(s[9] && s[7:0] == K_SKP)) skp_y = skp_y + 1;
    end
  endtask


  // emit one Gen 2 symbol of the current unit (starting `next` when the current one is finished): ordered sets start on a block boundary (idle symbols pad the data block
  // first), a SYNC ordered set precedes the first TS1 / TS2 of a state and every 32nd (every 16384th TSEQ), the 23-bit scrambler and the DC-balance symbols of 6.4.1.2.2
  task automatic emit2(input integer next);
    logic [12:0] sy;
    logic [7:0] d, w;
    logic ctl, sb, tsl, need_sync;
    integer md, nx, first, second;
    begin
      if (u_idx >= u_len) begin
        nx = next;
        need_sync = 1'b0;
        if (nx == U_TS1 || nx == U_TS2) begin
          if (ts_since_sync >= 32) begin need_sync = 1'b1; ts_since_sync = 0; end
          ts_since_sync = ts_since_sync + 1;
        end else if (nx == U_TSEQ) begin
          if (tseq_since_sync >= 16384) begin need_sync = 1'b1; tseq_since_sync = 0; end
          tseq_since_sync = tseq_since_sync + 1;
        end
        first = need_sync ? U_SYNC : nx;
        second = need_sync ? nx : U_NONE;
        if (is_os(first) && blk_pos != 0) begin
          u_ch0 = first; u_ch1 = second;
          u_type = U_PAD;
        end else begin
          u_ch0 = second; u_ch1 = U_NONE;
          u_type = first;
        end
        u_idx = 0;
        u_len = unit_len2(u_type);
      end
      sy = unit_sym2(u_type, u_idx);
      ctl = sy[12]; md = sy[11:8]; d = sy[7:0];
      tsl = (u_type == U_TS1 || u_type == U_TS2 || u_type == U_TSEQ);
      if (u_type == U_SDS && u_idx == 0) tx_dc = 0;
      if (u_type == U_SDS && u_idx == 15) tx_scr_off = ts_last_lf[3] && (fault != 7'd79);
      w = d;
      case (md)
        M_DATA: begin w = (tx_scr_off && !tsl) ? d : d ^ scr2_mask(t_scr); t_scr = scr2_adv8(t_scr); end
        M_RAW: w = d;
        M_RAWADV: begin w = d; t_scr = scr2_adv8(t_scr); end
        M_TS14: begin
          if (tx_bal > 31) begin w = 8'h20; t_scr = scr2_adv8(t_scr); end
          else if (tx_bal < -31) begin w = 8'hdf; t_scr = scr2_adv8(t_scr); end
          else begin w = d ^ scr2_mask(t_scr); t_scr = scr2_adv8(t_scr); end
        end
        M_TS15: begin
          if (tx_bal > 31 || (tx_bal > 15)) begin w = 8'h08; t_scr = scr2_adv8(t_scr); end
          else if (tx_bal < -31 || (tx_bal < -15)) begin w = 8'hf7; t_scr = scr2_adv8(t_scr); end
          else begin w = d ^ scr2_mask(t_scr); t_scr = scr2_adv8(t_scr); end
        end
        M_SYNCLAST: begin w = d; t_scr = G2_SEED; end
        M_SEED0: w = {~t_scr[22], t_scr[22:16]};
        M_SEED1: w = t_scr[15:8];
        M_SEED2: w = t_scr[7:0];
        default: w = d;
      endcase
      if (tsl) begin
        tx_dc = tx_dc + omz(w);
        if (tx_dc > 511) tx_dc = 511;
        if (tx_dc < -511) tx_dc = -511;
        if (u_idx == 11) tx_bal = tx_dc;
      end
      sb = ctl ? (u_idx == 0) : (blk_pos == 0);
      if (fault == 6'd27 && !fault27_done && st == S_U0 && !ctl && blk_pos == 5) begin sb = 1'b1; fault27_done = 1; end
      if (!ctl) blk_pos = (blk_pos + 1) % 16;
      tx_data <= w;
      tx_data_k <= 1'b0;
      tx_start_block <= sb;
      tx_sync_header <= ctl ? 4'b1100 : 4'b0011;
      if (u_type != U_SKP) skp_y = skp_y + 1;
      u_idx = u_idx + 1;
      if (u_idx >= u_len && u_ch0 != U_NONE) begin
        u_type = u_ch0; u_ch0 = u_ch1; u_ch1 = U_NONE;
        u_idx = 0;
        u_len = unit_len2(u_type);
      end
    end
  endtask

  // one lane tick of Gen 1x2: ordered sets (TS1, TS2, TSEQ, SKP) on both lanes at once, every other unit striped (symbol 2n on lane 0, 2n + 1 on lane 1; an odd unit is padded by a
  // scrambled idle symbol), each lane with its own LFSR (6.13.5). Faults: 59 the third SKP ordered set is sent one lane tick later on lane 1 (three ticks, the lanes still carry legal
  // symbol streams), 60 one bit of a lane 1 idle symbol is flipped after scrambling
  task automatic emit1x2(input integer next);
    logic [9:0] s, s1;
    logic [7:0] o, o1;
    logic dup;
    begin
      if (u_idx >= u_len) begin
        u_type = next;
        u_idx = 0;
        u_len = unit_len(next);
        w2_unit = 0;
        if (next == U_SKP && fault == 6'd59) begin
          skp_nth = skp_nth + 1;
          if (skp_nth == 3) begin u_len = 3; w2_unit = 1; end
        end
      end
      dup = (u_type == U_TS1 || u_type == U_TS2 || u_type == U_TSEQ || u_type == U_SKP);
      if (w2_unit) begin
        s  = (u_idx == 2) ? 10'h100 : {1'b1, 1'b0, K_SKP};
        s1 = (u_idx == 0) ? 10'h100 : {1'b1, 1'b0, K_SKP};
        u_idx = u_idx + 1;
      end else begin
        s = unit_sym(u_type, u_idx);
        u_idx = u_idx + 1;
        if (dup) s1 = s;
        else if (u_idx < u_len) begin s1 = unit_sym(u_type, u_idx); u_idx = u_idx + 1; end
        else s1 = 10'h100;
      end
      o = s[7:0];
      if (s[9] && s[7:0] == K_COM) t_lfsr = 16'hffff;
      else if (s[9] && s[7:0] == K_SKP) begin end
      else begin
        if (!s[9] && s[8] && !(ts_last_lf[3] && fault != 7'd79)) o = s[7:0] ^ lfsr_mask(t_lfsr);
        t_lfsr = lfsr_adv(t_lfsr);
      end
      o1 = s1[7:0];
      if (s1[9] && s1[7:0] == K_COM) t_lfsr1 = (fault == 7'd88) ? 16'hffff : 16'h8000;
      else if (s1[9] && s1[7:0] == K_SKP) begin end
      else begin
        if (!s1[9] && s1[8] && !(ts_last_lf[3] && fault != 7'd79)) o1 = s1[7:0] ^ lfsr_mask(t_lfsr1);
        t_lfsr1 = lfsr_adv(t_lfsr1);
      end
      if (u_type == U_IDLE && fault == 6'd60) begin
        idle_nth = idle_nth + 1;
        if (idle_nth == 40) o1 = o1 ^ 8'h20;
      end
      tx_data <= o;
      tx_data_k <= s[9];
      x_d1 = o1;
      x_k1 = s1[9];
      if (!(s[9] && s[7:0] == K_SKP)) skp_y = skp_y + 1;
    end
  endtask

  // one symbol of lane `lane` of a Gen 2 stream: scrambler, SKP LFSR-state symbols and DC balance of that lane (6.13.5: seed 1DBFBCh lane 0, 0607BBh lane 1)
  task automatic g2_proc(input integer lane, input [12:0] sy, input integer idx, input integer ut, output [7:0] w);
    logic [22:0] sc;
    integer dc, bal, md;
    logic [7:0] d;
    begin
      sc = lane ? t_scr1 : t_scr; dc = lane ? tx_dc1 : tx_dc; bal = lane ? tx_bal1 : tx_bal;
      md = sy[11:8]; d = sy[7:0];
      if (ut == U_SDS && idx == 0) dc = 0;
      if (ut == U_SDS && idx == 15) tx_scr_off = ts_last_lf[3] && (fault != 7'd79);
      w = d;
      case (md)
        M_DATA: begin w = (tx_scr_off && ut != U_TS1 && ut != U_TS2 && ut != U_TSEQ) ? d : d ^ scr2_mask(sc); sc = scr2_adv8(sc); end
        M_RAW: w = d;
        M_RAWADV: begin w = d; sc = scr2_adv8(sc); end
        M_TS14: begin
          if (bal > 31) begin w = 8'h20; sc = scr2_adv8(sc); end
          else if (bal < -31) begin w = 8'hdf; sc = scr2_adv8(sc); end
          else begin w = d ^ scr2_mask(sc); sc = scr2_adv8(sc); end
        end
        M_TS15: begin
          if (bal > 15) begin w = 8'h08; sc = scr2_adv8(sc); end
          else if (bal < -15) begin w = 8'hf7; sc = scr2_adv8(sc); end
          else begin w = d ^ scr2_mask(sc); sc = scr2_adv8(sc); end
        end
        M_SYNCLAST: begin w = d; sc = lane ? G2_SEED1 : G2_SEED; end
        M_SEED0: w = {~sc[22], sc[22:16]};
        M_SEED1: w = sc[15:8];
        M_SEED2: w = sc[7:0];
        default: w = d;
      endcase
      if (ut == U_TS1 || ut == U_TS2 || ut == U_TSEQ) begin
        dc = dc + omz(w);
        if (dc > 511) dc = 511;
        if (dc < -511) dc = -511;
        if (idx == 11) bal = dc;
      end
      if (lane) begin t_scr1 = sc; tx_dc1 = dc; tx_bal1 = bal; end
      else begin t_scr = sc; tx_dc = dc; tx_bal = bal; end
    end
  endtask

  // one lane tick of Gen 2x2 (USB 3.2 6.13.4, 6.13.6): ordered sets (control blocks) go out on both lanes at once, every other unit is striped (symbol 2n on lane 0, 2n + 1 on lane 1;
  // an odd unit is padded by an idle symbol), a data block is 16 ticks long on each lane, so idle pairs pad a unit to the block boundary before an ordered set. Faults: 59 the third SKP
  // ordered set carries CDh where lane 0 has the SKP symbol CCh (lane 1 only; the block structure the PHY frames by stays intact), 60 one bit of a lane 1 idle symbol is flipped after scrambling, 63 the block header of one lane 1 data
  // block reads "control" while lane 0 sends "data" (U3-W5)
  task automatic emit2x2(input integer next);
    logic [12:0] sy, sy1;
    logic [7:0] w, w1;
    logic ctl, sb;
    integer nx, first, second;
    logic need_sync;
    begin
      if (u_idx >= u_len) begin
        nx = next;
        need_sync = 1'b0;
        if (nx == U_TS1 || nx == U_TS2) begin
          if (ts_since_sync >= 32) begin need_sync = 1'b1; ts_since_sync = 0; end
          ts_since_sync = ts_since_sync + 1;
        end else if (nx == U_TSEQ) begin
          if (tseq_since_sync >= 16384) begin need_sync = 1'b1; tseq_since_sync = 0; end
          tseq_since_sync = tseq_since_sync + 1;
        end
        first = need_sync ? U_SYNC : nx;
        second = need_sync ? nx : U_NONE;
        if (is_os(first) && blk_pos != 0) begin
          u_ch0 = first; u_ch1 = second;
          u_type = U_PAD;
        end else begin
          u_ch0 = second; u_ch1 = U_NONE;
          u_type = first;
        end
        u_idx = 0;
        u_len = unit_len2(u_type);
        if (u_type == U_SKP && fault == 6'd59) skp_nth = skp_nth + 1;
      end
      sy = unit_sym2(u_type, u_idx);
      ctl = sy[12];
      if (ctl || u_type == U_PAD) sy1 = sy;
      else if (u_idx + 1 < u_len) sy1 = unit_sym2(u_type, u_idx + 1);
      else sy1 = {1'b0, M_DATA[3:0], 8'h5a};
      g2_proc(0, sy, u_idx, u_type, w);
      g2_proc(1, sy1, u_idx, u_type, w1);
      if (fault == 6'd59 && u_type == U_SKP && skp_nth == 3 && u_idx == 2) w1 = 8'hcd;
      if (fault == 6'd60 && u_type == U_IDLE) begin
        idle_nth = idle_nth + 1;
        if (idle_nth == 40) w1 = w1 ^ 8'h20;
      end
      sb = ctl ? (u_idx == 0) : (blk_pos == 0);
      if (!ctl && blk_pos == 0 && st == S_U0) begin
        hb_n = hb_n + 1;
        if (fault == 6'd63 && hb_n == 40) hdr_left = 16;
      end
      x_sh1 = (ctl || hdr_left > 0) ? 4'b1100 : 4'b0011;
      if (!ctl && hdr_left > 0) hdr_left = hdr_left - 1;
      if (!ctl) blk_pos = (blk_pos + 1) % 16;
      tx_data <= w;
      tx_data_k <= 1'b0;
      tx_start_block <= sb;
      tx_sync_header <= ctl ? 4'b1100 : 4'b0011;
      x_d1 = w1;
      x_k1 = 1'b0;
      x_sb1 = sb;
      if (u_type != U_SKP) skp_y = skp_y + 1;
      u_idx = u_idx + ((ctl || u_type == U_PAD) ? 1 : 2);
      if (u_idx >= u_len && u_ch0 != U_NONE) begin
        u_type = u_ch0; u_ch0 = u_ch1; u_ch1 = U_NONE;
        u_idx = 0;
        u_len = unit_len2(u_type);
      end
    end
  endtask

  task automatic emit(input integer next);
    begin
      if (g2 && x2_on) emit2x2(next); else if (g2) emit2(next); else if (x2_on) emit1x2(next); else emit1(next);
    end
  endtask

  task automatic go_state(input integer s);
    begin
      st = s;
      t_st = cyc;
      if (s == S_POLL_EQ) ever_poll_ok = 1;
      u_len = 0; u_idx = 0;
      u_ch0 = U_NONE; u_ch1 = U_NONE; ts_since_sync = 32; tseq_since_sync = 16384; sds_sent = 0;
      ts_consec = 0; first_seen = 0; after_first = 0; idle_consec = 0; ts_seen_any = 0;
    end
  endtask

  task automatic queue_tp(input [3:0] sub, input [3:0] ep, input dir_in, input [4:0] nump, input [4:0] seq, input rty);
    logic [31:0] d1;
    begin
      d1 = 32'h0;
      d1[3:0] = sub;
      if (sub == 4'd1) begin
        d1[6] = rty; d1[7] = dir_in; d1[11:8] = ep; d1[20:16] = nump; d1[25:21] = seq;
      end else begin
        d1[7] = dir_in; d1[11:8] = ep;
        if (sub == 4'd3) d1[20:16] = nump;
      end
      out_dw0 = {dev_addr, 20'h0, 5'b00100};
      out_dw1 = d1; out_dw2 = 32'h0;
      out_has_dpp = 0;
      tx_df = 1'b0; tx_depth = 3'd0; tx_dl = 1'b0;
      tx_pend = 1;
    end
  endtask

  task automatic queue_lmp(input [3:0] sub, input [22:0] w0, input [31:0] dw1);
    begin
      out_dw0 = {w0, sub, 5'b00000};
      out_dw1 = dw1; out_dw2 = 32'h0;
      out_has_dpp = 0;
      tx_df = 1'b0; tx_depth = 3'd0; tx_dl = 1'b0;
      tx_pend = 1;
    end
  endtask

  task automatic queue_dp(input [4:0] seq, input [3:0] ep, input dir_in, input integer len, input eob);
    begin
      out_dw0 = {dev_addr, 20'h0, 5'b01000};
      out_dw1 = 32'h0;
      out_dw1[4:0] = seq; out_dw1[6] = eob; out_dw1[7] = dir_in; out_dw1[11:8] = ep; out_dw1[31:16] = len;
      if (splus(0) && ep == 3) out_dw1[14:12] = 3'b101;
      out_dw2 = 32'h0;
      out_has_dpp = 1;
      tx_dpp_len = len;
      tx_df = 1'b0; tx_depth = 3'd0; tx_dl = 1'b0;
      tx_pend = 1;
    end
  endtask

  task automatic finish_dpp_crc();
    integer k;
    logic [31:0] c;
    begin
      c = 32'hffffffff;
      for (k = 0; k < tx_dpp_len; k = k + 1) c = crc32_byte(c, tx_dpp[k]);
      tx_dpp_crc = rev32(~c);
    end
  endtask

  // README 7.48: the hub controller's Status Change endpoint (endpoint 1 IN, interrupt, 10.13): the Hub and Port Status Change Bitmap (10.13.4) is one byte here (up to seven ports): bit 0 the hub (no hub
  // status change here), bit n port n when any of its change bits (C_PORT_CONNECTION, C_PORT_RESET, C_BH_PORT_RESET, C_PORT_LINK_STATE) is set. Fault 113: the bit of the hub is set instead of the port's.
  function automatic [7:0] sc_map();
    integer q;
    begin
      sc_map = 8'h00;
      for (q = 0; q < NDP && q < 7; q = q + 1) if (pc_conn[q] | pc_reset[q] | pc_link[q] | pc_bh[q]) sc_map[(fault == 7'd113) ? 0 : q + 1] = 1'b1;
    end
  endfunction
  task automatic send_in_dp(input [4:0] seq, input resend);
    integer k, n;
    begin
      if (HUB != 0) begin
        // the Status Change endpoint: the bitmap as it is when the data packet is made (a resend repeats it)
        if (!resend) begin in_inflight_len = 1; in_inflight = 1; in_inflight_seq = seq; sc_byte = sc_map(); end
        tx_dpp[0] = sc_byte;
        queue_dp(seq, 1, 1, 1, 0);
        finish_dpp_crc();
      end else begin
      if (!resend) begin
        n = lb_len[lb_rd];
        in_inflight_len = n;
        in_inflight_off = lb_rptr;
        in_inflight = 1;
        in_inflight_seq = seq;
        lb_rd = (lb_rd + 1) & 3;
        lb_cnt = lb_cnt - 1;
        lb_rptr = (lb_rptr + n) & 4095;
      end
      n = in_inflight_len;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = lb[(in_inflight_off + k) & 4095];
      queue_dp(seq, 1, 1, n, 0);
      finish_dpp_crc();
      // fault 104: the CRC-32 of the first IN data packet payload of a device is wrong (a payload error a hub above it has to forward aborted, U3-H6 with fault 101 of the hub)
      if (fault == 7'd104 && !resend && !fault104_done && DSP == 0 && HUB == 0) begin tx_dpp_crc = tx_dpp_crc ^ 32'h1; fault104_done = 1; end
      end
    end
  endtask

  // stream endpoint: the data of stream `sid` is 16 + 8 x sid bytes, byte i = sid * 31 + i * 7
  task automatic stream_dp(input integer sid);
    integer k, n;
    begin
      n = 16 + 8 * sid;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = sid * 31 + k * 7;
      queue_dp(sp_seq, 2, 1, n, 1);
      out_dw2[15:0] = (fault == 6'd18) ? 16'h0 : sid;
      finish_dpp_crc();
    end
  endtask

  // packet spb_prog of the multi-packet IN stream spb_sid: 1024 bytes but the last (40 + sid), byte i = sid * 17 + p * 5 + i * 3 (crates/usb3/src/proto.rs `sin_data`), EOB on the last
  task automatic stream_dp_b();
    integer k, n;
    logic last;
    begin
      last = (spb_prog + 1 == spb_sid - 1);
      n = last ? 40 + spb_sid : 1024;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = spb_sid * 17 + spb_prog * 5 + k * 3;
      queue_dp(sp_seq, 2, 1, n, last);
      out_dw2[15:0] = spb_sid;
      finish_dpp_crc();
    end
  endtask

  // the Device IN Stream Protocol State Machine of the multi-packet stream (8.12.1.4.2, Figures 8-39, 8-40; README 7.34): an ACK TP of the host. d1: DW1 (Rty b6, NumP b20:16, Seq b25:21), d2: DW2 (PP b27,
  // Stream ID b15:0)
  task automatic stream_ack_b(input [31:0] d1, input [31:0] d2);
    logic [15:0] sid;
    begin
      sid = d2[15:0];
      if (q_df[q_rd]) begin
        // ACK(Deferred): Disabled / Idle / Start Stream -> Deferred Prime Pipe -> Idle (the stream is Ready, no NRDY(Prime)); Burst End -> Idle; not defined in Move Data
        if (sp_state == 4) begin sp_state = 1; sp_erdy_due = 1; end
        else if (sp_state != 3) begin spb_ready = 1; sp_state = 1; sp_erdy_due = 1; end
      end else if (sid == 16'hfffe && d1[20:16] != 0 && !d2[27]) begin
        spb_ready = 1; sp_state = 1; sp_erdy_due = 1;
        queue_tp(4'd2, 2, 1, 0, 0, 0);
        out_dw2[15:0] = 16'hfffe;
      end else if (sp_state == 3 && sid == spb_sid) begin
        // INMvData Host / Device Terminate: the ACK answers the DP just sent; Retry: send it again, else the packet is done
        if (!d1[6]) spb_prog = spb_prog + 1;
        sp_seq = d1[25:21];
        if (d1[20:16] == 0 && !d2[27]) begin spb_ready = 0; sp_state = 1; sp_erdy_due = 1; end   // exits Move Data: Not Ready, Idle
        else if (d1[20:16] == 0) sp_state = 4;                                                       // ACK(NumP 0, PP 1): Burst End
        else stream_dp_b();
      end else if (sp_state == 4 && sid == spb_sid && d1[20:16] != 0 && d2[27]) begin
        sp_state = 3; sp_seq = d1[25:21];
        stream_dp_b();
      end else if (sp_state == 2 && sid == 16'hffff && d1[20:16] == 0 && !d2[27]) begin
        spb_ready = 0; sp_state = 1; sp_erdy_due = 1;
      end else if ((sp_state == 1 || sp_state == 2) && sid == spb_sid && d1[20:16] != 0) begin
        spb_ready = 1; sp_state = 3; sp_seq = d1[25:21];
        stream_dp_b();
      end
    end
  endtask

  // an ACK TP of the host on the stream endpoint (8.12.1.4.2)
  task automatic stream_ack(input [31:0] d1, input [31:0] d2);
    logic [15:0] sid;
    begin
      sid = d2[15:0];
      if (!configured) begin end
      else if (spb_on) stream_ack_b(d1, d2);
      else if (sid == 16'hfffe && d1[20:16] != 0 && !d2[27]) begin
        // Prime Pipe: every Active stream is Ready; NRDY(Prime) -> Idle, then a stream is proposed with an ERDY
        sp_ready = (sp_n == 1) ? 3'b001 : (sp_n == 2) ? 3'b011 : 3'b111;
        sp_state = 1; sp_erdy_due = 1;
        queue_tp(4'd2, 2, 1, 0, 0, 0);
        out_dw2[15:0] = 16'hfffe;
      end else if (sp_state == 3 && sid == sp_cs && d1[20:16] == 0 && !d1[6]) begin
        // the terminating ACK: the stream's Function Data is complete
        sp_ready[sp_cs - 1] = 0; sp_seq = d1[25:21]; sp_state = 1; sp_erdy_due = 1;
      end else if (sp_state == 2 && sid == 16'hffff && d1[20:16] == 0 && !d2[27]) begin
        sp_ready[sp_cs - 1] = 0; sp_state = 1; sp_erdy_due = 1;
      end else if ((sp_state == 1 || sp_state == 2) && sid >= 1 && sid <= sp_n && d1[20:16] != 0) begin
        // accepted proposal / host initiated Move Data
        sp_ready[sid - 1] = 1; sp_state = 3; sp_cs = sid;
        stream_dp(sid);
      end
    end
  endtask

  // ERDY(Stream n, NumP 1) for the first Ready stream (Idle -> Start Stream)
  task automatic stream_propose();
    begin
      sp_erdy_due = 0;
      if (spb_on) begin
        if (spb_ready) begin
          sp_cs = spb_sid; sp_state = 2;
          queue_tp(4'd3, 2, 1, 5'd1, 0, 0);
          out_dw2[15:0] = spb_sid;
        end
      end else if (fault == 6'd19) begin
        // defect: a data packet of Stream 1 although no stream was started (Idle)
        sp_cs = 1;
        stream_dp(1);
      end else if (sp_ready[0] || sp_ready[1] || sp_ready[2]) begin
        sp_cs = sp_ready[0] ? 1 : sp_ready[1] ? 2 : 3;
        sp_state = 2;
        queue_tp(4'd3, 2, 1, 5'd1, 0, 0);
        out_dw2[15:0] = sp_cs;
      end
    end
  endtask

  // one isochronous data packet: packet p of the interval iso_cur (a 1024 byte packet and a 40 byte last packet, or one 1024 byte last packet)
  task automatic iso_make_dp(input integer p);
    integer k, n;
    logic last;
    begin
      last = (p + 1 == ISO_PKTS);
      n = last ? 40 : 1024;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = iso_cur * 13 + k + (p << 7);
      queue_dp((fault == 6'd16 && p == 1) ? 5'd2 : p[4:0], 3, 1, n, (fault == 6'd17 && last) ? 1'b0 : last);
      finish_dpp_crc();
    end
  endtask

  task automatic bulk_out(input [31:0] d1, input bad);
    integer k, n;
    begin
      n = d1[31:16];
      if (bad) queue_tp(4'd1, 1, 0, 1, out_expect, 1);
      else if (d1[4:0] == out_expect) begin
        if (lb_cnt >= 4) begin
          out_nrdy = 1;
          queue_tp(4'd2, 1, 0, 0, 0, 0);
        end else begin
          for (k = 0; k < n; k = k + 1) lb[(lb_wptr + k) & 4095] = rx_dpp[k];
          lb_len[lb_wr] = n;
          lb_wr = (lb_wr + 1) & 3;
          lb_cnt = lb_cnt + 1;
          lb_wptr = (lb_wptr + n) & 4095;
          lb_ready_t = cyc + ECHO_DELAY;
          out_expect = out_expect + 5'd1;
          if (lb_cnt >= 4) out_nrdy = 1;
          queue_tp(4'd1, 1, 0, (lb_cnt >= 4) ? 5'd0 : 5'd1, out_expect, 0);
        end
      end
    end
  endtask

  task automatic bulk_in_req(input [4:0] seq, input [4:0] nump, input rty);
    begin
      if (configured) begin
        if (rty) begin
          if (in_inflight && in_inflight_seq == seq) send_in_dp(seq, 1);
        end else begin
          if (in_inflight && seq == in_inflight_seq + 5'd1) in_inflight = 0;
          if (nump != 0 && seq == in_next && !in_inflight) begin
            if (HUB != 0 ? (sc_map() != 8'h00) : (lb_cnt != 0 && cyc >= lb_ready_t)) begin
              send_in_dp(seq, 0);
              in_next = seq + 5'd1;
            end else begin
              in_nrdy = 1;
              queue_tp(4'd2, 1, 1, 0, 0, 0);
            end
          end
        end
      end
    end
  endtask

  // an isochronous OUT data packet (8.12.6.7, Table 8-35): never answered. An error (CRC, length) discards it; the expected sequence number accepts it; another number discards it
  // and the rest of the service interval. The last packet (LPF) ends the interval. Fault 50: an ACK TP for it (U3-I7).
  task automatic iso_out_dp(input [31:0] d1, input bad);
    integer k, n;
    begin
      n = d1[31:16];
      if (!bad && !io_skip && d1[4:0] == io_expect) begin
        io_pk = io_pk + 32'd1;
        for (k = 0; k < n; k = k + 1) io_sum = io_sum + {24'h0, rx_dpp[k]};
        io_expect = d1[4:0] + 5'd1;
      end else if (!bad && d1[4:0] != io_expect) io_skip = 1;
      if (d1[6]) begin io_expect = 0; io_skip = 0; end
      if (fault == 6'd50) queue_tp(4'd1, 4, 0, 1, d1[4:0] + 5'd1, 0);
    end
  endtask

  // bulk OUT stream endpoint 5, device OUT Stream Protocol State Machine (8.12.1.4.3, Figures 8-41, 8-42): a data packet header of the host (df: deferred, no payload).
  // so_state 0 Disabled, 1 Idle, 2 Start Stream, 3 Move Data. Defined here: two packets per grant (so_run), one payload error reported on the second packet of stream 2
  // (an ACK with Retry although the copy was good, README 7.12). Fault 56: the first burst-end ACK (NumP 0) has the Retry bit set (U3-S5).
  logic so_f56;
  task automatic so_ack(input [15:0] sid, input [4:0] nump, input [4:0] seq, input rty);
    begin
      queue_tp(4'd1, 5, 0, nump, seq, rty);
      out_dw2[15:0] = sid;
    end
  endtask
  task automatic so_out_dp(input [31:0] d1, input [31:0] d2, input bad, input df);
    logic [15:0] sid;
    integer k, n;
    begin
      sid = d2[15:0]; n = d1[31:16];
      if (df) begin
        // DPH(Deferred): Deferred Prime Pipe / exit from Move Data -> Idle; every Active stream is Ready; no handshake
        so_ready = (so_n == 1) ? 3'b001 : (so_n == 2) ? 3'b011 : 3'b111;
        so_state = 1; so_erdy_due = 1;
      end else if (sid == 16'hfffe && so_state != 3) begin
        if (bad || n != 0) so_ack(sid, 5'd1, d1[4:0], 1'b1);
        else begin
          // Prime Pipe: every Active stream is Ready; NRDY(Prime) -> Idle, then a stream is proposed with an ERDY
          so_ready = (so_n == 1) ? 3'b001 : (so_n == 2) ? 3'b011 : 3'b111;
          so_state = 1; so_erdy_due = 1;
          queue_tp(4'd2, 5, 0, 0, 0, 0);
          out_dw2[15:0] = 16'hfffe;
        end
      end else if (sid == 16'hffff) begin
        if (so_state == 2) begin
          if (bad || n != 0) so_ack(sid, 5'd1, d1[4:0], 1'b1);
          else begin
            // Start Stream End: the proposal was rejected, the stream is Not Ready; NRDY(NoStream) -> Idle
            so_ready[so_cs - 1] = 0; so_state = 1; so_erdy_due = 1;
            queue_tp(4'd2, 5, 0, 0, 0, 0);
            out_dw2[15:0] = 16'hffff;
          end
        end
      end else if (sid >= 1 && sid <= so_n) begin
        if (so_state == 1 || so_state == 2) begin
          // accepted proposal, host initiated Move Data, or crossing messages: Move Data with CStream = the stream of the packet
          so_state = 3; so_cs = sid; so_ready[sid - 1] = 1; so_run = 0;
        end
        if (so_state == 3 && sid == so_cs) begin
          if (bad || d1[4:0] != so_seq) so_ack(sid, 5'd1, so_seq, 1'b1);
          else if (!so_retry_done && sid == 16'd2 && so_run == 1) begin
            so_retry_done = 1;
            so_ack(sid, 5'd1, so_seq, 1'b1);
          end else begin
            so_pk = so_pk + 32'd1;
            for (k = 0; k < n; k = k + 1) so_sum = so_sum + {24'h0, rx_dpp[k]};
            so_seq = so_seq + 5'd1;
            so_run = so_run + 4'd1;
            if (!d2[27]) begin
              // OUTMvData Host Terminate: the host sent its last packet; ACK NumP > 0 -> Idle, the stream is Not Ready
              so_ready[so_cs - 1] = 0; so_state = 1; so_erdy_due = 1;
              so_ack(sid, 5'd1, so_seq, 1'b0);
            end else if (so_run >= 4'd2) begin
              // OUTMvData Device: no more buffer space: ACK NumP 0 ends the burst (Idle), the stream stays Ready
              so_state = 1; so_erdy_due = 1;
              so_ack(sid, 5'd0, so_seq, fault == 6'd56 && !so_f56);
              if (fault == 6'd56) so_f56 = 1;
            end else so_ack(sid, 5'd1, so_seq, 1'b0);
          end
        end
      end
    end
  endtask

  // ERDY(Stream n, NumP 1) for the first Ready OUT stream (Idle -> Start Stream); fault 55 sends it in the Disabled state (U3-S4)
  task automatic so_propose();
    begin
      so_erdy_due = 0;
      if (so_ready[0] || so_ready[1] || so_ready[2]) begin
        so_cs = so_ready[0] ? 1 : so_ready[1] ? 2 : 3;
        if (fault != 6'd55 || so_state != 0) so_state = 2;
        queue_tp(4'd3, 5, 0, 5'd1, 0, 0);
        out_dw2[15:0] = so_cs;
      end
    end
  endtask

  // README 7.48 (10.7.4): the head of the receive queue is a packet for a downstream port whose Tx queue is full and the forwarder waits for it; a header-only packet (TP) behind it for another port
  // whose link is in U0 and whose queue has room is routed at once, and its buffer in the receive queue is freed (its credit returns), so that it does not wait behind the blocked packets. Fault 120:
  // the packet waits behind them (U3-H13).
  task automatic hub_ooo();
    integer j, k, ix, hp, pj, e_cl;
    logic found, ok;
    begin
      hp = fwd_nib(q0[q_rd]);
      if (fault != 7'd120 && hp >= 1 && hp <= NDP && hub_full[hp - 1]) begin
        found = 0;
        for (j = 1; j < q_n && !found; j = j + 1) begin
          ix = (q_rd + j) & 7;
          pj = fwd_nib(q0[ix]);
          if (q_fwd[ix] && q_ready[ix] && q0[ix][4:0] == 5'b00100 && pj >= 1 && pj <= NDP && !hub_full[pj - 1] && hub_pls[4 * (pj - 1) +: 4] == 4'd0) begin
            ok = 1;
            for (k = 0; k < j; k = k + 1) if (fwd_nib(q0[(q_rd + k) & 7]) == pj) ok = 0;
            if (ok) begin
              found = 1;
              fw2_vr = 1; fw2_hdr_r = {q2[ix], q1[ix], q0[ix]}; fw2_port_r = pj; fw2_dfr = q_df[ix]; fw2_depth_r = q_hub[ix];
              e_cl = q_cls[ix];
              for (k = j; k < q_n - 1; k = k + 1) begin
                q0[(q_rd + k) & 7] = q0[(q_rd + k + 1) & 7]; q1[(q_rd + k) & 7] = q1[(q_rd + k + 1) & 7]; q2[(q_rd + k) & 7] = q2[(q_rd + k + 1) & 7];
                q_cls[(q_rd + k) & 7] = q_cls[(q_rd + k + 1) & 7]; q_df[(q_rd + k) & 7] = q_df[(q_rd + k + 1) & 7]; q_hub[(q_rd + k) & 7] = q_hub[(q_rd + k + 1) & 7];
                q_dp[(q_rd + k) & 7] = q_dp[(q_rd + k + 1) & 7]; q_bad[(q_rd + k) & 7] = q_bad[(q_rd + k + 1) & 7]; q_ready[(q_rd + k) & 7] = q_ready[(q_rd + k + 1) & 7];
                q_fwd[(q_rd + k) & 7] = q_fwd[(q_rd + k + 1) & 7]; q_dend[(q_rd + k) & 7] = q_dend[(q_rd + k + 1) & 7]; q_t[(q_rd + k) & 7] = q_t[(q_rd + k + 1) & 7];
              end
              q_wr = (q_wr + 7) & 7; q_n = q_n - 1;
              if (e_cl) begin local_free1 = local_free1 + 1; push_lc(LC_LCRD0 | lc_c1(0) | tx_cred_idx1); tx_cred_idx1 = cnext(tx_cred_idx1); end
              else begin local_free = local_free + 1; push_lc(LC_LCRD0 | tx_cred_idx); tx_cred_idx = cnext(tx_cred_idx); end
            end
          end
        end
      end
    end
  endtask

  // handle the head of the receive queue (its payload, if any, is complete)
  task automatic proto_one();
    logic [31:0] d0, d1, d2;
    logic [6:0] a;
    logic [4:0] ty;
    logic [3:0] sub, ep;
    logic [4:0] seq, nump;
    logic       dir, rty, setup, bad, ok;
    integer     k, plen, off;
    logic [15:0] wlen, wval, widx;
    logic [7:0] req;
    logic       cl, fwd, hold;
    logic [19:0] nib;
    begin
      if (dbg && HUB == 0 && DSP == 0) $display("DBG %m proto cyc=%0d dw0=%h dw1=%h q_bad=%0d configured=%0d dev_addr=%0d", cyc, q0[q_rd], q1[q_rd], q_bad[q_rd], configured, dev_addr);
      d0 = q0[q_rd]; d1 = q1[q_rd]; d2 = q2[q_rd]; cl = q_cls[q_rd];
      ty = d0[4:0]; a = d0[31:25];
      sub = d1[3:0]; ep = d1[11:8]; dir = d1[7]; rty = d1[6]; nump = d1[20:16]; seq = d1[25:21];
      setup = d1[15];
      bad = q_bad[q_rd];
      // hub (10.7, 10.9.4.4): a transaction packet routed to another port (HUB: the route string nibble of this hub's depth names a downstream port, 10.1.3.1, once SET_HUB_DEPTH was
      // seen; DSP: every transaction packet the device sends) is handed to the forwarder at its header. The entry stays at the head of the queue (no credit is returned) until the forwarder
      // has copied the whole payload behind the receiver (cut-through, the payload begins at the destination right after its header, 10.9.2.3) and the payload is received.
      fwd = 1'b0; hold = 1'b0;
      if (q_fwd[q_rd]) begin
        fwd = 1'b1;
        if (!fw_wait) begin
          fw_wait = 1; fw_done_s = 0; hold = 1;
          if (dbg) $display("DBG %m fwd cyc=%0d ty=%0d len=%0d", cyc, ty, d1[26:16]);
          fw_hdr_r = {d2, d1, d0}; fw_len_r = (ty == 5'b01000 && !q_df[q_rd]) ? d1[26:16] : 11'd0; fw_df_r = q_df[q_rd]; fw_dl_r = (cyc - q_t[q_rd] > 100); fw_depth_r = q_hub[q_rd];   // a packet that sat in the receive queue for more than 200 ns is forwarded marked delayed (10.9.4.4.1)
          fw_port_r = (DSP != 0) ? 4'd0 : fwd_nib(d0); fw_req_r = 1;
        end else if (!fw_done_s || !q_dend[q_rd]) hold = 1;
        else begin fw_wait = 0; fw_req_r = 0; end
      end
      if (fwd) begin end
      else if (ty == 5'b00000) begin
        if (d0[8:5] == 4'd5) queue_lmp(4'd6, 23'h1, 32'h0);   // Port Configuration -> Port Configuration Response (accepted)
        else if (HUB != 0 && LDM != 0 && d0[8:5] == 4'd7 && d0[11:9] == 3'd1) begin
          // LDM TS Response (Table 8-11): the first exchange only makes LDM Valid (the Link Delay is the nominal LMP Transmission Time - tLMPTransmissionDelay = 0 at Gen 1), every later one measures
          // ((t4 - t1) - Response Delay) / 2 (8.4.8.4.1); in units of 8 ns = 4 cycles; the hub's own pipeline (LDM_CAL) is not part of the link
          ldm_rd = d1[13:0];
          if (!ldm_v) begin ldm_v = 1; ldm_dly = 0; end
          else begin ldm_dly = ((q_t[q_rd] - ldm_t1 - ldm_cal) - ldm_rd * 4) / 2; if (ldm_dly < 0) ldm_dly = 0; ldm_dly = (ldm_dly + 2) / 4; if (ldm_dly > 255) ldm_dly = 255; end
          if (dbg) $display("DBG %m ldm response cyc=%0d t1=%0d t4=%0d rd=%0d units=%0d", cyc, ldm_t1, q_t[q_rd], ldm_rd, ldm_dly);
          hub_req_vr = 1; hub_req_pr = 0; hub_req_sr = 8'hf0; hub_req_dr = ldm_dly;
        end
      end else if (ty == 5'b00100 && a == dev_addr) begin
        if (sub == 4'd1 && ep == 0) begin
          if (nump != 0) begin
            if (ctl_stage == 1) begin
              off = seq * 512;
              if (off > ctl_len) off = ctl_len;
              plen = ctl_len - off;
              if (plen > 512) plen = 512;
              for (k = 0; k < plen; k = k + 1) tx_dpp[k] = desc_byte(ctl_which, off + k);
              queue_dp(seq, 0, 0, plen, 0);
              finish_dpp_crc();
            end else if (ctl_stage == 0) queue_tp(4'd5, 0, 0, 0, 0, 0);
          end
        end else if (sub == 4'd1 && ep == 1 && dir) begin
          bulk_in_req(seq, nump, rty);
        end else if (sub == 4'd1 && ep == 2 && dir) begin
          stream_ack(d1, d2);
        end else if (sub == 4'd1 && ep == 3 && dir) begin
          // isochronous IN: the data packets of one service interval (8.12.6.1)
          if (configured && nump != 0 && seq == iso_nseq && !rty) begin
            // the interval's ACK TPs: Seq Num[i+1] = Seq Num[i] + NumP[i]; this one asks for min(NumP, packets left) packets starting at its Seq
            if (iso_nseq == 0) iso_cur = iso_n;
            iso_p = seq;
            iso_left = (nump < ISO_PKTS - seq) ? nump : ISO_PKTS - seq;
            if (seq + iso_left == ISO_PKTS) begin iso_n = iso_n + 1; iso_nseq = 0; end else iso_nseq = seq + iso_left;
            iso_make_dp(iso_p); iso_p = iso_p + 1; iso_left = iso_left - 1; iso_more = (iso_left > 0);
          end
        end else if (sub == 4'd7) begin
          // PING: PING_RESPONSE copying Direction and Endpoint Number (8.5.7)
          queue_tp(4'd8, (fault == 6'd15) ? 4'd2 : ep, dir, 0, 0, 0);
        end else if (sub == 4'd4 && ep == 0) begin
          if (ctl_stage == 0) queue_tp(4'd5, 0, 0, 0, 0, 0);
          else begin
            ctl_stage = 0;
            queue_tp(4'd1, 0, 0, 0, 5'd1, 0);
            if (addr_pending) begin addr_pending = 0; dev_addr = new_addr; end
          end
        end
      end else if (ty == 5'b01000 && a == dev_addr) begin
        if (setup && ep == 0) begin
          if (bad || d1[4:0] != 0 || d1[31:16] != 16'd8) queue_tp(4'd1, 0, 0, 1, 5'd0, 1);
          else begin
            req = rx_dpp[1]; wval = {rx_dpp[3], rx_dpp[2]}; widx = {rx_dpp[5], rx_dpp[4]}; wlen = {rx_dpp[7], rx_dpp[6]};
            ok = 1;
            ctl_len = 0; ctl_which = 0;
            if (HUB != 0 && rx_dpp[0] == 8'ha0 && req == 8'd6 && wval[15:8] == 8'h2a) begin
              // GET_DESCRIPTOR(SuperSpeed hub, 10.15.2.1): 12 bytes
              ctl_which = 6; ctl_len = 12; if (ctl_len > wlen) ctl_len = wlen;
            end else if (HUB != 0 && rx_dpp[0] == 8'ha3 && req == 8'd0 && widx[7:0] >= 8'd1 && widx[7:0] <= NDP) begin
              hp_port = widx[7:0] - 1;
              // GET_PORT_STATUS (10.16.2.6): wPortStatus, wPortChange
              ctl_which = 7; ctl_len = 4; if (ctl_len > wlen) ctl_len = wlen;
            end else if (HUB != 0 && rx_dpp[0] == 8'ha0 && req == 8'd0) begin
              ctl_which = 8; ctl_len = 4; if (ctl_len > wlen) ctl_len = wlen;   // GET_HUB_STATUS: no local power / over-current change
            end else if (HUB != 0 && rx_dpp[0] == 8'h20 && req == 8'd12) begin
              // SET_HUB_DEPTH (10.16.2.9): a depth above 4 is a request error
              if (wval <= 16'd4) begin hub_depth = wval[2:0]; hub_depth_set = 1; end else ok = 0;
            end else if (HUB != 0 && rx_dpp[0] == 8'h23 && req == 8'd3 && widx[7:0] >= 8'd1 && widx[7:0] <= NDP) begin
              // SET_PORT_FEATURE (10.16.2.10): PORT_POWER (8); PORT_RESET (4): a Hot Reset on the downstream link of a powered, connected port (a functional no-operation otherwise), C_PORT_RESET
              // is set when the link is back in U0 (hub_rdone); the port is in the reset state (PORT_RESET status bit) meanwhile
              hp_port = widx[7:0] - 1;
              if (wval == 16'd8) hub_power_r[hp_port] = 1;
              else if (wval == 16'd5 && widx[15:8] <= 8'd3) begin
                // PORT_LINK_STATE (10.16.2.10): U0 (leave U1 / U2 / U3), U1, U2, U3 (the link goes to U0 first when it is not there): handled by the downstream port
                if (hub_en[hp_port]) begin hub_go_r[3 * hp_port +: 3] = widx[10:8]; hub_go_vr[hp_port] = 1; end
              end else if (wval == 16'd28) begin
                // BH_PORT_RESET (10.16.2.10, 10.3.1.6): a Warm Reset of the downstream link of a powered, connected port; C_BH_PORT_RESET is set when the link is back in U0 (a functional no-operation otherwise).
                // Fault 109: the hub resets the link with a Hot Reset instead of a Warm Reset (U3-H7)
                if (hub_power_r[hp_port] && hub_conn[hp_port] && !ps_rst[hp_port]) begin
                  ps_rst[hp_port] = 1; ps_bh[hp_port] = (fault != 7'd109);
                  hub_req_vr = 1; hub_req_pr = hp_port; hub_req_sr = 8'd28; hub_req_dr = 8'd0;
                end
              end else if (wval == 16'd23 || wval == 16'd24) begin
                // PORT_U1_TIMEOUT (23) / PORT_U2_TIMEOUT (24): the timeout is the most significant byte of wIndex (10.16.2.10); the hub applies it (README 7.48)
                hub_req_vr = 1; hub_req_pr = hp_port; hub_req_sr = wval[7:0]; hub_req_dr = widx[15:8];
              end else if (wval == 16'd4) begin
                // fault 102: the old shortcut, C_PORT_RESET at once and the downstream link not reset (U3-H7)
                if (fault == 7'd102) pc_reset[hp_port] = 1;
                else if (hub_power_r[hp_port] && hub_conn[hp_port] && !ps_rst[hp_port]) ps_rst[hp_port] = 1;
              end else ok = 0;
            end else if (HUB != 0 && rx_dpp[0] == 8'h23 && req == 8'd1 && widx[7:0] >= 8'd1 && widx[7:0] <= NDP) begin
              // CLEAR_PORT_FEATURE: C_PORT_CONNECTION (16), C_PORT_RESET (20), C_PORT_LINK_STATE (25)
              hp_port = widx[7:0] - 1;
              if (wval == 16'd16) pc_conn[hp_port] = 0;
              else if (wval == 16'd20) pc_reset[hp_port] = 0;
              else if (wval == 16'd29) pc_bh[hp_port] = 0;
              else if (wval == 16'd25) pc_link[hp_port] = 0;
              else ok = 0;
            end else if (rx_dpp[0] == 8'h80 && req == 8'd6) begin
              if (wval[15:8] == 8'd1) begin ctl_which = (HUB != 0) ? 5 : 1; ctl_len = 18; end
              else if (wval[15:8] == 8'd2) begin ctl_which = 2; ctl_len = CFG_TOTAL; end
              else if (FWS != 0 && wval[15:8] == 8'd15) begin ctl_which = 20; ctl_len = 13; end   // BOS
              else if (OTG != 0 && wval[15:8] == 8'd9) begin ctl_which = 23; ctl_len = 5; end   // OTG descriptor
              else ok = 0;
              if (ctl_len > wlen) ctl_len = wlen;
            end else if (FWS != 0 && rx_dpp[0] == 8'h80 && req == 8'h1a && widx == 16'd0 && ((wval == 16'd0 && wlen == 16'd1) || (wval == 16'd1 && wlen == 16'd32))) begin
              // GET_FW_STATUS (9.4.15): wValue 0 the update state in one byte, wValue 1 the image hash in 32 bytes
              ctl_which = (wval == 16'd0) ? 21 : 22; ctl_len = wlen;
            end else if (FWS != 0 && rx_dpp[0] == 8'h00 && req == 8'h1b && widx == 16'd0 && wlen == 16'd0 && wval <= 16'd1) begin
              // SET_FW_STATUS (9.4.14): wValue 0 disallows, 1 allows further firmware updates
              fw_allowed = wval[0];
            end else if (rx_dpp[0] == 8'hc0 && req == 8'h52) begin
              // vendor request C0h 52h (defined here): the isochronous OUT report
              ctl_which = 3; ctl_len = 8;
              if (ctl_len > wlen) ctl_len = wlen;
            end else if (rx_dpp[0] == 8'hc0 && req == 8'h54) begin
              // vendor request C0h 54h (defined here): the OUT stream report
              ctl_which = 4; ctl_len = 8;
              if (ctl_len > wlen) ctl_len = wlen;
            end else if (rx_dpp[0] == 8'h40 && req == 8'h53 && wval >= 16'd1 && wval <= 16'd3) begin
              // vendor request 53h (defined here): the Active streams 1..wValue of the OUT stream endpoint 5 (the report restarts; the sequence number continues)
              so_n = wval; so_ready = (fault == 6'd55) ? 3'b001 : 3'b000; so_state = 0; so_erdy_due = (fault == 6'd55); so_pk = 0; so_sum = 0;
            end else if (rx_dpp[0] == 8'h40 && req == 8'h51 && wval >= 16'd1 && wval <= 16'd3) begin
              // vendor request 51h (defined here): the Active streams 1..wValue of endpoint 2
              sp_n = wval; sp_ready = 0; sp_state = 0; sp_erdy_due = 0; spb_on = 0;
            end else if (rx_dpp[0] == 8'h40 && req == 8'h55 && (wval == 16'd4 || wval == 16'd5)) begin
              // vendor request 55h (defined here, README 7.34 / 7.42): the one Active stream is the multi-packet stream wValue
              spb_on = 1; spb_sid = wval; spb_ready = 0; spb_prog = 0; sp_state = 0; sp_erdy_due = 0;
            end else if (rx_dpp[0] == 8'h00 && req == 8'd5) begin
              addr_pending = 1; new_addr = wval[6:0];
            end else if (rx_dpp[0] == 8'h00 && req == 8'd9) begin
              configured = (wval[7:0] != 0); otg_cfg_t = cyc; so_state = 0; so_seq = 0; so_pk = 0; so_sum = 0; so_erdy_due = 0; sp_state = 0; sp_seq = 0; iso_n = 0; sp_erdy_due = 0; iso_more = 0; iso_left = 0; iso_nseq = 0; io_expect = 0; io_skip = 0; io_pk = 0; io_sum = 0;
              out_expect = 0; in_next = 0; in_inflight = 0; lb_cnt = 0; lb_rd = 0; lb_wr = 0; lb_wptr = 0; lb_rptr = 0; out_nrdy = 0; in_nrdy = 0;
            end else if (rx_dpp[0] == 8'h00 && (req == 8'h30 || req == 8'h31)) begin
            end else if (OTG != 0 && rx_dpp[0] == 8'h00 && req == 8'd3 && wval == 16'd52) begin
              // SET_FEATURE(B3_RSP_ENABLE) (OTG3 5.2.2): the A-device enables RSP; INITIATE follows 3000 cycles later
              otg_en = 1; otg_t = cyc;
            end else if (OTG != 0 && rx_dpp[0] == 8'h00 && req == 8'd3 && wval == 16'd51) begin
              // SET_FEATURE(NTF_HOST_REL) (OTG3 5.2.1, 5.4.1 step 2): the A-device releases the host role; CONFIRM follows 2500 cycles later (fault 5: 7500, past TRSP_CNF of the scaled run)
              if (otg_st == 1 && otg_f != 4) begin otg_pend = 2; otg_t = cyc; end
            end else if (rx_dpp[0] == 8'h00 && req == 8'd3 && (wval == 16'd48 || wval == 16'd49)) begin
              // SET_FEATURE(U1_ENABLE / U2_ENABLE): the device may initiate U1 / U2 entry (9.4.9)
              if (wval == 16'd48) u1_en = 1; else u2_en = 1;
            end else if (rx_dpp[0] == 8'h01 && req == 8'd3 && wval == 16'h0) begin
              // SET_FEATURE(FUNCTION_SUSPEND): wIndex bit 9 = function remote wake enable
              func_wake_en = rx_dpp[5][1];
            end else ok = 0;
            if (!ok) begin
              ctl_stage = 0;
              queue_tp(4'd5, 0, 0, 0, 0, 0);
            end else begin
              if (wlen == 0) ctl_stage = 3;
              else if (rx_dpp[0][7]) ctl_stage = 1;
              else ctl_stage = 2;
              queue_tp(4'd1, 0, 0, 1, 5'd1, 0);
            end
          end
        end else if (ep == 0 && ctl_stage == 2) begin
          if (bad) queue_tp(4'd1, 0, 0, 1, d1[4:0], 1);
          else queue_tp(4'd1, 0, 0, 1, d1[4:0] + 5'd1, 0);
        end else if (ep == 1 && !dir && configured) begin
          bulk_out(d1, bad);
        end else if (ep == 4 && !dir && configured) begin
          iso_out_dp(d1, bad);
        end else if (ep == 5 && !dir && configured) begin
          so_out_dp(d1, d2, bad, q_df[q_rd]);
        end
      end
      if (!hold) begin
      q_rd = (q_rd + 1) & 7;
      q_n = q_n - 1;
      if (cl) begin
        local_free1 = local_free1 + 1;
        push_lc(LC_LCRD0 | lc_c1(0) | tx_cred_idx1);
        tx_cred_idx1 = cnext(tx_cred_idx1);
      end else begin
        local_free = local_free + 1;
        if (fault == 6'd20 && !fault20_done && configured) begin
          // defect: an LCRD letter is skipped (the credit index is not in the order A, B, C, D)
          fault20_done = 1;
          tx_cred_idx = cnext(tx_cred_idx);
        end
        push_lc(LC_LCRD0 | tx_cred_idx);
        tx_cred_idx = cnext(tx_cred_idx);
        if (fault == 6'd2 && !fault2_done && configured) begin
          fault2_done = 1;
          push_lc(LC_LCRD0 | tx_cred_idx);
          tx_cred_idx = cnext(tx_cred_idx);
        end
      end
      end
    end
  endtask

  // ---- link layer ----
  task automatic enter_u0(input rec);
    integer k;
    logic [3:0] lg;
    begin
      st = S_U0;
      t_st = cyc;
      u_len = 0; u_idx = 0; u_ch0 = U_NONE; u_ch1 = U_NONE;
      rx_act_t = cyc; last_tx_t = cyc; pend_t = cyc; traffic_t = cyc;
      if (DSP != 0) begin itp_next = cyc + 40000; itp_n = 0; end
      if (DSP != 0 && warm_init && !rec) begin warm_init = 0; rdone_r = 1; end   // the Warm Reset of BH_PORT_RESET is complete: the link is back in U0
      pend_go = 0; wake_init = 0; wake_go0 = 0; nb_inflight = 0;
      ncred = (g2 && x2_on) ? 7 : 4;
      if (!rec) begin
        tx_seq = 0; rx_seq = 0; nb_inflight = 0; out_valid = 0; q_rd = 0; q_wr = 0; q_n = 0; local_free = ncred; local_free1 = ncred; ctl_stage = 0; in_inflight = 0; tx_pend = 0; need_tx = 0;
      end
      remote_credit = 0; remote_credit1 = 0; tx_cred_idx = 0; rx_cred_idx = 0; tx_cred_idx1 = 0; rx_cred_idx1 = 0; got_adv = 0; got_cred = 0; got_cred1 = 0;
      rx_bad = 0; hp_fail = 0; pm_state = 0; want_rec = 0;
      dpp_follow = 0; out_taken = 0;
      lcq_n = 0;
      lg = (rx_seq - 4'd1) & smask[3:0];
      push_lc(LC_GOOD0 | {7'h00, lg});
      for (k = 0; k < local_free; k = k + 1) push_lc(LC_LCRD0 | k);
      tx_cred_idx = (local_free >= ncred) ? 0 : local_free;
      if (splus(0)) begin
        for (k = 0; k < local_free1; k = k + 1) push_lc(LC_LCRD0 | lc_c1(0) | k);
        tx_cred_idx1 = (local_free1 >= ncred) ? 0 : local_free1;
      end
      if (!ever_u0) begin
        // Port Capability: Gen 1x1: speed bit 0 and four header buffers; otherwise both reserved (zero) (Table 8-7); upstream-capable only. Fault 22: the Gen 1 form at Gen 2.
        if (splus(0) && fault != 6'd22) queue_lmp(4'd4, 23'h0, 32'h0002_0000);
        else queue_lmp(4'd4, 23'h1, 32'h0002_0004);
      end
      ever_u0 = 1;
    end
  endtask

  // Loopback.Active, slave: one received symbol (K code, value) is retransmitted unchanged one clock later, except the BERT commands of 6.8.4.1: BRST (COM K28.7) clears EC and
  // sets the LFSR to FFFFh, BDAT (scrambled zero from FFh) is compared with the sequence (a difference counts in EC, held at FFh), BERC (four K28.3) is replaced by BCNT (K28.3
  // K28.3 EC EC, EC not scrambled). The LFSR advances with every symbol but SKP (the K28.7 of a BRST included: it does not, defined here). The slave starts at its first COM.
  // Faults 64: the BERC is looped back as received (U3-B1), 65: the BCNT carries EC + 1 (U3-B3), 66: the 200th BDAT symbol is sent back corrupted and counted (U3-B4).
  // Gen 2 loopback slave elasticity buffer of one lane (README 7.40, 7.46): the lane's received symbols with their block flags go in (once the lane is locked), the transmitter takes them out
  // after GF_PRE symbols. A SKP ordered set (a control block that starts with CCh) is lengthened by four SKP symbols (LOOP_SKP 1), shortened by four (2), or both in turn (3); fault 83 (lane 0)
  // / 95 (lane 1): twenty more, once (40 SKP symbols: more than the 36 of 6.4.3.3, U3-B7).
  task automatic gf_lane(input integer ln, input push, input [7:0] d, input sb, input [3:0] sh);
    integer b;
    logic   flt;
    b = ln * 128;
    flt = (ln == 0 && fault == 7'd83) || (ln == 1 && fault == 7'd95);
    gf_wr = 0; gf_od = 8'h00; gf_osb = 1'b0; gf_osh = 4'b0011;
    if (push) begin gfl_m[b + gfl_t[ln]] = {sh, sb, d}; gfl_t[ln] = (gfl_t[ln] + 1) % 128; gfl_n[ln] = gfl_n[ln] + 1; end
    if (!gfl_go[ln] && gfl_n[ln] >= GF_PRE) gfl_go[ln] = 1;
    gf_ei = !(gfl_go[ln] && (gfl_ex[ln] > 0 || gfl_n[ln] > 0));   // nothing is sent before the buffer is primed and after it ran empty
    if (gfl_go[ln] && gfl_ex[ln] > 0) begin
      gf_wr = 1; gf_od = 8'hCC; gf_osb = 1'b0; gf_osh = 4'b0011; gfl_ex[ln] = gfl_ex[ln] - 1;
    end else if (gfl_go[ln] && gfl_n[ln] > 0) begin
      gf_e = gfl_m[b + gfl_h[ln]];
      gf_wr = 1;
      if (gf_e[8] && gf_e[12:9] == 4'b1100 && gf_e[7:0] == 8'hCC) begin
        gfl_act[ln] = flt ? (gfl_f[ln] ? 0 : 3) : (LOOP_SKP == 1) ? 1 : (LOOP_SKP == 2) ? 2 : ((gfl_os[ln] % 2) == 0) ? 1 : 2;
        if (flt) gfl_f[ln] = 1;
        gfl_os[ln] = gfl_os[ln] + 1;
        if (gfl_act[ln] == 1 || gfl_act[ln] == 3) begin
          // add: the block start moves to the first extra SKP symbol, the original first symbol follows without it
          gf_od = 8'hCC; gf_osb = 1'b1; gf_osh = 4'b1100;
          gfl_m[b + gfl_h[ln]] = {gf_e[12:9], 1'b0, gf_e[7:0]};
          gfl_ex[ln] = (gfl_act[ln] == 3) ? 19 : 3;
        end else if (gfl_act[ln] == 2 && gfl_n[ln] >= 6) begin
          // remove: the first four SKP symbols are dropped, the fifth carries the block start
          gfl_h[ln] = (gfl_h[ln] + 4) % 128; gfl_n[ln] = gfl_n[ln] - 4;
          gf_e = gfl_m[b + gfl_h[ln]];
          gf_od = gf_e[7:0]; gf_osb = 1'b1; gf_osh = 4'b1100;
          gfl_h[ln] = (gfl_h[ln] + 1) % 128; gfl_n[ln] = gfl_n[ln] - 1;
        end else begin
          gf_od = gf_e[7:0]; gf_osb = gf_e[8]; gf_osh = gf_e[12:9];
          gfl_h[ln] = (gfl_h[ln] + 1) % 128; gfl_n[ln] = gfl_n[ln] - 1;
        end
      end else begin
        gf_od = gf_e[7:0]; gf_osb = gf_e[8]; gf_osh = gf_e[12:9];
        gfl_h[ln] = (gfl_h[ln] + 1) % 128; gfl_n[ln] = gfl_n[ln] - 1;
      end
    end
  endtask

  task automatic loop_sym(input k, input [7:0] d);
    logic [7:0] want;
    begin
      l_out_d = d; l_out_k = k;
      if (k && d == K_COM) begin
        l_lfsr = 16'hffff; l_pend_com = 1; l_lock = 1;
      end else if (!l_lock) begin
        l_out_d = 8'h00; l_out_k = 1'b0;
      end else if (k && d == 8'hFC && l_pend_com) begin
        l_pend_com = 0; l_bert = 1; l_ec = 0; l_berc_i = 0; l_brst = l_brst + 1;
      end else if (k && d == K_SKP) begin
      end else if (k && d == 8'h7C && l_bert) begin
        l_pend_com = 0; l_lfsr = lfsr_adv(l_lfsr);
        if (l_berc_i == 0) l_berc_ec = l_ec;
        if (fault != 7'd64) begin
          if (l_berc_i < 2) begin l_out_d = 8'h7C; l_out_k = 1'b1; end
          else begin l_out_d = (fault == 7'd65) ? l_berc_ec + 8'd1 : l_berc_ec; l_out_k = 1'b0; end
        end
        l_berc_i = l_berc_i + 2'd1;
        if (l_berc_i == 0) l_bcnt = l_bcnt + 1;
      end else if (k && d == 8'h9C && l_bert) begin
        // an invalid code group the PHY replaced by K28.4 (the 8b domain of E.3.12.1 / 7.5.11.3.1, ECN Gen 1 Pass-through Loopback): a BDAT symbol that cannot be right, counted as an error and sent on as K28.4
        l_pend_com = 0; l_lfsr = lfsr_adv(l_lfsr); l_bdat = l_bdat + 1;
        if (l_ec != 8'hff) l_ec = l_ec + 8'd1;
      end else if (!k && l_bert) begin
        l_pend_com = 0;
        want = lfsr_mask(l_lfsr); l_lfsr = lfsr_adv(l_lfsr);
        l_bdat = l_bdat + 1;
        if (d != want && l_ec != 8'hff) l_ec = l_ec + 8'd1;
        if (fault == 7'd66 && l_bdat == 200) begin
          if (l_ec != 8'hff) l_ec = l_ec + 8'd1;
          l_out_d = d ^ 8'h01;
        end
      end else begin
        l_pend_com = 0; l_lfsr = lfsr_adv(l_lfsr);
      end
    end
  endtask

  task automatic on_hp();
    logic [15:0] c, w;
    integer k;
    logic crc16_ok, crc5_ok, cls;
    logic [3:0] seq;
    begin
      c = 16'hffff;
      for (k = 0; k < 12; k = k + 1) c = crc16_byte(c, rxh[k]);
      crc16_ok = ({rxh[13], rxh[12]} == rev16(~c));
      w = {rxh[15], rxh[14]};
      crc5_ok = (w[15:11] == crc5_field(w[10:0]));
      seq = splus(0) ? w[3:0] : {1'b0, w[2:0]};
      cls = pkt_cls({rxh[3], rxh[2], rxh[1], rxh[0]}, {rxh[7], rxh[6], rxh[5], rxh[4]});
      rx_act_t = cyc;
      traffic_t = cyc;
      if (!crc16_ok || !crc5_ok) begin
        if (!rx_bad) begin
          hp_fail = hp_fail + 1;
          if (hp_fail >= 3) want_rec = 1;
          else begin push_lc(LC_LBAD); rx_bad = 1; end
        end
      end else if (!rx_bad) begin
        if (seq != rx_seq || (cls ? local_free1 : local_free) == 0 || q_n >= 8) want_rec = 1;
        else begin
          hp_fail = 0;
          push_lc(LC_GOOD0 | {7'h00, rx_seq});
          rx_seq = (rx_seq + 4'd1) & smask[3:0];
          if (cls) local_free1 = local_free1 - 1; else local_free = local_free - 1;
          if (rxh[0][4:0] != 5'b01100) act_r = 1;
          q_t[q_wr] = cyc;
          q0[q_wr] = {rxh[3], rxh[2], rxh[1], rxh[0]};
          q1[q_wr] = {rxh[7], rxh[6], rxh[5], rxh[4]};
          q2[q_wr] = {rxh[11], rxh[10], rxh[9], rxh[8]};
          // a data packet header with the Deferred bit (LCW bit 10) has no payload (8.12.1.4.3)
          q_df[q_wr] = w[10];
          q_hub[q_wr] = w[8:6];   // the Deferred bit of the link control word (a hub marked the packet): data packet headers (no payload) and ACK TPs (ACK(Deferred))
          q_dp[q_wr] = (rxh[0][4:0] == 5'b01000) && !w[10];
          // a packet the hub forwards (HUB: a transaction packet whose route string nibble of this hub's depth is not zero, once SET_HUB_DEPTH was seen; DSP: every transaction packet) is
          // processed at its header: the payload follows into the held rx buffer while the forwarder copies it behind the receiver (10.7: header packets store and forward, payload repeater)
          q_fwd[q_wr] = ((HUB != 0 && hub_depth_set && (rxh[0][4:0] == 5'b00100 || rxh[0][4:0] == 5'b01000) && fwd_nib({rxh[3], rxh[2], rxh[1], rxh[0]}) != 4'h0)
                         || (DSP != 0 && (rxh[0][4:0] == 5'b00100 || rxh[0][4:0] == 5'b01000)));
          q_dend[q_wr] = !q_dp[q_wr];
          if (q_fwd[q_wr] && q_dp[q_wr]) rx_dpp_n = 0;   // the payload of this packet is counted from here (the forwarder reads it behind the receiver)
          q_ready[q_wr] = q_fwd[q_wr] || !((rxh[0][4:0] == 5'b01000) && !w[10]);
          if (HUB != 0 && rxh[0][4:0] == 5'b01100) begin
            // an ITP at the hub's upstream port: regenerated for every downstream port in U0 (10.9.4.4.1, 8.4.8.7)
            itp_pulse = 1; itp_f_ts = {rxh[3], rxh[2], rxh[1], rxh[0]} >> 5; itp_f_corr = ({rxh[7], rxh[6], rxh[5], rxh[4]} >> 7) & 32'h3fff; itp_f_rxc = cyc;
          end
          q_bad[q_wr] = 0;
          q_cls[q_wr] = cls;
          q_wr = (q_wr + 1) & 7;
          q_n = q_n + 1;
        end
      end
    end
  endtask

  task automatic on_dpp_event();
    integer k, n;
    logic [31:0] c;
    begin
      p_i = (q_wr + 7) & 7;
      if (q_n > 0 && q_dp[p_i] && (!q_ready[p_i] || q_fwd[p_i])) begin
        q_ready[p_i] = 1; q_dend[p_i] = 1;
        n = rx_dpp_n - 4;
        q_bad[p_i] = !rx_dpp_end_ok || (rx_dpp_n < 4) || (n != q1[p_i][31:16]);
        if (dbg) $display("DBG %m dpp end cyc=%0d n=%0d len=%0d end_ok=%0d", cyc, rx_dpp_n, q1[p_i][31:16], rx_dpp_end_ok);
        if (!q_bad[p_i]) begin
          c = 32'hffffffff;
          for (k = 0; k < n; k = k + 1) c = crc32_byte(c, rx_dpp[k]);
          if ({rx_dpp[n + 3], rx_dpp[n + 2], rx_dpp[n + 1], rx_dpp[n]} != rev32(~c)) q_bad[p_i] = 1;
        end
      end
    end
  endtask

  // the function returns to the default state (Hot Reset, Warm Reset); fault 11 forgets the address and a pending ERDY
  task automatic reset_function();
    begin
      if (fault != 6'd11) begin
        dev_addr = 0; new_addr = 0; addr_pending = 0; in_nrdy = 0;
        lb_cnt = 0; lb_rd = 0; lb_wr = 0; lb_wptr = 0; lb_rptr = 0;
      end
      if (HUB != 0) begin hub_depth_set = 0; hub_depth = 0; end   // a reset returns the hub to its default state: the depth has to be set again (10.11; the port power stays: a hub without power switching, defined here)
      configured = 0; ctl_stage = 0; out_expect = 0; in_next = 0; in_inflight = 0; out_nrdy = 0;
      func_wake_en = 0; wake_notif_pend = 0; u1_en = 0; u2_en = 0; so_state = 0; so_seq = 0; so_pk = 0; so_sum = 0; so_erdy_due = 0; sp_state = 0; sp_seq = 0; iso_n = 0; sp_erdy_due = 0; iso_more = 0; iso_left = 0; iso_nseq = 0; io_expect = 0; io_skip = 0; io_pk = 0; io_sum = 0;
    end
  endtask

  // answer an LGO_U1 / LGO_U2 / LGO_U3 of the host: LAU when every packet is acknowledged and nothing is pending, else LXU (7.2.4.2.2, 7.2.4.2.4)
  task automatic answer_go(input [1:0] ux);
    begin
      if (ux == 2'd3 || (q_n == 0 && !out_valid && !tx_pend && cred_full(0) && got_adv && lcq_n == 0)) begin
        if ((fault == 7'd75 || fault == 7'd77) && !fault75_done && ux != 2'd3) begin
          // fault 75: the LAU comes 14,000 clocks late (11.5 us at 10 GT/s, 28 us at 5 GT/s: past PM_LC_TIMER, 4 us, 8 us in x2 operation, Table 7-8): U3-P1. Fault 77: 7,000 clocks late
          // (5.8 us at 10 GT/s: past the 4 us of Gen 2x1, inside the 8 us of Gen 2x2: U3-P1 at x1, no violation at x2)
          fault75_done = 1; lau_at = cyc + ((fault == 7'd77) ? 7000 : 14000); lau_ux = ux;
        end else begin
          push_lc(LC_LAU);
          pm_state = 1; pm_t = cyc; pm_ux = ux;
        end
      end else push_lc(LC_LXU);
    end
  endtask

  task automatic on_lc();
    logic [15:0] w, w1;
    logic [10:0] info;
    logic [3:0] n;
    logic valid, rcls;
    integer cls, ty;
    begin
      w = {rxl[1], rxl[0]};
      w1 = {rxl[3], rxl[2]};
      if (splus(0)) begin
        // SuperSpeedPlus: one good word is enough (7.3.5)
        if (!(w[15:11] == crc5_field(w[10:0]) && w[6:4] == 3'b000)) w = w1;
        valid = (w[15:11] == crc5_field(w[10:0]) && w[6:4] == 3'b000);
      end else valid = (w1 == w && w[15:11] == crc5_field(w[10:0]) && w[6:4] == 3'b000);
      if (valid) begin
        info = w[10:0];
        cls = info[10:9]; ty = info[8:7];
        rx_act_t = cyc;
        if (dbg) $display("DBG cyc=%0d lc %03x pm_state=%0d", cyc, info, pm_state);
        if (cls == 0 && ty == 0) begin
          n = splus(0) ? info[3:0] : {1'b0, info[2:0]};
          if (!got_adv) begin
            got_adv = 1;
            if (out_valid) begin
              if (n == out_seq) out_valid = 0;
              else begin need_tx = 1; out_resent = 1; end
            end
            pend_t = cyc;
          end else if (nb_inflight > 0 && n == nb_ack[3:0]) begin
            nb_ack = (nb_ack + 1) & smask;
            nb_inflight = nb_inflight - 1;
          end else if (out_valid && n == out_seq) begin
            out_valid = 0;
          end else want_rec = 1;
        end else if (cls == 0 && ty == 1) begin
          rcls = splus(0) && ((g2 && x2_on) ? info[3] : info[2]);
          if (!got_adv) want_rec = 1;
          else if (((g2 && x2_on) ? info[2:0] : {1'b0, info[1:0]}) != (rcls ? rx_cred_idx1 : rx_cred_idx)) want_rec = 1;
          else if (rcls) begin
            rx_cred_idx1 = cnext(rx_cred_idx1);
            got_cred1 = 1;
            if (remote_credit1 < ncred) remote_credit1 = remote_credit1 + 1;
          end else begin
            rx_cred_idx = cnext(rx_cred_idx);
            got_cred = 1;
            if (remote_credit < ncred) remote_credit = remote_credit + 1;
          end
        end else if (cls == 0 && ty == 2) begin
          rx_bad = 0;
        end else if (cls == 0 && ty == 3) begin
          push_lc_front(LC_LRTY);
          if (out_valid) begin need_tx = 1; out_resent = 1; end
        end else if (cls == 1 && ty == 0) begin
          if (pm_state == 0) answer_go(info[1:0]);
          else if (pm_state == 4) begin
            // concurrent requests: the upstream port waits for the LXU of the downstream port and then answers (7.2.4.2.5)
            pend_go = 1; pend_go_ux = info[1:0];
          end
        end else if (cls == 1 && ty == 1) begin
          // LAU: our device-initiated request is accepted; one LPMA, then the low power state
          if (pm_state == 4) begin
            push_lc(LC_LPMA);
            pm_state = 5;
          end
        end else if (cls == 1 && ty == 2) begin
          // LXU: our request is rejected
          if (pm_state == 4) begin
            pm_state = 0;
            traffic_t = cyc;
            if (pend_go) begin
              pend_go = 0;
              answer_go(pend_go_ux[1:0]);
            end
          end
        end else if (cls == 1 && ty == 3) begin
          if (pm_state == 1) pm_state = 3;
        end
      end
    end
  endtask


  // a training set was received (Gen 1: eight identical TS1 / TS2 counted for the Polling / Recovery / Hot Reset handshakes; same bookkeeping in Gen 2)
  task automatic ts_event(input is_ts2, input [7:0] lf);
    logic act_state;
    begin
      act_state = (st == S_POLL_ACT || st == S_REC_ACT);
      if (ts_seen_any && ts_last_lf == lf && (act_state || ts_last_two == is_ts2)) ts_consec = ts_consec + 1;
      else begin ts_consec = 1; first_seen = 1; after_first = 0; end
      if ((st == S_POLL_CFG || st == S_REC_CFG) && !is_ts2) begin ts_consec = 0; first_seen = 0; end
      if (st == S_HOT_ACT && is_ts2) begin
        if (lf[0] == 1'b0) hot_clean_seen = hot_clean_seen + 1;
        else hot_clean_seen = 0;
      end
      ts_seen_any = 1; ts_last_lf = lf; ts_last_two = is_ts2;
      idle_consec = 0;
      if (st == S_U0) want_rec = 1;
    end
  endtask

  // Gen 2 hunt state: logical idle symbols (5Ah) and the start of a header packet, data packet header or link command
  task automatic hunt2(input [7:0] dv);
    begin
      if (dv == 8'h5a) begin
        if (st == S_POLL_IDLE || st == S_REC_IDLE || st == S_HOT_EXIT) begin
          idle_consec = idle_consec + 1;
          if (idle_consec == 1) begin first_seen = 1; after_first = 0; end
        end
      end else if (dv == 8'h9a || dv == 8'h95 || dv == 8'h4b) begin rp_st = 1; rp_cnt = 1; rp_kind = dv; end
    end
  endtask

  // Gen 2 data-block symbol (descrambled): packet parser. Framing symbols are ordinary data bytes (Table 6-2); the payload ends at the length of the header (7.2.1.2.2)
  task automatic parse2(input [7:0] dv);
    integer hl;
    begin
      case (rp_st)
        0: hunt2(dv);
        1: begin
          if ((rp_cnt < 3 && dv == rp_kind) || (rp_cnt == 3 && dv == 8'h36)) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin
              rp_cnt = 0;
              if (rp_kind == 8'h4b) rp_st = 3;
              else begin rp_st = 2; rxh_dph = (rp_kind == 8'h95); end
            end
          end else rp_st = 0;
        end
        2: begin
          rxh[rp_cnt] = dv;
          rp_cnt = rp_cnt + 1;
          if (rp_cnt == 16) begin
            ev_hp = 1;
            rp_cnt = 0;
            rp_st = rxh_dph ? 7 : 0;
          end
        end
        3: begin
          rxl[rp_cnt] = dv;
          rp_cnt = rp_cnt + 1;
          if (rp_cnt == 4) begin ev_lc = 1; rp_st = 0; end
        end
        7: begin
          rxrep[rp_cnt] = dv;
          rp_cnt = rp_cnt + 1;
          if (rp_cnt == 4) begin
            // the length comes from the header when its CRCs are good, otherwise from the replica when both copies agree (7.2.4.1.6)
            hl = {rxh[7], rxh[6]};
            dpp_known = 1;
            if (rxh_good(0) && hl <= 1024) dpp_len = hl;
            else if ({rxrep[1], rxrep[0]} == {rxrep[3], rxrep[2]} && {rxrep[1], rxrep[0]} <= 1024) dpp_len = {rxrep[1], rxrep[0]};
            else dpp_known = 0;
            rp_st = 8; rp_cnt = 0;
          end
        end
        8: begin
          if (dv == 8'h96 || dv == 8'h69) begin rp_st = 9; rp_cnt = 1; rp_kind = dv; end
          else begin rp_st = 0; hunt2(dv); end
        end
        9: begin
          if ((rp_cnt < 3 && dv == rp_kind) || (rp_cnt == 3 && dv == 8'h36)) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin
              rp_cnt = 0;
              if (rp_kind == 8'h96 && dpp_known) begin rp_st = 10; rx_dpp_n = 0; dpp_need = dpp_len + 4; end
              else begin
                // DPPABORT directly after the header (nullified) or an unknown length
                rp_st = 0;
                if (rp_kind == 8'h69) begin rx_dpp_n = 0; rx_dpp_end_ok = 0; ev_dpp = 1; end
              end
            end
          end else rp_st = 0;
        end
        10: begin
          if (rx_dpp_n < 1028) rx_dpp[rx_dpp_n] = dv;
          rx_dpp_n = rx_dpp_n + 1;
          if (rx_dpp_n == dpp_need) begin rp_st = 11; rp_cnt = 0; end
        end
        11: begin
          if (dv == 8'h65 || dv == 8'h69) begin rp_st = 12; rp_cnt = 1; rp_kind = dv; end
          else rp_st = 0;
        end
        12: begin
          if ((rp_cnt < 3 && dv == rp_kind) || (rp_cnt == 3 && dv == 8'h36)) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin ev_dpp = 1; rx_dpp_end_ok = (rp_kind == 8'h65); rp_st = 0; end
          end else rp_st = 0;
        end
        default: rp_st = 0;
      endcase
    end
  endtask

  // Gen 2 block header (6.3.2.4, 7.3.12, 7.3.13): the PHY passes the raw RxSyncHeader (PIPE 8.15), so the receiver handles the errors. A single-bit error is corrected (Soft Error Count + 1,
  // no Recovery); an uncorrectable header (two bits wrong: both valid headers are two bits away) is reported and the port goes to Recovery from U0; the block is dropped (read as an unknown
  // control block, A5h). A lane that is invalid is Recovery too (the BH0 / BH1 association is optional, 7.3.13: not done). Fault 68: Recovery also on a corrected header; fault 69: an
  // uncorrectable header is read as a data block (no Recovery).
  integer soft_err;
  logic   bh_defer, bh_inv;   // BH_ASSOC: lane_push2 leaves an uncorrectable header to the pair (lane_step2) and marks the symbol
  function automatic integer pop4(input [3:0] v);
    pop4 = v[0] + v[1] + v[2] + v[3];
  endfunction
  task automatic bh_rx(input sb, input [3:0] sh_in, input [7:0] d_in, output [3:0] sh_o, output [7:0] d_o);
    integer d1, d2;
    begin
      sh_o = sh_in; d_o = d_in;
      if (sb) begin
        d1 = pop4(sh_in ^ 4'b0011); d2 = pop4(sh_in ^ 4'b1100);
        if (d1 == 0 || d2 == 0) begin end
        else if (d1 == 1 || d2 == 1) begin
          sh_o = (d1 == 1) ? 4'b0011 : 4'b1100;
          soft_err = soft_err + 1;
          if (fault == 7'd68 && st == S_U0) want_rec = 1;
        end else if (bh_defer) begin
          bh_inv = 1;
        end else if (fault == 7'd69) begin
          sh_o = 4'b0011;
        end else begin
          sh_o = 4'b1100; d_o = 8'hA5;
          if (st == S_U0) want_rec = 1;
        end
      end
    end
  endtask

  // one received Gen 2 symbol: block framing from the PHY (RxStartBlock / RxSyncHeader), control blocks (SYNC reseeds the descrambler, SDS, training sets, SKP), data blocks
  task automatic rx_symbol2(input [7:0] d_raw, input sb, input [3:0] sh_raw);
    logic [7:0] dv, d;
    logic [3:0] sh;
    logic ok, tseq;
    integer j;
    begin
      bh_rx(sb, sh_raw, d_raw, sh, d);
      if (sb) begin rg_ctl = (sh == 4'b1100); rg_idx = 0; end
      if (rg_ctl) begin
        if (rg_idx == 0) begin
          rg_kind = d;
          if (d != 8'hcc) rp_st = 0;   // a SKP ordered set may interrupt a packet; any other ordered set ends it
        end
        if (rg_kind == 8'h1e || rg_kind == 8'h2d || rg_kind == 8'h87) begin
          if (rg_idx == 0) begin tp[0] = d; r_scr = scr2_adv8(r_scr); end
          else if (rg_idx < 16) begin dv = d ^ scr2_mask(r_scr); r_scr = scr2_adv8(r_scr); tp[rg_idx] = dv; end
          if (rg_idx == 15) begin
            tseq = (rg_kind == 8'h87);
            ok = 1;
            for (j = 0; j < 4; j = j + 1) if (tp[j] != rg_kind[7:0]) ok = 0;
            for (j = 6; j < 14; j = j + 1) if (tp[j] != rg_kind[7:0]) ok = 0;
            if (tp[4] != 8'h00) ok = 0;
            if (tseq && tp[5] != 8'h00) ok = 0;
            if (fault == 7'd110) for (j = 14; j < 16; j = j + 1) if (tp[j] != rg_kind[7:0]) ok = 0;   // fault 110: symbols 14 / 15 are checked
            if (tseq) begin
              idle_consec = 0;
              if (st == S_U0) want_rec = 1;
            end else if (ok) ts_event(rg_kind == 8'h2d, tp[5]);
            else begin ts_consec = 0; idle_consec = 0; if (st == S_U0) want_rec = 1; end
          end
        end else if (rg_kind == 8'h00) begin
          if (rg_idx == 15) begin
            r_scr = G2_SEED;
            if (st == S_U0) want_rec = 1;
          end
        end else if (rg_kind == 8'he1) begin
          r_scr = scr2_adv8(r_scr);
          if (rg_idx == 15) rx_scr_off = ts_last_lf[3];
          if (rg_idx == 15 && st == S_U0) want_rec = 1;
        end
        rg_idx = rg_idx + 1;
      end else begin
        dv = rx_scr_off ? d : d ^ scr2_mask(r_scr);
        r_scr = scr2_adv8(r_scr);
        parse2(dv);
      end
    end
  endtask

  // one received symbol: descramble, training-set detection, packet parser
  task automatic rx_symbol(input k, input [7:0] d);
    logic [7:0] dv;
    begin
      dv = d;
      if (k && d == K_COM) r_lfsr = 16'hffff;
      else if (k && d == K_SKP) begin end
      else begin
        if (!k && !ts_last_lf[3]) dv = d ^ lfsr_mask(r_lfsr);
        r_lfsr = lfsr_adv(r_lfsr);
      end
      rx_core(k, d, dv);
    end
  endtask

  // the receive parser on one symbol (`dv` = the descrambled value of a data symbol)
  task automatic rx_core(input k, input [7:0] d, input [7:0] dv);
    integer j;
    logic is_ts1, is_ts2;
    begin
      for (j = 0; j < 15; j = j + 1) tsr[j] = tsr[j + 1];
      tsr[15] = {k, d};
      is_ts1 = (tsr[0] == {1'b1, K_COM}) && (tsr[1] == {1'b1, K_COM}) && (tsr[2] == {1'b1, K_COM}) && (tsr[3] == {1'b1, K_COM}) && (tsr[4] == 9'h000);
      is_ts2 = is_ts1;
      for (j = 6; j < 16; j = j + 1) begin
        if (tsr[j] != {1'b0, 8'h4a}) is_ts1 = 0;
        if (tsr[j] != {1'b0, 8'h45}) is_ts2 = 0;
      end
      if (is_ts1 || is_ts2) ts_event(is_ts2, tsr[5][7:0]);
      case (rp_st)
        0: begin
          if (k) begin
            if (d == K_SHP || d == K_SLC || d == K_SDP) begin rp_st = 1; rp_cnt = 1; rp_kind = d; end
          end else if (dv == 8'h00 && (st == S_POLL_IDLE || st == S_REC_IDLE || st == S_HOT_EXIT)) begin
            idle_consec = idle_consec + 1;
            if (idle_consec == 1) begin first_seen = 1; after_first = 0; end
          end
        end
        1: begin
          if (k && ((rp_cnt < 3 && d == rp_kind) || (rp_cnt == 3 && d == K_EPF))) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin
              rp_cnt = 0;
              if (rp_kind == K_SHP) rp_st = 2;
              else if (rp_kind == K_SLC) rp_st = 3;
              else begin rp_st = 4; rx_dpp_n = 0; end
            end
          end else rp_st = 0;
        end
        2: begin
          if (k) begin if (d != K_SKP) rp_st = 0; end
          else begin
            rxh[rp_cnt] = dv;
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 16) begin ev_hp = 1; rp_st = 0; end
          end
        end
        3: begin
          if (k) begin if (d != K_SKP) rp_st = 0; end
          else begin
            rxl[rp_cnt] = dv;
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin ev_lc = 1; rp_st = 0; end
          end
        end
        4: begin
          if (k) begin
            if (d == K_END || d == K_EDB) begin rp_st = 5; rp_cnt = 1; rp_kind = d; end
            else if (d != K_SKP) rp_st = 0;
          end else begin
            if (rx_dpp_n < 1028) rx_dpp[rx_dpp_n] = dv;
            rx_dpp_n = rx_dpp_n + 1;
          end
        end
        5: begin
          if (k && ((rp_cnt < 3 && d == rp_kind) || (rp_cnt == 3 && d == K_EPF))) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin ev_dpp = 1; rx_dpp_end_ok = (rp_kind == K_END); rp_st = 0; end
          end else rp_st = 0;
        end
        default: rp_st = 0;
      endcase
    end
  endtask

  // ---- dual-lane receive: per-lane descrambling at the FIFO input, alignment on the first COM / SKP, merge into one symbol stream ----
  function automatic os_start9(input [16:0] e);
    os_start9 = e[16] && (e[15:8] == K_COM || e[15:8] == K_SKP);
  endfunction

  task automatic lane_push(input integer lane, input k, input [7:0] d);
    logic [7:0] dv;
    begin
      dv = d;
      if (lane == 0) begin
        if (k && d == K_COM) r_lfsr0 = 16'hffff;
        else if (k && d == K_SKP) begin end
        else begin if (!k && !ts_last_lf[3]) dv = d ^ lfsr_mask(r_lfsr0); r_lfsr0 = lfsr_adv(r_lfsr0); end
        if (rf0_n >= 16) begin rf0_r = (rf0_r + 1) % 16; rf0_n = rf0_n - 1; end
        rf0[rf0_w] = {k, d, dv}; rf0_w = (rf0_w + 1) % 16; rf0_n = rf0_n + 1;
      end else begin
        if (k && d == K_COM) r_lfsr1 = 16'h8000;
        else if (k && d == K_SKP) begin end
        else begin if (!k && !ts_last_lf[3]) dv = d ^ lfsr_mask(r_lfsr1); r_lfsr1 = lfsr_adv(r_lfsr1); end
        if (rf1_n >= 16) begin rf1_r = (rf1_r + 1) % 16; rf1_n = rf1_n - 1; end
        rf1[rf1_w] = {k, d, dv}; rf1_w = (rf1_w + 1) % 16; rf1_n = rf1_n + 1;
      end
    end
  endtask

  task automatic lane_step();
    integer i, p0, p1;
    logic [16:0] a, b;
    begin
      if (!rx_aligned) begin
        p0 = -1; p1 = -1;
        for (i = rf0_n - 1; i >= 0; i = i - 1) if (os_start9(rf0[(rf0_r + i) % 16])) p0 = i;
        for (i = rf1_n - 1; i >= 0; i = i - 1) if (os_start9(rf1[(rf1_r + i) % 16])) p1 = i;
        if (p0 >= 0 && p1 >= 0) begin
          rf0_r = (rf0_r + p0) % 16; rf0_n = rf0_n - p0;
          rf1_r = (rf1_r + p1) % 16; rf1_n = rf1_n - p1;
          rx_aligned = 1; rx_in_os = 0;
        end
      end
      if (rx_aligned) begin
        while (rf0_n > 0 && rf1_n > 0) begin
          a = rf0[rf0_r]; rf0_r = (rf0_r + 1) % 16; rf0_n = rf0_n - 1;
          b = rf1[rf1_r]; rf1_r = (rf1_r + 1) % 16; rf1_n = rf1_n - 1;
          if (rx_in_os) begin
            rx_core(a[16], a[15:8], a[7:0]);
            os_cnt = os_cnt + 1;
            if (os_cnt == 2 && os_len == 0) os_len = (a[16] && a[15:8] == K_COM) ? 16 : 32;
            if (os_len != 0 && os_cnt >= os_len) rx_in_os = 0;
          end else if (os_start9(a) || os_start9(b)) begin
            rx_core(a[16], a[15:8], a[7:0]);
            rx_in_os = os_start9(a);
            os_cnt = 1;
            os_len = (a[16] && a[15:8] == K_SKP) ? 2 : 0;
          end else begin
            rx_core(a[16], a[15:8], a[7:0]);
            rx_core(b[16], b[15:8], b[7:0]);
          end
        end
      end
    end
  endtask

  // ---- dual-lane Gen 2 receive: the two lanes' symbols with their block pins go through the same FIFOs, are aligned on the first control block start of each lane and merged tick by tick
  // (lane 0 symbol, then lane 1 symbol); lane 0 is the full receiver (`rx_symbol2`), lane 1 keeps its own descrambler and block state (`rx_symbol2_l1`) and feeds the packet parser ----
  function automatic os_start2(input [16:0] e);
    os_start2 = e[8] && e[12:9] == 4'b1100;
  endfunction

  task automatic lane_push2(input integer lane, input sb, input [3:0] sh, input [7:0] d);
    logic [16:0] e;
    logic [3:0] shc;
    logic [7:0] dc;
    begin
      bh_defer = (BH_ASSOC != 0); bh_inv = 0;
      bh_rx(sb, sh, d, shc, dc);
      bh_defer = 0;
      e = {bh_inv, 3'b000, shc, sb, dc};
      if (lane == 0) begin
        if (rf0_n >= 16) begin rf0_r = (rf0_r + 1) % 16; rf0_n = rf0_n - 1; end
        rf0[rf0_w] = e; rf0_w = (rf0_w + 1) % 16; rf0_n = rf0_n + 1;
      end else begin
        if (rf1_n >= 16) begin rf1_r = (rf1_r + 1) % 16; rf1_n = rf1_n - 1; end
        rf1[rf1_w] = e; rf1_w = (rf1_w + 1) % 16; rf1_n = rf1_n + 1;
      end
    end
  endtask

  task automatic rx_symbol2_l1(input [7:0] d, input sb, input [3:0] sh);
    logic [7:0] dv;
    begin
      if (sb) begin rg_ctl1 = (sh == 4'b1100); rg_idx1 = 0; end
      if (rg_ctl1) begin
        if (rg_idx1 == 0) rg_kind1 = d;
        if (rg_kind1 == 8'h1e || rg_kind1 == 8'h2d || rg_kind1 == 8'h87) begin
          if (rg_idx1 < 16) r_scr1 = scr2_adv8(r_scr1);
        end else if (rg_kind1 == 8'h00) begin
          if (rg_idx1 == 15) r_scr1 = G2_SEED1;
        end else if (rg_kind1 == 8'he1) begin
          r_scr1 = scr2_adv8(r_scr1);
          if (rg_idx1 == 15) rx_scr_off1 = ts_last_lf[3];
        end
        rg_idx1 = rg_idx1 + 1;
      end else begin
        dv = rx_scr_off1 ? d : d ^ scr2_mask(r_scr1);
        r_scr1 = scr2_adv8(r_scr1);
        parse2(dv);
      end
    end
  endtask

  task automatic lane_step2();
    integer i, p0, p1;
    logic [16:0] a, b;
    logic inv_a, inv_b;
    begin
      if (!rx_aligned) begin
        p0 = -1; p1 = -1;
        for (i = rf0_n - 1; i >= 0; i = i - 1) if (os_start2(rf0[(rf0_r + i) % 16])) p0 = i;
        for (i = rf1_n - 1; i >= 0; i = i - 1) if (os_start2(rf1[(rf1_r + i) % 16])) p1 = i;
        if (p0 >= 0 && p1 >= 0) begin
          rf0_r = (rf0_r + p0) % 16; rf0_n = rf0_n - p0;
          rf1_r = (rf1_r + p1) % 16; rf1_n = rf1_n - p1;
          rx_aligned = 1;
        end
      end
      if (rx_aligned) begin
        while (rf0_n > 0 && rf1_n > 0) begin
          a = rf0[rf0_r]; rf0_r = (rf0_r + 1) % 16; rf0_n = rf0_n - 1;
          b = rf1[rf1_r]; rf1_r = (rf1_r + 1) % 16; rf1_n = rf1_n - 1;
          if (BH_ASSOC != 0 && (a[16] || b[16])) begin
            // BH0 / BH1 association (7.3.13): an invalid header (more than one bit from both valid headers, left to the pair by lane_push2) next to a valid or corrected one is taken as the
            // other lane's; two invalid headers are Recovery (the block is dropped as an unknown control block). Fault 91: no association (Recovery on one invalid header: the behaviour of
            // a PHY that does not associate), fault 90: two invalid headers are read as data, no Recovery
            inv_a = a[16]; inv_b = b[16];
            if (inv_a && !inv_b && fault != 7'd91) a[12:9] = b[12:9];
            else if (inv_b && !inv_a && fault != 7'd91) b[12:9] = a[12:9];
            else if (inv_a && inv_b && fault == 7'd90) begin a[12:9] = 4'b0011; b[12:9] = 4'b0011; end
            else begin
              if (inv_a) begin a[12:9] = 4'b1100; a[7:0] = 8'hA5; end
              if (inv_b) begin b[12:9] = 4'b1100; b[7:0] = 8'hA5; end
              if (st == S_U0) want_rec = 1;
            end
          end
          // BH0 and BH1 valid but different (7.3.13): Recovery; lane 0's header is used for both lanes from then on (no cascade through the descramblers)
          if (a[8] && b[8] && a[12:9] != b[12:9]) begin
            if (st == S_U0) want_rec = 1;
            b[12:9] = a[12:9];
          end
          rx_symbol2(a[7:0], a[8], a[12:9]);
          rx_symbol2_l1(b[7:0], b[8], b[12:9]);
        end
      end
    end
  endtask

  task automatic x2g2_rx_cycle();
    begin
      if (!rx_valid && !rx_valid1) begin
        rp_st = 0;
        rf0_n = 0; rf1_n = 0; rf0_r = 0; rf1_r = 0; rf0_w = 0; rf1_w = 0; rx_aligned = 0;
      end else begin
        if (rx_valid) lane_push2(0, rx_start_block, rx_sync_header, rx_data);
        if (rx_valid1) lane_push2(1, rx_start_block1, rx_sync_header1, rx_data1);
        lane_step2();
      end
    end
  endtask

  task automatic x2_rx_reset();
    begin
      rf0_n = 0; rf1_n = 0; rf0_r = 0; rf1_r = 0; rf0_w = 0; rf1_w = 0; rx_aligned = 0; rx_in_os = 0; os_cnt = 0; os_len = 0;
      r_lfsr0 = 16'hffff; r_lfsr1 = 16'h8000;
    end
  endtask

  task automatic x2_rx_cycle();
    begin
      if (!rx_valid && !rx_valid1) begin
        // no symbol on either lane: the lane layer starts afresh with the next burst
        rp_st = 0;
        x2_rx_reset();
      end else begin
        if (rx_valid) lane_push(0, rx_data_k, rx_data);
        if (rx_valid1) lane_push(1, rx_data_k1, rx_data1);
        lane_step();
      end
    end
  endtask

  // U0: pick and emit the next unit
  task automatic emit_u0();
    integer nxt, rcc;
    logic bad, cl;
    logic [3:0] sq;
    begin
      nxt = U_IDLE;
      if (NOTIFY_BURST != 0 && !nb_started && configured && got_adv && q_n == 0 && !out_valid && !tx_pend && lcq_n == 0 && pm_state == 0 && cred_full(0)) begin
        nb_started = 1; nb_left = NOTIFY_BURST;
      end
      cl = pkt_cls(out_dw0, out_dw1);
      rcc = cl ? remote_credit1 : remote_credit;
      if (u_idx >= u_len) begin
        if (dpp_follow) begin
          dpp_follow = 0;
          nxt = U_DPP;
        end else if (skp_y >= skp_int) begin
          skp_y = skp_y - skp_int;
          nxt = U_SKP;
        end else if (lcq_n > 0) begin
          pop_lc();
          lcw_w = {crc5_field(lc_info), lc_info};
          lc_lo = lcw_w[7:0]; lc_hi = lcw_w[15:8];
          nxt = U_LC;
          last_tx_t = cyc;
        end else if (pm_state == 3 || pm_state == 5) begin
          // LPMA received (responder) or sent (initiator): enter the low power state
          pm_state = 0;
          ux_kind = pm_ux;
          st = S_UX_ENTER; t_st = cyc; pd_wait = 0; u_len = 0; u_idx = 0; u_ch0 = U_NONE; u_ch1 = U_NONE;
          nxt = U_IDLE;
        end else if (pm_state == 1) begin
          // PM_ENTRY_TIMER (Table 7-8: 8 us, 16 us in x2 operation, started after the last symbol of the LAU, 7.2.4.2.1): LPMA lost, enter anyway
          // fault 80: the LAU sender answers an exit LFPS before its PM_ENTRY_TIMER ran out (U3-P14, needs the host's +USB3_NOLPMA)
          if (cyc - pm_t > (((g2 ? 9697 : 4000) * (x2_on ? 2 : 1)) + 40) || (fault == 7'd80 && lfps_now && lf_rx_len >= 150)) pm_state = 3;
        end else if (pm_state == 0 && (((DEV_PM_UX == 2) ? u2_en : u1_en) || fault == 6'd14) && !dev_pm_done && DEV_PM_IDLE != 0 && configured
                     && ((q_n == 0 && !out_valid && !tx_pend && lcq_n == 0 && cred_full(0) && got_adv && cyc - traffic_t >= DEV_PM_IDLE)
                         || (fault == 6'd10 && !fault10_done && out_valid && got_adv && lcq_n == 0))) begin
          // device-initiated low power entry request (7.2.4.2.2); fault 10 asks while a header packet is still unacknowledged, fault 6 asks for U3
          if (fault == 6'd10) fault10_done = 1;
          dev_pm_done = 1;
          pm_ux = (fault == 6'd6) ? 3 : (fault == 6'd10) ? 1 : (fault == 6'd14) ? 2 : DEV_PM_UX;
          push_lc(LC_GO1 + pm_ux - 1);
          pm_state = 4; pm_t = cyc;
        end else if (DSP != 0 && go_pend != 3'd0 && pm_state == 0 && q_n == 0 && !out_valid && !tx_pend && lcq_n == 0 && cred_full(0) && got_adv) begin
          // the hub puts this downstream link into U1 / U2 / U3 (SetPortFeature(PORT_LINK_STATE), 10.16.2.10): LGO_Ux, the partner answers LAU, LPMA follows (7.2.4.2.2)
          pm_ux = go_pend; go_pend = 3'd0;
          push_lc(LC_GO1 + pm_ux - 1);
          pm_state = 4; pm_t = cyc;
        end else if (pm_state == 4) begin
          if (cyc - pm_t > 3000) want_rec = 1;   // PM_LC_TIMER
        end else if (iso_more && !tx_pend && !out_valid && got_adv && remote_credit > 0) begin
          iso_make_dp(iso_p); iso_p = iso_p + 1; iso_left = iso_left - 1; iso_more = (iso_left > 0);
        end else if (sp_erdy_due && sp_state == 1 && !tx_pend && !out_valid && got_adv && remote_credit > 0) begin
          stream_propose();
        end else if (so_erdy_due && (so_state == 1 || (fault == 6'd55 && so_state == 0)) && !tx_pend && !out_valid && got_adv && remote_credit > 0) begin
          so_propose();
        end else if (nb_left > 0 && got_adv && !out_valid && !tx_pend && (remote_credit > 0 || fault == 6'd36)) begin
          // NOTIFY_BURST: the next Device Notification header packet is sent without waiting for the acknowledgement of the previous one (fault 36: nor for a credit)
          sq = tx_seq;
          if (nb_inflight == 0) nb_ack = sq;
          tx_seq = (sq + 4'd1) & smask[3:0];
          nb_left = nb_left - 1; nb_inflight = nb_inflight + 1;
          if (remote_credit > 0) remote_credit = remote_credit - 1;
          out_dw0 = {dev_addr, 20'h0, 5'b00100};
          out_dw1 = 32'h0; out_dw1[3:0] = 4'd6; out_dw1[7:4] = 4'd3;
          out_dw2 = 32'h0;
          build_hp(out_dw0, out_dw1, out_dw2, sq, 1'b0, 1'b0);
          rep_len = 0; tx_abort = 0;
          nxt = U_HP;
          last_tx_t = cyc; dpp_follow = 0;
        end else if (nb_inflight == 0 && got_adv && !out_valid && tx_pend && (rcc > 0)) begin
          sq = tx_seq;
          if (fault == 6'd3 && !fault3_done && configured && out_dw0[4:0] == 5'b01000) begin
            sq = (sq + 4'd1) & smask[3:0];
            fault3_done = 1;
          end
          out_seq = sq;
          if (dbg && (HUB != 0 || DSP != 0)) $display("DBG %m hdr tx cyc=%0d dw0=%h len=%0d", cyc, out_dw0, out_dw1[31:16]);
          tx_seq = (sq + 4'd1) & smask[3:0];
          out_valid = 1; out_resent = 0; out_taken = 1;
          if (cl) remote_credit1 = remote_credit1 - 1; else remote_credit = remote_credit - 1;
          tx_pend = 0;
          bad = ((fault == 6'd1 || fault == 7'd118) && !fault1_done && configured && out_dw0[4:0] == 5'b01000 && out_dw1[7]);
          if (bad) fault1_done = 1;
          build_hp(out_dw0, out_dw1, out_dw2, sq, tx_dl, bad);
          rep_len = out_dw1[31:16];
          if (fault == 6'd23 && !fault23_done && g2 && out_dw0[4:0] == 5'b01000 && configured) begin rep_len = rep_len + 16'd1; fault23_done = 1; end
          tx_abort = 0;
          if (fault == 6'd24 && !fault24_done && g2 && out_has_dpp && configured && out_dw1[7]) begin tx_abort = 1; fault24_done = 1; end
          nxt = (g2 && out_dw0[4:0] == 5'b01000) ? U_DPH : U_HP;
          last_tx_t = cyc; pend_t = cyc;
          dpp_follow = out_has_dpp;
        end else if (got_adv && out_valid && need_tx && (out_taken || rcc > 0)) begin
          if (!out_taken) begin if (cl) remote_credit1 = remote_credit1 - 1; else remote_credit = remote_credit - 1; out_taken = 1; end
          need_tx = 0;
          build_hp(out_dw0, out_dw1, out_dw2, out_seq, 1'b1, 1'b0);
          rep_len = out_dw1[31:16];
          tx_abort = 0;
          nxt = (g2 && out_dw0[4:0] == 5'b01000) ? U_DPH : U_HP;
          last_tx_t = cyc; pend_t = cyc;
          // a hub shall not retransmit a DPP (10.9.2.3, 7.2.4.1.12): the re-sent data packet header goes with DL and without its payload; fault 118: the payload is sent again (U3-H12)
          dpp_follow = out_has_dpp && ((HUB == 0 && DSP == 0) || fault == 7'd118);
        end else if (cyc - last_tx_t >= 5000) begin
          lcw_w = {crc5_field((DSP != 0) ? 11'h580 : LC_LUP), (DSP != 0) ? 11'h580 : LC_LUP};   // a downstream port sends LDN, an upstream port LUP (Table 7-5)
          lc_lo = lcw_w[7:0]; lc_hi = lcw_w[15:8];
          nxt = U_LC;
          last_tx_t = cyc;
        end
      end
      emit(nxt);
    end
  endtask


  // ---- SuperSpeedPlus capability negotiation (USB 3.2 6.9.4, 6.9.5, 7.5.4.3..7.5.4.6; the same constants as crates/usb3/src/neg.rs at the 2000 ps pitch) ----
  // Table 7-15: the next PHY capability after a failed training, Gen 2x2 -> Gen 2x1 -> Gen 1x2 -> Gen 1x1; the port goes to Polling.PortMatch (lane 1 stays in P0, the lane count
  // below two is the Configuration Lane alone)
  task automatic do_fallback();
    begin
      fb_lvl = fb_lvl + 1;
      neg_init();
      case (fb_lvl)
        1: begin cap_g2 = 1'b1; cap_x2 = 1'b0; end
        2: begin cap_g2 = 1'b0; cap_x2 = 1'b1; end
        default: begin cap_g2 = 1'b0; cap_x2 = 1'b0; end
      endcase
      ng = 2; end_scd_due = 0;
      x2_on = 0; x2_rx_reset();
      n_fallbacks = n_fallbacks + 1;
      go_state(S_PNEG);
    end
  endtask

  task automatic neg_init();
    begin
      sg_h = 0; sg_t = 0; sg_cnt = 0; sg_left = 0; sg_cur_on = 0;
      sc_n = 0; sc_since = 0; sc_prev = -1; sc_win = 4'b0; scd1c = 0; scd2c = 0; scd_tx_units = 0; scd_tx_after_rx = 0; scd2_tx_after_rx = 0;
      end_scd_due = 0; lbpm_open = 0; lb_n = 0; lb_acc = 0; lb_synced = 0; cap_g2 = (CAP2 != 0); cap_x2 = (X2 != 0);
      pm_rx_match = 0; pm_tx_after = 0; cfg_rx_run = 0; cfg_tx_after = 0; cfg_extra = 0; hold_on = 0; own_q_on = 0; neg_msgs = 0; rate_wait = 0;
      plain_mode = 0; plain_tx = 0; neg_rxb = 0;
      ng = (fault == 6'd32) ? 1 : 0;   // fault 32: SCD2 (Polling.LFPSPlus) before any SCD of the partner was received
    end
  endtask

  task automatic sg_push(input on, input integer n, input integer tag);
    begin
      sg_on[sg_t] = on; sg_n[sg_t] = (n < 1) ? 1 : n; sg_tag[sg_t] = tag;
      sg_t = (sg_t + 1) & 31;
      sg_cnt = sg_cnt + 1;
    end
  endtask

  // one tick of the transmit script: the level goes to TxDetectRx (LFPS in P0 with TxElecIdle); segment tags count the units and messages started
  task automatic sg_play();
    begin
      sg_tagnow = 0;
      if (sg_left == 0 && sg_cnt > 0) begin
        sg_left = sg_n[sg_h]; sg_cur_on = sg_on[sg_h]; sg_tagnow = sg_tag[sg_h];
        sg_h = (sg_h + 1) & 31;
        sg_cnt = sg_cnt - 1;
        if (sg_tagnow == 2) begin
          scd_tx_units = scd_tx_units + 1;
          if (ng == 0 && (scd1c + scd2c) > 0) scd_tx_after_rx = scd_tx_after_rx + 1;
          if (ng == 1 && scd2c > 0) scd2_tx_after_rx = scd2_tx_after_rx + 1;
        end
        if (sg_tagnow == 3) begin
          if (ng == 2 && pm_rx_match >= 2) pm_tx_after = pm_tx_after + 1;
          if (ng == 3) begin
            if (cfg_rx_run >= 2) cfg_tx_after = cfg_tx_after + 1;
            if (hold_on || cfg_extra > 0) cfg_extra = (cfg_extra > 0) ? cfg_extra - 1 : 0;
          end
        end
      end
      if (sg_left > 0) begin
        sg_left = sg_left - 1;
        o_txdet = sg_cur_on;
      end else o_txdet = 1'b0;
    end
  endtask

  // the four logic values of one SCD as bursts (6.9.4.2): 1 us LFPS, tRepeat 7.5 us (0) / 12.5 us (1); the last burst of a unit is tagged
  task automatic push_scd(input kind2);
    integer i, nb;
    logic [3:0] bits;
    begin
      bits = kind2 ? 4'b1101 : 4'b0010;   // SCD1 = 0010b, SCD2 = 1101b, LSb first
      nb = 4;
      if (fault == 6'd30 && !fault30_done && !kind2) begin nb = 3; fault30_done = 1; end   // fault 30: an SCD1 unit of three logic values
      for (i = 0; i < nb; i = i + 1) begin
        sg_push(1'b1, 500, (i == nb - 1) ? 2 : 0);
        sg_push(1'b0, (bits[i] ? 6250 : 3750) - 500, 0);
      end
    end
  endtask

  task automatic push_end_scd();
    begin
      sg_push(1'b1, 15000, 0);
      if (fault == 6'd31 && !fault31_done) begin sg_push(1'b0, 5000, 0); fault31_done = 1; end   // fault 31: only 10 us of idle after the end-of-SCD burst (at least 28 us)
      else sg_push(1'b0, 15000, 0);
    end
  endtask

  // one LBPM byte, LSb first, tPWM 2.2 us: logic 0 = 0.73 us LFPS, 1 = 1.47 us; the shared delimiter opens the stream
  task automatic push_lbpm(input [7:0] byt);
    integer i, on;
    begin
      if (!lbpm_open) begin
        lbpm_open = 1;
        sg_push(1'b1, 1100, 0); sg_push(1'b0, 1100, 0);
      end
      for (i = 0; i < 8; i = i + 1) begin
        on = byt[i] ? 733 : 367;
        if (fault == 6'd33 && !fault33_done && i == 0 && !byt[0]) begin on = 150; fault33_done = 1; end   // fault 33: a logic 0 burst of 0.3 us (limit 0.5 us)
        sg_push(1'b1, on, (i == 7) ? 3 : 0);
        sg_push(1'b0, 1100 - on, 0);
      end
      sg_push(1'b1, 1100, 0); sg_push(1'b0, 1100, 0);
    end
  endtask

  task automatic on_lbpm(input [7:0] b);
    logic isbad, iscap, g2v, x2v;
    begin
      isbad = 0; iscap = 0; g2v = 0; x2v = 0;
      if (dbg) $display("DBG cyc=%0d lbpm %02x ng=%0d match=%0d txafter=%0d cfgrx=%0d cfgtx=%0d", cyc, b, ng, pm_rx_match, pm_tx_after, cfg_rx_run, cfg_tx_after);
      if (b[1:0] == 2'b00) begin
        if (b[3:2] > 2'd1 || b[5:4] != 2'b00 || b[7]) isbad = 1;
        else begin iscap = 1; g2v = (b[3:2] == 2'd1); x2v = b[6]; end
      end else if (b[1:0] == 2'b01) begin
        if (b[5:2] != 4'b0000) isbad = 1;
      end else isbad = 1;
      if (ng == 2) begin
        if (iscap) begin
          if (g2v == cap_g2 && x2v == cap_x2) pm_rx_match = pm_rx_match + 1;
          else begin
            // the port with the higher capability adjusts to the common one of Table 7-14 (per component the lower speed and the lower lane count)
            if ((cap_g2 && !g2v) || (cap_x2 && !x2v)) begin cap_g2 = cap_g2 && g2v; cap_x2 = cap_x2 && x2v; pm_tx_after = 0; end
            pm_rx_match = 0;
          end
        end else if (!isbad) pm_rx_match = pm_rx_match + 1;   // PHY Ready
        else pm_rx_match = 0;
      end else if (ng == 3) begin
        if (!isbad && !iscap) cfg_rx_run = cfg_rx_run + 1; else cfg_rx_run = 0;
      end
    end
  endtask

  // a received LFPS burst of `len` cycles that started at cycle `start`: SCD trains (Polling.LFPS / LFPSPlus) or LBPM bits (PortMatch / PortConfig)
  task automatic neg_burst(input integer start, input integer len);
    integer iv;
    logic bv, known;
    begin
      neg_rxb = neg_rxb + 1;
      if (ng == 0 || ng == 1) begin
        if (sc_prev >= 0) begin
          iv = start - sc_prev;
          known = 0; bv = 0;
          if (iv >= 3000 && iv <= 4500) begin known = 1; bv = 0; end
          else if (iv >= 5500 && iv <= 7000) begin known = 1; bv = 1; end
          if (!known) begin sc_n = 0; sc_since = 0; end
          else begin
            sc_win = {sc_win[2:0], bv};
            if (sc_n < 4) sc_n = sc_n + 1;
            if (sc_since < 4) sc_since = sc_since + 1;
            if (sc_n == 4 && sc_since >= 4) begin
              if (sc_win == 4'b0100) begin sc_since = 0; scd1c = scd1c + 1; end
              else if (sc_win == 4'b1011) begin sc_since = 0; scd2c = scd2c + 1; end
            end
          end
        end
        sc_prev = start;
        if (len > 14000) begin sc_n = 0; sc_since = 0; sc_prev = -1; end
      end else if (ng == 2 || ng == 3) begin
        if (len >= 975 && len <= 1300) begin
          if (lb_synced && lb_n == 8) on_lbpm(lb_acc);
          lb_synced = 1; lb_n = 0; lb_acc = 8'h00;
        end else if (lb_synced && lb_n < 8 && ((len >= 225 && len <= 425) || (len >= 640 && len <= 925))) begin
          if (len >= 640) lb_acc[lb_n] = 1'b1;
          lb_n = lb_n + 1;
        end else begin lb_synced = 0; lb_n = 0; lb_acc = 8'h00; end
      end
    end
  endtask

  // one cycle of Polling.LFPS .. Polling.PortConfig of a SuperSpeedPlus port (7.5.4.3..7.5.4.6)
  task automatic neg_cycle();
    logic [7:0] cb;
    begin
      o_txei = 1; o_txdet = 0;
      case (ng)
        0: begin
          if ((scd1c + scd2c) > 0 && scd_tx_after_rx >= 2 && sg_cnt == 0 && sg_left == 0) begin
            end_scd_due = 1; ng = 1; plain_mode = 0;
          end else if (plain_mode && (scd1c + scd2c) == 0 && (plain_tx >= 16 || lf_idle_len >= 30000) && sg_cnt == 0 && sg_left == 0 && neg_rxb >= 2) begin
            // SuperSpeed partner: sixteen bursts with a non-varying tRepeat were sent (or the partner is in Polling.RxEQ already, 60 us without LFPS): Polling.RxEQ at Gen 1 (7.5.4.3.2)
            n_fallbacks = n_fallbacks + 1;
            skp_int = 354; smask = 7;
            go_state(S_POLL_EQ);
            tseq_n = 1;
            o_txei = 0;
            emit(U_TSEQ);
          end else begin
            if (!plain_mode && (scd1c + scd2c) == 0 && scd_tx_units >= 4 && neg_rxb >= 2 && sg_cnt == 0 && sg_left == 0) begin plain_mode = 1; plain_tx = 0; end
            if (sg_cnt == 0 && sg_left == 0) begin
              if (plain_mode && (scd1c + scd2c) == 0) begin plain_tx = plain_tx + 1; sg_push(1'b1, 500, 0); sg_push(1'b0, 4500, 0); end
              else begin plain_mode = 0; push_scd(1'b0); end
            end
            sg_play();
          end
        end
        1: begin
          if (end_scd_due) begin end_scd_due = 0; push_end_scd(); end
          if (scd2c > 0 && scd2_tx_after_rx >= 2 && sg_cnt == 0 && sg_left == 0) begin
            end_scd_due = 1; cap_g2 = (CAP2 != 0); cap_x2 = (X2 != 0); pm_rx_match = 0; pm_tx_after = 0; lb_synced = 0; lb_n = 0; lbpm_open = 0; ng = 2;
          end else begin
            if (sg_cnt == 0 && sg_left == 0) push_scd(1'b1);
            sg_play();
          end
        end
        2: begin
          if (end_scd_due) begin end_scd_due = 0; push_end_scd(); end
          if (pm_rx_match >= 2 && pm_tx_after >= 4 && sg_cnt == 0 && sg_left == 0) begin
            cfg_rx_run = 0; cfg_tx_after = 0; cfg_extra = 0; hold_on = 0; own_q_on = 0; lbpm_open = 0; ng = 3;
            if (cap_x2) x2_pwr = 1;   // lane 1 follows lane 0 to P0 now (after a fallback it simply stays in P0) (the PHY takes a few cycles; the 60 us of quiet follow)
          end else begin
            if (sg_cnt == 0 && sg_left == 0) begin
              cb = (cap_g2 ? 8'h04 : 8'h00) | (cap_x2 ? 8'h40 : 8'h00);
              if (fault == 6'd34 && !fault34_done) begin cb = cb | 8'h20; fault34_done = 1; end        // fault 34: a reserved bit set in the PHY Capability LBPM
              if (fault == 6'd35 && !fault35_done && neg_msgs == 1) begin cb = 8'h00; fault35_done = 1; end // fault 35: the last announcement is Gen 1 although the first was Gen 2
              push_lbpm(cb);
              neg_msgs = neg_msgs + 1;
            end
            sg_play();
          end
        end
        3: begin
          if (!hold_on && cfg_rx_run >= 2 && cfg_tx_after >= 4) begin hold_on = 1; hold_t = cyc; cfg_extra = 4; end
          if (hold_on && cfg_extra == 0 && sg_cnt == 0 && sg_left == 0) begin
            // four more PHY Ready LBPMs sent, quiet: Polling.RxEQ at the matched rate once the line has been quiet for 60 us in both directions: counted from the end of the
            // own last LBPM (hold_t is moved there) and from the end of the partner's, so that both ports leave at the same instant whatever the phase of their LBPM trains
            if (!own_q_on) begin own_q_on = 1; hold_t = cyc; end
            if (cyc - hold_t >= 30000 && lf_idle_len >= 30000) begin
              if (cap_g2) begin o_rate = 4'd1; rate_wait = 1; ng = 4; end
              else begin
                skp_int = 354; smask = cap_x2 ? 15 : 7;
                x2_on = cap_x2;
                x2_rx_reset();
                go_state(S_POLL_EQ);
                tseq_n = 1;
                o_txei = 0;
                emit(U_TSEQ);
              end
            end
          end else begin
            if (sg_cnt == 0 && sg_left == 0) push_lbpm(8'h01);
            sg_play();
          end
        end
        4: begin
          // Rate = 1 requested: TxElecIdle stays asserted until the PHY's PhyStatus pulse (fault 28 drops it early)
          if (fault == 6'd28 && !fault28_done) begin o_txei = 1'b0; tx_data_valid <= 1'b0; fault28_done = 1; end   // fault 28: TxElecIdle low for one cycle (no byte valid) before PhyStatus
          else o_txei = 1'b1;
          if (phy_status && rate_wait) begin
            rate_wait = 0;
            g2 = 1; skp_int = 640; smask = 15;
            x2_on = cap_x2;
            x2_rx_reset();
            t_scr = G2_SEED; tx_dc = 0; tx_bal = 0; blk_pos = 0;
            t_scr1 = G2_SEED1; tx_dc1 = 0; tx_bal1 = 0; r_scr1 = G2_SEED1; rg_ctl1 = 0; rg_idx1 = 0; hb_n = 0; hdr_left = 0;
            go_state(S_POLL_EQ);
            tseq_n = 1;
            o_txei = 0;
            emit(U_TSEQ);
          end
        end
        default: ng = 0;
      endcase
    end
  endtask

  // eSS.Disabled sideband (README 7.49): the events of the script at their cycles. An exit that qualifies (the table of 7.5.1.1.2 / 7.5.1.2.3 with the ECN UFP Exit Condition Clarification) sets ess_go,
  // the port in eSS.Disabled leaves it for Rx.Detect; an entry (invalid VBUS, or directed into eSS.Disabled) is taken in Rx.Detect.Quiet. Faults: 121 the port leaves with no event, 122 it leaves 3 us
  // after the event, 123 it leaves on a USB 2.0 bus reset although tDisabledCount is 3 (eSS.Disabled.Error), 124 it does not leave when directed (the text of R1.0).
  task automatic ess_ev();
    integer ev;
    logic err;
    begin
      ev = 0;
      err = (ESSK == 0 && dis_cnt >= 3);
      if (sb_i < 8 && sb_t[sb_i] >= 0 && cyc >= sb_t[sb_i]) begin ev = sb_c[sb_i]; sb_i = sb_i + 1; ess_evs = ess_evs + 1; end
      if (ev == 1) ess_vbus = 1;
      if (ev == 2) begin
        ess_vbus = 0; dis_cnt = 0;
        if (st == S_DIS) dis_cnt = 1; else ess_pend = 1;
      end
      if (ev == 5 && st != S_DIS) ess_pend = 1;
      if (st == S_DIS) begin
        if (ev == 1 && !err) ess_go = 1;
        if (ev == 3 && ESSK == 0 && (dis_cnt < 3 || fault == 7'd123)) ess_go = 1;
        if (ev == 4 && !err && fault != 7'd124) ess_go = 1;
        if (ev == 2) ess_go = 0;
      end
      if (ess_pend && st == S_RXD_Q) begin
        ess_pend = 0; ess_go = 0;
        dis_cnt = (dis_cnt >= 3) ? 3 : dis_cnt + 1;
        st = S_DIS; dis_ph = 0; t_st = cyc;
      end
    end
  endtask

  initial begin
    fw_allowed = 1; otg_en = 0; otg_sent = 0; otg_st = 0; otg_pend = 0; otg_t = 0; otg_cfg_t = 0; otg_f = 0; otg_v = 0;
    if ($value$plusargs("OTGFAULT=%d", otg_v)) otg_f = otg_v;
    sb_i = 0; sb_v = 0; dis_cnt = 0; dis_ph = 0; ess_dly = 0; ess_exits = 0; ess_evs = 0; ess_vbus = 0; ess_pend = 0; ess_go = 0;
    sb_t[0] = -1; sb_c[0] = 0; sb_t[1] = -1; sb_c[1] = 0; sb_t[2] = -1; sb_c[2] = 0; sb_t[3] = -1; sb_c[3] = 0; sb_t[4] = -1; sb_c[4] = 0; sb_t[5] = -1; sb_c[5] = 0; sb_t[6] = -1; sb_c[6] = 0; sb_t[7] = -1; sb_c[7] = 0;
    if ($value$plusargs("SBT0=%d", sb_v)) sb_t[0] = sb_v; if ($value$plusargs("SBC0=%d", sb_v)) sb_c[0] = sb_v;
    if ($value$plusargs("SBT1=%d", sb_v)) sb_t[1] = sb_v; if ($value$plusargs("SBC1=%d", sb_v)) sb_c[1] = sb_v;
    if ($value$plusargs("SBT2=%d", sb_v)) sb_t[2] = sb_v; if ($value$plusargs("SBC2=%d", sb_v)) sb_c[2] = sb_v;
    if ($value$plusargs("SBT3=%d", sb_v)) sb_t[3] = sb_v; if ($value$plusargs("SBC3=%d", sb_v)) sb_c[3] = sb_v;
    if ($value$plusargs("SBT4=%d", sb_v)) sb_t[4] = sb_v; if ($value$plusargs("SBC4=%d", sb_v)) sb_c[4] = sb_v;
    if ($value$plusargs("SBT5=%d", sb_v)) sb_t[5] = sb_v; if ($value$plusargs("SBC5=%d", sb_v)) sb_c[5] = sb_v;
    if ($value$plusargs("SBT6=%d", sb_v)) sb_t[6] = sb_v; if ($value$plusargs("SBC6=%d", sb_v)) sb_c[6] = sb_v;
    if ($value$plusargs("SBT7=%d", sb_v)) sb_t[7] = sb_v; if ($value$plusargs("SBC7=%d", sb_v)) sb_c[7] = sb_v;
  end

  // ---- reset values ----
  initial begin
    reset_n = 1'b0; power_down = 4'd2; tx_data = 8'h00; tx_data_k = 1'b0; tx_elec_idle = 1'b1; tx_detect_rx = 1'b0; rx_termination = 1'b0; rx_polarity = 1'b0;
    st = S_RST; cyc = 0; t_st = 0; o_rst = 0; o_pd = 4'd2; o_txei = 1; o_txdet = 0; o_term = 0; pd_wait = 0; det_state = 0;
    u_type = U_NONE; u_idx = 0; u_len = 0; t_lfsr = 16'hffff; r_lfsr = 16'hffff; skp_y = 0; rp_st = 0; rp_cnt = 0; rp_kind = 0;
    spb_on = 0; spb_ready = 0; spb_sid = 0; spb_prog = 0;
    fw_wait = 0; fw_done_s = 0; fw_req_r = 0; fw_df_r = 0; fw_dl_r = 0; fw_hdr_r = 0; fw_len_r = 0; fw_depth_r = 0; hub_power_r = 8'd0; hub_depth = 0; hub_depth_set = 0; tx_df = 0; tx_depth = 0;
    pc_conn = 0; pc_reset = 0; pc_link = 0; hp_pconn = 0; hp_pen = 0; itp_next = 0; itp_n = 0; ps_rst = 0; hp_port = 0; fw_port_r = 0; hot_init = 0; hot_pend = 0; rdone_r = 0; fi_crc = 32'hffffffff; fi_abort_s = 0; tx_abort_f = 0; fault104_done = 0; tx_dl = 0; itp_pend = 0; itp_pulse = 0; wake_go0 = 0; itp_p_ts = 0; itp_f_ts = 0; itp_p_corr = 0; itp_f_corr = 0; itp_p_rxc = 0; itp_f_rxc = 0; itp_min_c = 1000000; go_pend = 0; hub_go_r = 0; hub_go_vr = 0; act_r = 0; act_cnt = 0; fw2_vr = 0; fw2_dfr = 0; fw2_hdr_r = 0; fw2_port_r = 0; fw2_depth_r = 0; ldm_t1 = 0; ldm_u = 0; ldm_dly = 0; ldm_rd = 0; ldm_v = 0; wake_hold = 0; wake_ev_sent = 0; ev_wake_r = 0; rwake_req = 0; warm_req = 0; warm_tx = 0; warm_init = 0; ev_hot_r = 0; ev_warm_r = 0; pc_bh = 0; ps_bh = 0; hub_req_vr = 0; hub_req_pr = 0; hub_req_sr = 0; hub_req_dr = 0; u2lmp_pend = 0; u2lmp_val = 0;
    for (k_i = 0; k_i < 8; k_i = k_i + 1) begin q_fwd[k_i] = 0; q_dend[k_i] = 0; end
    c_x2 = 0; lfps1_now = 0; lf1_prev = 0; lf1_len = 0;
    m_com_sent = 0; m_k1 = 0; m_d1 = 0; m_done = 0; lx_master = 0; m_cmd = 0; m_seq = 0; m_cnt = 0; m_y = 0; m_skp = 0; m_atomic = 0; m_berc = 0; m_bcnt = 0; m_wait = 0; m_nb = 0; m_probes = 0; m_sync = 0; m_pc = 0; m_kc = 0; m_dc = 0; m_lfsr = 16'hffff; m_d = 0; m_k = 0; m_ph = 0;
    dev_addr = 0; new_addr = 0; addr_pending = 0; configured = 0; ctl_stage = 0; ctl_which = 0; ctl_len = 0;
    out_expect = 0; in_next = 0; lb_cnt = 0; lb_rd = 0; lb_wr = 0; lb_wptr = 0; lb_rptr = 0; in_inflight = 0; out_nrdy = 0; in_nrdy = 0;
    in_inflight_seq = 0; in_inflight_len = 0; in_inflight_off = 0;
    so_state = 0; so_cs = 0; so_n = 0; so_ready = 0; so_seq = 0; so_erdy_due = 0; so_run = 0; so_pk = 0; so_sum = 0; so_retry_done = 0; so_f56 = 0;
    for (k_i = 0; k_i < 8; k_i = k_i + 1) q_df[k_i] = 0;
    io_expect = 0; io_skip = 0; io_pk = 0; io_sum = 0; sp_state = 0; sp_cs = 0; sp_n = 0; iso_n = 0; iso_cur = 0; sp_ready = 0; sp_seq = 0; sp_erdy_due = 0; iso_more = 0; iso_two = 0; iso_left = 0; iso_p = 0; iso_nseq = 0;
    fault1_done = 0; fault2_done = 0; fault3_done = 0; fault4_done = 0; fault5_done = 0; ever_u0 = 0;
    tx_linkfn = 0; tx_ts_bad = 0; tx_dpp_len = 0; tx_dpp_crc = 0; lcq_n = 0; ux_kind = 0; n_ts2 = 0;
    ev_hp = 0; ev_lc = 0; ev_dpp = 0; rx_dpp_end_ok = 0; ts_seen_any = 0; ts_consec = 0; first_seen = 0; after_first = 0; idle_consec = 0;
    lf_ph = 0; lf_tx_n = 0; lf_rx_n = 0; lf_rx_len = 0; lf_sent_at_first = 0; lf_rx_prev = 0; tseq_n = 0; ux_exit_len = 0; ux_t = 0; lfps_now = 0;
    ever_poll_ok = 0; comp_ping = 0; o_toz = 0; to_hit = 0; fault44_done = 0; comp_idx = 0; comp_n = 0; comp_sc = 0; comp_per = 0; comp_rc = 0; comp_nxt = 0; to_ph = 0; n_timeouts = 0; tx_ones_zeros = 1'b0; l_lock2b = 0; l_txei1 = 1; l_ctl1 = 0; l_blk_n1 = 0; lau_at = 0; lau_ux = 0; fault75_done = 0;
    tx_seq = 0; rx_seq = 0; nb_inflight = 0; nb_left = 0; nb_ack = 0; nb_started = 0; plain_mode = 0; plain_tx = 0; neg_rxb = 0; n_fallbacks = 0; fault_poll_done = 0; fb_lvl = 0; ldm_n = 0; ldm_next = 0; ldm_seq = 0; out_seq = 0; out_valid = 0; out_has_dpp = 0; out_resent = 0; out_taken = 0; need_tx = 0; dpp_follow = 0; tx_pend = 0;
    ncred = 4; remote_credit = 0; local_free = 4; hp_fail = 0; tx_cred_idx = 0; rx_cred_idx = 0; got_adv = 0; got_cred = 0; rx_bad = 0; want_rec = 0;
    rx_act_t = 0; last_tx_t = 0; pend_t = 0; pm_state = 0; pm_ux = 0; pm_t = 0; lc_info = 0; lcw_w = 0; q_rd = 0; q_wr = 0; q_n = 0; p_i = 0;
    out_dw0 = 0; out_dw1 = 0; out_dw2 = 0; lc_lo = 0; lc_hi = 0; ts_last_lf = 0; ts_last_two = 0; rx_dpp_n = 0;
    traffic_t = 0; lb_ready_t = 0; pend_go_ux = 0; pend_go = 0; func_wake_en = 0; wake_init = 0; exit_peer_seen = 0; wake_notif_pend = 0; dev_pm_done = 0; u1_en = 0; u2_en = 0; stuck_rec = 0; tx_scr_off = 0; rx_scr_off = 0; rx_scr_off1 = 0;
    fault6_done = 0; fault7_done = 0; fault8_done = 0; fault9_done = 0; fault10_done = 0;
    hot_sent = 0; hot_clean_seen = 0; hot_clean_sent = 0; warm_armed = 1;
    g2 = 0; o_rate = 0; o_sb = 0; o_dv = 1; o_sh = 4'b0011; skp_int = 354; smask = 7; t_scr = G2_SEED; r_scr = G2_SEED; blk_pos = 0; u_ch0 = U_NONE; u_ch1 = U_NONE;
    tx_dc = 0; tx_bal = 0; ts_since_sync = 32; tseq_since_sync = 16384; sds_sent = 0; tx_abort = 0; rep_len = 0; rg_idx = 0; rg_kind = 0; rg_ctl = 0;
    dpp_len = 0; dpp_need = 0; dpp_known = 0; rxh_dph = 0; lf_rx_start = 0; lf_idle_len = 0; lfps_thr = 150; ng = 0; sg_h = 0; sg_t = 0; sg_cnt = 0; sg_left = 0; sg_tagnow = 0;
    neg_msgs = 0; hold_t = 0; ph_pend = 0; sg_cur_on = 0; end_scd_due = 0; lbpm_open = 0; cap_g2 = 0; cap_x2 = 0; hold_on = 0; own_q_on = 0; rate_wait = 0; warm_ph = 0; sc_win = 0; sc_n = 0; sc_since = 0; sc_prev = -1;
    scd1c = 0; scd2c = 0; scd_tx_units = 0; scd_tx_after_rx = 0; scd2_tx_after_rx = 0; lb_n = 0; lb_acc = 0; lb_synced = 0; pm_rx_match = 0; pm_tx_after = 0; cfg_rx_run = 0; cfg_tx_after = 0; cfg_extra = 0;
    remote_credit1 = 0; local_free1 = 4; tx_cred_idx1 = 0; rx_cred_idx1 = 0; got_cred1 = 0;
    t_scr1 = G2_SEED1; r_scr1 = G2_SEED1; tx_dc1 = 0; tx_bal1 = 0; rg_ctl1 = 0; rg_idx1 = 0; rg_kind1 = 0; hb_n = 0; hdr_left = 0; x_sb1 = 0; x_sh1 = 4'b0011;
    fb_pend = 0; pol0 = 0; pol1 = 0; soft_err = 0; x2_on = 0; x2_pwr = 0; rx_aligned = 0; rx_in_os = 0; w2_unit = 0; o_txdet_prev = 0; t_lfsr1 = (fault == 7'd88) ? 16'hffff : 16'h8000; skp_nth = 0; idle_nth = 0; lf1_n = 0; x_d1 = 0; x_k1 = 0; o_pd1 = 4'd2; o_txei1 = 1; o_txdet1 = 0;
    x2_rx_reset();
    for (k_i = 0; k_i < 8; k_i = k_i + 1) dl1[k_i] = 15'h0200;
    fault25_done = 0; fault26_done = 0; fault27_done = 0; fault30_done = 0; fault31_done = 0; fault33_done = 0; fault34_done = 0; fault35_done = 0; fault20_done = 0; fault23_done = 0; fault24_done = 0; fault28_done = 0;
  end

  // ---- main sequential logic ----
  initial begin st_prev = -1; ng_prev = -1; dbg = $test$plusargs("DBG"); end
  always @(posedge pclk) begin
    cyc = cyc + 1;
    if (dbg && st != st_prev) begin $display("DBG cyc=%0d st %0d -> %0d pd=%0d ux=%0d", cyc, st_prev, st, o_pd, ux_kind); st_prev = st; end
    if (dbg && st == S_PNEG && ng != ng_prev) begin $display("DBG cyc=%0d neg ng %0d -> %0d scd=%0d/%0d units=%0d", cyc, ng_prev, ng, scd1c, scd2c, scd_tx_units); ng_prev = ng; end
    ev_hp = 0; ev_lc = 0; ev_dpp = 0;
    // hub (README 7.43): forwarder handshake, payload written by the forwarder, port status changes of the downstream port
    if (fw_done) fw_done_s = 1;
    if (fi_wr_en) begin tx_dpp[fi_wr_addr] = fi_wr_data; fi_crc = crc32_byte(fi_crc, fi_wr_data); tx_dpp_crc = rev32(~fi_crc); end
    if (fi_abort) fi_abort_s = 1'b1;
    if (HUB != 0) begin
      for (k_i = 0; k_i < NDP; k_i = k_i + 1) begin
        if (hub_conn[k_i] != hp_pconn[k_i] && !ps_rst[k_i]) pc_conn[k_i] = 1;   // the link of a port in the reset that a request started passes through Rx.Detect: no C_PORT_CONNECTION (README 7.48)
        if (hub_en[k_i] && !hp_pen[k_i] && !ps_rst[k_i]) pc_link[k_i] = 1;
        if (hub_rdone[k_i] && ps_rst[k_i]) begin ps_rst[k_i] = 0; if (ps_bh[k_i]) pc_bh[k_i] = 1; else pc_reset[k_i] = 1; ps_bh[k_i] = 0; end
      end
      hp_pconn = hub_conn; hp_pen = hub_en;
    end
    if (DSP != 0 && hub_hot) hot_pend = 1;
    if (DSP != 0 && hub_cmd_v && hub_cmd == 4'd1) begin u2lmp_pend = 1; u2lmp_val = hub_cmd_d; end
    if (DSP != 0 && hub_cmd_v && hub_cmd == 4'd2) warm_req = 1;
    if (DSP != 0 && hub_cmd_v && hub_cmd == 4'd7) ldm_u = hub_cmd_d;
    if (DSP != 0 && hub_cmd_v && hub_cmd == 4'd5) wake_hold = hub_cmd_d[0];
    if (DSP != 0 && hub_cmd_v && hub_cmd == 4'd3) begin wake_hold = 0; if (st == S_UX && ux_kind == 3) wake_go0 = 1; end   // the upstream link is awake again: complete the wake-up of this link (handshake as initiator when the partner's LFPS is over)
    if (HUB != 0 && hub_cmd_v && hub_cmd == 4'd6) rwake_req = 1;
    if (st != S_UX) wake_ev_sent = 0;
    if (DSP != 0 && hub_go_v) begin
      if (hub_go == 3'd0) wake_go0 = 1; else go_pend = hub_go;
    end
    if (DSP != 0 && itp_v) begin
      // Table 10-3: an ITP is queued for a downstream port in U0 or Recovery, silently discarded in the other states
      if (st == S_U0 || st == S_REC_ACT || st == S_REC_CFG || st == S_REC_IDLE) begin itp_pend = 1; itp_p_ts = itp_ts; itp_p_corr = itp_corr; itp_p_rxc = itp_rxc; end
    end
    rdone_o <= rdone_r; rdone_r = 0;
    if (lau_at != 0 && cyc >= lau_at && st == S_U0) begin
      lau_at = 0; push_lc(LC_LAU); pm_state = 1; pm_t = cyc; pm_ux = lau_ux;
    end
    lfps_now = !rx_elec_idle && !rx_valid;
    // Gen 1 lane polarity (6.4.2.1): in Polling.RxEQ the D10.2 symbols of the TSEQ ordered set arrive as D21.5 (B5h) on an inverted lane; the receiver inverts that lane (per lane in Gen 1x2,
    // 7.5.4.7.1 / 6.13.7), before TSEQ symbols 1..15 are used. Fault 67: the RTL does not (the training never completes).
    if (st == S_POLL_EQ && !g2 && fault != 7'd67) begin
      if (rx_valid && !rx_data_k && rx_data == 8'hB5) pol0 = 1;
      if (x2_on && rx_valid1 && !rx_data_k1 && rx_data1 == 8'hB5) pol1 = 1;
    end
    // Gen 2 lane polarity (6.4.2.2): the SYNC identifier arrives as FFh instead of 00h on an inverted lane (the block header of the inverted control block reads 0011b); the receiver
    // inverts that lane. SYNC precedes the first TSEQ and then every 16384th, and the first TS1 of Polling.Active; the first symbol of an inverted TSEQ (87h) reads 78h, which is used
    // too in case the first SYNC passed before the RTL was in Polling.RxEQ. Per lane at Gen 2x2 (7.5.4.7.1, 6.13.7). Fault 67: no correction.
    if (g2 && fault != 7'd67 && (st == S_POLL_EQ || st == S_POLL_ACT)) begin
      if (rx_valid && rx_start_block && (rx_data == 8'hFF || (st == S_POLL_EQ && rx_data == 8'h78))) pol0 = 1;
      if (x2_on && rx_valid1 && rx_start_block1 && (rx_data1 == 8'hFF || (st == S_POLL_EQ && rx_data1 == 8'h78))) pol1 = 1;
    end
    if (lfps_now) begin
      if (!lf_rx_prev) lf_rx_start = cyc;
      lf_rx_len = lf_rx_len + 1;
      lf_idle_len = 0;
    end else begin
      lf_idle_len = lf_idle_len + 1;
      if (lf_rx_prev && st == S_POLL_LFPS && lf_rx_len >= 100 && lf_rx_len <= 1500) begin
        if (lf_rx_n == 0) lf_sent_at_first = lf_tx_n;
        lf_rx_n = lf_rx_n + 1;
      end
      if (lf_rx_prev && st == S_PNEG) neg_burst(lf_rx_start, lf_rx_len);
      if (dbg && lf_rx_prev && st == S_COMP) $display("DBG cyc=%0d compliance burst of %0d cycles (pattern %0d)", cyc, lf_rx_len, comp_idx);
      if (lf_rx_prev && st == S_COMP && lf_rx_len >= 10 && lf_rx_len <= 150) comp_ping = 1;   // Ping.LFPS (40..200 ns = 20..100 cycles; margins for the PHY's reflection)
      lf_rx_len = 0;
    end
    lf_rx_prev = lfps_now;
    // Ping.LFPS on lane 1 (6.13.9: the pattern advances "upon receiving a Ping.LFPS on either lane"); fault 87: the port ignores them
    lfps1_now = c_x2 && st == S_COMP && !rx_elec_idle1 && !rx_valid1;
    if (lfps1_now) lf1_len = lf1_len + 1;
    else begin
      if (lf1_prev && st == S_COMP && lf1_len >= 10 && lf1_len <= 150 && fault != 7'd87) comp_ping = 1;
      lf1_len = 0;
    end
    lf1_prev = lfps1_now;
    if (x2_on && g2) x2g2_rx_cycle();
    else if (x2_on) x2_rx_cycle();
    else if (st == S_LOOP) rp_st = 0;
    else if (rx_valid) begin
      if (g2) rx_symbol2(rx_data, rx_start_block, rx_sync_header);
      else rx_symbol(rx_data_k, rx_data);
    end else rp_st = 0;
    if (ev_dpp) begin act_r = 1; on_dpp_event(); end
    if (!lfps_now) warm_armed = 1;
    else if (WARM_DET != 0 && warm_armed && lf_rx_len >= ((fault == 6'd13) ? WARM_DET * 8 : (fault == 7'd76) ? (g2 ? WARM_DET * 3 : WARM_DET * 3 / 2) : WARM_DET)
             && (st == S_POLL_LFPS || st == S_COMP || st == S_POLL_EQ || st == S_POLL_ACT || st == S_POLL_CFG || st == S_POLL_IDLE || st == S_U0
                 || st == S_REC_ACT || st == S_REC_CFG || st == S_REC_IDLE || st == S_HOT_ACT || st == S_HOT_EXIT)) begin
      // Warm Reset detected: reset the function and the port configuration, answer with LFPS (P0), then Rx.Detect
      warm_armed = 0; if (HUB != 0) ev_warm_r = 1;
      reset_function();
      ever_u0 = 0; dev_pm_done = 0; u1_en = 0; u2_en = 0; pm_state = 0; want_rec = 0;
      st = S_WARM; t_st = cyc; u_len = 0; u_idx = 0; pd_wait = 0; warm_ph = 0; rate_wait = 0; u_ch0 = U_NONE; u_ch1 = U_NONE;
    end
    if (DSP != 0 && warm_req) begin
      // BH_PORT_RESET / a Warm Reset on the hub's upstream link (10.3.1.6): this downstream port sends the Warm Reset LFPS (WARM_TX cycles) from U0 / Recovery / Hot Reset, then Rx.Detect and the whole
      // bring-up again; the hub's controller learns of the end (rdone_o) when the link is back in U0. A port in another state (U1 / U2 / U3 power down, training) ignores the request.
      warm_req = 0;
      if (st == S_U0 || st == S_REC_ACT || st == S_REC_CFG || st == S_REC_IDLE || st == S_HOT_ACT || st == S_HOT_EXIT) begin
        reset_function();
        ever_u0 = 0; dev_pm_done = 0; u1_en = 0; u2_en = 0; pm_state = 0; want_rec = 0; go_pend = 0; hot_pend = 0; hot_init = 0;
        st = S_WARM; t_st = cyc; u_len = 0; u_idx = 0; pd_wait = 0; warm_ph = 0; rate_wait = 0; u_ch0 = U_NONE; u_ch1 = U_NONE; warm_tx = 1; warm_init = 1;
      end
    end
    // Polling timeouts (7.5.4, Table 7-12): Polling.LFPS 360 ms, Polling.Active / Configuration 12 ms, Polling.Idle 2 ms. The very first Polling.LFPS attempt after power-on that times
    // out enters Compliance Mode (7.5.4.3.2, Gen 1 only); every other timeout returns to Rx.Detect. Faults: 40 no Polling.LFPS timeout, 42 Compliance Mode after a quarter of the timer.
    to_hit = 1'b0;
    if ((st == S_POLL_LFPS || st == S_PNEG) && fault != 6'd40 && cyc - t_st >= ((fault == 6'd42 && !ever_poll_ok) ? POLL_TO / 4 : POLL_TO)) to_hit = 1'b1;
    if ((st == S_POLL_ACT || st == S_POLL_CFG) && cyc - t_st >= (x2_on ? 2 * ACT_TO : ACT_TO) && fault != 6'd48) to_hit = 1'b1;   // x2 operation: 24 ms (Table 7-12)   // fault 48: no Polling.Active timer (and the port stays deaf, below)
    if (st == S_POLL_IDLE && cyc - t_st >= ACT_TO / 6) to_hit = 1'b1;
    if (to_hit) begin
      n_timeouts = n_timeouts + 1;
      u_len = 0; u_idx = 0; u_ch0 = U_NONE; u_ch1 = U_NONE; pd_wait = 0; rate_wait = 0; warm_ph = 0; to_ph = 0;
      if ((st == S_POLL_LFPS || st == S_PNEG) && !ever_poll_ok && !g2 && DSP == 0) begin
        st = S_COMP; t_st = cyc; comp_idx = 0; comp_n = 0; comp_sc = 0; comp_per = 0; comp_rc = 0; comp_ping = 0; t_lfsr = 16'hffff; t_lfsr1 = (fault == 7'd88) ? 16'hffff : 16'h8000; t_scr1 = G2_SEED1; sg_h = 0; sg_t = 0; sg_cnt = 0; sg_left = 0;
        c_x2 = (X2 != 0 && NEG != 0);   // an x2 capable port sends the patterns on both lanes (6.13.9)
      end else begin
        // Table 7-15: a Gen 2x2 port that fails its training (Polling.Active / Configuration / Idle) goes back to 5 GT/s and to Polling.PortMatch announcing Gen 2x1
        if (FB != 0 && NEG != 0 && (st == S_POLL_ACT || st == S_POLL_CFG || st == S_POLL_IDLE)
            && ((g2 && x2_on) || (g2 && !x2_on && fb_lvl == 1 && X2 != 0) || (!g2 && x2_on && fb_lvl == 2))) fb_pend = 1;
        st = S_TO; t_st = cyc;
      end
    end
    o_toz = 1'b0;
    tx_data <= 8'h00;
    tx_data_k <= 1'b0;
    x_d1 = 8'h00;
    x_k1 = 1'b0;
    x_sb1 = 1'b0;
    x_sh1 = 4'b0011;
    tx_start_block <= 1'b0;
    tx_sync_header <= 4'b0011;
    tx_data_valid <= 1'b1;
    if (ESS != 0) ess_ev();
    case (st)
      S_RST: begin
        o_rst = (cyc >= 16);
        o_pd = 4'd2; o_txei = 1; o_txdet = 0; o_term = 1;
        if (cyc >= 40 && (DSP == 0 || hub_pen[0])) begin
          if (ESS != 0) begin st = S_DIS; t_st = cyc; dis_cnt = 1; dis_ph = 0; end   // power-on with VBUS not valid: eSS.Disabled (tDisabledCount 1)
          else begin st = S_RXD_A; t_st = cyc; det_state = 0; end
        end
      end
      S_DIS: begin
        // eSS.Disabled (7.5.1): receiver termination removed, PowerDown P3 (defined here: the PHY is off), no LFPS, no detection; Rx.Detect starts when PowerDown leaves P3
        o_txei = 1; o_txdet = 0;
        case (dis_ph)
          0: begin o_term = 0; o_pd = 4'd3; dis_ph = 1; end
          1: if (phy_status) dis_ph = 2;
          2: begin
            if (fault == 7'd121 && cyc - t_st > 4000) ess_go = 1;
            if (ess_go) begin
              if (fault == 7'd122 && ess_dly < 1500) ess_dly = ess_dly + 1;
              else begin ess_go = 0; ess_dly = 0; o_term = 1; o_pd = 4'd2; dis_ph = 3; end
            end
          end
          default: if (phy_status) begin dis_ph = 0; ess_exits = ess_exits + 1; st = S_RXD_Q; t_st = cyc; end
        endcase
      end
      S_RXD_Q: begin
        x2_on = 0; x2_pwr = 0; pol0 = 0; pol1 = 0;
        o_txei = 1; o_txdet = 0;
        if (cyc - t_st >= QUIET) begin st = S_RXD_A; t_st = cyc; det_state = 0; end
      end
      S_RXD_A: begin
        o_txei = 1;
        case (det_state)
          0: begin o_txdet = 1; det_state = 1; end
          1: if (phy_status) begin
               o_txdet = 0;
               det_state = (rx_status == 3'b011) ? 3 : 4;
             end
          3: begin o_pd = 4'd0; det_state = 5; end
          4: begin st = S_RXD_Q; t_st = cyc; end
          5: if (phy_status) begin
               lf_tx_n = 0; lf_rx_n = 0; lf_sent_at_first = 0; lf_ph = 0;
               if (NEG != 0) begin neg_init(); go_state(S_PNEG); end
               else go_state(S_POLL_LFPS);
             end
          default: ;
        endcase
      end
      S_PNEG: neg_cycle();
      S_TO: begin
        // a polling timer expired: back to Rx.Detect (P2; at 10 GT/s the rate returns to 5 GT/s first, as after a Warm Reset)
        o_txei = 1; o_txdet = 0;
        if (to_ph == 0) begin
          // P2 only when the receiver is idle too (PIPE rule U3-PIPE-3): the partner's training sets end with its own timer
          if (!rx_elec_idle || (x2_pwr && !rx_elec_idle1)) begin end
          else if (g2) begin o_rate = 4'd0; rate_wait = 1; to_ph = 1; end
          else if (fb_pend) begin
            // Gen 1x2 -> Gen 1x1: no rate change, straight to Polling.PortMatch
            fb_pend = 0; to_ph = 0;
            do_fallback();
            o_txei = 1; o_txdet = 0;
          end
          else begin o_pd = 4'd2; pd_wait = 1; to_ph = 2; end
        end else if (to_ph == 1) begin
          if (rate_wait && phy_status) begin
            rate_wait = 0; g2 = 0; skp_int = 354; smask = 7;
            if (fb_pend) begin
              // Polling.PortMatch with the next capability (Gen 2x1: the Configuration Lane only, lane 1 is idle)
              fb_pend = 0; to_ph = 0;
              do_fallback();   // lane 1 stays in P0 (idle): the Rate pin is shared, so lane 1 must be in P0 for the rate change back to 10 GT/s too
              o_txei = 1; o_txdet = 0;
            end else begin o_pd = 4'd2; pd_wait = 1; to_ph = 2; end
          end
        end else if (pd_wait && phy_status) begin
          pd_wait = 0; to_ph = 0;
          st = S_RXD_Q; t_st = cyc;
        end
      end
      S_COMP: begin
        // Compliance Mode (7.5.5, Table 6-14): the patterns CP0..CP8 at 5 GT/s, then (a Gen 2 capable port: 7.5.5.1 sends the first pattern again only after the final one) CP9..CP16 at
        // 10 GT/s, the next one upon each Ping.LFPS (6.4.4); no SKP ordered sets. CP9 is the SYNC ordered set and then 65,520 symbols of scrambled 00h (the 23-bit scrambler reseeded
        // after the SYNC); CP10..CP16 are not 128b/132b encoded: TxOnesZeros with the pattern number on TxData (README 7.10, defined here). The rate changes with the transmitter in
        // electrical idle. Faults: 43 a SKP in CP1 (U3-Q1), 44 the pattern skips CP2 on a Ping (U3-Q2), 45 the pattern advances by itself (U3-Q2), 71 one scrambled symbol of CP9 is
        // wrong (U3-Q1), 72 CP10 is skipped (U3-Q2), 73 CP9 sends its SYNC ordered set only once (U3-Q1)
        o_txei = 0; o_txdet = 0;
        if (comp_rc != 0) begin
          o_txei = 1;
          if (comp_rc == 1) begin o_rate = (comp_idx == 0) ? 4'd0 : 4'd1; comp_rc = 2; end
          else if (phy_status) begin
            comp_rc = 0; g2 = (comp_idx != 0); skp_int = g2 ? 640 : 354; smask = g2 ? 15 : 7;
            comp_n = 0; comp_sc = 0; comp_per = 0; t_scr = G2_SEED; t_lfsr = 16'hffff; t_scr1 = G2_SEED1; t_lfsr1 = (fault == 7'd88) ? 16'hffff : 16'h8000;
          end
        end else if (c_x2 && cyc - t_st < 40) begin
          o_txei = 1;   // lane 1 comes out of P2 first (its PhyStatus), then both lanes send
        end else begin
          if (comp_ping || (fault == 7'd45 && comp_idx == 1 && comp_n == 5000)) begin
            comp_ping = 0;
            comp_nxt = (comp_idx == COMP_MAX) ? 0 : comp_idx + 1;
            if (fault == 7'd44 && !fault44_done && comp_idx == 1) begin fault44_done = 1; comp_nxt = comp_idx + 2; end
            if (fault == 7'd72 && !fault44_done && comp_idx == 9) begin fault44_done = 1; comp_nxt = comp_idx + 2; end
            comp_idx = comp_nxt;
            comp_n = 0; comp_sc = 0; comp_per = 0; t_lfsr = 16'hffff; t_scr = G2_SEED; t_lfsr1 = (fault == 7'd88) ? 16'hffff : 16'h8000; t_scr1 = G2_SEED1;
            if ((comp_idx == 9 && !g2) || (comp_idx == 0 && g2)) begin comp_rc = 1; o_txei = 1; end
          end
          if (comp_rc == 0) begin
            case (comp_idx)
              0: begin tx_data <= 8'h00 ^ lfsr_mask(t_lfsr); t_lfsr = lfsr_adv(t_lfsr); end
              1: begin
                if (fault == 7'd43 && comp_n == 100) begin tx_data <= K_SKP; tx_data_k <= 1'b1; end
                else tx_data <= 8'h4A;
              end
              2: tx_data <= 8'h78;
              3: begin tx_data <= K_COM; tx_data_k <= 1'b1; end
              4: begin o_txei = 1; o_txdet = ((comp_n % 5000) < 500); end
              5, 6: begin tx_data <= 8'hFC; tx_data_k <= 1'b1; end
              7, 8: begin o_toz = 1'b1; tx_data <= 8'h00; end
              9: begin
                // CP9 (Table 6-15): symbols 0..15 the SYNC ordered set, 16..65535 scrambled 00h; the pattern repeats every 65,536 symbols
                tx_start_block <= (comp_sc % 16) == 0;
                x_sb1 = (comp_sc % 16) == 0;
                if (comp_sc < 16) begin x_d1 = (comp_sc % 2 == 0) ? 8'h00 : 8'hFF; x_sh1 = 4'b1100; if (comp_sc == 15) t_scr1 = (fault == 7'd89) ? G2_SEED : G2_SEED1; end   // lane 1: its own scrambler seed 0607BBh (6.13.5)
                else begin x_d1 = 8'h00 ^ scr2_mask(t_scr1); t_scr1 = scr2_adv8(t_scr1); end
                if (comp_sc < 16 && !(fault == 7'd73 && comp_per > 0)) begin
                  tx_data <= (comp_sc % 2 == 0) ? 8'h00 : 8'hFF; tx_sync_header <= 4'b1100;
                  if (comp_sc == 15) t_scr = G2_SEED;
                end else begin
                  tx_data <= 8'h00 ^ scr2_mask(t_scr) ^ ((fault == 7'd71 && comp_per == 0 && comp_sc == 3000) ? 8'h01 : 8'h00);
                  t_scr = scr2_adv8(t_scr); tx_sync_header <= 4'b0011;
                end
                comp_sc = comp_sc + 1;
                if (comp_sc == 65536) begin comp_sc = 0; comp_per = comp_per + 1; end
              end
              default: begin o_toz = 1'b1; tx_data <= comp_idx[7:0]; x_d1 = (fault == 7'd96 && comp_idx > 10) ? (comp_idx[7:0] - 8'd1) : comp_idx[7:0]; end   // fault 96: lane 1 sends the pattern before the due one (CP11 .. CP16): U3-Q2 on lane 1 alone (README 7.46)
            endcase
            if (c_x2) case (comp_idx)
              0: begin x_d1 = lfsr_mask(t_lfsr1); t_lfsr1 = lfsr_adv(t_lfsr1); end   // CP0 of lane 1: the LFSR of lane 1 (seed 8000h)
              1: x_d1 = 8'h4A;
              2: x_d1 = 8'h78;
              3: begin x_d1 = K_COM; x_k1 = 1'b1; end
              5, 6: begin x_d1 = 8'hFC; x_k1 = 1'b1; end
              default: begin end
            endcase
          end
        end
        comp_n = comp_n + 1;
      end
      S_POLL_LFPS: begin
        o_txei = 1;
        o_txdet = (lf_ph < 500);
        if (lf_ph == 500) lf_tx_n = lf_tx_n + 1;
        lf_ph = lf_ph + 1;
        if (lf_ph >= 5000) lf_ph = 0;
        if (lf_tx_n >= 16 && lf_rx_n >= 2 && lf_tx_n >= lf_sent_at_first + 4 && lf_ph > 500) begin
          o_txdet = 0;
          tseq_n = 0;
          go_state(S_POLL_EQ);
          o_txei = 0;
          emit(U_TSEQ);
          tseq_n = 1;
        end
      end
      S_POLL_EQ: begin
        o_txei = 0; o_txdet = 0;
        if (u_idx >= u_len && tseq_n >= TSEQ_SETS) begin
          go_state(S_POLL_ACT); skp_y = 0;
          emit(U_TS1);
        end else if (u_idx >= u_len && g2 && fault == 6'd26 && (tseq_n == 8 || tseq_n == 10) && ph_pend != tseq_n) begin
          // fault 26: a SKP ordered set after TSEQ 8 and after TSEQ 10 (at most one per 128 TSEQ is allowed)
          ph_pend = tseq_n;
          emit(U_SKP);
        end else begin
          if (u_idx >= u_len) tseq_n = tseq_n + 1;
          emit(U_TSEQ);
        end
      end
      S_POLL_ACT: begin
        o_txei = 0; o_txdet = 0;
        tx_linkfn = 0;
        if (u_idx >= u_len && ts_consec >= 8 && !((fault == 6'd47 && n_timeouts == 0) || fault == 6'd48)) begin   // faults 47 / 48: the port does not see the partner's TS1 (the first attempt / always)
          go_state(S_POLL_CFG);
          emit(U_TS2);
        end else if (u_idx >= u_len && skp_y >= skp_int) begin skp_y = skp_y - skp_int; emit(U_SKP); end
        else emit(U_TS1);
      end
      S_POLL_CFG: begin
        o_txei = 0;
        tx_linkfn = (LOOP_M != 0 && !m_done) ? 8'h04 : 8'h00;   // the loopback master asserts the Loopback bit (b2 of the TS2 link function, 7.5.4.9)
        if (u_idx >= u_len && ts_consec >= 8 && after_first >= 16) begin
          go_state(S_POLL_IDLE);
          if (g2) begin sds_sent = 1; emit(U_SDS); end else emit(U_IDLE);
        end else if (u_idx >= u_len && skp_y >= skp_int) begin skp_y = skp_y - skp_int; emit(U_SKP); end
        else begin
          if (u_idx >= u_len) begin
            n_ts2 = n_ts2 + 1;
            tx_ts_bad = (fault == 6'd5 && n_ts2 == 2 && !fault5_done);
            if (tx_ts_bad) fault5_done = 1;
            if (first_seen) after_first = after_first + 1;
          end
          emit(U_TS2);
        end
      end
      S_POLL_IDLE, S_REC_IDLE, S_HOT_EXIT: begin
        o_txei = 0;
        if (u_idx >= u_len && idle_consec >= 8 && after_first >= 16 && !((st == S_POLL_IDLE || st == S_REC_IDLE) && ts_last_lf[2] && !ts_last_lf[0] && cyc - t_st < LOOP_LATE) && !(st == S_HOT_EXIT && HUB != 0 && hub_hold)) begin
          if (st == S_HOT_EXIT) begin
            reset_function();
            enter_u0(0);
            if (hot_init) begin hot_init = 0; rdone_r = 1; end
            emit_u0();
          end else if (st == S_POLL_IDLE && LOOP_M != 0 && !m_done) begin
            // directed to be the loopback master (7.5.4.10.2): Loopback.Active, BRST probes until one comes back
            st = S_LOOPM; t_st = cyc; u_len = 0; u_idx = 0; u_ch0 = U_NONE; u_ch1 = U_NONE;
            o_txei = 0; emit(U_IDLE);   // the idle symbol of this clock (the first symbol of Loopback.Active follows)
            m_seq = 0; m_cmd = 0; m_cnt = 0; m_y = 0; m_ph = 0; m_skp = 0; m_kc = 0; m_dc = 0; m_bcnt = 0; m_berc = 0; m_wait = 0; m_nb = 0; m_probes = 0;
            m_sync = 0; m_pc = 0; m_atomic = 0; m_lfsr = 16'hffff; m_com_sent = 0; gm_cnt = 0; gm_idx = 0; gm_kind = 0; gm_y = 0;
          end else if ((st == S_POLL_IDLE || st == S_REC_IDLE) && ts_last_lf[2] && !ts_last_lf[0]) begin
            // the TS2 ordered sets of the Configuration substate (Polling or Recovery, 7.5.10.5.2) carried the Loopback bit: this port is the loopback slave (7.5.4.10.2, 7.5.11)
            st = S_LOOP; t_st = cyc; u_len = 0; u_idx = 0; u_ch0 = U_NONE; u_ch1 = U_NONE;
            o_txei = 1;   // no symbol this clock (the data is ignored): electrical idle until the first symbol to retransmit
            l_ec = 0; l_berc_ec = 0; l_bert = 0; l_pend_com = 0; l_lock = 0; l_berc_i = 0; l_lfsr = 16'hffff; l_bdat = 0; l_bcnt = 0; l_brst = 0;
            l_lock2 = 0; l_lock2b = 0; l_txei1 = 1; l_blk_n = 0; l_blk_n1 = 0;
            lf_n = 0; lf_h = 0; lf_t = 0; sk_n = 0; sk_os = 0; sk_act = 0; lf_pre = 0;
            for (di = 0; di < 2; di = di + 1) begin gfl_n[di] = 0; gfl_h[di] = 0; gfl_t[di] = 0; gfl_ex[di] = 0; gfl_act[di] = 0; gfl_os[di] = 0; gfl_go[di] = 0; gfl_f[di] = 0; end
          end else if ((ts_last_lf[0] || (hot_init && st == S_REC_IDLE)) && ever_u0) begin
            // the TS2 ordered sets of the Configuration substate carried the Reset bit (or this downstream port initiated the Hot Reset): Hot Reset (7.5.12)
            hot_sent = 0; hot_clean_seen = 0; hot_clean_sent = 0;
            if (HUB != 0 && !hot_init) ev_hot_r = 1;   // README 7.48: the hub's upstream link is reset: the hub resets its downstream links too (10.3.1.6)
            go_state(S_HOT_ACT);
            tx_linkfn = 8'h01;
            emit(U_TS2);
            hot_sent = 1;
          end else begin
            enter_u0(st == S_REC_IDLE);
            emit_u0();
          end
        end else if (u_idx >= u_len && skp_y >= skp_int && !(g2 && u_type == U_SDS)) begin skp_y = skp_y - skp_int; emit(U_SKP); end   // no ordered set directly after the SDS (U3-G5)
        else if (u_idx >= u_len && g2 && !sds_sent) begin sds_sent = 1; emit(U_SDS); end
        else begin
          if (u_idx >= u_len && first_seen) after_first = after_first + 1;
          emit(U_IDLE);
        end
      end
      S_HOT_ACT: begin
        o_txei = 0; o_txdet = 0;
        if (u_idx >= u_len && hot_sent >= 16 && hot_clean_seen >= 2 && hot_clean_sent >= 4) begin
          go_state(S_HOT_EXIT);
          if (g2) begin sds_sent = 1; emit(U_SDS); end else emit(U_IDLE);
        end else if (u_idx >= u_len && skp_y >= skp_int) begin skp_y = skp_y - skp_int; emit(U_SKP); end
        else begin
          if (u_idx >= u_len) begin
            // TS2 ordered sets with the Reset bit while the reset is performed, then without (fault 12: only four with)
            tx_linkfn = (hot_sent < ((fault == 6'd12) ? 4 : 18)) ? 8'h01 : 8'h00;
            hot_sent = hot_sent + 1;
            if (hot_clean_seen > 0 && tx_linkfn == 8'h00) hot_clean_sent = hot_clean_sent + 1;
          end
          emit(U_TS2);
        end
      end
      S_WARM: begin
        // Warm Reset: keep asserting LFPS until the downstream LFPS ends, then Rx.Detect (6.9.3)
        o_txei = 1; o_txdet = !pd_wait && !warm_ph && (!warm_tx || cyc - t_st < WARM_TX);
        if (!pd_wait && !warm_ph && !lfps_now && cyc - t_st > 8 && (!warm_tx || cyc - t_st >= WARM_TX)) begin
          o_txdet = 0; warm_tx = 0;
          if (g2) begin o_rate = 4'd0; rate_wait = 1; warm_ph = 1; end
          else begin o_pd = 4'd2; pd_wait = 1; end
        end else if (warm_ph) begin
          o_txdet = 0;
          if (rate_wait && phy_status) begin
            // back at 5 GT/s: the Warm Reset returns the port to Rx.Detect at Gen 1 (a new negotiation follows)
            rate_wait = 0; warm_ph = 0; g2 = 0; skp_int = 354; smask = 7; o_pd = 4'd2; pd_wait = 1;
          end
        end else if (pd_wait && phy_status) begin
          pd_wait = 0;
          st = S_RXD_Q; t_st = cyc;
        end
      end
      S_REC_ACT: begin
        o_txei = stuck_rec; o_txdet = 0;
        tx_linkfn = 0;
        if (stuck_rec) begin end
        else if (u_idx >= u_len && ts_consec >= 8) begin
          go_state(S_REC_CFG);
          emit(U_TS2);
        end else if (u_idx >= u_len && skp_y >= skp_int) begin skp_y = skp_y - skp_int; emit(U_SKP); end
        else emit(U_TS1);
      end
      S_REC_CFG: begin
        o_txei = 0;
        tx_linkfn = hot_init ? 8'h01 : 8'h00;   // a downstream port that initiates a Hot Reset (PORT_RESET, 10.3.1.6) sets the Reset bit in its Recovery.Configuration TS2 (7.5.12)
        if (u_idx >= u_len && ts_consec >= 8 && after_first >= 16) begin
          go_state(S_REC_IDLE);
          if (g2) begin sds_sent = 1; emit(U_SDS); end else emit(U_IDLE);
        end else if (u_idx >= u_len && skp_y >= skp_int) begin skp_y = skp_y - skp_int; emit(U_SKP); end
        else begin
          if (u_idx >= u_len && first_seen) after_first = after_first + 1;
          emit(U_TS2);
        end
      end
      S_U0: begin
        o_txei = 0; o_txdet = 0;
        if (ev_lc) on_lc();
        if (ev_hp) on_hp();
        if (dbg && HUB != 0 && q_n > 0 && cyc % 500 == 0) $display("DBG %m stuck? cyc=%0d q_n=%0d rdy=%0d fwd=%0d dp=%0d tx_pend=%0d out_valid=%0d got_adv=%0d fw_wait=%0d nb=%0d", cyc, q_n, q_ready[q_rd], q_fwd[q_rd], q_dp[q_rd], tx_pend, out_valid, got_adv, fw_wait, nb_inflight);
        if (dbg && fi_valid && (tx_pend || out_valid)) $display("DBG %m fi_valid ignored cyc=%0d tx_pend=%0d out_valid=%0d", cyc, tx_pend, out_valid);
        if (fi_valid && !tx_pend && !out_valid) begin
          // a packet the other port received for this one: sent with its own sequence number and credits; DF / Hub Depth as the forwarder gives them (fault 92: Hub Depth 1 without DF, U3-S8)
          out_dw0 = fi_hdr[31:0]; out_dw1 = fi_hdr[63:32]; out_dw2 = fi_hdr[95:64];
          out_has_dpp = (fi_hdr[4:0] == 5'b01000) && !fi_df;
          tx_dl = fi_dl;
          if (dbg) $display("DBG %m fi cyc=%0d dw0=%h len=%0d df=%0d depth=%0d", cyc, fi_hdr[31:0], fi_len, fi_df, fi_depth);
          tx_dpp_len = fi_len; fi_crc = 32'hffffffff; tx_dpp_crc = 32'h0; fi_abort_s = 1'b0;
          tx_df = (fault == 7'd92) ? 1'b0 : fi_df; tx_depth = (fault == 7'd92) ? 3'd1 : fi_depth;
          // fault 94: the ACK that ends a stream's Move Data (IN stream endpoint 2, NumP 0, PP 0) is forwarded with the Retry bit set (U3-S7 on the link below the hub)
          if (fault == 7'd94 && DSP != 0 && out_dw0[4:0] == 5'b00100 && out_dw1[3:0] == 4'd1 && out_dw1[11:8] == 4'd2 && out_dw1[7] && out_dw1[20:16] == 5'd0 && !out_dw2[27]) out_dw1[6] = 1'b1;
          if (dbg && DSP != 0) $display("DBG %m fi dw1=%h dw2=%h", out_dw1, out_dw2);
          tx_pend = 1;
        end
        if (DSP != 0 && hot_pend && u_idx >= u_len && !tx_pend && !out_valid && q_n == 0 && lcq_n == 0 && pm_state == 0 && cred_full(0)) begin hot_pend = 0; hot_init = 1; want_rec = 1; end
        if (u_idx >= u_len && want_rec) begin
          want_rec = 0;
          go_state(S_REC_ACT);
          skp_y = 0;
          emit(U_TS1);
        end else begin
          if (u_idx >= u_len) begin
            if (cyc - rx_act_t > 500000) want_rec = 1;
            if (out_valid && cyc - pend_t > 5000) want_rec = 1;
            if (wake_notif_pend && got_adv && got_cred && !tx_pend && !out_valid && q_n == 0 && pm_state == 0) begin
              // FUNCTION_WAKE device notification TP (Table 8-19): sub-type DEV_NOTIFICATION, type 1, interface 0
              wake_notif_pend = 0;
              out_dw0 = {dev_addr, 20'h0, 5'b00100};
              out_dw1 = 32'h0;
              out_dw1[3:0] = 4'd6; out_dw1[7:4] = 4'd1;
              out_dw2 = 32'h0;
              out_has_dpp = 0;
              tx_pend = 1;
            end else if (OTG != 0 && !otg_sent && configured && ((otg_en && cyc - otg_t >= 3000) || (otg_f == 3 && cyc - otg_cfg_t >= 100)) && got_adv && got_cred && !tx_pend && !out_valid && q_n == 0 && pm_state == 0) begin
              // HOST_ROLE_REQUEST, RSP Phase INITIATE (OTG3 5.5, Table 5-5: Notification Type 4 at 1:4, RSP Phase at 1:8, the rest reserved); fault 4 follows it with CONFIRM at once
              otg_sent = 1; otg_st = 1;
              out_dw0 = {dev_addr, 20'h0, 5'b00100}; out_dw1 = 32'h0; out_dw1[3:0] = 4'd6; out_dw1[7:4] = 4'd4; out_dw1[9:8] = 2'b01; if (otg_f == 2) out_dw1[12] = 1'b1;
              out_dw2 = 32'h0; out_has_dpp = 0; tx_pend = 1;
              if (otg_f == 4) begin otg_pend = 2; otg_t = cyc; end
            end else if (OTG != 0 && otg_pend == 2 && cyc - otg_t >= ((otg_f == 5) ? 7500 : (otg_f == 4) ? 100 : 2500) && got_adv && got_cred && !tx_pend && !out_valid && q_n == 0 && pm_state == 0) begin
              otg_pend = 0; otg_st = 2;
              out_dw0 = {dev_addr, 20'h0, 5'b00100}; out_dw1 = 32'h0; out_dw1[3:0] = 4'd6; out_dw1[7:4] = 4'd4; out_dw1[9:8] = 2'b10;
              out_dw2 = 32'h0; out_has_dpp = 0; tx_pend = 1;
            end else if (DSP != 0 && u2lmp_pend && !tx_pend && !out_valid && got_adv && got_cred && lcq_n == 0 && pm_state == 0) begin
              // PORT_U2_TIMEOUT: the port's link sends a U2 Inactivity Timeout LMP (8.4.3, subtype 2, the value in DW0 bits 9..16) to its link partner (10.16.2.10)
              u2lmp_pend = 0;
              queue_lmp(4'd2, {15'h0, u2lmp_val}, 32'h0);
            end else if (DSP != 0 && itp_pend && st == S_U0 && !tx_pend && !out_valid && got_adv && got_cred && lcq_n == 0) begin
              // the ITP regenerated for this downstream port (8.4.8.7): Delta (TxITP) = link delay (0, no LDM here) + Delta (RxITP) + (ITP Delay - wHubDelay) - Correction (RxITP) in units of 8 ns, the ITP
              // Delay being the time since its last symbol was received; marked delayed when it spent more than the fastest ITP of this port plus 8 ns (tPropagationDelayJitterLimit, 10.9.4.4.1).
              // Fault 100: the fields go on unchanged (U3-H5).
              itp_pend = 0;
              itp_wc = cyc - itp_p_rxc + HUB_PHY_CYC;   // the PIPE receive and transmit paths of the ports add a fixed latency between the line and the registers here (calibrated against the line measurement of U3-H5)
              if (dbg) $display("DBG %m itp wc=%0d min=%0d", itp_wc, itp_min_c);
              if (itp_wc < itp_min_c) itp_min_c = itp_wc;
              itp_d = itp_p_ts[26:14] + ldm_u + (itp_wc / 4) - WHUB_UNITS - itp_p_corr;
              if (fault == 7'd100) begin itp_delta = itp_p_ts[26:14]; itp_cor = itp_p_corr; end
              else if (itp_d < 0) begin itp_delta = 0; itp_cor = -itp_d; end
              else begin itp_delta = itp_d; itp_cor = 0; end
              if (itp_d < 7500 || fault == 7'd100) begin
                out_dw0 = {itp_delta[12:0], itp_p_ts[13:0], 5'b01100}; out_dw1 = {11'd0, itp_cor[13:0], 7'd0}; out_dw2 = 32'h0;
                out_has_dpp = 0; tx_df = 1'b0; tx_depth = 3'd0; tx_dl = (itp_wc > itp_min_c + 4); tx_pend = 1;
              end
            end else if (q_n > 0 && q_ready[q_rd] && ((!tx_pend && !out_valid) || q_fwd[q_rd])) begin proto_one(); if (HUB != 0 && fw_wait && q_n > 1) hub_ooo(); end
            else if (LDM != 0 && configured && ldm_n < LDM_MAX && cyc >= ldm_next && got_adv && got_cred && !tx_pend && !out_valid && q_n == 0 && lcq_n == 0 && pm_state == 0) begin
              // Link Delay Measurement Requester (8.4.8.3.1, Table 8-11): an LDM TS Request LMP (type 0), sequence number + 1 mod 4 per request; fault 82 repeats number 0 (U3-M2)
              queue_lmp(4'd7, {18'h0, (fault == 7'd82) ? 2'd0 : ldm_seq, 3'd0}, 32'h0); ldm_t1 = cyc;
              ldm_seq = ldm_seq + 2'd1; ldm_n = ldm_n + 1; ldm_next = cyc + LDM_GAP;
            end
            else if (!tx_pend && !out_valid && q_n == 0 && lcq_n == 0 && pm_state == 0) begin
              if (in_nrdy && (HUB != 0 ? (sc_map() != 8'h00 && fault != 7'd114) : (lb_cnt != 0 && cyc >= lb_ready_t))) begin
                in_nrdy = 0;
                queue_tp(4'd3, 1, 1, 1, 0, 0);
              end else if (out_nrdy && lb_cnt < 4) begin
                out_nrdy = 0;
                queue_tp(4'd3, 1, 0, 1, 0, 0);
              end
            end
          end
          emit_u0();
        end
      end
      S_UX_ENTER: begin
        u_ch0 = U_NONE; u_ch1 = U_NONE;
        // electrical idle first, then the PowerDown change (PIPE: TxElecIdle before leaving P0, receiver idle before P2)
        o_txei = 1; o_txdet = 0;
        if (!pd_wait && lfps_now && lf_rx_len >= (g2 ? 364 : 150)) begin
          // the host's exit LFPS arrived before the PHY left P0: answer at once (the link is logically in Ux)
          st = S_UX_EXIT; t_st = cyc;
          ux_exit_len = (ux_kind == 1) ? (g2 ? 1456 : 600) : (g2 ? 98200 : 40500);
        end else if (!pd_wait && cyc - t_st >= 4 && rx_elec_idle) begin
          o_pd = (ux_kind == 1) ? 4'd1 : (ux_kind == 2) ? 4'd2 : 4'd3;
          pd_wait = 1;
        end
        if (pd_wait && phy_status) begin
          pd_wait = 0;
          st = S_UX; t_st = cyc; ux_t = cyc;
        end
      end
      S_UX: begin
        o_txei = 1; o_txdet = 0;
        if (DSP != 0 && ux_kind == 3 && wake_hold && lfps_now && lf_rx_len >= 150) begin
          // remote wake from the device behind a hub whose upstream link is in U3 (10.10): the hub does not answer yet, it drives wake-up signaling upstream first; the event tells it
          if (!wake_ev_sent) begin ev_wake_r = 1; wake_ev_sent = 1; end
        end else if (!pd_wait && lfps_now && lf_rx_len >= (g2 ? 364 : 150)) begin
          // exit LFPS from the host: P0 first (LFPS and training are sent in P0), then answer
          o_pd = 4'd0; pd_wait = 1;
        end
        if (pd_wait && phy_status) begin
          pd_wait = 0;
          if (o_pd == 4'd0) begin
            st = S_UX_EXIT; t_st = cyc; exit_peer_seen = 0;
            ux_exit_len = (ux_kind == 1) ? ((fault == 6'd4 && !fault4_done) ? (g2 ? 485 : 200) : (g2 ? 1456 : 600)) : (wake_init && fault == 6'd8) ? (g2 ? 48485 : 20000) : (g2 ? 98200 : 40500);
            if (ux_kind == 1 && fault == 6'd4) fault4_done = 1;
          end
        end
        if (U2_TIMEOUT != 0 && ux_kind == 1 && cyc - ux_t >= U2_TIMEOUT && !pd_wait && !lfps_now) begin
          o_pd = 4'd2; pd_wait = 1; ux_kind = 2;
        end
        // device-initiated exit / wakeup: P0 first, then the LFPS handshake as initiator (7.2.4.2.7)
        if (!pd_wait && !lfps_now && !wake_init && o_pd != 4'd0) begin
          if ((DEV_WAKE != 0 && ux_kind != 3 && in_nrdy && lb_cnt != 0 && cyc >= lb_ready_t && (ux_kind != 1 || cyc - ux_t >= 1500))
              || (fault == 6'd7 && !fault7_done && DEV_WAKE != 0 && ux_kind == 1)) begin
            if (fault == 6'd7) fault7_done = 1;
            o_pd = 4'd0; pd_wait = 1; wake_init = 1;
          end else if (((DSP != 0 || HUB != 0) && hub_wake && ux_kind != 3) || (DSP != 0 && wake_go0)) begin
            // a hub that has a packet for this link (or the PORT_LINK_STATE U0 request) initiates the exit (7.2.4.2.7, 10.9.4.4.1: U0 entry within tDownLinkStateChange)
            wake_go0 = 0;
            o_pd = 4'd0; pd_wait = 1; wake_init = 1;
          end else if (HUB != 0 && rwake_req && ux_kind == 3 && func_wake_en) begin
            // a downstream port of the hub received remote wake while the upstream link is in U3: the hub drives wake-up signaling on its upstream port (10.10, tHubPropRemoteWakeUpstream)
            rwake_req = 0;
            o_pd = 4'd0; pd_wait = 1; wake_init = 1; wake_notif_pend = 1;
          end else if (U3_WAKE != 0 && ux_kind == 3 && (func_wake_en || fault == 6'd9) && cyc - ux_t >= U3_WAKE) begin
            o_pd = 4'd0; pd_wait = 1; wake_init = 1; wake_notif_pend = 1;
          end
        end
      end
      S_LOOP: begin
        // Loopback.Active, slave (7.5.11.3): retransmit one clock later (electrical idle while nothing arrives); the master's Loopback LFPS exit handshake (an LFPS burst) ends it
        o_txdet = 0;
        o_txei = !rx_valid;
        if (g2) begin
          // Gen 2 (6.8.4, 7.5.11.3.1): no BERT commands; every received block is retransmitted exactly as received (header bits and symbols, no correction, no scrambler), from the first
          // block start on (the transmitter starts on a block boundary); at Gen 2x2 per lane (7.5.11.2). Fault 70: one data symbol (the 3000th) is sent back altered.
          if (rx_valid && rx_start_block) begin l_lock2 = 1; l_ctl = (rx_sync_header == 4'b1100); end
          if (x2_on) begin
            // Gen 2x2 (7.5.11.2: per lane): lane 1 locks on its own first block start and sends back its own blocks
            if (rx_valid1 && rx_start_block1) begin l_lock2b = 1; l_ctl1 = (rx_sync_header1 == 4'b1100); end
            if (LOOP_SKP == 0 && fault != 7'd83 && fault != 7'd95) begin
              if (rx_valid1 && l_lock2b) begin x_d1 = rx_data1; x_sb1 = rx_start_block1; x_sh1 = rx_sync_header1; l_txei1 = 0;
                // fault 74: one data symbol of lane 1 (the 3000th) is sent back altered (U3-B6 on lane 1)
                if (fault == 7'd74 && !l_ctl1) begin l_blk_n1 = l_blk_n1 + 1; if (l_blk_n1 == 3000) x_d1 = rx_data1 ^ 8'h01; end
              end else l_txei1 = 1;
            end
          end
          if (LOOP_SKP != 0 || fault == 7'd83 || fault == 7'd95) begin
            // Gen 2 with clock tolerance compensation (6.8.4: "the receiver can either add 4 SKPs, remove 4 SKPs or make no adjustment"), per lane at Gen 2x2 (7.5.11.2): see gf_lane
            gf_lane(0, rx_valid && l_lock2, rx_data, rx_start_block, rx_sync_header);
            o_txei = gf_ei;
            if (gf_wr) begin tx_data <= gf_od; tx_start_block <= gf_osb; tx_sync_header <= gf_osh; end
            if (x2_on) begin
              gf_lane(1, rx_valid1 && l_lock2b, rx_data1, rx_start_block1, rx_sync_header1);
              l_txei1 = gf_ei;
              if (gf_wr) begin x_d1 = gf_od; x_sb1 = gf_osb; x_sh1 = gf_osh; end
            end
          end else
          if (rx_valid && l_lock2) begin
            tx_data <= rx_data; tx_start_block <= rx_start_block; tx_sync_header <= rx_sync_header;
            if (fault == 7'd70 && !l_ctl) begin
              l_blk_n = l_blk_n + 1;
              if (l_blk_n == 3000) tx_data <= rx_data ^ 8'h01;
            end
          end else o_txei = 1;
        end else if (x2_on) begin
          // Gen 1x2 (7.5.11.2: per lane, 8b domain, no BERT at x2, 7.5.11.3.1): each lane retransmits its own symbols one clock later from its own first COM; SKP as received. Faults 70 / 74:
          // the 3000th data symbol of lane 0 / lane 1 is sent back altered (U3-B6, the lane is named)
          if (rx_valid && rx_data_k && rx_data == K_COM) l_lock = 1;
          if (rx_valid1 && rx_data_k1 && rx_data1 == K_COM) l_lock2b = 1;
          if (rx_valid && l_lock) begin
            tx_data <= rx_data; tx_data_k <= rx_data_k;
            if (fault == 7'd70 && !rx_data_k) begin l_blk_n = l_blk_n + 1; if (l_blk_n == 3000) tx_data <= rx_data ^ 8'h01; end
          end else o_txei = 1;
          if (rx_valid1 && l_lock2b) begin
            x_d1 = rx_data1; x_k1 = rx_data_k1; l_txei1 = 0;
            if (fault == 7'd74 && !rx_data_k1) begin l_blk_n1 = l_blk_n1 + 1; if (l_blk_n1 == 3000) x_d1 = rx_data1 ^ 8'h01; end
          end else l_txei1 = 1;
        end else if (LOOP_SKP != 0 || fault == 7'd83) begin
          // Gen 1x1 with clock tolerance compensation: an elasticity buffer between the receiver and the transmitter, primed with two SKP ordered sets at the first COM. A received SKP
          // ordered set (two SKP symbols) is passed with one more SKP ordered set (LOOP_SKP 1), dropped (2) or both in turn (3); fault 83: one extra SKP symbol (an odd run, U3-B7)
          if (rx_valid) begin
            loop_sym(rx_data_k, rx_data);
            if (l_lock) begin
              if (lf_pre == 0) begin
                lf_pre = 1;
                for (di = 0; di < 4; di = di + 1) begin lf_m[lf_t] = {1'b1, K_SKP}; lf_t = (lf_t + 1) % 32; lf_n = lf_n + 1; end
              end
              if (l_out_k && l_out_d == K_SKP) begin
                if (sk_n == 0) begin
                  sk_act = (fault == 7'd83) ? 3 : (LOOP_SKP == 1) ? 1 : (LOOP_SKP == 2) ? 2 : ((sk_os % 2) == 0) ? 1 : 2;
                  sk_os = sk_os + 1;
                end
                sk_n = sk_n + 1;
                if (sk_act == 2) begin end
                else begin
                  if (sk_n == 1 && sk_act == 1) for (di = 0; di < 2; di = di + 1) begin lf_m[lf_t] = {1'b1, K_SKP}; lf_t = (lf_t + 1) % 32; lf_n = lf_n + 1; end
                  if (sk_n == 1 && sk_act == 3) begin lf_m[lf_t] = {1'b1, K_SKP}; lf_t = (lf_t + 1) % 32; lf_n = lf_n + 1; end
                  lf_m[lf_t] = {1'b1, K_SKP}; lf_t = (lf_t + 1) % 32; lf_n = lf_n + 1;
                end
                if (sk_n == 2) sk_n = 0;
              end else begin
                sk_n = 0;
                lf_m[lf_t] = {l_out_k, l_out_d}; lf_t = (lf_t + 1) % 32; lf_n = lf_n + 1;
              end
            end
          end
          if (lf_n > 0) begin
            tx_data <= lf_m[lf_h][7:0]; tx_data_k <= lf_m[lf_h][8]; lf_h = (lf_h + 1) % 32; lf_n = lf_n - 1;
          end else o_txei = 1;
        end else if (rx_valid) begin
          loop_sym(rx_data_k, rx_data);
          if (l_lock) begin tx_data <= l_out_d; tx_data_k <= l_out_k; end else o_txei = 1;
        end
        if (lfps_now && lf_rx_len >= 150) begin
          st = S_LOOP_X; t_st = cyc; l_exit_peer = 0; o_txei = 1; o_txdet = 1;
        end
      end
      S_LOOPM: begin
        // Loopback.Active, master (7.5.11.3, Gen 1x1): BRST probes until a BRST comes back (only a slave in Loopback.Active retransmits it), then BRST, 500 BDAT, BERC, 400 BDAT, BERC (BDAT
        // symbols go on after a BERC until its BCNT is back, at most 4000), then the Loopback LFPS exit handshake. A SKP ordered set every 354 symbols (it does not advance the LFSR).
        // Faults 84: the exit burst is 10 us (U3-B5), 85: the 100th BDAT symbol has a bit flipped (U3-B2, the harness declares the one corrupted symbol).
        o_txdet = 0; o_txei = 0;
        if (g2) begin
          // Gen 2x1 / Gen 2x2 (6.8.4: no BERT commands in Gen 2; 7.5.11.2: per lane): the numbered test blocks of g2_block() (crates/usb3/src/mac/loopback.rs; at Gen 2x2 lane 1 carries the lane_block() form so that a
          // lane mix-up is seen), unscrambled, on the block grid (the block the idle stream left open is completed with 5Ah first), a pair of 24-symbol SKP ordered sets (20 SKP, SKPEND, three seed
          // symbols) after every 40 data blocks (2 x Z, 6.4.3.3), LOOPM_BLK blocks (900 and 20 fillers that wait for the echoes), then the Loopback LFPS exit. No receive side: the echoes are judged by the checker (U3-B6).
          tx_start_block <= 1'b0; tx_sync_header <= 4'b0011; x_sb1 = 1'b0; x_sh1 = 4'b0011;
          if (gm_cnt == 0) begin
            if (blk_pos != 0) begin gm_kind = 1; gm_cnt = 16 - blk_pos; end
            else if (gm_y >= 40) begin gm_kind = 3; gm_cnt = 48; gm_y = 0; end
            else if (m_nb < LOOPM_BLK) begin gm_kind = 2; gm_cnt = 16; gm_y = gm_y + 1; end
            else gm_kind = 4;
            gm_idx = 0;
          end
          case (gm_kind)
            1: begin
              m_d = 8'h5A; m_d1 = 8'h5A; blk_pos = (blk_pos + 1) % 16; gm_cnt = gm_cnt - 1;
            end
            2: begin
              m_ph = gm_idx;
              m_d = (m_ph == 0) ? m_nb[7:0] : (m_ph == 1) ? m_nb[15:8] : (((m_nb * 31) & 255) ^ ((m_ph * 7) & 255) ^ 8'hA5);
              m_d1 = (m_ph < 2) ? m_d : (m_d ^ 8'h3C);
              tx_start_block <= (gm_idx == 0); x_sb1 = (gm_idx == 0);
              blk_pos = (blk_pos + 1) % 16;
              if (gm_cnt == 1) m_nb = m_nb + 1;
              gm_idx = gm_idx + 1; gm_cnt = gm_cnt - 1;
            end
            3: begin
              m_ph = gm_idx % 24;
              m_d = (m_ph < 20) ? 8'hCC : (m_ph == 20) ? 8'h33 : 8'h40; m_d1 = m_d;
              tx_start_block <= (m_ph == 0); x_sb1 = (m_ph == 0);
              tx_sync_header <= 4'b1100; x_sh1 = 4'b1100;
              gm_idx = gm_idx + 1; gm_cnt = gm_cnt - 1;
            end
            default: begin
              gm_cnt = 0; m_d = 8'h00; m_d1 = 8'h00;
              st = S_LOOP_X; t_st = cyc; l_exit_peer = 0; lx_master = 1; m_done = 1; o_txei = 1; o_txdet = 1;
            end
          endcase
          if (st == S_LOOPM) begin tx_data <= m_d; x_d1 = m_d1; end
        end else
        if (x2_on) begin
          // Gen 1x2 (7.5.11.2: per lane, no BERT at x2): COM probes on both lanes until a COM comes back, one COM, then LOOPM_BLK numbered 16-symbol test blocks per lane (the block number in the
          // first two symbols, lane 1 inverted in the other fourteen: lane_block() of crates/usb3/src/mac/loopback.rs), a SKP ordered set on both lanes before a block once 354 symbols were sent, exit
          if (rx_valid && rx_data_k && rx_data == K_COM) m_sync = 1;
          m_k = 1'b1; m_d = K_SKP; m_k1 = 1'b1; m_d1 = K_SKP;
          if (m_skp > 0) m_skp = m_skp - 1;
          else begin
            if (m_cnt == 0) begin
              if (!m_sync) begin m_cmd = 0; m_cnt = 1; end
              else if (!m_com_sent) begin m_cmd = 0; m_cnt = 1; m_com_sent = 1; end
              else if (m_y >= 354) begin m_cmd = 6; m_cnt = 2; m_y = m_y - 354; end
              else if (m_nb < LOOPM_BLK) begin m_cmd = 2; m_cnt = 16; end
              else begin m_cmd = 4; m_cnt = 1; end
            end
            case (m_cmd)
              0: begin m_d = K_COM; m_d1 = K_COM; m_cnt = m_cnt - 1; m_y = m_y + 1; end
              6: m_cnt = m_cnt - 1;
              2: begin
                m_k = 1'b0; m_k1 = 1'b0;
                m_ph = 16 - m_cnt;
                m_d = (m_ph == 0) ? m_nb[7:0] : (m_ph == 1) ? m_nb[15:8] : (((m_nb * 31) & 255) ^ ((m_ph * 7) & 255) ^ 8'hA5);
                m_d1 = (m_ph < 2) ? m_d : (m_d ^ 8'h3C);
                if (m_cnt == 1) m_nb = m_nb + 1;
                m_cnt = m_cnt - 1; m_y = m_y + 1;
              end
              default: begin
                m_cnt = 0; m_k = 1'b0; m_k1 = 1'b0; m_d = 8'h00; m_d1 = 8'h00;
                st = S_LOOP_X; t_st = cyc; l_exit_peer = 0; lx_master = 1; m_done = 1; o_txei = 1; o_txdet = 1;
              end
            endcase
          end
          if (st == S_LOOPM) begin tx_data <= m_d; tx_data_k <= m_k; x_d1 = m_d1; x_k1 = m_k1; end
        end else begin
        if (rx_valid) begin
          if (rx_data_k && rx_data == K_COM) m_pc = 1;
          else begin
            if (rx_data_k && rx_data == 8'hFC && m_pc) m_sync = 1;
            if (!(rx_data_k && rx_data == K_SKP)) m_pc = 0;
            if (rx_data_k && rx_data == 8'h7C) begin if (m_kc < 2) m_kc = m_kc + 1; m_dc = 0; end
            else if (!rx_data_k) begin
              if (m_kc == 2) begin m_dc = m_dc + 1; if (m_dc == 2) begin m_bcnt = m_bcnt + 1; m_kc = 0; m_dc = 0; end end
              else begin m_kc = 0; m_dc = 0; end
            end else if (rx_data != K_SKP) begin m_kc = 0; m_dc = 0; end
          end
        end
        if (m_skp > 0) begin
          m_k = 1'b1; m_d = K_SKP; m_skp = m_skp - 1;
        end else if (m_y >= 354 && !m_atomic) begin
          m_k = 1'b1; m_d = K_SKP; m_skp = 1; m_y = m_y - 354;
        end else begin
          if (m_cnt == 0) begin
            // the next command: 0 probe pair, 1 BRST, 2 BDAT, 3 BERC, 4 exit, 5 BDAT filler
            if (!m_sync) begin m_cmd = 0; m_cnt = 2; m_probes = m_probes + 1; end
            else if (m_berc > m_bcnt && m_wait < 4000) begin m_cmd = 5; m_cnt = 1; m_wait = m_wait + 1; end
            else begin
              m_wait = 0;
              case (m_seq)
                0: begin m_cmd = 1; m_cnt = 2; end
                1: begin m_cmd = 2; m_cnt = 500; end
                2: begin m_cmd = 3; m_cnt = 4; m_berc = m_berc + 1; end
                3: begin m_cmd = 2; m_cnt = 400; end
                4: begin m_cmd = 3; m_cnt = 4; m_berc = m_berc + 1; end
                default: begin m_cmd = 4; m_cnt = 1; end
              endcase
              m_seq = m_seq + 1;
            end
          end
          m_k = 1'b0; m_d = 8'h00;
          case (m_cmd)
            0, 1: begin
              m_k = 1'b1;
              if (m_cnt == 2) begin m_d = K_COM; m_lfsr = 16'hffff; m_atomic = 1; end
              else begin m_d = 8'hFC; m_atomic = 0; end
              m_cnt = m_cnt - 1;
            end
            2, 5: begin
              m_d = lfsr_mask(m_lfsr); m_lfsr = lfsr_adv(m_lfsr);
              m_nb = m_nb + 1;
              if (fault == 7'd85 && m_nb == 100) m_d = m_d ^ 8'h01;
              m_cnt = m_cnt - 1;
            end
            3: begin
              m_k = 1'b1; m_d = 8'h7C; m_lfsr = lfsr_adv(m_lfsr); m_atomic = (m_cnt != 1);
              m_cnt = m_cnt - 1;
            end
            default: begin
              m_cnt = 0;
              st = S_LOOP_X; t_st = cyc; l_exit_peer = 0; lx_master = 1; m_done = 1; o_txei = 1; o_txdet = 1; m_k = 1'b0;
            end
          endcase
          if (m_cmd != 4) m_y = m_y + 1;
        end
        if (st == S_LOOPM) begin tx_data <= m_d; tx_data_k <= m_k; end
        end
      end
      S_LOOP_X: begin
        // Loopback.Exit (7.5.11.4): answer with an LFPS burst of the U2 length (6.9.2: 80 us .. 2 ms, defined here 81 us) and leave when the master's burst has ended; Rx.Detect then
        o_txei = 1; o_txdet = !pd_wait && !rate_wait;
        if (lx_master && cyc - t_st >= ((fault == 7'd84) ? 5000 : g2 ? 98400 : 40500)) o_txdet = 0;   // the master's burst lasts its own length, the slave's follows the master's
        if (lfps_now) l_exit_peer = 1;
        if (!pd_wait && !rate_wait && cyc - t_st >= (g2 ? 98400 : (lx_master && fault == 7'd84) ? 5000 : 40500) && !lfps_now && (l_exit_peer || cyc - t_st >= 1000000)) begin
          o_txdet = 0; l_exits = l_exits + 1;
          // at 10 GT/s the rate returns to 5 GT/s before Rx.Detect (as after a Warm Reset)
          if (g2) begin o_rate = 4'd0; rate_wait = 1; end
          else begin o_pd = 4'd2; pd_wait = 1; end
        end else if (rate_wait && phy_status) begin
          rate_wait = 0; g2 = 0; skp_int = 354; smask = 7;
          o_pd = 4'd2; pd_wait = 1;
        end else if (pd_wait && phy_status) begin
          pd_wait = 0;
          st = S_RXD_Q; t_st = cyc;
        end
      end
      S_UX_EXIT: begin
        o_txei = 1; o_txdet = 1;
        if (lfps_now) exit_peer_seen = 1;
        if (cyc - t_st >= ux_exit_len && (!wake_init || exit_peer_seen)) begin
          o_txdet = 0; o_txei = 0;
          stuck_rec = (fault == 7'd78 && !wake_init);
          wake_init = 0;
          skp_y = 0;
          go_state(S_REC_ACT);
          emit(U_TS1);
        end
      end
      default: begin
        o_txei = 1; o_txdet = 0;
      end
    endcase
    // fault 81: the port's transmitter is silent in the training of a 10 GT/s link and lane 1 of a two-lane 5 GT/s link never carries a symbol (the whole fallback chain of Table 7-15)
    if (fault == 7'd81 && g2 && (st == S_POLL_EQ || st == S_POLL_ACT || st == S_POLL_CFG || st == S_POLL_IDLE)) o_txei = 1'b1;
    // hub forwarder interface and port outputs (NBA: the forwarder samples them at the same edge)
    fw_req <= fw_req_r; fw_hdr <= fw_hdr_r; fw_len <= fw_len_r; fw_df <= fw_df_r; fw_dl <= fw_dl_r; fw_depth <= fw_depth_r; fw_port <= fw_port_r;
    fw_avail <= (rx_dpp_n > 2047) ? 11'd2047 : rx_dpp_n[10:0]; fw_end <= fw_wait && q_n > 0 && q_dend[q_rd]; fw_err <= fw_wait && q_n > 0 && q_bad[q_rd];
    fw_data <= rx_dpp[fw_addr];
    fw2_v <= fw2_vr; fw2_hdr <= fw2_hdr_r; fw2_port <= fw2_port_r; fw2_df <= fw2_dfr; fw2_depth <= fw2_depth_r; fw2_vr = 0;
    fi_ready <= (st == S_U0) && !tx_pend && !out_valid && got_adv && got_cred && (u_idx >= u_len) && !dpp_follow;   // not while the payload of the last packet is still being sent (its buffer is in use)
    hub_power <= hub_power_r; hub_reset <= ps_rst & ~ps_bh;
    itp_o_v <= itp_pulse; itp_o_ts <= itp_f_ts; itp_o_corr <= itp_f_corr; itp_o_rxc <= itp_f_rxc; itp_pulse = 0;
    hub_depth_o <= hub_depth; hub_go_o <= hub_go_r; hub_go_vo <= hub_go_vr; hub_go_vr = 0;
    conn_o <= (st >= 4 && st != S_TO); en_o <= (st == S_U0 || st == S_UX || st == S_UX_ENTER || st == S_UX_EXIT || st == S_REC_ACT || st == S_REC_CFG || st == S_REC_IDLE || st == S_HOT_ACT || st == S_HOT_EXIT);
    pls_o <= (st == S_U0) ? 4'd0 : (st == S_UX || st == S_UX_ENTER || st == S_UX_EXIT) ? ((ux_kind == 1) ? 4'd1 : (ux_kind == 2) ? 4'd2 : 4'd3) : (st == S_REC_ACT || st == S_REC_CFG || st == S_REC_IDLE) ? 4'd8 : (st == S_HOT_ACT || st == S_HOT_EXIT) ? 4'd9 : (st == S_COMP) ? 4'd10 : (st == S_LOOP || st == S_LOOPM || st == S_LOOP_X) ? 4'd11 : (st >= S_POLL_LFPS && st <= S_POLL_IDLE) ? 4'd7 : (st == S_INACT) ? 4'd6 : 4'd5;
    st_o <= st[4:0];
    if (act_r) act_cnt = 2;
    ev_o <= {4'd0, ev_wake_r, ev_warm_r, ev_hot_r, act_cnt > 0}; ev_wake_r = 0; if (act_cnt > 0) act_cnt = act_cnt - 1; act_r = 0; ev_hot_r = 0; ev_warm_r = 0;
    hub_req_v <= hub_req_vr; hub_req_port <= hub_req_pr; hub_req_sel <= hub_req_sr; hub_req_d <= hub_req_dr; hub_req_vr = 0;
    if (o_txei) blk_pos = 0;   // the next stream starts on a block boundary
    reset_n <= o_rst;
    power_down <= o_pd;
    tx_elec_idle <= o_txei;
    tx_ones_zeros <= o_toz;
    tx_detect_rx <= o_txdet;
    rx_termination <= o_term;
    rx_polarity <= pol0;
    rate <= o_rate;
    // lane 1 (PIPE Table 10-1 per-lane pins): it follows lane 0's power state once the port is two-lane (x2_pwr: from the end of Polling.PortMatch), P2 and electrical idle before; LFPS is
    // lane 0's (TxDetectRx/Loopback is per lane here), fault 61 lets lane 1 send the first three LFPS bursts of Polling too (U3-W4)
    if (o_txdet && !o_txdet_prev && o_pd == 4'd0) lf1_n = lf1_n + 1;
    o_txdet_prev = o_txdet;
    o_pd1 = (x2_pwr || fault == 6'd61 || (st == S_COMP && c_x2)) ? o_pd : 4'd2;
    o_txei1 = ((x2_on || (st == S_COMP && c_x2)) && o_pd != 4'd1) ? o_txei : 1'b1;
    o_txdet1 = (st == S_COMP && c_x2) ? o_txdet : 1'b0;   // CP4 (LFPS) on every lane
    if (st == S_LOOP && x2_on) o_txei1 = l_txei1;
    if (fault == 6'd61 && o_pd == 4'd0 && lf1_n >= 1 && lf1_n <= 3 && !x2_on) begin o_txei1 = o_txei; o_txdet1 = o_txdet; end
    if ((fault == 6'd49 || (fault == 7'd81 && !g2)) && x2_on) o_txei1 = 1'b1;   // fault 49: lane 1 of the x2 link never carries a symbol (a failed lane: the partner's Polling.Active cannot complete, fallback of Table 7-15)
    // fault 58 / 62: lane 1 trails lane 0 by four / three lane ticks (8000 ps / 6000 ps against the 6400 ps of Table 6-34; U3-W1 for the first, a legal run for the second)
    for (di = 7; di > 0; di = di - 1) dl1[di] = dl1[di - 1];
    dl1[0] = {x_sh1, x_sb1, o_txei1, x_k1, x_d1};
    dsel = (fault == 6'd58) ? 4 : (fault == 6'd62) ? 3 : 0;
    dl_use = dl1[dsel];
    power_down1 <= o_pd1; tx_data1 <= dl_use[7:0]; tx_data_k1 <= dl_use[8]; tx_elec_idle1 <= dl_use[9]; tx_start_block1 <= dl_use[10]; tx_sync_header1 <= dl_use[14:11]; tx_detect_rx1 <= o_txdet1; rx_termination1 <= o_term; rx_polarity1 <= pol1;
  end
endmodule
