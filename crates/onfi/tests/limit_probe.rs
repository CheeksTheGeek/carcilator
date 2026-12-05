// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Used by tools/onfi/mutate.sh: with `ONFI_PROBE=<name>:<min|max>` set, fails when no table gives that limit that side.

#[test]
fn probe() {
    if let Ok(p) = std::env::var("ONFI_PROBE") {
        let (n, side) = p.rsplit_once(':').unwrap();
        assert!(onfi::spec::limit_exists(n, side == "max"), "{p}: no such limit");
    }
}
