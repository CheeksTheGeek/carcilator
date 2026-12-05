
- [step 1+2a] docs/ref/xspi/{timing,commands,sfdp}.toml, tools/xspi/gen_tables.py -> crates/xspi/src/generated.rs; crates/xspi (proto, sfdp, device, controller, checker, bench, rules[44 rules]); tests/slice.rs passes (1S SFDP read, 1S->8D switch, 8D SFDP/program/read-fast, zero violations).
- NEXT: xspi-carc foreign modules + SV ref + tb + run_all (vertical slice), then per-rule tests, isolation, mutation, sweep, OSS, docs.
