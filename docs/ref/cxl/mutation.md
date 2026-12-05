# Mutation run of the CXL rule checkers

`tools/cxl/mutate.sh <out.tsv>` builds the `cxl` test binaries with the `mutation` feature and runs every mutant against the fast test suites (`catalogue negatives limits maxmsg
cleanflows link68 link256 armux port io tl hdm switch swwin swacs`). The mutants (`src/mutation.rs`):

| Mutant | Meaning |
|---|---|
| `<ID>:off` | the rule never reports (its checks are deleted) |
| `<ID>:on` | every `Reporter::chk` of the rule sees its condition false |
| `<ID>:th:<i>:+1/-1` | threshold `i` of the rule (a `th(...)` hook: a timed limit, a count, a table entry) is moved by one |
| `<ID>:skip:<i>` | sub-condition `i` of the rule is deleted |

Result of the last run (round 6, 690 mutants of the rules of all families; the suites now include `swnew` and `swmfd`; the hooks of the new rules: `th` on the window bases and limits of the Alternate windows, the Alternate Bus Base / Limit, the BAR sizes, the ISA threshold (offset 100h), the VGA memory range, the VGA I/O ranges and the 16-bit-decode mask, the Memory Target Access encodings, the Bridge Control / Port Control Extensions / Alternate register masks, the Function BAR size; `skip` on the enable gates of the alternate decoders, of VGA, of Unclaimed Request Redirect and of the Message distinction of Source Validation): **630 killed, 16 survived, 44 not applicable, 0 timeouts, 0 unexplained**. The 16 survivors are the 13 of round 5 (below) and `CXL-AC10:on`, `CXL-AC14:on`, `CXL-AC8:th:2:+1`, explained below; the 44 n/a are the fail-only rules of the next section, unchanged. `CXL-FB13` (all four mutants) and `CXL-XF7:th:0:+1` / `:-1` are killed in this one clean run: in round 5 their labels were merged into one malformed line (`CXL-FB13CXL-XF7:th:0:+1/-1`) because `Reporter`-style `writeln!` of the hook list issued one `write(2)` per formatted piece and two processes appending to the list interleaved them. Fixed three ways: the hook list line is written with ONE `write(2)` (`mutation.rs`), `mutate.sh` refuses a list or label that is not exactly `CXL-<ID> th|skip <n>` / `<ID>:off|on|skip:<i>|th:<i>:+-1`, and it checks that the result has exactly one whole record per target. Two more defects of the runner found by this round's random-program tests: the marker file was written on every application of a mutant (millions of writes inside a 600-step program: a 300 s timeout that `mutate.sh` counted as a kill; now written once per process, and a timeout is reported as `timeout`, never as a kill, and counts among the unexplained), and orphaned test binaries of a killed run kept writing the marker files of the next run (turning `n/a` into `survived`: never kill a run without its children; wait 300 s or use a fresh output name). `tools/cxl/mutate.sh` takes `MUT_FILTER`, a regular expression on the mutant label, to run only the rules a change touched. Previous rounds: round 5 (596 mutants, 537 killed, 13 survived, 46 not applicable of which 2 were the malformed labels), round 4 (501 mutants: the rules CXL-SW5 and SW6 added, `chkretry` Nak / Ack timing; the suites included `switch`, the 68B CXL.io DLL, 256B retry and Link IDE; each mutant ran under `prlimit --as=8589934592 -- timeout 300`). Round 2 added the rules XF13 XF14 GP1..GP5 VR1 VR2 SW1..SW3 (and the hooks `th(CXL-VR1)`, `th(CXL-GP3)`, `skip(CXL-XF13)`); the pairs `viral_window_limit`, `gpf_timeout_limit`, `clean_gpf_and_viral_flows` in `tests/limits.rs` kill their threshold and `:on` mutants. Every `:off`, every `:skip` and every `th` mutant of a timed or counted limit is killed (the at-limit pairs of `tests/limits.rs`, `tests/maxmsg.rs`, the byte-exact window probes of `tests/swnew.rs`, `tests/swmfd.rs`). The 60 others (16 survivors, 44 not applicable) are explained here, and each explanation is a property the tests prove, not an assertion.

## Not applicable (44): `:on` of a rule that only reports through `fail`

The rules below are judged at sites that call `Reporter::fail` (the condition is the control flow around the call), so there is no `chk` condition for `:on` to force false; the
marker file shows the mutated spot was never reached. Their `:off` mutants are killed, i.e. every one of them is caught by its negative scenario, and their `fail` sites are
reached by it (checked by grep: none of the 44 has a `chk(Rule::<Name>, ...)` site in `src/`):
`AM7 AM8 AM12 AM14 AM18 AM19 AM20 AM22 AM23 CA14 CM9 DV3 DV6 DV7 FL3 FL7 FL8 FL9 FL11 LL1 LL2 LL3 LL4 LL11 RT2 RT8 XF5 XF8 XF9 XF12`, and from round 2 `GP3 GP5 SW3 VR1` (GP3 and VR1 report through `fail` at a timeout / window site, GP5 and SW3 are single `fail` sites), and from round 3 `FL14 DL7 DL8 DL9 XF17 XF19 ID1 ID2 ID3 ID4` (single `fail` sites; ID1..ID3 report through the message-to-rule mapping of the Link IDE checker). Their `:off` mutants are killed by the `dllneg`, `retryneg` and `idneg` negatives.

## Equivalent mutants (16 survivors)

* **`CXL-AM15:on`** (Status Synchronisation resolution). The check `res == Active` is evaluated only when a vLSM becomes Active after a Status exchange that Table 5-4
  resolved to a state other than Active: `maybe_resolve` sets the vLSM to the resolved state itself, so when the resolution is Active the later transition event finds the vLSM
  already Active and never reaches the check. Every reachable evaluation already fails, so forcing it to fail changes nothing (the failing case is the negative scenario).
* **`CXL-FL6:th:{0,2,5,7,9}:+1`** (68B maximum messages per flit, kinds D2H Req, D2H DH, H2D DH, M2S RwD, S2M DRS). A flit cannot hold one message more than the limit of the table:
  D2H Req is limited by the geometry of the flit (four slots, one request each, the limit is 4: `pack68` fails for 5), and a data header is followed by its data slots (four per
  header), so a second data-header slot cannot follow in the same flit. `tests/maxmsg.rs` constructs, for every kind, the flit with exactly the limit (clean) and the flit with
  one more (reports `CXL-FL6`) and asserts that exactly these five kinds have no flit with one more.
* **`CXL-XF7:th:{2,5,7,9}:+1`** (256B maximum per 128B group, kinds D2H DH, H2D DH, M2S RwD, S2M DRS). Data headers of one kind are at least 4n + 1 slots apart (n headers, 4n
  data slots), so no 8-slot window (AB, BC, CD, DA) holds more than the limit: for M2S RwD (limit 2) the headers are five slots apart and a third one would be ten away.
  `tests/maxmsg.rs` asserts that exactly these four kinds cannot exceed their limit and that every other kind reports `CXL-XF7` at limit + 1 and is clean at the limit.

* **`CXL-SW10:th:1:+1`** (Prefetchable Base / Limit write mask 0xFFF0 -> 0xFFF1). The register reads back `stored | 1` (the 64-bit capability nibble is always 1h, 7.5.1.3.9), so bit 0 of the stored value is never visible.
* **`CXL-AC1:on`, `CXL-AC2:on`** (Source Validation, Translation Blocking). Both rules govern only decisions whose prescription is an ACS Violation (`swref::want_up_req` returns `AcsSrcVal` /
  `AcsTransBlock` only together with `UpDid::Viol`). `SwCfgChecker::judge_up` handles a matching violation (prescribed and done) in its own branch, which reports `CXL-AC9` when the handling
  (status, silence) is wrong, and returns before the generic `chk(gov, want == did)`. The generic check is therefore reached for these two rules only when the switch did NOT declare a violation
  (the kinds differ), where `want == did` is false and the rule already reports; forcing the condition false changes nothing. The three outcomes are all exercised: the negative scenarios
  (`AcsSrcVal`, `AcsTransBlock`), the fault runs `sv_ignored`, `tb_ignored` (reports exactly this rule) and the matching case with a wrong status (reports `CXL-AC9` only, `tests/swacs.rs`
  `violation_handling`, `each_fault_is_caught_by_exactly_its_rule`).

* **`CXL-AC10:on`, `CXL-AC14:on`** (I/O Request Blocking, Source Validation of Messages): the same property as `CXL-AC1:on` / `AC2:on`: both rules govern only decisions whose prescription is an ACS Violation (`swref::want_up_tlp` returns `AcsIoBlock` / `AcsMsgSrcVal` only together with `UpDid::Viol`), which `judge_up` handles in its own branch (a matching violation is judged by `CXL-AC9`), so the generic `chk(gov, want == did)` is reached for them only when the kinds differ, and there it already reports. The three outcomes are exercised: the cases `iob_ignored` / `msg_sv_ignored` (reports exactly this rule), the intact runs (clean) and the matching case with a wrong status (reports `CXL-AC9` only).
* **`CXL-AC8:th:2:+1`** (the Control Register bits I/O Request Blocking and Unclaimed Request Redirect, mask 1080h + 1 = 1081h): the mask `acs::IOB | acs::URR` plus 1 adds bit 0 (Source Validation), which the capability bits 0..6 contribute anyway, so the writable bits do not change; `-1` (107Fh) removes both bits and is killed by `swnew::enhanced_capability_controls` and the case `iob_ignored`. A structural equivalence of the same kind as `CXL-SW10:th:1:+1`.

## What the survivors of the first run taught

The first run had 66 survivors and 30 n/a. The survivors were: per-kind maxima without a flit at the limit (`tests/maxmsg.rs` added), PM response times without a pair
(`tests/limits.rs almp_times`), the CXL.io throttle hook on a boolean instead of the thresholds (the hook now moves the two real thresholds, 2 consecutive CXL.io flits at 64 GT/s
and 2 in four at 128 GT/s, `io_throttle_limits`), the retry buffer room at NumFreeBuf = 1 (a Full_Ack-carrying LLCRD), the data-header-in-H-slot limit at 17 owed slots,
model-side hooks that were not rule thresholds (Flex Bus transmit counts, the device's commit delay: removed), and `:on` mutants of checks that no clean test evaluated
(`tests/cleanflows.rs`, `legal_flows_reach_every_check` in `tests/hdm.rs`).
