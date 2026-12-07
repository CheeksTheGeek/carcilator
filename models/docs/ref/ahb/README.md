<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AMBA AHB reference (AHB5 / AHB-Lite, extracted from the Arm specifications)

The cited extraction the `amba::ahb` models and checker are written from. Text is paraphrased (no copied passages or figures); every
statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/amba/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[C]` | AMBA AHB Protocol Specification, ARM IHI 0033 **Issue C** (2021, latest public found; AHB-Lite and AHB5, Manager / Subordinate terminology). Section numbers (`3.6`, `10.4`, ...) are those of this issue. Issue C adds signal width properties, write strobes (`HWSTRB`), user signals, parity. | `IHI0033C.pdf` |
| `[B]` | AMBA 5 AHB Protocol Specification, ARM IHI 0033 **Issue B.b** (2015), the issue that introduced AHB5. Downloaded as a reference copy; **not read for this extraction** (nothing is cited to it). | `IHI0033Bb.pdf` |
| `[A2]` | AMBA Specification Rev 2.0, ARM IHI 0011A (1999), chapter 3 "AMBA AHB" (only sections 3.11 arbitration, quoted below, were read; 3.9.5 / 3.12 SPLIT / RETRY are known from their titles and the text of 3.11 only): the full AHB with `HBUSREQx` / `HGRANTx` / `HLOCKx` arbitration and SPLIT / RETRY. **The only source of the arbitration signals**: AHB-Lite and AHB5 have no arbiter signals (a single Manager per interface; multi-Manager systems use an interconnect the specification does not define, [C 1.1.3, 4.1]). | `IHI0011A.pdf` |

Rule of citation: [C] section numbers for everything AHB-Lite / AHB5; [A2] section numbers (`3.11.5`, ...) for the arbitration and
SPLIT / RETRY material, tagged `A2`.

## Files

| File | Content |
|------|---------|
| [signals.md](signals.md) | signals and properties (AHB-Lite vs AHB5), widths, signal validity table |
| [transfers.md](transfers.md) | transfer types, burst encodings and address equations, the 1KB rule, waited transfers, responses, protection / memory types, secure, locked, exclusive, endianness, user signals |
| [arbitration.md](arbitration.md) | multi-Manager systems: what [C] says, the AHB2 arbitration rules from [A2] used by the interconnect model |
| [rules.md](rules.md) | **the rule catalogue**: one stable ID per rule, each a named `amba::ahb::Rule` (checked by a test) or listed as not passively checkable |

## Scope

In scope: AHB-Lite and AHB5 as in [C] chapters 2-11: HTRANS / HBURST (SINGLE, INCR, WRAP4/8/16, INCR4/8/16) / HSIZE / HPROT (4-bit and
the 7-bit extended memory types) / HREADY / HREADYOUT / HRESP two-cycle error / HEXCL, HMASTER, HEXOKAY exclusive transfers /
HMASTLOCK locked transfers / HNONSEC secure transfers / HWSTRB / user signals (HAUSER, HWUSER, HRUSER, HBUSER) / the endianness property
(BE8, BE32) / decoder, multiplexor, default Subordinate, and a minimal multi-Manager arbiter honouring HMASTLOCK.

Out of scope (gaps, each repeated in `rules.md` where it has a row): interface parity protection (`Check_Type`, [C] chapter 12), AHB2
SPLIT / RETRY responses and `HBUSREQ` / `HGRANT` / `HSPLIT` signals as protocol signals (AHB-Lite and AHB5 do not have them; the arbiter
model uses only their *effect*), multi-copy atomicity and single-copy atomicity size (system properties, [C] chapter 9), the memory-type
behaviour of intermediate components ([C 3.9.4-3.9.6]), `Stable_Between_Clock` glitch behaviour, user-signal semantics.
