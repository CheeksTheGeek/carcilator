<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Serial ATA 3.2 clause coverage map

**No SATA-IO interoperability or unified test document is on disk** (searched `/root/hw-specs`, the `Standards_Specs.zip` listing and `paid-specs-to-get.md`: only the Serial ATA 3.2 Gold text
is present). There is therefore no list of SATA-IO test items to map against. This file is the substitute the bar allows: a map of the normative clauses of the
specification itself to the rules (`rules.md`), the models and the tests, with what is **not** modelled stated.

| Clause | Subject | Rules | Model / test | State |
|--------|---------|-------|--------------|-------|
| 5, 6 | cables, connectors, mechanical | - | - | not modelled (no electrical or mechanical content in a pin level model) |
| 7.2 - 7.6 | electrical specifications, eye, jitter, SSC, return loss | - | - | not modelled |
| 7.7.1 | OOB signalling: COMRESET, COMINIT, COMWAKE, Table 59 / 76 | O1 - O7 | `oob.rs`, `phy.rs`, `rules_oob.rs` | modelled, ps exact |
| 7.7.2 | idle bus condition | O5 - O7 | `checker.rs` | modelled as the quiet times after a signal |
| 8.1, Table 78 | interface power states | P4, P5 | `phy.rs`, `link.rs` | checker rules only (exit latency Partial 10 us, Slumber 10 ms); the Partial request is exercised end to end, but wake from Partial / Slumber and DEVSLP are NOT driven by the session or the E2E runs (host wake, DEVSLP signal and the O13 / P2 - P7 system faults not done) |
| 8.2 | asynchronous signal recovery | O8 | `phy.rs` (`asr`) | modelled in the host Phy; no rule beyond O8 |
| 8.4.2, 8.4.3 | host and device Phy initialization state machines | O8 - O13 | `phy.rs` (HP1 - HP11, DP1 - DP11) | modelled |
| 8.4.4 | speed negotiation, wake from Partial / Slumber | O10 - O13 | `phy.rs`, `sim.rs`, `session.rs` | modelled for every pair of Gen1 / 2 / 3 |
| 8.5 | DEVSLP | P6 - P10 | `phy.rs` (`St::DevSleep`), `checker.rs`, `device.rs` | DEVSLP timing, host silence (a Link kept up through the debounce time included), DETO (COMINIT within 20 ms of the negation), the enable gate (the device sleeps only when the feature is enabled and idle) and DevSleep_to_ReducedPwrState (back in Partial / Slumber, no COMINIT) are checked and driven at the pins of Session / Carcilator runs; the enable is SET FEATURES 10h / 90h Count 09h (D9: word 79 bit 8, D10: aborted when unsupported, D11: word 77 bit 7 needs word 78 bit 8), preserved across COMRESET (13.5.1). Not checked: the MDAT / DETO overrides of the Identify Device data log (13.7.9) |
| 9.2 | 8b/10b | E1, E2 | `code.rs`, `tables.rs` | modelled from Tables 87 / 88 |
| 9.3 | transmission overview, ALIGNP | E5, E6 | `link.rs` | modelled |
| 9.4 | primitives, CONTP, DMATP, flow control latency | E7 - E9, L4 | `code.rs`, `link.rs` | modelled; DMATP is received (advisory, 9.4.6) and sent only through the Transport request |
| 9.5 | CRC and scrambling | E3, E4 | `code.rs` | modelled; Appendix A known answers |
| 9.6.2 - 9.6.4 | Link idle, transmit, receive state machines | L1 - L10 | `link.rs`, `rules_link.rs` | modelled |
| 9.6.5 | power mode state machine | P1, P2 | `link.rs` | modelled |
| 10.4, 10.5 | FIS layouts and types | T1 - T8 | `fis.rs`, `rules_fis.rs` | all eight FIS types |
| 10.6, 10.7 | host / device transport state machines | T9 - T15 | `host.rs`, `device.rs` | modelled as the behaviour (not state by state); BIST Activate is checked, not executed |
| 11.2, 11.4, 11.5 | power-on, SRST, EXECUTE DEVICE DIAGNOSTIC | C11, C12 | `device.rs` | modelled |
| 11.6 | DEVICE RESET | T14 (exception) | - | checker accepts it while busy; not executed by the device model |
| 11.7 - 11.11 | non-data, PIO in / out, DMA in / out | C1 - C5 | `device.rs`, `host.rs` | modelled |
| 11.12 | PACKET protocol | C13 | `device.rs` | modelled for the non-queued ATAPI read commands (INQUIRY, TEST UNIT READY, READ CAPACITY, READ (10)) |
| 11.13, 11.14 | READ / WRITE DMA QUEUED (legacy tagged queuing) | - | - | not modelled (obsolete) |
| 11.15, 12.2, 13.6 | FPDMA QUEUED, native command queuing | C6 - C10 | `device.rs`, `host.rs` | READ / WRITE FPDMA QUEUED with out-of-order completion, auto-activate, non-zero offsets, error handling with the NCQ Command Error log. **Not modelled:** NCQ NON-DATA, SEND / RECEIVE FPDMA QUEUED, priority, deadline, hybrid information, NCQ streaming |
| 13.1 | parallel ATA emulation | - | - | not modelled |
| 13.2 | IDENTIFY (PACKET) DEVICE words 75 - 79, 88, 93, 222 | D1 - D6, D8 | `device.rs`, `checker.rs` | modelled |
| 13.3 | SET FEATURES (Table 102 / 103) | D7, T9, T10 | `device.rs` | features 01h - 09h accepted; only 01h, 02h and 03h - 09h state bits are acted on |
| 13.4 - 13.22 | software settings preservation, logs, async notification, hybrid information, rebuild assist, ... | - | - | not modelled |
| Appendix A | CRC and scrambler examples | E3 | `tests/code.rs` | all known answers reproduced |
