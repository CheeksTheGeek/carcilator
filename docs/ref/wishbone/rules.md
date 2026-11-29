<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Wishbone rule catalogue

One row per rule the checker implements. `ID` is stable; `Name` is the variant of `wishbone::check::Rule`. A test
(`crates/wishbone/tests/wb_rules.rs`, `catalogue_matches_checker`) parses this file and fails if a row has no `Rule`, a `Rule` has no row,
or a `Rule` has no negative scenario; it prints the match counts. Mode: `all`, `std` = standard mode only, `pipe` = pipelined mode only,
`cti` = interface with `CTI` / `BTE`, `ic` = multi-master interconnect (`Checker::sample_ic`). Source: `B4` = Wishbone B4 (OpenCores 2010), with the specification's own RULE / PERMISSION numbers
(see [README.md](README.md)). "derived" rows are not literal statements but follow from the handshake definition; "hygiene" rows (SYS-*) catch
simulation-only defects; the X-* rows are signal-validity rules (a signal qualified by `STB` / a termination is not X/Z when it is used).

## Checked rules

| ID | Name | Mode | Source | Rule |
|----|------|------|--------|------|
| RST-1 | ResetNotNegated | all | B4 RULE 3.20, 3.00 | `CYC_O` and `STB_O` are negated from the edge after `RST_I` is asserted and stay negated through the first edge that samples `RST_I` negated |
| CYC-1 | StbWithoutCyc | all | B4 RULE 3.25 | `STB_O` is asserted only while `CYC_O` is asserted |
| CYC-2 | CycDroppedEarly | all | B4 RULE 3.25 (derived) | `CYC_O` is not negated while a request is presented and not yet accepted |
| STB-1 | StbDroppedEarly | all | B4 3.1.3.1, 3.1.3.2 (derived) | `STB_O` stays asserted until the request is accepted (standard: terminated; pipelined: `STALL_I` LOW) |
| STB-2 | RequestChange | all | B4 RULE 3.60 (derived) | `ADR`, `WE`, `SEL`, `CTI`, `BTE`, `TGA` and (writes) `DAT_O`, `TGD_O` do not change while the request is not yet accepted |
| TM-1 | MultipleTerm | all | B4 RULE 3.45 | at most one of `ACK`, `ERR`, `RTY` is asserted in a cycle |
| TM-2 | TermWithoutStb | std | B4 RULE 3.35, 3.50, 3.30, PERMISSION 4.15 | a termination is asserted only with `CYC_I` and `STB_I`, except an anticipated acknowledge inside an open `CTI` burst |
| TM-3 | UnsupportedTerm | all | B4 RULE 3.40 | `ERR` / `RTY` are asserted only on an interface that has them |
| PIPE-1 | CycDropOutstanding | pipe | B4 3.1.3.2 | `CYC_O` is not negated while accepted requests are unanswered (an `ERR` / `RTY` answer ends the cycle) |
| PIPE-2 | AckWithoutRequest | pipe | B4 3.1.3.2 | the number of terminations never exceeds the number of accepted requests |
| CTI-1 | ReservedCti | cti | B4 Table 4-2, RULE 4.05, 4.10 | `CTI_O` is not one of the reserved encodings `011` .. `110` |
| CTI-2 | ConstBurstBreak | cti | B4 RULE 4.35 | after a constant address burst beat the next request has the same operation, `SEL` and `ADR` |
| CTI-3 | IncBurstBreak | cti | B4 RULE 4.40 | after an incrementing burst beat the next request has the same operation and `SEL` and `ADR` = next address (linear or wrapped per `BTE`) |
| CTI-4 | BurstNotEnded | cti | B4 RULE 4.30 | a burst ends with an end-of-burst beat: a burst beat is followed by a beat of the same burst type or `111`, and `CYC_O` does not drop inside a burst |
| CTI-5 | BteChange | cti | B4 RULE 4.40 | `BTE_O` does not change inside an incrementing burst |
| TG-1 | CycleTagChange | all | B4 Table 3-1, RULE 3.70 | a cycle tag (`TGC`) does not change while `CYC_O` is asserted |
| CF-1 | DataWidth | all | B4 RULE 3.90, 3.95, 3.100, 3.105, 3.1010 | the data bus is 8, 16, 32 or 64 bits wide (configuration check, at the first sample) |
| CF-2 | BteNeedsCti | cti | B4 RULE 4.20 | `BTE` is used only on an interface that supports `CTI` |
| X-1 | XCycStb | all | B4 RULE 3.20, 3.25 | `CYC_O` and `STB_O` are never X/Z after reset |
| X-2 | XCtl | all | B4 RULE 3.60 | `ADR`, `WE`, `SEL`, `CTI`, `BTE`, tags and (writes) `DAT_O` are not X/Z while `STB_O` is asserted |
| X-3 | XTerm | all | B4 RULE 3.35, 3.45 | `ACK`, `ERR`, `RTY` are not X/Z while `CYC` is asserted |
| X-4 | XRdat | all | B4 RULE 3.65 | `DAT_I` is not X/Z in the cycle a read terminates normally |
| X-5 | XStall | pipe | B4 RULE 3.57, 3.58 | `STALL_I` is not X/Z while a request is presented |
| SYS-1 | Timeout | all | hygiene | no request accepted, no termination, for more than `timeout` cycles while one is outstanding |
| SYS-2 | OutstandingAtEnd | all | hygiene | at `finish()` a request is still outstanding |
| LCK-1 | LockWithoutCyc | all | B4 2.2 LOCK_O, CYC_O (derived) | `LOCK_O` is asserted only while `CYC_O` is asserted (the lock is a property of the bus cycle) |
| ARB-1 | LockInterrupted | ic | B4 2.2 LOCK_O, LOCK_I | once a locked cycle has started, the INTERCON keeps the grant with that master until it negates `LOCK_O` or `CYC_O` (`Checker::sample_ic`) |
| ARB-2 | TermToNonOwner | ic | B4 8.2.3, 8.2.4 (derived) | `ACK` / `ERR` / `RTY` reaches a master only while one of the slaves is granted to it |
| ARB-3 | RouteMismatch | ic | B4 8.2.3, 8.2.4 (derived) | a slave sees `CYC` only from a granted master, and its request (`WE`, `ADR`, `SEL`, write `DAT`) is that master's request |
| ARB-4 | GrantNotExclusive | ic | B4 8.2.3, 8.2.4 | one master at a time: a slave is granted to at most one master, and on a shared bus all slaves have the same owner |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | a WISHBONE DATASHEET accompanies every IP core and lists revision, type, signal names, supported cycles, widths, tags | B4 RULE 2.00, 2.15 | documentation, not signal behaviour |
| NC-2 | `RST_I` is asserted for at least one complete clock cycle | B4 RULE 3.05 | a trace that never asserts reset has no reset to measure; a one-sample reset is the shortest legal one |
| NC-3 | every interface reacts to `RST_I` at any time and initialises its state machines | B4 RULE 3.10, 3.15 | internal state; the observable part (`CYC` / `STB` negated) is RST-1 |
| NC-4 | a master asserts `CYC_O` no later than the edge that qualifies `STB_O` | B4 RULE 3.25 | covered by CYC-1 (`STB` without `CYC`); "no later than" cannot be seen separately |
| NC-5 | a master is designed to operate when `ACK_I` is held asserted; may keep `CYC_O` asserted indefinitely (not recommended) | B4 RULE 3.55, PERMISSION 3.05, RECOMMENDATION 3.05 | a design requirement on the master, and a recommendation |
| NC-6 | the pipelined master must accept `ACK_I` at any time after a request starts | B4 RULE 3.59 | a design requirement on the master; the Master model does (it is run against anticipating and delayed slaves) |
| NC-7 | a slave may not respond to any signal when `CYC_I` is negated, except SYSCON | B4 RULE 3.30 | a termination with `CYC` LOW is reported by TM-2 / PIPE-2; other reactions are internal |
| NC-8 | a master supporting `CTI` supports at least classic and end of burst; unsupported burst types complete as classic | B4 RULE 4.05, 4.10, 4.25 | a capability statement; a slave answering a burst beat like a classic one is legal |
| NC-9 | data organisation (byte lane use, big endian order) for 8 / 16 / 32 / 64-bit ports, transfer sequencing | B4 RULE 3.90 - 3.1010, RECOMMENDATION 3.20 | gap: only little-endian lanes are modelled; the lane layout is checked by the scoreboard, not by a named rule |
| NC-10 | `SEL` / `DAT` of granularities other than byte (nibble, word) | B4 3.5 | gap: not modelled |
| NC-11 | the arbitration policy (priority, round robin, time slice) and the interconnect's timing (one idle cycle per handover in `wishbone::intercon`) | B4 8.2.3 | "the type of arbiter is completely defined by the system integrator": the model makes a choice, the rules above hold for any; `LOCK_O` itself is ARB-1 / LCK-1 |
| NC-12 | design recommendations: registered `STB_O` / `CYC_O`, watchdog in `INTERCON`, synchronous `RST_O` negation | B4 RECOMMENDATION 3.00, 3.10, 3.15 | recommendations, not requirements |
| NC-13 | `ACK_O` may be tied to `STB_I AND CYC_I`; asynchronous assertion; ACK held asserted on a point-to-point link | B4 PERMISSION 3.10, 3.30, 3.35 | permissions |
| NC-14 | a master may start a new cycle after an end-of-burst; a classic cycle may be signalled indefinitely; end-of-burst may mark a single access | B4 PERMISSION 4.30, 4.35, 4.40 | permissions; the Master model uses all three |
