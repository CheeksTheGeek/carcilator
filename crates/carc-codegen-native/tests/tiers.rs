// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v10-tiers: the exact two-tier four-state model (`CARC_TIERS=1`, `docs/design/fourstate-tiers.md`). Native equals the
//! interpreter for X entering a cold variable through each route of section 4, the design leaves tier S when it does and
//! comes back (re-entry, checked by `CARC_XB_CHECK`), under every region (`allcold`, a hand-picked hot set, random).
mod common;
use common::*;
use std::path::PathBuf;

thread_local! {
    /// This test thread runs the default model (no hot twins).
    static HOT_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OUTLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Lane v10-arms2: every clocked arm is an out-of-line `cra` function (`CARC_CRUN_OUTLINE_BYTES=1`) and the cold twins are inlined
    /// into the `crun` arm (`CARC_TIER_ARMINL=<bytes>`).
    static ARMINL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Lane v10-arm2s: every clocked arm is an out-of-line `cra<w>_<b>` function (no inlining of the twins) and `CARC_TIER_ARM2S` is 1 / 0.
    static OUTLINE_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ARM2S_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// This test thread runs the bit-range guards (`CARC_FINE=1`).
    static FINE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// `CARC_TIER_CLUSTER=<cap>` (lane v10-eh2t) and `CARC_TIER_FLOW=<mode>`: merged cold clusters / the hot closure.
    static CLUSTER: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static FLOW: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
    /// `CARC_CLUSTER=<steps>` (lane v10-div): the steps per cluster of the generator (0 = its default).
    static STEPS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// `CARC_TIER_EVERY=<n>` (lane v10-div): attempts at every n-th static evaluation (1 = from the first one, before the start-up settled).
    static EVERY: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// `CARC_NO_TIER_LOCAL_CLEAN=1` (lane v10-div): the old text, for the test that proves the reducer sees the defect.
    static NO_LOCAL_CLEAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `CARC_TIER_ENTRY_MAX=0` (lane v10-eh1t): the old entry rule, every cold bit clear.
    static ENTRY0: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Lane v10-mixform: `CARC_TIER_HOT=mix` with `CARC_TIER_MIX_DUAL=<this>` (which clusters keep the dual path); empty = the twin form.
    static MIX: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn interp_x(d: &carc_ir::Design) -> (i32, String) {
    use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
    use carcilator_rt::context::Context;
    let opts = RtOptions {
        x_initial: if d.x_initial {
            XInitial::X
        } else {
            XInitial::Zero
        },
        wake_verilator_order: true,
        max_activations: 200_000,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let code = match i.run() {
        ExitStatus::Finish | ExitStatus::Quiescent => 0,
        _ => 1,
    };
    (code, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}

fn elaborate(path: &std::path::Path, x0: bool) -> carc_ir::Design {
    // the fixtures of this file are built on combinational `always @*` clusters: they keep the Verilator time-0 run
    // (`--legacy-star-init`); `lrm_default_star_blocks_match_the_interpreter` runs the LRM default
    elaborate_star(path, x0, true)
}

fn elaborate_star(path: &std::path::Path, x0: bool, legacy_star_init: bool) -> carc_ir::Design {
    let args = vec!["--binary".to_string(), path.display().to_string()];
    let opts = carc_options::options::Options::parse(&args).expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let eo = carc_elab::ElabOptions {
        four_state: true,
        legacy_star_init,
        ..carc_elab::ElabOptions::default()
    };
    let mut d = carc_elab::elaborate_with(&sd, &mut diag, eo);
    d.x_initial = !x0;
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

/// The counters `carc-tier: G->S a S->G deopt b forced c` of the last run.
fn counts() -> (u64, u64, u64) {
    let e = last_stderr();
    let Some(l) = e
        .lines()
        .find(|l| l.starts_with("carc-tier:") && l.contains("G->S"))
    else {
        return (0, 0, 0);
    };
    let n: Vec<u64> = l
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|x| x.parse().ok())
        .take(3)
        .collect();
    (n[0], n[1], n[2])
}

/// `(taint events, demoted dispatches)` of the last run (`carc-tier: taint events N; demoted cluster/arm dispatches M`).
fn taint_events() -> u64 {
    let e = last_stderr();
    e.lines()
        .find_map(|l| {
            l.split("carc-tier: taint events ")
                .nth(1)
                .and_then(|r| r.split(';').next())
                .and_then(|n| n.trim().parse().ok())
        })
        .unwrap_or(0)
}

/// Run `name` with tiers under `region` and `fuzz` (0 = none), initial values X or 0; native equals the interpreter. Returns the counters.
fn run_tier(name: &str, region: &str, fuzz: u64, x0: bool) -> (u64, u64, u64) {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_TIERS", "1");
        std::env::set_var("CARC_TIER_STATS", "1");
        let every = EVERY.with(|h| h.get()).max(1);
        std::env::set_var("CARC_TIER_EVERY", every.to_string());
        std::env::set_var("CARC_TIER_REGION", region);
        // the straight-sequence hot-cluster twins (opt-in); `TIER_HOT=off` runs the default model
        if HOT_OFF.with(|h| h.get()) {
            std::env::remove_var("CARC_TIER_HOT");
        } else if !MIX.with(|h| h.get()).is_empty() {
            std::env::set_var("CARC_TIER_HOT", "mix");
            std::env::set_var("CARC_TIER_MIX_DUAL", MIX.with(|h| h.get()));
        } else {
            std::env::set_var("CARC_TIER_HOT", "twin");
        }
        if OUTLINE.with(|h| h.get()) {
            std::env::set_var("CARC_TIER_OUTLINE", "1");
        } else {
            std::env::remove_var("CARC_TIER_OUTLINE");
        }
        if ARMINL.with(|h| h.get()) {
            std::env::set_var("CARC_CRUN_OUTLINE_BYTES", "1");
            std::env::set_var("CARC_TIER_ARMINL", "1000000");
        } else if OUTLINE_ALL.with(|h| h.get()) {
            std::env::set_var("CARC_CRUN_OUTLINE_BYTES", "1");
            std::env::remove_var("CARC_TIER_ARMINL");
        } else {
            std::env::remove_var("CARC_CRUN_OUTLINE_BYTES");
            std::env::remove_var("CARC_TIER_ARMINL");
        }
        if ARM2S_OFF.with(|h| h.get()) {
            std::env::set_var("CARC_TIER_ARM2S", "0");
        } else {
            std::env::remove_var("CARC_TIER_ARM2S");
        }
        if FINE.with(|h| h.get()) != 0 {
            std::env::set_var("CARC_FINE", FINE.with(|h| h.get()).to_string());
        } else {
            std::env::remove_var("CARC_FINE");
        }
        if CLUSTER.with(|h| h.get()) != 0 {
            std::env::set_var("CARC_TIER_CLUSTER", CLUSTER.with(|h| h.get()).to_string());
        } else {
            std::env::remove_var("CARC_TIER_CLUSTER");
        }
        if STEPS.with(|h| h.get()) != 0 {
            std::env::set_var("CARC_CLUSTER", STEPS.with(|h| h.get()).to_string());
        } else {
            std::env::remove_var("CARC_CLUSTER");
        }
        if NO_LOCAL_CLEAN.with(|h| h.get()) {
            std::env::set_var("CARC_NO_TIER_LOCAL_CLEAN", "1");
        } else {
            std::env::remove_var("CARC_NO_TIER_LOCAL_CLEAN");
        }
        if FLOW.with(|h| h.get()).is_empty() {
            std::env::remove_var("CARC_TIER_FLOW");
        } else {
            std::env::set_var("CARC_TIER_FLOW", FLOW.with(|h| h.get()));
        }
        if ENTRY0.with(|h| h.get()) {
            std::env::set_var("CARC_TIER_ENTRY_MAX", "0");
        } else {
            std::env::remove_var("CARC_TIER_ENTRY_MAX");
        }
        if fuzz != 0 {
            std::env::set_var("CARC_TIER_FUZZ", fuzz.to_string());
        } else {
            std::env::remove_var("CARC_TIER_FUZZ");
        }
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate(&path, x0);
    let want = interp_x(&d);
    let got = run_generated(
        &d,
        &format!("{name}_{}_{fuzz}_{x0}", region.replace([':', ','], "_")),
    );
    unsafe {
        for k in [
            "CARC_TIERS",
            "CARC_TIER_STATS",
            "CARC_TIER_EVERY",
            "CARC_TIER_REGION",
            "CARC_TIER_HOT",
            "CARC_TIER_MIX_DUAL",
            "CARC_TIER_FUZZ",
            "CARC_TIER_OUTLINE",
            "CARC_CRUN_OUTLINE_BYTES",
            "CARC_TIER_ARMINL",
            "CARC_TIER_ARM2S",
            "CARC_FINE",
            "CARC_TIER_CLUSTER",
            "CARC_TIER_FLOW",
            "CARC_XB_CHECK",
            "CARC_CLUSTER",
            "CARC_NO_TIER_LOCAL_CLEAN",
            "CARC_TIER_ENTRY_MAX",
        ] {
            std::env::remove_var(k);
        }
    }
    assert_eq!(
        want, got,
        "{name} ({region}, fuzz {fuzz}, x0 {x0}): native differs from the interpreter"
    );
    assert!(
        got.1.contains('x'),
        "{name}: the output holds no X:\n{}",
        got.1
    );
    counts()
}

/// X enters a cold variable and leaves again: tier S is entered, left by a deopt (not by the fuzzer) and entered again
/// (`must_enter`: the design has a static part that tier S can run).
fn route(name: &str, region: &str, must_enter: bool) {
    let (gs, deopt, _) = run_tier(name, region, 0, true);
    let taint = taint_events();
    if !must_enter {
        for seed in [1u64, 2, 3] {
            let _ = run_tier(name, region, seed, true);
            let _ = run_tier(name, region, seed, false);
        }
        return;
    }
    // lane v10-local: X in a cold variable demotes the twins that depend on it, it does not leave tier S
    assert!(
        gs >= 1,
        "{name} ({region}): tier S was never entered ({gs} entries)"
    );
    assert!(
        taint >= 1,
        "{name} ({region}): no cold variable turned unknown while tier S ran"
    );
    assert_eq!(
        deopt, 0,
        "{name} ({region}): a local demotion must not leave tier S"
    );
    // the same with forced switches at random places, several seeds
    for seed in [1u64, 2, 3] {
        let _ = run_tier(name, region, seed, true);
        let _ = run_tier(name, region, seed, false);
    }
}

#[test]
fn a_hot_cluster_stores_x_into_a_cold_variable() {
    route("tiers_hot_store", "hot:h", true);
    route("tiers_hot_store", "allcold", true);
}

#[test]
fn an_nba_commit_makes_a_cold_register_unknown() {
    route("tiers_nba", "allcold", true);
    route("tiers_nba", "rand:4", false);
}

#[test]
fn a_hot_arm_sets_the_shadow_x_bit_of_a_cold_target() {
    // lane v10-nba: the checked `nb_put` (deopt) and the value-only commit / folded shadow initialisation of the cold targets
    route("tiers_nba2", "hot:h", true);
    assert!(
        last_source().contains("fn nbp<"),
        "tiers_nba2: no checked nb_put wrapper"
    );
    route("tiers_nba2", "allcold", true);
    route("tiers_nba2", "rand:4", false);
    route("tiers_nba2", "hot:h,a", true);
}

#[test]
fn a_cold_arm_next_to_a_hot_arm_writing_the_same_wide_variable() {
    // lane v10-carm: the cold half of `w` and the hot half share one shadow; the cold targets' unknown-plane copies are dropped from the shadow initialisation
    for region in ["hot:h", "allcold", "hot:h,x"] {
        route("tiers_carm", region, true);
    }
    route("tiers_carm", "rand:4", false);
}

#[test]
fn the_arm_unit_blocks_as_functions_stay_exact() {
    // lane v10-carm, opt-in `CARC_TIER_OUTLINE=1`: the unit blocks of the cold arm twins are `#[inline]` functions of their own
    OUTLINE.with(|h| h.set(true));
    route("tiers_carm", "hot:h", true);
    route("tiers_carm", "allcold", true);
}

#[test]
fn cold_arm_twins_inlined_into_the_clocked_run_stay_exact() {
    // lane v10-arms2: with every arm outlined (`cra<w>_<b>`), the cold twins are `#[inline(always)]` (budget 1 MB here); a hot arm stays a call
    ARMINL.with(|h| h.set(true));
    route("tiers_carm", "hot:h", true);
    assert!(
        last_source().contains("#[inline(always)]\nfn cra"),
        "tiers_carm: no cold arm twin was inlined"
    );
    route("tiers_carm", "allcold", true);
    route("tiers_arm", "hot:h", true);
    route("tiers_arm", "rand:4", false);
}

#[test]
fn cold_arms_in_the_merged_two_state_form_stay_exact() {
    // lane v10-arm2s: every arm is outlined; a cold arm (every unit has an X-free branch, every variable cold) is built from the generator's
    // merged form (one test of "something changed", marks set once at the end). Enable flops with an async reset, a counter, a hold-only flop, a wide
    // partial NBA next to a hot arm, X coming and going through `h` (deopts in the middle of an edge, forced switches).
    OUTLINE_ALL.with(|h| h.set(true));
    for region in ["hot:h", "allcold", "rand:4", "hot:h,k", "hot:w"] {
        route(
            "tiers_arm2s",
            region,
            region != "rand:4" && region != "hot:w",
        );
        assert!(
            last_source().contains("fn cra0_0_t"),
            "tiers_arm2s ({region}): no outlined cold arm twin"
        );
    }
    route("tiers_arm2s", "allcold", true);
    let merged = last_source();
    assert!(
        merged.contains("let uf0 = ") || merged.contains(" | (s.qv"),
        "tiers_arm2s: no merged mark block in the cold arms"
    );
    // the same under the old per-unit marks (`CARC_TIER_ARM2S=0`): equal output, no merged block
    ARM2S_OFF.with(|h| h.set(true));
    route("tiers_arm2s", "allcold", true);
    assert!(
        !last_source().contains("let uf0 = "),
        "tiers_arm2s: the merged block is there with the switch off"
    );
    // the wide target written in two ranges by a cold and a hot arm
    ARM2S_OFF.with(|h| h.set(false));
    route("tiers_carm", "hot:h", true);
    route("tiers_carm", "allcold", true);
}

#[test]
fn out_of_range_reads_and_division_by_zero() {
    route("tiers_oob_div", "allcold", true);
}

#[test]
fn force_of_x_on_cold_variables() {
    route("tiers_force", "allcold", false);
}

#[test]
fn a_plane_unit_stores_x_in_the_middle_of_a_hot_cluster() {
    // the units after the checked store read the new unknown bit (real bitmap tests), the masked one still sees it
    route("tiers_mid_cluster", "hot:h", true);
    route("tiers_mid_cluster", "allcold", true);
    route("tiers_mid_cluster", "rand:4", false);
}

#[test]
fn a_plane_unit_stores_x_in_the_middle_of_a_hot_clocked_arm() {
    // the arm twin of `tiers_arm.rs`: the same units in a clocked block
    route("tiers_arm", "hot:h", true);
    assert!(
        last_source().contains("_p100"),
        "tiers_arm: no hot arm twin was generated"
    );
    route("tiers_arm", "allcold", true);
    route("tiers_arm", "rand:4", false);
    route("tiers_arm", "hot:h,r", true);
}

#[test]
fn a_cold_variable_going_unknown_demotes_its_readers_and_they_are_promoted_again() {
    // lane v10-local: transitive demotion through a comb chain and two registers, re-promotion when X leaves; forced random demotions
    // (the fuzz seeds of `route`) and `CARC_XB_CHECK` (the counters against the bitmaps at every check) run on top. Tier S is never left.
    let _ = run_tier("tiers_local", "hot:h", 0, true);
    let e = last_stderr();
    let demoted: u64 = e
        .lines()
        .find_map(|l| {
            l.split("demoted cluster/arm dispatches ")
                .nth(1)
                .and_then(|n| n.split(';').next())
                .and_then(|n| n.trim().parse().ok())
        })
        .unwrap_or(0);
    assert!(demoted > 0, "tiers_local: nothing was demoted\n{e}");
    for region in ["hot:h", "allcold"] {
        route("tiers_local", region, true);
    }
    for region in ["rand:4", "rand:9"] {
        route("tiers_local", region, false);
    }
    HOT_OFF.with(|h| h.set(true));
    route("tiers_local", "hot:h", true);
}

#[test]
fn tier_s_is_entered_while_a_cold_variable_stays_unknown() {
    // lane v10-eh1t: the entry no longer needs every cold bit clear; the twins that fold the unknown bit run tier G's text
    for region in ["allcold", "hot:cnt"] {
        let (gs, deopt, _) = run_tier("tiers_entry", region, 0, true);
        assert!(
            gs >= 1,
            "tiers_entry ({region}): tier S was never entered ({gs} entries)"
        );
        assert_eq!(deopt, 0, "tiers_entry ({region}): tier S was left");
        for seed in [1u64, 2, 3] {
            let _ = run_tier("tiers_entry", region, seed, true);
            let _ = run_tier("tiers_entry", region, seed, false);
        }
    }
    HOT_OFF.with(|h| h.set(true));
    let (gs, _, _) = run_tier("tiers_entry", "allcold", 0, true);
    assert!(
        gs >= 1,
        "tiers_entry: tier S was never entered with the default model"
    );
    // negative control: the old rule never enters (the design holds an unknown cold bit for the whole run)
    HOT_OFF.with(|h| h.set(false));
    ENTRY0.with(|h| h.set(true));
    let (gs, _, _) = run_tier("tiers_entry", "allcold", 0, true);
    assert_eq!(
        gs, 0,
        "tiers_entry: with CARC_TIER_ENTRY_MAX=0 tier S must not be entered"
    );
}

#[test]
fn tier_s_is_left_and_entered_again_many_times() {
    route("tiers_reenter", "hot:h", true);
    route("tiers_reenter", "rand:9", false);
}

/// The twin of a cluster that calls its units through wrappers must keep the wrapper of an `always @(m)` term (level memo `lvi`):
/// it counts the changes of `m`, `u<N>_s` / `u<N>_f` alone do not (lane v10-comb; `edges_through_x_and_z` counted 8 for 7).
#[test]
fn level_memo_wrappers_are_not_replaced_by_the_unit_bodies() {
    for (name, region, fuzz) in [
        ("xspec_edges_x", "rand:5", 2u64),
        ("xspec_edges_x", "allhot", 0),
        ("xtickdyn", "rand:5", 2),
        ("xtickdyn", "allhot", 0),
    ] {
        let _ = run_tier(name, region, fuzz, true);
    }
}

/// A level-sensitive `always @(a or b)` term in a hot cluster (v10-c906): the twin calls the memo wrapper, so the memo of the last
/// tier-G run is not stale when tier S has run the body and the same inputs come back in tier G (a wrong CoreMark CRC on XuanTie-C906).
#[test]
fn a_level_memo_term_stays_exact_across_tier_switches() {
    for region in ["hot:h", "allhot", "rand:3", "rand:5", "rand:7"] {
        let _ = run_tier("tiers_memo", region, 0, true);
        for seed in [1u64, 2, 3, 4, 5, 6] {
            let _ = run_tier("tiers_memo", region, seed, true);
        }
    }
}

/// Debug helper: `TIER_DUMP=<out.rs> TIER_SV=<name> cargo test .. dump_tier_source -- --ignored` writes the generated source.
#[test]
#[ignore]
fn dump_tier_source() {
    let _env = env_lock();
    let name = std::env::var("TIER_SV").unwrap_or_else(|_| "tiers_hot_store".into());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate(&path, true);
    let _ = run_generated(&d, &format!("dump_{name}"));
    std::fs::write(
        std::env::var("TIER_DUMP").expect("TIER_DUMP"),
        last_source(),
    )
    .unwrap();
}

/// Lane v10-mixform: the mixed form (twin clusters next to clusters that keep the dual path; the hot bits the dual clusters read stay exact in
/// tier S, every other hot bit is pinned). Exact under every cluster split, region and forced switches.
#[test]
fn the_mixed_form_is_exact_for_every_split_of_the_clusters() {
    for mix in ["odd", "even", "all", "rand:1", "rand:2", "rand:3"] {
        MIX.with(|h| h.set(mix));
        route("tiers_mid_cluster", "hot:h", true);
        route("tiers_mid_cluster", "rand:4", false);
        route("tiers_hot_store", "hot:h", true);
        route("tiers_hot_store", "allcold", true);
        route("tiers_reenter", "hot:h", true);
        route("tiers_arm", "hot:h", true);
        route("tiers_nba2", "hot:h", true);
        route("tiers_carm", "hot:h,x", true);
    }
    FINE.with(|h| h.set(1));
    for mix in ["odd", "even", "rand:1"] {
        MIX.with(|h| h.set(mix));
        route("tiers_fine", "hot:bus", true);
        route("tiers_fine", "hot:bus,w,d", true);
    }
    // a dual cluster reads a hot bit that a twin cluster writes: the bit is exact (the source has the pinned-bit mask without it)
    MIX.with(|h| h.set("odd"));
    route("tiers_mid_cluster", "hot:h", true);
    assert!(
        last_source().contains("static TPIN"),
        "tiers_mid_cluster: no pinned-bit mask in the mixed form"
    );
}

#[test]
fn the_default_model_without_hot_twins_is_exact_too() {
    HOT_OFF.with(|h| h.set(true));
    route("tiers_mid_cluster", "hot:h", true);
    route("tiers_hot_store", "allcold", true);
}

#[test]
fn a_unit_reading_only_known_bits_of_a_hot_bus_runs_its_two_state_body() {
    // lane v10-fine: the guard tests the bits the unit reads (a valid field next to an X data field; a bit in the middle; a
    // variable written in two halves), exact at every cycle under every region, with forced switches
    FINE.with(|h| h.set(1));
    route("tiers_fine", "hot:bus", true);
    let src = last_source();
    assert!(
        src.contains("0xc00u16) != 0") || src.contains("0xc00u32) != 0"),
        "tiers_fine: no range guard on the valid field in the source"
    );
    route("tiers_fine", "hot:bus,w,d", true);
    route("tiers_fine", "allcold", true);
    route("tiers_fine", "rand:4", false);
    route("tiers_fine", "rand:9", false);
    // mode 3: only the read-back of a unit's own store is not a read (no guards)
    FINE.with(|h| h.set(3));
    route("tiers_fine", "hot:bus", true);
    route("tiers_fine", "hot:bus,w,d", true);
}

#[test]
fn merged_cold_clusters_and_the_hot_closure_stay_exact() {
    // lane v10-eh2t (opt-in `CARC_TIER_CLUSTER=<cap>`, `CARC_TIER_FLOW=seqcomb|seq|full`): neighbouring clusters with no step in the
    // region merge into one dirty bit, and cold variables written from hot ones turn hot; every region, forced switches, X and 0
    CLUSTER.with(|h| h.set(6));
    route("tiers_mid_cluster", "hot:h", true);
    route("tiers_hot_store", "allcold", true);
    route("tiers_reenter", "hot:h", true);
    route("tiers_reenter", "rand:9", false);
    CLUSTER.with(|h| h.set(0));
    for mode in ["seqcomb", "seq", "full"] {
        FLOW.with(|h| h.set(mode));
        route("tiers_mid_cluster", "hot:h", true);
        route("tiers_reenter", "hot:h", true);
    }
    FLOW.with(|h| h.set(""));
}

#[test]
fn a_fused_local_does_not_keep_the_unknown_bit_of_the_start_up() {
    // lane v10-div: VeeR-EH2's PIC (`tiers_fuse_local.sv`, whole chain in one cluster: `CARC_CLUSTER=32`). `din`/`en` of the registers
    // are fused locals: the fast branch never stores their planes, so the unknown bit set by the slow sequence while the sources were X
    // stayed in the bitmap for ever and tier S was never entered (EH2 `G->S 0` over 86 k evaluations). The wide arrays hold undriven
    // slices (X for good), so they are the region.
    STEPS.with(|h| h.set(32));
    // lane v10-eh1t: with the old entry rule (every cold bit clear), or a stale bit would no longer keep tier S out
    ENTRY0.with(|h| h.set(true));
    // X initial values (`x0 = false`): the sources are X until the reset; the first attempt comes after it
    EVERY.with(|h| h.set(16));
    let (gs, _, _) = run_tier("tiers_fuse_local", "hot:lw,lid,xx", 0, false);
    assert!(
        gs >= 1,
        "tiers_fuse_local: tier S was never entered, a fused local keeps a stale unknown bit"
    );
    for seed in [1u64, 2, 3] {
        let _ = run_tier("tiers_fuse_local", "hot:lw,lid,xx", seed, true);
        let _ = run_tier("tiers_fuse_local", "hot:lw,lid,xx", seed, false);
    }
    let _ = run_tier("tiers_fuse_local", "allcold", 0, false);
    let _ = run_tier("tiers_fuse_local", "rand:4", 0, false);
}

#[test]
fn without_the_local_clean_the_fused_local_reducer_fails() {
    // the same reducer with the old text (`CARC_NO_TIER_LOCAL_CLEAN=1`): the stale bit keeps tier S from being entered
    STEPS.with(|h| h.set(32));
    EVERY.with(|h| h.set(16));
    ENTRY0.with(|h| h.set(true));
    NO_LOCAL_CLEAN.with(|h| h.set(true));
    let (gs, _, _) = run_tier("tiers_fuse_local", "hot:lw,lid,xx", 0, false);
    assert_eq!(
        gs, 0,
        "the reducer cannot see the defect: tier S was entered {gs} time(s)"
    );
}

/// LRM 9.2.2.2.2 default: the `always @*` chain of `xspec_xchg` is a set of change-event units, not a combinational cluster;
/// native (tiers on, every region) equals the interpreter. Red first: a Level unit inside a straight twin kept a stale unknown plane.
#[test]
fn lrm_default_star_blocks_match_the_interpreter() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_xchg.sv");
    for region in ["hot:w1,w2,w3,w4,w5,w6,w7,w8", "allcold", "rand:4"] {
        let _env = env_lock();
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_TIERS", "1");
            std::env::set_var("CARC_TIER_EVERY", "1");
            std::env::set_var("CARC_TIER_REGION", region);
            std::env::set_var("CARC_TIER_HOT", "twin");
        }
        let d = elaborate_star(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("lrmstar_{}", region.replace([':', ','], "_")));
        unsafe {
            for k in [
                "CARC_XB_CHECK",
                "CARC_TIERS",
                "CARC_TIER_EVERY",
                "CARC_TIER_REGION",
                "CARC_TIER_HOT",
            ] {
                std::env::remove_var(k);
            }
        }
        assert_eq!(want, got, "{region}: native differs from the interpreter");
    }
}

#[test]
fn a_hot_cluster_that_commits_wide_pieces_runs_the_plane_group_in_its_straight_twin() {
    // lane v10-bpt: `xspec_xchg` makes the `_qc` commit groups of BlackParrot's priority encoders (pieces of 256-bit variables whose other bits are X
    // for good). With the variables hot the guard of a group is a hot bit, always set in tier S: the twin of the cluster is one straight sequence
    // that runs the `_qc` units; with them cold (or random) the cluster keeps tier G's text. Native equals the interpreter in every region, with
    // forced switches.
    let hot = "hot:w1,w2,w3,w4,w5,w6,w7,w8";
    for seed in [0u64, 1, 2, 3] {
        let _ = run_tier("xspec_xchg", hot, seed, true);
        let _ = run_tier("xspec_xchg", hot, seed, false);
    }
    let src = last_source();
    let twin_with_qc = src
        .lines()
        .any(|l| l.contains("fn dc") && l.contains("_xt(") && l.contains("_qc(s);"));
    assert!(twin_with_qc, "no straight twin runs a `_qc` commit group");
    for region in ["allcold", "rand:4", "hot:w3", "hot:w1,w8"] {
        for seed in [0u64, 2] {
            let _ = run_tier("xspec_xchg", region, seed, true);
        }
    }
}

/// Lane v10-hotsel: the hot form follows the per-cluster run counts of the recording (`CARC_TIER_HOTSEL`; the self-profile flow's `auto` sets it by default): mostly slow runs give the
/// straight-sequence twins (`dc<N>_xt`), mostly X-free runs the dual path; both print what the interpreter prints.
fn auto_form(counts: &[(usize, (u64, u64))], pct: Option<&str>) -> String {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_TIERS", "1");
        std::env::set_var("CARC_TIER_EVERY", "1");
        std::env::set_var("CARC_TIER_REGION", "rand:4");
        // (the one-function clusters of a design this small are direct twins, off in the self-profile flow unless asked for)
        std::env::set_var("CARC_TIER_DIRECT", "1");
        std::env::remove_var("CARC_TIER_HOT");
        std::env::set_var("CARC_TIER_HOTSEL", pct.unwrap_or("80"));
    }
    let rec = carc_codegen_native::XRegion {
        clusters: counts.iter().copied().collect(),
        ..Default::default()
    };
    carc_codegen_native::set_xregion(Some(rec));
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/tiers_mid_cluster.sv");
    let d = elaborate(&path, true);
    let want = interp_x(&d);
    let got = run_generated(
        &d,
        &format!("hotsel_{}", counts.len() + pct.map_or(0, |p| p.len())),
    );
    let src = last_source();
    carc_codegen_native::set_xregion(None);
    unsafe {
        for k in [
            "CARC_TIERS",
            "CARC_TIER_EVERY",
            "CARC_TIER_REGION",
            "CARC_TIER_HOTSEL",
            "CARC_TIER_DIRECT",
            "CARC_XB_CHECK",
        ] {
            std::env::remove_var(k);
        }
    }
    assert_eq!(want, got, "native differs from the interpreter");
    src
}

#[test]
fn the_auto_flow_picks_the_hot_form_from_the_recorded_cluster_runs() {
    let twin = auto_form(&[(0, (1, 99)), (1, (5, 0))], None);
    assert!(
        twin.contains("_xt("),
        "mostly slow runs: expected the straight-sequence twins"
    );
    let dual = auto_form(&[(0, (99, 1)), (1, (5, 0))], None);
    assert!(
        !dual.contains("_xt("),
        "mostly X-free runs: expected the dual path"
    );
    // no counts in the recording: the dual form
    let none = auto_form(&[], None);
    assert!(!none.contains("_xt("), "no counts: expected the dual path");
    // the threshold is an env knob: 100 % slow needed
    let strict = auto_form(&[(0, (1, 99))], Some("100"));
    assert!(
        !strict.contains("_xt("),
        "threshold 100: expected the dual path"
    );
}
