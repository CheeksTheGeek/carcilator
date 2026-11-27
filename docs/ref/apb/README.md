<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AMBA APB reference (extracted from the Arm specification)

The cited extraction the `amba::apb` model and checker are written from. Text is paraphrased (no copied passages or figures); every
statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/amba/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[E]` | AMBA APB Protocol Specification, ARM IHI 0024 **Issue E** (28 Feb 2023, latest public; RME support for APB5). Section numbers (`3.4`, `4.1`, ...) are those of this issue. Requester / Completer terminology. | `IHI0024E.pdf` |
| `[D]` | Issue D (Apr 2021): introduced APB5 (wake-up, user signals, parity). | `IHI0024D.pdf` |
| `[C]` | Issue C = APB v2.0 (2010): introduced PPROT and PSTRB (APB4). | `IHI0024C.pdf` |
| `[B]` | Issue B = AMBA 3 APB v1.0 (2004): introduced PREADY and PSLVERR (APB3). | `IHI0024B.pdf` |
| `[A2]` | AMBA Specification Rev 2.0, ARM IHI 0011A (1999), the APB chapter: APB2 (two-cycle transfers only). | `IHI0011A.pdf` |

Issue E, section 1.2 ("revisions") gives the version split used throughout: **APB2** = PSEL, PENABLE, PWRITE, PADDR, PWDATA, PRDATA;
**APB3** adds PREADY, PSLVERR; **APB4** adds PPROT, PSTRB; **APB5** adds PWAKEUP, PAUSER, PWUSER, PRUSER, PBUSER, parity check
signals, and (Issue E) PNSE for RME.

## Files

| File | Content |
|------|---------|
| [signals.md](signals.md) | signal list per version, widths, optional-signal compatibility tables |
| [transfers.md](transfers.md) | state machine, write / read transfers, wait states, error response, strobes, protection, wake-up, user signals |
| [rules.md](rules.md) | **the rule catalogue**: one stable ID per rule, each a named `amba::apb::Rule` (checked by a test) or listed as not passively checkable |

## Scope

In scope: everything above for APB2 to APB5 except parity. Out of scope (listed as gaps): interface parity protection
(`Check_Type`, [E] chapter 5: `PADDRCHK` and the other check signals), the semantic use of the user signals, RME permission checks
beyond the PNSE / PPROT[1] encoding.
