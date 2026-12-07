<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# xHCI compliance test specification mapping

Generated from `crates/usbhc/tests/cts.rs` (`USBHC_WRITE_CATALOGUE=1`). Source: xHCI Compliance Test Specification revision 1.21 (the test descriptions TD 1.01 - TD 6.02 of its table of contents). `rule`: a driver-visible rule of `docs/ref/usbhc/rules.md` checks what the test checks (the exact negatives are `tests/xhci_rules.rs`); `test`: exercised by the named unit test or run counter; `not`: not checkable here, with the reason.

| TD | Title | Disposition | Rules / tests / reason |
|----|-------|-------------|------------------------|
| 1.01 | PCI Configuration Register Test | not | PCI configuration space belongs to the PCIe shell (pcie4-carc / xdma-carc), not to the xHC register model |
| 1.02 | Capability Register Test | rule | XHCI-V10 XHCI-V11; test register_defaults_after_reset (reserved-bit checks of HCCPARAMS2 are not made) |
| 1.03 | Register Default Value Test | test | register_defaults_after_reset |
| 1.04 | Command and Status Registers Test | test | register_access_types |
| 1.05 | Extended Capabilities Registers Test | test | extended_capabilities_and_bios_handoff |
| 1.06 | PORTPMSC Register Test | rule | XHCI-L3 XHCI-L4 XHCI-L6 XHCI-L8; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (PORTPMSC and PORTHLPMC are written and the controller's behaviour read back) |
| 1.07 | FLADJ Register Test | not | FLADJ is a PCI configuration register (see 1.01) |
| 1.08 | PORTLI Register Test | not | PORTLI reads 0: no link error counters are modelled |
| 1.09 | Protocol Speed ID Test | test | extended_capabilities_and_bios_handoff (the SuperSpeed PSI dwords) |
| 1.10 | Extended Property Test | not | optional Get / Set Extended Property: the model answers TRB Error (optional_and_invalid_commands_answer_trb_error) |
| 2.01 | Command and Event Ring Test | rule | XHCI-R7 XHCI-R9 XHCI-R10 XHCI-T1 XHCI-V1 XHCI-V3; run: every Carcilator run |
| 2.02 | Interrupter Test | rule | XHCI-R6; run: tools/usbhc/run_all.sh IRQ run (counter irqs) |
| 2.03 | Command Ring Control Register Test | rule | XHCI-R5 XHCI-C13 |
| 2.04 | Command Ring Stop Test | test | command_ring_wraps_and_aborts; run counter cmd_stops |
| 2.05 | Command Ring Abort Test | test | command_ring_wraps_and_aborts |
| 2.06 | Event Ring Size Change Test | not | the ERST is read once per ERSTBA write: resizing a running ring is not modelled |
| 2.07 | Event Ring Full Test | test | event_ring_full_is_reported_and_clears |
| 2.08 | Transfer Ring Test | rule | XHCI-T1 XHCI-T3 XHCI-T4 XHCI-T5 XHCI-T6 XHCI-T7 XHCI-T8; run counters bulk_out bulk_in control |
| 2.09 | Secondary Event Ring Test | not | the model routes events by Interrupter Target but no driver or negative uses interrupter 1 and up |
| 2.10 | Event Data TRB Test | not | the model executes Event Data TRBs; the driver never queues one (no run, no negative) |
| 2.11 | Command Ring Link TRB Test | test | command_ring_wraps_and_aborts |
| 2.12 | Transfer Ring Link TRB Test | rule | XHCI-T2; test short_packet_and_ring_wrap |
| 2.13 | Test Removed | not | removed from the specification |
| 2.14 | Test Removed | not | removed from the specification |
| 2.15 | Interrupt Blocking Test | rule | XHCI-E1 XHCI-V15; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (an OUT TD with IOC and BEI, then one without) |
| 2.16 | Partial TD | not | partial TDs (a TD whose TRBs are not all queued) are never processed: the model waits for the whole TD |
| 2.17 | EOB Test | not | USB 3 bursts / End of Burst are not modelled (protocol-level USB 3 backend) |
| 2.18 | Isoch Error Completion Test | not | needs isochronous error injection on the device |
| 2.19 | PID Mismatch Test | not | needs a device that sends the wrong PID |
| 2.20 | Evaluate Next TRB Test | rule | XHCI-E2; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (an IN TD whose Normal TRB has ENT and is chained to an Event Data TRB) |
| 2.21 | Short Packet PAE Test | rule | XHCI-V17; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (the Short Packet event and the Event Data event behind it, HCCPARAMS1.PAE = 1) |
| 2.22 | Stopped-Short Packet Test | not | Stopped - Length Invalid and Stopped - Short Packet are not generated: a stopped TD has transferred nothing, the completion code is Stopped (see 5.18) |
| 2.23 | U3 Entry Capability Test | not | HCCPARAMS2.U3C = 0: the model completes a U3 entry at once and always reports PLC |
| 3.01 | SuperSpeed Device Attach and Detach Test | test | port_attach_detach_disable_and_warm_reset |
| 3.02 | USB 2.0 Device Attach and Detach Test | test | port_attach_detach_disable_and_warm_reset |
| 3.03 | Port Power Test | not | HCCPARAMS1.PPC = 0: ports are always powered |
| 3.04 | SuperSpeed Port Disable Test | test | port_attach_detach_disable_and_warm_reset |
| 3.05 | USB 2.0 Port Disable Test | test | port_attach_detach_disable_and_warm_reset |
| 3.06 | SuperSpeed Port Warm Reset Test | test | port_attach_detach_disable_and_warm_reset |
| 3.07 | SuperSpeed Port Suspend and Resume Test | rule | XHCI-L1 XHCI-L2 XHCI-L5 XHCI-V14; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (endpoints stopped with SP, PLS = U3, resume, endpoints restarted) |
| 3.08 | USB 2.0 Port Suspend and Resume Test | rule | XHCI-L1 XHCI-L2 XHCI-L5 XHCI-V14; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (full- and high-speed devices) |
| 3.09 | SuperSpeed Port Remote Wakeup Test | not | remote wakeup is not modelled |
| 3.10 | USB 2.0 Port Remote Wakeup Test | not | remote wakeup is not modelled by the controller (the usb crate's device and UTMI link model it) |
| 3.11 | USB2 Hardware LPM Test | rule | XHCI-L4 XHCI-L6 XHCI-L7 XHCI-L8 XHCI-V19; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (a software L1 request, then Hardware LPM entry after the L1 Timeout and exit on activity) |
| 3.12 | PORTSC Register Test | rule | XHCI-P1; test port_attach_detach_disable_and_warm_reset |
| 3.13 | U1/U2 Test | rule | XHCI-L3; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (U1 Timeout and U2 Timeout of a SuperSpeed port: entry after the idle time, exit on activity) |
| 3.14 | Integrated Hub Test | not | no hub model behind the root ports |
| 3.15 | Overcurrent Test | not | overcurrent inputs do not exist in the model |
| 3.16 | Hot Port Reset Test | test | super_speed_enumerates_and_loops_back (port reset of an enabled SuperSpeed port is a Hot Reset) |
| 3.17 | Field Test | not | a field test with real devices |
| 4.01 | Enable and Disable Slot Command Test | rule | XHCI-C9 XHCI-D2 XHCI-V5 |
| 4.02 | Address Device Command Test | rule | XHCI-C1 XHCI-C6 XHCI-C7 XHCI-C8 XHCI-P2 XHCI-V6 |
| 4.03 | Configure Endpoint Command Test | rule | XHCI-C2 XHCI-C3 XHCI-C4 XHCI-C5 XHCI-C12 XHCI-V7 |
| 4.04 | Evaluate Context Command Test | rule | XHCI-C7; run: full-speed enumeration evaluates the EP0 Max Packet Size |
| 4.05 | Reset Endpoint Command Test | rule | XHCI-C10 XHCI-V8; run counter recoveries |
| 4.06 | Stop Endpoint Command Test | rule | XHCI-V16; run counter stops |
| 4.07 | Set TR Dequeue Pointer Command Test | rule | XHCI-C11; run counter recoveries |
| 4.08 | Reset Device Command Test | test | run counter resets (tools/usbhc/run_all.sh) |
| 4.09 | Negotiate Bandwidth Command Test | not | optional command: answers TRB Error (optional_and_invalid_commands_answer_trb_error) |
| 4.10 | Set Latency Tolerance Value Command Test | not | optional command: answers TRB Error |
| 4.11 | Get Port Bandwidth Command Test | not | optional command: answers TRB Error |
| 4.12 | Force Header Command Test | not | optional command: answers TRB Error |
| 4.13 | Disable Slot Test | rule | XHCI-C9; run: every session ends with Disable Slot |
| 4.14 | Secondary Bandwidth Domain Test | not | no bandwidth management (the hub topology of 4.3.7 is modelled, its bandwidth domains are not) |
| 4.15 | Force Stopped Event Test | not | needs Force Event |
| 4.16 | Invalid Command Test | test | optional_and_invalid_commands_answer_trb_error |
| 4.17 | Set TR Dequeue Pointer - Streams | not | Set TR Dequeue Pointer for a stream is not issued by the driver: the Stream Context's dequeue pointer is read back after each TD (XHCI-V12) |
| 4.18 | Stream Array Bounds Checking | rule | XHCI-S3 XHCI-S4; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (Stream IDs 0, 65535 and beyond the array, Stream Context Types) |
| 4.19 | Configure All Endpoints Test | not | the loopback device has 3 - 5 endpoints, never 30 |
| 4.20 | Slot Speed Test | rule | XHCI-C7 XHCI-V6 (the slot speed follows the port speed; full, high and super speed runs) |
| 5.01 | Control Loopback Test | test | run counter control (tools/usbhc/run_all.sh) |
| 5.02 | Bulk Loopback Tests | test | run counters bulk_out bulk_in; init_enumerate_loopback_fs |
| 5.03 | Interrupt Loopback Test | test | run counter interrupt; interrupt_and_control_out |
| 5.04 | Isochronous Loopback Test | test | run counters iso_out iso_in |
| 5.05 | Control Loopback behind High Speed Hub Test | rule | XHCI-H1 XHCI-H3 XHCI-H4 XHCI-V13; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (control transfers to a full-speed function behind a High-speed hub, Route String 1) |
| 5.06 | Bulk Loopback behind High Speed Hub Test | rule | XHCI-H3; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (a bulk loopback through the hub) |
| 5.07 | Interrupt Loopback behind High Speed Hub Test | not | the interrupt endpoint of the function behind the hub is not exercised (the hub flow loops bulk data back) |
| 5.08 | Isochronous Loopback behind High Speed Hub Test | not | isochronous transfers through the hub are not exercised |
| 5.09 | Short Packet Test | rule | XHCI-V9; test short_packet_and_ring_wrap |
| 5.10 | Stall Error Test | rule | XHCI-V8; test stall_halts_the_endpoint_and_recovery_works |
| 5.11 | USB Transaction Error Test | not | needs transaction error injection on the bus |
| 5.12 | Babble Detected Error Test | not | needs babble injection |
| 5.13 | Bulk Stream Protocol Test | rule | XHCI-S1 XHCI-S2 XHCI-S3 XHCI-S4 XHCI-V12; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (a linear Primary Stream Array and a primary array with Secondary Stream Arrays, data looped back on each stream) |
| 5.14 | Immediate Data Transfer Test | rule | XHCI-T6 (Setup Stage IDT); IDT in Data Stage TRBs is executed by the model but not queued by the driver |
| 5.15 | Device Notification Test | not | device notifications are not modelled |
| 5.16 | Interrupt Interval Test | rule | XHCI-I1 XHCI-I2 XHCI-V18; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (three interrupt IN transfers one service interval apart) |
| 5.17 | Isochronous Interval Test | not | isochronous scheduling by Frame ID / interval is not modelled |
| 5.18 | Stopped Transfer Event Test | rule | XHCI-V16; test a_correct_extended_session_raises_nothing_for_20_seeds_on_every_device (Stop Endpoint on an IN TD the device NAKs: the Stopped event, then the restarted TD completes) |
| 5.19 | Mixed Traffic Test | test | two_devices_two_slots; the session mixes control, bulk, interrupt and isochronous |
| 5.23 | CErr Retries Test | not | needs error injection on the bus; retries are the usb crate host model's |
| 5.24 | Packets Pending Analyzer Test | not | needs a USB 3 bus analyzer |
| 5.25 | SetAddress Test | rule | XHCI-T9 |
| 5.26 | Ping Test | not | needs a bus analyzer (the usb crate's checker covers PING at the packet level) |
| 5.27 | Resume LFPS Test | not | needs a USB 3 bus analyzer |
| 5.28 | Isochronous Analyzer Test | not | needs a bus analyzer |
| 5.29 | Interrupt on Short Packet with no IOC Test | not | ISP without IOC is executed by the model (short-packet event rules) but never queued by the driver |
| 5.30 | Force Link PM Accept Analyzer Test | not | needs a USB 3 bus analyzer |
| 6.01 | Bus Traffic Analyzer Test | not | needs a bus analyzer |
| 6.02 | HCRST Analyzer Test | not | needs a bus analyzer |

99 tests: 34 checked by rules, 21 exercised by tests or runs, 44 not checkable (reasons above).
