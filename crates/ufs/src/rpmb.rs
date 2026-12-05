// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Replay Protected Memory Block (JESD220 clause 12): placeholder state, filled in by the RPMB step.

#[derive(Clone, Debug, Default)]
pub struct Rpmb {
    pub key: Option<[u8; 32]>,
    pub counter: u32,
}

impl Rpmb {
    pub fn new() -> Rpmb {
        Rpmb::default()
    }
}
