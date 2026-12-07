<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# APB rule catalogue

One row per rule the checker implements. `ID` is stable; `Name` is the variant of `amba::apb::Rule`. A test
(`crates/amba/tests/apb_rules.rs`, `catalogue_matches_checker`) parses this file and fails if a row has no `Rule`, a `Rule` has no
row, or a `Rule` has no negative scenario; it prints the match counts. Versions: `all` = APB2..APB5, `3+` = has PREADY (APB3 and
later), `4+` = has PPROT / PSTRB, `5` = APB5. Sources: see [README.md](README.md) (`E` = IHI0024 Issue E). "derived" rows are not
literal statements of the specification but follow from its state machine; "hygiene" rows (SYS-*) catch simulation-only defects; the X-* rows are the signal-validity rules of Appendix A.

## Checked rules

| ID | Name | Versions | Source | Rule |
|----|------|----------|--------|------|
| RST-1 | ResetNotIdle | all | E 4.1 (derived) | `PSEL` and `PENABLE` are LOW while `PRESETn` is LOW and at the first edge that samples it HIGH (IDLE is the default state) |
| SM-1 | EnableWithoutSel | all | E 4.1 | `PENABLE` HIGH implies `PSEL` HIGH (no ACCESS state without SETUP / selection) |
| SM-2 | SetupNotOneCycle | all | E 4.1 | the SETUP cycle (`PSEL` HIGH, `PENABLE` LOW) is followed by an ACCESS cycle: SETUP lasts exactly one clock |
| SM-3 | AccessNoSetup | all | E 4.1 | `PENABLE` rises only after a SETUP cycle (never IDLE to ACCESS, never ACCESS to ACCESS after completion) |
| SM-4 | AccessAbandoned | 3+ | E 3.1.2, 4.1 | while `PREADY` is LOW in ACCESS the interface stays in ACCESS: `PSEL` and `PENABLE` stay HIGH |
| ST-1 | PaddrChange | all | E 3.1.2, 3.3.2, 4.1 | `PADDR` is unchanged from SETUP through the last ACCESS cycle |
| ST-2 | PwriteChange | all | E 3.1.2, 3.3.2, 4.1 | `PWRITE` is unchanged from SETUP through the last ACCESS cycle |
| ST-3 | PwdataChange | all | E 3.1.2, 4.1 | `PWDATA` (write transfers) is unchanged from SETUP through the last ACCESS cycle |
| ST-4 | PstrbChange | 4+ | E 3.1.2, 4.1 | `PSTRB` is unchanged from SETUP through the last ACCESS cycle |
| ST-5 | PprotChange | 4+ | E 3.1.2, 3.3.2, 4.1 | `PPROT` (and `PNSE`, which has the same validity as the protection type) is unchanged from SETUP through the last ACCESS cycle |
| ST-6 | PauserChange | 5 | E 3.8.2, 4.1 | `PAUSER` has the same value in SETUP and every ACCESS cycle |
| ST-7 | PwuserChange | 5 | E 3.8.2, 4.1 | `PWUSER` (write transfers) has the same value in SETUP and every ACCESS cycle |
| ST-8 | WakeupDropped | 5 | E 3.7.2 | `PWAKEUP` HIGH in a cycle with `PSEL` HIGH stays HIGH until `PREADY` is asserted (end of the transfer) |
| RS-1 | PstrbOnRead | 4+ | E 3.2 | `PSTRB` is all LOW in a read transfer |
| CF-1 | DataWidth | all | E 2.1.2 | the data bus is 8, 16 or 32 bits wide (configuration check, reported at the first sample) |
| CF-2 | FeatureVersion | all | E 3.6.2, 3.7.1, 3.8.1 | `PWAKEUP`, user signals and `PNSE` are configured only on an APB5 interface (configuration check) |
| CF-3 | PnseNeedsPprot | 5 | E 3.6.2 | an interface with `PNSE` also has `PPROT` (configuration check) |
| X-1 | XSel | all | E A.1 | `PSEL` is never X/Z after reset, and `PENABLE` is not X/Z while `PSEL` is HIGH |
| X-2 | XReady | 3+ | E A.1 | `PREADY` is never X/Z during an ACCESS cycle |
| X-3 | XCtl | all | E A.1 | `PADDR`, `PWRITE`, `PPROT`, `PNSE`, `PSTRB` and (writes) `PWDATA` are not X/Z while `PSEL` is HIGH |
| X-4 | XRdata | all | E A.1 | `PRDATA` is not X/Z in the completing cycle of a read |
| X-5 | XErr | 3+ | E A.1, 3.4 | `PSLVERR` is not X/Z in the completing cycle of a transfer (valid only then) |
| SYS-1 | Timeout | all | hygiene | an ACCESS phase lasts more than `timeout` cycles |
| SYS-2 | OutstandingAtEnd | all | hygiene | at `finish()` a transfer is still in progress |

## Not passively checkable (or not checked)

| ID | Statement | Source | Why not checked |
|----|-----------|--------|-----------------|
| NC-1 | an unaligned `PADDR` gives an UNPREDICTABLE result | E 2.1.1 | the result is the Completer's choice; nothing is prohibited |
| NC-2 | `PSLVERR` recommended LOW when `PSEL`, `PENABLE` or `PREADY` is LOW | E 3.4 | a recommendation, not a requirement |
| NC-3 | `PREADY` may take any value while `PENABLE` is LOW | E 3.1.2 | permission, not a rule |
| NC-4 | a Completer may wait for `PWAKEUP` before asserting `PREADY` (deadlock if never asserted); `PWAKEUP` recommended one cycle ahead of `PSELx` and deasserted when idle | E 3.7.2 | recommendations; the deadlock shows up as SYS-1 |
| NC-5 | `PWAKEUP` is glitch-free | E 3.7.2 | cycle sampling cannot see glitches |
| NC-6 | `PWUSER` / `PRUSER` / `PBUSER` / `PAUSER` meaning | E 3.8 | implementation defined; validity windows of `PRUSER` / `PBUSER` are covered by X-4 / X-5 style hygiene only when the user signal is present |
| NC-7 | a transaction that gets an error may or may not have changed the peripheral; a read error may return invalid data | E 3.4 | both outcomes are legal |
| NC-8 | PSTRB / PPROT / RME_Support compatibility between connected interfaces | E Tables 3-1, 3-3, 3-6 | needs both ends of a connection; the models take one configuration |
| NC-9 | parity protection (`Check_Type`, check signals) | E chapter 5 | gap: not modelled |
| NC-10 | mapping of `PSLVERR` to `RRESP` / `BRESP` / `HRESP` in bridges | E 3.4.3 | bridge behaviour; asserted by the bridge model tests |
