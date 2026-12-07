<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TileLink channels, messages and flows

## Channels ([TL 3, 4])

| Channel | Sender | Carries | Signals |
|---------|--------|---------|---------|
| A | master | requests to an address (Get, Put, atomics, Intent, Acquire) | `opcode`(3) `param`(3) `size`(z) `source`(o) `address`(a) `mask`(w) `data`(8w) `corrupt` `valid` `ready` |
| B | slave | requests to a cached block (Probe; update-protocol messages) | same as A |
| C | master | responses to B, voluntary write-back (ProbeAck(Data), Release(Data)) | A without `mask`; `address` routes |
| D | slave | responses to A and C (AccessAck(Data), HintAck, Grant(Data), ReleaseAck) | `opcode` `param`(2) `size` `source` `sink`(i) `denied` `data` `corrupt` |
| E | master | GrantAck | `sink` |

`w` = data bus bytes (power of two), `a` = address bits, `z` = size bits, `o` = source bits, `i` = sink bits. Reset is active HIGH, valid LOW for 100 cycles
in reset. A beat is exchanged when `valid` and `ready` are both HIGH; `valid` never depends on `ready`. A message with data of `2^size` bytes is a burst of
`2^size / w` beats (1 when smaller); no interleaving; once the first beat is accepted the control signals stay as in the first beat and only that message
may be sent until its last beat is accepted ([TL 4.1]). Responses may overtake each other; there is no timeout inside the network ([TL 4.3, 4.4]).

## Opcodes ([TL 5.2, Table 5.3])

| Chan | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|------|---|---|---|---|---|---|---|---|
| A | PutFullData | PutPartialData | ArithmeticData | LogicalData | Get | Intent | AcquireBlock | AcquirePerm |
| B | (as A) | | | | | | ProbeBlock | ProbePerm |
| C | AccessAck | AccessAckData | HintAck | - | ProbeAck | ProbeAckData | Release | ReleaseData |
| D | AccessAck | AccessAckData | HintAck | - | Grant | GrantData | ReleaseAck | - |

Parameters: ArithmeticData MIN 0, MAX 1, MINU 2, MAXU 3, ADD 4; LogicalData XOR 0, OR 1, AND 2, SWAP 3; Intent PrefetchRead 0, PrefetchWrite 1
([TL 7.2]). Permissions ([TL 8.1.4, Table 8.3]): Cap toT 0, toB 1, toN 2 (Probe, Grant); Grow NtoB 0, NtoT 1, BtoT 2 (Acquire); Prune TtoB 0, TtoN 1,
BtoN 2 and Report TtoT 3, BtoB 4, NtoN 5 (ProbeAck, Release). Permissions: None, Branch (read), Trunk / Tip (read and write).

## Byte lanes ([TL 4.6])

Data is little endian, naturally aligned: the lane of byte `x` is `x & (w - 1)`. `mask` is LOW on inactive lanes and, except PutPartialData, HIGH on
all active lanes (all lanes when `size >= log2 w`). Messages without data (Get, Intent, Acquire, Probe) carry the mask they would have with data.

## Flows ([TL 6, 7, 8])

* Get -> AccessAckData; PutFull / PutPartial -> AccessAck; Arithmetic / Logical -> AccessAckData (the old value); Intent -> HintAck (always sent).
  A response copies `source` and `size`. `denied` means no effect; a denied response with data marks every beat `corrupt`.
* Acquire (A) -> [Probes (B) -> ProbeAcks (C)] -> Grant / GrantData (D, with a `sink`) -> GrantAck (E, `sink`). The Grant gives at least the requested
  permissions (it may give more) and carries data unless the master is known to hold the block (BtoT) or the Acquire was AcquirePerm (the block will be
  overwritten). The slave serializes transactions of a block: no Probe of the block between Grant and GrantAck, no Grant while a ProbeAck is pending.
* Probe (B, `b_source` of the target master) -> ProbeAck / ProbeAckData (C, copies source, address, size) with the Shrink / Report transition; dirty data is
  returned with ProbeAckData; a Probe is answered with the permissions the master has when it processes it, also while an Acquire is pending.
* Release / ReleaseData (C, own `source`) -> ReleaseAck (D). After a Release the master sends no ProbeAck, Acquire or Release of the block until the
  ReleaseAck arrives ([TL 8.2]).
* Source identifiers of A and C requests are separate namespaces and unique while inflight; B requests are unique per (source, address); a Grant's
  sink is unique while its GrantAck is outstanding ([TL 5.4]).
