<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TileLink network rules (crossbar monitor)

One row per rule `tilelink::net::NetMon` implements. The monitor observes every link of one crossbar (agent, TL 4.2.3) and pairs what is accepted on its
inner (master-side) links with what is accepted on its outer (slave-side) links. It is independent of the crossbar model (`tilelink::xbar`): it shares only
the address map and the identifier layout. `ID` is stable; `Name` is the variant of `tilelink::net::NetRule`. A test (`crates/tilelink/tests/tl_net.rs`,
`net_catalogue_matches_monitor`) parses this file and fails if a row has no `NetRule` or the reverse; each rule has a negative scenario there and a Carcilator fault
run (`tools/tilelink/run_all.sh`) that must be caught by its own ID. `TL` = TileLink Specification 1.8.0 (section numbers of that document).

Identifier layout (implementation defined, TL 5.4: "the mapping performed by an agent on transaction identifiers is completely implementation defined"):
the outer source of a request of master `i` with source `s` is `(i << w) | s` (`w` the source width of the inner links); the inner sink of a Grant of
slave `j` with sink `k` is `(j << b) | k` (`b` the sink width of the outer links).

## Checked rules

| ID | Name | Source | Rule |
|----|------|--------|------|
| N-1 | AddressRoute | TL 2.3, 5.4 Table 5.4 | a request accepted on an inner link (channel A, or a Release / ProbeAck on C) leaves on the outer link whose address window contains its address |
| N-2 | SourceRemap | TL 5.4 | the outer source of a forwarded A / C request equals `(master << w) \| source` of the request it forwards |
| N-3 | ForwardAltered | TL 4.2.1, 5.4 | every request accepted on an outer link (A, C) is a request accepted earlier on an inner link, unchanged in opcode, param, size and address |
| N-4 | ResponseRoute | TL 5.4 Table 5.4 | a response (D) delivered to master `i` with source `s` is one an outer link delivered with outer source `(i << w) \| s`, unchanged in opcode, param, size and denied |
| N-5 | SinkRemap | TL 5.4 Table 5.4 | a Grant is delivered with the inner sink `(slave << b) \| sink`, and a GrantAck leaves on the outer link and with the outer sink that its inner sink names |
| N-6 | ProbeRoute | TL 5.4 Table 5.4, 8.3.3 | a B request (Probe, or a forwarded access) delivered to master `i` with source `s` is one an outer link delivered with outer source `(i << w) \| s`, unchanged |
| N-7 | DecodeError | TL 4.5, 6.2.5, 5.4 | a request (Get, Put, atomic, Intent) accepted on an inner link whose address no window covers is not forwarded: the crossbar answers it on that inner link with the response of its opcode (AccessAckData, AccessAck, HintAck) marked `denied` (and `corrupt` on every data beat, D-6) |

## Not checked

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-15 | the data and mask beats of a forwarded message equal those of the original | TL 4.1 | the monitor pairs first beats; a corrupted payload is found by the data scoreboards |
| NC-16 | the agent graph of the network is a DAG | TL 4.2.3 | a property of the topology: the topologies here are trees by construction |
| NC-17 | a TL-C Acquire whose address no window covers | TL 4.5, 8.3 | the decode error of N-7 covers the UL / UH requests; an unmapped Acquire would need a denied Grant and a GrantAck sink that the crossbar does not own, the model sends it to outer link 0 and counts it |
