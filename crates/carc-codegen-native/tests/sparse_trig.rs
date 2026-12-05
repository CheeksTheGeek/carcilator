// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Sparse clocked passes (lane v8-nvdla3): the sample visits the trigger sources a writer marked
//! changed and the copy, run and commit passes visit the groups that fired (a bitset), in the
//! order of the dense round. `CARC_SPARSE_MIN=1` brings a small design to the shape and
//! `CARC_TG_CHECK=1` makes the sample panic when an unmarked source disagrees with its recorded
//! value. Red first: with `CARC_NO_SPARSE_TRIG=1` (the old text) `trig_sample_sp` is absent.
mod common;
use common::*;
use std::path::PathBuf;

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn elaborate_file(path: &std::path::Path, four_state: bool) -> carc_ir::Design {
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate_with(
        &sd,
        &mut diag,
        carc_elab::ElabOptions {
            four_state,
            ..Default::default()
        },
    );
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

fn sv(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv")
        .join(name)
}

fn check(file: &str, tag: &str, sparse: bool) -> String {
    check_mode(file, tag, sparse, false)
}

fn check_mode(file: &str, tag: &str, sparse: bool, four_state: bool) -> String {
    let _env = env_lock();
    unsafe {
        std::env::set_var("CARC_SPARSE_MIN", "1");
        std::env::set_var("CARC_TG_CHECK", "1");
        if sparse {
            std::env::remove_var("CARC_NO_SPARSE_TRIG");
        } else {
            std::env::set_var("CARC_NO_SPARSE_TRIG", "1");
        }
    }
    let d = elaborate_file(&sv(file), four_state);
    let want = interp(&d);
    let got = run_generated(&d, tag);
    let src = last_source();
    unsafe {
        std::env::remove_var("CARC_SPARSE_MIN");
        std::env::remove_var("CARC_TG_CHECK");
        std::env::remove_var("CARC_NO_SPARSE_TRIG");
    }
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        got.1.contains("sum=") || got.1.contains("end "),
        "{}",
        got.1
    );
    src
}

#[test]
fn derived_clocks_run_the_sparse_round() {
    let src = check("trig_marks.sv", "sp_marks", true);
    assert!(
        src.contains("fn trig_sample_sp(") && src.contains("fn sp_run("),
        "the round is still dense"
    );
}

#[test]
fn mixed_straight_and_dispatching_groups_keep_their_order() {
    let src = check("sparse_mix.sv", "sp_mix", true);
    assert!(src.contains("fn sp_commit("), "the round is still dense");
    // the run-time dense fallback is its own function body (a closure), so its locals do not enlarge `static_eval`'s frame
    // (an opt-level-0 crate reuses no stack slot: NVDLA's dense round made a 19 MB frame probed on every call)
    assert!(
        src.contains("let brk = (|| -> bool {") && src.contains("{ return true; }"),
        "the dense fallback round is inline in static_eval"
    );
}

/// Bits of a 288-bit vector and of a 16-bit one are trigger sources: the writers of the vector set its
/// mark (`CARC_TG_CHECK=1` panics when an unmarked source disagrees with its sample), and no
/// trigger is left without a mark.
#[test]
fn bits_of_wide_vectors_are_marked() {
    let src = check("sparse_wide.sv", "sp_wide", true);
    assert!(
        src.contains("fn trig_sample_sp("),
        "the round is still dense"
    );
    assert!(
        src.contains("w_get(&s.v"),
        "no trigger samples a bit of a wide variable"
    );
    assert!(
        !src.contains("fn tsp_r0("),
        "a trigger has no mark and is sampled every round"
    );
}

/// The same triggers in a four-state design (NVDLA's per-bit gated clocks of 256-bit vectors): a bit of a wide two-plane
/// variable reads both halves of the packed value (`w_get(&s.vN[..K], ..) | (w_get(&s.vN[K..], ..) << 1)`), still a function of
/// the one variable, so it has a mark too. Unmarked, NVDLA sampled ~17 000 of them every round (27 % of gnet).
#[test]
fn bits_of_wide_four_state_vectors_are_marked() {
    let src = check_mode("sparse_wide4.sv", "sp_wide4", true, true);
    assert!(
        src.contains("fn trig_sample_sp("),
        "the round is still dense"
    );
    assert!(
        !src.contains("fn tsp_r0("),
        "a trigger has no mark and is sampled every round"
    );
}

#[test]
fn the_switch_restores_the_dense_round() {
    let src = check("sparse_mix.sv", "sp_off", false);
    assert!(
        !src.contains("trig_sample_sp"),
        "CARC_NO_SPARSE_TRIG=1 still generates the sparse round"
    );
}
