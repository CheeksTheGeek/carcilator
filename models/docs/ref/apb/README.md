<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AMBA APB reference (extracted from the Arm specification)

The cited extraction the `amba::apb` model and checker are written from. Text is paraphrased (no copied passages or figures); every
statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/amba/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[E]` | AMBA APB Protocol Specification, ARM IHI 0024 **Issue E** (28 Feb 2023, latest public; RME support for APB5). Section numbers (`3.4`, `4.1`, ...) are those of this issue. Requester / Completer terminology. | `IHI0024E.pdf` |
| `[D]`, `[C]`, `[B]` | Issues D (Apr 2021, APB5), C (APB v2.0, 2010, PPROT / PSTRB), B (AMBA 3 APB v1.0, 2004, PREADY / PSLVERR): downloaded for reference, **not read for this extraction**; what they introduced is taken from the revision statements and Appendix C of [E]. | `IHI0024{D,C,B}.pdf` |
| `[A2]` | AMBA Specification Rev 2.0, ARM IHI 0011A (1999), APB chapter: the origin of APB2. **Not read for this extraction**; APB2 is described through [E] (Table B-1: APB2 has no PPROT, PSTRB, PREADY, PSLVERR). | `IHI0011A.pdf` |

Issue E's Preface ("APB Revisions"), Appendix B Table B-1 (signal list per version) and Appendix C (revisions) give the version split used throughout: **APB2** = PSEL, PENABLE, PWRITE, PADDR, PWDATA, PRDATA;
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
