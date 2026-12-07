<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# AMBA ACE / ACE-Lite / ACE5-Lite reference (extracted from the Arm specifications)

The cited extraction the `amba::ace` checker and the coherent-system models are written from. Text is paraphrased from the
specifications (no copied passages or figures); every statement carries a source tag.

## Sources (local copies in `/mnt/ssd/carc-models-specs/amba/`, outside git)

| Tag | Document | File |
|-----|----------|------|
| `[H]` | AMBA AXI and ACE Protocol Specification, ARM IHI 0022 **Issue H.c** (2021): the latest issue that still contains ACE and ACE-Lite (Part D), plus ACE5 / ACE5-Lite (Part F, Appendix E1.2 cache stashing). Section and table numbers are this issue's (`D3.1.3`, `Table D4-9`). | `IHI0022Hc.pdf` |
| `[E]` | the same document, **Issue E** (2013; ACE is Part C there: `C3.1.3`, `Table C4-9`). The tables used here (D3-7, D3-8, D3-15, D3-22, D4-1 .. D4-29, D5-1 .. D5-12, D6-1, D6-2, D11-1, D11-2) were spot-compared with `[H]` and agree; Issue E numbers are given as the cross reference (`H D4-9 / E C4-9`). | `IHI0022E.pdf` |
| `[L]` | **Issue L** (27 Aug 2025, current). ACE and ACE5 content is removed; ACE5-Lite is defined as an AXI5 interface class constrained by properties (`B2.1.2`) with new request opcodes (`A7.2`, Table A7.3). Used for the ACE5-Lite subset (A5L-* rules). | `IHI0022L.pdf` |

Number mapping `[E]` -> `[H]` (checked against the captions of `IHI0022Hc.txt`): chapters C1 .. C10 become D1 .. D10, C11 (ACE-Lite) D11, C13 (interface
control) D12, C12 (DVM) D13, C14 D14. Tables of chapters 1, 2, 4, 5, 6 keep their index; in chapter 3 `E C3-1 .. C3-9` keep theirs, `E C3-10` (minimum / maximum
line sizes) has no table in `[H]` (text of D3.1.5), and `E C3-n` for n >= 11 is `H D3-(n-1)` (C3-11 cache-line constraints = D3-10, C3-12 ReadOnce / WriteUnique = D3-11,
C3-13 WriteBack / WriteClean = D3-12, C3-14 barrier = D3-13, C3-16 permitted responses = D3-15, C3-20 ACSNOOP = D3-19, C3-23 CRRESP meanings = D3-22). `[L]` has no snoop channels: ACE5 (cached) and ACE-Lite DVM-snoop details are only in `[H]`.

## 1. Interface classes

| Class | Content | Source |
|-------|---------|--------|
| ACE | AXI4 + `ARDOMAIN/AWDOMAIN`, `ARSNOOP/AWSNOOP`, `ARBAR/AWBAR`, `AWUNIQUE`, `RRESP[3:2]`, `RACK`, `WACK`, and the snoop channels AC, CR, CD | H D1, D3; E C1-C3 |
| ACE-Lite | ACE without AC/CR/CD, without `RACK` / `WACK`, without the extra `RRESP` bits; restricted transaction set (section 4) | H D11.1; E C11.1 |
| ACE5 | ACE with Issue-F additions (Inner Shareable deprecated, barriers removed, 4-bit `AWSNOOP` for stash on the Lite classes) | H F5 |
| ACE5-Lite | ACE-Lite + Shareable transactions + optional cache stash / CMO / atomic opcodes; no barriers; Inner Shareable deprecated | H F2, F5, E1.2; L B2.1.2, A7 |

## 2. Added signals

| Channel | Signal | Width | Source / meaning |
|---------|--------|-------|-----------------|
| AR | `ARDOMAIN` | 2 | manager; shareability domain, encoding below (H D3.1.1, Table D3-2) |
| AR | `ARSNOOP` | 4 | manager; transaction type (Table D3-7) |
| AR | `ARBAR` | 2 | manager; `[0]` set = barrier; `00` normal respecting barriers, `01` memory barrier, `10` normal ignoring barriers, `11` synchronisation barrier (H D3.1.2, Table D3-5; only `[0]` appears in Tables D3-7 / D3-8) |
| AW | `AWDOMAIN`, `AWSNOOP[2:0]`, `AWBAR`, `AWUNIQUE` | 2,3,2,1 | as AR; `AWUNIQUE` improves lower cache levels (Table D3-9) |
| R | `RRESP[3]` IsShared, `RRESP[2]` PassDirty | 2 | interconnect (H D3.2.1, Table D3-15) |
| R | `RACK` | 1 | manager; one cycle, not before the cycle after the `RVALID/RREADY` handshake of the last beat (H D3.3, Table D3-16) |
| B | `WACK` | 1 | manager; one cycle, not before the cycle after the `BVALID/BREADY` handshake (H D3.5, Table D3-17) |
| AC | `ACVALID/ACREADY`, `ACADDR`, `ACSNOOP[3:0]`, `ACPROT[2:0]` | | interconnect to manager (H D3.6.2, Table D3-18) |
| CR | `CRVALID/CRREADY`, `CRRESP[4:0]` = `{WasUnique, IsShared, PassDirty, Error, DataTransfer}` | | manager (H D3.7, Tables D3-20, D3-21) |
| CD | `CDVALID/CDREADY`, `CDDATA`, `CDLAST` | | manager; no strobes (H D3.8) |

`AxDOMAIN`: `00` Non-shareable, `01` Inner Shareable, `10` Outer Shareable, `11` System (Table D3-2). A Device access (`AxCACHE[1]=0`)
must be System; a Cacheable access (`AxCACHE[3:2]!=0`) must not be System (D3.1.1, Table D3-3).

## 3. Cache states (H D1.2.3, Table D1-1; E C1.2.3, Table C1-2)

Characteristics: Valid/Invalid, Unique/Shared, Clean/Dirty. States: **I**, **UC** (unique, clean), **UD** (unique, dirty: this cache must
write back), **SC** (shared, not responsible for memory), **SD** (shared, dirty: responsible for memory). Rules: a Unique line is in one
cache only; a line in several caches is Shared in every one; only one cache holds a given line Dirty; discarding a copy needs no
notification (so a Shared line may be in one cache only); a Clean line may go I (unless an external snoop filter is supported).
Store permission needs UC or UD (H D4.3.2).

## 4. Transaction encodings

Read address (`H Table D3-7 / E C3-7`; ACE-Lite subset `D11-1`, marked L):

| Group | ARBAR[0] | ARDOMAIN | ARSNOOP | Transaction |
|-------|----------|----------|---------|-------------|
| Non-snooping | 0 | 00, 11 | 0000 | ReadNoSnoop (L) |
| Coherent | 0 | 01, 10 | 0000 / 0001 / 0010 / 0011 / 0111 | ReadOnce (L) / ReadShared / ReadClean / ReadNotSharedDirty / ReadUnique |
| Coherent | 0 | 01, 10 | 1011 / 1100 | CleanUnique / MakeUnique |
| Cache maint. | 0 | 00, 01, 10 | 1000 / 1001 / 1101 | CleanShared (L) / CleanInvalid (L) / MakeInvalid (L) |
| Barrier | 1 | any | 0000 | read barrier (L) |
| DVM | 0 | 01, 10 | 1110 / 1111 | DVM Complete / DVM Message |

Write address (`H Table D3-8 / E C3-8`; ACE-Lite `D11-2`):

| Group | AWBAR[0] | AWDOMAIN | AWSNOOP | Transaction |
|-------|----------|----------|---------|-------------|
| Non-snooping | 0 | 00, 11 | 000 | WriteNoSnoop (L) |
| Coherent | 0 | 01, 10 | 000 / 001 | WriteUnique (L) / WriteLineUnique (L) |
| Memory update | 0 | 00, 01, 10 | 010 / 011 | WriteClean / WriteBack |
| Memory update | 0 | 01, 10 | 100 | Evict |
| Memory update | 0 | 00, 01, 10 | 101 | WriteEvict |
| Barrier | 1 | any | 000 | write barrier (L) |

All other combinations are Reserved. ACE5-Lite stash opcodes (`H Table E1-4`): `AWSNOOP` 1000 WriteUniquePtlStash, 1001
WriteUniqueFullStash (domains 01, 10), 1100 StashOnceShared, 1101 StashOnceUnique (domains 00, 01, 10); `AWBAR[0]=0`, `AWCACHE[1]=1`,
cache-line sized for the Full / StashOnce forms. `[L]` Table A7.3 re-encodes the same operations on a 5-bit `AWSNOOP`
(`0b01000`..`0b01101`, domains NSH / SH); the Shareable domain there is the Outer one.

### Constraints (H D3.1.4-D3.1.6, Tables D3-9 .. D3-13; E C3.1.4-C3.1.6, Tables C3-9 .. C3-14)

* **Cache line size**: ReadClean, ReadNotSharedDirty, ReadShared, ReadUnique, CleanUnique, MakeUnique, CleanShared, CleanInvalid,
  MakeInvalid, WriteLineUnique, WriteEvict, Evict must be one cache line: `AxLEN` in {1,2,4,8,16}, `AxSIZE` = data bus width, INCR
  aligned to the line, WRAP aligned to the size, FIXED not supported; domain Inner or Outer (CleanShared, CleanInvalid, MakeInvalid,
  WriteEvict also Non-shareable); `AxBAR` normal; `AxCACHE` Modifiable; `AxLOCK` 0, except ReadClean, ReadShared, CleanUnique which may
  be exclusive (Table D3-10). Data-less ones (CleanUnique .. Evict) still carry the line length. WriteLineUnique has every strobe set.
  Minimum line = max(16 B, bus width); maximum = min(2048 B, 16 x bus width) (H D3.1.5 text; E Table C3-10).
* **ReadOnce / WriteUnique**: domain Inner or Outer, burst INCR or WRAP, Modifiable, normal access (Table D3-11); sparse strobes allowed
  for WriteUnique.
* **WriteBack / WriteClean**: not FIXED; WRAP needs 2/4/8/16 beats aligned to bus width and not above a line; INCR at most 16 beats and
  must stay inside one cache line; domain not System; normal access; Modifiable; sparse strobes allowed (Table D3-12).
* **Barrier**: address 0, INCR, `LEN` 0, `SIZE` = bus width, Normal Non-cacheable, normal lock, `AxSNOOP` 0 (Table D3-13).
* **AWUNIQUE** (Table D3-9): WriteEvict must assert it; WriteClean must deassert it; WriteUnique / WriteLineUnique must deassert when the
  manager keeps a copy; WriteBack asserts only from a Unique line.

## 5. Read response and acknowledge

`RRESP[3:2]` = {IsShared, PassDirty}, constant over the burst, permitted pairs per request (`H Table D3-15 / D6-2`):

| Request | (IsShared,PassDirty) permitted |
|---------|-------------------------------|
| ReadNoSnoop, CleanUnique, MakeUnique, CleanInvalid, MakeInvalid, barrier, DVM | (0,0) |
| ReadOnce, ReadClean, CleanShared | (0,0), (1,0) |
| ReadNotSharedDirty | (0,0), (0,1), (1,0) |
| ReadShared | (0,0), (0,1), (1,0), (1,1) |
| ReadUnique | (0,0), (0,1) |

CleanUnique, MakeUnique, CleanShared, CleanInvalid, MakeInvalid, barrier and DVM complete in one R transfer with `RLAST`. `EXOKAY` only
for ReadNoSnoop, ReadClean, ReadShared, CleanUnique (reads) and WriteNoSnoop (writes) (D3.2.1, D3.4). `RACK` / `WACK` are sent for **every**
transaction (also non-shareable, barrier, DVM, Evict); they are never stalled; no ordering information (H D3.3, D3.5, D6.2.1).

## 6. Initiator state tables (H D4.5-D4.9; E C4.5-C4.9)

Start state = state just before the response is received (snoops that arrive in between are applied first). Legal end states: SF =
the manager supports an external snoop filter (clean lines never silently dropped); noSF = it does not (a Clean line may become I).
"exp" = expected. Start states not listed are illegal.

| Transaction | Start | RRESP[3:2] (IS,PD) | exp end | legal end SF | legal end noSF | Table |
|-------------|-------|---------|---------|--------|---------|-------|
| ReadNoSnoop | I (also UC SC; UD SD) | 00 | I, UC | I UC SC | I UC SC | D4-1/2 |
| ReadOnce | I | 00, 10 | I | I | I | D4-3 |
| ReadOnce | UC / UD / SC / SD | 00 (SC,SD also 10) | same, SC->UC | UC SC / UD SD / SC / SD | I UC SC / UD SD / I SC / SD | D4-4 |
| ReadClean | I | 00 / 10 | UC / SC | UC SC / SC | I UC SC / I SC | D4-5 |
| ReadClean | UC UD SC SD | as above | | | | D4-6 |
| ReadNotSharedDirty | I | 00 / 01 / 10 | UC / UD / SC | UC SC / UD SD / SC | I UC SC / UD SD / I SC | D4-7 |
| ReadNotSharedDirty | UC UD SC SD | 00, 01, 10 | | | | D4-8 |
| ReadShared | I | 00 / 01 / 10 / 11 | UC / UD / SC / SD | UC SC / UD SD / SC / SD | I UC SC / UD SD / I SC / SD | D4-9 |
| ReadShared | UC UD SC SD | | | | | D4-10 |
| ReadUnique | I (UC UD SC SD) | 00 / 01 | UC / UD | UC SC / UD SD | I UC SC / UD SD | D4-11/12 |
| CleanUnique | SC, SD (also I UC UD) | 00 | UC / UD (I stays I) | UC SC / UD SD | I UC SC / UD SD | D4-13/14 |
| MakeUnique (full-line store) | I SC SD (also UC UD) | 00 | UD | UD SD | UD SD | D4-17/18 |
| CleanShared | I UC SC | 00 / 10 | same (I,UC; SC->UC if 00) | | | D4-15 |
| CleanInvalid, MakeInvalid | I | 00 | I | I | I | D4-16, D4-19 |
| WriteNoSnoop | I UC UD (also SC SD) | | I UC->UC, UD->UC | I UC SC | I UC SC | D4-20/21 |
| WriteUnique, WriteLineUnique | I, UC, SC | | I, SC, SC | I; SC | I; I SC | D4-22, D4-23 |
| WriteBack (Shareable) | UD / SD | | I | I | I UC SC / I SC | D4-24 |
| WriteClean (Shareable) | UD / SD | | UC / SC | UC SC / SC | I UC SC / I SC | D4-26 |
| WriteEvict | UC | | I | I | I | D4-28 |
| Evict | UC, SC | | I | I | not used | D4-29 |

Rules shared by all (D4.3): a response with PassDirty moves the line to a Dirty state; with IsShared to Shared or Invalid; Unique may
always be kept as the equivalent Shared state; with no snoop filter a Clean line may be Invalid. Cache maintenance transactions do not
change the issuing manager's state, which must be: CleanShared from Clean or Invalid, CleanInvalid / MakeInvalid from Invalid (D4.3.4).
After a WriteBack / WriteClean the state is Clean or Invalid; with a snoop filter exactly I resp. clean (D4.3.3).

## 7. Snoop transactions (H D5; E C5)

`ACSNOOP` (Table D3-19): 0000 ReadOnce, 0001 ReadShared, 0010 ReadClean, 0011 ReadNotSharedDirty, 0111 ReadUnique, 1000 CleanShared,
1001 CleanInvalid, 1101 MakeInvalid, 1110 DVM Complete, 1111 DVM Message; the rest Reserved. Never on AC: ReadNoSnoop, CleanUnique,
MakeUnique, WriteNoSnoop, WriteUnique, WriteLineUnique, WriteBack, WriteClean, WriteEvict, Evict (D5.1.2). Recommended initiator ->
snoop map (D5.1, Table D5-1): CleanUnique -> CleanInvalid, MakeUnique -> MakeInvalid, WriteUnique -> CleanInvalid, WriteLineUnique ->
MakeInvalid, the others map to themselves; ReadUnique is a legal substitute for any snoop and CleanInvalid for all but ReadOnce reads
(Table D5-2, D6-1). A snoop is a full line, WRAP if more than one beat.

Required behaviour (Table D5-3): data must be transferred when the line is Dirty for every snoop except MakeInvalid; end state Shared or
Invalid for ReadClean / ReadNotSharedDirty / ReadShared; Invalid for ReadUnique / CleanInvalid / MakeInvalid; Clean or Invalid for
CleanShared; ReadOnce unconstrained. Never: I -> valid, Clean -> Dirty, Shared -> Unique, UD -> UC (D5.2).

Permitted end states and responses (`H Table D5-4/D5-5`, per-snoop D5-7..D5-12; E C5-4/C5-5): response bits are **PD** (PassDirty)
and **IS** (IsShared = a valid copy is kept; must be set whenever the end state is valid, ReadOnce included even for a kept Unique line).

| Initial | End | ReadOnce | ReadClean / NSD / Shared | ReadUnique, CleanInvalid, MakeInvalid | CleanShared | PD | IS |
|---------|-----|----------|---------|---------|---------|----|----|
| I | I | y | y | y | y | 0 | 0 |
| UC | I | y | y | y | y | 0 | 0 |
| UC | UC | y | | | y | 0 | 1 |
| UC | SC | y | y | | y | 0 | 1 |
| UD | I | y | y | y | y | 1 (MakeInvalid: 0 or 1) | 0 |
| UD | UD | y | | | | 0 | 1 |
| UD | SC | y | y | | y | 1 | 1 |
| UD | SD | y | y | | | 0 | 1 |
| SC | I | y | y | y | y | 0 | 0 |
| SC | SC | y | y | | y | 0 | 1 |
| SD | I | y | y | y | y | 1 (MakeInvalid: 0 or 1) | 0 |
| SD | SC | y | y | | y | 1 | 1 |
| SD | SD | y | y | | | 0 | 1 |

`CRRESP` meaning (`H Table D3-22 / E C3-23`; DT = DataTransfer, WU = WasUnique; E expected, P permitted, - not permitted), columns RO RC RN RS RU CI MI CS:

| IS PD DT WU | RO RC RN RS RU CI MI CS | meaning |
|-------------|-------------------------|---------|
| 0 0 0 0 | E E E E E E E E | invalid / invalidated |
| 0 0 0 1 | P P P P P E E E | was unique, invalidated |
| 0 0 1 x | P P P P E P P P | passing clean data, invalidated |
| x 1 0 x | - - - - - - - - | PassDirty without DataTransfer is illegal |
| 0 1 1 x | P E E P E E P P | passing dirty data, invalidated |
| 1 0 0 x | P P P P - - - E | valid and clean, not passed |
| 1 0 1 x | E E E E - - - P | passing clean data, keeping a copy |
| 1 1 1 x | P E E E - - - E | passing dirty data, keeping a copy |

IsShared must be LOW for ReadUnique / CleanInvalid / MakeInvalid. If DataTransfer is LOW, PassDirty must be LOW (MakeInvalid note).
`WasUnique` only when no other cache can hold the line; it may be permanently LOW; it lets the interconnect stop snooping. DataTransfer
returns a full line on CD in snoop order, `CDLAST` on the last beat, CD only after the AC handshake. A snooped master with a
WriteBack / WriteClean / WriteEvict / Evict in progress for the line completes it before answering (D5.2.5, D5.2.3); a master must
complete snoops before any of its AR requests or WriteUnique / WriteLineUnique can progress and must never wait for those.

## 8. Interconnect obligations (H D6; E C6)

* The interconnect orders same-line transactions. It must not send a snoop to a manager between providing that manager's response to a
  Coherent / Cache-maintenance transaction and receiving its `RACK` / `WACK`, and must not provide such a response while a snoop to
  the same line awaits its `CRRESP` (D6.2).
* Snoop obligations (Table D6-1): ReadOnce/Clean/NSD/Shared snoop until a copy is obtained, WasUnique, or all are snooped; CleanShared
  until a dirty copy / WasUnique / all; ReadUnique, CleanUnique, MakeUnique, CleanInvalid, MakeInvalid, WriteUnique, WriteLineUnique
  snoop until WasUnique or all. Never snoop the initiator. After a PassDirty response the remaining snoops may be MakeInvalid.
* Response `IsShared` is determined by the interconnect for ReadOnce, ReadClean, ReadNotSharedDirty, ReadShared, CleanShared
  (Table D6-2 lists the permitted pairs of section 5).

## 9. Domains, barriers, DVM

* Domains (D1.6.1): a single consistent definition of the managers in each domain; Outer includes Inner. A barrier or coherent
  transaction reaches the caches / managers of its domain (Table D3-3 gives the caches each AxCACHE/AxDOMAIN pair must access).
* Barriers (H D8.4 / E C8.4): read and write barrier are a pair with equal `AxID`, `AxBAR`, `AxDOMAIN`, `AxPROT`; pairs are issued in the
  same order on AR and AW (not necessarily in the same cycle); barrier IDs differ from non-barrier IDs unless the older one completed; an
  ACE master has at most 256 outstanding barriers; transactions after the barrier wait for both barrier responses. Barriers are not
  supported on ACE5 / ACE5-Lite (H F5.2; the Barrier_Transactions property in L).
* DVM (H D13; E C12): DVM Message / DVM Complete on AR (domain 01 or 10) with one R response, DVM Sync needs a later DVM Complete from the
  snooped side. Treated as encodings only here (see [dvm.md](dvm.md) and the rules.md NC rows).
* ACE5 / ACE5-Lite: Inner Shareable (01) is deprecated, use Outer (H F5.1, Table F5-1). `AWSNOOP` is 4 bits on the Lite classes from Issue G (F5.3).

## 10. Modelling conventions of this repository

* The checker is **event based** (`amba::ace::Ev`), simulator independent: address / response / acknowledge / snoop-channel handshakes
  as they complete, tagged with the manager index, plus an *optional* state report per (manager, line) for models and monitors that can see
  cache state. Bus-only evidence maintains a set of possible states per (manager, line) and flags contradictions; state reports enable
  the exact Table D4 / D5 checks. The rows of rules.md say which source each rule needs.
* The end-state column set is a configuration (`snoop_filter`).
