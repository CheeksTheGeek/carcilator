<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon rule catalogue

One row per rule the checkers implement: Avalon-MM (`avalon::mm::Rule`), Avalon-ST (`avalon::st::Rule`) and interrupts
(`avalon::irq::Rule`). `ID` is stable; `Name` is the variant. A test (`crates/avalon/tests/av_rules.rs`, `catalogue_matches_checkers`)
parses this file and fails if a row has no `Rule`, a `Rule` has no row, or a `Rule` has no negative scenario; it prints the match
counts. Source `AV` = Avalon Interface Specifications 22.3 (see [README.md](README.md)); section numbers are those of that document.
"derived" rows follow from the transfer definitions rather than a literal statement; "hygiene" rows catch simulation-only defects; X rows
are signal-validity rules. Applicability: `cfg` = only when the interface has the signal / property.

## Avalon-MM checked rules

| ID | Name | Applies | Source | Rule |
|----|------|---------|--------|------|
| CMD-1 | ReadAndWrite | all | AV 3.2 (derived) | `read` and `write` are not asserted in the same cycle (a command is a read or a write transfer) |
| WR-1 | HoldChange | waitrequest | AV 3.2 waitrequest, 3.5.1, 3.5.5.1 | while `waitrequest` holds a command, `address`, `byteenable`, `writedata`, `burstcount`, `lock` do not change |
| WR-2 | CmdDropped | waitrequest | AV 3.2 waitrequest, 3.5.1 | a command that meets `waitrequest` stays presented (`read` / `write` not deasserted or swapped) until it is accepted |
| WR-3 | AllowanceExceeded | allowance > 0 | AV 3.3 waitrequestAllowance, 3.5.2 | during a `waitrequest` run at most `waitrequestAllowance` command cycles occur; after that `read` and `write` stay deasserted |
| BE-1 | ByteenableGap | byteenable | AV 3.2 byteenable | the asserted `byteenable` lanes are adjacent |
| BC-1 | BurstcountZero | burst | AV 3.2 burstcount, 3.5.5 | the `burstcount` of a burst command is at least 1 |
| BC-2 | BurstcountTooLarge | burst | AV 3.2 burstcount | `burstcount` does not exceed `2^(width-1)` |
| BC-3 | BurstFieldsChange | constantBurstBehavior | AV 3.3 constantBurstBehavior, 3.5.5.1 | with `constantBurstBehavior` the Host holds `address` and `burstcount` through every beat of a write burst |
| BC-4 | ReadInsideWriteBurst | burst | AV 3.5.5.1 | a write burst of `burstcount` n is n accepted write beats with nothing in between: no read command inside it |
| BC-5 | BurstBoundary | burstOnBurstBoundariesOnly | AV 3.3 burstOnBurstBoundariesOnly | a burst starts at a multiple of the maximum burst size |
| BB-1 | BeginBurstMisplaced | beginbursttransfer | AV 3.2 beginbursttransfer, 3.5.5.1 | `beginbursttransfer` is asserted only in the first cycle of a burst, not while `waitrequest` holds it and not on later beats |
| BB-2 | BeginBurstMissing | beginbursttransfer | AV 3.5.5 | the first cycle of a burst (`burstcount` > 1) has `beginbursttransfer` asserted |
| RD-1 | ReadDataValidExcess | rdv | AV 3.2 readdatavalid, 3.5.5.2 | `readdatavalid` is asserted once per accepted read beat: never with none outstanding |
| RD-2 | ReadTooEarly | rdv | AV 3.2 readdatavalid, 3.3 minimumResponseLatency | the response comes at least `minimumResponseLatency` (>= 1) cycles after the command was accepted |
| RD-3 | PendingReadsExceeded | rdv | AV 3.3 maximumPendingReadTransactions | at most `maximumPendingReadTransactions` read commands are outstanding |
| WRV-1 | WriteRespExcess | wrv | AV 3.2 writeresponsevalid, 3.5.6 | one `writeresponsevalid` per write command (burst), never with none outstanding |
| WRV-2 | WriteRespTooEarly | wrv | AV 3.2 writeresponsevalid, 3.3 minimumResponseLatency | the write response comes at least `minimumResponseLatency` cycles after the last beat was accepted |
| WRV-3 | PendingWritesExceeded | wrv | AV 3.3 maximumPendingWriteTransactions | at most `maximumPendingWriteTransactions` write responses are outstanding |
| RSP-1 | ResponseSameCycle | rdv, wrv | AV 3.5.6.2 | a read response and a write response (`response` is shared) are not issued in the same cycle |
| RSP-2 | ReservedResponse | response | AV 3.2 response | `response` is not the reserved encoding `01` when it is valid |
| LK-1 | LockIdle | lock | AV 3.2 lock | `lock` is asserted with a command, or inside an open locked sequence, not in an idle interface |
| LK-2 | LockNotReleased | lock | AV 3.2 lock | a locked sequence ends with a command that has `lock` deasserted (checked at the end of the test) |
| CF-1 | BurstNeedsPipeline | burst | AV 3.5.5 | a bursting interface has `waitrequest` and `readdatavalid` (configuration check) |
| CF-2 | SignalNotConfigured | all | AV 3.2 (derived) | `readdatavalid` / `writeresponsevalid` are asserted only on an interface that has them |
| X-1 | XCtl | all | AV 3.2 (derived) | `read`, `write` are never X/Z; address, byteenable, burstcount, lock and write data are not X/Z in a command cycle |
| X-2 | XWait | waitrequest | AV 3.2 waitrequest (derived) | `waitrequest` is not X/Z while a command is presented |
| X-3 | XResp | all | AV 3.2 readdata, readdatavalid, response (derived) | `readdatavalid` / `writeresponsevalid` are not X/Z; `readdata` and `response` are not X/Z when valid |
| SYS-1 | Timeout | all | hygiene | no command accepted and no response for more than `timeout` cycles while one is outstanding |
| SYS-2 | OutstandingAtEnd | all | hygiene | at `finish()` a command, a write burst or a response is still outstanding |

## Avalon-ST checked rules

| ID | Name | Applies | Source | Rule |
|----|------|---------|--------|------|
| ST-1 | ValidNotReadyCycle | readyLatency > 0 | AV 5.2 ready, 5.4 readyLatency / readyAllowance, 5.9.1 | with `readyLatency` > 0 `valid` is asserted only in a ready cycle (`ready` asserted `readyLatency` cycles earlier) or while `ready` is LOW within `readyAllowance` transfers of its falling |
| PK-1 | SopInPacket | packets | AV 5.11 startofpacket | `startofpacket` is not asserted on a transferred beat inside an open packet |
| PK-2 | DataOutsidePacket | packets | AV 5.11 startofpacket / endofpacket | a transferred beat without `startofpacket` is inside an open packet |
| PK-3 | EmptyTooLarge | packets | AV 5.11 empty | `empty` on the `endofpacket` beat is smaller than the symbols per beat |
| CH-1 | ChannelRange | maxChannel > 0 | AV 5.2 channel, 5.4 maxChannel | `channel` does not exceed `maxChannel` |
| SCF-1 | ReadyLatencyAllowance | readyLatency > 0 | AV 5.4 readyAllowance (footnote 1) | `readyAllowance` is at least `readyLatency` (configuration check) |
| SCF-2 | ReadyParams | all | AV 5.4 readyLatency, readyAllowance | `readyLatency` and `readyAllowance` are within 0..8 (configuration check) |
| SX-1 | XValid | all | AV 5.2 valid (derived) | `valid` is not X/Z |
| SX-2 | XReady | ready | AV 5.2 ready (derived) | `ready` is not X/Z |
| SX-3 | XPayload | all | AV 5.2 valid (derived) | data, packet signals, `channel`, `error` are not X/Z on a transferred beat |
| SSYS-1 | Timeout | ready | hygiene | `valid` is held for more than `timeout` cycles without a transfer |
| SSYS-2 | PacketOpenAtEnd | packets | hygiene | at `finish()` a packet was started and not ended |

## Interrupt checked rules

| ID | Name | Applies | Source | Rule |
|----|------|---------|--------|------|
| IRQ-1 | IrqDropped | all | AV 4.1 (irq must be asserted until acknowledged on the associated agent) | an `irq` bit does not fall unless an acknowledging access to the agent was accepted since it rose |
| IRQ-2 | XIrq | all | AV 4.1 (derived) | `irq` is not X/Z |
| CR-1 | ValidWithoutCredit | credit | AV 6.2 valid, 6.2.2 | `valid` is asserted only while the Source holds credit; credit handed out by `update` can be used from the next cycle, not in the cycle of the `update` |
| CR-2 | CreditOverflow | credit | AV 6.2.2 (credits are cumulative), Table 21 maxCredit | the credit outstanding (handed out by `update`, neither used by a `valid` cycle nor returned by `return_credit`) never exceeds `maxCredit` |
| CR-3 | UpdateWithData | credit | AV 6.2.2 | a Sink that has handed out `maxCredit` credits does not send an `update` in the cycle in which it receives data (no combinational loop) |
| CR-4 | ReturnWithoutCredit | credit | AV 6.2 return_credit, 6.2.3 | `return_credit` (one credit given back) is asserted only while the Source holds credit |
| CR-5 | CreditRange | credit | AV 6.2 credit, Table 21 maxCredit | the `credit` value of an `update` is at most `maxCredit` (the bus is ceil(log2(maxCredit + 1)) bits wide) |
| CR-6 | XUnknown | credit | AV 6.2 valid, update, return_credit, credit (derived) | `valid`, `update`, `return_credit`, the `credit` value of an `update` and the payload of a `valid` cycle are not X/Z |
| CSYS-1 | Timeout | credit | hygiene | no data and no `update` for `timeout` cycles (a Sink that never hands credit back starves the Source) |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | the address of a Host is a byte address that aligns to the data width; the interconnect translates it to the Agent's word address | AV 3.2 address, 3.6 | the models and the pins carry the Agent's word address, so misalignment cannot be expressed; bridges do the translation (`addressUnits` words) |
| NC-2 | an Agent should assert `waitrequest` in reset; an Agent may assert it in idle cycles; a Host may start a command while it is asserted | AV 3.2 waitrequest | recommendation and permissions |
| NC-3 | with fixed latency `readLatency` the Agent presents `readdata` that many cycles after acceptance (no `readdatavalid`) | AV 3.3 readLatency, 3.5.4.2 | the checker cannot tell valid data from garbage; the Host scoreboard compares it and the X rule covers undefined values |
| NC-4 | fixed wait states `readWaitTime` / `writeWaitTime` / `setupTime` / `holdTime` for interfaces without `waitrequest` | AV 3.3, 3.5.3 | gap: not modelled (timing properties of asynchronous peripherals) |
| NC-5 | `linewrapBursts`: wrapping burst address order | AV 3.3, 3.5.5.3 | gap: the models use incrementing bursts; the address sequence is internal to the Agent |
| NC-6 | `burstcountUnits` symbols, `addressUnits` symbols, `alwaysBurstMaxBurst` | AV 3.3 | gap: words and word counts only; `alwaysBurstMaxBurst` is a Host habit with no protocol consequence |
| NC-7 | responses return in command issue order; a write burst gets exactly one response; a read burst of n gets n responses | AV 3.5.6, 3.5.6.1 | covered by RD-1 / WRV-1 (counting) and the Host scoreboard (order and content); a fewer-beats-than-requested error shows as SYS-2 |
| NC-8 | `debugaccess`, Platform Designer interconnect behaviour (arbitration lock, burst adaptation, command suppression for `byteenable` 0) | AV 3.2, 3.5.5 | interconnect, not interface behaviour |
| NC-9 | `lock` retains arbitration for a sequence | AV 3.2 lock | needs an arbiter; only the Host-side lock signalling is checked (LK-1, LK-2) |
| NC-10 | Avalon-ST `beatsPerCycle` > 1, `firstSymbolInHighOrderBits`, `dataBitsPerSymbol` other than 8, `errorDescriptor`, `emptyWithinPacket` | AV 5.4 | gap: byte symbols, one beat per cycle, `empty` valid on the last beat only |
| NC-11 | the sink checks `empty` only on `endofpacket` cycles; the source may drive any `data` or `valid`-qualified signal when `valid` is LOW | AV 5.11, 5.8 | permissions |
| NC-12 | readyLatency / readyAllowance adaptation between interfaces with different values | AV 5.9.1 Table 19 | needs both ends of a connection; the models take one configuration |
| NC-13 | Avalon-ST credit interfaces: `error`, `channel`, per-symbol and per-packet user signals; `firstSymbolInHighOrderBits`; the arbitrary-delay credit path of an interconnect | AV 6.2, 6.3 | gap: the credit interface is modelled with data, packets (`startofpacket` / `endofpacket` / `empty`), `update`, `credit`, `return_credit` (rows CR-*); the models register every output, so the path has a one-cycle delay each way |
| NC-14 | clock and reset interfaces (clock source / sink properties, reset sink / source) | AV chapter 2 | gap: every model takes one clock and one reset; only the reset level is used |
| NC-15 | conduit and tristate-conduit interfaces carry arbitrary roles; no protocol | AV chapters 7, 8 | nothing to check: roles and widths are user defined, matching is a connection property |
| NC-16 | interrupt receiver priority (bit 0 first) and the receiver's servicing latency | AV 4.2 | implementation defined; the Receiver model services lowest bit first |
