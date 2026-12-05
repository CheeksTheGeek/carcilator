<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# UFS models (`ufs`)

A UFS device (target), a UFSHCI host controller, a host driver and two rule checkers, written from JESD220 UFS 4.0 (JESD220F) and UFS 3.1
(JESD220E) and JESD223 UFSHCI (JESD223G = 5.0 text, JESD223C = 2.1 text). Same pattern as `nvme` / `usbhc`: a simulator independent crate,
Carcilator foreign modules, an independent SystemVerilog reference and the gates. The specifications are licensed: sources cite clauses, tables
and figures and quote nothing but a few words.

| Item | Where |
|------|-------|
| Crate (pure Rust, simulator independent) | `crates/ufs` |
| Carcilator foreign modules (host, device, link monitor) | `crates/ufs-carc` |
| Rule catalogue (generated, gated) with revision column | `docs/ref/ufs/rules.md`, `docs/ref/ufs/versions.md` |
| Build / run / gates | `tools/ufs/{build,run_all,test,mutate}.sh`, `tools/ufs/gen_tb.py`, `tools/ufs/faults.tsv` |
| Independent SV reference device | `rtl/ufs_ref/ufs_ref_dev.sv` |

## The link: UniPro and M-PHY are "defined here"

M-PHY and UniPro are separate MIPI specifications. UFS 4.0 references M-PHY 5.0 and UniPro 2.0; on disk there is only M-PHY v2.0 (2012,
`/root/hw-specs/mipi`) and no UniPro text, so neither is cited. The models sit at the UniPro T_CO_SAP service boundary, which JESD220 clause 9.3
itself describes: one message per UPIU with EOM on its last fragment, no end-to-end flow control. Below that boundary everything is "defined
here": the link carries one 32-bit word per 10 ns link clock (`WORD_PS`), valid / last (EOM) per direction, no back pressure; RST_n and the three
supply ramps are pins. UIC commands (DME_GET / SET / LINKSTARTUP / ...) are modelled as the UFSHCI register interface describes them; the MIB
attribute store behind DME_GET / DME_SET is a map ("defined here", UniPro MIB not on disk).

## What is modelled

* `upiu`: the UPIU codec for every type (NOP OUT / IN, COMMAND, RESPONSE, DATA OUT / IN, READY TO TRANSFER, TASK MANAGEMENT REQUEST / RESPONSE,
  QUERY REQUEST / RESPONSE, REJECT) with EHS and padding, Query function / opcode / response codes, task management functions and service
  responses (Tables 10.1 - 10.59).
* `dev`: the device: SCSI subset (TEST UNIT READY, INQUIRY, REQUEST SENSE, READ CAPACITY (10, 16), READ / WRITE (6, 10, 16), SYNCHRONIZE CACHE,
  START STOP UNIT, REPORT LUNS, MODE SENSE (10), VERIFY, PRE-FETCH, FORMAT UNIT, SEND DIAGNOSTIC; others answer ILLEGAL REQUEST), logical units
  with sparse media, the four well known logical units with their command lists (Table 10.64), unit attention (10.8.9), READY TO TRANSFER with
  bMaxNumOfRTT / bMaxDataOutSize, DATA OUT mismatch handling (Flags.D), residual flags, query (flags, attributes, descriptors with the access
  properties of Tables 14.25 / 14.27 and every Query Response code), task management (ABORT TASK, ABORT / CLEAR TASK SET, LOGICAL UNIT RESET, QUERY
  TASK / SET), power modes Active / UFS-Sleep / UFS-PowerDown with their transitions (Tables 7.4 - 7.7, 7.9, 7.10), RST_n detection (tRSTW, tRSTF),
  fDeviceInit, power-on / hardware reset defaults (Table 7.3). All latencies are "defined here" (`dev::Lat`).
* `hci`: UFSHCI legacy single doorbell mode: CAP, VER, IS / IE, HCS, HCE, UTRLBA / UTMRLBA, doorbells, clear, run-stop, UTRLCNR, UTRIACR (counter
  threshold and 40 us timer), UIC command interface (DME_GET, SET, PEER_*, ENABLE, RESET, ENDPOINTRESET, LINKSTARTUP, HIBERNATE_*), UTRD / UCD /
  4DW PRDT, scatter / gather DATA IN placement, DATA OUT generation from READY TO TRANSFER, task management list.
* `drv`, `scen`: a driver written the way JESD223 clause 7 describes bring-up and request building, and the session both the tests and the
  Carcilator runs execute (power-up, HCE, link startup, NOP, queries, unit attention, data-checked reads and writes in several forms with
  scatter / gather and batches, deliberately invalid commands with their statuses, a DATA OUT mismatch, task management including an aborted write,
  power modes, hardware reset and a RST_n glitch, interrupt aggregation by threshold and timer).
* `chk`, `hchk`, `rules`: 110 rules (`docs/ref/ufs/rules.md`), each with a clause citation; `LinkChk` watches the UPIUs and pins (host rules: framing,
  query use, write path, reset timing, supplies; device rules: what the target must answer), `HciChk` watches the registers, descriptors and memory
  (software rules `HCI-H*`, controller rules `HCI-X*`, with its own model of the interrupt aggregation logic compared with the controller to the picosecond).
* `rpmb`, `sha`: Normal RPMB (frames of 512 bytes, HMAC SHA-256 over bytes 228 - 511, write counter, key once, address / counter / authentication
  failures) with SHA-256 / HMAC checked against Python `hashlib` vectors; the rules `UFS-R1` - `UFS-R8` check the response messages on the link.
* `rev`, `desc::Rev`: UFS 3.1 and 4.0 differences that change behaviour (EHS, EXT_IID, bEXTIIDEn, wSpecVersion, interconnect versions, bRefClkFreq default).

## Defects and gates

`DrvFault` (35), `DevFault` (67) and `HciFault` (15) break exactly one rule each (the exhaustive `match` in `tests/rules.rs` means a defect without a
rule cannot exist and `every_rule_has_a_negative` means a rule without a defect cannot exist). `tools/ufs/faults.tsv` is generated from the same
mapping and read by `run_all.sh`.

| Gate | What it proves |
|------|----------------|
| `cargo test -p ufs --test rules` | a correct session raises nothing for 20 seeds; every defect raises exactly its rule for 20 seeds |
| `--test boundaries` | every limit: value on the limit passes, one ps / unit beyond is reported (tRSTW / tRSTH / tRSTF, supply ramps, NOP / reject / init times, HCE time, IATOVAL x 40 us), revision tests |
| `--test catalogue` | `docs/ref/ufs/rules.md` equals the rule enum |
| `tools/ufs/run_all.sh` | E2E under Carcilator: Rust device and SV reference device, 20 seeds each, every defect run as `FAIL:<its rule>` and nothing else |
| `tools/ufs/mutate.sh` | mutation of the checkers: every limit +/- 1 and every rule switched off; zero unexplained survivors |

## Limits (defined here)

* Multi-circular queue mode (UFSHCI 4.0 added it) is not modelled: legacy single doorbell mode only; the 2DW PRDT format, crypto, auto-hibernate,
  out of order data transfer hints, Extended UFS Features (EXT_IID use by a device with bEXTIIDEn = 1), HPB, WriteBooster, FBO, UME and Zoned
  extensions (JESD220-1A / -4 / -5 and the zoned text) are not modelled.
* The UFSHCI 3.0 / 4.0 / 4.1 texts are not on disk (only 2.1 and 5.0): revision tags of HCI rules rest on JESD223G Annex A and a search of the 2.1 text.
* The SV reference device is the "min" subset (`+UFS_MIN`): NOP, query (descriptors DEVICE / UNIT, six flags, seven attributes), TEST UNIT READY,
  INQUIRY, READ CAPACITY (10), READ / WRITE (10) on two logical units with unit attention; one request at a time. Resets, task management, power
  modes, batches and the other SCSI commands are exercised against the Rust device only. Picosecond-exact limits are tested in-process
  (`tests/boundaries.rs`): the Carcilator runs use a 10 ns clock and 1 ms supply ramps (`+UFS_FASTPOWER`), except the three supply ramp defect runs.
* The 4.0 text numbers its reference clock tables 6.4 / 6.5 / 6.8 inconsistently; the table of the body is cited.
* RPMB: Normal RPMB of region 0 only (key programming, write counter read, authenticated data write / read, result read, with the result codes
  Table 12.11 names). Advanced RPMB (EHS), Secure Write Protect Configuration Block, RPMB Purge and regions 1 - 3 are not modelled. The region size
  (16 blocks of 256 bytes) is "defined here". The text of 12.4.4.3 names SECURITY PROTOCOL IN / OUT the other way round than 12.4.7 and Figures 12.3 / 12.4;
  the latter (OUT carries requests, IN delivers responses) is modelled.

## Running

```
tools/ufs/test.sh                                  # cargo test + clippy -D warnings for ufs and ufs-carc
tools/ufs/run_all.sh                               # builds model + ref configurations, runs the E2E table (SEEDS=20)
tools/ufs/mutate.sh out.tsv "1 2 3 4 5 6"          # CARGO_TARGET_DIR=/mnt/bulk/carc-target/ufs-mut
```

## Results (tree of commit 406db022, mutation results of 9a42cd4c)

* `cargo test --release -p ufs`: 34 tests (8 unit, 1 basic, 19 boundaries, 2 catalogue, 4 rules); `cargo clippy --release -p ufs --all-targets -D warnings` and the same for `ufs-carc`: clean.
* `tools/ufs/run_all.sh`: 193 runs match their expectation, 0 do not: Rust device 139 (20 seeds + a full power-up run + a UFS 3.1 run + 117 defects, each
  `FAIL:<its rule>` and nothing else), SV reference 54 (20 seeds + 21 host software defects + 13 controller defects).
* `tools/ufs/mutate.sh`: 140 mutants (15 limits +1 / -1, 110 rules off), 140 killed, 0 survived, 0 unexplained.
* Defects found by the checkers in the models while building them (fixed): `Sys` looped forever when fDeviceInit never cleared (a stale event time);
  `HciChk` missed completions that happen before its first snapshot (doorbell write and UIC command not recorded) and counted a software cleared
  slot twice; PRDT byte counts of 255 / 18 bytes violated the Dword granularity (the driver now rounds up); the SV reference device accepted a
  DATA OUT whose offset / count differ from its READY TO TRANSFER UPIU (10.7.13 rule 1; found by the `DataOutCount` run, fixed: CHECK CONDITION,
  ABORTED COMMAND, Flags.D); the device and the checker accepted every power condition 4h as invalid (Table 7.5 accepts UFS-DeepSleep) and treated
  every IDN outside the modelled ones as undefined (Table 14.26 / 14.28 list reserved IDNs; the others fail with General failure in the model and are
  not constrained by the checker); REPORT LUNS ignored SELECT REPORT; fPhyResourceRemoval was volatile.
* `ufs-carc` is outside the workspace (like `nvme-carc`): its `Cargo.toml` is generated from `Cargo.toml.in` with the Carcilator runtime path.
