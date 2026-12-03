<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB Type-C and USB Power Delivery models

Pin-level models and a rule checker for a USB Type-C port with USB Power Delivery: CC logic, the PD BMC physical layer, protocol layer, policy engine, a TCPCI register
interface and UCSI data structures. Sources: USB Power Delivery R3.3 V1.0 (2026-10-16) and the R3.2 V1.2 ECNs it folds in ("PD"), USB Type-C R2.5, March 2026 ("TC"), USB Type-C
Port Controller Interface R2 V1.3 ("TCPCI"), UCSI 3.2, USB Type-C Bridge Class Specification 1.1 ("Bridge": descriptors, PPM request / notification, PPM reception rules, section 4a). The specifications are licensed: the rule texts paraphrase and cite

Port Controller Interface R2 V1.3 ("TCPCI"), UCSI 3.2, USB Type-C Bridge 1.1 (the USB device class that carries the UCSI PPM commands: modelled in `crates/usbclass/src/bridge.rs`, docs/ref/usbclass; it reuses the CCI / COMMAND structures of `ucsi.rs`). The specifications are licensed: the rule texts paraphrase and cite
(section / table), they never copy. The numbers are the specification's; a number the specification leaves open is marked "defined here" and listed in section 3.

| Part | Where |
|------|-------|
| CC pin model (Rp / Rd / Ra, four-state, cable and orientation) | `crates/usbpd/src/cc.rs` |
| Type-C port state machines (Source, Sink, DRP, Try.SRC, Try.SNK, Debug Accessory, ErrorRecovery, VBUS / VCONN timing) | `crates/usbpd/src/typec.rs` |
| BMC coding, 4b5b, CRC-32, ordered sets, decoder | `crates/usbpd/src/bmc.rs` |
| Messages, PDOs, RDOs, chunking, EPR, structured VDM | `crates/usbpd/src/msg.rs` |
| A complete port (Type-C, PHY, protocol layer, policy engine, AMS script, faults): the golden partner | `crates/usbpd/src/node.rs`, `node/pe.rs` |
| The rule checker | `crates/usbpd/src/chk.rs`, `chk/cc.rs`, `chk/pe.rs`; catalogue `rules.md` (generated from `src/rules.rs`) |
| TCPCI register model (I2C target behaviour of `periph::i2c`) and its rules | `crates/usbpd/src/tcpci.rs` |
| UCSI data structures and a PPM | `crates/usbpd/src/ucsi.rs` |
| Carcilator foreign module (partner + checker) | `crates/usbpd-carc` (generated shell `tools/usbpd/gen_shell.py`) |
| Reference RTL port and testbench | `rtl/usbpd_ref/usbpd_port.sv`, `rtl/usbpd_ref/tb_usbpd.sv` |
| Charge-Through VCONN-Powered USB Device: golden model, checker (rules `UPD-X1 .. X6`) | `crates/usbpd/src/ctvpd.rs` |
| USB Type-C Bridge: golden model, checker (rules `UPD-X7 .. X13`) | `crates/usbpd/src/bridge.rs` |
| RTL TCPM (an I2C controller) + testbench; RTL CTVPD + testbench | `rtl/usbpd_ref/{tcpm_ref,tb_tcpm,ctvpd_ref,tb_ctvpd}.sv`; foreign modules `crates/usbpd-carc/src/{tcpc,ctvpd}.rs` |
| Scripts | `tools/usbpd/{test,build,run_all,mutate}.sh` |

## 1. What is checked and how

The checker (`usbpd::Checker`) sees both ends of the cable only at the pins: the terminations and the strong driver of each side on CC1 / CC2 (`ev::Event::Pin`), the voltage each side
supplies on VBUS (`Event::Vbus`, mV) and VCONN per pin (`Event::Vconn`). It decodes every transmission from the line transitions (the driver's `oe` rising starts a burst, falling ends it),
judges the DUT's side of every rule of `rules.md` and reports `<rule id> <Name> t=<ps> ps: <message>`. A rule is checked on what is on the wires, never on what the DUT is. The only
configuration is the class of port the DUT is (Source / Sink / DRP), the cable (which pin is wired through) and whether the DUT supplies VCONN and speaks PD.

Every rule has (1) a negative test that reports exactly that rule's ID and nothing else (`crates/usbpd/tests/negatives.rs`: an exhaustive `match` over `Rule`, so a rule without a
negative cannot exist; the catalogue gate `tests/catalogue.rs` keeps `rules.md` equal to the enum), (2) for every numeric limit both sides of the limit at picosecond resolution
(`negatives/cc.rs`, `negatives/pd.rs`: the last good value is clean, one picosecond more reports the rule), (3) a place in the E2E fault runs where the RTL can commit the defect
(section 10), and (4) mutation coverage (`tools/usbpd/mutate.sh`, section 11).

## 2. Time

All times are picoseconds (`periph::Ps`). The models are time driven: `eval(t, inputs)` acts on an input change when it sees it and on a timer when `t` reaches a deadline it armed,
never earlier (`wake()` is the earliest time it wants to be called without an input change). A Carcilator clock of 333333 ps is the tick of the E2E runs: ten ticks are one BMC unit interval
(3.33333 us = 300 kbps), three ticks one microsecond. The unit tests run the models at exact picosecond times.

## 3. The digital interface ("defined here") and what is not checkable at the pins

The analog parts of Type-C and PD cannot be seen at a digital pin. They become the following digital events, which are the contract of the foreign module and of the RTL.

* **CC termination controls** (`cc::PinDrive`): `rp[1:0]` (0 none, 1 Default USB 80 uA, 2 1.5 A 180 uA, 3 3.0 A 330 uA, TC Table 4-27), `rd`, `ra`, and the strong BMC driver `oe`, `tx`. At most one of
  Rp / Rd / Ra may be asserted and no control may be X / Z (rule UPD-C1); an X on a control is the four-state part of the model.
* **What a CC pin senses** (`cc::Sense`): the Source's view `src` (Open / Ra / Rd, TC Table 4-16: the partner's termination seen through Rp; Rp against Rp reads Open), the Sink's view `snk` (Open / Rp
  Default / 1.5 A / 3.0 A, TC Table 4-17), and the line level (idle low, hi, lo; both ends driving is a collision). The voltage thresholds and their tolerances (TC 4.11.3) are not modelled.
* **The cable**: the CC conductor connects one pin of each receptacle (`cc::Cable`); the other pin of each plug is the VCONN pin, loaded with Ra when the plug has Ra (`plug_ra`) and not wired through.
* **VBUS**: each side reports the voltage it supplies in mV when its output reaches it (0: not supplying). The bus is the larger of the two. vSafe0V is 800 mV, vSafe5V 4750 mV, the
  presence a Sink needs 4000 mV and vSinkDisconnect 3670 mV (TC / PD values; the detection hysteresis is "defined here").
  Voltage ramps, slew, overshoot and the vSrcValid / vSrcNew windows of PD chapter 4 are analog: only the instant a supply reaches a voltage is an event.
* **VCONN**: a side supplies VCONN on a CC pin from `Event::Vconn on` to `off`; the VCONN voltage, tVCONNDischarge and the cable plug's discharge are analog and not checked.
* **The Fast Role Swap signal** (PD 10.3, Table 10.2): the strong CC driver held low (`oe` = 1, `tx` = 0) with no bit transition for tFRSwapTx (60 .. 120 us). The partner senses it as the
  line level `Lo` (`s{1,2}_lo` of the RTL interface); a BMC bit stream never holds the line low for 40 us, so a port detects the signal when `Lo` lasts 40 us (tFRSwapRx is 30 .. 50 us;
  the checker takes the detection as the leading edge + 50 us). The Initial Source's VBUS event goes to 0 when it signals, the New Source's VBUS event is its supply of vSafe5V.
* **ErrorRecovery** (PD tInitiateErrorRecovery, 15 ms): a port that enters ErrorRecovery removes its terminations from its CC pins; the checker recognises it by the connected pin
  becoming Open. Rules that end in ErrorRecovery (`UPD-E30`, `E31`, `F8`, `D7`, `D8`) check the time of that event against the specification's timer window.
* **The CTVPD pins** (Type-C 4.5.2.2.22 .. 25): what a CC pin presents is `ctvpd::Cc` (open, Rp 3.0 A, Rd, connected through), what a Charge-Through pin senses is `Snk`, VCONN of the host
  is present or lost, VBUS of the Charge-Through port is a voltage and "connected through" is one event (`CtEv`). tVPDDetach (10 ms) is also the time "defined here" for releasing the ports after the
  loss of VCONN. SOP' Discover Identity of the CTVPD is not modelled.
* **The Bridge** (Bridge 3, 5.2): the events are the USB transfers a PDUSB Host sees (`bridge::BEv`: the descriptors, a class request with its setup packet and data, its completion or stall, a
  notification on the Interrupt IN endpoint). There is no pin; tResetResponse (10 ms) is "defined here".
* **Not checkable at the pins**, documented here instead of silently skipped: the BMC transmit mask and eye (PD 5.8: amplitude, tRise, tFall, vSwing, zDriver), receiver noise and
  tRxFilter, cReceiver capacitance, the CC voltage ranges of TC 4.11.3, Rp / Rd resistance values and accuracy, VBUS capacitance and the discharge of cSnkBulk, iSnkStdby / iSnkNew current limits,
  the analog levels of the Fast Role Swap signal (vFRSwapCableTx, rFRSwapTx; the signal as a low pulse on CC is modelled), the current limits of the Swap Standby and FRS phases (iSnkSwapStdby, iNewFrsSink), the 12 V / 20 V overvoltage protection requirements, and every
  requirement on the content of USB data lanes (SuperSpeed, SBU, Alternate Mode signalling after Enter Mode).
* **Time quantisation in the E2E runs**: the RTL and the partner run on a 333.333 ns clock; a frame the partner starts begins on a clock edge (the unit interval is exactly ten clocks, 3.33333 us);
  a delay measured on the partner's side is accurate to one clock. The limits are never widened for that: the timed rules are tested at picosecond resolution in the unit tests.
* **Debounce / timer choices inside a window** (the partner's Type-C and policy timers are picked inside their specification window from the seed): TC tCCDebounce 100 .. 200 ms, tPDDebounce 10 .. 20 ms,
  tTryCCDebounce, tDRP 50 .. 100 ms with dcSRC.DRP 30 .. 70 %, tVBUSON, tVBUSOFF, tVCONNON, tVCONNOFF, tSRCDisconnect; PD tSenderResponse 27 .. 33 ms, tSrcTransition 25 .. 35 ms,
  tPSTransition 450 .. 550 ms, tPSSourceOff / On, tSinkWaitCap 310 .. 620 ms, tTypeCSendSourceCap 100 .. 200 ms, tReceive 900 .. 1100 us, tSinkTx 16 .. 20 ms (the 20 ms upper end is "defined here" for the
  partner's wait; the rule is the 16 ms minimum). tSenderResponse is checked as the 27 ms minimum, the strictest reading of "the Sink shall send a Request within tSenderResponse".
* **tReceiverResponse** (15 ms) is the bound used for every response a port owes to a message that needs one (Accept / Reject / Wait, Source_Capabilities, Not_Supported, VDM responses use
  tVDMReceiverResponse 15 ms): PD 7.31.2 states it as the receiver's obligation that the sender's SenderResponseTimer does not expire.
* **PD only in the Attached states** (UPD-C15): TC Table 4-18 lists USB PD communications as "Not Permitted" in every state but Attached.SNK / Attached.SRC (and the Debug / Powered Accessory states, not modelled);
  PD 9.2.3.1 / 9.2.4.1 make the protocol layer start over on entering PE_SRC_Startup / PE_SNK_Startup. What the checker can see of the Type-C state is the termination pair on the connected pin: the DUT's
  Rp against the partner's Rd or the DUT's Rd against the partner's Rp, for tCCDebounce (100 ms minimum, TC 4.5.2.2.4 / 4.5.2.2.8) and, for a Sink, VBUS at the detection level (4000 mV). That time is the
  earliest instant at which the DUT can be attached (`dut_attach_from`); a frame the DUT starts earlier is UPD-C15, and a frame of the partner that early is not a message the DUT can receive (no GoodCRC
  is due, the protocol and policy layers do not see it). The attachment is lost when the termination pair has been broken for longer than tErrorRecovery (25 ms, "defined here" as the shortest loss after
  which every compliant port has left its Attached state); a Hard Reset, a power role swap and a Fast Role Swap take terminations away without a detach and are exempt (`cc_exempt`). The golden node
  ignores everything while it is not attached; its `PreAttachMsg` fault (`+LPFAULT=13`) is the stimulus (a message and its two retries from 30 ms on, MessageID 0).
* **Audio Adapter Accessory Mode** is deprecated since Type-C R2.3: a Source that senses Ra on both pins does not attach and does not apply VBUS (UPD-C14).

## 4. Type-C (`typec.rs`, rules UPD-C*)

The port machine implements TC 4.5.2.2: Disabled, ErrorRecovery (tErrorRecovery 25 ms, 240 ms after VCONN), Unattached.SNK / AttachWait.SNK (tPDDebounce, tCCDebounce, VBUS detect) / Attached.SNK
(vSinkDisconnect), Unattached.SRC / AttachWait.SRC (vSafe0V, tCCDebounce, tSRCDisconnect, Ra/Ra stays unattached) / Attached.SRC (VBUS within tVBUSON, VCONN on the unconnected pin within tVCONNON, orientation),
UnattachedWait.SRC (VCONN discharge), Try.SRC / TryWait.SNK, Try.SNK / TryWait.SRC (tDRPTry, tTryTimeout, tTryCCDebounce), the DRP toggle (tDRP, dcSRC.DRP, role gap tDRPTransition), the Debug Accessory
states and the power role swap / hard reset hooks (`pr_swap_to_sink`, `hold`, `rp_off`). The Charge-Through VCONN-Powered USB Device states CTUnattached.VPD, CTAttachWait.VPD, CTAttached.VPD and CTDisabled.VPD are in `ctvpd.rs` (section 4a). Not modelled:
the DRP side of a CTVPD (CTUnattached.SNK, CTAttached.SNK, CTUnattached.Unsupported, ...), VCONN-Powered Accessories (Powered.Accessory, Unsupported.Accessory), CorrosionMitigation.

## 4a. Charge-Through VPD and USB Type-C Bridge (`ctvpd.rs`, `bridge.rs`, rules UPD-X*)

`Ctvpd` is the golden CTVPD (states, tCCDebounce, tPDDebounce, the switch of CTAttached.VPD within tVPDDetach, tVPDCTDD, tVPDDisable). `CtChecker` judges a CTVPD at its pins: the host CC presents
Rp 3.0 A, the connected-through CC or nothing, never Rd (X1); the Charge-Through pins are Rd while the ports are isolated (X2); the Source is connected through only after tCCDebounce and with VBUS (X3);
the steps of CTAttached.VPD (X4); the return to CTUnattached.VPD within tVPDCTDD (X5); the release for tVPDDisable after the loss of VCONN (X6). `Bridge` wraps the UCSI PPM in the Bridge's
USB requests and notifications; `BridgeChecker` judges the exchange: the Bridge Capability descriptor (X7), the Notification endpoint (X8), the Send PPM Command request (X9), the PPM notification (X10),
the rejection of a command while another is processed (X11), CANCEL (X12) and PPM_RESET (X13). The PAM, PFUM and Billboard functions and suspend / resume of the Bridge are not modelled; the Bridge has no pin
interface, so its checks have unit negatives and limit tests, mutation coverage, and no E2E run.

## 5. Physical layer (`bmc.rs`, rules UPD-P*)

Preamble (64 bits, 0 first, not 4b5b), 4b5b symbols and K-codes (Table 5.2), SOP, SOP', SOP'', SOP'_Debug, SOP''_Debug, Hard Reset and Cable Reset ordered sets (Tables 5.3, 5.4), CRC-32 (04C11DB7h,
residual C704DD7Bh), EOP, BMC coding at the transition level, tUnitInterval 3.03 .. 3.70 us, pBitRate 0.25 % against the last 32 preamble bits, tEndDriveBMC, tHoldLowBMC, tInterFrameGap and collisions.
The BIST carrier (continuous alternating bits, 30 .. 60 ms, within 300 ms of the BIST message) and the BIST Shared Test Mode deprecation (modes 1001b, 1010b; invalid modes are ignored) are rules UPD-B*.

## 6. Protocol layer (rules UPD-L*)

GoodCRC timing (tTransmit 195 us) and content, MessageID sequence, retry timing (tReceive, tRetry), nRetryCount 2, duplicate handling, Soft_Reset (MessageID 0), reset counters, header role and revision fields,
chunking (26-byte chunks, request / response timing, unchunked-long), collision avoidance with SinkTxNG / SinkTxOk (tSinkTx 16 ms, tSinkDelay 5 ms) and the ECN rules: **MessageID after a Power Role Swap / Fast
Role Swap** (the stored MessageID is reset, the counter continues: the golden node's `PrSwapKeepStoredId` fault and the sequence rule), **Standardize AMS Repetition** (UPD-E22), **Negative AMS Acknowledgement**
(Not_Supported for reserved and unsupported messages, UPD-E23; Reject / Wait / Not_Supported start tAMSRepeat).

## 7. Policy engine (`node.rs`, rules UPD-E*, UPD-V*)

The golden node implements the Source and Sink contract negotiation (Source_Capabilities, Request, Accept, PS_RDY, Reject / Wait, tFirstSourceCap, SourceCapabilityTimer, SinkWaitCapTimer, PSTransitionTimer,
SenderResponseTimer, Hard Reset with tPSHardReset / tSafe0V / tSrcRecover / tSrcTurnOn and VCONN / Rp removal), Soft_Reset, DR_Swap, PR_Swap (both directions, with the VBUS and Rp sequence, tSrcSwapStdby, tPSSourceOff / tPSSourceOn and tSwapSourceStart, in the RTL as well), Fast Role Swap (signal, FR_Swap, VBUS handover, both roles, in the RTL as well), Data_Reset (the VCONN power cycle of 4.6, Data_Reset_Complete, tDataReset, the fail timers), PPS Mode and EPR Mode keep alive (Request every 9 s, EPR_KeepAlive every 375 ms, the Sources' timeouts, EPR_KeepAlive_Ack), SPR AVS and EPR AVS requests, Alternate Mode discovery (Discover SVIDs / Modes, Enter / Exit Mode with BUSY, SVID-specific commands as the DisplayPort Status Update and Configure, Attention),
VCONN_Swap (make before break), Get_Source_Cap / Get_Sink_Cap / Get_Source_Cap_Extended, EPR entry (EPR_Mode Enter / Acknowledged / Succeeded, chunked EPR_Source_Capabilities, EPR_Request), Discover Identity / SVIDs / Modes / Enter
Mode / Exit Mode, BIST carrier and test data, and a script of AMSs. SPR PDOs: Fixed, Battery, Variable, PPS and SPR / EPR AVS APDOs are encoded, validated and ordered (`msg.rs`); the ECN rules
**Disallow Source cap PPS APDO without AVS APDO**, **SPR AVS APDO currents equal the fixed PDOs'** and **SPR Sink AVS deprecation** are part of UPD-E2. Not modelled: Battery / Alert / Status / Manufacturer messages, Security and Firmware Update, Source_Info, Revision, Enter_USB (answered Not_Supported), the content of the
VESA DisplayPort commands (the PD mechanics of SVID-specific commands are checked).

## 8. TCPCI (`tcpci.rs`, rules UPD-T*)

`Tcpc` is a port controller: ROLE_CONTROL terminations (and DRP toggling on `Look4Connection`), CC_STATUS, POWER_STATUS, POWER_CONTROL (VCONN), COMMAND (SourceVbus / SinkVbus, nondefault target at 7Ah, ResetTransmitBuffer,
ResetReceiveBuffer, RxOneMore), RECEIVE_DETECT, MESSAGE_HEADER_INFO, the RECEIVE_BUFFER read at 30h, the TRANSMIT_BUFFER write at 51h and TRANSMIT with retries, the automatic GoodCRC, ALERT / ALERT_MASK and the ALERT# pin.
It is an I2C target (`periph::i2c::target::Behavior`) so that an RTL TCPM (an I2C controller) can run against it, and its CC side runs against any partner. The T rules judge the TCPM's use of the interface.
The E2E configuration `tcpm` runs `rtl/usbpd_ref/tcpm_ref.sv` (a Sink TCPM: ROLE_CONTROL, RECEIVE_DETECT, ALERT, the RECEIVE_BUFFER read, the TRANSMIT_BUFFER write, TRANSMIT of a Request, COMMAND SinkVbus) against `usbpd-carc/src/tcpc.rs` (the TCPC behind an I2C target, a Source node on its CC wire, the checker on the CC side of the port the two make). One fault run per rule `UPD-T1 .. T7`.

## 9. UCSI (`ucsi.rs`)

Command codes (Table A-1), the CCI structure (Table 4-3) with its consistency rules, the CONTROL structure (Table 4-4), the GET_CONNECTOR_STATUS data (Table 6-43), and a PPM that answers PPM_RESET,
SET_NOTIFICATION_ENABLE, GET_CONNECTOR_STATUS, ACK_CC_CI, CANCEL and reports Not Supported for the rest: host-program helpers, not a pin-level protocol.

## 10. End-to-end runs (`tools/usbpd/run_all.sh`)

`usbpd_port` (RTL, `ROLE` 0 Source / 1 Sink / 2 DRP) is the device under test, `usbpd_lp` (the Carcilator foreign module) is its partner and the checker. Ports of `usbpd_lp`: the DUT's `d{1,2}_{rp,rd,ra,oe,tx}`,
`d_vbus`, `d_vconn` in; `s{1,2}_{snk,src,line}`, `l_vbus`, `l_vconn` out. Parameters: `LP_ROLE`, `DUT_CLASS`, `FLIP`, `PLUG_RA`, `RUN_MS`, `SEED`, `CLK_PS`, `EPR`, `VCONN_REQ`, `PD`, `EXPECT`.
Plusargs: `+SCEN=<script>` (nego gsc gsink dr vc prs soft hr di reserved scext req epr bist bistbad bisttd misc), `+LPFAULT=n`, `+UNPLUG_MS=ms`, `+SEED=n`, `+RUN_MS=ms`, `+EXPECT=mask`, `+FAULT=n` (the RTL's defect, 96: PD answered while not attached; header of
`usbpd_port.sv`), `+RACT=n +RACT_MS=ms` (an AMS the RTL starts), `+SNKMV=mv`, `+USBPD_SETTLE=ms`, `+USBPD_QUIET`, `+USBPD_TRACE`.
Output: `USBPD VIOLATION [..] <id> <Name> t=<ps> ps: <msg>`, `USBPD E2E PASS [..] <counters>` or `USBPD E2E FAIL [..]: <reason>`, `USBPD RULES [..] <sorted ids>`, `$finish`. A PASS run has no violation and shows what
`EXPECT` asks for (a contract, a data role swap, a hard reset, a soft reset, a BIST carrier); a fault run counts only if its RULES line is exactly the injected defect's rule(s); a watchdog line is never a pass.
Further plusargs: `+LPTRY=n`, `+FRS=1` (Fast Role Swap on both ends), `+PPS=1 [+AVS=1]`, `+EPRMODE=1`, `+BUSY=1` (BUSY answer to the first Enter Mode), `+SCEN=<frs dreset vcdr alt altsvc epr ..>`. Configurations: `s2k` / `k2s` / `d2d` / `d2k` / `d2s` (Source / Sink / DRP DUT against Sink / Source / DRP partners), `s2kf` / `k2sf` / `s2d`, `tcpm` (RTL TCPM + TCPCI model, fault runs `UPD-T1 .. T7`) and `ctvpd` (RTL CTVPD, fault runs `UPD-X1 .. X6`).
The Bridge (`UPD-X7 .. X13`) has no pin interface and no E2E run. A short preamble (`s2k +FAULT=87`, 62 preamble bits) ends with exactly `UPD-P3`: the bit rate rule `UPD-P2` measures against the last 32 bits of a 64-bit preamble (PD 5.3.4), a frame without such a preamble has no reference and is not judged by P2 (`tests/preamble.rs`).
Last full result: 188 runs (`s2k` 77, `k2s` 46, `d2d` 24, `d2k` 9, `d2s` 10, `tcpm` 8, `ctvpd` 11, `s2kf` / `k2sf` / `s2d` 1 each), all matching; 96 of them are exact-rule fault runs (`+FAULT=96 +LPFAULT=13` on `s2k`, `k2s`, `d2k`: the RTL answers a PD message that arrives before it is attached, exactly `UPD-C15`). Seed sweep: 20 seeds x 42 PASS runs (nego, DR_Swap, VCONN_Swap, Soft_Reset, PR_Swap both directions, FRS, Data_Reset incl. the VCONN cycle, Alternate Mode, PPS, AVS, EPR keep alive, ...) on the matching configurations: 840 of 840 matching. The seed sweep (`SEEDS="1 .. 20" SKIP_BUILD=1 tools/usbpd/run_all.sh <config>`) repeats every PASS run with the partner's Type-C and policy timers picked inside their windows from each seed.

## 11. Gates

`tools/usbpd/test.sh` (cargo test, clippy `-D warnings` with and without the `mutation` feature, clippy of `usbpd-carc`), `tools/usbpd/run_all.sh` (every E2E build and run), `tools/usbpd/mutate.sh <out.tsv>` (every numeric limit
of the checker shifted by one unit and every rule switched off, run against the test suites; `tools/usbpd/mutation-results.tsv` is the committed result: 330 mutants (96 limits shifted by +1 and -1, 138 rules switched off), 330 killed, 0 survived; each mutant runs under `prlimit --as=8589934592 -- timeout 900`, a cap or timeout kill counts as killed).

## 12. Not modelled

Battery and extended status messages, Security / Firmware Update, e-marker cable VDOs beyond Discover Identity, SOP' / SOP'' conversations (the only rule is UPD-V7: only the VCONN Source speaks to the cable),
the DRP side of a Charge-Through VCONN-Powered USB Device and its SOP' Discover Identity, the PAM / PFUM / Billboard functions and suspend / resume of the USB Type-C Bridge, the content of the VESA DisplayPort
(and other SVID-specific) commands, Thunderbolt and USB4 entry (Enter_USB), the analog parts of every timer that cannot be seen at a digital pin (section 3).

USB Type-C Bridge 1.1 as a PD message transport (the class itself is modelled in `crates/usbclass/src/bridge.rs`; the PD messages behind it, Authentication and Firmware Update, are not), Charge-Through VCONN-Powered USB Devices, Alternate Mode specific protocols (DisplayPort, Thunderbolt, USB4 entry), Fast Role Swap, Data_Reset,
battery and extended status messages, Security / Firmware Update, PPS and EPR keep-alive timing, e-marker cable VDOs beyond Discover Identity, SOP' / SOP'' conversations (the only rule is UPD-V7: only the VCONN Source speaks to the cable).

## 13. ECN coverage (the R3.2 V1.2 ECNs of the reference folder)

| ECN | Handling |
|-----|----------|
| Add Deprecated VDO tables for Passive and Active Cables, AMA | data tables of VDO contents: not checked (the identity VDOs are opaque words) |
| Adding Vconn to Sink Mode Sources | not modelled (Sink-mode Sources) |
| Allow BUSY Response to Enter Mode Command | the response check (UPD-V3) accepts ACK / NAK / BUSY with the right command and SVID; the golden node and the RTL answer BUSY to the first Enter Mode on request (`busy_enter`, `+BUSY=1`), the Initiator waits tVDMBusy (UPD-A4) |
| BIST Shared Test Mode Deprecation | UPD-B1, UPD-B2 |
| Clarify language around VDM requirements | UPD-V1 .. UPD-V5 |
| Clean up Alternate Mode alias language | editorial |
| Data Reset Vconn Power Cycling Timing | UPD-D2 (tVCONNZero), UPD-D3 (tVCONNReapplied), UPD-D4 (tVCONNPowerCycle) |
| Defer AVS and PPS APDOs | the structural rules of UPD-E2 (the deferral guidance is "Should") |
| Deprecate VDMBusyCounter and Remove nBusyCount Limit | no busy counter exists in the model (no limit) |
| Disallow Source cap PPS APDO without AVS APDO | UPD-E2 |
| Discovery Identify Applicability and Port Number | Discover Identity applicability: UPD-V5 (DFP only), UPD-V7 (SOP' only for the VCONN Source) |
| EPR clarification | UPD-E24 .. UPD-E27 |
| IppsCLMin | analog current limit: not checkable at the pins |
| Make Variable Supply Useful in Sink Capabilities | PDO validity (`msg.rs`, UPD-E2 on Sink_Capabilities) |
| MessageID counter behavior after Power Role Swap or Fast Role Swap | section 6; the node and the RTL reset the stored MessageID at the swap (`PrSwapKeepStoredId` fault), UPD-L5; the FRS flow is E2E too |
| Minor clarifications | editorial |
| Negative AMS Acknowledgement | UPD-E23, UPD-E22 |
| PPS Behavior Clarification, PPS Constant Power Clarification | PPS APDO / RDO validity (`msg.rs`, UPD-E5), the PPS keep alive (UPD-K1, UPD-K2); the constant power behaviour is analog |
| Remove Sink OVP Continuous Cycling Requirements | analog: not checkable at the pins |
| Remove VDEM Unstructured Field | unstructured VDMs are not interpreted |
| Require Source Capabilities Extended when source has batteries | Get_Source_Cap_Extended is answered; the battery requirement is not checked |
| Restore the AMC Product Type, and DFP VDO fixes and additions | VDO contents: not checked |
| Rounding Conflicts | PPS / AVS RDO arithmetic: `msg::rdo_valid` (round down of PDP / voltage to 50 mA) |
| SPR Sink AVS deprecation | UPD-E2 |
| Source Type Power Rules | PDP tables: not checked beyond the AVS / fixed current equality |
| Standardize AMS Repetition | UPD-E22 |
| UFP VDO fixes, Number of USB lanes, and UFP VDO Legacy Tables | VDO contents: not checked |
| Update Capabilities | Alert Update Capabilities: not modelled |
| Update EPR Entry Flow | UPD-E24 .. UPD-E26 |
| Updates and clarifications on source and sink requirements during transitions | UPD-E7, UPD-E8 (the transition timing; the current limits are analog) |
| VCONN Ownership | UPD-E20, UPD-E21, UPD-V7 |
| VCONN Removal Allowance for Non-Data-Capable Sources | `Cfg::vconn_required` (the checker is told whether the Source supplies VCONN) |
| Zero Negotiated Power | a 0 A 5 V contract is not distinguished: the Request validity rule allows 0 A |
| tSrcTransition | UPD-E7 |
