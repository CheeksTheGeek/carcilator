<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon signals, properties and transfers

## Avalon-MM signal roles ([AV 3.2])

| Role | Dir (host) | Width | Meaning |
|------|-----------|-------|---------|
| `address` | out | 1..64 | agent word address in the models (`addressUnits` words) |
| `byteenable` | out | data bytes | byte lanes of the transfer; the asserted lanes of one transfer are adjacent; a write with all zero is a legal transaction |
| `read`, `write` | out | 1 | command; if present `readdata` / `writedata` is required |
| `writedata` / `readdata` | out / in | 8..1024 | data |
| `readdatavalid` | in | 1 | one assertion per returned word (pipelined / burst reads); at least one cycle after the command is accepted |
| `writeresponsevalid` | in | 1 | one assertion per write command (burst), at least one cycle after the last beat is accepted |
| `response` | in | 2 | 00 OKAY, 01 reserved, 10 SLVERR, 11 DECODEERROR; shared by reads and writes (not in the same cycle) |
| `waitrequest` | in | 1 | the agent cannot take the command; the host holds the control signals (except `beginbursttransfer`) |
| `burstcount` | out | 1..11 | words of a burst, minimum 1, maximum `2^(width-1)`; first beat of a write burst, the command of a read burst |
| `beginbursttransfer` | out | 1 | HIGH only in the first cycle of a burst |
| `lock` | out | 1 | keeps arbitration for a sequence; asserted with its first command, deasserted on its last |

## Avalon-MM properties used ([AV 3.3])

`waitrequestAllowance` (N commands may still be sent after `waitrequest` rises; the host stops when they are spent), `readLatency` (fixed-latency
reads), `maximumPendingReadTransactions`, `maximumPendingWriteTransactions`, `minimumResponseLatency`, `constantBurstBehavior` (the host holds
`address` and `burstcount` through every beat of a burst), `burstOnBurstBoundariesOnly`.

## Transfers ([AV 3.5])

* A command cycle is accepted when `waitrequest` is LOW. With allowance N > 0, up to N command cycles of a `waitrequest` run are accepted too; then
  `read` / `write` stay LOW until it falls (examples 3.5.2: the first command cycle of the run counts).
* A write burst of n is n accepted `write` cycles; `write` may be LOW between them (the burst is delayed, not ended); only the first beat's `address` and
  `burstcount` are used unless `constantBurstBehavior`. A read burst is one command answered by n `readdatavalid` beats, gaps allowed.
* Responses return in command order, one per read beat and one per write command.

## Avalon-ST ([AV 5])

Signals: `valid`, `data`, `ready`, `channel`, `error`, `startofpacket`, `endofpacket`, `empty` (`ceil(log2(symbols))` bits, meaning the last `empty` symbols of
the `endofpacket` beat are not data). `ready` asserted in cycle n marks cycle n + `readyLatency` a ready cycle; the source asserts `valid` only in ready cycles;
with `readyAllowance` the sink also captures up to that many transfers after `ready` falls. With `readyLatency` 0 and no allowance a transfer is `valid` with
`ready` and the source may keep `valid` up and change data while it waits. Packets: no idle cycle between packets is required; `startofpacket` and
`endofpacket` may be in one beat.

## Interrupts ([AV 4])

`irq` is asserted until acknowledged on the associated Avalon-MM agent; the receiver sees one bit per sender.
