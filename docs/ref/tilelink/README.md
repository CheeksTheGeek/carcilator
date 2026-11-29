<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# TileLink reference (extracted from the SiFive specification)

The cited extraction the `tilelink` crate (`crates/tilelink`) is written from. Text is paraphrased (no copied passages or figures); every
statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/tilelink/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[TL]` | *SiFive TileLink Specification*, **version 1.8.0**, 9 August 2019 (release notes: 1.7.1 December 2018; 1.8-draft May 2019 added Corrupt / Denied; 1.8.0 added TL-C opcodes and permissions). Downloaded by a plain HTTP GET from the `chipsalliance/omnixtend` repository (`OmniXtend-1.0.3/spec/TileLink-1.8.0.pdf`), which carries a copy of the SiFive document. Section numbers (`4.1`, `8.3.5`, ...) are those of this document. | `TileLink-1.8.0.pdf`, `tl180.txt` (pdftotext) |
| `[ST]` | *TileLink Coherence State-Transition Tables*, P. Loewenstein, Western Digital, 3 December 2019 (Apache-2.0), from the same repository; read for the Grant / Probe flows (data-carrying and data-less Grants, Probe caps) behind the Cache and Hub models. | `StateTransitionTables-1.8.0.pdf`, `tl180-sttables.txt` |

The task named "1.8.x"; 1.8.0 is the version obtained. `starfivetech.com/uploads/tilelink_spec_1.8.1.pdf` (a 1.8.1 copy a search engine lists) returned
HTTP 404 to a plain GET, so 1.8.1 was not used (it differs by textual corrections and a rewritten Deadlock Freedom chapter, per its release note).
The SiFive original is not downloaded from sifive.com.

## Files

| File | Content |
|------|---------|
| [rules.md](rules.md) | **the rule catalogue**: one stable ID per rule, each a named `tilelink::check::Rule` (checked by a test) or listed as not passively checkable |
| [net-rules.md](net-rules.md) | the crossbar monitor's rules N-1 .. N-6 (what a forwarding agent must do between its links: address routing, source / sink remapping, response and probe routing) |
| [messages.md](messages.md) | channels, signals, opcodes, parameters, message flows, permissions |

## Scope

In scope: TL-UL (Get, PutFullData, PutPartialData), TL-UH (bursts, ArithmeticData, LogicalData, Intent / HintAck), TL-C (AcquireBlock, AcquirePerm,
Probe, ProbeAck(Data), Release(Data), ReleaseAck, Grant(Data), GrantAck; permissions N / B / T; channels A-E; source and sink identifiers; denied and
corrupt), the link protocol rules above, a coherent system model with a golden scoreboard, bridges to AXI4-Lite and AXI4. TL-UL / TL-UH messages on channels B and C (TL 8.4, rules U-1 / U-2), coherent access by uncached masters through the hub, and crossbar / hierarchical topologies with
source and sink remapping (rules N-1 .. N-6, [net-rules.md](net-rules.md)). Out of scope (gaps, also listed in `crates/tilelink/README.md`): corrupt data on Put requests,
TileLink-to-legacy timeouts, cache-above-cache hierarchies.
