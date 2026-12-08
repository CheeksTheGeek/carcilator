<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# LPDDR5 memory controller core (lane lpddr5mc): state and resume note

Crate `crates/lpddr5-mc` (controller on `crates/dfi-phy`'s `Lpddr5Phy`, DFI 6.0.1 ratios 1:1/1:2, 1:1/1:4, 1:2/1:4, x16, one rank), structural twin of `crates/ddr5-mc`. LPDDR5 backend of the Agilex shell: `crates/agilex-emif` (`back::Lpddr5Back`).
Spec: JESD209-5C (device crate `crates/lpddr5` holds every table; the controller reads only those tables).

## Done

* `src/params.rs`: every limit is a `lpddr5::Timings::nck` row; mode registers are derived by the device crate's `codes_for_rate`, decoded by its `latency()` (WL, RL, nWR); MR1/2/3/18 + MR28 (ZQ command mode) are what the controller writes.
* `src/ctrl.rs` `Lpddr5Mc::step(&DfiOut) -> DfiIn` (one DFI clock = Rc CK cycles): per-bank FIFO request queues (BL16 in BG / 16B, BL32 in 8B); earliest-legal-cycle functions `e_act/e_pre/e_col/e_refab/e_refpb` over a SHADOW of the bank, refresh and WCK2CK state;
  ACT = ACT-1 + ACT-2 in consecutive cycles, CAS(WS_WR / WS_RD) one cycle before a RD / WR unless the sync window of the previous burst (`cycle + RL|WL + BL/n_max + RD(tWCKPST/tCK)`, same predicate as the device) is alive; WCK free running (`dfi_wck_en`, FULL_TOGGLE) after init,
  off during init / PHY update acknowledge; refresh manager REFab (soft at 8 units owed, PREab + REF when urgent) or REFpb round robin over the bank pairs n / n+8 (optional `pb_batch`), debt in tREFI/8 units like the device; init over the DFI
  (5 MRW, MPC ZQ start, tZQCAL4, MPC ZQ latch, tZQLAT); write path (`dfi_wrdata_en` at `tphy_wrlat`), read path (`dfi_rddata_en` at `trddata_en`, rolling-word-pointer collection); PHY initiated update (ack after every scheduled command / enable and the WCK window drained).
* `src/fault.rs`: `Fault::Short(Lim)` (23 limits), `NoCas`, `DupCas`, `CasGap`, `LateAct2`, `MrwGap`, `RefSkip`, `RefBurst`, `RefOpen`, `RdClosed`; `Fault::rule()` names the one device rule each must hit.
* dfi-phy LPDDR5 changes (all in `models/crates/dfi-phy`): `Lpddr5Phy::with_cfg(rc, rd, tck_ps, grade, org)` (grades 5500 / 6400, any Tables 12/13 org; `new` unchanged), the 8B architecture (BL32 = 16 data clocks, `dfirw_length` 16, lead = Rd + bw + 1), an assert when WL x CKR is shorter than the
  PHY's gather lead (2:4 at 2500 ps), `tphyupd_resp` = (max(WL,RL)+24)/Rc + 8 DFI clocks ("defined here", as for DDR5), and `Handshakes` accepts a second PHY update request (state returns to idle once the ack drops; was one update per PHY instance).
* Tests (`cargo test --release -p lpddr5-mc`, 10 tests): `tests/traffic.rs` (init at 9 configs incl. MR read-back vs PHY WL/RL; 20 seeds x 2500 ops REFab and REFpb at 9 configurations; one-bank streams; PHY updates under load, 35-136 per config; parameter list) and `tests/faults.rs`.
  9 configurations = (Rc:Rd, tCK ps, grade, org): 1:4 1250 6400 BG; 1:2 1250 6400 B16; 2:4 1250 6400 B16; 1:4 1455 5500 BG; 1:2 1455 5500 B16; 1:4 1250 6400 B8; 1:2 1250 6400 B8; 1:2 2500 6400 B16; 1:4 2500 5500 B16.
  Results: clean = 0 device + 0 DFI violations, 26350 reads data-checked per config sweep (20 seeds), refreshes 58-1263 per sweep; 175 `Short` runs + 81 protocol-fault runs each reported by exactly its own rule, DFI clean; control runs clean.
* Not separable by construction (the tests pin this down): tCCD (= BL/n bus time: one short overlaps two bursts, device `X_data` + DFI data rules fire too: `tccd_short_overlaps_two_bursts`); tRRD when it is 2 nCK (= the two cycles of one ACT; 1:2 2500, 1:4 2500);
  tFAW when tFAW < 4 x tRRD (5500 grade) and, when equal, it binds only through a per-bank refresh entry in the window (hit in the 6400 BG / B16 / B8 runs, not in the 2500 ps ones); tRBTP when the row resolves to 0 nCK (1:4 2500 5500); tRPab needs `max_postpone = 0` (PREab + REFab under load); tpbR2pbR needs `pb_batch = 4`.
  A faulty read / write the device refuses leaves unexplained DQ bursts (`X_data` for a write), so `NoCas` and `RdClosed` use reads.
* Agilex backend: `agilex-emif/src/back.rs` `Lpddr5Back` (BG / 16B only; 32-byte beat = one BL16 burst, RMW for partial strobes, in-order read release), `bench::run_lpddr5(_h)`, `tests/lpddr5.rs` (3 tests): clean traffic 2 families x 3 seeds (device clean, port monitor clean, > 150 beats checked), the 26 shell faults and 16 master faults of the DDR4 / DDR5 runs
  still caught by exactly their own rule over the LPDDR5 controller with the LPDDR5 device checker clean. Existing agilex-emif tests unchanged and pass.
* No model bug in `crates/lpddr5` was found; the checker flagged every one of my early shadow-state mistakes (closed-bank / skipped-CAS reads must still occupy the data bus: spacing is kept in the controller's shadow).

* Carcilator E2E (lane lpddr5e2e, commit 650bfa71f): `crates/lpddr5-mc-carc` (`Lpddr5McCore`, `AgxLpddr5Core`), `rtl/lpddr5_mc/{lpddr5_mc_core,tb_lpddr5_mc}.sv` (independent xorshift generator + associative-array scoreboard), `tools/lpddr5mc/{build.sh,run_all.sh}`; `dfi-phy-carc` / `dfi_phy.sv` gained `TCK_PS` / `ORG` (LPDDR5 grade / bank architecture) and `dfi_params lpddr5 <rc> <rd> <tck> <grade> <bg|b16|b8>`.
  Result (docs/ref/lpddr5mc/e2e-results.txt, `tools/lpddr5mc/run_all.sh <scratch>`, ~5 min): 9 configurations x (REFab clean + REFpb clean + 20-seed sweep) = 18 clean + 180 sweep runs, all `LPDDR5MC-E2E: PASS`, 0 DFI / 0 device violations, bench writes/reads = DFI checker's;
  72 fault runs (21 `Short` limits on BG 1:4 and 21 on 16B 1:2, 9 protocol knobs on BG, 16B and 8B, tCCD cascade on the three) each reported by exactly its own device rule (tCCD: `tCCD` + the `X_data` it causes), DFI checker clean, 12 no-fault controls silent. No model bug found. Refresh policy (`+REFPB=1 +PBBATCH=4 +MAXPOST=0`) is a plusarg, so one build per configuration serves all knobs.
  Not run at E2E (skip analysis of the unit tests applies): knobs in the 2500 ps / 5500 configurations (tFAW / tRRD / tRBTP implied there), second-ratio fault runs beyond the three listed.

## Remaining (resume here)

1. DFI gaps in `Lpddr5Phy`: no MRR data return, no BL32 in BG / 16B (WR32 / RD32), no MWR, no CA / write-DBI side channels, one rank, no WCK always-on / WCKSUS, no DVFSC / FSP switching, no power-down / self-refresh through the DFI low-power interface (the PHY acknowledges the handshake but the memory is not put in a low-power state).
2. Controller not implemented: BL32 in BG / 16B, MWR / partial writes, auto-precharge (RDA / WRA), RFM / RAA (device default is RFM not required), DRFMpb, per-bank refresh with debt pull-in, self refresh / power down / deep sleep, MRR reads of MR27 / MR4, temperature-based refresh multiplier, WCK on demand (WCK is free running), x8 byte mode, LPDDR5X (grades 7500 / 8533, `Kind::L5X`: the PHY is L5 only), ECC (link / inline).
3. Mutation testing of `ctrl.rs` (tools/mutate/mutate.py), an SV reference controller (rtl/lpddr5mc_ref*), a rule-ID table per scheduler constraint with clause citations, version history, `docs/design/lpddr5-mc.md`.
4. 8B architecture behind the Agilex front end (a burst is 64 bytes = two beats).

Commands (from `models/`): `export CARGO_TARGET_DIR=/mnt/bulk/carc-target/lpddr5mc TMPDIR=/mnt/bulk/carc-scratch-models/lpddr5mc/tmp; taskset -c 1-15,17-31 prlimit --as=$((16*1024*1024*1024)) -- timeout 1500 cargo test --release -p lpddr5-mc -p dfi-phy -p agilex-emif`;
`cargo clippy --release -p lpddr5-mc -p dfi-phy -p agilex-emif --all-targets -- -D warnings`.
