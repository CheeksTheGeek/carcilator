<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AHB multi-Manager systems and arbitration

## What the AHB-Lite / AHB5 specification says ([C])

* An AHB interface has exactly one Manager; "a multi-Manager system requires an interconnect that provides arbitration and the routing of
  signals from different Managers"; the specification does **not** define single-layer or multi-layer interconnect internals (it points to
  the Multi-layer AHB Technical Overview, ARM DVI 0045) ([C 1.1.3, 4.1]). There are no HBUSREQ, HGRANT or HLOCK signals.
* The interconnect may terminate a burst so another Manager gets a Subordinate; the Subordinate must cope ([C 3.6.2]).
* HMASTLOCK: the locked sequence is indivisible and must be processed before any other transfer; Subordinates reachable from several
  Managers must implement it ([C 3.3]). HMASTER identifies the Manager, made unique by the interconnect ([C 10.3]).
* An interconnect can stall a Manager with HREADY (a Manager waiting for arbitration sees HREADY LOW), and can tie HSEL HIGH while forcing
  HTRANS to IDLE for unselected Subordinates ([C 4.4, Figure 4-3]).

## Full-AHB arbitration (AMBA 2, [A2 3.11])

Used here only to shape the interconnect model's arbiter; not part of the AHB5 checker.

| Statement | Source |
|-----------|--------|
| a Manager requests with `HBUSREQx`; locked access also asserts `HLOCKx` at least a cycle before the address | A2 3.11.1, 3.11.2 |
| ownership of the address bus passes when `HGRANTx` and `HREADY` are HIGH at the edge; data bus ownership trails the address bus by one transfer | A2 3.11.3 |
| normally a new Manager is granted when a burst completes; the arbiter may end a burst early and the Manager must rebuild the remaining beats with a legal encoding (e.g. an INCR of the remaining length) | A2 3.11.2, 3.11.4 |
| fixed-length bursts need not keep requesting; the arbiter counts beats from HBURST; undefined-length INCR keeps requesting until the last transfer starts | A2 3.11.2 |
| the arbiter must not grant any other Manager during a locked sequence; after it, it keeps the Manager granted for one more transfer; an IDLE after a locked sequence is recommended | A2 3.11.5 |
| a default Manager is granted when nobody requests; it only drives IDLE | A2 3.11.6 |
| SPLIT / RETRY slave responses, `HSPLITx`, masking of Managers waiting for a SPLIT: mentioned by A2 3.11.1 and 3.11.6 (`HSPLIT[15:0]`, "waiting for SPLIT transfers"); sections 3.9.5 / 3.12 themselves were not extracted: gap | A2 3.11.1, 3.11.6 |

## What the model implements (`ahb::ic`)

* `Bus`: decoder + read-data / response multiplexor + default Subordinate for N Subordinates behind one Manager ([C 4.2, 4.3, 4.2.1]).
* `MultiBus`: N Manager models, a fixed-priority / round-robin arbiter that changes the address-bus owner only at a burst boundary of
  the current owner (it presents IDLE or NONSEQ) with HREADY HIGH, never while HMASTLOCK is HIGH on the owner's accepted transfers, with a default owner; the
  other Managers see HREADY LOW (stalled) until granted; HMASTER = owner index. The checker's LK-2 verifies that no Manager change happens
  inside a locked sequence.
* Gaps: SPLIT / RETRY, early burst termination by the arbiter (the arbiter only hands over at boundaries, so no Manager has to rebuild a burst), HBUSREQ / HGRANT / HLOCK
  as signals.
