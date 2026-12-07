<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# USB host controller rule catalogue

Generated from the rule enums by `crates/usbhc/tests/catalogue.rs` (`USBHC_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.
`ID` is stable. `Source` is the document and section; `defined here` marks a number the specification leaves open. Every row has a negative test that must report exactly that ID.

## xHCI (`usbhc::xhci::checker::Rule`)

R = registers and initialisation, D = doorbells, T = rings and TRBs, C = commands and contexts, P = ports, V = what the controller shows the driver. Source: Intel xHCI Revision 2.0 by section.

| ID | Name | Source | Rule |
|----|------|--------|------|
| XHCI-R1 | RunBeforeInit | xHCI 2.0 4.2; 5.4.1 (R/S) | Run/Stop is set only after MaxSlotsEn, DCBAAP, the command ring (CRCR) and the primary event ring (ERSTBA) are programmed |
| XHCI-R2 | WriteWhileNotReady | xHCI 2.0 5.4.2 (CNR), 4.2 | no Doorbell or Operational register other than USBSTS is written while Controller Not Ready is set (after a reset until CNR reads 0) |
| XHCI-R3 | MaxSlotsEn | xHCI 2.0 5.4.7 (CONFIG), 5.3.3 (HCSPARAMS1) | CONFIG.MaxSlotsEn is not greater than HCSPARAMS1.MaxSlots |
| XHCI-R4 | DcbaapAlign | xHCI 2.0 5.4.6 (DCBAAP), Table 6-1 | the DCBAAP pointer is 64-byte aligned |
| XHCI-R5 | CrcrAlign | xHCI 2.0 5.4.5 (CRCR), 4.9.3, Table 6-1 | the Command Ring Pointer written to CRCR is 64-byte aligned |
| XHCI-R6 | ErstszMax | xHCI 2.0 5.5.2.3.1 (ERSTSZ), 5.3.4 (ERST Max) | ERSTSZ is not greater than 2^ERST Max |
| XHCI-R7 | ErstbaOrder | xHCI 2.0 4.9.4 (rules for operation of an Event Ring) | ERSTSZ and ERDP are written before ERSTBA, which starts the Event Ring |
| XHCI-R8 | ErstbaAlign | xHCI 2.0 5.5.2.3.2 (ERSTBA), Table 6-1 | the ERST base address is 64-byte aligned |
| XHCI-R9 | ErstSegment | xHCI 2.0 4.9.4, 6.5, Table 6-1 | every Event Ring segment holds at least 16 TRBs, is 64-byte aligned and does not cross a 64 KB boundary |
| XHCI-R10 | ErdpPastEvents | xHCI 2.0 4.9.4, 5.5.2.3.3 (ERDP) | ERDP points at the first Event TRB not yet processed: never past the Event Ring Enqueue Pointer (the first TRB whose cycle bit mismatches) |
| XHCI-D1 | DoorbellTarget | xHCI 2.0 5.6 (Doorbell Registers) | the host controller doorbell (DB 0) is written with DB Target 0; a device slot doorbell with an endpoint DCI of 1..31 |
| XHCI-D2 | DoorbellSlot | xHCI 2.0 5.6, 4.6.3 (Enable Slot) | a device slot doorbell is rung only for a slot that is enabled (Enable Slot completed, within MaxSlotsEn) |
| XHCI-T1 | CycleBit | xHCI 2.0 4.9.2, 4.9.3 (Cycle bit, Producer Cycle State) | every TRB the driver hands over before a doorbell carries the ring's Producer Cycle State (a TRB with the wrong cycle bit is invisible to the xHC) |
| XHCI-T2 | LinkToggle | xHCI 2.0 4.11.5.1 (Link TRB), 4.9.2.2 | the Link TRB that returns to the start of a ring has Toggle Cycle set |
| XHCI-T3 | Boundary64k | xHCI 2.0 6.4.1 (Transfer TRBs, Note) | a data buffer described by one Transfer TRB does not span a 64 KB boundary |
| XHCI-T4 | TrbLength | xHCI 2.0 6.4.1.1 (Normal TRB, TRB Transfer Length) | TRB Transfer Length is at most 64 KB (65536) |
| XHCI-T5 | TdSize | xHCI 2.0 4.11.2.4 (TD Size), 6.4.1.1 | TD Size is the number of packets still to be sent after this TRB: ceil((TD length - bytes through this TRB) / Max Packet Size), at most 31, 0 on the last TRB |
| XHCI-T6 | SetupStage | xHCI 2.0 6.4.1.2.1 (Setup Stage TRB) | a Setup Stage TRB has IDT = 1 and TRB Transfer Length 8 |
| XHCI-T7 | TransferType | xHCI 2.0 6.4.1.2.1 (TRT), 4.11.2.2 | the Setup Stage Transfer Type is 0 without a Data Stage, 3 (IN) or 2 (OUT) with one, matching wLength and the direction bit of bmRequestType, and the Data Stage DIR agrees |
| XHCI-T8 | StatusDirection | xHCI 2.0 6.4.1.2.3 (Status Stage TRB, DIR), 4.11.2.2 | the Status Stage DIR is opposite to the data stage direction (IN when there is no data stage) |
| XHCI-T9 | SetAddressOnRing | xHCI 2.0 4.6.5 (Address Device, Note) | no SET_ADDRESS request is queued on the Default Control Endpoint transfer ring |
| XHCI-C1 | AddressFlags | xHCI 2.0 4.6.5 (Address Device) | an Address Device Input Control Context has A0 and A1 set and every other Add and Drop flag clear, and Slot Context Entries 1 |
| XHCI-C2 | DropFlags | xHCI 2.0 4.6.6 (Configure Endpoint), 6.2.5.1 | a Configure Endpoint Input Control Context never drops the Slot Context or EP0 (D0 and D1 are 0) |
| XHCI-C3 | ContextEntries | xHCI 2.0 4.6.6, 6.2.2 (Context Entries) | Slot Context Context Entries is at least the DCI of the highest endpoint added |
| XHCI-C4 | EpTypeDirection | xHCI 2.0 6.2.3 (EP Type), 4.5.1 | an Endpoint Context's EP Type matches its DCI: even DCI is an OUT type, odd DCI an IN type, DCI 1 Control |
| XHCI-C5 | EpMaxPacket | xHCI 2.0 6.2.3 (Max Packet Size), 4.8.2 | Max Packet Size of an added Endpoint Context is nonzero |
| XHCI-C6 | RootPort | xHCI 2.0 4.3.3, 6.2.2 (Root Hub Port Number) | Address Device's Slot Context names a Root Hub Port Number from 1 to MaxPorts |
| XHCI-C7 | Ep0Mps | xHCI 2.0 4.3.3, 4.6.5, 4.6.7 | the Default Control Endpoint's Max Packet Size is legal for the slot's speed: 8 (low), 8 / 16 / 32 / 64 (full), 64 (high), 512 (SuperSpeed) |
| XHCI-C8 | InputCtxAlign | xHCI 2.0 6.4.3.4 - 6.4.3.6, Table 6-1 | the Input Context Pointer of Address Device, Configure Endpoint and Evaluate Context is 64-byte aligned |
| XHCI-C9 | SlotIdValid | xHCI 2.0 6.4.3, 4.6.3 - 4.6.11 (Slot ID) | a command that operates on a slot carries the Slot ID of an enabled slot (1..MaxSlotsEn) |
| XHCI-C10 | ResetEpState | xHCI 2.0 4.6.8 (Reset Endpoint) | Reset Endpoint is issued only for an endpoint in the Halted state (after an error event) |
| XHCI-C11 | SetTrDeqState | xHCI 2.0 4.6.10 (Set TR Dequeue Pointer) | Set TR Dequeue Pointer is issued only for an endpoint in the Stopped or Error state |
| XHCI-C12 | SlotStateConfig | xHCI 2.0 4.6.6, 4.5.3 (Slot States) | Configure Endpoint and Evaluate Context are issued only for a slot that has been addressed |
| XHCI-C13 | CrcrWhileRunning | xHCI 2.0 5.4.5 (CRCR, CRR) | the Command Ring Pointer is not written while the command ring is running (only CS / CA are) |
| XHCI-P1 | PortscChangeBits | xHCI 2.0 5.4.8 (PORTSC, RW1C status change bits) | a PORTSC write sets a status change bit (CSC, PEC, WRC, OCC, PRC, PLC, CEC) only when the last read showed it set (writing 1 clears it) |
| XHCI-P2 | AddressPortEnabled | xHCI 2.0 4.3.1, 4.3.3 | Address Device is issued only for a root port that is enabled (PED = 1) after port reset |
| XHCI-V1 | CmdEventPointer | xHCI 2.0 6.4.2.2 (Command Completion Event), 4.9.3 | a Command Completion Event's Command TRB Pointer is the address of the oldest outstanding command (commands complete in ring order) |
| XHCI-V2 | XferEventPointer | xHCI 2.0 6.4.2.1 (Transfer Event) | a Transfer Event's TRB Pointer is the address of a TRB on the ring of the endpoint named by its Slot ID and Endpoint ID |
| XHCI-V3 | EventCode | xHCI 2.0 6.4.5 (TRB Completion Codes), 6.4.6 | an event's TRB Type is an event type and its Completion Code is one of the defined codes |
| XHCI-V4 | PortEventId | xHCI 2.0 6.4.2.3 (Port Status Change Event) | a Port Status Change Event names a Port ID from 1 to MaxPorts |
| XHCI-V5 | EnableSlotId | xHCI 2.0 4.6.3, 6.4.2.2 | a successful Enable Slot returns a Slot ID of 1..MaxSlotsEn that is not already in use |
| XHCI-V6 | AddressState | xHCI 2.0 4.6.5, 6.2.2, 6.2.3 | after a successful Address Device the Output Slot Context is Addressed (Default with BSR) and the default control endpoint is Running |
| XHCI-V7 | ConfigState | xHCI 2.0 4.6.6 | after a successful Configure Endpoint the added endpoints are Running, the dropped ones Disabled and the slot Configured |
| XHCI-V8 | HaltState | xHCI 2.0 4.10.2.1 (Stall Error), 4.8.3 | an endpoint that reported a Stall Error, USB Transaction Error or Babble Detected Error is in the Halted state in its Output Endpoint Context |
| XHCI-V9 | ResidualLength | xHCI 2.0 6.4.2.1 (TRB Transfer Length of a Transfer Event) | the residual of a Transfer Event is at most the TRB Transfer Length of the TRB it names |
| XHCI-V10 | CapOffsets | xHCI 2.0 5.3.7 (DBOFF), 5.3.8 (RTSOFF) | DBOFF is 4-byte aligned and RTSOFF 32-byte aligned |
| XHCI-V11 | CapSanity | xHCI 2.0 5.3.3 (HCSPARAMS1) | MaxSlots, MaxIntrs and MaxPorts are at least 1 |
| XHCI-S1 | StreamsSsBulk | xHCI 2.0 6.2.3 (Max Primary Streams) | Max Primary Streams is nonzero only for a SuperSpeed Bulk endpoint (it is 0 for control, isochronous and interrupt endpoints and for every non-SuperSpeed endpoint) |
| XHCI-S2 | StreamsMax | xHCI 2.0 6.2.3 (Max Primary Streams, LSA), 5.3.6 (MaxPSASize) | Max Primary Streams is at most HCCPARAMS1.MaxPSASize, and at most 7 when the Linear Stream Array flag is 0 |
| XHCI-S3 | StreamDoorbell | xHCI 2.0 5.6 (DB Stream ID), 4.12 | a doorbell of a streams endpoint carries a Stream ID that is not 0, 65534 (Prime) or 65535 (No Stream) and that its Primary Stream Array can address; a doorbell of an endpoint without streams carries 0 |
| XHCI-S4 | StreamContext | xHCI 2.0 6.2.4 (Stream Context Type), 4.12.2 | the Stream Context a doorbell selects has a Stream Context Type its array allows: Primary Transfer Ring (1) in a linear array, Primary Transfer Ring or a Secondary Stream Array of 8 .. 256 entries (2 .. 7) otherwise, Secondary Transfer Ring (0) in a Secondary Stream Array |
| XHCI-V12 | StreamDeq | xHCI 2.0 4.6.9 (Stop Endpoint), 4.12.1, 6.2.4 (Stream Context, TR Dequeue Pointer) | once an endpoint is stopped (Stop Endpoint) after a TD of a stream completed, the TR Dequeue Pointer of the stream's Stream Context has moved past the TD |
| XHCI-H1 | RouteString | xHCI 2.0 6.2.2 (Route String), 4.3.3 | a Route String is a path of hub ports from the root: nibbles from the lowest up are nonzero until the path ends, with no nonzero nibble above a zero one |
| XHCI-H2 | HubPorts | xHCI 2.0 6.2.2 (Hub, Number of Ports), 4.6.6 | a Slot Context that sets Hub = 1 has Number of Ports of at least 1 |
| XHCI-H3 | TtFields | xHCI 2.0 4.3.7 (Low-Speed/Full-Speed Device Support), 6.2.2 (Parent Hub Slot ID, Parent Port Number) | Parent Hub Slot ID and Parent Port Number are nonzero for a Low- or Full-speed device behind a High-speed hub and zero for every other device |
| XHCI-H4 | ParentIsHub | xHCI 2.0 4.3.7, 6.2.2 (Parent Hub Slot ID) | a nonzero Parent Hub Slot ID names an enabled slot whose Slot Context has Hub = 1 |
| XHCI-V13 | HubContext | xHCI 2.0 4.6.6, 6.2.2 (Hub, Number of Ports) | after a successful Configure Endpoint that sets Hub = 1 the Output Slot Context shows the Hub flag and the Number of Ports of the Input Slot Context |
| XHCI-L1 | PlsStrobe | xHCI 2.0 5.4.8 (PORTSC, LWS), 4.15.1 | a PORTSC write with a nonzero Port Link State field has the Port Link State Write Strobe set (without it the field is ignored) |
| XHCI-L2 | SuspendEnabled | xHCI 2.0 4.15.1 (Port Suspend) | a port is suspended (PLS = U3) only while it is enabled and not yet suspended (PED = 1, PLS < 3) |
| XHCI-L3 | U1Timeout | xHCI 2.0 5.4.9.1 (Table 5-30, U1 Timeout) | the U1 Timeout of a USB 3 port is 00h .. 7Fh or FFh; 80h .. FEh are reserved |
| XHCI-L4 | L1DeviceSlot | xHCI 2.0 5.4.9.2 (Table 5-31, L1 Device Slot), 4.23.5.1 | an L1 request (PLS = 2 on a USB 2 port) is made with PORTPMSC.L1 Device Slot naming the slot of the device attached to the port |
| XHCI-L5 | SuspendStops | xHCI 2.0 4.15.1.1 (Selective Suspend) | every endpoint of the device is stopped (Stop Endpoint with SP = 1) before its port is suspended |
| XHCI-L6 | HleBesl | xHCI 2.0 4.23.5.1.1.1 (Hardware Controlled LPM), 5.4.11 (HIRDM) | with HIRD mode 1 (PORTHLPMC.HIRDM = 1) the BESL field of PORTPMSC is smaller than the BESLD field of PORTHLPMC |
| XHCI-L7 | HleNoL1 | xHCI 2.0 4.23.5.1.1.1 (Hardware Controlled LPM) | while Hardware LPM is enabled (HLE = 1) software does not request L1 (PORTSC write with PLS = 2 and LWS = 1) |
| XHCI-L8 | HleMaxExit | xHCI 2.0 4.23.5.1.1.1 (Note), 4.23.5.2 (Max Exit Latency) | Hardware LPM is enabled only when the Slot Context of the device named by L1 Device Slot has a nonzero Max Exit Latency |
| XHCI-V19 | SpontaneousL1 | xHCI 2.0 4.23.5.1.1.1 (If Hardware LPM is disabled, the LPM Timer is disabled) | a USB 2 port with HLE = 0 stays in U0 unless software requested L1 (the controller never starts L1 on its own) |
| XHCI-V14 | PlsReached | xHCI 2.0 4.15.1, 4.23.5.1, 5.4.8 (PLS, PLC) | a Port Link State request (U3, L1, U0 / Resume) has taken effect when PORTSC is read one frame later (defined here: 1000 clocks, 8 microframes): PLS shows the requested state |
| XHCI-E1 | BeiIoc | xHCI 2.0 6.4.1.1 (BEI) | a TRB with BEI also has IOC: BEI only blocks the interrupt of the Transfer Event IOC generates |
| XHCI-E2 | EntEventData | xHCI 2.0 4.12.3 (Evaluate Next TRB), 6.4.1.1 (ENT) | a TRB with ENT is chained to an Event Data TRB (defined here from 4.12.3: ENT forces the terminating Event Data TRB of a stream) |
| XHCI-V15 | BeiNoInterrupt | xHCI 2.0 4.17.5 (Interrupt Blocking), 6.4.1.1 (BEI) | a Transfer Event generated by a TRB with BEI does not set Interrupt Pending (IMAN.IP) |
| XHCI-V16 | StoppedEvent | xHCI 2.0 4.6.9 (Stop Endpoint), 6.4.5 (Stopped completion codes) | Stop Endpoint on an endpoint with a TD in progress is preceded by a Transfer Event with completion code Stopped (26), Stopped - Length Invalid (27) or Stopped - Short Packet (28) |
| XHCI-V17 | PaeEventData | xHCI 2.0 4.10.1.1.1 (Short Transfers when using Event Data TRBs), 5.3.6 (PAE) | with HCCPARAMS1.PAE = 1 an Event Data TRB with IOC behind a short packet generates its Event Data event |
| XHCI-I1 | IntervalRange | xHCI 2.0 6.2.3.6 (Interval), Table 6-12 | the Interval of an interrupt or isochronous endpoint is in the range of its type and speed: 3 - 10 for a Low- / Full-speed interrupt, 3 - 18 for a Full-speed isochronous, 0 - 15 for a High- / SuperSpeed interrupt or isochronous endpoint |
| XHCI-I2 | EsitPayload | xHCI 2.0 6.2.3 (Max ESIT Payload), 6.2.3.8 | the Max ESIT Payload of an interrupt or isochronous endpoint is at least Max Packet Size x (Max Burst Size + 1) and at most 48 KB (HCCPARAMS2.LEC = 0) |
| XHCI-V18 | ServiceInterval | xHCI 2.0 4.14.3 (Interrupt Transfer Ring Scheduling), 6.2.3.6 | an interrupt endpoint is served once per service interval: two Transfer Events of one interrupt endpoint are at least 2^Interval microframes apart (defined here: the microframe is the controller's CLK_PER_UFRAME clocks, the driver observes events with a granularity of 16 clocks) |

## UHCI (`usbhc::uhci::UhciRule`)

Source: Intel Universal Host Controller Interface Design Guide, revision 1.1.

| ID | Name | Source | Rule |
|----|------|--------|------|
| UHCI-R1 | FlbaseAlign | UHCI 1.1 2.1.5 (FLBASEADD) | the Frame List Base Address is 4 KB aligned (bits 11:0 are zero) |
| UHCI-R2 | RunBeforeFlbase | UHCI 1.1 2.1.1 (USBCMD Run/Stop), 2.1.5 | Run/Stop is set only after FLBASEADD has been programmed |
| UHCI-R3 | FrnumWhileRunning | UHCI 1.1 2.1.4 (FRNUM) | FRNUM is written only while the controller is halted (Run/Stop = 0): a write while it runs is ignored |
| UHCI-P1 | PortReset | UHCI 1.1 2.1.7 (PORTSC, Port Reset); USB 2.0 7.1.7.5 | the port reset is held at least the minimum reset time (defined here: 400 controller clocks, the specification's 50 ms scaled to the model's 200-clock frame) |
| UHCI-P2 | PortscChange | UHCI 1.1 2.1.7 (CSC, PEC are write-1-to-clear) | a PORTSC write sets a status change bit only when the last read showed it set |
| UHCI-T1 | TdAlign | UHCI 1.1 3.2, 3.2.1 (TD link pointer bits 31:4) | a transfer descriptor is 16-byte aligned |
| UHCI-T2 | TdMaxLen | UHCI 1.1 3.2.3 (TD token, MaxLen) | MaxLen is the length minus one, at most 0x4FF (1280 bytes), or 0x7FF for a null data packet |
| UHCI-T3 | SetupToggle | UHCI 1.1 3.2.3 (D), USB 2.0 8.5.3 | a SETUP TD has data toggle 0 and MaxLen 7 (8 bytes) |
| UHCI-T4 | ToggleFlip | UHCI 1.1 3.2.3 (D), USB 2.0 8.6 | successive TDs of an endpoint alternate the data toggle |
| UHCI-T5 | StaleStatus | UHCI 1.1 3.2.2 (TD control and status) | a TD is queued with every status bit but Active clear: no stale error bits or actual length |
| UHCI-T6 | TdPid | UHCI 1.1 3.2.3 (PID) | the PID of a TD is IN (69h), OUT (E1h) or SETUP (2Dh) |
| UHCI-Q1 | QhAlign | UHCI 1.1 3.3.1 (QH link pointer bits 31:4) | a queue head is 16-byte aligned |
| UHCI-V1 | ActLen | UHCI 1.1 3.2.2 (ActLen) | a retired TD's actual length (ActLen, length minus one) is at most the MaxLen of its token |
| UHCI-V2 | StallActive | UHCI 1.1 3.2.2 (Stalled), 4.1.5 | a TD that reports Stalled has Active cleared |

## OHCI (`usbhc::ohci::OhciRule`)

Source: OpenHCI Open Host Controller Interface Specification for USB, release 1.0a.

| ID | Name | Source | Rule |
|----|------|--------|------|
| OHCI-R1 | HccaAlign | OHCI 1.0a 7.2.1 (HcHCCA), 4.4 | the HCCA is 256-byte aligned (HcHCCA bits 7:0 are zero) |
| OHCI-R2 | Fsmps | OHCI 1.0a 5.1.1.4 (sample initialisation), 7.3.1 (HcFmInterval) | FSLargestDataPacket is ((FrameInterval - 210) * 6) / 7 for the programmed FrameInterval |
| OHCI-R3 | PeriodicStart | OHCI 1.0a 7.3.4 (HcPeriodicStart) | HcPeriodicStart is below the frame interval |
| OHCI-R4 | OperationalBeforeHcca | OHCI 1.0a 5.1.1.4, 7.1.2 (HcControl HCFS), 7.2.1 | the controller is put into USBOPERATIONAL only after HcHCCA is programmed |
| OHCI-R5 | ClfEmptyHead | OHCI 1.0a 7.1.3 (ControlListFilled), 7.2.3 | ControlListFilled / BulkListFilled is set only when the list head register holds an endpoint descriptor |
| OHCI-P1 | StatusChange | OHCI 1.0a 7.1.4 (HcInterruptStatus), 7.4.4 (HcRhPortStatus: change bits are write-1-to-clear) | a write to HcInterruptStatus or a port status register sets a bit only when the last read showed it set |
| OHCI-T1 | DescriptorAlign | OHCI 1.0a 4.2.1 (ED), 4.3.1.1 (TD) | endpoint and transfer descriptors reachable from a list are 16-byte aligned |
| OHCI-T2 | EdMps | OHCI 1.0a 4.2.2 (MPS) | an endpoint descriptor that is not skipped has MaximumPacketSize greater than 0 |
| OHCI-T3 | SetupToggle | OHCI 1.0a 4.3.1.3.4 (sequence bits), USB 2.0 8.5.3 | the SETUP TD of a control transfer selects an explicit DATA0 toggle (T = 10b) |
| OHCI-T4 | BufferSpan | OHCI 1.0a 4.3.1.3.1 (buffer address determination) | a TD buffer (CurrentBufferPointer to BufferEnd) lies in at most two adjacent 4 KB pages |
| OHCI-T5 | ChainTail | OHCI 1.0a 4.2.3, 4.6 (TailP) | the TD chain of an endpoint descriptor, from HeadP, reaches TailP |
| OHCI-V1 | FrameNumber | OHCI 1.0a 4.4.2.2 (HccaFrameNumber), 7.3.3 | HccaFrameNumber equals HcFmNumber (at most one frame behind) |
| OHCI-V2 | CompletionCode | OHCI 1.0a 4.3.1.3.3 (condition codes), 4.6 | a TD on the done queue carries a completion code other than NOT ACCESSED |

## EHCI (`usbhc::ehci::EhciRule`)

Source: Intel Enhanced Host Controller Interface Specification for USB, revision 1.0.

| ID | Name | Source | Rule |
|----|------|--------|------|
| EHCI-R1 | PeriodicBaseAlign | EHCI 1.0 2.3.6 (PERIODICLISTBASE) | the Periodic Frame List Base Address is 4 KB aligned |
| EHCI-R2 | AsyncAddrAlign | EHCI 1.0 2.3.7 (ASYNCLISTADDR) | the Asynchronous List Address is 32-byte aligned |
| EHCI-R3 | AseBeforeAsyncAddr | EHCI 1.0 2.3.1 (Asynchronous Schedule Enable), 4.1 | the asynchronous schedule is enabled only after ASYNCLISTADDR has been programmed |
| EHCI-R4 | ResetWhileRunning | EHCI 1.0 2.3.1 (Host Controller Reset) | HCRESET is written only while the controller is halted (USBSTS.HCHalted = 1) |
| EHCI-R5 | PortReset | EHCI 1.0 2.3.9 (Port Reset); USB 2.0 7.1.7.5 | the port reset is held long enough for the reset sequence (defined here: 200 controller clocks, the 50 ms root hub reset scaled to the model's 50-clock microframe) |
| EHCI-R6 | PortscChange | EHCI 1.0 2.3.9 (CSC, PEC are write-1-to-clear) | a PORTSC write sets a status change bit only when the last read showed it set |
| EHCI-T1 | QtdAlign | EHCI 1.0 3.5.1 (Next qTD Pointer), 3.6 (queue head), 3.1 (link pointers) | qTD and queue head pointers are 32-byte aligned (pointer bits 4:1 are zero) |
| EHCI-T2 | TotalBytes | EHCI 1.0 3.5.3 (qTD token: Total Bytes to Transfer) | Total Bytes to Transfer is at most 5 * 4096 = 20480 |
| EHCI-T3 | HeadH | EHCI 1.0 3.6.2 (H bit), 4.8.3, 2.3.7 | the queue head ASYNCLISTADDR names has Head of Reclamation List Flag set |
| EHCI-T4 | SetupQtd | EHCI 1.0 3.5.3 (PID Code, Data Toggle), USB 2.0 8.5.3 | a SETUP qTD transfers exactly 8 bytes with data toggle 0 |
| EHCI-T5 | QtdStatus | EHCI 1.0 3.5.3 (Status) | a qTD is queued with every status bit except Active clear |
| EHCI-T6 | StatusToggle | EHCI 1.0 3.5.3 (Data Toggle), USB 2.0 8.5.3 | the status stage qTD of a control transfer has data toggle 1 |
| EHCI-T7 | EpsValue | EHCI 1.0 3.6.2 (EPS: 00 full, 01 low, 10 high, 11 reserved) | a queue head's Endpoint Speed is not the reserved value 3 |
| EHCI-V1 | TotalBytesGrew | EHCI 1.0 4.10.4 (Write Back qTD), 3.5.3 | a retired qTD reports at most the Total Bytes to Transfer it was queued with |
| EHCI-V2 | HaltedActive | EHCI 1.0 4.10.4, 3.5.3 (Status: Halted, Active) | a qTD that reports Halted has Active cleared |
