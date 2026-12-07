<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AMBA AXI family reference (extracted from the Arm specifications)

This directory is the cited extraction the `crates/amba` models and checkers are written from. Text is paraphrased from the
specifications (no copied passages or figures); every statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/amba/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[L]` | AMBA AXI Protocol Specification, ARM IHI 0022 **Issue L** (27 Aug 2025, latest public). AXI5 / AXI5-Lite / ACE5-Lite family only; "AXI3, AXI4, AXI4-Lite, ACE, and ACE5 content removed" (its release table, and B2.1). | `IHI0022L.pdf` |
| `[H]` | AMBA AXI and ACE Protocol Specification, ARM IHI 0022 **Issue H.c** (2021). Still contains AXI3, AXI4, AXI4-Lite, AXI5, AXI5-Lite. Section numbers `A3.4.1`, `E1.1`, ... are those of this issue. | `IHI0022Hc.pdf` |
| `[E]` | AMBA AXI3, AXI4, and AXI4-Lite, ARM IHI 0022 **Issue E** (2013). Used for AXI3 write data interleaving (section A5.3.3) which later issues only point back to. | `IHI0022E.pdf` |
| `[S]` | AMBA AXI-Stream Protocol Specification, ARM IHI 0051 **Issue B** (2021; AXI4-Stream and AXI5-Stream). Section numbers are its own (`2.2`, `3.3`, ...). | `IHI0051B.pdf` |

Rule of citation: AXI3 / AXI4 / AXI4-Lite material is cited to `[H]` (or `[E]`); AXI5 material to `[L]` with the `[H]`
section where it has one; where `[L]` renumbered an unchanged rule, both are given (`[L A3.1.2 / H A3.4.1]`). `[L]` section
numbers: A2 transport, A3 transactions, A4 attributes, A5 IDs and ordering, A6 atomic accesses.

## Files

| File | Content |
|------|---------|
| [signals.md](signals.md) | channel signal lists per interface class (AXI3, AXI4, AXI4-Lite, AXI5, AXI5-Lite), widths, defaults |
| [handshake-ordering.md](handshake-ordering.md) | VALID/READY rules, channel dependencies, IDs and ordering, interleaving, responses, QoS / region / user |
| [burst.md](burst.md) | burst types, address and byte-lane equations, 4 KB rule, narrow and unaligned transfers, WSTRB, worked values |
| [exclusive-atomic.md](exclusive-atomic.md) | exclusive access, AXI3 locked access, AXI5 atomic transactions (AWATOP), unique ID indicator |
| [lite.md](lite.md) | AXI4-Lite / AXI5-Lite subset |
| [stream.md](stream.md) | AXI4-Stream signals and rules |
| [rules.md](rules.md) | **the rule catalogue**: one stable ID per normative rule, each implemented as a named `Rule` in `crates/amba` (checked by a test) or listed as not passively checkable with the reason |

## Scope

In scope: the topics above for AXI3, AXI4, AXI4-Lite, AXI5 (AXI5 deltas on those topics only: AWATOP atomics, the unique
ID indicator, Read_Interleaving_Disabled, the AXI5 Lite subset) and AXI4-Stream (AXI5-Stream TWAKEUP).

Out of scope (specified by Issue L / H.c but not modelled; each is a separate extension that does not change the base
rules): credited transport and resource planes, cache stashing, deallocating transactions, cache maintenance, DVM, snoop
channels and all ACE / ACE5 coherency, barrier transactions, shareability domains, Trace and Loopback signals, QoS Accept,
Wakeup / interface clock gating, MPAM, Memory Tagging, Untranslated transactions (MMU*), NSAID, Memory Encryption Contexts,
Prefetch, WriteZero / WriteDeferrable opcodes, read data chunking, Poison and parity check signals (AXI5 / AXI5-Stream
`Check_Type`). Signals of these features are ignored by the checker.
