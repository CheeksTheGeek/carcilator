# v9-svast2 progress

- [x] 1. Whole-design soundness check (`carc-analyze/src/svastatic.rs`): rank/unstable analysis over the global view; instances whose static assertion is refused get a definition lowered with the Preponed shadows (`elaborate` -> `sva_whole_design_check`). Reducers in `crates/carc-codegen-native/tests/svastatic.rs` (cross-module blocking write, comb through a port, force, clock+data in one initial, divided clock, ICG kept static). Unsafe switch: `CARC_SVA_UNSAFE_NO_CHECK=1`; debug: `CARC_SVA_DEBUG=1`.
- [ ] 2. `disable iff`
- [ ] 3. pass actions / cover
- [ ] 4. sampled functions with own clock, iff-guarded clocks
