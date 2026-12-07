<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Avalon reference (extracted from the Intel / Altera Avalon Interface Specifications)

The cited extraction the `avalon` crate (`crates/avalon`) is written from. Text is paraphrased (no copied passages or figures); every statement
carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/avalon/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[AV]` | *Avalon Interface Specifications*, **version 22.3** (document id 683091, last edition 2025-09-03), read as the HTML topics of `https://docs.altera.com/` (the Fluid Topics `api/khub` map and topic endpoints: plain GETs, no authentication). The PDF at intel.com is not obtainable by a plain download (HTTP 403, as for the P-tile / R-tile guides), so the topics were fetched and flattened to text; **figures are not in the text**, timing statements are taken from the prose that accompanies each figure. Section numbers (`3.5.5.1`, `5.9.1`, ...) are those of this document (chapter 3 Memory-Mapped, 4 Interrupt, 5 Streaming, 6 Streaming Credit, 7 Conduit). | `avalon-22.3.txt`, `toc.json` |

Older copies of the specification (MNL-AVABUSREF-2.0, 2011) predate `readyAllowance`, `waitrequestAllowance`, `writeresponsevalid` and `response`
and were not used.

## Files

| File | Content |
|------|---------|
| [rules.md](rules.md) | **the rule catalogue**: one stable ID per rule, each a named `avalon::mm::Rule`, `avalon::st::Rule` or `avalon::irq::Rule` (checked by a test) or listed as not passively checkable |
| [signals.md](signals.md) | signal roles, interface properties, transfer definitions and the model's configuration |

## Scope

In scope: Avalon-MM (read, write, `waitrequest` with and without `waitrequestAllowance`, pipelined reads with `readdatavalid` or fixed latency,
bursts with `burstcount` / `beginbursttransfer` / `constantBurstBehavior` / `burstOnBurstBoundariesOnly`, `byteenable`, `response`,
`writeresponsevalid`, `lock`, `minimumResponseLatency`, pending-transaction limits), Avalon-ST (`valid` / `ready` with `readyLatency` and
`readyAllowance`, packets with `startofpacket` / `endofpacket` / `empty`, `channel`, `error`), interrupts, bridges to AXI4. Out of scope (gaps, in the
rules.md NC rows): fixed wait states without `waitrequest` (`readWaitTime`, `writeWaitTime`, `setupTime`, `holdTime`), line-wrapped bursts, byte
addressing and symbol burst units, Avalon-ST credit interfaces, multiple beats per cycle, clock / reset interfaces beyond the reset level, conduits
(no protocol), tristate conduits.
