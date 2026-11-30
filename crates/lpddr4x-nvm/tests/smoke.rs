// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
mod common;
use common::*;
use lpddr4x_nvm::*;

#[test]
fn power_up_and_mrr() {
    let cfg = cfg_for(ReadProto::Modified, BlSupport::Bl16, 1024, 1600, 1250);
    let mut b = Bench::new(cfg);
    b.power_up();
    b.assert_clean();
    b.mrw(2, rl_code_for(1250));
    b.idle(100_000);
    b.mrr(8);
    b.des(60);
    let beats = b.beats();
    assert_eq!(beats.len(), 16);
    assert_eq!(beats[0].0 as u8, cfg.mr8());
    b.assert_clean();
}
