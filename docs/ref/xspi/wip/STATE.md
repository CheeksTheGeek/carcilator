# xspi lane STATE (resume note)

Spec extracts: /mnt/ssd/carc-models-specs/{flash,modules}/{JESD251D,JESD251-1-01,JESD216H}.txt (cleaned copies for reading in /mnt/bulk/carc-scratch-models/flash-xspi/spec/*.clean, regenerate by dropping the "Downloaded by" and single-letter watermark lines).

## Done (all committed in the worktree branch)
* docs/ref/xspi/{timing,commands,sfdp}.toml -> tools/xspi/gen_tables.py -> crates/xspi/src/generated.rs; README.md (scope, defined-here list, gaps, clause map, isolation arguments), history.toml, rules.md (generated, 44 rules).
* crates/xspi: proto, sfdp, device (1S / 8D P1 / 4S-4D-4D / P2), controller, checker, bench, script; tests (rules, protocol, sfdp, model, scripts, slice, catalogue).
* crates/xspi-carc + tools/xspi/{gen_shell,build,run_all,sweep,test,mutate}.sh + gen_sfdp.py; rtl/xspi_ref/{tb_xspi,xspi_ctrl_ref,xspi_target_ref}.sv.
* OSS: tools/oss/xspi_flash.sh + tools/oss/rtl/tb_spixpress.sv + docs/ref/oss-xspi-flash.md (ZipCPU qspiflash spixpress, PASS; finding XSPI-S4; checker bug K4 fixed).

## 2026-12-07 (lane flash3)
* One defect, one rule: `:<also>` syntax is gone from tools/xspi/run_all.sh (commit 766c00c9, verified): the `ckl_csh` / SV `+FAULT=4` faults moved ONE CS# edge that broke
  both tCKLCSH (S3) and tDSLCSH (S5) in a READ (one physical edge, two table limits, both correct reports), so the FAULT changed (gap shortened only in
  transactions without a data-in phase, `CtlCfg::ck_csh_no_ds`), not the checker. run_all.sh: 34/34 ok, p1_g0.18 and svc_g0.34 report S3 alone.
* Profile 2.0 write-with-latency configs `p2wl`, `p2wl_dbl` are in the E2E set (db7484a3); README section added.
* The xspi checker is unchanged since the last mutation report (caf323f0), so mutation was not rerun. Nothing open.

## Status: COMPLETE
Final tree: cargo test 56 pass, clippy clean (both crates), run_all 32/32 ok, 20-seed sweep 180/180 ok, mutation 154/160 killed + 6 equivalent, limits 32/34 killed + 2 equivalent (docs/ref/xspi/mutation-report.md).
