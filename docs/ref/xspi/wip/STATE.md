# xspi lane STATE (resume note)

Spec extracts: /mnt/ssd/carc-models-specs/{flash,modules}/{JESD251D,JESD251-1-01,JESD216H}.txt (cleaned copies for reading in /mnt/bulk/carc-scratch-models/flash-xspi/spec/*.clean, regenerate by dropping the "Downloaded by" and single-letter watermark lines).

## Done (all committed in the worktree branch)
* docs/ref/xspi/{timing,commands,sfdp}.toml -> tools/xspi/gen_tables.py -> crates/xspi/src/generated.rs; README.md (scope, defined-here list, gaps, clause map, isolation arguments), history.toml, rules.md (generated, 44 rules).
* crates/xspi: proto, sfdp, device (1S / 8D P1 / 4S-4D-4D / P2), controller, checker, bench, script; tests (rules, protocol, sfdp, model, scripts, slice, catalogue).
* crates/xspi-carc + tools/xspi/{gen_shell,build,run_all,sweep,test,mutate}.sh + gen_sfdp.py; rtl/xspi_ref/{tb_xspi,xspi_ctrl_ref,xspi_target_ref}.sv.
* OSS: tools/oss/xspi_flash.sh + tools/oss/rtl/tb_spixpress.sv + docs/ref/oss-xspi-flash.md (ZipCPU qspiflash spixpress, PASS; finding XSPI-S4; checker bug K4 fixed).

## Status: COMPLETE
Final tree: cargo test 56 pass, clippy clean (both crates), run_all 32/32 ok, 20-seed sweep 180/180 ok, mutation 154/160 killed + 6 equivalent, limits 32/34 killed + 2 equivalent (docs/ref/xspi/mutation-report.md).
