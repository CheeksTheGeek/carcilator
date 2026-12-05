# xspi lane STATE (resume note)

Spec extracts: /mnt/ssd/carc-models-specs/{flash,modules}/{JESD251D,JESD251-1-01,JESD216H}.txt (cleaned copies for reading in /mnt/bulk/carc-scratch-models/flash-xspi/spec/*.clean, regenerate by dropping the "Downloaded by" and single-letter watermark lines).

## Done (all committed in the worktree branch)
* docs/ref/xspi/{timing,commands,sfdp}.toml -> tools/xspi/gen_tables.py -> crates/xspi/src/generated.rs; README.md (scope, defined-here list, gaps, clause map, isolation arguments), history.toml, rules.md (generated, 44 rules).
* crates/xspi: proto, sfdp, device (1S / 8D P1 / 4S-4D-4D / P2), controller, checker, bench, script; tests (rules, protocol, sfdp, model, scripts, slice, catalogue).
* crates/xspi-carc + tools/xspi/{gen_shell,build,run_all,sweep,test,mutate}.sh + gen_sfdp.py; rtl/xspi_ref/{tb_xspi,xspi_ctrl_ref,xspi_target_ref}.sv.
* OSS: tools/oss/xspi_flash.sh + tools/oss/rtl/tb_spixpress.sv + docs/ref/oss-xspi-flash.md (ZipCPU qspiflash spixpress, PASS; finding XSPI-S4; checker bug K4 fixed).

## Left (if this file is the only thing read)
1. `tools/xspi/run_all.sh` on the final tree with a fresh OUT_ROOT (4 parallel groups by config name, see the commands in the lane report), then `tools/xspi/sweep.sh 1 20` with the SAME OUT_ROOT.
2. Mutation: `tools/xspi/mutate.sh source <out.tsv> 8` (needs MUT_CORES, CARGO_TARGET_DIR) and `tools/xspi/mutate.sh limits <out.tsv>`; write docs/ref/xspi/mutation-report.md (survivors must be killed by a new cited test or explained).
3. `tools/xspi/test.sh` (cargo test + clippy -D warnings for both crates) and quote the counts.
