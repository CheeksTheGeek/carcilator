<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TileLink rule catalogue

One row per rule the link checker implements. `ID` is stable; `Name` is the variant of `tilelink::check::Rule`. A test
(`crates/tilelink/tests/tl_rules.rs`, `catalogue_matches_checker`) parses this file and fails if a row has no `Rule`, a `Rule` has no row,
or a `Rule` has no negative scenario; it prints the match counts. Level: `all`, `UL` / `UH` / `C` = the conformance level. Source: `TL` = TileLink
Specification 1.8.0 (SiFive, 9 August 2019), section numbers of that document (see [README.md](README.md)). "derived" rows follow from the
flow-control or serialization definitions rather than a literal sentence; "hygiene" rows catch simulation-only defects.

## Checked rules

| ID | Name | Level | Source | Rule |
|----|------|-------|--------|------|
| H-1 | ValidInReset | all | TL 3.2.2 | `valid` of every channel is LOW while `reset` is asserted and at the first edge after it (valid may rise after the first edge where reset is LOW) |
| H-2 | ResetTooShort | all | TL 3.2.2 | `valid` is driven LOW for at least 100 cycles while `reset` is asserted: a reset shorter than 100 cycles is reported when it ends |
| H-3 | BurstControlChange | all | TL 4.1, 7.3 | while a burst is in progress (first beat accepted, last not yet) the control signals (opcode, param, size, source, address, sink, denied) equal those of the first beat |
| H-4 | ChannelNotInLevel | UL, UH | TL 1.1, 3.4 - 3.7 | channels B, C and E are used only at the TL-C conformance level |
| A-1 | AOpcode | UL, UH | TL 5.2 Table 5.3, 6.1, 7.1 | a TL-UL link carries only Get, PutFullData, PutPartialData on channel A; TL-UH adds ArithmeticData, LogicalData, Intent |
| A-2 | AParam | all | TL 6.2, 7.2 Tables 7.3 / 7.5 / 7.7, 8.3.1, 8.3.2 | the A parameter is within the range of its opcode: 0 for Get / Put, 0..4 ArithmeticData, 0..3 LogicalData, 0..1 Intent, 0..2 Acquire |
| A-3 | AAlign | all | TL 4.6, 6.2.1 | `a_address` is aligned to `a_size` |
| A-4 | ASizeRange | all | TL 6.2.1, 5.3 | `a_size` does not exceed the link maximum; TL-UL messages are never larger than the bus (single beat) |
| A-5 | AMaskInactive | all | TL 4.6 | `a_mask` is LOW on every byte lane the operation does not use |
| A-6 | AMaskActive | all | TL 4.6, 6.2.2, 6.2.3 | for every message except PutPartialData `a_mask` is HIGH on every active byte lane (a PutPartialData mask may be any subset) |
| A-7 | ACorruptReserved | all | TL 6.2.1, 7.2.3, 8.3.1 | `a_corrupt` is LOW on messages without data (Get, Intent, Acquire) |
| A-8 | ASourceInflight | all | TL 5.4 | an `a_source` is not reused while a request with it is inflight (no response yet) |
| B-1 | BSizeRange | C | TL 5.3, 8.3.3 | `b_size` does not exceed the link maximum |
| B-2 | BParam | C | TL 8.3.3, 8.3.4 | a Probe carries a Cap parameter (toT, toB, toN); other B parameters are in their opcode's range as on channel A |
| B-3 | BAlign | C | TL 4.6, 8.3.3 | `b_address` is aligned to `b_size` |
| B-4 | BMask | C | TL 4.6, 8.3.3, 8.4 | `b_mask` has no bit outside the active lanes of the message and, except for PutPartialData (8.4.3, any subset), covers all of them |
| B-5 | BProbeInflight | C | TL 5.4 | the pair (`b_source`, `b_address`) is unique among inflight Probes |
| B-6 | BCorruptReserved | C | TL 8.3.3, 8.3.4 | `b_corrupt` is LOW on messages without data |
| C-1 | COpcode | C | TL 5.2 Table 5.3, 8.2 | channel C carries AccessAck(Data), HintAck, ProbeAck(Data), Release(Data) |
| C-2 | CParam | C | TL 8.3.5, 8.3.6, 8.3.10, 8.3.11 | the C parameter of ProbeAck / Release is a Shrink or Report value (0..5); 0 on the other messages |
| C-3 | CAlign | C | TL 4.6, 8.3.5 | `c_address` is aligned to `c_size` |
| C-4 | ProbeAckMatch | C | TL 5.4 Table 5.4, 8.3.5 | a ProbeAck(Data) (or a TL-UL / TL-UH response on C) answers an inflight Probe of that `c_source` and `c_address` |
| C-5 | PermTransition | C | TL 8.1.4 Table 8.3, 8.3.5, 8.3.10 | the "from" permission of a ProbeAck / Release parameter equals the permission the link has granted the master on the block (Grant, earlier ProbeAck / Release) |
| C-6 | ReleaseInflight | C | TL 5.4 | a `c_source` is not reused by a Release while the previous Release with it is unacknowledged |
| C-7 | CCorruptReserved | C | TL 8.3.5, 8.3.10 | `c_corrupt` is LOW on messages without data |
| D-1 | DOpcode | all | TL 5.2 Table 5.3, 6.1, 7.1, 8.2 | channel D carries AccessAck(Data) (TL-UL), plus HintAck (TL-UH), plus Grant(Data), ReleaseAck (TL-C) |
| D-2 | DParam | all | TL 6.2.4, 6.2.5, 7.2.4, 8.3.7, 8.3.12 | `d_param` is 0 except on Grant / GrantData, where it is a Cap value |
| D-3 | ResponseNoRequest | all | TL 4.3, 5.4 | a response (first beat) answers a request that is inflight with that `d_source` (not before the request's first beat is accepted) |
| D-4 | ResponseMismatch | all | TL 5.2 Table 5.3, 5.4, 6.2.4, 6.2.5 | the response opcode is the one of its request (Put: AccessAck; Get / atomic: AccessAckData; Intent: HintAck; AcquireBlock: Grant or GrantData; AcquirePerm: Grant; Release: ReleaseAck) and `d_size` equals the request size |
| D-5 | DCorruptReserved | all | TL 6.2.4, 7.2.4, 8.3.7 | `d_corrupt` is LOW on responses without data |
| D-6 | DeniedNeedsCorrupt | all | TL 4.5, 6.2.5 | a denied response that carries data marks every beat corrupt |
| D-7 | SinkInflight | C | TL 5.4 | a Grant's `d_sink` is not in use by another Grant that has not been acknowledged on channel E |
| D-8 | GrantInsufficient | C | TL 8.3.7, 8.3.8 | a Grant that is not denied gives at least the permissions the Acquire asked for (toB for NtoB, toT otherwise) |
| P-1 | AcquireFromState | C | TL 8.1.4 Table 8.3, 8.3.1 | the "from" permission of an Acquire's Grow parameter equals the permission the link has granted the master on the block (not evaluated while a Probe of the block is unanswered: A and C are unordered; behind a network, `agent_shift` set, a ProbeAck or Release may also have overtaken the Acquire: only an Acquire that assumes less than the tracked permission is reported) |
| E-1 | GrantAckMismatch | C | TL 5.4 Table 5.4, 8.3.9 | a GrantAck carries the `e_sink` of a Grant that is waiting for it |
| U-1 | UpdateRespOpcode | C | TL 8.4.1 - 8.4.9, 8.3.5, 5.2 Table 5.3 | the channel C response to a request on B has the opcode of that request: Get / ArithmeticData / LogicalData: AccessAckData; PutFullData / PutPartialData: AccessAck; Intent: HintAck; ProbeBlock / ProbePerm: ProbeAck or ProbeAckData |
| U-2 | UpdateRespSize | C | TL 8.4.4, 8.4.5, 8.4.9, 8.3.5 | `c_size` of the response equals the `b_size` of the request it answers (the size of the data accessed or hinted about, or probed) |
| X-1 | XValid | all | TL 4.1 (derived) | `valid` is never X/Z |
| X-2 | XPayload | all | TL 4.1 (derived) | the control and data signals are not X/Z while `valid` is HIGH |
| X-3 | XReady | all | TL 4.1 (derived) | `ready` is never X/Z |
| SYS-1 | Timeout | all | hygiene | no beat is exchanged on any channel for more than `timeout` cycles while an operation is outstanding |
| SYS-2 | OutstandingAtEnd | all | hygiene | at `finish()` a request, Probe, Release or Grant is still outstanding, or a burst is cut short |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | `valid` never depends on `ready`: no combinational path from `ready` to `valid` or to the control and data signals | TL 4.1 | a property of the netlist; cycle sampling cannot see a combinational path (the models and the RTL are written without one) |
| NC-2 | a receiver holds `ready` LOW only for the four reasons of the forward-progress rules (bounded busy period, response being rejected, recursive message being rejected, response not yet received) | TL 4.2.2 | needs the receiver's internal state; the symptom, an unbounded stall, shows as SYS-1 |
| NC-3 | the agent graph of a network is a DAG | TL 4.2.3 | a property of the topology, not of one link |
| NC-4 | TileLink-internal timeouts that generate alternative messages are forbidden; a bridge to a legacy bus must time out | TL 4.4 | agent behaviour; the AXI bridges of `tilelink::bridge` have no timeout (listed as a gap) |
| NC-5 | a response may be presented from the cycle the first beat of its request is presented; beats after the first may be delayed arbitrarily | TL 4.3 | permissions, not rules; the models use them and D-3 accepts them |
| NC-6 | data signals of a beat equal the previous beat's address plus the bus width ("agents auto-increment their data addresses") | TL 4.1 | internal to the agents; visible only as data corruption, found by the scoreboards |
| NC-7 | `d_denied` messages carry no side effect; denied responses to Get / atomics must have every beat corrupt | TL 4.5 | the effect is memory content (scoreboard); the corrupt marking is D-6 |
| NC-8 | every request needs a response of mandatory size; all beats must be sent even when every beat is corrupt | TL 4.5 | covered by SYS-2 (no response) and H-3 / the Master scoreboard (missing beats) |
| NC-9 | burst alignment: bursts must not under- or over-run the boundary of the slave that owns the addresses | TL 5.3 | needs the address map |
| NC-10 | operation ordering: a response is sent only when the effect is complete; all agents agree on one order of the operations of an address | TL 5.5 | memory-ordering semantics; checked by the data scoreboards (`tilelink::master`, `tilelink::sys`) |
| NC-11 | concurrency limits of 8.2 (no Acquire with a pending Grant, no Grant with a pending ProbeAck, no ProbeAck while a Release is unacknowledged, ...) | TL 8.2 | written as "should not" / agent responsibilities; the Cache and Hub models obey them and the system run shows no deadlock; no passive link rule is stated |
| NC-12 | the coherence policy (which permissions a Grant gives beyond the request, when to Probe) | TL 8 intro | implementation defined; the single-writer / golden scoreboard of `tilelink::sys` checks the outcome |
| NC-13 | whether a forwarded TL-UL / TL-UH message on B was performed by the target (the data and effect of the update protocol) | TL 8.4 | the opcode and size pairing is U-1 / U-2; the effect is memory content, judged by the golden scoreboard of `tilelink::sys` (the hub forwards to a Trunk owner, which executes on its copy) |
| NC-14 | the grouping of the sources of a link into caching agents | TL 5.4 | an implementation choice of the network: C-5 / P-1 track permissions per (agent, block) with `TlCfg::agent_shift` (agent = `source >> agent_shift`); the default is one agent per link |
