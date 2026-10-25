// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use xtask::refv::{STAGES, stage_source};

#[test]
fn stage_source_maps_files_to_passes() {
    assert_eq!(
        stage_source("Vtop_023_widthcommit.tree"),
        Some("V3WidthCommit.cpp:646 (V3WidthCommit::widthCommit)")
    );
    assert_eq!(
        stage_source("Vtop_022_width.tree"),
        Some("V3Width.cpp:11399 (V3Width::width)")
    );
    assert!(stage_source("Vtop_990_final.tree").is_some());
    assert!(stage_source("Vtop__Syms.h").is_none());
}

#[test]
fn stage_names_are_unique() {
    for (i, (a, _)) in STAGES.iter().enumerate() {
        assert!(
            STAGES[i + 1..].iter().all(|(b, _)| a != b),
            "{a} duplicated"
        );
    }
}
