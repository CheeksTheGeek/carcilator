<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Wishbone B4 reference (extracted from the OpenCores specification)

The cited extraction the `wishbone` crate (`crates/wishbone`) is written from. Text is paraphrased (no copied passages or figures);
every statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/wishbone/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[B4]` | *Wishbone B4: WISHBONE System-on-Chip (SoC) Interconnection Architecture for Portable IP Cores*, OpenCores, 2010 (128 pages), downloaded from `https://cdn.opencores.org/downloads/wbspec_b4.pdf` by a plain HTTP GET. Section numbers (`3.1.3`, ...) and `RULE` / `PERMISSION` / `OBSERVATION` / `RECOMMENDATION` numbers are those of this document. | `wbspec_b4.pdf`, `wbb4.txt` (pdftotext) |

The document numbers its normative statements (`RULE 3.20`, `PERMISSION 4.15`, ...); the catalogue cites them directly.

## Files

| File | Content |
|------|---------|
| [signals.md](signals.md) | signal list, widths, which are optional, tag types |
| [cycles.md](cycles.md) | standard and pipelined handshakes, bus cycle kinds, registered-feedback bursts, address sequences |
| [rules.md](rules.md) | **the rule catalogue**: one stable ID per rule, each a named `wishbone::check::Rule` (checked by a test) or listed as not passively checkable |

## Scope

In scope: Wishbone B4 classic (standard) and pipelined handshakes, SINGLE READ/WRITE, BLOCK READ/WRITE and RMW cycles, registered
feedback bus cycles (`CTI_IO`, `BTE_IO`: classic, constant address, incrementing with linear / 4 / 8 / 16 wrap, end of burst), `ERR` / `RTY`
terminations, tag signals (`TGA`, `TGD`, `TGC`) and bridges to AXI4. Out of scope (gaps): the WISHBONE DATASHEET and the endian /
granularity statements (RULE 2.00-2.30, 3.90-3.1010 beyond the supported widths), `LOCK_O` arbitration, multi-master `INTERCON` and
SYSCON / clock generation, tag semantics beyond their stability, big-endian byte order, non-byte (nibble / word) granularity, `STALL`
used without pipelined mode.
