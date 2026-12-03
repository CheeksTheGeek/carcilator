// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
mod common;
use common::*;
use nvme::driver::DrvFault;
use nvme::model::ModelFault;

#[test]
fn a_correct_session_raises_nothing() {
    let r = run(DrvFault::None, ModelFault::None, 1);
    eprintln!("{}", dump(&r));
    assert!(r.res.is_ok(), "{:?}", r.res);
    assert_eq!(r.rules, vec![]);
}
