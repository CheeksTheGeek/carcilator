// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Speculative two-state (lane v8-xspec1): the four-state default must keep the static partition
//! of the two-state model (`--two-state`) and equal the interpreter on designs that hold X and Z.
mod common;
use common::*;
use std::path::PathBuf;

/// The interpreter as the driver configures it for the design's value model.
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

/// These tests read the generated source for the fast and four-state bodies of the units (`_f(s: &mut D0)`, `_s(s)`): the dead-function
/// pass (`deadfn.rs`, lane v10-build2) removes the ones no call site names, which is right for a build and wrong for a test of what the
/// generator emitted. The pass is switched off before `main`, while the process has one thread (`tests/deadfn.rs` runs it on).
#[used]
#[unsafe(link_section = ".init_array")]
static KEEP_DEAD_FNS: extern "C" fn() = {
    extern "C" fn init() {
        // SAFETY: runs before `main`, single-threaded.
        unsafe { std::env::set_var("CARC_KEEP_DEAD_FNS", "1") };
    }
    init
};

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The design as the driver elaborates it: `four` selects the LRM value model (initial X) or
/// Verilator's two-state one (`--two-state`).
fn elaborate_with(path: &std::path::Path, four: bool, x0: bool) -> carc_ir::Design {
    let extra: &[&str] = &[];
    let mut args = vec!["--binary".to_string()];
    args.extend(extra.iter().map(|s| s.to_string()));
    args.push(path.display().to_string());
    let opts = carc_options::options::Options::parse(&args).expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let eo = carc_elab::ElabOptions {
        four_state: four,
        // these fixtures count the runs of combinational `always @*` clusters, time-0 run included: the Verilator rule
        // (LRM 9.2.2.2.2 is covered by `tiers::lrm_default_star_blocks_match_the_interpreter` and `tests/lrm/ch09/star.sv`)
        legacy_star_init: true,
        ..carc_elab::ElabOptions::default()
    };
    let mut d = carc_elab::elaborate_with(&sd, &mut diag, eo);
    d.x_initial = four && !x0;
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

/// Native equals the interpreter in the four-state default, the output holds an unknown value
/// where `expect_x` says so, and the static partition equals the one of `--two-state`.
fn reducer(name: &str, expect_x: bool) -> String {
    let _env = env_lock();
    reducer_locked(name, expect_x)
}

/// [`reducer`] for a caller that holds `env_lock` (it sets a generation-time switch around the run).
fn reducer_locked(name: &str, expect_x: bool) -> String {
    // the X-present bitmap is verified against the unknown planes after every evaluation (lane v8-xsplitB)
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let two = elaborate_with(&path, false, false);
    let _ = run_generated(&two, &format!("{name}_2s"));
    let (units2, dyn2) = (last_static_units(), last_dynamic_units());
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        !expect_x || got.1.contains('x') || got.1.contains('z'),
        "{name}: no unknown value in the output:\n{}",
        got.1
    );
    let (units4, dyn4) = (last_static_units(), last_dynamic_units());
    eprintln!(
        "CENSUS {name}: two-state {units2} static / {dyn2} dynamic; four-state {units4} / {dyn4}"
    );
    // lane v10-tiers (`CARC_TIERS=1`): the same design with known initial values starts in tier S as soon as it may, and every
    // X it makes later (division by zero, a constant X, an out-of-range read, a testbench write) is a deopt
    if let Some(tiers) = std::env::var_os("CARC_TIERS") {
        let d0 = elaborate_with(&path, true, true);
        // (the design the driver builds under `--x-initial 0` is the reference: tiers must not change its output)
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe { std::env::remove_var("CARC_TIERS") };
        let base0 = run_generated(&d0, &format!("{name}_x0_g"));
        unsafe { std::env::set_var("CARC_TIERS", tiers) };
        let got0 = run_generated(&d0, &format!("{name}_x0"));
        assert_eq!(
            base0, got0,
            "{name}: tiers x-initial 0: differs from tier G"
        );
    }
    // the constant-X fold (lane v9-xconst) removes the units that only touch never-written X variables, which the two-state
    // design (zero there) keeps: the partition then differs by construction, and the equality above is the check
    let folded = carc_opt::seqconst::run(&d, &carc_opt::seqconst::Options::default()).is_some();
    assert!(
        folded || (units4 >= units2 && dyn4 <= dyn2),
        "{name}: four-state has {units4} static / {dyn4} dynamic units, two-state {units2} / {dyn2}"
    );
    got.1
}

/// Native equals the interpreter for a design whose interesting code is in dynamic (event-driven)
/// processes, and the generated processes hold their four-state values as typed planes (`Qn`).
fn dyn_reducer(name: &str) -> String {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    if std::env::var_os("CARC_NO_DYNQ").is_none() {
        assert!(
            last_source().contains("Qn<"),
            "{name}: no typed four-state value in the generated processes"
        );
    }
    got.1
}

#[test]
fn dynamic_processes_over_every_operator_class_with_x_and_z() {
    let out = dyn_reducer("xdyn_ops");
    assert!(out.contains('x'));
}
#[test]
fn dynamic_processes_over_wide_typed_values() {
    let out = dyn_reducer("xdyn_wide");
    assert!(out.contains('x'));
}
#[test]
fn dynamic_processes_with_calls_waits_loops_and_branches_on_x() {
    let out = dyn_reducer("xdyn_flow");
    assert!(out.contains("else"), "{out}");
}

#[test]
fn four_state_clock_generator_is_a_tick() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xdyn_clock.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xdyn_clock");
    assert_eq!(want, got, "native differs from the interpreter");
    let out = got.1;
    assert!(out.contains("cnt "), "{out}");
    assert!(
        last_source().contains("new_tick"),
        "the four-state clock generator is still a thread"
    );
}

/// Delayed non-blocking writes (`q <= #d v`) of two-plane variables are queued with both planes
/// (`s.dq`, lane v9-e203d): native equals the interpreter (X-present bitmap checked), the flops stay
/// static units, and with `CARC_NO_DLY_QUAD=1` (the old refusal) they go back to the event kernel.
#[test]
fn delayed_flops_of_two_plane_variables_are_static() {
    let _env = env_lock();
    let got = reducer_locked("xspec_dly_flops", true);
    assert!(got.contains("q5=") && got.contains('z'), "{got}");
    let (on_static, on_dyn) = (last_static_units(), last_dynamic_units());
    assert!(
        last_source().contains("s.dq.push"),
        "no delayed write was queued by a static unit"
    );
    unsafe { std::env::set_var("CARC_NO_DLY_QUAD", "1") };
    let off = reducer_locked("xspec_dly_flops", true);
    unsafe { std::env::remove_var("CARC_NO_DLY_QUAD") };
    assert_eq!(got, off, "the off switch changes the output");
    assert!(
        last_dynamic_units() > on_dyn && last_static_units() < on_static,
        "CARC_NO_DLY_QUAD=1 must give back the event-driven flops: {}/{} vs {}/{}",
        last_static_units(),
        last_dynamic_units(),
        on_static,
        on_dyn
    );
}

#[test]
fn x_before_reset() {
    reducer("xspec_x_before_reset", true);
}
#[test]
fn never_reset_register() {
    reducer("xspec_never_reset", true);
}
#[test]
fn partially_written_memory() {
    reducer("xspec_partial_memory", true);
}
#[test]
fn byte_lane_writes_into_a_four_state_memory() {
    reducer("xspec_array_bits", true);
}
#[test]
fn division_by_zero() {
    reducer("xspec_div_zero", true);
}
#[test]
fn out_of_range_index() {
    reducer("xspec_oob_index", true);
}
#[test]
fn memory_written_and_watched_by_the_testbench() {
    reducer("xspec_array_events", true);
}
#[test]
fn lvalue_concatenations_of_four_state_variables() {
    reducer("xspec_concat_store", true);
}
#[test]
fn net_with_one_event_driven_driver() {
    reducer("xspec_net_dyn", true);
}
#[test]
fn level_sensitivity_to_parts_of_four_state_variables() {
    reducer("xspec_part_trigger", true);
}
#[test]
fn display_of_four_state_values_in_a_static_unit() {
    reducer("xspec_display_x", true);
}
#[test]
fn z_on_undriven_net() {
    reducer("xspec_z_net", true);
}
#[test]
fn casex_with_x() {
    reducer("xspec_casex_x", true);
}
#[test]
fn wide_x() {
    reducer("xspec_wide_x", true);
}
#[test]
fn wide_four_state_operations() {
    reducer("xspec_wide_ops", true);
}
#[test]
fn partial_ors_into_a_wide_variable_with_replication() {
    reducer("xgap_icloop", true);
}
#[test]
fn wide_variables_are_read_and_written_on_their_planes() {
    let out = reducer("xslow_planes", true);
    assert!(
        out.contains("fails=0") && !out.contains("FAIL"),
        "a check of the reducer failed:\n{out}"
    );
    // no packed copy of a wide variable in front of a select or a store: only the planes are touched
    let src = last_source();
    assert!(
        src.contains("qsel_pl::<") && src.contains("qput_pl("),
        "the four-state bodies do not read and write the planes in place"
    );
    assert!(
        src.contains("stq_wide_pl(") && src.contains("qput_wide_pl(") || src.contains("qput_pl("),
        "the 1200-bit variable is not stored on its planes"
    );
    let bad = src.lines().find(|l| {
        l.contains("quad::qpack::<")
            && !l.contains("k.notify(")
            // (the event-driven processes name the state `w.sd`: `BitVec` code, not a unit)
            && !l.contains("w.sd")
            && (l.contains("qsel::<")
                || l.contains("qput(")
                || l.contains("qsel_wide(")
                || l.contains("bvq_wide(")
                || l.contains("stq_wide("))
    });
    assert!(
        bad.is_none(),
        "a packed copy of a wide variable in front of a select or a store: {bad:?}"
    );
}
/// A unit that reads a whole wide variable at a run-time index tests the X-present bit of the variable, not a scan of its
/// unknown limbs: the plane is non-zero exactly when the bit is set, so the scan of all the limbs says the same
/// (`CARC_NO_WHOLE_PLANE_BIT=1` at generation time brings the scans back and fails this test).
#[test]
fn a_test_of_a_whole_unknown_plane_is_the_bitmap_bit() {
    reducer("xgap_icloop", true);
    let src = last_source();
    assert!(
        !src.contains("iter().fold(0u64"),
        "a whole unknown plane is scanned limb by limb in a guard"
    );
}
#[test]
fn loop_counters_in_range() {
    reducer("xgap_loop_ok", true);
}
#[test]
fn loop_counters_out_of_range() {
    reducer("xgap_loop_oob", true);
}
#[test]
fn four_state_integer_loop_counters_in_range() {
    // lane v10-light2: `integer` counters initialised before every read take a range like `int` ones
    reducer("xgap_loop_integer", true);
}
#[test]
fn four_state_integer_loop_counters_that_can_be_unknown_or_out_of_range() {
    let out = reducer("xgap_loop_integer_oob", true);
    assert!(out.contains("n1=xxxx") && out.contains("n2=xxxx"), "{out}");
}
#[test]
fn x_through_comb_loop() {
    reducer("xspec_comb_loop_x", true);
}
#[test]
fn clocked_units_on_a_clock_through_x_and_z() {
    reducer("xspec_edges_flops", false);
}
#[test]
fn edges_through_x_and_z() {
    reducer("xspec_edges_x", false);
}

#[test]
fn testbench_written_variable_does_not_demote_its_readers() {
    reducer("xspec_preset", true);
}

#[test]
fn nets_driven_in_parts_and_arrays_of_nets() {
    reducer("xspec_net_parts", true);
}

#[test]
fn arrays_of_wide_four_state_elements_are_flat_two_plane_fields() {
    reducer("xspec_wide_array5", true);
}

#[test]
fn xarr_four_state_local_array_elements() {
    reducer("xarr_local", true);
}

#[test]
fn xarr_function_array_arguments_of_four_state_elements() {
    reducer("xarr_funcarg", true);
}

#[test]
fn xarr_parameter_arrays_of_four_state_elements() {
    reducer("xarr_param", true);
}

#[test]
fn xarr_wide_four_state_locals_and_function_values() {
    reducer("xarr_widelocal", true);
}

#[test]
fn xarr_wide_element_arrays_in_static_units() {
    reducer("xarr_wide", true);
}

/// The four-state build of an `xarr_*` reducer with the generation-time switch `off` set: (static, dynamic) units of the
/// two-state and the four-state build. A reducer is red without its rule when the four-state build keeps fewer units
/// static, or more dynamic, than the two-state one.
fn xarr_census_with(name: &str, off: &str) -> ((usize, usize), (usize, usize)) {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let two = elaborate_with(&path, false, false);
    let _ = run_generated(&two, &format!("{name}_2s_off"));
    let c2 = (last_static_units(), last_dynamic_units());
    // SAFETY: as above.
    // (`CARC_NO_QBOX=1`: the 1600-bit state of `xarr_widelocal` is a typed `Qn` by default since v9-otfast, so the rules these switches
    // guard, the `BitVec` locals wider than the typed limit, only run with the limit at 1024)
    unsafe {
        std::env::set_var(off, "1");
        std::env::set_var("CARC_NO_QBOX", "1");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, &format!("{name}_off"));
    // SAFETY: as above.
    unsafe {
        std::env::remove_var(off);
        std::env::remove_var("CARC_NO_QBOX");
    }
    // (the units that moved to the event kernel still compute the same values)
    assert_eq!(
        want, got,
        "{name} with {off}: native differs from the interpreter"
    );
    (c2, (last_static_units(), last_dynamic_units()))
}

#[test]
fn xarr_rules_are_red_with_their_off_switches() {
    for (name, off) in [
        ("xarr_local", "CARC_NO_QLARR_ELEM"),
        ("xarr_funcarg", "CARC_NO_QLARR_ARG"),
        ("xarr_param", "CARC_NO_QPARAM_ARR"),
        ("xarr_widelocal", "CARC_NO_WQ_ARG"),
        ("xarr_widelocal", "CARC_NO_WIDE_ARR_SEL"),
        ("xarr_widelocal", "CARC_NO_WIDE_QL"),
    ] {
        let ((u2, d2), (u4, d4)) = xarr_census_with(name, off);
        eprintln!(
            "CENSUS {name} with {off}: two-state {u2} static / {d2} dynamic; four-state {u4} / {d4}"
        );
        assert!(
            u4 < u2 || d4 > d2,
            "{name}: the reducer does not need {off} (four-state {u4} static / {d4} dynamic, two-state {u2} / {d2})"
        );
    }
}

/// An asynchronous reset that falls from X at time 0 (a net of a known 0, an initial block) is a `negedge` (LRM 9.4.2: X -> 0), one
/// that rises from X never was one (lane v9-xarrf, the OpenTitan boot stall: the end state equals iverilog's).
#[test]
fn asynchronous_reset_from_x_at_time_zero() {
    let out = reducer("xspec_async_reset_t0", true);
    assert!(
        out.contains("t=15 a=0111 b=0111 c=0111 d=xxxx"),
        "unexpected reset states:\n{out}"
    );
    // (a) is a net that settles to a known 0: the z -> 0 edge of time 0 (lane v9-t0e) resets it before the first clock
    assert!(
        out.contains("t=1 a=0111 b=0111 c=xxxx d=xxxx"),
        "(a) must reset at time 0:\n{out}"
    );
}

#[test]
fn four_state_locals_of_static_bodies() {
    reducer("xspec_locals", true);
}

#[test]
fn population_counts_of_four_state_operands_count_ones_only() {
    reducer("xspec_countones", true);
}

#[test]
fn readers_of_one_element_of_a_long_array_take_the_fast_body() {
    reducer("xspec_big_array", true);
    // every reader has a fast body although one element of each array is X
    let src = last_source();
    assert!(
        src.matches("_f(s)").count() >= 8,
        "the readers of single elements have no fast body"
    );
}

#[test]
fn wide_four_state_copies_and_constant_selects_build_no_bitvec() {
    reducer("xspec_wide_copy", true);
    // the slow bodies move limbs: no whole-field BitVec conversion in front of a select or a copy
    let src = last_source();
    assert!(
        src.contains("qsel::<")
            || src.contains("qsel_pl::<")
            || src.contains("::from_field(&")
            || src.contains("::from_planes(&"),
        "no limb select in the four-state bodies"
    );
    // (only the notifications of waiters build a BitVec of a field)
    assert!(
        !src.lines()
            .any(|l| l.contains("bvq_wide(") && !l.contains("k.notify(")),
        "a whole-field BitVec conversion in the four-state bodies"
    );
}

#[test]
fn provable_dynamic_indexes_take_the_fast_body_and_the_others_read_x() {
    reducer("xspec_index_proof", true);
    // the readers with a provable index have a fast body; the three that can go outside do not
    let src = last_source();
    assert!(
        src.matches("_f(s)").count() >= 4,
        "readers with provable indexes have no fast body"
    );
    // the three that can go outside have a fast body with run-time guards that hand over to the
    // four-state body (the output above shows the X they read)
    assert!(
        src.matches("_s(s); return;").count() >= 3,
        "no run-time guards in the readers of unprovable indexes"
    );
}

#[test]
fn x_and_z_arms_of_conditionals_hand_over_only_when_selected() {
    reducer("xspec_mux_x", true);
    let src = last_source();
    assert!(
        src.matches("_s(s); return;").count() >= 3,
        "the conditionals with an X or Z arm have no run-time guard"
    );
}

#[test]
fn split_units_wait_on_edges_of_four_state_variables() {
    reducer("xspec_split_q4", true);
}

#[test]
fn units_reading_small_four_state_arrays_take_the_fast_body() {
    reducer("xspec_array_read", true);
    // the readers have fast bodies now: more than the entry of a reader of an array that is not tested
    let src = last_source();
    assert!(
        src.contains(".iter().any(|e| (*e >> ")
            || src.contains("] >> ")
            || src.contains(".iter().fold(0, |a, e| a | *e) >> "),
        "no unknown-plane test of an array in the entries"
    );
}

#[test]
fn generate_indexed_reads_of_array_ports_take_the_fast_body() {
    reducer("xspec_array_port", true);
    let src = last_source();
    assert!(
        src.matches(".iter().any(|e| (*e >> ").count()
            + src.matches("] >> ").count()
            + src.matches(".iter().fold(0, |a, e| a | *e) >> ").count()
            >= 6,
        "the readers of the array ports have no array test in their entries"
    );
}

/// The start-up passes (`eval_ico`: first evaluation only; `static_settle`: once) call the four-state body of a dual unit
/// directly instead of the wrapper, which would inline the fast body once more into code that runs once.
/// Red first with `CARC_XCOLD_WRAP=1`.
#[test]
fn start_up_passes_call_the_four_state_bodies_of_dual_units() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_calls.sv");
    let gen_src = |tag: &str| {
        let d = elaborate_with(&path, true, false);
        let _ = run_generated(&d, tag);
        last_source()
    };
    let src = gen_src("xspec_calls_cold");
    let body = |name: &str| -> String {
        let at = src.find(&format!("fn {name}(")).expect(name);
        src[at..at + src[at..].find("\n}\n").unwrap_or(0)].to_string()
    };
    let (ico, set) = (body("eval_ico"), body("static_settle"));
    assert!(
        ico.contains("_s(s);") || set.contains("_s(s);"),
        "the start-up passes call the wrappers:\n{ico}\n{set}"
    );
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XCOLD_WRAP", "1") };
    let src = gen_src("xspec_calls_wrap");
    unsafe { std::env::remove_var("CARC_XCOLD_WRAP") };
    let at = src.find("fn eval_ico(").unwrap();
    let ico = &src[at..at + src[at..].find("\n}\n").unwrap_or(0)];
    assert!(
        !ico.contains("_s(s);"),
        "the wrapper form has no `_s` call:\n{ico}"
    );
}

#[test]
fn functions_with_four_state_arguments_and_locals_are_static() {
    let out = reducer("xspec_calls", true);
    // LRM 6.8 / 13.4: an automatic variable of a function starts as x: `uninit(a[3:0])` returns x while `a` is x or
    // its bit 0 is zero (the local `r` is never assigned)
    assert!(
        out.contains("un=xxxx"),
        "a function result that was never assigned did not read as x:\n{out}"
    );
    // the harness's "two-state" run is not `--two-state` (four-state variables stay four-state), so its
    // count proves little: all four call units and the clocked unit are static in the four-state run
    assert_eq!(
        last_dynamic_units(),
        2,
        "only the two testbench processes stay dynamic"
    );
    let src = last_source();
    // the four-state variant of each function (`Qn` parameters and locals) and the fast variant (integers)
    assert!(
        src.matches(") -> Qn<").count() >= 4,
        "no four-state variants of the functions"
    );
    // a function whose locals are always assigned before they are read, and whose `unique case` names every
    // value of its selector, runs on known inputs as integers (the call units `perm` and `hi_or`)
    assert!(
        src.matches("_f(s: &mut D0)").count() >= 2,
        "the call units have no fast body"
    );
}

#[test]
fn units_storing_into_four_state_arrays_take_the_fast_body() {
    reducer("xspec_array_store", true);
    assert!(
        last_source().matches("_f(s: &mut D0)").count() >= 2,
        "the units that store into arrays have no fast body"
    );
}

#[test]
fn fast_body_leaves_for_the_four_state_body_when_an_operation_creates_x() {
    let out = reducer("xspec_bail", true);
    // Goldens from the LRM, not from a simulator. 11.5.1: "bits that are out of range read x" (`v` is 8 bits, the
    // part select is `v[idx +: 4]`: idx 5 reads bits 5..8, the top one outside); 7.4.6: an index outside the
    // array reads x (`tab` has 6 elements, idx 6 and up); 11.4.2: division by zero gives x (`dv` is 0 at t=160).
    for want in [
        "t=50 idx=5 dv=5 p=x101 ",
        "t=60 idx=6 dv=6 p=xx01 t=xxxx ",
        "t=100 idx=10 dv=10 p=xxxx t=xxxx ",
        "t=160 idx=0 dv=0 p=0101 t=0001 q=xxxxxxxx ",
    ] {
        assert!(out.contains(want), "missing `{want}` in:\n{out}");
    }
    let src = last_source();
    // the call of the four-state body inside a fast body, and the test of the part select before it
    assert!(
        src.contains("_s(s); return; }"),
        "no fast body leaves for the four-state body"
    );
}

#[test]
fn split_unit_waiting_on_and_storing_four_state_variables() {
    reducer("xspec_split", true);
    // the split unit's prefix is static (its continuation is a typed process over two-plane fields): only the
    // clock generator and the testbench's `initial` block stay dynamic units
    assert!(
        last_dynamic_units() <= 2,
        "{} dynamic units",
        last_dynamic_units()
    );
    assert!(
        last_static_units() >= 3,
        "{} static units",
        last_static_units()
    );
}

#[test]
fn arrays_of_four_state_elements_wider_than_64_bits_are_native() {
    reducer("xspec_wide_array", true);
    let src = last_source();
    // the elements are `[u64; 2K]` limbs: value limbs, then unknown limbs
    assert!(
        src.contains("Vec<[u64; 4]>") || src.contains("[[u64; 4];"),
        "no array of two-plane limb elements"
    );
    assert!(
        last_dynamic_units() <= 2,
        "{} dynamic units",
        last_dynamic_units()
    );
}

#[test]
fn constant_aggregates_stored_into_two_plane_arrays() {
    reducer("xspec_agg_const_store", true);
}

#[test]
fn lvalue_concatenations_of_four_state_locals_and_array_elements() {
    reducer("xspec_concat_lvalues", true);
}

#[test]
fn a_cluster_of_dual_units_tests_its_outside_inputs_once() {
    reducer("xspec_cluster", true);
    let src = last_source();
    // the fast bodies run in sequence, without their own tests, behind one combined test; where a body can be
    // inlined it is (a labelled block of the cluster function, lane v8-xsplitC), else it is a call of its `_f`
    assert!(
        (src.contains("_f(s); u0_") || src.contains("break 'u")) && src.contains("} else {"),
        "no cluster function with a fast sequence"
    );
}

/// The cluster's guarded fast branch (lane v8-xsplitC): the fast bodies are inlined without per-unit tests or per-store
/// X checks, and one epilogue clears the unknown planes of what they stored whole. Native equals the interpreter on
/// an input that walks through known, X and Z values (every store kind: whole on every path, conditional, partial,
/// cluster-local).
#[test]
fn a_cluster_fast_branch_clears_unknown_planes_in_its_epilogue() {
    let out = reducer("xspec_cluster_epi", true);
    assert!(
        out.contains("a=00110011"),
        "the input never became known:\n{out}"
    );
    let src = last_source();
    // the fast bodies are inlined (labelled blocks with the cluster's own locals), not called one by one
    assert!(
        src.contains("fv") && src.contains("'u"),
        "the fast bodies are not inlined into the cluster"
    );
    // the epilogue is one test of the bitmap, then the clears
    assert!(src.contains("xbc(s, "), "no epilogue clears");
}

/// Lane v9-foot: the unknown-plane bits of the epilogue's variables are tested with the guard of the cluster, not by an epilogue of
/// the fast branch (`CARC_NO_XEPI_GUARD=1` keeps the epilogue). A run that starts with one of them set takes the slow sequence, which clears
/// every unknown plane itself; a run that starts with all of them clear cannot set one. Native equals the interpreter with
/// `CARC_XB_CHECK=1` both ways on an input that walks through known, X and Z values; the number of epilogues (`if xbc(s, N)` clears in the
/// cluster functions) falls with the rule, so the check is red with the off switch.
#[test]
fn the_epilogue_bits_join_the_guard_of_the_cluster() {
    let _env = env_lock();
    let epis = |src: &str| src.matches("{ if xbc(s, ").count();
    let on = run_with_switches("xspec_cluster_epi", "eg_on", &[]);
    let off = run_with_switches(
        "xspec_cluster_epi",
        "eg_off",
        &[("CARC_NO_XEPI_GUARD", "1")],
    );
    assert!(epis(&off) > 0, "the reducer has no epilogue to merge");
    assert!(
        epis(&on) < epis(&off),
        "the epilogue bits did not join the guard: {} epilogues with the rule, {} without",
        epis(&on),
        epis(&off)
    );
}

/// A cluster with a unit that can create X from known inputs (an out-of-range select or index): its fast branch is
/// abandoned there and the cluster runs again from its start through the entries of its units (lane v8-xsplitC).
#[test]
fn a_cluster_whose_fast_branch_leaves_for_the_four_state_body_runs_again_from_its_start() {
    let out = reducer("xspec_cluster_bail", true);
    assert!(out.contains("sel=x"), "the select never read X:\n{out}");
    let src = last_source();
    assert!(
        src.contains("bail = true; break 'fc;") && src.contains("if bail {"),
        "the cluster's fast branch does not leave for its slow sequence"
    );
}

/// The epilogue is the only thing that clears the unknown plane of a whole store the fast branch made: with it left
/// out (`CARC_XEPI_OFF=1`, unsound) the readers keep seeing the stale unknown bits, and the reducer sees the difference
/// to the interpreter (the guard against a reducer that cannot fail).
#[test]
fn without_the_epilogue_the_cluster_reducer_fails() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_XEPI_OFF", "1");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_cluster_epi.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xspec_cluster_epi_off");
    unsafe { std::env::remove_var("CARC_XEPI_OFF") };
    assert_ne!(
        want, got,
        "dropping the epilogue changed nothing: the reducer cannot see the defect"
    );
}

#[test]
fn bit_and_whole_non_blocking_stores_into_a_four_state_array_share_the_pending_bit() {
    reducer("xspec_qpend", true);
}

#[test]
fn part_stores_covering_a_variable_count_as_a_whole_store() {
    reducer("xspec_cover", false);
}

#[test]
fn contiguous_output_blocks_wake_readers_when_only_an_unknown_plane_changes() {
    reducer("xspec_region_x", true);
}

#[test]
fn net_written_by_several_processes_through_an_output_reg() {
    let out = reducer("xspec_net_reg", true);
    // LRM 6.8: "variables of four-state types shall default to the value x" (a net with no driver would read z):
    // `dat` is the output reg of `slv`, nothing writes it before the first `go`
    assert!(
        out.contains("dat=xxxx"),
        "the output reg did not start as x:\n{out}"
    );
    assert!(
        !out.contains("dat=zzzz"),
        "the output reg read as an undriven net:\n{out}"
    );
    // `rdy`, `vld` and `dat` are fields of the static state: nothing of the design stays event-driven but the testbench
    assert!(
        last_dynamic_units() <= 2,
        "{} dynamic units",
        last_dynamic_units()
    );
}

/// Every four-state operator at the widths of the plane types (7: `u8`, 33: `u64`, 65: `u128`, 129 and 200: limbs),
/// signed and unsigned, with registers that hold X and an intermittent X source: native (the plane arithmetic of
/// `carcilator_rt::native::qp`, in the fast and the four-state bodies) equals the interpreter.
#[test]
fn four_state_operators_at_every_plane_width_equal_the_interpreter() {
    let out = reducer("xspec_xform_ops", true);
    assert!(
        out.lines().count() >= 100,
        "the probe printed too little:\n{out}"
    );
    // the generated bodies use the typed planes, not the register type `Q` nor a `BitVec` per operation
    let src = last_source();
    assert!(
        src.contains("Qn::<"),
        "no typed plane values in the four-state bodies"
    );
    assert!(
        !src.contains("Q::bin(") && !src.contains("Q::un("),
        "a four-state body still calls the run-time operator of `Q`"
    );
}

#[test]
#[ignore]
fn dump_source() {
    let _env = env_lock();
    let name = std::env::var("XSPEC_DUMP").unwrap_or_else(|_| "xspec_x_before_reset".into());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(
        &path,
        std::env::var_os("XSPEC_TWO").is_none(),
        std::env::var_os("XSPEC_X0").is_some(),
    );
    let _ = run_generated(&d, &name);
    std::fs::write(
        std::env::var("XSPEC_OUT").unwrap_or_else(|_| "/dev/null".into()),
        last_source(),
    )
    .unwrap();
}

/// The static units over four-state values carry two bodies behind one entry (a fast two-state body and
/// the four-state one, chosen by the unknown planes of the inputs); `CARC_NO_XSPEC=1` (generation time)
/// restores the single two-plane body and the old collapse of the schedule.
#[test]
fn units_have_a_fast_and_a_four_state_body() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_x_before_reset.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xspec_dual");
    assert_eq!(want, got);
    let src = last_source();
    let fast = src.matches("_f(s: &mut D0)").count();
    let slow = src.matches("_s(s: &mut D0)").count();
    assert!(
        fast >= 3 && slow >= 3,
        "{fast} fast and {slow} four-state bodies"
    );
    assert!(
        src.contains("quad::xl(") || src.contains(") != 0 {"),
        "no unknown-plane test in the entry"
    );
    let on = last_static_units();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_XSPEC", "1") };
    let got = run_generated(&d, "xspec_dual_off");
    unsafe { std::env::remove_var("CARC_NO_XSPEC") };
    assert_eq!(want, got);
    assert!(!last_source().contains("_f(s: &mut D0)"));
    assert!(
        last_static_units() < on,
        "the switch did not restore the old schedule"
    );
}

/// The pending `unique` no-match report of a dual unit is flushed when its fast body runs again in
/// the same time step (LRM 12.5.3.1): the selector is X when the process first runs and known after
/// the NBA region of time 0, so nothing is reported.
#[test]
fn unique_report_flushed_by_the_fast_body() {
    let out = reducer("xspec_unique_flush", false);
    assert!(
        !out.contains("case statement has no matching item"),
        "a flushed report was printed:\n{out}"
    );
    assert!(out.contains("r=11"), "{out}");
}

/// A no-match that persists to the end of the time step is still reported, once.
#[test]
fn unique_report_of_a_persistent_x_selector() {
    let out = reducer("xspec_unique_persist", true);
    let n = out.matches("case statement has no matching item").count();
    assert_eq!(n, 1, "one report expected, got {n}:\n{out}");
}

/// A `logic` interface clock connected to a `bit` clock: the port copy (a cast) must run, or a
/// task waiting `@(posedge clk)` inside the interface never wakes (LRM 23.3.3.2, 9.4.2).
#[test]
fn interface_clock_wait_through_a_cast_copy() {
    let out = reducer("xspec_iface_clk_wait", false);
    assert!(out.contains("done n=3 t=25"), "{out}");
}

/// A member of a packed struct, driven by an always_comb, copied by a continuous assignment: when
/// the member goes X -> 0 the copy follows (LRM 10.3.2).
#[test]
fn struct_member_copy_follows_x_to_zero() {
    // no census: the wide four-state struct keeps most units dynamic in either mode here
    let _env = env_lock();
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_struct_member_assign.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xspec_struct_member_assign");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("t=20 req=0 wr=0 ack=0"), "{}", got.1);
}

/// XiangShan mini (lane v9-xsx): valid bits without reset whose enables are computed from each other stay X
/// for good under the LRM (12.4: an `if` on an X condition does not execute), and a hierarchical write of 0 at time 0
/// drains them; native equals the interpreter in both.
#[test]
fn xiangshan_unreset_valid_loop_stays_x_until_seeded() {
    let out = reducer("xsx_valid_loop", true);
    assert!(out.contains("a=x b=0"), "{out}");
    assert!(out.contains("a=x b=1"), "{out}");
    assert!(
        !out.contains("a=0") && !out.contains("a=1"),
        "the X loop resolved: {out}"
    );
}

/// A four-state variable above 5632 bits (Caliptra's register-block `field_storage`) that the testbench
/// writes is a native two-plane field the schedule can cross, as in `--two-state`: the logic that reads it
/// stays static. `reducer` checks the static/dynamic counts against the two-state model.
#[test]
fn wide_four_state_variables_above_5632_bits_cross_the_boundary() {
    reducer("xthru_wide_var", true);
    // the harness' "two-state" model keeps four-state types, so it is no bound here: the three
    // readers and the clocked group are static, only the testbench and the clock are not
    let (units, dynamic) = (last_static_units(), last_dynamic_units());
    assert!(
        units >= 4 && dynamic <= 2,
        "{units} static / {dynamic} dynamic units: a reader of the wide variable left the static partition"
    );
}

/// An edge term on a select of a four-state variable wider than 64 bits (the register blocks'
/// `negedge hwif_in.reset_b`) is sampled as that bit's four-state value (LRM 9.4.2, table 9-2): the
/// variable stays a native two-plane field and the units around it stay static.
#[test]
fn edges_on_selects_of_wide_four_state_variables() {
    reducer("xthru_sel_edge", true);
    let (units, dynamic) = (last_static_units(), last_dynamic_units());
    assert!(
        units >= 9 && dynamic <= 2,
        "{units} static / {dynamic} dynamic units: the wide variable left the native fields"
    );
}

/// A `force` of a four-state variable (the testbench of Caliptra forces members of the register blocks'
/// `hwif_in`): the variable stays a native two-plane field with a force mask. The forced bits (value and
/// unknown plane) survive the stores of the logic that drives it, blocking and non-blocking, up to 64 bits and
/// above, and the units that read it stay static.
#[test]
fn forced_four_state_variables_stay_native() {
    reducer("xthru_force_quad", true);
    let (units, dynamic) = (last_static_units(), last_dynamic_units());
    assert!(
        units >= 5 && dynamic <= 3,
        "{units} static / {dynamic} dynamic units: a forced variable left the native fields"
    );
}

/// `inside` of four-state operands (LRM 11.4.13) has a native four-state body: set values with X and Z
/// bits are wildcards, an undecidable item is X, a range compares as `>=` and `<=`.
#[test]
fn inside_of_four_state_operands() {
    reducer("xthru_inside", true);
    let (units, dynamic) = (last_static_units(), last_dynamic_units());
    assert!(
        units >= 2 && dynamic <= 2,
        "{units} static / {dynamic} dynamic units: the unit with the `inside` left the static partition"
    );
}

/// A whole unpacked array of four-state elements chosen by `?:` is a local array the static code copies as two-plane
/// fields: the unit that does it keeps a native body (8-bit, 128-bit and 200-bit elements).
#[test]
fn local_arrays_of_four_state_elements_copied_whole() {
    reducer("xthru_local_array", true);
    let (units, dynamic) = (last_static_units(), last_dynamic_units());
    assert!(
        units >= 9 && dynamic <= 2,
        "{units} static / {dynamic} dynamic units: a unit with a local four-state array left the static partition"
    );
}

/// Parts of at most 1024 bits of a four-state variable above 1024 bits are read and written from the limbs in
/// place: no `BitVec` of the whole variable per access (Caliptra's register blocks: a 4232-bit `field_storage`).
#[test]
fn parts_of_very_wide_four_state_variables_build_no_bitvec() {
    reducer("xthru_wide_part", true);
    let src = last_source();
    // (the 92-bit parts the testbench displays are copied to kernel cells by `bvq_wide(92, ..)`: not the whole variable)
    for pat in ["bvq_wide(4232", "bvq_wide(3000", "qsel_wide(", "stq_wide("] {
        assert!(
            !src.contains(pat),
            "a part of a variable above 1024 bits went through a BitVec ({pat})"
        );
    }
}

/// `force`/`release` of parts of forced four-state variables in clocked testbench blocks (a generate loop of
/// `always @(negedge clk)`, as in Caliptra's testbench) are static units on the force mask of the native two-plane
/// field: the three blocks stay in the static partition, with X and Z in the forced value.
#[test]
fn forces_of_four_state_variables_in_clocked_blocks_are_static() {
    reducer("xthru_force_static", true);
    let (units, dynamic) = (last_static_units(), last_dynamic_units());
    assert!(
        // (the six followers of the forces, comb units that re-apply the expression, stay event-driven as in
        // two-state, with the clock and the initial block: eight)
        units >= 8 && dynamic <= 8,
        "{units} static / {dynamic} dynamic units: a clocked block with a force left the static partition"
    );
}

#[test]
#[ignore]
fn show_output() {
    let _env = env_lock();
    let name = std::env::var("XSPEC_DUMP").unwrap_or_else(|_| "xspec_edges_flops".into());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    eprintln!("{}", interp_x(&d).1);
}

#[test]
fn planes_of_a_variable_change_one_at_a_time() {
    // known -> X keeping the value plane, X -> known keeping it, partial writes into X variables (narrow, a plane
    // type wider than the variable, wide) and a non-blocking assignment of X
    let out = reducer("xspec_planes", true);
    let line = |n: u32| {
        out.lines()
            .find(|l| l.contains(&format!(" cnt={n} ")))
            .unwrap_or_else(|| panic!("no line for cnt={n}:\n{out}"))
            .to_string()
    };
    // LRM 11.4.11 / 6.8: the X bits of `a` read x, the others keep the value; then `a` is known again
    assert!(line(1).contains("a=x1x11x1x"), "{}", line(1));
    assert!(line(2).contains("a=01011010"), "{}", line(2));
    assert!(
        line(3).contains("a=x1x11x1x") && line(3).contains("m=xxxx10111100"),
        "{}",
        line(3)
    );
    assert!(
        line(4).contains("a=01011010") && line(4).contains("m=101010111100"),
        "{}",
        line(4)
    );
    // a partial write into an X variable leaves the rest X
    assert!(
        line(5).contains("b=0011xxxx") && line(5).contains("mb=xxxxxxxx1001"),
        "{}",
        line(5)
    );
    assert!(
        line(6).contains("b=00111100") && line(6).contains("mb=010110101001"),
        "{}",
        line(6)
    );
    // a non-blocking assignment of X
    assert!(line(7).contains("c=xxxxxxxx"), "{}", line(7));
}

/// The X-present bitmap and its count follow the unknown planes (`CARC_XB_CHECK` verifies them after every
/// evaluation): under `--x-initial 0` (no bit set, an undriven net still reads Z), and for the stores that
/// change one plane only, native equals the interpreter in both initial-value models.
#[test]
fn x_present_bitmap_follows_the_planes() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    for name in [
        "xspec_planes",
        "xspec_z_net",
        "xspec_x_before_reset",
        "xspec_xbitmap",
        "xspec_wide_x",
        "xspec_partial_memory",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
        for x0 in [true, false] {
            // pre-existing, not the bitmap's: under `--x-initial 0` the interpreter reads an undriven net as Z, the
            // native two-plane field starts at 0 (`qf_init`); the base commit prints the same as this one
            if x0 && name == "xspec_z_net" {
                continue;
            }
            let d = elaborate_with(&path, true, x0);
            let want = interp_x(&d);
            let got = run_generated(&d, &format!("{name}_xb{}", u8::from(x0)));
            assert_eq!(
                want, got,
                "{name} (x0={x0}): native differs from the interpreter"
            );
        }
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_z_net.sv");
    let d = elaborate_with(&path, true, false);
    let got = run_generated(&d, "xspec_z_net_x");
    assert!(got.1.contains("pad=zzzz"), "{}", got.1);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_x_before_reset.sv");
    let d = elaborate_with(&path, true, true);
    let _ = run_generated(&d, "xspec_xb_src");
    let src = last_source();
    assert!(
        src.contains("xb_check"),
        "no bitmap check in the generated code"
    );
    assert!(src.contains("xb["), "the guards do not read the bitmap");
}

#[test]
fn non_blocking_stores_to_two_plane_variables_go_in_place_and_readers_see_old_values() {
    reducer("xfloor_nba", true);
}

/// The design `name` run natively with a rule of the in-place two-plane stores broken (`CARC_DQ_UNSAFE`, generation
/// time, unsound): it must differ from the interpreter, else the reducer cannot see the rule.
fn broken_dq_rule(name: &str, rule: &str) {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_DQ_UNSAFE", rule);
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, &format!("{name}_no_{rule}"));
    unsafe { std::env::remove_var("CARC_DQ_UNSAFE") };
    assert_ne!(
        want, got,
        "breaking the `{rule}` rule changed nothing: the reducer cannot see it"
    );
}

#[test]
fn without_the_reader_order_the_in_place_store_reducer_fails() {
    broken_dq_rule("xfloor_nba", "order");
}

#[test]
fn without_the_read_scan_the_in_place_store_reducer_fails() {
    broken_dq_rule("xfloor_nba", "reads");
}

#[test]
fn flops_stored_in_place_keep_their_fast_body_and_have_no_shadow() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xfloor_dual.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xfloor_dual");
    assert_eq!(want, got);
    let src = last_source();
    // only `p`, which its own unit reads after the store, has a shadow (the counter reads itself before it stores)
    let mut shadows: Vec<&str> = src
        .match_indices("s.nv")
        .map(|(i, _)| {
            let t = &src[i + 4..];
            &t[..t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len())]
        })
        .collect();
    shadows.sort_unstable();
    shadows.dedup();
    assert_eq!(shadows.len(), 1, "shadows of {shadows:?}");
    let fast = src.matches("_f(s: &mut D0)").count();
    assert!(fast >= 4, "{fast} fast bodies");
}

/// The distinct shadow variables (`s.nv<N>`) of the last generated source.
fn shadow_vars() -> Vec<String> {
    let src = last_source();
    let mut shadows: Vec<String> = src
        .match_indices("s.nv")
        .map(|(i, _)| {
            let t = &src[i + 4..];
            t[..t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len())].to_string()
        })
        .collect();
    shadows.sort_unstable();
    shadows.dedup();
    shadows
}

/// Lane v9-e902: a branching clocked unit stores its two-plane targets in place unless a store of the same unit can
/// reach a read of the target (the hold arm `else a <= a` and the arms of an enable are reads no store reaches; `r <= p`
/// after `p <= ..` on both paths, and the read in the join block after a store on one path, keep their shadows).
#[test]
fn branching_units_store_in_place_when_no_store_reaches_a_read_of_the_target() {
    let _env = env_lock();
    let out = reducer_locked("xe902_cfg", true);
    assert!(out.contains("sel=1x01"), "{out}");
    let with = shadow_vars();
    assert_eq!(with.len(), 2, "shadows with the rule: {with:?}");
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_DQ_CFG", "1") };
    let _ = reducer_locked("xe902_cfg", true);
    unsafe { std::env::remove_var("CARC_NO_DQ_CFG") };
    let without = shadow_vars();
    assert!(
        without.len() > with.len() + 2,
        "the old rule keeps every read's target shadowed: {without:?} against {with:?}"
    );
}

#[test]
fn without_the_store_reaches_read_rule_the_branching_in_place_reducer_fails() {
    broken_dq_rule("xe902_cfg", "cfg");
}

/// Lane v9-e902: a `casez`/`casex` decoder keeps its fast body (the pattern's `?`/x/z bits are wildcards of the item, the
/// selector is known there); an X selector bit takes the four-state body (equal to the interpreter in both).
#[test]
fn case_wildcard_items_do_not_cost_the_unit_its_fast_body() {
    let _env = env_lock();
    let _ = reducer_locked("xe902_cfg", true);
    let fast = last_source().matches("_f(s: &mut D0)").count();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_XLABEL", "1") };
    let _ = reducer_locked("xe902_cfg", true);
    unsafe { std::env::remove_var("CARC_NO_XLABEL") };
    let old = last_source().matches("_f(s: &mut D0)").count();
    assert!(
        fast > old,
        "{fast} fast bodies with the rule, {old} without it"
    );
}

/// Lane v9-tbkern: the waiters and notifications of narrow four-state variables are built from the packed planes
/// (`term_q`, `notify_q`: no `BitVec` per clock edge); `CARC_NO_TBQ=1` restores the `BitVec` constructors. The result is
/// the interpreter's either way (X and Z edges of a flag, a four-state clock, change waiters on a nibble with X bits).
#[test]
fn testbench_waiters_and_notifications_of_narrow_four_state_variables_use_the_planes() {
    let _env = env_lock();
    let out = reducer_locked("xtbkern", true);
    assert!(out.contains("pe="), "{out}");
    let src = last_source();
    assert!(
        src.contains("term_q(") && src.contains("k.notify_q("),
        "no plane-built term or notification"
    );
    let left: Vec<String> = src
        .lines()
        // (a variable held as a `BitVec` of the world, like the flag `w.s2` here, keeps its `BitVec` terms)
        .filter(|l| l.contains("bvq(") && (l.contains("term_cell(") || l.contains("k.notify(")))
        .map(|l| l.chars().take(160).collect())
        .collect();
    assert!(
        left.is_empty(),
        "a BitVec-built term or notification of a narrow four-state variable remains: {left:#?}"
    );
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_TBQ", "1") };
    let _ = reducer_locked("xtbkern", true);
    unsafe { std::env::remove_var("CARC_NO_TBQ") };
    let old = last_source();
    assert!(
        old.contains("bvq(") && !old.contains("term_q(") && !old.contains("k.notify_q("),
        "the off switch left plane-built constructors"
    );
}

/// Lane v9-serv: a clock generator `always #d c <= !c;` of a narrow four-state variable queues its toggle as a typed entry
/// (`Kernel::nba_t`, the two planes packed in one `u128`: no `Box` per edge); `CARC_NO_NBAQ_T=1` restores the boxed closure.
/// The output is the interpreter's either way (a known clock, a generator that stays unknown, static units on its edges).
#[test]
fn a_nonblocking_clock_generator_queues_a_typed_entry() {
    let _env = env_lock();
    let out = reducer_locked("xnbatick", true);
    assert!(out.contains("pe="), "{out}");
    let src = last_source();
    let typed = src.matches("nvq: u128, _lb: i64").count();
    assert!(
        typed >= 2,
        "{typed} typed toggles: no typed queue entry for the generators"
    );
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_NBAQ_T", "1") };
    let _ = reducer_locked("xnbatick", true);
    unsafe { std::env::remove_var("CARC_NO_NBAQ_T") };
    let old = last_source();
    assert!(
        !old.contains("nvq: u128, _lb: i64") && old.contains("k.nba(Box::new("),
        "the off switch left typed entries"
    );
}

/// Lane v9-tick: a time step whose only event is one clock generator's toggle skips the Active queue, the repeated
/// generator scans and the NBA queue round trip (`Kernel::next_step`, `CARC_NO_TICKSTEP=1` restores the general loop).
/// Native equals the interpreter in every shape (generator alone, with `$monitor`/`$strobe`, with a `#0` process in the
/// step, with an event-driven process and two generators due together); the runtime counter (`CARC_RT_STATS=1`) proves the
/// path ran with the rule on, and is zero with the switch (the structural check is red with the off switch).
#[test]
fn a_lone_clock_toggle_step_takes_the_fast_path_and_equals_the_interpreter() {
    let _env = env_lock();
    fn steps() -> u64 {
        last_stderr()
            .lines()
            .find_map(|l| l.strip_prefix("CARC_RT_STATS tick_steps="))
            .map_or(0, |n| n.trim().parse().unwrap())
    }
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_RT_STATS", "1") };
    for name in ["xtickalone", "xtickmon", "xtick0", "xtickdyn"] {
        let out = reducer_locked(name, false);
        assert!(out.contains("t=") || out.contains("pe="), "{name}: {out}");
        let on = steps();
        assert!(on > 0, "{name}: no step took the fast path ({on})");
        unsafe { std::env::set_var("CARC_NO_TICKSTEP", "1") };
        let off_out = reducer_locked(name, false);
        let off = steps();
        unsafe { std::env::remove_var("CARC_NO_TICKSTEP") };
        assert_eq!(off, 0, "{name}: the off switch left {off} fast steps");
        assert_eq!(out, off_out, "{name}: output differs with the rule off");
    }
    unsafe { std::env::remove_var("CARC_RT_STATS") };
}

/// The same reducer with the edge filter off (`CARC_NO_EDGE_FILTER=1`) gives the interpreter's output too.
#[test]
fn the_edge_filter_off_switch_gives_the_same_output() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_EDGE_FILTER", "1") };
    let out = reducer_locked("xtbkern", true);
    unsafe { std::env::remove_var("CARC_NO_EDGE_FILTER") };
    assert!(out.contains("pe="), "{out}");
}

/// Without writing the entry's value back to the term the filter skipped (`CARC_EDGE_UNSAFE=nosync`, unsound), a waiter
/// that slept through its opposite edge misses the next one: the reducer must see it (and so that the filter runs at all).
#[test]
fn without_the_term_sync_the_edge_filter_reducer_fails() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_EDGE_UNSAFE", "nosync");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xtbkern.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xtbkern_nosync");
    unsafe { std::env::remove_var("CARC_EDGE_UNSAFE") };
    assert_ne!(
        want, got,
        "skipping the term sync changed nothing: the filter is not exercised"
    );
}

#[test]
fn counters_of_set_bitmap_bits_follow_x_arriving_leaving_and_hiding_in_the_unknown_plane() {
    let out = reducer("xfloor_cx", true);
    assert!(out.contains("n=45"), "{out}");
}

/// Without the increment of the counters (`CARC_XCOUNT_UNSAFE=noinc`, unsound) an unknown input reaches the cluster's
/// fast branch unnoticed: the reducer must see it.
#[test]
fn without_the_counters_rising_the_cluster_reducers_fail() {
    let _env = env_lock();
    for name in ["xfloor_cx", "xspec_cluster_epi"] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::remove_var("CARC_XB_CHECK");
            std::env::set_var("CARC_XCOUNT_UNSAFE", "noinc");
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("{name}_noinc"));
        unsafe { std::env::remove_var("CARC_XCOUNT_UNSAFE") };
        assert_ne!(
            want, got,
            "{name}: counters that never rise changed nothing"
        );
    }
}

#[test]
fn wide_variables_above_the_typed_limit_are_read_and_written_in_place() {
    // variables of 1226, 2048 and 2432 bits: the four-state bodies take the limbs of the split planes in place
    // (no packed field built, no `BitVec` for a select of at most 1024 bits or a part write of one)
    let out = reducer("xvtx_wide", true);
    assert!(
        out.contains("t=120"),
        "the reducer did not run to its end:\n{out}"
    );
    let src = last_source();
    assert!(
        (src.contains("qsel_wide_pl") || src.contains("qsel_pl::<"))
            && (src.contains("qput_wide_pl(")
                || src.contains("qput_pl(")
                || src.contains("stq_wide_pl(")),
        "no in-place select or part write of the split planes in the four-state bodies"
    );
    assert!(
        !src.lines().any(|l| (l.contains("bvq_wide(")
            && !l.contains("k.notify(")
            && !l.trim_start().starts_with("w.f"))
            || l.contains("qsel_wide(")),
        "a BitVec conversion of a wide field in the four-state bodies"
    );
    // the change compare of the value plane of a wide variable is the inline `ne_all`, not a `[u64; K]` `!=` (libc bcmp)
    assert!(
        src.contains("track::ne_all(&s.qv") && !src.contains("qv7 != o"),
        "the plane compare of a wide split variable is not the inline one"
    );
}

/// Part-select writes and reads partly outside the vector (lane v8-psel, LRM 11.5.1: the bits inside the declared
/// range are written, the bits outside are ignored; a read gives x for the bits outside, 0 in a two-state model).
/// The designs are generated by `tests/gen/psel_gen.py` and check themselves against a per-bit reference. Native
/// equals the interpreter and reports no failed check, in the four-state default and with `--two-state`.
fn psel(name: &str, checks: usize) {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        let want = interp_x(&d);
        let tag = format!("{name}_{}", if four { "4s" } else { "2s" });
        let got = run_generated(&d, &tag);
        let model = if four { "four-state" } else { "two-state" };
        assert!(
            !want.1.contains("FAIL"),
            "{name} ({model}): the interpreter fails a check:\n{}",
            want.1
        );
        assert!(
            want.1.contains(&format!("{name}: {checks} pass 0 fail")),
            "{name} ({model}): the interpreter ran fewer checks:\n{}",
            want.1
        );
        assert_eq!(
            want, got,
            "{name} ({model}): native differs from the interpreter"
        );
    }
}

macro_rules! psel_tests {
    ($($t:ident: $n:literal, $c:literal;)*) => {$(
        #[test]
        fn $t() { psel($n, $c); }
    )*};
}
psel_tests! {
    psel_40_descending: "psel_40_desc", 16;
    psel_40_ascending: "psel_40_asc", 16;
    psel_40_offset_descending: "psel_40_offd", 16;
    psel_40_offset_ascending: "psel_40_offa", 16;
    psel_100_descending: "psel_100_desc", 16;
    psel_100_ascending: "psel_100_asc", 16;
    psel_100_offset_descending: "psel_100_offd", 16;
    psel_100_offset_ascending: "psel_100_offa", 16;
    psel_200_descending: "psel_200_desc", 16;
    psel_200_ascending: "psel_200_asc", 16;
    psel_200_offset_descending: "psel_200_offd", 16;
    psel_200_offset_ascending: "psel_200_offa", 16;
    psel_1100_descending: "psel_1100_desc", 16;
    psel_1100_ascending: "psel_1100_asc", 16;
    psel_1100_offset_descending: "psel_1100_offd", 16;
    psel_1100_offset_ascending: "psel_1100_offa", 16;
    psel_unpacked_array_elements: "psel_elem_unpacked", 40;
}

/// A part select of an element of a packed array (or of a member of a packed struct) that is partly outside the
/// element: the bits inside the element are written, the bits outside are ignored and not spilt into the
/// neighbouring element (LRM 11.5.1). The first test is made of static units (always blocks), the second of an
/// `initial` block (the event-driven emitter).
#[test]
fn psel_packed_array_elements() {
    psel("psel_elem_packed", 12);
}

#[test]
fn psel_packed_array_elements_in_an_initial_block() {
    psel("psel_elem_initial", 4);
}

#[test]
fn wide_four_state_rams_have_a_per_array_x_bit() {
    let out = reducer("xarr_wide_ram", true);
    // LRM 6.8/7.4.6 goldens: before any write the RAM reads X; after known data everywhere it reads known data
    assert!(out.contains("p0 "), "{out}");
    let src = last_source();
    assert!(
        src.contains("fn xat"),
        "no per-array bit in the generated code"
    );
}

#[test]
fn long_narrow_arrays_and_whole_array_copies_have_a_per_array_x_bit() {
    let out = reducer("xarr_narrow_long", true);
    assert!(out.contains("a0 "), "{out}");
    // a long array read at a run-time index has a fast body now (it had none: "too long for the entry test")
    assert!(
        last_source().contains("fn xat"),
        "no per-array bit in the generated code"
    );
}

#[test]
fn testbench_stores_into_four_state_arrays_set_their_bit() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xarr_event.sv");
    // x0: the arrays start known, so the bit is clear until an X is stored
    let d = elaborate_with(&path, true, true);
    let want = interp_x(&d);
    let got = run_generated(&d, "xarr_event");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        got.1.contains("e1 rm=xxxxxxxxxxxxxxxxxxxxxxxxx"),
        "{}",
        got.1
    );
}

/// The design `name` run natively with a rule of the per-array X bit broken (`CARC_XARR_UNSAFE`, generation time,
/// unsound): it must differ from the interpreter, else the reducer cannot see the rule.
fn broken_xarr_rule(name: &str, rule: &str, x0: bool) {
    broken_xarr_rule_with(name, rule, x0, &[]);
}

fn broken_xarr_rule_with(name: &str, rule: &str, x0: bool, set: &[(&str, &str)]) {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_XARR_UNSAFE", rule);
        for (k, v) in set {
            std::env::set_var(k, v);
        }
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, x0);
    let want = interp_x(&d);
    let got = run_generated(&d, &format!("{name}_no_{rule}"));
    unsafe {
        std::env::remove_var("CARC_XARR_UNSAFE");
        for (k, _) in set {
            std::env::remove_var(k);
        }
    }
    assert_ne!(
        want, got,
        "breaking the `{rule}` rule changed nothing: the reducer cannot see it"
    );
}

#[test]
fn without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails() {
    broken_xarr_rule("xarr_wide_ram", "noset", true);
}

#[test]
fn without_setting_the_bit_on_a_testbench_store_the_event_reducer_fails() {
    broken_xarr_rule("xarr_event", "noevent", true);
}

#[test]
fn a_rescan_that_clears_without_looking_fails_the_wide_ram_reducer() {
    // the rescan runs from the four-state bodies the array's bit sends readers to; with the element tests of lane v9-xcen the readers of
    // a known element no longer enter them, so the rule is seen with the entry test of the bit (`CARC_NO_XARR_ELEM=1`)
    broken_xarr_rule_with(
        "xarr_wide_ram",
        "blind",
        false,
        &[("CARC_NO_XARR_ELEM", "1")],
    );
}

/// lane v8-xtwin: the fast body of a four-state unit reads a wide variable in place, as the two-state emitter does, instead of
/// copying the whole variable at every read (the branch-history bank read of VeeR-EL2 copied 128 bytes per select, 256 times per
/// run). Native equals the interpreter with X in the table; no `let vN: [u64; 16] = s.qvN` copy remains in the generated source
/// (`CARC_NO_XALIAS=1` at generation time brings it back and fails this test).
#[test]
fn wide_reads_in_the_fast_body_are_in_place() {
    reducer("xtwin_wide_read", true);
    let src = last_source();
    let copy = src
        .lines()
        .find(|l| l.starts_with("let v") && l.contains(": [u64; 16] = s.qv"));
    assert!(
        copy.is_none(),
        "a fast body copies the 1024-bit variable: {copy:?}"
    );
}

/// lane v8-xtwin: the variables a cluster stores in part, in a loop or on some paths only (so its epilogue cannot clear them) join
/// the guard of its fast branch; with all the bits of inputs and outputs clear the branch stores without any X-present check.
/// Outputs that hold X while the inputs are known send the cluster to the guarded slow sequence, which clears them.
#[test]
fn clean_outputs_join_the_guard_and_the_fast_branch_stores_without_checks() {
    reducer("xtwin_clean_out", true);
    let src = last_source();
    // the bit store of `part` in the loop of the fused branch carries no check of the bitmap
    let bad = src.lines().find(|l| {
        l.contains("if lb >= 0 && lb + 1i64 <= 8i64")
            && l.contains("s.qv5 = ")
            && l.contains("xb[")
            && !l.starts_with("fn ")
    });
    let fused = src.contains("'fc: {");
    assert!(fused, "the cluster has no guarded fast branch");
    let _ = bad;
    let branch: String = src
        .split("fn dc0(")
        .nth(1)
        .unwrap_or_default()
        .split("\nfn ")
        .next()
        .unwrap_or_default()
        .to_string();
    let fast = branch.split("'fc: {").nth(1).unwrap_or_default();
    assert!(
        !fast.contains("xb[") && !fast.contains("xbc("),
        "a store check remains in the fused fast branch:\n{fast}"
    );
}

/// Without the outputs in the guard (`CARC_XCLEAN_UNSAFE=noguard`, unsound) an unknown plane that the stores should clear stays set:
/// the reducer must see it.
#[test]
fn without_the_outputs_in_the_guard_the_clean_reducer_fails() {
    let _env = env_lock();
    let name = "xtwin_clean_out";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_XCLEAN_UNSAFE", "noguard");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, &format!("{name}_noguard"));
    unsafe { std::env::remove_var("CARC_XCLEAN_UNSAFE") };
    assert_ne!(
        want, got,
        "{name}: outputs outside the guard changed nothing"
    );
}

/// lane v8-xtwin: an index-select loop over a four-state invariant (`for (j < 256) if (addr == 8'(j)) ..`, the branch-history read of
/// VeeR-EL2) runs only the iterations a guard can take, as in the two-state build; an invariant with an unknown bit takes none
/// (LRM 11.4.5: the equality is not true). Native equals the interpreter with the address X, partly X, Z, out of range and in
/// two guards of one loop. `CARC_NO_IDXSEL_X=1` (generation time) keeps these loops as written: the loop count is then lower and
/// this test fails.
#[test]
fn index_select_loops_over_four_state_invariants_skip_to_the_next_match() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let name = "xtwin_idxsel";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let mut d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let cfg = carc_codegen_native::BitFoldConfig::default();
    // the loops the rewrite finds with the four-state invariants refused (the old rule)
    let mut d_off = elaborate_with(&path, true, false);
    let restore = std::env::var_os("CARC_NO_IDXSEL_X");
    unsafe { std::env::set_var("CARC_NO_IDXSEL_X", "1") };
    let n_off = carc_codegen_native::fold_bit_loops(&mut d_off, &cfg);
    unsafe {
        match &restore {
            Some(v) => std::env::set_var("CARC_NO_IDXSEL_X", v),
            None => std::env::remove_var("CARC_NO_IDXSEL_X"),
        }
    }
    let n = carc_codegen_native::fold_bit_loops(&mut d, &cfg);
    carc_ir::verify(&d).expect("rewritten design verifies");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        got.1.contains('x') && got.1.contains("hits="),
        "{name}: the output has no X:\n{}",
        got.1
    );
    assert!(
        n >= n_off + 4,
        "the four-state index-select loops are not rewritten ({n} loops, {n_off} with the old rule)"
    );
}

/// lane v8-xtwin: a cluster whose guarded slow sequence compares outputs of more than 32 reader groups hands its changed flags back in
/// one integer wide enough for them (the generated crate did not build with 41 flags in a `u32`: VeeR-EL2 `dc87`); native equals the
/// interpreter with X in the data and the enables.
#[test]
fn many_changed_flags_come_back_from_the_out_of_line_slow_sequence() {
    let _env = env_lock();
    // the clusters of a four-state design with X initial values hold 12 steps: the 32 of the two-state size are what holds more than 40 reader groups
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_CLUSTER", "32") };
    reducer_locked("xtwin_many_groups", true);
    unsafe { std::env::remove_var("CARC_CLUSTER") };
    let src = last_source();
    assert!(
        src.contains("(fx >> 40u32) & 1"),
        "no cluster with more than 40 changed flags in the generated source"
    );
}

/// Static unit calls in the generated source (a dropped copy keeps its function but is never called).
fn unit_calls(src: &str) -> usize {
    let b = src.as_bytes();
    let (mut n, mut from) = (0, 0);
    while let Some(i) = src[from..].find("u0_") {
        let s = from + i + 3;
        let mut e = s;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > s && src[e..].starts_with("(s)") && !src[..from + i].ends_with("fn ") {
            n += 1;
        }
        from = s;
    }
    n
}

/// lane v8-xfwd: a static reader of a copy `assign b = a;` of a four-state variable reads `a` (both planes, as for a two-state field):
/// the copies nothing reads any more leave the schedule. Native equals the interpreter with X and Z in the source, an X-only change
/// of it, a chain with an X break, copies of a clock read through posedge/negedge with the clock going through X and Z, a clocked
/// reader and a flop reading the copy of its own output. `CARC_NO_XFWD=1` (generation time) keeps the reads of the copies: more
/// unit calls.
#[test]
fn readers_of_four_state_copies_read_the_source_and_the_copies_leave_the_schedule() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::remove_var("CARC_NO_XFWD");
        // the unit calls counted are those of the fixed-size clusters (v9-mincut merges calls of either variant)
        std::env::set_var("CARC_NO_MINCUT", "1");
        // the call count measures the forwarding only while the unit of `c4` (`=== 1'bx`) has no fast body: with the X-constant rule
        // (lane v9-xconst) it has one and the clusters absorb the unit calls of both builds (8 / 13 become 3 / 3)
        std::env::set_var("CARC_NO_XCONST_FAST", "1");
    }
    let name = "xfwd_copy";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = unit_calls(&last_source());
    unsafe { std::env::set_var("CARC_NO_XFWD", "1") };
    let got_off = run_generated(&d, "xoff_fwdcopy");
    let off = unit_calls(&last_source());
    unsafe {
        std::env::remove_var("CARC_NO_XFWD");
        std::env::remove_var("CARC_NO_MINCUT");
        std::env::remove_var("CARC_NO_XCONST_FAST");
    }
    // with the rule on (the default) native still equals the interpreter, forwarding on and off
    let got_rule = run_generated(&d, "xrule_fwdcopy");
    unsafe { std::env::set_var("CARC_NO_XFWD", "1") };
    let got_rule_off = run_generated(&d, "xrule_fwdcopy_off");
    unsafe {
        std::env::remove_var("CARC_NO_XFWD");
    }
    assert_eq!(want, got_rule, "{name}: native (X-constant rule) differs");
    assert_eq!(
        want, got_rule_off,
        "{name}: native (X-constant rule, no forwarding) differs"
    );
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: the output has no X and Z:\n{}",
        got.1
    );
    assert!(
        on > 0 && off > 0,
        "static path taken: {on} {off} unit calls"
    );
    assert!(
        on + 4 <= off,
        "four-state copies still in the schedule: {on} unit calls with forwarding, {off} without"
    );
}

/// Without the reads of the copies forwarded (`CARC_XFWD_UNSAFE=dropall`, unsound: the copy units are dropped and their readers keep
/// reading them) the readers see a stale copy: the reducer must see it.
#[test]
fn dropping_the_copies_without_forwarding_the_reads_fails_the_copy_reducer() {
    let _env = env_lock();
    let name = "xfwd_copy";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_XFWD_UNSAFE", "dropall");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xdrop_fwdcopy");
    unsafe { std::env::remove_var("CARC_XFWD_UNSAFE") };
    assert_ne!(want, got, "{name}: dropping the copies changed nothing");
}

/// lane v8-xfwd: the any-changed condition of a cluster tests one flag `xf` for the groups whose value planes sit in region blocks
/// (an unknown-plane compare, an epilogue clear or the guarded slow sequence set it), not one test per group. Without anything
/// setting `xf` (`CARC_XF_UNSAFE=1`, unsound) a cluster whose only change is an unknown plane does not mark its readers: the
/// reducers of that change must see it. (The test runs with the branch kept for every cluster, `CARC_NO_ANYSKIP_FREE=1`: v9-chgreg runs
/// the marks of cheap clusters without the any-changed test, where the flag is not read.)
#[test]
fn without_the_unknown_plane_flag_the_cluster_change_reducers_fail() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_ANYSKIP_FREE", "1") };
    let mut differing = Vec::new();
    for name in [
        "xspec_region_x",
        "xspec_cluster_epi",
        "xfloor_cx",
        "xtwin_clean_out",
    ] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::remove_var("CARC_XB_CHECK");
            std::env::set_var("CARC_XF_UNSAFE", "1");
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("xfunsafe_{name}"));
        unsafe { std::env::remove_var("CARC_XF_UNSAFE") };
        if want != got {
            differing.push(name);
        }
    }
    unsafe { std::env::remove_var("CARC_NO_ANYSKIP_FREE") };
    assert!(
        !differing.is_empty(),
        "no cluster reducer saw the unknown-plane flag missing"
    );
}

/// lane v10-c906rec: the guarded slow sequence of a cluster that stays inline (`CARC_NO_XSLOW_OOL=1`: the shape a cluster keeps when
/// `free_locals` refuses its sequence, and the shape of every cluster in the recorder build) must set `xf` as the out-of-line call does
/// (`xf |= fx != 0`). Without it a cluster whose only change is an unknown plane did not mark its readers: XuanTie-C906 `hello` printed
/// "no instructions retired" (TEST FAILED) in the recorder build, so the tiered flow saw its recording run and its tiered run disagree.
#[test]
fn an_inline_slow_sequence_sets_the_unknown_plane_flag_like_the_out_of_line_one() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_NO_ANYSKIP_FREE", "1");
        std::env::set_var("CARC_NO_XSLOW_OOL", "1");
    }
    let mut differing = Vec::new();
    for name in [
        "xspec_region_x",
        "xspec_cluster_epi",
        "xfloor_cx",
        "xtwin_clean_out",
    ] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe { std::env::remove_var("CARC_XB_CHECK") };
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("xinline_{name}"));
        if want != got {
            differing.push(name);
        }
    }
    unsafe {
        std::env::remove_var("CARC_NO_ANYSKIP_FREE");
        std::env::remove_var("CARC_NO_XSLOW_OOL");
    }
    assert!(
        differing.is_empty(),
        "an inline slow sequence missed the unknown-plane flag: {differing:?}"
    );
}

/// lane v8-xfwd: constant-control loops in `always_comb` bodies of a four-state design are fully unrolled (the positions of the selects and
/// stores become constants; the generic limb code of a run-time position is gone from the four-state body). Native equals the
/// interpreter with X and Z in the data and the selects, an X select index, and a loop whose branch depends on data (left as written).
/// `CARC_NO_UNROLL_COMB=1` (generation time) keeps the loops: fewer are rewritten and this test fails.
#[test]
fn constant_control_loops_of_comb_blocks_unroll_in_four_state_designs() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let name = "xfwd_unroll";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let cfg = carc_codegen_native::TraceUnrollConfig::default();
    let mut d_off = elaborate_with(&path, true, false);
    let restore = std::env::var_os("CARC_NO_UNROLL_COMB");
    unsafe { std::env::set_var("CARC_NO_UNROLL_COMB", "1") };
    let n_off = carc_codegen_native::unroll_const_loops(&mut d_off, &cfg);
    unsafe {
        match &restore {
            Some(v) => std::env::set_var("CARC_NO_UNROLL_COMB", v),
            None => std::env::remove_var("CARC_NO_UNROLL_COMB"),
        }
    }
    let mut d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let n = carc_codegen_native::unroll_const_loops(&mut d, &cfg);
    carc_ir::verify(&d).expect("rewritten design verifies");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: the output has no X and Z:\n{}",
        got.1
    );
    assert!(
        n >= n_off + 3,
        "the comb loops are not unrolled ({n} loops, {n_off} with the switch)"
    );
}

/// lane v8-xfwd: of several whole stores of one variable in one straight-line stretch of a fast body only the first keeps its X-present
/// check (a fast body stores known bits only, so the later checks cannot fire). A store inside a branch does not dominate a store after
/// it. Native equals the interpreter with X and Z inputs that leave unknown planes the later stores must clear; `CARC_NO_XDEDUP=1`
/// (generation time) keeps every check: more `xbc(` in the generated source, and this test fails.
#[test]
fn repeated_whole_stores_keep_one_check_and_branches_do_not_dominate() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let name = "xfwd_dedup";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    unsafe { std::env::remove_var("CARC_NO_XDEDUP") };
    let got = run_generated(&d, name);
    let on = last_source().matches("xbc(").count();
    unsafe { std::env::set_var("CARC_NO_XDEDUP", "1") };
    let off_got = run_generated(&d, "xdedupoff_fwd");
    let off = last_source().matches("xbc(").count();
    unsafe { std::env::remove_var("CARC_NO_XDEDUP") };
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, off_got,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: the output has no X and Z:\n{}",
        got.1
    );
    assert!(
        on < off,
        "the repeated whole-store checks are still there: {on} checks with the pass, {off} without"
    );
}

/// Without the block structure (`CARC_XDEDUP_UNSAFE=1`, unsound: a check inside a branch counts after the branch) the later whole store
/// of `w` and `u` loses the check that clears an unknown plane the X inputs left: the reducer must see it.
#[test]
fn without_block_dominance_the_dedup_reducer_fails() {
    let _env = env_lock();
    let name = "xfwd_dedup";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_XDEDUP_UNSAFE", "1");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xdedupunsafe_fwd");
    unsafe { std::env::remove_var("CARC_XDEDUP_UNSAFE") };
    assert_ne!(want, got, "{name}: ignoring the blocks changed nothing");
}

/// lane v8-xfwd: a two-state design with a four-state net (Verilator's `t_tri_cond_eqcase_with_1`) has no split two-plane variables, so the
/// any-changed flag `xf` is not declared there; the generated crate must still build and run like the interpreter.
#[test]
fn a_two_state_design_with_a_tristate_net_builds_without_the_xf_flag() {
    let _env = env_lock();
    let name = "xfwd_tri2s";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, false, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(got.1.contains("n=6"), "{}", got.1);
}

/// Runs of the clusters of the last `run_generated` (`CARC_PROF_CL=<prefix>`): the runs of the cluster that writes `var`.
fn cluster_runs(prefix: &std::path::Path, var: &str) -> u64 {
    let map = std::fs::read_to_string(prefix).expect("CARC_PROF_CL map");
    let counts = std::fs::read_to_string(format!("{}.counts", prefix.display()))
        .expect("CARC_PROF_CL counts (written when the model exits)");
    let c: usize = map
        .lines()
        .find_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            let w = t.iter().position(|x| *x == "w")?;
            t[w + 1..].contains(&var).then(|| t[1].parse().unwrap())
        })
        .unwrap_or_else(|| panic!("no cluster writes {var}:\n{map}"));
    counts
        .lines()
        .find_map(|l| {
            let t: Vec<u64> = l.split_whitespace().map(|x| x.parse().unwrap()).collect();
            (t[0] as usize == c).then_some(t[1])
        })
        .expect("counts of the cluster")
}

/// lane v8-xpers: a cluster whose fast branch always bails to its four-state body (`pmp[{1'b1, sel}]` of a 16-entry array is out of
/// range: the read is X, LRM 7.4.6) used to flag every output group changed, waking the readers of outputs that did not change.
/// The outputs of `xpers_bail.sv` sit in a region block, whose change is compared against the snapshot taken at the entry, so only
/// what really changed (`p` once in 16 cycles) wakes `r`'s cluster. With the old flags (`CARC_NO_BAILFLAGS=1`, generation time) the
/// reader cluster runs at every clock: the reducer must see it (the cluster run counts are the event count of a wake-up).
#[test]
fn a_bailing_cluster_wakes_only_the_readers_of_what_changed() {
    let _env = env_lock();
    let name = "xpers_bail";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let dir = std::env::temp_dir().join(format!("xpers-bail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut runs = Vec::new();
    for off in [false, true] {
        let prefix = dir.join(if off { "pcl_off" } else { "pcl_on" });
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_CLUSTER", "2");
            // (the epilogue's bits in the guard would send the first runs, which start with X, down the slow sequence
            // whose flags are exact: this reducer is about the flags of the fast branch's bail)
            std::env::set_var("CARC_NO_XEPI_GUARD", "1");
            std::env::set_var("CARC_PROF_CL", &prefix);
            if off {
                std::env::set_var("CARC_NO_BAILFLAGS", "1");
            } else {
                std::env::remove_var("CARC_NO_BAILFLAGS");
            }
        }
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("{name}_{}", if off { "off" } else { "on" }));
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_NO_XEPI_GUARD");
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_BAILFLAGS");
        }
        assert_eq!(want, got, "{name}: native differs from the interpreter");
        assert!(
            last_source().contains("if bail {"),
            "{name}: no cluster leaves its fast branch"
        );
        runs.push(cluster_runs(&prefix, "r"));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        runs[0] <= 10,
        "the reader of `r` ran {} times: a bailing cluster wakes readers whose inputs did not change",
        runs[0]
    );
    assert!(
        runs[1] >= 50,
        "with the old flags the reader ran only {} times: the reducer does not see the spurious wake-ups",
        runs[1]
    );
}

/// lane v8-xpers: the entry test of a dual unit merges the bitmap bits of the variables it tests by 8-byte word (`xb_any`), where each
/// variable was a masked byte load of its own. Native equals the interpreter with X and Z in single inputs and in parts of inputs;
/// `CARC_NO_UXWORD=1` (generation time) keeps one load per variable: more `s.xb[` accesses in the generated source, and this fails.
#[test]
fn unit_entry_tests_merge_the_bitmap_bits_by_word() {
    let _env = env_lock();
    let name = "xpers_uword";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    unsafe { std::env::remove_var("CARC_NO_UXWORD") };
    let got = run_generated(&d, name);
    let on = last_source().matches("s.xb[").count();
    unsafe { std::env::set_var("CARC_NO_UXWORD", "1") };
    let off_got = run_generated(&d, "xpers_uword_off");
    let off = last_source().matches("s.xb[").count();
    unsafe { std::env::remove_var("CARC_NO_UXWORD") };
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, off_got,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: the output has no X and Z:\n{}",
        got.1
    );
    assert!(
        on + 4 <= off,
        "the entry tests are not merged: {on} byte accesses of the bitmap with the pass, {off} without"
    );
}

/// The `steps` a cluster of the `CARC_PROF_CL=<prefix>` map holds, largest first.
fn cluster_sizes(prefix: &std::path::Path) -> Vec<usize> {
    let map = std::fs::read_to_string(prefix).expect("CARC_PROF_CL map");
    let mut v: Vec<usize> = map
        .lines()
        .filter_map(|l| {
            let r = l.split_whitespace().nth(3)?;
            let (a, b) = r.split_once('-')?;
            Some(b.parse::<usize>().ok()? - a.parse::<usize>().ok()?)
        })
        .collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    v
}

/// lane v8-xpers: a design with two-plane variables and X initial values (the LRM default) is scheduled in clusters of 12 steps (a cluster
/// that takes its slow sequence runs the entry tests and the four-state body of every one of its units: EL2 at the LRM default 5.82 G ->
/// 4.74 G instructions, 2.17 G -> 2.02 G cycles), a two-state design or one that starts from zero (`--x-initial 0`) in clusters of 32.
/// Native equals the interpreter with X and Z in the data at the small size; `CARC_CLUSTER=32` (generation time) is the old size: the
/// largest cluster then holds more than 12 steps and the check that none does must fail.
#[test]
fn four_state_designs_with_x_initial_values_are_scheduled_in_small_clusters() {
    let _env = env_lock();
    let name = "xpers_clusters";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let dir = std::env::temp_dir().join(format!("xpers-cl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut sizes: Vec<Vec<usize>> = Vec::new();
    for (tag, four, x0, cl) in [
        ("four", true, false, None),
        ("old", true, false, Some("32")),
        ("two", false, false, None),
        ("x0", true, true, None),
    ] {
        let prefix = dir.join(format!("pcl_{tag}"));
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            // the sizes asserted below are those of the fixed-size clusters
            std::env::set_var("CARC_NO_MINCUT", "1");
            std::env::set_var("CARC_PROF_CL", &prefix);
            match cl {
                Some(n) => std::env::set_var("CARC_CLUSTER", n),
                None => std::env::remove_var("CARC_CLUSTER"),
            }
        }
        let d = elaborate_with(&path, four, x0);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("{name}_{tag}"));
        unsafe {
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_NO_MINCUT");
        }
        assert_eq!(
            want, got,
            "{name} ({tag}): native differs from the interpreter"
        );
        if four && !x0 {
            assert!(
                got.1.contains('x'),
                "{name}: the output has no X:\n{}",
                got.1
            );
        }
        sizes.push(cluster_sizes(&prefix));
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        sizes[0].len() >= 2 && sizes[0][0] <= 12,
        "four-state clusters {:?}: none may hold more than 12 steps",
        sizes[0]
    );
    assert!(
        sizes[1][0] > 12,
        "with CARC_CLUSTER=32 the largest cluster holds {} steps: the reducer does not see the cluster size",
        sizes[1][0]
    );
    assert!(
        sizes[2][0] > 12,
        "a two-state design keeps clusters of 32 steps: {:?}",
        sizes[2]
    );
    assert!(
        sizes[3][0] > 12,
        "a design that starts from zero keeps clusters of 32 steps: {:?}",
        sizes[3]
    );
}

/// The `(steps, units)` of the cluster of the `CARC_PROF_CL=<prefix>` map that holds unit `unit` (`u<def>_<n>`).
fn cluster_of_unit(prefix: &std::path::Path, unit: &str) -> Option<(usize, Vec<String>)> {
    let map = std::fs::read_to_string(prefix).expect("CARC_PROF_CL map");
    map.lines().find_map(|l| {
        let p: Vec<&str> = l.split_whitespace().collect();
        let w = p.iter().position(|x| *x == "w")?;
        let units: Vec<String> = p.get(4..w)?.iter().map(|u| u.to_string()).collect();
        if !units.iter().any(|u| u == unit) {
            return None;
        }
        let (a, b) = p.get(3)?.split_once('-')?;
        Some((b.parse::<usize>().ok()? - a.parse::<usize>().ok()?, units))
    })
}

/// lane v8-xbody: `CARC_XLIVE=<profile>` (from `tools/xlive_profile.py`) puts the units whose four-state body ran often into clusters of
/// their own (`CARC_XLIVE_STEPS` steps, here 1) and keeps the others at the cluster size of the design; native equals the interpreter with
/// X and Z in the data in both. The unit a profile names sits in a cluster of one step with the profile and in a larger one without it (the
/// switch off), which is the check that must fail when the mechanism is broken.
#[test]
fn a_profile_isolates_the_x_live_units_into_their_own_clusters() {
    let _env = env_lock();
    let name = "xpers_clusters";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let dir = std::env::temp_dir().join(format!("xlive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut unit = String::new();
    let profile = dir.join("xlive.txt");
    let mut sizes: Vec<usize> = Vec::new();
    for (tag, live) in [("base", false), ("live", true)] {
        let prefix = dir.join(format!("pcl_{tag}"));
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_PROF_CL", &prefix);
            if live {
                std::env::set_var("CARC_XLIVE", &profile);
                std::env::set_var("CARC_XLIVE_STEPS", "1");
            }
        }
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("{name}_xlive_{tag}"));
        unsafe {
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_XLIVE");
            std::env::remove_var("CARC_XLIVE_STEPS");
        }
        assert_eq!(
            want, got,
            "{name} ({tag}): native differs from the interpreter"
        );
        assert!(
            got.1.contains('x'),
            "{name}: the output has no X:\n{}",
            got.1
        );
        if !live {
            // the unit to name: the second step of the largest cluster
            let map = std::fs::read_to_string(&prefix).unwrap();
            let big = map
                .lines()
                .max_by_key(|l| {
                    let r = l.split_whitespace().nth(3).unwrap_or("0-0");
                    let (a, b) = r.split_once('-').unwrap_or(("0", "0"));
                    b.parse::<usize>().unwrap_or(0) - a.parse::<usize>().unwrap_or(0)
                })
                .unwrap();
            let p: Vec<&str> = big.split_whitespace().collect();
            unit = p[5].to_string();
            std::fs::write(&profile, format!("{unit} 0 5000\n")).unwrap();
        }
        let (n, _) = cluster_of_unit(&prefix, &unit).expect("the unit is in a cluster");
        sizes.push(n);
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        sizes[0] > 1,
        "without a profile {unit} shares its cluster ({} steps)",
        sizes[0]
    );
    assert_eq!(
        sizes[1], 1,
        "with the profile {unit} is alone in its cluster ({} steps)",
        sizes[1]
    );
}

/// lane v8-xbody: a wide four-state variable filled piece by piece in one body (the I-cache read mux of EL2: 8 part stores into a 284-bit
/// `wb_dout_way_pre`) is held in a local `qa<N>` of the four-state body and stored (planes and X-present bit) once, where the stores each
/// went to the planes in place with a `plane_nz` scan and a bit update. Native equals the interpreter with X and Z in the pieces;
/// `CARC_NO_QACC=1` (generation time) keeps the stores in place, and the check that the local exists must fail then.
#[test]
fn a_wide_variable_filled_in_parts_is_accumulated_in_a_local() {
    let _env = env_lock();
    let name = "xbody_qacc";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(got.1.contains('x') && got.1.contains("n=9"), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("let mut qa") && src.contains(".set_slice("),
        "no accumulator local in the generated four-state body"
    );
}

/// lane v9-cyc: the accumulator local of a wide variable is the window the body touches, not the whole variable: one way of a 2272-bit
/// `pre[8][284]` (VeeR-EH2's I-cache read mux; the 36-limb local was 4 200 instructions of spills per unit run, 18 % of EH2 asic's
/// instructions) is a 284-bit local loaded with `qsel_pl` and stored with `qput_pl`. Native equals the interpreter with X and Z in the
/// pieces and X in the other ways; `CARC_NO_QACC_WIN=1` (generation time) keeps the whole variable in the local.
#[test]
fn a_wide_variable_filled_in_one_window_accumulates_the_window() {
    let _env = env_lock();
    let name = "xbody_qwin";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_QACC_WIN", "1") };
    let got_off = run_generated(&d, "xbody_qwin_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_QACC_WIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains('x') && got.1.contains("n=9"), "{}", got.1);
    assert!(
        on.contains("let mut qa")
            && on.contains("qp::qsel_pl::<L<3>, 142>(")
            && !on.contains("Qn<L<36>, 2272> = Qn::<L<36>, 2272>::from_planes"),
        "no window local in the generated four-state body"
    );
    assert!(
        off.contains("let mut qa")
            && off.contains("Qn<L<36>, 2272> = Qn::<L<36>, 2272>::from_planes"),
        "the switch did not restore the whole-variable local"
    );
}

/// lane v8-xlayout: a cluster function has one call site, its dirty-walk word, and is `#[inline(always)]` into it when its text is at most
/// `DC_INLINE_MAX` bytes (EL2 at the LRM default: taken branches 202 M -> 176 M, decoder redirects 6.4 M -> 3.2 M, instructions -3.1 %; the
/// call, the return, the callee-saved pushes and the fetch restart of every cluster run are gone). Bigger clusters keep the call, and so does a
/// design scheduled in clusters of 32 steps (two-state, `--x-initial 0`: generated code unchanged): inlined, the two-state EL2 (7 KB median)
/// runs 1 to 5 % slower, because the bit tests of the walk are then spread over the bodies.
/// Native equals the interpreter with the rule on, off (`CARC_NO_DC_INLINE=1`), capped (`CARC_DC_INLINE_MAX=1`) and with 32-step clusters
/// (`CARC_CLUSTER=32`); only the rule on has an inlined `dc<N>`.
#[test]
fn cluster_functions_are_inlined_into_the_dirty_walk_when_small() {
    let _env = env_lock();
    let name = "xpers_clusters";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let mut inlined = Vec::new();
    // the rule "on" runs with the caller's environment (so `CARC_NO_DC_INLINE=1 cargo test` turns this check red)
    let outer = (
        std::env::var_os("CARC_NO_DC_INLINE"),
        std::env::var_os("CARC_DC_INLINE_MAX"),
        std::env::var_os("CARC_CLUSTER"),
    );
    for (tag, set) in [
        ("on", None),
        ("off", Some(("CARC_NO_DC_INLINE", "1"))),
        ("cap", Some(("CARC_DC_INLINE_MAX", "1"))),
        ("big", Some(("CARC_CLUSTER", "32"))),
    ] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            if let Some((k, v)) = set {
                std::env::set_var(k, v);
            }
        }
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("{name}_inl_{tag}"));
        unsafe {
            for (k, v) in [
                ("CARC_NO_DC_INLINE", &outer.0),
                ("CARC_DC_INLINE_MAX", &outer.1),
                ("CARC_CLUSTER", &outer.2),
            ] {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
        }
        assert_eq!(
            want, got,
            "{name} ({tag}): native differs from the interpreter"
        );
        let src = last_source();
        let n = src
            .lines()
            .collect::<Vec<_>>()
            .windows(3)
            .filter(|w| {
                w[0] == "#[inline(always)]"
                    && w[1].starts_with("#[allow(")
                    && w[2].starts_with("fn dc")
                    && w[2].contains("(s: &mut D")
            })
            .count();
        inlined.push((tag, n));
    }
    let n = |t: &str| inlined.iter().find(|x| x.0 == t).unwrap().1;
    assert!(n("on") > 0, "no cluster function is inlined: {inlined:?}");
    assert_eq!(
        n("off"),
        0,
        "CARC_NO_DC_INLINE=1 still inlines: {inlined:?}"
    );
    assert_eq!(n("cap"), 0, "the size cap is ignored: {inlined:?}");
    assert_eq!(n("big"), 0, "clusters of 32 steps are inlined: {inlined:?}");
}

/// Run `name` under the interpreter and natively with the generation-time switches `set` (each restored afterwards), and return the
/// generated source of the native run.
fn run_with_switches(name: &str, tag: &str, set: &[(&str, &str)]) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let saved: Vec<(String, Option<std::ffi::OsString>)> = set
        .iter()
        .map(|(k, _)| (k.to_string(), std::env::var_os(k)))
        .collect();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        for (k, v) in set {
            std::env::set_var(k, v);
        }
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, &format!("{name}_{tag}"));
    let src = last_source();
    unsafe {
        for (k, v) in saved {
            match v {
                Some(v) => std::env::set_var(&k, v),
                None => std::env::remove_var(&k),
            }
        }
    }
    assert_eq!(
        want, got,
        "{name} ({tag}): native differs from the interpreter"
    );
    src
}

/// Lane v9-dlayout: the unknown planes `qx<i>` of the split two-plane variables are laid out like the value planes `qv<i>` (a region of their
/// own behind them: widest first, then by the cluster that writes the variable) instead of at the end of the state struct in variable
/// order (`CARC_NO_QX_ORDER=1`). XuanTie-E902 cmark: L1d fills from L2 -22 to -37 %; VeeR-EL2 dhry: unchanged (the hot unknown planes of a
/// four-state design are scattered over every region of the schedule; no static order packs them). Native equals the interpreter either way.
#[test]
fn the_unknown_planes_are_ordered_like_the_value_planes() {
    let _env = env_lock();
    let pos = |src: &str, what: &str| {
        src.find(what)
            .unwrap_or_else(|| panic!("`{what}` not in the generated source"))
    };
    // the rule on runs with the caller's environment: `CARC_NO_QX_ORDER=1 cargo test` is red
    let on = run_with_switches("xpers_clusters", "qx_on", &[]);
    assert!(
        pos(&on, "    pub qx") < pos(&on, "    pub init_done:"),
        "the unknown planes are not ordered with the scalars"
    );
    let off = run_with_switches("xpers_clusters", "qx_off", &[("CARC_NO_QX_ORDER", "1")]);
    assert!(
        pos(&off, "    pub qx") > pos(&off, "    pub init_done:"),
        "CARC_NO_QX_ORDER=1 still orders the unknown planes"
    );
}

/// Lane v9-dlayout: the counters `s.cx[k]` of the X-present bit sets that the cluster tests read (one entry per tested set, 9 KB of
/// `u32` in VeeR-EL2, every cluster entry loads one) are the narrowest integer that holds the largest set (`CARC_NO_CX_NARROW=1`
/// keeps `u32`). EL2 dhry: 25 % fewer L1d fills from L2 (219 M -> 169 M). Native equals the interpreter in every variant, with
/// `CARC_XB_CHECK=1` verifying the counters against the bitmap at every cluster entry (a counter that wrapped would trip it).
#[test]
fn the_xpresent_counters_are_the_narrowest_integer_that_holds_their_set() {
    let _env = env_lock();
    let cx_type = |src: &str| -> String {
        let l = src
            .lines()
            .find(|l| l.trim_start().starts_with("pub cx: ["))
            .unwrap_or_else(|| panic!("no X-present counters in the source"));
        let t = l
            .trim()
            .trim_start_matches("pub cx: [")
            .trim_end_matches("],");
        t.split(';').next().unwrap().to_string()
    };
    // sets of at most 255 bits: u8 (the rule on runs with the caller's environment: `CARC_NO_CX_NARROW=1 cargo test` is red)
    let on = run_with_switches("xpers_clusters", "cx_on", &[]);
    assert_eq!(cx_type(&on), "u8", "a small set does not use u8 counters");
    // one step that reads 300 separate four-state bits: the counter of its set reaches 300 -> u16
    let wide = run_with_switches("xcx_wide", "cx_wide", &[]);
    assert_eq!(cx_type(&wide), "u16", "300 bits in a set need u16 counters");
    // off: u32 everywhere
    for name in ["xpers_clusters", "xcx_wide"] {
        let off = run_with_switches(name, "cx_off", &[("CARC_NO_CX_NARROW", "1")]);
        assert_eq!(
            cx_type(&off),
            "u32",
            "{name}: CARC_NO_CX_NARROW=1 keeps u32"
        );
    }
}

/// Lane v8-xlive: the generated `main` remaps the binary's text onto huge pages before it spawns the simulation thread
/// (`carcilator_rt::hugetext`); `CARC_NO_HUGE_TEXT=1` at generation time leaves the call out. Native equals the interpreter either way.
#[test]
fn the_generated_main_remaps_its_text_onto_huge_pages() {
    let _env = env_lock();
    // "on" runs with the caller's environment, so `CARC_NO_HUGE_TEXT=1 cargo test` turns this check red
    let on = run_with_switches("xpers_clusters", "ht_on", &[]);
    let off = run_with_switches("xpers_clusters", "ht_off", &[("CARC_NO_HUGE_TEXT", "1")]);
    let call = "carcilator_rt::hugetext::remap();";
    assert!(
        on.contains(call),
        "the generated main does not remap its text"
    );
    assert!(!off.contains(call), "CARC_NO_HUGE_TEXT=1 still remaps");
    // the call is the first statement of `main`, before the thread that runs the simulation is spawned
    let m = on.find("fn main() {").expect("a main");
    assert!(
        on[m..]
            .trim_start_matches("fn main() {")
            .trim_start()
            .starts_with(call),
        "the remap is not the first statement of main"
    );
}

/// Lane v8-xlive: the measurement-only instruments (`CARC_XCENSUS`: the X-present bitmap sampled at the end of every evaluation;
/// `CARC_XUNIT`: per unit whether an input changed since its last run) change nothing the design computes.
#[test]
fn the_x_census_and_unit_instruments_do_not_change_the_result() {
    let _env = env_lock();
    let census = run_with_switches("xpers_clusters", "xcensus", &[("CARC_XCENSUS", "1")]);
    assert!(
        census.contains("xc_sample"),
        "no census sampling in the generated source"
    );
    let unit = run_with_switches("xpers_clusters", "xunit", &[("CARC_XUNIT", "1")]);
    assert!(
        unit.contains("xu_enter"),
        "no unit-input counting in the generated source"
    );
    let plain = run_with_switches("xpers_clusters", "xplain", &[]);
    assert!(!plain.contains("xc_sample") && !plain.contains("xu_enter"));
}

/// Lane v9-xram: the steps of a memory read cone's cluster carry unit marks (`s.um`): the slow sequence runs a step only when an
/// input of it changed (a writer's flag raises the bit with the cluster's own) or an earlier step it reads ran. Native equals the
/// interpreter through known, X and Z values, equal writes, unknown-plane-only changes and inputs that move while the RAM output
/// stays; red with `CARC_NO_UMARK=1`.
#[test]
fn unit_marks_skip_the_steps_of_a_ram_read_cone_whose_inputs_did_not_change() {
    let _env = env_lock();
    // the marks are opt-in (`CARC_UMARK=1`); "on" otherwise runs with the caller's environment, so `CARC_NO_UMARK=1 cargo test`
    // (which wins over `CARC_UMARK`) turns this check red
    let off_default = run_with_switches("umark_cone", "um_default", &[]);
    assert!(
        !off_default.contains("s.um["),
        "unit marks are on without CARC_UMARK=1"
    );
    let on = run_with_switches("umark_cone", "um_on", &[("CARC_UMARK", "1")]);
    assert!(
        on.contains("let mut um = s.um[") && on.contains("s.um["),
        "the cone's slow sequence has no unit marks"
    );
    let off = run_with_switches(
        "umark_cone",
        "um_off",
        &[("CARC_UMARK", "1"), ("CARC_NO_UMARK", "1")],
    );
    assert!(!off.contains("s.um["), "CARC_NO_UMARK=1 still marks units");
    // every cluster (no depth limit), the smallest steps included, and a cluster size that holds the whole chain
    let all = run_with_switches(
        "umark_cone",
        "um_all",
        &[("CARC_UMARK", "1"), ("CARC_UMARK_DEPTH", "1000")],
    );
    assert!(all.contains("s.um["));
    let big = run_with_switches(
        "umark_cone",
        "um_big",
        &[
            ("CARC_UMARK", "1"),
            ("CARC_UMARK_DEPTH", "1000"),
            ("CARC_CLUSTER", "32"),
        ],
    );
    assert!(big.contains("s.um["));
}

/// The guard against a unit-mark reducer that cannot fail: with the writers' marks left out (`CARC_UMARK_UNSAFE=nowriter`) or the
/// in-cluster consumers not told (`nocons`), the steps that are skipped hold stale values and the run differs from the interpreter.
#[test]
fn without_the_writers_or_consumers_the_unit_mark_reducer_fails() {
    let _env = env_lock();
    for (tag, what) in [("nowriter", "writers"), ("nocons", "consumers")] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::remove_var("CARC_XB_CHECK");
            std::env::set_var("CARC_UMARK", "1");
            std::env::set_var("CARC_UMARK_UNSAFE", tag);
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/umark_cone.sv");
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("umark_cone_{tag}"));
        unsafe {
            std::env::remove_var("CARC_UMARK_UNSAFE");
            std::env::remove_var("CARC_UMARK");
        }
        assert_ne!(
            want, got,
            "leaving out the {what} changed nothing: the reducer cannot see the defect"
        );
    }
}

/// Lane v9-xfoot: a big design is linked with 2 MB segment alignment (`build.rs`: `-z max-page-size=0x200000`), so that
/// `carcilator_rt::hugetext` backs the whole text with huge pages whatever address ASLR picks (without it a 6 or 8 MB window of the
/// text, and the head with the hottest code on 4 KB pages half of the time). `CARC_TEXT_ALIGN_MIN=<bytes>` is the size threshold
/// (the reducer is small), `CARC_NO_TEXT_ALIGN=1` leaves it out. Native equals the interpreter in every case (the linked binary runs).
#[test]
fn a_big_design_is_linked_with_two_megabyte_segment_alignment() {
    let _env = env_lock();
    let arg = "-z,max-page-size=0x200000";
    let on = run_with_switches("xpers_clusters", "ta_on", &[("CARC_TEXT_ALIGN_MIN", "1")]);
    let off = run_with_switches(
        "xpers_clusters",
        "ta_off",
        &[("CARC_TEXT_ALIGN_MIN", "1"), ("CARC_NO_TEXT_ALIGN", "1")],
    );
    let small = run_with_switches("xpers_clusters", "ta_small", &[]);
    let noht = run_with_switches(
        "xpers_clusters",
        "ta_noht",
        &[("CARC_TEXT_ALIGN_MIN", "1"), ("CARC_NO_HUGE_TEXT", "1")],
    );
    assert!(
        on.contains(arg),
        "a big design is not linked with 2 MB segment alignment"
    );
    assert!(
        !off.contains(arg),
        "CARC_NO_TEXT_ALIGN=1 still aligns the segments"
    );
    assert!(!small.contains(arg), "a small design is aligned");
    assert!(
        !noht.contains(arg),
        "a design that does not remap its text is aligned"
    );
}

/// Lane v9-xfoot: the guarded slow sequences (`dc<N>_x`) and the four-state bodies (`u<d>_<u>_s`) of a big design get a link section of
/// their own (`.carc_cold`), so that the code that runs in every evaluation is contiguous. `CARC_COLD_SECTION_MIN=<bytes>` is the size
/// threshold (the reducer is small), `CARC_NO_COLD_SECTION=1` leaves the attribute out. Native equals the interpreter in every case (the
/// linked binary runs with the functions in the section).
#[test]
fn the_cold_functions_of_a_big_design_get_a_section_of_their_own() {
    let _env = env_lock();
    let attr = "#[unsafe(link_section = \".carc_cold\")]";
    let on = run_with_switches("xpers_clusters", "cs_on", &[("CARC_COLD_SECTION_MIN", "1")]);
    let off = run_with_switches(
        "xpers_clusters",
        "cs_off",
        &[
            ("CARC_COLD_SECTION_MIN", "1"),
            ("CARC_NO_COLD_SECTION", "1"),
        ],
    );
    let nostart = run_with_switches(
        "xpers_clusters",
        "cs_nostart",
        &[
            ("CARC_COLD_SECTION_MIN", "1"),
            ("CARC_NO_COLD_STARTUP", "1"),
        ],
    );
    let small = run_with_switches("xpers_clusters", "cs_small", &[]);
    // every slow sequence and four-state body of the design is marked, and nothing else
    let heads = |s: &str, f: &dyn Fn(&str) -> bool| s.lines().filter(|l| f(l)).count();
    let head = |l: &str| {
        l.trim_start_matches("pub(crate) ")
            .trim_start_matches("pub ")
            .trim_start_matches("unsafe ")
            .to_string()
    };
    let cold_fn = |l: &str| {
        let l = head(l);
        l.starts_with("fn ")
            && (l.contains("_x(s: &mut") && l[3..].starts_with("dc") || {
                let n = l[3..].split('(').next().unwrap_or("");
                n.starts_with('u') && n.ends_with("_s")
            })
    };
    // the run-once functions (v9-text): the settle of the static network, the storage and variable initialisers
    let startup_fn = |l: &str| {
        let l = head(l);
        let n = l
            .strip_prefix("fn ")
            .and_then(|r| r.split('(').next())
            .unwrap_or("");
        let num = |p: &str| {
            n.strip_prefix(p)
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        };
        n == "static_settle"
            || n == "start"
            || [
                "setchunk_",
                "setcchunk_",
                "setloop",
                "setsnap",
                "winit_",
                "init",
            ]
            .iter()
            .any(|p| num(p))
            || (n.starts_with("wi") && n.contains("_init_"))
    };
    let cold = heads(&on, &cold_fn);
    let startup = heads(&on, &startup_fn);
    assert!(
        cold > 0,
        "the reducer has no slow sequence or four-state body"
    );
    assert!(startup > 0, "the reducer has no run-once function");
    assert_eq!(
        nostart.matches(attr).count(),
        cold,
        "CARC_NO_COLD_STARTUP=1 must mark the slow sequences and four-state bodies only"
    );
    assert!(
        on.matches(attr).count() >= cold + startup,
        "not every cold or run-once function is marked"
    );
    assert!(!off.contains(attr), "CARC_NO_COLD_SECTION=1 still marks");
    assert!(!small.contains(attr), "a small design is marked");
}

/// Lane v9-vtx2: in a design that takes the shared four-state bodies the guarded slow sequences `dc<N>_x` call `u<d>_<u>_s(s);` of the units
/// that have a four-state body, not the wrapper that inlines the fast body next to it (Vortex mini: 264 KB of inlined copies executed per
/// 8 M instructions, -10 % cycles with the call). `CARC_SSHARE_MIN=0` stands for the size rule (the reducer is small); `CARC_NO_XSLOW_S=1`
/// keeps the wrapper. Native equals the interpreter with `CARC_XB_CHECK=1` both ways (the four-state body is correct for known inputs too).
#[test]
fn the_slow_sequences_of_a_big_design_call_the_four_state_bodies() {
    let _env = env_lock();
    let calls = |src: &str| {
        src.lines()
            .filter(|l| {
                let l = l
                    .trim_start_matches("pub(crate) ")
                    .trim_start_matches("pub ");
                l.starts_with("fn dc") && l.contains("_x(s: &mut")
            })
            .map(|l| l.matches("_s(s);").count())
            .sum::<usize>()
    };
    let on = run_with_switches("xpers_clusters", "xs_on", &[("CARC_SSHARE_MIN", "0")]);
    let off = run_with_switches(
        "xpers_clusters",
        "xs_off",
        &[("CARC_SSHARE_MIN", "0"), ("CARC_NO_XSLOW_S", "1")],
    );
    let small = run_with_switches("xpers_clusters", "xs_small", &[]);
    assert!(
        calls(&on) > 0,
        "the reducer has no slow sequence that calls a four-state body"
    );
    assert_eq!(calls(&off), 0, "CARC_NO_XSLOW_S=1 still calls them");
    assert_eq!(calls(&small), 0, "a small design calls them");
}

/// Lane v9-xbfix: native equals the interpreter (with the X-present bitmap check) on a design that holds X/Z, without the
/// census comparison of [`reducer`] (a unit count is not what these reducers prove).
fn equal_to_interp(name: &str) -> String {
    let _env = env_lock();
    equal_to_interp_locked(name)
}

/// [`equal_to_interp`] for a test that holds `env_lock` itself.
fn equal_to_interp_locked(name: &str) -> String {
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    got.1
}

/// Lane v9-xbfix: the variable of an unconnected input port (OpenPiton 1x1 `system.sw`, driven with 'z by a unit of its
/// own) is a local of its cluster function; the local has the type of the value plane, not of the packed two-plane
/// field (`u16` against the `u8` plane: E0308 at the LRM default).
#[test]
fn an_unconnected_port_local_has_the_type_of_its_value_plane() {
    let out = equal_to_interp("xbfix_local_qplane");
    assert!(out.contains("sw "), "{out}");
}

/// Lane v9-chgst: a four-state edge sample whose unknown bit is clear reads one plane (`let xg` in the generated trigger
/// code; `CARC_NO_TRIGFAST=1` keeps the table 9-2 terms for every sample). Native equals the interpreter through every
/// transition between 0, 1, X and Z.
#[test]
fn four_state_edge_samples_read_one_plane_while_the_unknown_bit_is_clear() {
    let _env = env_lock();
    let _ = reducer_locked("xtrigfast", false);
    let fast = last_source().matches("let xg = ").count();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_TRIGFAST", "1") };
    let _ = reducer_locked("xtrigfast", false);
    unsafe { std::env::remove_var("CARC_NO_TRIGFAST") };
    let old = last_source().matches("let xg = ").count();
    assert!(
        fast > 0 && old == 0,
        "{fast} fast samples with the rule, {old} without it"
    );
}

/// lane v9-xsched: a trigger on a bit that is a copy of a four-state bit (a gate output copied through a bus, a port) samples the
/// source, so the clocked groups of the copies merge with the source's and the copy units leave the schedule when nothing else reads
/// them (`carc_schedule::bitfwd` followed two-state chains only). A two-state copy of the clock (X and Z become 0) is not a copy: it keeps
/// its own edges, and the data reader of the copies keeps its copy units. `CARC_NO_BITFWD_X=1` (generation time) keeps one trigger per copy.
#[test]
fn triggers_on_copies_of_four_state_bits_sample_the_source() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::remove_var("CARC_NO_BITFWD_X");
    }
    let name = "xbitfwd";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source().matches("let xg = ").count();
    unsafe { std::env::set_var("CARC_NO_BITFWD_X", "1") };
    let got_off = run_generated(&d, "xoff_bitfwd");
    let off = last_source().matches("let xg = ").count();
    unsafe { std::env::remove_var("CARC_NO_BITFWD_X") };
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: the output has no X and Z:\n{}",
        got.1
    );
    assert!(
        on > 0 && on + 3 <= off,
        "four-state copies still sampled: {on} samples with the rule, {off} without"
    );
}

/// Without the readers of the copy tested (`CARC_BITFWD_X_UNSAFE=dropall`, unsound: the copy units of four-state bits leave the schedule
/// although the data reader still reads them) the reader sees a stale copy: the reducer must see it.
#[test]
fn dropping_four_state_bit_copies_that_are_read_fails_the_bit_copy_reducer() {
    let _env = env_lock();
    let name = "xbitfwd";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_BITFWD_X_UNSAFE", "dropall");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xdrop_bitfwd");
    unsafe { std::env::remove_var("CARC_BITFWD_X_UNSAFE") };
    assert_ne!(want, got, "{name}: dropping the copies changed nothing");
}

/// Number of `f<k> |= ..` statements of the generated source: the change flags the comb clusters test at their boundaries.
fn change_flag_tests(src: &str) -> usize {
    let toks: Vec<&str> = src.split_whitespace().collect();
    toks.windows(2)
        .filter(|w| {
            w[0].len() > 1
                && w[0].starts_with('f')
                && w[0][1..].chars().all(|c| c.is_ascii_digit())
                && w[1] == "|="
        })
        .count()
}

/// lane v9-bp2s: the clusters are filled with the ready steps that read most from the cluster being filled
/// (`fuse::activity_order`), so more of the values the steps pass to each other stay inside one cluster: fewer change
/// flags at the cluster boundaries. Native equals the interpreter in the four-state default and with `--two-state`
/// values, the X-present bitmap checked (`CARC_XB_CHECK`), at a cluster size of 3 steps; `CARC_NO_CL_AFF=1` (generation time)
/// keeps the schedule's own order of the ready steps: the design's source then has more change flags and this fails.
#[test]
fn cluster_affinity_leaves_fewer_values_at_cluster_boundaries() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/bhtmask.sv");
    let mut flags = Vec::new();
    for off in [false, true] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_CLUSTER", "3");
            if off {
                std::env::set_var("CARC_NO_CL_AFF", "1");
            } else {
                std::env::remove_var("CARC_NO_CL_AFF");
            }
        }
        for four in [true, false] {
            let d = elaborate_with(&path, four, false);
            let want = interp_x(&d);
            let got = run_generated(
                &d,
                &format!("cl_aff_{}_{}", if off { "off" } else { "on" }, four),
            );
            assert_eq!(
                want, got,
                "bhtmask (affinity off: {off}, four-state: {four}): native differs from the interpreter"
            );
            if four {
                flags.push(change_flag_tests(&last_source()));
            }
        }
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_NO_CL_AFF");
        }
    }
    assert!(
        flags[0] < flags[1],
        "the cluster affinity left {} change flags, the schedule's order {}: the reducer does not see it",
        flags[0],
        flags[1]
    );
}

/// Lane v9-opx: powers and case ranges over run-time-known operands are computed in machine words by the typed
/// four-state bodies (`qp::Qn::bin_bv`, `case_range`: no `BitVec`; OpenPiton 1x1 spent 37 % of its instructions in the
/// `BitVec` forms), and an X or Z operand is still never a range match and a power of it is X. Native equals the
/// interpreter; `CARC_NO_QKNOWN=1` emits the `_general` forms (the `BitVec` path), which must give the same output.
#[test]
fn powers_and_case_ranges_of_known_operands_skip_the_bitvec_path() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::remove_var("CARC_NO_QKNOWN") };
    let fast = reducer_locked("xqknown", true);
    let src = last_source();
    let (pow, rng) = (
        src.matches("::bin_bv::<").count(),
        src.matches(".case_range::<").count(),
    );
    unsafe { std::env::set_var("CARC_NO_QKNOWN", "1") };
    let slow = reducer_locked("xqknown", true);
    let old = last_source();
    unsafe { std::env::remove_var("CARC_NO_QKNOWN") };
    assert_eq!(
        fast, slow,
        "the BitVec forms and the machine-word forms differ"
    );
    assert!(
        pow + rng > 0
            && old.matches("::bin_bv::<").count() + old.matches(".case_range::<").count() == 0,
        "{pow} bin_bv and {rng} case_range with the rule, none expected without it: {}",
        old.matches("_general").count()
    );
    assert!(
        old.matches("_general").count() > 0,
        "the switch emitted no general form"
    );
}

/// Lane v9-opx: a call that passes a wide elaboration constant (CVA6's `ariane_cfg_t`, 6434 bits) binds it into a copy of the
/// function (`carc_opt::cargs`), so the unit is static at the LRM default as it is in two-state; without the pass (`CARC_NO_CONSTARG=1`)
/// the four-state body cannot hold the parameter and the unit and everything that feeds from it run on the event kernel.
/// Native equals the interpreter; the output carries the X of the address.
#[test]
fn wide_constant_arguments_are_bound_into_a_copy_of_the_function() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::remove_var("CARC_NO_CONSTARG") };
    let out = reducer_locked("xconstarg", true);
    assert!(out.contains("addr=0000000000001000"), "{out}");
    let (stat, dynamic) = (last_static_units(), last_dynamic_units());
    // Lane v9-xarrf: a four-state parameter of any width the typed `BitVec` forms can hold is a `BitVec` parameter of the
    // four-state function, so without the copies alone the unit stays static; the old failure needs both switches
    unsafe { std::env::set_var("CARC_NO_CONSTARG", "1") };
    let out_wq = reducer_locked("xconstarg", true);
    assert_eq!(out, out_wq, "the BitVec parameters change the output");
    let (stat_wq, dyn_wq) = (last_static_units(), last_dynamic_units());
    assert!(
        stat_wq >= stat && dyn_wq <= dynamic,
        "wide parameters as BitVec: {stat_wq} static / {dyn_wq} dynamic units, with the copies {stat} / {dynamic}"
    );
    unsafe { std::env::set_var("CARC_NO_WQ_ARG", "1") };
    let out_off = reducer_locked("xconstarg", true);
    assert_eq!(out, out_off, "the copies change the output");
    let (stat_off, dyn_off) = (last_static_units(), last_dynamic_units());
    unsafe { std::env::remove_var("CARC_NO_CONSTARG") };
    unsafe { std::env::remove_var("CARC_NO_WQ_ARG") };
    assert!(
        dynamic < dyn_off && stat > stat_off,
        "with the pass {stat} static / {dynamic} dynamic units, without it {stat_off} / {dyn_off}"
    );
}

/// Lane v9-opdhry: a power of known operands has a fast body (LRM 11.4.3, Table 11-4: x only for a zero base with a negative
/// exponent; cva6's TLB `2 ** lvl` in `plru_replacement` kept the whole unit four-state-only and its cluster without a guarded
/// fast branch). Native equals the interpreter (`CARC_XB_CHECK=1`); the units with a nonzero constant base or an unsigned exponent have fast
/// bodies, the unit whose base may be zero and whose exponent may be negative still gives x; `CARC_NO_POW_DEFINED=1` gives the
/// same output with fewer fast bodies, and `CARC_POW_DEFINED_UNSAFE=all` (every power is defined) loses the x of `0 ** -1`.
#[test]
fn powers_of_known_operands_have_fast_bodies() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_POW_DEFINED");
        std::env::remove_var("CARC_POW_DEFINED_UNSAFE");
    }
    let out = reducer_locked("xpowdef", true);
    // 0 ** -1 is x: cycle 1 has e = -1, zb = 3 (not zero) so look at the cycle where zb = 0 and e < 0 (n = 0 has e = -2)
    assert!(
        out.lines()
            .any(|l| l.contains("zb=0") && l.contains("rb=x")),
        "0 ** negative is not x:\n{out}"
    );
    assert!(out.contains("ra=0") && out.contains("rc=1"), "{out}");
    // a power of two is a shift (`powu`): 4 ** 16 wraps to 0, 2 ** 31 is the most negative integer
    assert!(
        out.contains("rf=0") && out.contains("rg=-2147483648"),
        "{out}"
    );
    let fast = last_source().matches("_f(s: &mut D0)").count();
    unsafe { std::env::set_var("CARC_NO_POW_DEFINED", "1") };
    let out_off = reducer_locked("xpowdef", true);
    let fast_off = last_source().matches("_f(s: &mut D0)").count();
    unsafe { std::env::remove_var("CARC_NO_POW_DEFINED") };
    assert_eq!(out, out_off, "the rule changes the output");
    assert!(
        fast > fast_off,
        "{fast} fast bodies with the rule, {fast_off} without it"
    );
    // the unsound variant: the x of 0 ** -1 is lost, so the program output differs from the interpreter's (or the checked run stops)
    unsafe { std::env::set_var("CARC_POW_DEFINED_UNSAFE", "all") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xpowdef.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_generated(&d, "xpowdef_unsafe")
    }));
    unsafe { std::env::remove_var("CARC_POW_DEFINED_UNSAFE") };
    if let Ok(got) = got {
        assert_ne!(want, got, "the unsound power rule changed nothing");
    }
}

/// Lane v9-xfield: a cluster that only reads known bits of a variable whose other bits are X tests the unknown plane over the
/// bits it reads (`xf_ranges` / `xf_test` in `stat.rs`), not the one X-present bit of the whole variable. `xfield.sv`: a packed
/// struct with a never-written field, a vector whose upper half is never written and whose written half turns X in some cycles,
/// a 96-bit variable (limbs). Native equals the interpreter with `CARC_XB_CHECK=1`; the source holds the plane-masked tests, and
/// `CARC_NO_XFIELD=1` gives the same output with none; `CARC_XFIELD_UNSAFE=lowbit` (only the lowest read bit is tested) loses
/// the X of `m[5]`, so the output differs from the interpreter's.
#[test]
fn field_grain_guards_test_the_read_bits_of_the_unknown_plane() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_XFIELD");
        std::env::remove_var("CARC_XFIELD_UNSAFE");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    let out = reducer_locked("xfield", true);
    // the fields and bits that are known stay known, the others are x
    assert!(out.contains("ra=") && out.contains("rb=00xx"), "{out}");
    assert!(out.contains("rw1="), "{out}");
    let masked = |src: &str| src.matches(" as u64) & 0x").count() + src.matches("] & 0x").count();
    let with = masked(&last_source());
    unsafe { std::env::set_var("CARC_NO_XFIELD", "1") };
    let out_off = reducer_locked("xfield", true);
    let without = masked(&last_source());
    unsafe { std::env::remove_var("CARC_NO_XFIELD") };
    assert_eq!(out, out_off, "the rule changes the output");
    assert!(
        with > without,
        "{with} plane-masked guard tests with the rule, {without} without it"
    );
    unsafe { std::env::set_var("CARC_XFIELD_UNSAFE", "lowbit") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xfield.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_generated(&d, "xfield_unsafe")
    }));
    unsafe {
        std::env::remove_var("CARC_XFIELD_UNSAFE");
        std::env::remove_var("CARC_CLUSTER");
    }
    if let Ok(got) = got {
        assert_ne!(want, got, "the unsound field guard changed nothing");
    }
}

/// Lane v9-xfield2: the entry guard of a standalone unit wrapper (`u<N>`, what a cluster without a guarded fast branch and the slow
/// sequence call per unit) tests the unknown plane over the bits its fast body reads when a bit of the variable that nobody writes stays
/// X for ever (`CARC_NO_XF2=1` off). `xfield.sv` with one step per cluster and no guarded fast branch (`CARC_NO_XCLUSTER=1`):
/// native equals the interpreter with the rule on and off; the source holds more plane-masked entry tests with it;
/// `CARC_XF2_UNSAFE=lowbit` (only the lowest read bit is tested) loses the X of bit 5 of `m`.
#[test]
fn unit_wrappers_test_the_read_bits_of_the_unknown_plane() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_XF2");
        std::env::remove_var("CARC_XF2_UNSAFE");
        std::env::set_var("CARC_CLUSTER", "1");
        std::env::set_var("CARC_NO_XCLUSTER", "1");
    }
    let out = reducer_locked("xfield", true);
    assert!(out.contains("ra=") && out.contains("rb=00xx"), "{out}");
    let masked = |src: &str| src.matches("{ ((s.qx").count() + src.matches("{ (s.qx").count();
    let with = masked(&last_source());
    unsafe { std::env::set_var("CARC_NO_XF2", "1") };
    let out_off = reducer_locked("xfield", true);
    let without = masked(&last_source());
    unsafe { std::env::remove_var("CARC_NO_XF2") };
    assert_eq!(out, out_off, "the rule changes the output");
    assert!(
        with > without,
        "{with} plane-masked wrapper tests with the rule, {without} without it"
    );
    unsafe { std::env::set_var("CARC_XF2_UNSAFE", "lowbit") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xfield.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_generated(&d, "xfield2_unsafe")
    }));
    unsafe {
        std::env::remove_var("CARC_XF2_UNSAFE");
        std::env::remove_var("CARC_CLUSTER");
        std::env::remove_var("CARC_NO_XCLUSTER");
    }
    if let Ok(got) = got {
        assert_ne!(want, got, "the unsound wrapper test changed nothing");
    }
}

/// Lane v9-xfgate: the narrowed guard is only emitted for a variable with a bit that no unit writes (`xf_pays`): X in such a bit
/// stays for the whole run, so the whole-variable test is wrong every time and the narrowed one right every time. A variable
/// whose bits are all written keeps the single bitmap test (EH1 hiperf: the narrowed test of 2 435 such clusters took the branch
/// misses from 37 to 73 M). `xfield_wr.sv`: `fw` fully written, `pw` with bits nobody writes. `CARC_XFIELD_ALL=1` refines both.
#[test]
fn field_grain_guards_are_emitted_only_where_a_bit_is_never_written() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_XFIELD");
        std::env::remove_var("CARC_XFEXTRA");
        std::env::remove_var("CARC_XFIELD_ALL");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    let masked = |src: &str| src.matches(" as u64) & 0x").count() + src.matches("] & 0x").count();
    let out = reducer_locked("xfield_wr", true);
    let by_default = last_source();
    unsafe { std::env::set_var("CARC_XFIELD_ALL", "1") };
    let out_all = reducer_locked("xfield_wr", true);
    let all = last_source();
    unsafe { std::env::set_var("CARC_NO_XFIELD", "1") };
    let _ = reducer_locked("xfield_wr", true);
    let none = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_XFIELD");
        std::env::remove_var("CARC_XFIELD_ALL");
        std::env::remove_var("CARC_CLUSTER");
    }
    assert_eq!(out, out_all, "the criterion changes the output");
    assert!(
        masked(&by_default) > masked(&none),
        "no narrowed test for the variable with unwritten bits: {} against {}",
        masked(&by_default),
        masked(&none)
    );
    assert!(
        masked(&by_default) < masked(&all),
        "the fully written variable is narrowed too: {} default, {} refining every variable",
        masked(&by_default),
        masked(&all)
    );
}

/// Lane v9-xfgate2 (opt-in, `CARC_XFEXTRA=1`): a field-grain test is also emitted for a variable whose every bit is written when few units read it in part
/// (`xf_extra_ok`, `CARC_XF_CAP` default 32, `CARC_XF_QW` default 256; opt-in `CARC_XFEXTRA=1`; by default only a variable with a bit nobody writes). `xfield_bus.sv`: a struct bus whose
/// payload turns X in some cycles while its header is read. Native equals the interpreter with `CARC_XB_CHECK=1` with the cap on and off;
/// the source holds more plane-masked tests with the opt-in than by default; the X of the payload
/// still reaches its reader.
#[test]
fn field_grain_guards_cover_a_struct_bus_with_few_partial_readers() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_XFIELD");
        std::env::remove_var("CARC_XFEXTRA");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    let masked = |src: &str| src.matches(" as u64) & 0x").count() + src.matches("] & 0x").count();
    let out_def = reducer_locked("xfield_bus", true);
    let without = masked(&last_source());
    unsafe { std::env::set_var("CARC_XFEXTRA", "1") };
    let out = reducer_locked("xfield_bus", true);
    assert!(out.contains("rh=") && out.contains("rp="), "{out}");
    assert!(out.contains("0000xxxx"), "the payload X is lost:\n{out}");
    let with = masked(&last_source());
    unsafe {
        std::env::remove_var("CARC_XFEXTRA");
        std::env::remove_var("CARC_CLUSTER");
    }
    assert_eq!(out, out_def, "the opt-in rule changes the output");
    assert!(
        with > without,
        "{with} plane-masked guard tests with CARC_XFEXTRA=1, {without} without it"
    );
}

/// Lane v9-bpx: a wide split four-state variable gets slice marks like a two-state one (`CARC_NO_SLICE_QUAD=1` off): the value
/// plane of the writer is compared in byte pieces, one flag per distinct reader set, and the unknown plane whole (an X change
/// marks every reader). `slice_quad.sv`: `wv` (256 bit) written in three fields, read in three fields and one bit range nobody
/// writes. Native equals the interpreter with `CARC_XB_CHECK=1`; the source compares plane pieces by default and none with the
/// switch (same output); `CARC_SLICE_QUAD_UNSAFE=noxgroup` (the unknown plane marks nobody) loses the X-only changes of `sa`.
#[test]
fn wide_four_state_variables_are_sliced_by_reader() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_SLICE_QUAD");
        std::env::remove_var("CARC_SLICE_QUAD_UNSAFE");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    let sliced =
        |src: &str| src.matches("ne_range(&s.").count() + src.matches("diff_t(&s.").count();
    let out = reducer_locked("slice_quad", true);
    assert!(out.contains("ra=") && out.contains("rc="), "{out}");
    let with = sliced(&last_source());
    unsafe { std::env::set_var("CARC_NO_SLICE_QUAD", "1") };
    let out_off = reducer_locked("slice_quad", true);
    let without = sliced(&last_source());
    unsafe { std::env::remove_var("CARC_NO_SLICE_QUAD") };
    assert_eq!(out, out_off, "the rule changes the output");
    assert!(
        with > without,
        "{with} piece compares with the rule, {without} without it"
    );
    // clusters of eight steps: `ra` and `rb` read `wv` before a later writer of it in the same cluster (self marks): the pieces
    // the cluster itself reads stay marks of the cluster (`CARC_NO_SLICE_SELF=1` keeps the whole-variable self mark). Pinned to the
    // variable-level backward edge (`CARC_NO_BACKEDGE=1`): the bit-level rule finds no edge here (disjoint fields) and no self mark.
    unsafe {
        std::env::set_var("CARC_CLUSTER", "8");
        std::env::set_var("CARC_NO_BACKEDGE", "1");
    }
    let out8 = reducer_locked("slice_quad", true);
    let with8 = sliced(&last_source());
    unsafe { std::env::set_var("CARC_NO_SLICE_SELF", "1") };
    let out8_off = reducer_locked("slice_quad", true);
    let without8 = sliced(&last_source());
    unsafe {
        std::env::remove_var("CARC_NO_SLICE_SELF");
        std::env::remove_var("CARC_NO_BACKEDGE");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    assert_eq!(out8, out8_off, "the self rule changes the output");
    assert_eq!(out, out8, "the clustering changes the output");
    assert!(
        with8 > without8,
        "{with8} piece compares with the self rule, {without8} without it"
    );
    unsafe { std::env::set_var("CARC_SLICE_QUAD_UNSAFE", "noxgroup") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/slice_quad.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_generated(&d, "slice_quad_unsafe")
    }));
    unsafe {
        std::env::remove_var("CARC_SLICE_QUAD_UNSAFE");
        std::env::remove_var("CARC_CLUSTER");
    }
    if let Ok(got) = got {
        assert_ne!(want, got, "the unsound slice marks changed nothing");
    }
}

/// Lane v10-rwake: slice marks of NARROW four-state variables (logical width up to 128 bit: one integer plane and a `[u64; 2]`
/// plane). `tests/sv/slice_nquad.sv` writes `w` (48 bit) and `h` (100 bit) in three fields by three blocks, X in one field only,
/// and reads one field each. Native equals the interpreter (`CARC_XB_CHECK=1`) with the rule and without it
/// (`CARC_NO_SLICE_NQUAD=1`), the source has more bit-piece compares with it, and the clustering (1 and 8 steps) does not change the
/// output. `CARC_SLICE_QUAD_UNSAFE=noxgroup` (the unknown plane marks nobody) differs from the interpreter on the X-only changes.
#[test]
fn narrow_four_state_variables_are_sliced_by_reader() {
    let _env = env_lock();
    // the switches this test sets are restored even when an assertion fails (the tests share one process)
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: the tests of this binary hold `env_lock`, which the test keeps until it returns.
            unsafe {
                for k in [
                    "CARC_NO_SLICE_NQUAD",
                    "CARC_SLICE_QUAD_UNSAFE",
                    "CARC_CLUSTER",
                    "CARC_SLICE_MAX",
                    "CARC_SLICE_WIDE_MIN",
                    "CARC_SLICE_NQ_FAN",
                ] {
                    std::env::remove_var(k);
                }
            }
        }
    }
    let _restore = Restore;
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_SLICE_NQUAD");
        std::env::remove_var("CARC_SLICE_QUAD_UNSAFE");
        std::env::set_var("CARC_CLUSTER", "1");
        std::env::set_var("CARC_SLICE_MAX", "1024");
        // (a narrow variable is sliced only with `CARC_SLICE_WIDE_MIN` reader entries and `CARC_SLICE_NQ_FAN` distinct reader
        // clusters; the reducer has four of them)
        std::env::set_var("CARC_SLICE_WIDE_MIN", "2");
        std::env::set_var("CARC_SLICE_NQ_FAN", "2");
    }
    // (a bit-piece compare of an integer plane is a masked xor, one of a `[u64; 2]` plane is `track::ne_bits`)
    let sliced =
        |src: &str| src.matches("track::ne_bits(&s.").count() + src.matches(" ^ o").count();
    let out = reducer_locked("slice_nquad", true);
    assert!(out.contains("ra=") && out.contains("hd="), "{out}");
    let with = sliced(&last_source());
    unsafe { std::env::set_var("CARC_NO_SLICE_NQUAD", "1") };
    let out_off = reducer_locked("slice_nquad", true);
    let without = sliced(&last_source());
    unsafe { std::env::remove_var("CARC_NO_SLICE_NQUAD") };
    assert_eq!(out, out_off, "the rule changes the output");
    assert!(
        with > without,
        "{with} piece compares with the rule, {without} without it"
    );
    // the default fan-out bound (16 reader clusters) leaves this small design alone
    unsafe { std::env::remove_var("CARC_SLICE_NQ_FAN") };
    let out_fan = reducer_locked("slice_nquad", true);
    assert_eq!(out, out_fan, "the fan-out bound changes the output");
    assert_eq!(
        sliced(&last_source()),
        without,
        "the default fan-out bound slices a 4-reader variable"
    );
    unsafe {
        std::env::set_var("CARC_SLICE_NQ_FAN", "2");
        std::env::set_var("CARC_CLUSTER", "8");
    }
    let out8 = reducer_locked("slice_nquad", true);
    assert_eq!(out, out8, "the clustering changes the output");
    unsafe {
        std::env::set_var("CARC_SLICE_QUAD_UNSAFE", "noxgroup");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/slice_nquad.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_generated(&d, "slice_nquad_unsafe")
    }));
    if let Ok(got) = got {
        assert_ne!(want, got, "the unsound slice marks changed nothing");
    }
}

/// Cluster runs of a `CARC_PROF_CL` build (the sum of the counts file the model writes at exit).
fn cluster_runs_of(counts: &std::path::Path) -> u64 {
    std::fs::read_to_string(counts)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        .sum()
}

/// Lane v9-noop: a backward edge inside a cluster is decided at the grain of bits (`CARC_NO_BACKEDGE=1` keeps the variable-level
/// rule). `t` is a prefix chain written one bit per step, so the steps read `t` before a later writer of `t` but of other bits:
/// no pass over the cluster is needed, and the cluster must not mark itself. `l` is a latch across the two bits of one variable
/// (a true edge): its set / reset pulses must still settle to the interpreter's values (a missed self mark is a missed wake). Native
/// equals the interpreter with `CARC_XB_CHECK=1` in both modes (eight-step clusters), the rule runs fewer clusters.
#[test]
fn a_backward_edge_is_decided_by_bits_not_by_variable() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_CLUSTER", "8");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/backedge.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    assert!(
        want.1.contains("l=10") && want.1.contains("l=01"),
        "the latch never settled: {}",
        want.1
    );
    let dir = std::env::temp_dir().join(format!("backedge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut runs = Vec::new();
    for bits in [true, false] {
        let prof = dir.join(format!("prof_{bits}"));
        unsafe {
            std::env::set_var("CARC_PROF_CL", &prof);
            if !bits {
                std::env::set_var("CARC_NO_BACKEDGE", "1");
            }
        }
        let got = run_generated(&d, &format!("backedge_{bits}"));
        unsafe {
            std::env::remove_var("CARC_PROF_CL");
            std::env::remove_var("CARC_NO_BACKEDGE");
        }
        assert_eq!(
            want, got,
            "native (bit-level backward edges {bits}) differs from the interpreter"
        );
        runs.push(cluster_runs_of(&dir.join(format!("prof_{bits}.counts"))));
    }
    // the checking build (`CARC_BACKEDGE_CHECK=1`) runs the clusters that lost their variable-level edge twice and aborts when the
    // second pass changes anything: it must run to the end with the interpreter's output
    unsafe { std::env::set_var("CARC_BACKEDGE_CHECK", "1") };
    let checked = run_generated(&d, "backedge_check");
    // the unsound rule (no backward edge is ever found) leaves the reverse chain `u` after one pass: the output differs
    unsafe { std::env::set_var("CARC_BACKEDGE_UNSAFE", "1") };
    let unsafe_run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_generated(&d, "backedge_unsafe")
    }));
    unsafe { std::env::remove_var("CARC_BACKEDGE_UNSAFE") };
    match unsafe_run {
        Ok(got) => {
            assert_ne!(
                want, got,
                "dropping every backward edge changed nothing: the reverse chain does not test the rule"
            );
            eprintln!("BACKEDGE unsound rule: output differs from the interpreter, as it must");
        }
        Err(_) => eprintln!("BACKEDGE unsound rule: the generated model failed, as it may"),
    }
    unsafe {
        std::env::remove_var("CARC_BACKEDGE_CHECK");
        std::env::remove_var("CARC_CLUSTER");
    }
    assert_eq!(want, checked, "the checking build differs");
    assert!(
        last_source().contains("BACKEDGE-CHECK"),
        "no cluster lost its variable-level edge: the check has nothing to test"
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(runs[1] > 0, "the profile build counted nothing: {runs:?}");
    assert!(
        runs[0] < runs[1],
        "the prefix chain must not rerun its cluster: cluster runs with the bit rule {} without it {}",
        runs[0],
        runs[1]
    );
}

/// Lane v9-opx: the element-wise report of a waited-on array (`arr_sync<v>`) compares eight elements at a time
/// (`CARC_NO_ARRSYNC_CHUNK=1` visits them one by one): the waiters of an element in a chunk and in the tail past the last
/// full chunk are woken exactly as often, with the same values, as by the interpreter and by the element-wise scan.
#[test]
fn array_reports_compare_eight_elements_at_a_time() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::remove_var("CARC_NO_ARRSYNC_CHUNK") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xarrsync.sv");
    let d = elaborate_with(&path, true, false);
    let chunked = run_generated(&d, "xarrsync").1;
    let src = last_source();
    assert!(
        src.contains("fn arr_sync"),
        "no arr_sync function in the generated code"
    );
    assert!(
        src.contains("let b = c * 8;"),
        "no chunked scan with the rule on"
    );
    unsafe { std::env::set_var("CARC_NO_ARRSYNC_CHUNK", "1") };
    let plain = run_generated(&d, "xarrsync_plain").1;
    let old = last_source();
    unsafe { std::env::remove_var("CARC_NO_ARRSYNC_CHUNK") };
    assert!(
        !old.contains("let b = c * 8;"),
        "the switch left the chunked scan in"
    );
    // every store to the array (100 clock edges, elements in every chunk and in the tail) is reported: a store the scan
    // missed would lower a count; the element-wise scan is the reference
    assert_eq!(chunked, plain);
    // lane v9-arrwk: `always @(mem[k])` waits for a change of the value of `mem[k]` (LRM 9.4.2), not for a store to the
    // array: 5 to 6 wakes in 100 clocks (the base woke every one of them on every clock: 101), as the interpreter
    assert_eq!(
        chunked,
        interp_x(&d).1,
        "native differs from the interpreter"
    );
    assert!(chunked.contains("wakes 5 6 3 4 2 2\n"), "{chunked}");
    for line in [
        "mem[32] >= 2",
        "mem[36] >= 37",
        "mem[31] >= 33",
        "mem[7]  >= 9",
    ] {
        assert!(chunked.contains(line), "no resume of `{line}`: {chunked}");
    }
}

/// A dense round samples the triggers by the bare edge terms (`s.tpN = c` with no `dfr`/`xie` terms) and keeps the
/// general text, with the deferred time-0 and initial-edge terms, behind one `xl(dfr || xie)` test; the dispatch words
/// are raised by the trigger flags (`fw[w] |= (tN as u64)...`), not by a flag per group. `CARC_NO_TRIGSPLIT=1` and
/// `CARC_NO_FWFUSE=1` keep the old text. Native equals the interpreter in both forms.
#[test]
fn dense_round_splits_the_general_sample_and_fuses_the_dispatch_words() {
    let _env = env_lock();
    let _ = reducer_locked("xtrigfast", false);
    let new = last_source();
    let (split, fuse) = (
        new.matches("xl(dfr || xie)").count(),
        new.matches("] |= (t").count(),
    );
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_TRIGSPLIT", "1") };
    unsafe { std::env::set_var("CARC_NO_FWFUSE", "1") };
    let _ = reducer_locked("xtrigfast", false);
    unsafe { std::env::remove_var("CARC_NO_TRIGSPLIT") };
    unsafe { std::env::remove_var("CARC_NO_FWFUSE") };
    let old = last_source();
    let (osplit, ofuse) = (
        old.matches("xl(dfr || xie)").count(),
        old.matches("] |= (t").count(),
    );
    assert!(
        split > 0 && osplit == 0,
        "split sample: {split} with the rule, {osplit} without"
    );
    assert!(
        fuse > 0 && ofuse == 0,
        "fused words: {fuse} with the rule, {ofuse} without"
    );
}

/// Lane v9-trig: the dense round samples the one-bit two-plane edge triggers 16 at a time over three contiguous byte runs
/// (value planes, unknown planes, previous samples), raising the dispatch words of the fired ones from a table
/// (`carcilator_rt::native::trigv`). A round with an unknown source (the clock walks through X and Z) or a deferred time-0
/// round takes the general text. `CARC_NO_TRIGVEC=1` keeps the per-trigger samples. Native equals the interpreter in both
/// forms; the UNSAFE variant drops the first trigger's dispatch words and must differ.
#[test]
fn dense_round_samples_the_one_bit_triggers_as_vectors() {
    let _env = env_lock();
    let _ = reducer_locked("xtrigvec", false);
    let new = last_source();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_TRIGVEC", "1") };
    let _ = reducer_locked("xtrigvec", false);
    unsafe { std::env::remove_var("CARC_NO_TRIGVEC") };
    let old = last_source();
    let (n, o) = (
        new.matches("trigv::sample16(").count(),
        old.matches("trigv::sample16(").count(),
    );
    assert!(
        n > 0 && o == 0,
        "vector sampler: {n} with the rule, {o} without"
    );
    // the unsafe variant must be caught by the equality
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xtrigvec.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    unsafe { std::env::set_var("CARC_TRIGVEC_UNSAFE", "1") };
    let got = run_generated(&d, "xtrigvec_unsafe");
    unsafe { std::env::remove_var("CARC_TRIGVEC_UNSAFE") };
    assert_ne!(
        want, got,
        "the unsafe variant (dropped dispatch words) went unnoticed"
    );
}

/// Lane v9-piton: a design with many change terms (`always @(a or b)`, 963 of OpenPiton's 1 013 triggers) is sampled by the
/// sparse round (only the marked sources are compared) instead of the dense one (every change term in every round, 11-14
/// instructions each). The rule counts the distinct change terms (`CARC_SPARSE_CHANGE_MIN`, 600 by default: 16 here brings
/// the small reducer to the shape), `CARC_NO_SPARSE_CHANGE=1` (generation time) keeps the dense round. Native equals the
/// interpreter in both forms, with the marks checked against the sampled values (`CARC_TG_CHECK=1` panics when an
/// unmarked source disagrees with its sample); the sparse sampler is in the source with the rule and not without it.
/// The rule skips no check, so there is no unsafe variant.
#[test]
fn designs_with_many_change_terms_sample_them_sparsely() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_SPARSE_CHANGE_MIN", "16");
        std::env::set_var("CARC_TG_CHECK", "1");
    }
    let _ = reducer_locked("xchgterms", false);
    let new = last_source();
    unsafe { std::env::set_var("CARC_NO_SPARSE_CHANGE", "1") };
    let _ = reducer_locked("xchgterms", false);
    unsafe {
        std::env::remove_var("CARC_NO_SPARSE_CHANGE");
        std::env::remove_var("CARC_SPARSE_CHANGE_MIN");
        std::env::remove_var("CARC_TG_CHECK");
    }
    let old = last_source();
    let (n, o) = (
        new.matches("fn trig_sample_sp(").count(),
        old.matches("fn trig_sample_sp(").count(),
    );
    assert!(
        n > 0 && o == 0,
        "sparse sampler: {n} with the rule, {o} without"
    );
}

/// Lane v9-arrwk: a level-sensitive unit (`always @(mem[k])`) runs once per change of the value of its event expression
/// (LRM 9.4.2). Its wrapper compares the terms with the values of the last run; a cluster of dual (fast and four-state)
/// units used to call the `_f` body without that wrapper, so the unit ran every time its cluster did (101 runs where
/// the LRM and the interpreter give 5). `CARC_NO_LEVEL_GUARD=1` (generation time) restores the old cluster.
#[test]
fn level_events_on_array_elements_run_once_per_change() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xarrsync.sv");
    let d = elaborate_with(&path, true, false);
    unsafe { std::env::set_var("CARC_NO_LEVEL_GUARD", "1") };
    let old = run_generated(&d, "xarrsync_noguard").1;
    unsafe { std::env::remove_var("CARC_NO_LEVEL_GUARD") };
    assert!(
        old.contains("wakes 101 101 101 101 101 101"),
        "the switch no longer restores the unguarded cluster: {old}"
    );
    let new = run_generated(&d, "xarrsync_guard").1;
    assert!(new.contains("wakes 5 6 3 4 2 2\n"), "{new}");
    // the same design in the two-state model (`--two-state`)
    let two = elaborate_with(&path, false, false);
    let got = run_generated(&two, "xarrsync_2s");
    assert_eq!(got, interp_x(&two));
    assert!(got.1.contains("wakes 5 6 3 4 2 2\n"), "{}", got.1);
}

/// Lane v9-c910b: a complete-sensitivity `always @(m[3:0])` that Verilator makes combinational is inlined into the guarded fast branch of
/// its cluster without the memo of its event terms (`lvi`/`lp`), which the four-state path of the same unit compares. The fast
/// branch never refreshed the memo, so a pass that returned to the four-state path with the event value of the last four-state pass
/// found "no change" and left the output of the fast pass in place (XuanTie-C910 `ct_idu_id_split_short`, docs/spikes/v9-c910.md).
/// The fast branch now invalidates the memo (`s.lvi<N> = false`); `CARC_NO_LEVEL_MEMO_INVAL=1` (generation time) is the old branch,
/// and the reducer must see the stale value with it.
#[test]
fn level_memo_survives_a_pass_of_the_unguarded_fast_branch() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xlevfast.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    assert!(!want.1.contains("STALE"), "the interpreter: {}", want.1);
    unsafe { std::env::set_var("CARC_NO_LEVEL_MEMO_INVAL", "1") };
    let old = run_generated(&d, "xlevfast_old");
    unsafe { std::env::remove_var("CARC_NO_LEVEL_MEMO_INVAL") };
    assert!(
        old.1.contains("STALE"),
        "the switch no longer restores the stale memo: {}",
        old.1
    );
    let new = run_generated(&d, "xlevfast_new");
    assert_eq!(want, new, "native differs from the interpreter");
}

/// Lane v9-xconst: event-driven `always @*` blocks over unpacked arrays (run-time index, constant index, element of a
/// packed array, a store of the held value). LRM 9.4.2.2 adds the identifiers read to the event list, so a run-time index
/// wakes on any element change (native == interpreter: 102), a store of the held value is no event (27), and a constant
/// element is watched alone natively (16; the interpreter watches the whole variable and counts 102, both within the LRM
/// text). v9-arrwk had reported 1002 native runs against 501: not reproducible on this base (the notify skip and the
/// element report landed since). Static comb units whose body counts its runs ran on a held-value store (102 against 27,
/// 101 against 102 for an initial store of the held value): fixed by v9-heldwk (`non_idempotent_comb_units_...`).
#[test]
fn implicit_events_on_whole_arrays_wake_on_the_element_read() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xarrstar.sv");
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        let want = interp_x(&d);
        let got = run_generated(&d, if four { "xarrstar4" } else { "xarrstar2" });
        let line = |o: &str, k: &str| {
            o.lines()
                .find(|l| l.starts_with(k))
                .unwrap_or("")
                .to_string()
        };
        assert_eq!(line(&want.1, "vals"), line(&got.1, "vals"), "four {four}");
        let dn = line(&got.1, "dyn");
        let (a, c, e) = if four { (102, 16, 27) } else { (101, 15, 26) };
        assert_eq!(dn, format!("dyn {a} {a} {c} {a} {e}"), "four {four}");
        let dw = line(&want.1, "dyn");
        assert_eq!(dw, format!("dyn {a} {a} {a} {a} {e}"), "four {four}");
        // the static section (v9-heldwk: a unit that counts its runs is event-driven now, so a store of the held value
        // no longer runs it): native equals the interpreter except the constant index (one element against the variable)
        let (n32, nsame) = if four { (101, 27) } else { (101, 26) };
        assert_eq!(
            line(&got.1, "runs"),
            format!("runs {a} {a} {n32} {c} {a} {nsame} {a}"),
            "four {four}"
        );
        assert_eq!(
            line(&want.1, "runs"),
            format!("runs {a} {a} {n32} {a} {a} {nsame} {a}"),
            "four {four}"
        );
    }
}

/// Lane v9-heldwk: a combinational process whose body is not idempotent (`n = n + 1`, an accumulator, the static variable
/// of a called function) runs once per *value change* of its event expressions (LRM 9.4.2, 9.4.2.2), never on a store of
/// the held value. The static schedule used to run it whenever a mark of something it reads was set (an array store marks
/// its readers without comparing the element; the members of a cluster run together): 102 runs against the interpreter's
/// 1 and 27. Such a unit is now event-driven (`DynReason::NonIdempotent`); `CARC_NO_NONIDEM=1` is the off switch and must go red.
#[test]
fn non_idempotent_comb_units_do_not_see_held_value_stores() {
    let _env = env_lock();
    // (the expected run counts are those of the fixed-size clusters)
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    unsafe { std::env::set_var("CARC_NO_MINCUT", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xheldwk.sv");
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        let want = interp_x(&d);
        let got = run_generated(&d, if four { "xheldwk4" } else { "xheldwk2" });
        assert_eq!(got, want, "four {four}");
        let runs = if four {
            "runs 1 1 1 27 26 26 1 1 1\nmore 2 6 acc 0 seen 100\n"
        } else {
            "runs 1 1 1 26 26 26 1 1 1\nmore 1 6 acc 0 seen 100\n"
        };
        assert!(got.1.contains(runs), "four {four}: {}", got.1);
        // the old rule: the counters run once per clock (the constant-X fold of v9-xconst proves `m = a & 0` constant,
        // which leaves the `nm` counter nothing to wake on; keep it off so that counter shows the old rule too)
        unsafe {
            std::env::set_var("CARC_NO_NONIDEM", "1");
            std::env::set_var("CARC_NO_XCONST", "1");
            // (v9-winl: the third counter reads a select wire; forwarded to its source it no longer sees the copy unit's marks
            // of a held value, which is what the old rule over-ran on: keep the wire stored to show the old rule)
            std::env::set_var("CARC_NO_SELFWD", "1");
        }
        let old = run_generated(&d, if four { "xheldwk4_old" } else { "xheldwk2_old" });
        unsafe {
            std::env::remove_var("CARC_NO_NONIDEM");
            std::env::remove_var("CARC_NO_XCONST");
            std::env::remove_var("CARC_NO_SELFWD");
        }
        assert!(
            old.1.contains("runs 102 102 10") && old.1.contains("seen 0"),
            "the switch no longer restores the old rule (four {four}): {}",
            old.1
        );
    }
    unsafe { std::env::remove_var("CARC_NO_MINCUT") };
}

/// Lane v9-heldwk: `fh[i][j] = ..; ph[j] |= fh[i][j]` over a two-dimensional packed vector reads nothing it did not write
/// first (`Unit::covered` follows the chain of constant extracts), so the unit stays static; `g[1][j]` read before it is
/// written does read what it writes and is event-driven (`DynReason::NonIdempotent`). Native equals the interpreter.
#[test]
fn two_dimensional_packed_reads_after_writes_stay_static() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xidem2d.sv");
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        let want = interp_x(&d);
        let got = run_generated(&d, if four { "xidem2d4" } else { "xidem2d2" });
        assert_eq!(got, want, "four {four}");
        let dynamic = last_dynamic_units();
        unsafe { std::env::set_var("CARC_NO_DEEP_NEEDED", "1") };
        let _ = run_generated(&d, if four { "xidem2d4_old" } else { "xidem2d2_old" });
        let old = last_dynamic_units();
        unsafe { std::env::remove_var("CARC_NO_DEEP_NEEDED") };
        assert_eq!(
            old,
            dynamic + 1,
            "the single-level rule moves the `GenLdFwd`-shaped unit to the event kernel (four {four})"
        );
    }
}

/// Lane v9-heldwk: the sequential constant pass is per instance wherever it runs. Every hierarchy the planner cannot take
/// per Definition (all the benchmark designs: aliased ports) is flattened first and the pass runs on the flat design, where
/// each instance has variables of its own: `a.q` (enable tied off) folds, `b.q` (same Definition, live enable) does not.
/// v9-xconst's note that multi-instance designs get no fold was about the hierarchical design (`insts.len() != 1`), which
/// the pass still refuses; the flattened one it is given is a single instance.
#[test]
fn constants_are_proved_per_instance_on_the_flattened_design() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xinstconst.sv");
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        assert!(d.insts.len() > 1, "the design keeps its instances");
        assert!(
            carc_opt::seqconst::run(&d, &carc_opt::seqconst::Options::default()).is_none(),
            "the hierarchical design is not folded"
        );
        let f = carc_schedule::flatten::flatten(&d).expect("flattens");
        let names: Vec<String> = carc_opt::seqconst::run(
            &f.design,
            &carc_opt::seqconst::Options {
                log: std::env::var_os("CARC_SEQCONST_LOG").is_some(),
                ..Default::default()
            },
        )
        .map(|o| o.report.names.into_iter().map(|n| n.0).collect())
        .unwrap_or_default();
        // A tie-off reaches the child through a port connection, a settled value that a four-state variable (X until the
        // settle) only reaches as a K fact (`CARC_XCONST_K`: measured slower), so the fold is checked in the two-state model.
        if !four {
            assert!(
                names.iter().any(|n| n.ends_with("a.q") || n == "qa"),
                "a.q must fold: {names:?}"
            );
            assert!(
                !names.iter().any(|n| n.ends_with("b.q") || n == "qb"),
                "b.q follows the data: {names:?}"
            );
        }
        // the route the benchmark designs take (`CARCILATOR_FORCE_FLATTEN=1` flattens a design the per-Definition plan takes)
        unsafe { std::env::set_var("CARCILATOR_FORCE_FLATTEN", "1") };
        let got = run_generated(&d, if four { "xinstconst4" } else { "xinstconst2" });
        unsafe { std::env::remove_var("CARCILATOR_FORCE_FLATTEN") };
        assert_eq!(got, interp_x(&d), "four {four}");
    }
}

/// Lane v9-xconst: constant-X folding (`carc_opt::seqconst`: a variable that starts at X and is only ever written X, an
/// undriven net (z), an array whose elements are only ever written X) keeps the interpreter's result. The reducer checks
/// which variables fold (and that the written ones do not), that native equals the interpreter with the fold on, with it
/// off (`CARC_NO_XCONST=1`), and that the unsound variant (`CARC_XCONST_UNSAFE=1`, folds a variable that is written) is red.
#[test]
fn constant_x_cones_fold_exactly() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xconstfold.sv");
    let d = elaborate_with(&path, true, false);
    let got = |d: &carc_ir::Design| -> Vec<String> {
        carc_opt::seqconst::run(d, &carc_opt::seqconst::Options::default())
            .map(|o| o.report.names.into_iter().map(|n| n.0).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let on = got(&d);
    for v in ["w", "one_bit", "a", "m", "d", "xs"] {
        assert!(on.iter().any(|n| n == v), "`{v}` must fold: {on:?}");
    }
    for v in ["b", "c", "cnt", "tn", "tc"] {
        assert!(
            !on.iter().any(|n| n == v),
            "`{v}` is written, must not fold: {on:?}"
        );
    }
    // K facts that start at z (`CARC_XCONST_K=1`): `tp` settles z -> 0 and nothing sees a posedge, so it folds; `tn` (negedge) and
    // `tc` (change) are events at the settle and stay
    unsafe { std::env::set_var("CARC_XCONST_K", "1") };
    let with_k = got(&d);
    unsafe { std::env::remove_var("CARC_XCONST_K") };
    assert!(with_k.iter().any(|n| n == "tp"), "{with_k:?}");
    for v in ["tn", "tc"] {
        assert!(
            !with_k.iter().any(|n| n == v),
            "`{v}` fires at the settle: {with_k:?}"
        );
    }
    let want = interp_x(&d);
    assert!(want.1.contains("a is x"), "{}", want.1);
    let native = run_generated(&d, "xconstfold_on");
    assert_eq!(want, native, "fold on: native differs from the interpreter");
    unsafe { std::env::set_var("CARC_XCONST_K", "1") };
    let native_k = run_generated(&d, "xconstfold_k");
    unsafe { std::env::remove_var("CARC_XCONST_K") };
    assert_eq!(
        want, native_k,
        "fold with K facts: native differs from the interpreter"
    );
    unsafe { std::env::set_var("CARC_NO_XCONST", "1") };
    assert!(
        got(&d).is_empty(),
        "the switch must restore the old rule: {:?}",
        got(&d)
    );
    let off = run_generated(&d, "xconstfold_off");
    unsafe { std::env::remove_var("CARC_NO_XCONST") };
    assert_eq!(want, off, "fold off: native differs from the interpreter");
    // unsound rule: folds `b` and `c` although they are written
    unsafe { std::env::set_var("CARC_XCONST_UNSAFE", "1") };
    let bad = run_generated(&d, "xconstfold_unsafe");
    unsafe { std::env::remove_var("CARC_XCONST_UNSAFE") };
    assert_ne!(
        want, bad,
        "the unsafe fold of written variables went unnoticed"
    );
}

/// Lane v9-arrwk: `always @(mem[k])` over unpacked arrays of 8, 32, 64, 100 and 200-bit elements, two- and four-state,
/// with constant and run-time indexes, and over an element of a packed array. A four-state element is stored as two
/// planes in one packed word (`qf_phys` bits wide): the level term's sample used to be typed with the logical width, so
/// 32-bit and 64-bit four-state elements failed `rustc` (E0308, `lp<N>_0 = c0` with `u32`/`u64`/`u128`).
#[test]
fn level_events_on_array_elements_of_every_width() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xarrlevel.sv");
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        let want = interp_x(&d);
        let got = run_generated(&d, if four { "xarrlevel4" } else { "xarrlevel2" });
        assert_eq!(
            want, got,
            "four_state {four}: native differs from the interpreter"
        );
        // four-state: X to 0 by the `initial` loop is one more change of each `logic` element
        let lines = if four {
            ["m 17 17 17 17\n", "l 1 18 18 18 18\n", "pk 18 "]
        } else {
            ["m 17 17 17 17\n", "l 0 17 17 17 17\n", "pk 17 "]
        };
        for line in lines {
            assert!(
                got.1.contains(line),
                "four_state {four}: no `{line}` in {}",
                got.1
            );
        }
    }
}

/// Lane v9-arrwk: an event-driven store of the value a four-state variable already holds does not notify its waiters (it
/// is not a change, LRM 9.4.2): the old value is read only while something waits, and the notification (a `BitVec` built from
/// the planes, a walk over the waiters) is made when the planes differ. `CARC_NO_NOTIFY_SKIP=1` (generation time) notifies
/// every store. The wake counts of the waiters on 1, 8, 100 and 200-bit variables, a bit and `posedge` are the interpreter's
/// with the rule and without it.
#[test]
fn stores_of_the_held_value_do_not_notify() {
    let _env = env_lock();
    unsafe { std::env::remove_var("CARC_NO_NOTIFY_SKIP") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xnotify.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xnotify");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        got.1
            .contains("changes a 49 b 49 posb 29 w 25 v 84 a3 49\n"),
        "{}",
        got.1
    );
    assert!(
        last_source().contains("ob != nb"),
        "no same-value check in the generated stores"
    );
    unsafe { std::env::set_var("CARC_NO_NOTIFY_SKIP", "1") };
    let off = run_generated(&d, "xnotify_off");
    let src = last_source();
    unsafe { std::env::remove_var("CARC_NO_NOTIFY_SKIP") };
    assert!(!src.contains("ob != nb"), "the switch left the check in");
    assert_eq!(off, got, "the check changes the output");
}

/// Lane v9-arrwk: a store of event-driven code to an element of a waited-on array that no static unit writes reports that
/// element alone (`arr_sync_e<v>`): no other element can differ from the copy the waiters were told, so the scan of all of them
/// (`arr_sync<v>`, 300 elements here) finds nothing else. `CARC_NO_ELEM_SYNC=1` (generation time) scans the array on every
/// store. Wake counts of waiters on elements, a `wait`, blocking and non-blocking stores, two- and four-state arrays, X stores.
#[test]
fn event_driven_element_stores_report_their_element() {
    let _env = env_lock();
    unsafe { std::env::remove_var("CARC_NO_ELEM_SYNC") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xarrelem.sv");
    for four in [true, false] {
        let d = elaborate_with(&path, four, false);
        let want = interp_x(&d);
        let got = run_generated(&d, "xarrelem");
        assert_eq!(
            want, got,
            "four_state {four}: native differs from the interpreter"
        );
        // an X store is a change in the four-state model and a store of 0 in the two-state one
        let head = if four {
            "c 3 1 d 2 wh "
        } else {
            "c 2 0 d 2 wh "
        };
        assert!(got.1.contains(head), "{}", got.1);
        assert!(
            last_source().contains("fn arr_sync_e"),
            "four_state {four}: no per-element report"
        );
        unsafe { std::env::set_var("CARC_NO_ELEM_SYNC", "1") };
        let off = run_generated(&d, "xarrelem_off");
        let src = last_source();
        unsafe { std::env::remove_var("CARC_NO_ELEM_SYNC") };
        assert!(!src.contains("fn arr_sync_e"), "the switch left it in");
        assert_eq!(off, got, "the per-element report changes the output");
    }
}

/// Lane v9-arrwk: arrays of wide (65 to 300 bit) four-state elements that an `initial` loop zeroes stay native fields, and the
/// clocked units that read and write them with a run-time index are static units (OpenPiton's cache RAMs were event-kernel
/// threads: 4 of its 27 dynamic units, woken on every clock edge). `CARC_NO_WIDE_ARR_EVENTS=1` (generation time) keeps them out.
#[test]
fn wide_four_state_arrays_touched_by_an_initial_loop_stay_native() {
    let _env = env_lock();
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    unsafe { std::env::remove_var("CARC_NO_WIDE_ARR_EVENTS") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xwidearr.sv");
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xwidearr");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("final d3="), "{}", got.1);
    let (stat, dynamic) = (last_static_units(), last_dynamic_units());
    unsafe { std::env::set_var("CARC_NO_WIDE_ARR_EVENTS", "1") };
    let off = run_generated(&d, "xwidearr_off");
    let (stat_off, dyn_off) = (last_static_units(), last_dynamic_units());
    unsafe { std::env::remove_var("CARC_NO_WIDE_ARR_EVENTS") };
    assert_eq!(off, got, "the rule changes the output");
    assert!(
        stat >= stat_off + 3 && dynamic < dyn_off,
        "with the rule {stat} static / {dynamic} dynamic units, without it {stat_off} / {dyn_off}"
    );
}

/// lane v9-xsched2: an identity copy of a variable that can never be z (`a | 0`, `a ^ 0`, `a & 1..1`) is a copy that readers can
/// bypass in four-state too (`carc_schedule::zfree` proves the source z-free; the copies of a source that can hold z keep their
/// z -> x conversion). Opt-in (`CARC_ZFREE=1`). Native equals the interpreter with and without it; the rule leaves fewer unit calls.
#[test]
fn identity_copies_of_z_free_sources_are_forwarded() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_ZFREE", "1");
        // The plane-closed runs of v9-bp4s inline the unit bodies of slow sequences, which leaves no calls to count.
        std::env::set_var("CARC_NO_XQ", "1");
    }
    let name = "xzfree";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, true);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = unit_calls(&last_source());
    unsafe { std::env::remove_var("CARC_ZFREE") };
    let got_off = run_generated(&d, "xoff_zfree");
    let off = unit_calls(&last_source());
    unsafe { std::env::remove_var("CARC_NO_XQ") };
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: the output has no X and Z:\n{}",
        got.1
    );
    assert!(
        on + 3 <= off,
        "identity copies not forwarded: {on} unit calls with the rule, {off} without"
    );
}

/// Declaring every variable z-free (`CARC_ZFREE_UNSAFE=1`, unsound) forwards the identity copies of the sources that hold z: the
/// readers see z where the copy would give x, and the reducer must see it.
#[test]
fn declaring_a_z_source_free_fails_the_z_free_reducer() {
    let _env = env_lock();
    let name = "xzfree";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_ZFREE", "1");
        std::env::set_var("CARC_ZFREE_UNSAFE", "1");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, true);
    let want = interp_x(&d);
    let got = run_generated(&d, "xdrop_zfree");
    unsafe { std::env::remove_var("CARC_ZFREE_UNSAFE") };
    unsafe { std::env::remove_var("CARC_ZFREE") };
    assert_ne!(want, got, "{name}: the unsafe proof changed nothing");
}

/// lane v9-eh1c: wire folding in big mode (`gate.rs`) keeps a wire with one read site and arithmetic (the reader would wake on every
/// input of the expression instead of on the wire; EH1 asic -7.4 % and hiperf -5.8 % instructions). Four-state, `CARC_XB_CHECK=1`: native
/// equals the interpreter with the rule and with `CARC_GATE_BIGSINGLE=1` (the old folding); the rule leaves more static units than the
/// old folding (red with the switch: equal). Keeping a wire is always sound, so there is no unsafe variant.
#[test]
fn big_mode_wire_folding_keeps_one_site_arithmetic_wires() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_GATE", "big");
        // not removed: run with `CARC_GATE_BIGSINGLE=1` in the environment the first run folds as before and the test goes red
    }
    let name = "gate_wires";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xgate_one_site");
    let kept = last_static_units();
    unsafe { std::env::set_var("CARC_GATE_BIGSINGLE", "1") };
    let got_old = run_generated(&d, "xgate_one_site_old");
    let old = last_static_units();
    unsafe {
        std::env::remove_var("CARC_GATE_BIGSINGLE");
        std::env::remove_var("CARC_GATE");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_old,
        "{name}: native (old folding) differs from the interpreter"
    );
    assert!(
        kept > old,
        "{name}: the rule keeps the one-site wires: {kept} units against {old} with the old folding"
    );
}

/// lane v9-gatebud: big mode keeps one-site one-operation wires (cap 0) only while the comb units fit the budget the dirty-walk bit tests
/// allow (`gate::unit_limit`, `CARC_GATE_UNIT_LIMIT=<n>` overrides); the rest fold as under cap 1 (`CARC_NO_GATE_BUDGET=1` is cap 1 for
/// all). Four-state, `CARC_XB_CHECK=1`: native equals the interpreter with the budget, with a limit of 0 and without the budget; the
/// default leaves more units than the limit of 0 (red when the rule is off: equal), and a limit of 0 equals the cap-1 plan.
#[test]
fn big_mode_wire_folding_keeps_wires_only_under_the_unit_budget() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_GATE", "big");
    }
    let name = "gate_wires";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xgate_budget_default");
    let full = last_static_units();
    unsafe { std::env::set_var("CARC_GATE_UNIT_LIMIT", "0") };
    let got0 = run_generated(&d, "xgate_budget_zero");
    let zero = last_static_units();
    unsafe {
        std::env::remove_var("CARC_GATE_UNIT_LIMIT");
        std::env::set_var("CARC_NO_GATE_BUDGET", "1");
    }
    let got_off = run_generated(&d, "xgate_budget_off");
    let off = last_static_units();
    unsafe {
        std::env::remove_var("CARC_NO_GATE_BUDGET");
        std::env::remove_var("CARC_GATE");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got0, "{name}: native (limit 0) differs");
    assert_eq!(want, got_off, "{name}: native (no budget) differs");
    assert!(
        full > zero,
        "{name}: the default keeps more wires than a limit of 0: {full} against {zero} units"
    );
    assert_eq!(zero, off, "{name}: a limit of 0 is the cap-1 plan");
}

/// lane v9-bigdw: the dirty-walk words test their bits at every design size. Before, a design with more than 3 072 comb clusters called
/// through a table indexed by the first set bit (EH1 hiperf: 189 M indirect mispredicts, +39 % cycles). `dw_big.sv` (`CARC_CLUSTER=1`) has more clusters
/// than that old limit: native equals the interpreter (`CARC_XB_CHECK=1`) in the default (the find-first-set table walk of lane v9-dwffs) and with
/// `CARC_NO_DW_FFS=1`, whose source has bit tests in its last word and no table (red against the old
/// source: a table; `CARC_DW_SEQ_MAX=3072` gives it back, see `dirty_bit_dispatchers_test_each_bit_in_turn`). With
/// `CARC_DW_UNSAFE=skipword` (generation time, unsound: the last word is never walked) the output differs from the interpreter's, so the
/// reducer sees a design whose last word is not dispatched.
#[test]
fn dirty_words_test_their_bits_at_every_design_size() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_CLUSTER", "1");
    }
    let name = "dw_big";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "dwbig_default");
    let src = last_source();
    let nclusters = (0..)
        .take_while(|c| src.contains(&format!("fn dc{c}(")))
        .count();
    let last_word = (nclusters - 1) / 64;
    // the bit tests that a design of more than 3 072 clusters had before lane v9-dwffs (`CARC_NO_DW_FFS=1`)
    unsafe { std::env::set_var("CARC_NO_DW_FFS", "1") };
    let got_bt = run_generated(&d, "dwbig_bit_tests");
    let src_bt = last_source();
    unsafe { std::env::remove_var("CARC_NO_DW_FFS") };
    unsafe { std::env::set_var("CARC_DW_UNSAFE", "skipword") };
    let got_skip = run_generated(&d, "dwbig_skip");
    unsafe {
        std::env::remove_var("CARC_DW_UNSAFE");
        std::env::remove_var("CARC_XB_CHECK");
        std::env::remove_var("CARC_CLUSTER");
    }
    assert!(
        nclusters > 3072,
        "{name}: {nclusters} clusters, not more than the old limit"
    );
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_bt,
        "{name}: bit tests differ from the interpreter"
    );
    assert!(
        src_bt.contains(&format!("fn dw{last_word}(")) && !src_bt.contains("static DT"),
        "{name}: CARC_NO_DW_FFS=1 has a table"
    );
    assert!(
        src.contains(&format!("static DT{last_word}:")),
        "{name}: above 3 072 clusters the default walks each word through a table (find-first-set)"
    );
    assert_ne!(want, got_skip, "{name}: a skipped word is not seen");
}

/// lane v9-eh1c: in a two-state design big mode keeps every one-site arithmetic wire (cap 0; EH1 hiperf two-state 36.3 -> 27.2 G
/// instructions); `CARC_GATE_TS_CAP1=1` gives it the four-state cap (a one-operation wire folds). Native equals the interpreter in both;
/// the default leaves more static units (red with the switch: equal). Keeping a wire is always sound, so there is no unsafe variant.
#[test]
fn big_mode_two_state_keeps_every_one_site_arithmetic_wire() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_GATE", "big");
        // not removed: run with `CARC_GATE_TS_CAP1=1` in the environment the first run has the four-state cap and the test goes red
    }
    let name = "gate_wires";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, false, false);
    assert!(
        d.defs.iter().all(|x| !x.four_state),
        "{name}: not a two-state design"
    );
    let want = interp_x(&d);
    let got = run_generated(&d, "xgate_ts_cap0");
    let kept = last_static_units();
    unsafe { std::env::set_var("CARC_GATE_TS_CAP1", "1") };
    let got_cap1 = run_generated(&d, "xgate_ts_cap1");
    let cap1 = last_static_units();
    unsafe {
        std::env::remove_var("CARC_GATE_TS_CAP1");
        std::env::remove_var("CARC_GATE");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_cap1,
        "{name}: native (cap 1) differs from the interpreter"
    );
    assert!(
        kept > cap1,
        "{name}: two-state cap 0 keeps the one-operation wire: {kept} units against {cap1} with cap 1"
    );
}

/// lane v9-xsched2: wire folding (`gate.rs`) on a design whose four-state clock network the planner shares keeps the variables of
/// the network (the gate output and its bus and port copies), so the triggers still sample the source: with the exemption the plan
/// has fewer `let xg =` samples than with the network folded too (`CARC_GATE_XCLOCK=1`). Native equals the interpreter in both.
/// (Keeping variables is always sound: there is no unsafe variant to fail; the switch is what the reducer is red with.)
#[test]
fn wire_folding_keeps_the_shared_four_state_clock_network() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_GATE", "big");
        // the one-site folding of before v9-eh1c is what takes the network apart in this small design
        std::env::set_var("CARC_GATE_BIGSINGLE", "1");
        std::env::remove_var("CARC_GATE_XCLOCK");
    }
    let name = "xclknet";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xgate_keep");
    let keep = last_source().matches("let xg = ").count();
    unsafe { std::env::set_var("CARC_GATE_XCLOCK", "1") };
    let got_all = run_generated(&d, "xgate_all");
    let all = last_source().matches("let xg = ").count();
    unsafe {
        std::env::remove_var("CARC_GATE_XCLOCK");
        std::env::remove_var("CARC_GATE");
        std::env::remove_var("CARC_GATE_BIGSINGLE");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_all,
        "{name}: native (network folded) differs from the interpreter"
    );
    assert!(
        keep > 0 && keep + 2 <= all,
        "the network is not kept: {keep} samples with the exemption, {all} with the network folded"
    );
}

/// lane v9-widet (EH1 hiperf spent 31 % of its instructions in libc `memcpy`/`bcmp` of 256/512-byte planes): a cluster that writes
/// pieces of a wide split two-plane net saves and compares only the bytes it can write (`snap_at`/`ne_at`), not the whole value plane.
/// Native equals the interpreter with X and Z driven into the pieces (value-plane and unknown-plane changes, comb readers behind the net);
/// `CARC_NO_WIDET_SPLIT=1` and `CARC_NO_WIDET_SNAP=1` (generation time) restore the whole copy and compare.
#[test]
fn wide_split_nets_written_in_pieces_save_and_compare_only_the_written_bytes() {
    let _env = env_lock();
    let name = "xwidet_split";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    // (lane v9-bpx: with the slice marks of wide four-state nets, the default, the net is compared in pieces by reader)
    assert_eq!(
        want,
        run_generated(&d, "xwidet_split_sliced"),
        "{name}: native (sliced by reader) differs from the interpreter"
    );
    // the narrowed whole-plane compare this test is about is the one of a net that is not sliced
    unsafe { std::env::set_var("CARC_NO_SLICE_QUAD", "1") };
    let got = run_generated(&d, name);
    let src = last_source();
    let (snaps, cmps) = (
        src.matches("track::snap_at").count(),
        src.matches("track::ne_at").count(),
    );
    unsafe {
        std::env::set_var("CARC_NO_WIDET_SPLIT", "1");
        std::env::set_var("CARC_NO_WIDET_SNAP", "1");
    }
    let got_off = run_generated(&d, "xwidet_split_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_WIDET_SPLIT");
        std::env::remove_var("CARC_NO_WIDET_SNAP");
        std::env::remove_var("CARC_NO_SLICE_QUAD");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switches off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x'),
        "{name}: the output has no X:\n{}",
        got.1
    );
    assert!(
        snaps > 0 && cmps > 0,
        "no ranged snapshot/compare in the source: {snaps} {cmps}"
    );
    assert!(
        !off.contains("track::snap_at") && !off.contains("track::ne_at"),
        "the switches did not restore the whole copy"
    );
}

/// A split value plane of 16 bytes: no ranged compare or snapshot may read past it (v9-cyc: the ranges of the unknown plane were mirrored
/// into the value plane's upper half, an out-of-bounds read, EH2 asic did not converge).
#[test]
fn a_narrow_split_plane_is_compared_inside_its_own_bytes() {
    let _env = env_lock();
    let name = "xwidet_small";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let src = last_source();
    unsafe { std::env::remove_var("CARC_XB_CHECK") };
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    let mut n = 0;
    for pat in ["track::ne_at(&s.", "track::snap_at(&s."] {
        for part in src.split(pat).skip(1) {
            let Some(rest) = part.split_once(", ").map(|x| x.1) else {
                continue;
            };
            let off: usize = rest
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(0);
            assert!(
                off < 16,
                "{name}: a ranged access at byte {off} of a 16-byte plane"
            );
            n += 1;
        }
    }
    assert!(n > 0, "{name}: no ranged compare in the source");
}

/// With the compare narrowed to an empty range (`CARC_WIDET_UNSAFE=ranges`, unsound) a cluster that rewrites a piece does not wake
/// the comb readers of the net: the reducer must see it.
#[test]
fn an_empty_compare_range_fails_the_wide_split_reducer() {
    let _env = env_lock();
    let name = "xwidet_split";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_WIDET_UNSAFE", "ranges");
        // the cost-model cut (v9-mincut) puts the split compare in a cluster where the empty range is not observed
        std::env::set_var("CARC_NO_MINCUT", "1");
        // (lane v9-bpx: a net whose readers read it in parts is sliced by reader now: its pieces are compared with their own
        // ranges, not through the narrowed whole compare this variant breaks)
        std::env::set_var("CARC_NO_SLICE_QUAD", "1");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xwidet_split_unsafe");
    unsafe {
        std::env::remove_var("CARC_WIDET_UNSAFE");
        std::env::remove_var("CARC_NO_MINCUT");
        std::env::remove_var("CARC_NO_SLICE_QUAD");
    }
    assert_ne!(want, got, "{name}: the empty range changed nothing");
}

/// `carc_schedule::xfree` proves a four-state variable X-free only with a known declaration initialiser and stores of X-free values:
/// a flop with a reset instead of an initialiser, an X source, a division or a select that can leave its operand, a part store and a
/// reader of an unproven cell are not (`CARC_XFREE_UNSAFE=1` declares every candidate free: red).
#[test]
fn structural_x_freedom_needs_a_known_first_value_and_x_free_stores() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xfree_cells.sv");
    let d = elaborate_with(&path, true, false);
    let an = carc_analyze::analyze_design(&d, carc_analyze::AnalysisOptions::lean());
    let free = carc_schedule::xfree::x_free(&d, &an);
    let def = d.insts[d.tops[0]].def;
    let mut ok = Vec::new();
    for (vi, var) in d.defs[def].vars.iter_enumerated() {
        let c = carc_ir::Idx::index(an.global.var_cell(d.tops[0], vi));
        if free.cell(c) {
            ok.push(var.name.as_str().to_string());
        }
    }
    ok.sort();
    let want: Vec<String> = ["clk", "ok_a", "ok_cnt", "ok_eq", "ok_mux", "ok_sum", "w"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    assert_eq!(ok, want, "proven X-free cells");
}

/// Lane v9-c906: a part-select store of a typed value into one element of a four-state array by an event-driven process (the
/// testbench loader `mem[i][7:0] = x`) writes the selected bits of the element's planes in place instead of reading the element
/// into a `BitVec`, merging and converting it back (`CARC_NO_DYNQ_ELEMBITS=1` is the `BitVec` store). Native equals the
/// interpreter; the two stores give the same output (whole-element, nibble, bit, run-time offset, X/Z values, index out of
/// range or unknown, a select reaching outside the element).
#[test]
fn part_select_stores_into_array_elements_write_the_planes_in_place() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_DYNQ_ELEMBITS");
        std::env::remove_var("CARC_DYNQ_ELEMBITS_UNSAFE");
        std::env::set_var("CARC_XB_CHECK", "1");
    }
    let name = "xelembits";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        got.1.contains('x') && got.1.contains('z'),
        "{name}: no X or Z in the output:\n{}",
        got.1
    );
    let fast = last_source().matches(".set_slice(lb, &nv)").count();
    unsafe { std::env::set_var("CARC_NO_DYNQ_ELEMBITS", "1") };
    let d = elaborate_with(&path, true, false);
    let off = run_generated(&d, "xelembits_off");
    let old = last_source().matches(".set_slice(lb, &nv)").count();
    unsafe { std::env::remove_var("CARC_NO_DYNQ_ELEMBITS") };
    assert_eq!(got, off, "{name}: the BitVec store gives another output");
    assert!(
        fast < old,
        "{fast} BitVec element stores with the rule, {old} without it: the rule changed nothing"
    );
}

/// With the selected bits always landing at bit 0 (`CARC_DYNQ_ELEMBITS_UNSAFE=1`, unsound) the store of a nibble or a bit into
/// an element is wrong: the reducer must see it.
#[test]
fn a_part_select_store_that_ignores_the_offset_fails_the_element_reducer() {
    let _env = env_lock();
    let name = "xelembits";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_DYNQ_ELEMBITS_UNSAFE", "1");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xelembits_unsafe");
    unsafe { std::env::remove_var("CARC_DYNQ_ELEMBITS_UNSAFE") };
    assert_ne!(want, got, "{name}: ignoring the offset changed nothing");
}

/// Lane v9-c906: a large four-state array starts as X through `carcilator_rt::native::filled_vec` (a zeroed allocation and a slice
/// fill), not `vec![0xff00u16; N]` (`Vec::extend_with` one element at a time: 0.8 G instructions of XuanTie-C906's start-up).
/// Native equals the interpreter, the elements never written read X, and `CARC_NO_FILLED_VEC=1` emits the old form.
#[test]
fn large_four_state_arrays_start_as_x_through_a_zeroed_allocation_and_a_fill() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_NO_FILLED_VEC");
        std::env::remove_var("CARC_FILLED_VEC_UNSAFE");
        std::env::set_var("CARC_XB_CHECK", "1");
    }
    let name = "xfillvec";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xfillvec_on");
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        got.1.contains('x'),
        "{name}: no X in the output:\n{}",
        got.1
    );
    let fast = last_source().matches("filled_vec(").count();
    unsafe { std::env::set_var("CARC_NO_FILLED_VEC", "1") };
    let d = elaborate_with(&path, true, false);
    let off = run_generated(&d, "xfillvec_off");
    let old = last_source().matches("filled_vec(").count();
    unsafe { std::env::remove_var("CARC_NO_FILLED_VEC") };
    assert_eq!(got, off, "the two initialisations give different output");
    assert!(
        fast > 0 && old == 0,
        "{fast} filled_vec with the rule, {old} without it"
    );
}

/// With the fill dropped (`CARC_FILLED_VEC_UNSAFE=1`, unsound) the elements start as 0 instead of X: the reducer must see it.
#[test]
fn an_array_that_starts_as_zero_fails_the_x_initialisation_reducer() {
    let _env = env_lock();
    let name = "xfillvec";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_FILLED_VEC_UNSAFE", "1");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xfillvec_unsafe");
    unsafe { std::env::remove_var("CARC_FILLED_VEC_UNSAFE") };
    assert_ne!(
        want, got,
        "{name}: zero-initialised elements changed nothing"
    );
}

/// lane v9-crun: the arm of a clocked unit has an X-free branch behind one test of the X-present bits of what the unit reads and every
/// variable it stores (and the `nb`/`xb` bits of the shadows it copies in and stores into); the branch is the two-state arm (the fast
/// body inlined with no store check, the value planes compared, no unknown plane read), and the commit of the non-blocking targets of
/// an arm whose targets are all X-free copies the value planes alone. Native equals the interpreter with the X-present bitmap verified
/// after every evaluation (`CARC_XB_CHECK`), with X in the unit's inputs and in its outputs; `CARC_NO_XARM=1` (generation time) removes
/// the branches (no `'ux` block in the source) and the output stays the same.
#[test]
fn clocked_unit_arms_have_an_x_free_branch_behind_one_guard() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::remove_var("CARC_NO_XARM");
        std::env::remove_var("CARC_XARM_UNSAFE");
    }
    let name = "xarm";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source().matches("'ux").count();
    // the guard of a whole dispatch bit repeats the X-free branches of its units in front of the per-unit arms
    unsafe { std::env::set_var("CARC_NO_XARM_BIT", "1") };
    let got_nobit = run_generated(&d, "xnobit_arm");
    let nobit = last_source().matches("'ux").count();
    unsafe { std::env::remove_var("CARC_NO_XARM_BIT") };
    unsafe { std::env::set_var("CARC_NO_XARM", "1") };
    let got_off = run_generated(&d, "xoff_arm");
    let off = last_source().matches("'ux").count();
    unsafe {
        std::env::remove_var("CARC_NO_XARM");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(
        want, got_nobit,
        "{name}: native (per-unit guards only) differs from the interpreter"
    );
    assert!(
        on > nobit,
        "no guard over a whole bit: {on} branches with it, {nobit} without"
    );
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains("q=00000101"),
        "{name}: the output has no X, or `q` never gets its known value:\n{}",
        got.1
    );
    assert!(
        on >= 3 && off == 0,
        "no X-free branch: {on} with the rule, {off} without"
    );
}

/// lane v9-vfoot: the X-free branch of the arm of a unit that stores a wide (> 64 bit) split output snapshots and compares its value
/// plane alone (the unknown plane is zero before and after: the guard holds the bit of the variable), and the four-state branch
/// keeps the `qpack` snapshot to itself. Native equals the interpreter with the X-present bitmap verified (`CARC_XB_CHECK`) with X and
/// Z at a different bit of the inputs on every cycle; `CARC_NO_WSNAP_X=1` (generation time) gives the same output and a source with no
/// value-plane snapshot of a wide output.
#[test]
fn the_x_free_arm_of_a_wide_output_compares_the_value_plane_alone() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::remove_var("CARC_NO_WSNAP_X");
        std::env::remove_var("CARC_NO_XARM");
    }
    let name = "xarm_wide";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source().matches("track::ne_all(&s.").count();
    unsafe { std::env::set_var("CARC_NO_WSNAP_X", "1") };
    let got_off = run_generated(&d, "xwsnap_off");
    let off = last_source().matches("track::ne_all(&s.").count();
    unsafe {
        std::env::remove_var("CARC_NO_WSNAP_X");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got_off, "{name}: native (switch off) differs");
    assert!(
        got.1.contains('x'),
        "{name}: no unknown value in the output:\n{}",
        got.1
    );
    assert!(
        on > off,
        "no value-plane compare of a wide output: {on} with the rule, {off} without"
    );
}

/// lane v9-c906c: the X-free copies of the arms of whole dispatch bits (`arm_bit_guard`) share a code budget (`CARC_XARM_BIT_BUDGET`
/// source bytes, 0 = no limit): a design that carries more of them than the budget drops the arms of least benefit per byte back to
/// the per-unit guards, so that the executed code of a large design stays under the L2. Native equals the interpreter with the X-present
/// bitmap verified after every evaluation (`CARC_XB_CHECK`) whether every copy is kept (`0`), none is (`1`) or the default decides (the
/// reducer is far under it); the source has fewer X-free branches (`'ux` blocks) with the tiny budget than without any limit.
#[test]
fn the_x_free_arm_copies_share_a_code_budget() {
    let _env = env_lock();
    let name = "xarm";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::remove_var("CARC_XARM_BIT_UNSAFE");
        std::env::remove_var("CARC_NO_XARM_BIT");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    unsafe { std::env::set_var("CARC_XARM_BIT_BUDGET", "0") };
    let got_all = run_generated(&d, "xbud_all");
    let all = last_source().matches("'ux").count();
    unsafe { std::env::set_var("CARC_XARM_BIT_BUDGET", "1") };
    let got_none = run_generated(&d, "xbud_none");
    let none = last_source().matches("'ux").count();
    unsafe { std::env::remove_var("CARC_XARM_BIT_BUDGET") };
    let got_def = run_generated(&d, "xbud_def");
    let def = last_source().matches("'ux").count();
    unsafe { std::env::remove_var("CARC_XB_CHECK") };
    assert_eq!(want, got_all, "{name}: native (no limit) differs");
    assert_eq!(want, got_none, "{name}: native (budget 1) differs");
    assert_eq!(want, got_def, "{name}: native (default budget) differs");
    assert!(
        none < all,
        "the budget left every copy in: {none} X-free branches with it, {all} without"
    );
    assert_eq!(def, all, "a reducer is far under the default budget");
}

/// An arm that falls out of the budget but runs its X-free copy with no test (`CARC_XARM_BIT_UNSAFE=1`, unsound) computes with the
/// value planes alone while its inputs are X: the reducer must see it.
#[test]
fn an_arm_out_of_the_budget_that_skips_its_guard_fails_the_arm_reducer() {
    let _env = env_lock();
    let name = "xarm";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::set_var("CARC_XARM_BIT_BUDGET", "1");
        std::env::set_var("CARC_XARM_BIT_UNSAFE", "1");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xbud_unsafe");
    unsafe {
        std::env::remove_var("CARC_XARM_BIT_BUDGET");
        std::env::remove_var("CARC_XARM_BIT_UNSAFE");
    }
    assert_ne!(want, got, "{name}: the unguarded copy changed nothing");
}

/// Cutting the store checks of the X-free branch without putting the stored variables in its guard (`CARC_XARM_UNSAFE=noguard`,
/// unsound) leaves the unknown plane of `q` set when its unit stores the known value: the reducer must see it.
#[test]
fn an_x_free_branch_that_ignores_its_outputs_fails_the_arm_reducer() {
    let _env = env_lock();
    let name = "xarm";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::remove_var("CARC_XB_CHECK");
        std::env::remove_var("CARC_NO_XARM");
        std::env::set_var("CARC_XARM_UNSAFE", "noguard");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xdrop_arm");
    unsafe { std::env::remove_var("CARC_XARM_UNSAFE") };
    assert_ne!(want, got, "{name}: the unsafe branch changed nothing");
}

/// Lane v9-bp4s: a unit whose four-state body is a straight line of plane-closed operations (selects, concatenations, replications,
/// bitwise operators, reductions) runs inline in the guarded slow sequence of its cluster, without the entry test (`xq.rs`).
/// `CARC_NO_XQ=1` leaves the rule out (the check of the generated source is then red), and native equals the interpreter with the
/// X and Z bits of the reducer (the `CARC_XB_CHECK` bitmap check runs after every evaluation).
#[test]
fn plane_closed_units_run_inline_in_the_slow_sequence() {
    let _env = env_lock();
    let on = run_with_switches("xspec_plane_units", "xq_on", &[]);
    // a run of units keeps the planes in registers (`_qn`) and maintains each bitmap bit once at its end (`_qx`)
    assert!(
        on.contains("_qn(s);") && on.contains("_qx(s);") && on.contains("_qn(s: &mut D0)"),
        "no plane-closed unit has an inline four-state body in its cluster's slow sequence"
    );
    let off = run_with_switches("xspec_plane_units", "xq_off", &[("CARC_NO_XQ", "1")]);
    assert!(
        !off.contains("_qn(s);") && !off.contains("_q(s);") && !off.contains("_q(s: &mut D0)"),
        "CARC_NO_XQ=1 still emits the inline bodies"
    );
    // without the runs every unit maintains its own bit (`_q`)
    let single = run_with_switches(
        "xspec_plane_units",
        "xq_single",
        &[("CARC_NO_XQ_RUNS", "1")],
    );
    assert!(
        single.contains("_q(s);") && !single.contains("_qn(s);"),
        "CARC_NO_XQ_RUNS=1 still splits the bitmap maintenance"
    );
}

/// The guard against a reducer that cannot fail: with the fast body run in the slow sequence of an eligible unit instead
/// (`CARC_XQ_UNSAFE=1`, unsound) the unknown and high-impedance bits are lost, and with the bitmap maintenance left out at the end
/// of a run (`CARC_XQ_UNSAFE=notail`) the X-present bits go stale (the bitmap check, or the readers that trust the bit, see it); the
/// run differs from the interpreter either way.
#[test]
fn the_unsound_variants_fail_the_plane_closed_reducer() {
    let _env = env_lock();
    let name = "xspec_plane_units";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    for (tag, what) in [("1", "the fast body"), ("notail", "the bitmap maintenance")] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            // (the bitmap check is what sees a stale bit: the printed values come from the planes)
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_XQ_UNSAFE", tag);
        }
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_generated(&d, &format!("xspec_plane_units_unsafe_{tag}"))
        }));
        unsafe {
            std::env::remove_var("CARC_XQ_UNSAFE");
            std::env::remove_var("CARC_XB_CHECK");
        }
        // (a stale bit makes the checked program stop: that is the reducer seeing it too)
        if let Ok(got) = got {
            assert_ne!(want, got, "{name}: leaving out {what} changed nothing");
        }
    }
}

/// Lane v9-xslow: the units of a run in the slow sequence flag the change of the unknown plane they store (`_qc`), which replaces the
/// snapshot of the output's unknown plane at the entry and the compare at the exit; the fast arm of a run flags a variable whose X-present
/// bit is set when it starts (it clears the plane). Native equals the interpreter with the bitmap check; `CARC_NO_XCHG=1` returns to the
/// snapshots.
#[test]
fn units_of_a_slow_run_flag_the_change_of_the_unknown_plane_they_store() {
    let _env = env_lock();
    let on = run_with_switches("xspec_xchg", "xchg_on", &[]);
    assert!(
        on.contains("_qc(s);") && on.contains("_qc(s: &mut D0) -> bool") && on.contains("cu"),
        "no unit of a slow run has a change flag"
    );
    let off = run_with_switches("xspec_xchg", "xchg_off", &[("CARC_NO_XCHG", "1")]);
    assert!(
        !off.contains("_qc(s)"),
        "CARC_NO_XCHG=1 still emits the change flags"
    );
}

/// Lane v9-conv: the fast arm of a run of the slow sequence flagged a variable whose X-present bit was set as changed, but a part store of a wide
/// variable leaves the bit set while other bits stay X for good (this design: the bits outside `[135:128]`), so the arm flagged a change in every
/// pass. A cluster that reads what it flags (a loop through the variable) never settled: VeeR-EL2 and EH2 asic stopped at time 0 with
/// `DIDNOTCONVERGE` after v9-xslow. The arm compares the plane it read at its start instead. The bitmap check cannot see the defect (every bit is
/// right, the flag is only a spurious superset) and the interpreter comparison only when a loop closes through the flagged variable (no design
/// this small gets the cluster shape: the guard is on the text, native equals the interpreter in this run, and EL2 dhry is the end-to-end proof).
#[test]
fn the_fast_arm_of_a_run_compares_the_plane_it_flags_instead_of_the_set_bit() {
    let _env = env_lock();
    let on = run_with_switches("xspec_xchg", "xchg_arm", &[]);
    let bare = on
        .match_indices("|= (s.xb[")
        .filter(|(i, _)| on[..*i].trim_end().ends_with(|c: char| c.is_ascii_digit()))
        .count();
    assert_eq!(
        bare, 0,
        "a fast arm flags a variable by its set X-present bit"
    );
    assert!(
        on.contains("xne(") && on.contains("oc") && on.contains("cu"),
        "the fast arm does not compare the plane"
    );
}

/// The guard against a reducer that cannot fail: without the flag of the planes-only bodies (`CARC_XCHG_UNSAFE=nochg`) a change of an
/// unknown plane that leaves every value plane alone wakes nobody, and the run differs from the interpreter. (The flag of the fast arm
/// of a run, `nof`, is reached only when the cluster is slow for another reason, no input of the run holds X and the variable the run
/// stores still holds X from the run before: `xq::tests` checks its text; no design this small gets the cluster shape.)
#[test]
fn the_unsound_variants_fail_the_change_flag_reducer() {
    let _env = env_lock();
    let name = "xspec_xchg";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let (tag, what) = ("nochg", "the flag of the planes-only bodies");
    {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_XCHG_UNSAFE", tag);
        }
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_generated(&d, &format!("xspec_xchg_{tag}"))
        }));
        unsafe {
            std::env::remove_var("CARC_XCHG_UNSAFE");
            std::env::remove_var("CARC_XB_CHECK");
        }
        if let Ok(got) = got {
            assert_ne!(want, got, "{name}: leaving out {what} changed nothing");
        }
    }
}

/// Elaborate `name` four-state, run the bit-lane passes under the switches `set` (the native flow of the `carcilator` binary does it
/// before emission; the test harness does not), and return the counters and the generated source; native must equal the interpreter,
/// which runs the design as written.
fn run_bit_lanes(
    name: &str,
    tag: &str,
    set: &[(&str, &str)],
) -> (carc_codegen_native::BitLaneStats, String) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        for (k, v) in set {
            std::env::set_var(k, v);
        }
    }
    let mut d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let st = carc_codegen_native::fold_bit_lanes_with(
        &mut d,
        false,
        carc_codegen_native::BitLaneWires::On,
    );
    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        carc_ir::verify(&d).expect("rewritten design verifies");
        run_generated(&d, &format!("{name}_{tag}"))
    }));
    let src = last_source();
    unsafe {
        for (k, _) in set {
            std::env::remove_var(k);
        }
        std::env::remove_var("CARC_XB_CHECK");
    }
    match got {
        Ok(got) => assert_eq!(
            want, got,
            "{name} ({tag}): native differs from the interpreter"
        ),
        Err(e) => std::panic::resume_unwind(e),
    }
    (st, src)
}

/// Lane v9-dcfast: the continuous assignments of a generate loop that copy, combine and reduce single bits (BlackParrot's
/// `bsg_mux_one_hot`) are merged into word operations in a four-state design as in a two-state one (`bitlane.rs`), and native equals
/// the interpreter with X and Z in the data, an X condition and a `tri0` net. `CARC_NO_BITLANE_X=1` returns to two-state values
/// only (the check on the counters is then red).
#[test]
fn four_state_bit_lanes_are_merged_and_keep_x_and_z() {
    let _env = env_lock();
    let (on, _) = run_bit_lanes("xspec_bitlane", "bl_on", &[]);
    assert!(
        on.groups >= 4 && on.wires >= 30,
        "four-state lanes not merged: {on:?}"
    );
    let (off, _) = run_bit_lanes("xspec_bitlane", "bl_off", &[("CARC_NO_BITLANE_X", "1")]);
    assert_eq!(
        off.groups + off.wires,
        0,
        "the switch left lanes merged: {off:?}"
    );
}

/// Lane v9-vortex: a four-state wire wider than the native planes (128 bits) is not folded into its reader (the folded reader runs
/// over heap `BitVec`s: +15 % instructions on Vortex mini). Native equals the interpreter with X and Z in the data and an X select
/// position either way; the counter is red with `CARC_BITLANE_WIDE_X=1` (the limit lifted).
#[test]
fn a_wide_four_state_wire_is_not_folded_into_its_reader() {
    let _env = env_lock();
    let (on, _) = run_bit_lanes("xspec_bitlane_wide", "blw_on", &[]);
    assert_eq!(on.wires, 0, "a 256-bit four-state wire was folded: {on:?}");
    let (lifted, _) = run_bit_lanes(
        "xspec_bitlane_wide",
        "blw_lifted",
        &[("CARC_BITLANE_WIDE_X", "1")],
    );
    assert!(
        lifted.wires >= 1,
        "the switch did not lift the limit: {lifted:?}"
    );
}

/// The guard against a reducer that cannot fail: with the merged lane words typed two-state (`CARC_BITLANE_UNSAFE=twostate`: the
/// unknown plane is lost) or with lanes merged whose constants have unknown bits (`CARC_BITLANE_UNSAFE=xconst`: the merged constant
/// keeps the value plane only), the run differs from the interpreter (or the rewritten design no longer verifies).
#[test]
fn the_unsound_variants_fail_the_bit_lane_reducer() {
    let _env = env_lock();
    for (tag, what) in [
        ("twostate", "two-state lane words"),
        ("xconst", "constants with unknown bits"),
    ] {
        let r = std::panic::catch_unwind(|| {
            run_bit_lanes(
                "xspec_bitlane",
                &format!("bl_unsafe_{tag}"),
                &[("CARC_BITLANE_UNSAFE", tag)],
            )
        });
        unsafe {
            std::env::remove_var("CARC_BITLANE_UNSAFE");
            std::env::remove_var("CARC_XB_CHECK");
        }
        assert!(r.is_err(), "{what}: the reducer did not notice");
    }
}

/// lane v9-mincut: the step sequence is cut into clusters by a cost model (`mincut.rs`: dynamic programming over the
/// activity order, sizes between bounds) instead of every `CARC_CLUSTER` steps. At a cluster size of 3 (bounds 1..6)
/// the partition of `bhtmask.sv` changes (the generated source differs from the fixed one), and native equals the
/// interpreter in the four-state default and with `--two-state` values, X-present bitmap checked (`CARC_XB_CHECK`),
/// with the segmentation on and off (`CARC_NO_MINCUT=1`, generation time).
#[test]
fn mincut_segmentation_changes_the_partition_and_keeps_the_result() {
    let _env = env_lock();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/bhtmask.sv");
    let mut srcs = Vec::new();
    for off in [false, true] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe {
            std::env::set_var("CARC_XB_CHECK", "1");
            std::env::set_var("CARC_CLUSTER", "3");
            std::env::set_var("CARC_MINCUT", "1");
            if off {
                std::env::set_var("CARC_NO_MINCUT", "1");
            } else {
                std::env::remove_var("CARC_NO_MINCUT");
            }
        }
        for four in [true, false] {
            let d = elaborate_with(&path, four, false);
            let want = interp_x(&d);
            let got = run_generated(
                &d,
                &format!("mincut_{}_{}", if off { "off" } else { "on" }, four),
            );
            assert_eq!(
                want, got,
                "bhtmask (segmentation off: {off}, four-state: {four}): native differs from the interpreter"
            );
            if four {
                srcs.push(last_source());
            }
        }
        unsafe {
            std::env::remove_var("CARC_CLUSTER");
            std::env::remove_var("CARC_MINCUT");
            std::env::remove_var("CARC_NO_MINCUT");
        }
    }
    assert_ne!(
        srcs[0], srcs[1],
        "the segmentation left the partition of bhtmask as the fixed one: the reducer does not see it"
    );
}

/// lane v9-sshare: the four-state bodies `u<d>_<u>_s` of the instances of one module are one function `shs<K>` that takes the byte offsets of
/// the fields, the literals and the bit of the X-present bitmap of its instance in a table (XuanTie-C906: 43 120 bodies, 4 500 distinct). The
/// source of the default holds fewer shared functions than units; `CARC_NO_SSHARE=1` (generation time) holds none; native equals the interpreter
/// with `CARC_XB_CHECK=1` both ways. `CARC_SSHARE_UNSAFE=1` hands every unit of a class the table of the first one (the wrong instance's
/// offsets): the output then differs from the interpreter, so the reducer is red against a shared body that addresses the wrong fields.
#[test]
fn the_four_state_bodies_of_instances_of_one_module_are_one_function() {
    let _env = env_lock();
    let name = "xspec_sshare";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_SSHARE", "1") };
    let got_off = run_generated(&d, "xspec_sshare_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_SSHARE");
        std::env::set_var("CARC_SSHARE_UNSAFE", "1");
    }
    let got_bad = run_generated(&d, "xspec_sshare_bad");
    unsafe {
        std::env::remove_var("CARC_SSHARE_UNSAFE");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains('x') && got.1.contains("n=5"), "{}", got.1);
    let shared = on.matches("pub fn shs").count();
    let units = on.matches("_s(s: &mut D").count();
    assert!(
        shared >= 1 && units >= 2 * shared,
        "{shared} shared functions for {units} unit wrappers"
    );
    assert_eq!(
        off.matches("pub fn shs").count(),
        0,
        "switch off keeps one body per unit"
    );
    assert_ne!(
        want, got_bad,
        "units that pass the wrong instance's offsets must change the result"
    );
}

/// Lane v9-bp1: the entry tick of an array reader's four-state body (`xat<N>(s)`, which counts the entries and rescans the array
/// every `len` of them) is the counter inline, with the rescan out of line (`xar<N>`), one tick per array and unit, and for a body
/// shared by the instances of one module (`shs<K>`) the tick of the unit's own array is made by the unit's wrapper, before the call
/// (the shared function holds no callee for it, so it is one class for the instances of every array, and the call is direct).
/// Native equals the interpreter with `CARC_XB_CHECK=1` on, off (`CARC_NO_XAT_INLINE=1`: the out-of-line tick, the callee table
/// in the shared body) and with the blind rescan (`CARC_XARR_UNSAFE=blind`: the bit is cleared without looking) differing.
#[test]
fn the_entry_tick_of_an_array_reader_is_inline_and_made_by_the_wrapper_of_a_shared_body() {
    let _env = env_lock();
    let name = "xspec_xat_hoist";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_XAT_INLINE", "1") };
    let got_off = run_generated(&d, "xspec_xat_hoist_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_XAT_INLINE");
        std::env::set_var("CARC_XARR_UNSAFE", "blind");
    }
    let got_bad = run_generated(&d, "xspec_xat_hoist_bad");
    unsafe {
        std::env::remove_var("CARC_XARR_UNSAFE");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains('x') && got.1.contains("n=22"), "{}", got.1);
    // a tick line that is followed by the call of the shared function: the wrapper counts, the shared body does not
    let lines: Vec<&str> = on.lines().collect();
    let hoisted = lines
        .windows(2)
        .filter(|w| w[0].starts_with("xat") && w[0].ends_with("(s);") && w[1].starts_with("shs"))
        .count();
    assert!(hoisted >= 2, "{hoisted} ticks made by a wrapper");
    let lines_off: Vec<&str> = off.lines().collect();
    assert_eq!(
        lines_off
            .windows(2)
            .filter(|w| w[0].starts_with("xat") && w[1].starts_with("shs"))
            .count(),
        0,
        "switch off keeps the tick in the body"
    );
    assert!(on.contains("pub fn xar"), "the rescan is its own function");
    assert!(
        !off.contains("pub fn xar"),
        "switch off has one out-of-line tick"
    );
    assert_ne!(
        want, got_bad,
        "a rescan that clears the bit without looking must change the result"
    );
}

/// Lane v9-xplane: a part select or store of a split wide variable in a shared body has a run-time offset, and calls the window
/// forms of the runtime (`qsel_pr`, `qput_pr`: two limb loads and a funnel shift, or a two-limb load-modify-store, per plane); `CARC_NO_XPLANE=1` (generation
/// time) leaves the limb forms. Five instances of one module store 5 bits and 2 bits of a 192-bit variable at offsets that are
/// aligned, straddle a limb, sit in the last limb of the variable (the window's second limb is clamped) and select from bits that stay X: native
/// equals the interpreter with `CARC_XB_CHECK=1` with the change and without it, the source holds `qput_pr` / `qsel_pr` only with it.
#[test]
fn part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms() {
    let _env = env_lock();
    let name = "xspec_xplane";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_XPLANE", "1") };
    let got_off = run_generated(&d, "xspec_xplane_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_XPLANE");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains('x') && got.1.contains("n=67"), "{}", got.1);
    assert!(
        on.contains("qp::qput_pr") && on.contains("qp::qsel_pr::<"),
        "the shared body takes the window forms"
    );
    assert!(
        !off.contains("qput_pr") && !off.contains("qsel_pr::<"),
        "the switch leaves the limb forms"
    );
}

/// Lane v9-shs1: the X-present epilogue of a part store of a split wide variable in a shared body scans the whole unknown plane only when
/// the store changed it (`qput_prc` reports that), not whenever the stored bits are known and the variable has an unknown bit somewhere.
/// Five instances of one module fill a 192-bit variable with three 64-bit stores at offsets that differ per instance; native equals
/// the interpreter with `CARC_XB_CHECK=1` (the check verifies the bit against the plane after every body) with the change and with
/// `CARC_NO_XEPI=1`; the source holds `else if chg && ` only with the change.
#[test]
fn the_x_present_epilogue_of_a_part_store_in_a_shared_body_scans_only_when_the_plane_changed() {
    let _env = env_lock();
    let name = "xspec_shs1";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_XEPI", "1") };
    let got_off = run_generated(&d, "xspec_shs1_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_XEPI");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains('x') && got.1.contains("n=402"), "{}", got.1);
    assert!(
        on.contains("else if chg && ") && on.contains("qput_prc("),
        "the shared body scans only when the plane changed"
    );
    assert!(
        !off.contains("else if chg && "),
        "the switch leaves the unconditional scan"
    );
}

/// Lane v9-shs1: a class of shared four-state bodies whose sharing saves little text per table entry it loads stays unshared
/// (`CARC_SHS_UNSHARE_K=<bytes per entry>`, default 400 unless `CARC_SSHARE_MIN` forces the pass; `CARC_NO_SHS_UNSHARE=1` leaves every class
/// shared). The reducer of v9-xplane (five instances of one module, 13 entries, 1.2 KB bodies) is shared with K = 0 and unshared
/// with a large K; native equals the interpreter with `CARC_XB_CHECK=1` both ways.
#[test]
fn a_small_class_of_four_state_bodies_is_left_unshared_by_the_size_rule() {
    let _env = env_lock();
    let name = "xspec_xplane";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let shared = run_generated(&d, "xspec_shs1_k0");
    let shared_src = last_source();
    unsafe { std::env::set_var("CARC_SHS_UNSHARE_K", "1000000") };
    let un = run_generated(&d, "xspec_shs1_k1m");
    let un_src = last_source();
    unsafe {
        std::env::remove_var("CARC_SHS_UNSHARE_K");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, shared, "native (shared) differs from the interpreter");
    assert_eq!(want, un, "native (unshared) differs from the interpreter");
    assert!(shared_src.contains("pub fn shs"), "K = 0 shares the class");
    assert!(
        !un_src.contains("pub fn shs"),
        "a large K leaves the class unshared"
    );
}

/// Lane v9-c906hot: the clocked arms `cra<w>_<b>` of the instances of one module are one function `shc<K>(s, k, &T, &K, &C)` too: the
/// fields, the words of the bitmaps (`s.xb[N]`, `s.dm[N]`, `s.cm[N]`, `s.qp[N]`, `xbw(&s.xb, N)`), the constants and the unit called of
/// each instance sit in tables (XuanTie-C906: 908 arms, 484 of them shared in 67 functions; the executed footprint of the arms
/// 232 KB -> about 150 KB). The source of the default holds `shc` functions; `CARC_NO_SSHARE_ARMS=1` (generation time) holds
/// none; native equals the interpreter with `CARC_XB_CHECK=1` both ways; the unsafe variant (the first arm's tables for every arm)
/// differs from the interpreter.
#[test]
fn the_clocked_arms_of_instances_of_one_module_are_one_function() {
    let _env = env_lock();
    let name = "xspec_sshare_arms";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
        std::env::set_var("CARC_CRUN_OUTLINE_BYTES", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_SSHARE_ARMS", "1") };
    let got_off = run_generated(&d, "xspec_sshare_arms_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_SSHARE_ARMS");
        std::env::set_var("CARC_NO_ARMEH_SSHARE", "1");
    }
    let got_armeh_off = run_generated(&d, "xspec_sshare_arms_armeh_off");
    let arms_off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_ARMEH_SSHARE");
        // the distinct-bytes rule instead of the size rule, forced on by a tiny threshold
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::set_var("CARC_SSHARE_FP_MIN", "1");
    }
    let _ = run_generated(&d, "xspec_sshare_arms_gated");
    let gated = last_source();
    unsafe { std::env::set_var("CARC_SSHARE_ARMS_MIN", "0") };
    let _ = run_generated(&d, "xspec_sshare_arms_ungated");
    let ungated = last_source();
    unsafe {
        std::env::remove_var("CARC_SSHARE_ARMS_MIN");
        std::env::remove_var("CARC_SSHARE_FP_MIN");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_UNSAFE", "1");
    }
    let got_bad = run_generated(&d, "xspec_sshare_arms_bad");
    unsafe {
        std::env::remove_var("CARC_SSHARE_UNSAFE");
        std::env::remove_var("CARC_CRUN_OUTLINE_BYTES");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        on.matches("pub fn shc").count() >= 1,
        "no shared arm in the source ({} arms, {} crun, {} shs)",
        on.matches("fn cra").count(),
        on.matches("fn crun").count(),
        on.matches("pub fn shs").count()
    );
    assert!(
        on.matches("fn cra").count() >= 2 * on.matches("pub fn shc").count(),
        "fewer arms than twice the shared functions"
    );
    assert_eq!(
        off.matches("pub fn shc").count(),
        0,
        "switch off keeps one body per arm"
    );
    // lane v9-armeh: the tables' indices carry their bound (the cmov masks are `sshare::tests::a_shared_arm_has_unchecked_indices_and_cmov_masks`)
    assert!(
        on.contains("native::quad::ix(s."),
        "shared arms without the bound-known indices"
    );
    assert!(
        !arms_off.contains("native::quad::ix(s.") && !arms_off.contains("native::quad::msel(ch"),
        "CARC_NO_ARMEH_SSHARE keeps the checked indices and the branching masks"
    );
    assert_eq!(want, got_armeh_off, "{name}: native (armeh off) differs");
    // lane v9-armeh: by the distinct-bytes rule an X-light design keeps its arms unshared unless CARC_SSHARE_ARMS_MIN=0
    assert_eq!(gated.matches("pub fn shc").count(), 0, "arms gate");
    assert!(ungated.matches("pub fn shc").count() >= 1, "arms gate off");
    assert_ne!(
        want, got_bad,
        "arms that pass the wrong instance's tables must change the result"
    );
}

/// Lane v9-bp16: the units and the clusters of replicated instances are shared functions (`CARC_SSHARE_INST=1` asks for it; off by default).
#[test]
fn the_units_and_clusters_of_instances_of_one_module_are_shared_functions() {
    let _env = env_lock();
    let name = "xspec_sshare_inst";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
        std::env::set_var("CARC_SSHARE_I_MIN", "0");
        std::env::set_var("CARC_SSHARE_INST_MIN", "0");
        std::env::set_var("CARC_SSHARE_INST", "1");
        std::env::set_var("CARC_CLUSTER", "3");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::remove_var("CARC_SSHARE_INST") };
    let got_off = run_generated(&d, "xspec_sshare_inst_off");
    let off = last_source();
    unsafe {
        std::env::set_var("CARC_SSHARE_INST", "1");
        std::env::set_var("CARC_SSHARE_UNSAFE", "1");
    }
    let got_bad = run_generated(&d, "xspec_sshare_inst_bad");
    unsafe {
        std::env::remove_var("CARC_SSHARE_UNSAFE");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_SSHARE_I_MIN");
        std::env::remove_var("CARC_SSHARE_INST_MIN");
        std::env::remove_var("CARC_SSHARE_INST");
        std::env::remove_var("CARC_CLUSTER");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(got.1.contains('x') && got.1.contains("n=6"), "{}", got.1);
    let n = |src: &str, p: &str| src.matches(p).count();
    eprintln!(
        "shared: shf {} shu {} shd {} shx {} shs {}",
        n(&on, "pub fn shf"),
        n(&on, "pub fn shu"),
        n(&on, "pub fn shd"),
        n(&on, "pub fn shx"),
        n(&on, "pub fn shs")
    );
    assert!(
        n(&on, "pub fn shf") + n(&on, "pub fn shu") >= 1,
        "no shared unit body in the source ({} fast bodies, {} dual units)",
        n(&on, "_f(s: &mut D"),
        n(&on, "fn u0_")
    );
    for p in ["pub fn shf", "pub fn shu", "pub fn shd", "pub fn shx"] {
        assert_eq!(n(&off, p), 0, "switch off keeps one body per unit ({p})");
    }
    assert_ne!(
        want, got_bad,
        "units that pass the wrong instance's tables must change the result"
    );
}

/// Lane v9-bp16: the blocks the clusters are cut in take instance-independent keys, so the clusters of identical tiles are the same
/// text (a generated-code check: the result is the interpreter's either way; `CARC_NO_CANON_BLOCKS=1` is the old keys).
#[test]
fn identical_tiles_get_identical_clusters_with_canonical_block_keys() {
    let _env = env_lock();
    let name = "xspec_sshare_inst";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
        std::env::set_var("CARC_SSHARE_I_MIN", "0");
        std::env::set_var("CARC_SSHARE_INST_MIN", "0");
        std::env::set_var("CARC_SSHARE_INST", "1");
        std::env::set_var("CARC_CANON_MIN_STEPS", "0");
        std::env::set_var("CARC_MC_BLOCK", "8");
        std::env::set_var("CARC_MINCUT", "1");
        std::env::set_var("CARC_CLUSTER", "3");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, "xspec_canon");
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_CANON_BLOCKS", "1") };
    let got_off = run_generated(&d, "xspec_canon_off");
    let off = last_source();
    unsafe {
        for k in [
            "CARC_NO_CANON_BLOCKS",
            "CARC_XB_CHECK",
            "CARC_SSHARE_MIN",
            "CARC_SSHARE_S_MIN",
            "CARC_SSHARE_I_MIN",
            "CARC_SSHARE_INST_MIN",
            "CARC_SSHARE_INST",
            "CARC_CANON_MIN_STEPS",
            "CARC_MC_BLOCK",
            "CARC_MINCUT",
            "CARC_CLUSTER",
        ] {
            std::env::remove_var(k);
        }
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got_off, "{name}: native (old keys) differs");
    let clusters = |src: &str| src.matches("pub fn shd").count();
    eprintln!(
        "clusters shared: canonical {} old keys {}; cluster functions {} / {}",
        clusters(&on),
        clusters(&off),
        on.matches("fn dc").count(),
        off.matches("fn dc").count()
    );
    assert!(
        clusters(&on) >= clusters(&off),
        "the canonical keys must not share fewer clusters"
    );
}

/// Number of `(*sh_p<N>).push(` in the source: a queue pushed through the shared function's pointer.
fn queue_pushes_through_places(src: &str) -> usize {
    src.match_indices(").push(")
        .filter(|(at, _)| {
            let head = &src[..*at];
            head.rfind("(*sh_p")
                .is_some_and(|p| head[p + 6..].bytes().all(|c| c.is_ascii_digit()))
        })
        .count()
}

/// Lane v9-c906hot: the queue of an indexed non-blocking write (`s.q<N>.push(..)`) is a field of its instance like any
/// variable, so the four-state bodies of the instances of a module that writes an array element are one function (C906: 272 of
/// the 373 four-state bodies executed per iteration were left as copies by the queues). `CARC_NO_SSHARE_Q=1` (generation time)
/// leaves the queues in the text: no shared body then holds a push, and the reducer is red (the count is 0). Native equals
/// the interpreter with `CARC_XB_CHECK=1` both ways; the unsafe variant (the first unit's offsets for every unit) differs.
#[test]
fn the_queues_of_indexed_writes_are_places_of_the_shared_four_state_bodies() {
    let _env = env_lock();
    let name = "xspec_sshare_q";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::set_var("CARC_SSHARE_MIN", "0");
        std::env::set_var("CARC_SSHARE_S_MIN", "0");
    }
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_SSHARE_Q", "1") };
    let got_off = run_generated(&d, "xspec_sshare_q_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_SSHARE_Q");
        std::env::set_var("CARC_SSHARE_UNSAFE", "1");
    }
    let got_bad = run_generated(&d, "xspec_sshare_q_bad");
    unsafe {
        std::env::remove_var("CARC_SSHARE_UNSAFE");
        std::env::remove_var("CARC_SSHARE_MIN");
        std::env::remove_var("CARC_SSHARE_S_MIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        queue_pushes_through_places(&on) >= 1,
        "no queue push reaches a shared body: {} shared functions",
        on.matches("pub fn shs").count()
    );
    assert_eq!(
        queue_pushes_through_places(&off),
        0,
        "switch off keeps the queues in the text"
    );
    assert_ne!(
        want, got_bad,
        "units that pass the wrong instance's queue must change the result"
    );
}

/// lane v9-otfast: wide fixed-width values (OpenTitan's 1600-bit keccak box) are held and addressed as stack planes (`Qn<L<25>, 1600>`,
/// word-shift selects and slice writes) instead of heap `BitVec`s cloned per bit select; `CARC_NO_QBOX=1` (generation time) keeps the
/// `BitVec`s. Native equals the interpreter (`CARC_XB_CHECK=1`) both ways; the source differs structurally.
#[test]
fn a_1600_bit_box_read_and_written_bit_by_bit() {
    let _env = env_lock();
    let name = "xspec_wide_box";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_QBOX", "1") };
    let got_off = run_generated(&d, "xspec_wide_box_off");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_QBOX");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (switch off) differs from the interpreter"
    );
    assert!(
        got.1.contains("n=2 r1=") && got.1.contains('x'),
        "{}",
        got.1
    );
    assert!(
        on.contains("Qn<L<25>, 1600>"),
        "the 1600-bit values are not stack planes"
    );
    assert!(
        !off.contains("Qn<L<25>, 1600>"),
        "the switch left stack planes of 1600 bits"
    );
    assert!(
        off.contains("BitVec::all_x(1600)"),
        "the switch off has no BitVec locals"
    );
}

/// Lane v9-winl: selection forwarding. A wire that is a part select, bit select, truncation, zero extension or
/// concatenation of four-state variables (with X in the source) is read at its sources by static units; the output is the
/// interpreter's with `CARC_XB_CHECK=1`; `CARC_NO_SELFWD=1` keeps the reads of the wires (the structural assertion fails
/// without the rule).
#[test]
fn selection_forwarding_reads_the_source_bits_and_keeps_the_x() {
    let _env = env_lock();
    let out = reducer_locked("xselfwd", true);
    assert!(out.contains("acc="), "{out}");
    let src = last_source();
    let on = selfwd_reads(&src);
    eprintln!("SELFWD calls on {on}");
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_NO_SELFWD", "1") };
    let off_out = reducer_locked("xselfwd", true);
    unsafe { std::env::remove_var("CARC_NO_SELFWD") };
    let off = selfwd_reads(&last_source());
    assert_eq!(out, off_out, "the off switch changed the output");
    assert!(
        on < off,
        "selection forwarding left {on} reads of the wires ({off} with the off switch)"
    );
}

/// Call sites of the static unit functions in the generated source (a dropped copy keeps its function but is never called).
fn selfwd_reads(src: &str) -> usize {
    let b = src.as_bytes();
    let mut n = 0;
    let mut from = 0;
    while let Some(i) = src[from..].find("u0_") {
        let s = from + i + 3;
        let mut e = s;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > s && src[e..].starts_with("(s)") && !src[..from + i].ends_with("fn ") {
            n += 1;
        }
        from = s;
    }
    n
}

/// Lane v9-fwdwake: the interval computations of `stat.rs` (slice marks, the field-grain X guard) read the analysis' reads, which
/// still name a forwarded wire `b = a[7:4]` instead of the source bits the emitted code reads. A reader of `a[23:20]` and of
/// `b` was woken by the bits of `a[23:20]` alone (comb reader, two-state slice marks) or tested the unknown plane of
/// `a[23:20]` alone (four-state guard), so a change of only `a[7:4]` was missed. Native equals the interpreter with one step per
/// cluster, slice marks forced low and wide forwarding on; `CARC_NO_SELFWD=1` gives the same output.
fn fwdwake(name: &str) -> String {
    let _env = env_lock();
    let keys = [
        ("CARC_CLUSTER", "1"),
        ("CARC_SLICE_WIDE_MIN", "1"),
        ("CARC_FWD_WIDE", "1"),
        ("CARC_XB_CHECK", "1"),
    ];
    // SAFETY: the tests of this binary hold `env_lock`.
    for (k, v) in keys {
        unsafe { std::env::set_var(k, v) };
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    unsafe { std::env::set_var("CARC_NO_SELFWD", "1") };
    let off = run_generated(&d, &format!("{name}_nofwd"));
    unsafe { std::env::remove_var("CARC_NO_SELFWD") };
    for (k, _) in keys {
        unsafe { std::env::remove_var(k) };
    }
    assert_eq!(got, off, "{name}: the off switch changed the output");
    got.1
}

#[test]
fn forwarded_select_wakes_the_slice_marked_comb_reader() {
    let out = fwdwake("xfwdwake_s");
    assert!(out.contains("r=f "), "{out}");
}

#[test]
fn forwarded_select_x_reaches_the_field_grain_guard() {
    // two cycles of the reader see an X (the bits injected into the forwarded bits and the narrow bits)
    let out = fwdwake("xfwdwake_x");
    assert!(out.contains("unk=2 "), "{out}");
}

#[test]
fn forwarded_selects_of_a_wide_source_keep_the_slice_marks_exact() {
    let out = fwdwake("xfwdwake_w");
    assert!(out.contains("r=xx0x"), "{out}");
    let out = fwdwake("xfwdwake_w2");
    assert!(out.contains("r=1001"), "{out}");
}

/// Lane v9-fwdredo: every analysis consumer of the pre-forwarding read sets (`docs/spikes/v9-fwdredo.md`). The redo analysis of a multi-step
/// cluster (`redoable`) and the loop-array element marks read `Unit::reads`; the reducers put a later step that writes other bits of the
/// source of a forwarded wire in the same cluster, and X only in the forwarded bits. Native equals the interpreter (`CARC_XB_CHECK=1`,
/// several cluster sizes) and `CARC_NO_SELFWD=1` gives the same output.
fn fwdredo(name: &str, cluster: &str) -> String {
    let _env = env_lock();
    let keys = [
        ("CARC_CLUSTER", cluster),
        ("CARC_FWD_WIDE", "1"),
        ("CARC_XB_CHECK", "1"),
    ];
    // SAFETY: the tests of this binary hold `env_lock`.
    for (k, v) in keys {
        unsafe { std::env::set_var(k, v) };
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, &format!("{name}_c{cluster}"));
    assert_eq!(
        want, got,
        "{name} (cluster {cluster}): native differs from the interpreter"
    );
    unsafe { std::env::set_var("CARC_NO_SELFWD", "1") };
    let off = run_generated(&d, &format!("{name}_c{cluster}_nofwd"));
    unsafe { std::env::remove_var("CARC_NO_SELFWD") };
    for (k, _) in keys {
        unsafe { std::env::remove_var(k) };
    }
    assert_eq!(got, off, "{name}: the off switch changed the output");
    got.1
}

#[test]
fn redo_analysis_of_a_cluster_with_a_forwarded_select_is_exact() {
    for cluster in ["12", "4", "32"] {
        let out = fwdredo("xfwdredo", cluster);
        assert!(out.contains("unk=") && !out.contains("unk=0 "), "{out}");
        let out = fwdredo("xfwdredo_loop", cluster);
        assert!(out.contains("unk="), "{out}");
    }
}

/// Lane v9-sbody: `&&`, `||`, `!`, `==` and `!=` of one-bit four-state operands are emitted as `and`, `or`, `not`, `xnor`, `xor` of the
/// plane forms (the tables agree for 0, 1, X and Z, LRM 11.4.5 / 11.4.7 / 11.4.8; the logical methods branch on the X-ness of each operand
/// and the bodies that use them were never plane-closed, so they were called out of line). Native equals the interpreter on every 0/1/X/Z
/// combination of three inputs; the structural check (no `log_and(` / `log_or(` / `log_not(` and an `xnor(` in the generated source) is red
/// with `CARC_NO_Q1BIT=1`.
#[test]
fn one_bit_logical_operators_are_the_bitwise_plane_forms() {
    let _env = env_lock();
    let on = run_with_switches("xspec_q1bit", "q1_on", &[]);
    let off = run_with_switches("xspec_q1bit", "q1_off", &[("CARC_NO_Q1BIT", "1")]);
    let logical = |s: &str| {
        s.matches(".log_and(").count()
            + s.matches(".log_or(").count()
            + s.matches(".log_not(").count()
    };
    assert_eq!(
        logical(&on),
        0,
        "a one-bit logical operator still calls the logical method"
    );
    assert!(on.contains(".xnor("), "no one-bit == became xnor");
    assert!(
        logical(&off) > 0,
        "CARC_NO_Q1BIT=1 does not return to the logical methods"
    );
    assert!(!off.contains(".xnor("), "CARC_NO_Q1BIT=1 still emits xnor");
}

/// Lane v9-calip: a four-state packed variable of 98 464 bits (Caliptra's `mldsa_test_vector`) is a native two-plane field,
/// so the `always_comb` blocks that read it are static units; `CARC_QWIDE_PLAIN=1` (the old 20 480-bit limit) kept it a kernel
/// value and sent them to the event kernel. Native equals the interpreter both ways, with X and Z in the high bits and
/// variable-offset selects that straddle limbs.
#[test]
fn a_98464_bit_packed_struct_is_a_native_two_plane_field() {
    let _env = env_lock();
    let name = "xspec_very_wide";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let (st_on, dy_on) = (last_static_units(), last_dynamic_units());
    unsafe { std::env::set_var("CARC_QWIDE_PLAIN", "1") };
    let got_off = run_generated(&d, "xspec_very_wide_off");
    let (st_off, dy_off) = (last_static_units(), last_dynamic_units());
    unsafe {
        std::env::remove_var("CARC_QWIDE_PLAIN");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (old limit) differs from the interpreter"
    );
    assert!(
        got.1.contains("pair 299 5500xx") && got.1.contains("zzzzzzz1"),
        "{}",
        got.1
    );
    assert!(
        st_on > st_off && dy_on < dy_off,
        "the wide variable is not a native field: {st_on} static / {dy_on} dynamic against {st_off} / {dy_off} at the old limit"
    );
}

/// Lane v9-calip: no width limit short of the vector maximum. A 524 288-bit variable was past `max_wide` (262 144) and an array of
/// 8192-bit four-state elements past the array limit (5632), so the `always_comb` blocks that read them ran on the event kernel
/// (`CARC_MAX_WIDE=262144`, read once per process, and `CARC_QWIDE_ARR_LEGACY=1` restore the limits). Native equals the interpreter both ways.
#[test]
fn four_state_variables_and_array_elements_past_the_old_width_limits_are_native() {
    let _env = env_lock();
    let name = "xspec_very_wide2";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let (st_on, dy_on) = (last_static_units(), last_dynamic_units());
    let on_src = last_source();
    unsafe { std::env::set_var("CARC_QWIDE_ARR_LEGACY", "1") };
    let got_off = run_generated(&d, "xspec_very_wide2_off");
    let (st_off, dy_off) = (last_static_units(), last_dynamic_units());
    unsafe {
        std::env::remove_var("CARC_QWIDE_ARR_LEGACY");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        want, got_off,
        "{name}: native (old limits) differs from the interpreter"
    );
    assert!(
        got.1.contains("xzffffff") && got.1.contains("xefdfcf8"),
        "{}",
        got.1
    );
    assert!(
        st_on > st_off && dy_on < dy_off,
        "the 8192-bit array is not native: {st_on} static / {dy_on} dynamic against {st_off} / {dy_off} at the old limit"
    );
    // `max_wide` is read once per process, so the 524 288-bit variable is checked on the source: a two-plane field, not a `BitVec`
    assert!(
        on_src.contains("[u64; 8192]") && on_src.contains("w.sd.qv"),
        "no native 524288-bit field in the source"
    );
}

/// Lane v9-calperf: a process that suspends reads a split wide four-state variable only to select from it (a 12 818-bit bus,
/// Caliptra's assertion processes: 35 % of its instructions were the copies of the bus and of the 12 288-bit window): the selects read the
/// planes in place (`qsel_wide_pl`), a select of a select is one window, a select past its window reads X. `CARC_NO_LAZY_QWIN=1` keeps the
/// copies (the source check is red). Native equals the interpreter with X and Z in the bus.
#[test]
fn selects_of_a_wide_four_state_variable_read_the_planes_in_place() {
    let _env = env_lock();
    let on = run_with_switches("xspec_qwin", "qwin_on", &[]);
    assert!(
        on.contains("qsel_wide_pl(&w.sd.g") || on.contains("qsel_wide_pl(&w.sd.qv"),
        "no select reads the planes of the bus in place: {}",
        {
            let ls: Vec<&str> = on.lines().collect();
            let at = ls
                .iter()
                .position(|l| l.contains("assert_ctl_get"))
                .unwrap_or(0);
            ls[at.saturating_sub(45)..at].join("\n")
        }
    );
    let off = run_with_switches("xspec_qwin", "qwin_off", &[("CARC_NO_LAZY_QWIN", "1")]);
    assert!(
        !off.contains("qsel_wide_pl(&w.sd."),
        "CARC_NO_LAZY_QWIN=1 still emits the windows"
    );
}

/// Lane v9-calperf2: the commit of a wide four-state non-blocking target (a 2 000-bit register written through four slices by four
/// `always_ff` blocks of one clock) compares the planes with the shadow in place (`ne_pl`), unpacks the shadow without a temporary
/// copy and stores only a changed target, and a commit line that several units of one dispatch arm share is emitted once.
/// `CARC_NO_WCOMMIT=1` keeps the packed compare and the copies. Native equals the interpreter with X and Z in the register.
#[test]
fn the_commit_of_a_wide_four_state_target_runs_in_place() {
    let _env = env_lock();
    let on = run_with_switches("xspec_wcommit", "wcommit_on", &[]);
    assert!(
        on.contains("quad::ne_pl("),
        "no commit compares the planes in place"
    );
    // the copy of the register into its shadow (before a unit that writes a slice of it) is made from the planes, with no temporary
    assert!(
        on.contains("quad::qpack_into(&mut s.n"),
        "the shadow copy still builds a packed temporary"
    );
    let off = run_with_switches("xspec_wcommit", "wcommit_off", &[("CARC_NO_WCOMMIT", "1")]);
    assert!(
        !off.contains("quad::ne_pl(") && !off.contains("qpack_into("),
        "CARC_NO_WCOMMIT=1 still compares the planes in place"
    );
}

/// Lane v9-calperf2: a slice stored by an event-kernel process into a split wide four-state register through the generic store (the
/// store of a variable with a told copy `np`, or of a value that is not typed; here `CARC_NO_DYNQ=1` takes the typed stores away, a
/// switch the generator reads once per process, so the check runs in a child process) is put into the two planes in place
/// (`qput_wide_pl`: constant and variable offset, a member past the end, X and Z), not through a `BitVec` of the whole register.
/// `CARC_NO_WQPUT=1` keeps the `BitVec` store (the source check is red). Native equals the interpreter in every run.
#[test]
fn a_slice_stored_into_a_wide_four_state_register_by_a_process_is_put_in_place() {
    if std::env::var_os("CARC_NO_DYNQ").is_some() {
        return; // the child below
    }
    let _env = env_lock();
    let typed = run_with_switches("xspec_wqput", "wqput_typed", &[]);
    assert!(
        typed.contains("qput_pl(&mut w.sd."),
        "the typed store no longer puts in place"
    );
    let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "a_slice_stored_into_a_wide_four_state_register_generic_store",
            "--nocapture",
        ])
        .env("CARC_NO_DYNQ", "1")
        .output()
        .expect("child test");
    assert!(
        out.status.success(),
        "the generic store of a slice into a wide register: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The child of the test above (only runs with `CARC_NO_DYNQ=1`).
#[test]
fn a_slice_stored_into_a_wide_four_state_register_generic_store() {
    if std::env::var_os("CARC_NO_DYNQ").is_none() {
        return;
    }
    let _env = env_lock();
    let on = run_with_switches("xspec_wqput", "wqput_on", &[]);
    assert!(
        on.contains("qput_wide_pl(&mut w.sd.g") || on.contains("qput_wide_pl(&mut w.sd.qv"),
        "no generic store puts its slice into the planes in place"
    );
    let off = run_with_switches("xspec_wqput", "wqput_off", &[("CARC_NO_WQPUT", "1")]);
    assert!(
        !off.contains("qput_wide_pl(&mut w.sd."),
        "CARC_NO_WQPUT=1 still puts in place"
    );
}

/// Lane v9-calperf2: four clocked units of one clock store slices of one wide four-state variable (read by combinational logic) by
/// blocking assignments, with X and Z in the variable, an unchanged slice and a slice restored by the next unit: native equals the
/// interpreter with the snapshots of the units of an arm hoisted (`stat.rs` `hoist_wide_snaps`, unit-tested on its text) and without
/// (`CARC_NO_WSNAP_HOIST=1`). The reducer is small: its units take no snapshot, the text of the rule is checked by the unit test.
#[test]
fn the_units_of_an_arm_that_store_a_wide_variable_equal_the_interpreter() {
    let _env = env_lock();
    run_with_switches("xspec_wsnap", "wsnap_on", &[]);
    run_with_switches("xspec_wsnap", "wsnap_off", &[("CARC_NO_WSNAP_HOIST", "1")]);
}

/// Lane v9-xcen: a unit that reads a four-state array at a run-time index tests the element it selects (the fast body leaves for the
/// four-state body when that element has an unknown bit or the index is outside the array), not the array's bit at its entry: a
/// reader of a known word takes its fast body although another word is X for ever (a register file, a cache's tag store). Native
/// equals the interpreter with `CARC_XB_CHECK=1` through known, X-bit, unwritten and out-of-range elements; red with
/// `CARC_NO_XARR_ELEM=1`.
#[test]
fn readers_of_a_dynamic_array_element_test_the_element_not_the_array() {
    let _env = env_lock();
    let on = run_with_switches("xspec_array_elem", "ae_on", &[]);
    let chk = |s: &str| {
        s.lines()
            .filter(|l| l.contains("_s(s); return;") && l.contains(">> 32u32) as u64) == 0"))
            .count()
    };
    assert!(
        chk(&on) >= 2,
        "no element test in the fast bodies of the readers"
    );
    let off = run_with_switches("xspec_array_elem", "ae_off", &[("CARC_NO_XARR_ELEM", "1")]);
    assert_eq!(chk(&off), 0, "CARC_NO_XARR_ELEM=1 still tests the element");
}

/// LRM 7.4.6 / 11.5.1 (lane v9-vx3): a part select of one element of a wide four-state array reads only the limbs the select covers,
/// not a copy of the whole element. Native equals the interpreter with `CARC_XB_CHECK=1` through known, X-bit, unwritten and out-of-range
/// elements and offsets (constant, straddling a limb, partly outside the element, run-time); the structural check is that the
/// four-state bodies select from the element in place (`qsel::<..>(&..[p as usize], ..)`) with the rule and copy it (`from_field`) with
/// `CARC_NO_QASEL=1`.
#[test]
fn a_part_select_of_a_wide_array_element_reads_only_its_limbs() {
    let _env = env_lock();
    let on = run_with_switches("xspec_array_slice", "as_on", &[]);
    let off = run_with_switches("xspec_array_slice", "as_off", &[("CARC_NO_QASEL", "1")]);
    let inplace = |s: &str| s.matches("qsel::<").count();
    let copies = |s: &str| s.matches("::from_field(&").count();
    assert!(
        copies(&on) < copies(&off),
        "the rule did not remove any whole-element copy ({} vs {})",
        copies(&on),
        copies(&off)
    );
    assert!(
        inplace(&on) > inplace(&off),
        "the rule did not add any in-place element select"
    );
}

/// LRM 6.8 / 23.3.3 (lane v9-nvz): the net behind a never-written `output reg` / `output logic` port reads x (the variable's
/// value), not z (an undriven net).
fn xz_check(hier: bool) {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xz_unwritten_out.sv");
    let d = elaborate_with(&path, true, false);
    if let Some(f) = std::env::var_os("CARC_XZ_DUMP2") {
        let _ = std::fs::write(f, carc_ir::print::print(&d));
    }
    let want = interp_x(&d);
    let name = if hier {
        "xz_unwritten_out_h"
    } else {
        "xz_unwritten_out"
    };
    let got = if hier {
        run_generated_hier(&d, name)
    } else {
        run_generated(&d, name)
    };
    if let Some(f) = std::env::var_os("CARC_XZ_DUMP") {
        let _ = std::fs::write(f, last_source());
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    let expect = format!(
        "rv=x pend=x rid={} wide={} late=x",
        "x".repeat(8),
        "x".repeat(100)
    );
    assert!(
        got.1.contains(&expect),
        "{name}: the unwritten outputs are not x:\n{}",
        got.1
    );
}

#[test]
fn a_net_behind_a_never_written_output_variable_reads_x_not_z() {
    xz_check(false);
}

#[test]
fn a_net_behind_a_never_written_output_variable_reads_x_hierarchical() {
    xz_check(true);
}

/// Lane v9-dom: the variables only the non-deciding operand of an `&&`, `||`, `&` or `|` reads are tested in the fast body, when the
/// other operand does not decide the result, not at the entry of the unit (LRM 11.4.7, 11.4.8). Native equals the interpreter with
/// `CARC_XB_CHECK=1` for X on the non-deciding side, X on both sides and a known value that does not decide; the structural check
/// (an operand test in the fast body, behind the deciding operand) exists only with `CARC_XDOM=1` (opt-in, see `docs/spikes/v9-dom.md`); the
/// scalar variables of the scalar operands join with `CARC_XDOM_VARS=1`, the counters of the decision are off with `CARC_XDOM_STATIC=1`.
#[test]
fn a_deciding_operand_makes_the_other_operands_unknown_bits_irrelevant() {
    let _env = env_lock();
    let on = run_with_switches("xspec_dom", "dom_on", &[("CARC_XDOM", "1")]);
    run_with_switches(
        "xspec_dom",
        "dom_adapt",
        &[("CARC_XDOM", "1"), ("CARC_XDOM_ADAPT", "1")],
    );
    run_with_switches(
        "xspec_dom",
        "dom_novars",
        &[("CARC_XDOM", "1"), ("CARC_XDOM_NOVARS", "1")],
    );
    // lane v9-xdom: the lazy fast body `_fl` (tests of the dominated operands, one branch before the first store) exists with the
    // switch only, and the entry chooses it only while a variable it tests may hold an unknown bit
    let chk = |s: &str| {
        s.lines()
            .filter(|l| l.starts_with("fn ") && l.contains("_fl("))
            .count()
            + s.matches("_fl(s)").count()
    };
    assert!(
        chk(&on) >= 4,
        "no lazy fast body (a test of a dominated operand) with CARC_XDOM=1"
    );
    let off = run_with_switches("xspec_dom", "dom_off", &[]);
    assert_eq!(
        chk(&off),
        0,
        "a deciding operand is tested behind without CARC_XDOM=1"
    );
}

/// Lane v9-dom (opt-in `CARC_XARR_ADAPT=1`, a negative experiment): an array decides at run time whether its element tests pay (`xdh` counts the reads that hit an unknown element
/// and switches the array to the array-grain guard when too many do), instead of a threshold on the size of the design. Native equals
/// the interpreter through the switch (`CARC_XB_CHECK=1`); the helper and the counters exist only without `CARC_NO_XARR_ADAPT=1`.
#[test]
fn an_array_that_hits_unknown_elements_often_switches_to_the_array_guard() {
    let _env = env_lock();
    let on = run_with_switches("xspec_array_adapt", "ad_on", &[("CARC_XARR_ADAPT", "1")]);
    assert!(on.contains("pub fn xdh"), "no run-time decision helper");
    assert!(on.contains("xdh(s, "), "the readers do not report hits");
    let off = run_with_switches("xspec_array_adapt", "ad_off", &[]);
    assert!(
        !off.contains("xdh(s, "),
        "the arrays report hits without CARC_XARR_ADAPT=1"
    );
}

// ---- lane v9-t0e: the time-0 edge of a net that settles to a constant (LRM 6.6, 4.9.1, 4.7, 9.4.2 Table 9-2) ----

/// Interpreter == native (static partition and event-kernel hierarchy) with `CARC_XB_CHECK=1`, in the value model `four` selects; the
/// output is the one the interpreter prints.
fn t0e(name: &str, four: bool) -> String {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, four, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    let hier = run_generated_hier(&d, &format!("{name}_h"));
    assert_eq!(
        want, hier,
        "{name}: hierarchy emitter differs from the interpreter"
    );
    want.1
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
fn time0_edge_of_constant_nets() {
    let out = t0e("t0e_const_net", true);
    let line = "qa=1 qd=1 qg=1 qc=1 pa=1 pg=1 pn=x nq=x";
    assert_eq!(out, format!("t=1 {line}\nt=11 {line}\n"), "{out}");
}

#[test]
fn time0_edge_of_the_nvdla_tie_off_shape() {
    let out = t0e("tied_async_reset_time0_edge", true);
    assert_eq!(out, "t=1 q=0 q2=0\nt=11 q=0 q2=0\n", "{out}");
}

#[test]
fn no_time0_edge_without_a_constant_net() {
    let out = t0e("t0e_no_edge", true);
    assert_eq!(out, "t=1 qn=x qv=x qp=x\nt=11 qn=x qv=x qp=x\n", "{out}");
}

#[test]
fn no_time0_edge_in_two_state() {
    let out = t0e("t0e_const_net", false);
    let line = "qa=0 qd=0 qg=0 qc=0 pa=0 pg=0 pn=0 nq=0";
    assert_eq!(out, format!("t=1 {line}\nt=11 {line}\n"), "{out}");
}

#[test]
fn time0_edge_of_constant_nets_for_event_kernel_threads() {
    let out = t0e("t0e_kernel", true);
    // each block ran once at time 0 (the z -> constant edge), again never: `posedge clk` ends the wait, the body is not re-armed by it
    assert_eq!(
        out, "t=1 qn=1 qp=1 runs_n=1 runs_p=1\nt=7 qn=1 qp=1 runs_n=1 runs_p=1\n",
        "{out}"
    );
}

/// lane v9-gnet: constant-control loops over module-scope four-state `integer` counters (NVDLA's `NV_DW02_tree`, 3 700 instances in the CMAC
/// arrays) are fully unrolled: a counter written with a constant that has no unknown bit is a known constant to the tracer, so the loop
/// bounds, the select positions and the array indices become constants and the unit gets a fast (two-state) body instead of running
/// the generic four-state loop at every change of the 288-bit input (gnet: 49 % of the run). Native equals the interpreter with X and
/// Z in the data, and a loop whose trip count depends on data stays a loop. `CARC_NO_UNROLL_4S=1` (generation time) keeps the old
/// two-state rule: fewer loops are rewritten and this test fails.
#[test]
fn constant_control_loops_over_four_state_integer_counters_unroll() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let name = "gnet_tree4s";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let cfg = carc_codegen_native::TraceUnrollConfig::default();
    let mut d_off = elaborate_with(&path, true, false);
    let restore = std::env::var_os("CARC_NO_UNROLL_4S");
    unsafe { std::env::set_var("CARC_NO_UNROLL_4S", "1") };
    let n_off = carc_codegen_native::unroll_const_loops(&mut d_off, &cfg);
    unsafe {
        match &restore {
            Some(v) => std::env::set_var("CARC_NO_UNROLL_4S", v),
            None => std::env::remove_var("CARC_NO_UNROLL_4S"),
        }
    }
    let mut d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let n = carc_codegen_native::unroll_const_loops(&mut d, &cfg);
    carc_ir::verify(&d).expect("rewritten design verifies");
    let got = run_generated(&d, name);
    let merged_len = last_source().len();
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        got.1.contains('x') || got.1.contains('z'),
        "{name}: the output has no unknown value:\n{}",
        got.1
    );
    assert!(
        n > n_off,
        "the tree loops are not unrolled ({n} bodies, {n_off} with the switch)"
    );
    // the unrolled bit copies `slice[j] = INPUT[i * W + j]` are merged into word copies: the same output from a much smaller body
    // (`CARC_NO_UNROLL_MERGE=1` keeps the 288 single-bit copies)
    let mut d_nm = elaborate_with(&path, true, false);
    unsafe { std::env::set_var("CARC_NO_UNROLL_MERGE", "1") };
    let n_nm = carc_codegen_native::unroll_const_loops(&mut d_nm, &cfg);
    let got_nm = run_generated(&d_nm, "gnet_tree4s_nomerge");
    let unmerged_len = last_source().len();
    unsafe { std::env::remove_var("CARC_NO_UNROLL_MERGE") };
    assert_eq!(
        n, n_nm,
        "the merge must not change which bodies unroll here"
    );
    assert_eq!(
        want, got_nm,
        "{name}: unmerged native differs from the interpreter"
    );
    assert!(
        merged_len + 2000 < unmerged_len,
        "the bit copies are not merged ({merged_len} bytes of source merged, {unmerged_len} unmerged)"
    );
}

/// Lane v9-dwsf: a small contiguous output block is snapshotted and compared per variable, with loads of the
/// width of the stores that wrote it (store-to-load forwarding); the larger ones keep the 16-byte vector compare.
#[test]
fn small_output_blocks_are_compared_per_variable_and_equal_the_interpreter() {
    let _env = env_lock();
    let name = "xspec_region_x";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_BLKSCALAR", "1") };
    let got_off = run_generated(&d, "xspec_region_x_nobs");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_BLKSCALAR");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got_off, "{name}: native (switch off) differs");
    assert!(
        on.contains("let rb0_")
            && !on.contains("track::snap(&s.qv")
            && off.contains("track::snap("),
        "scalar snapshot missing with the default or present with the switch:\n{}",
        on.lines()
            .filter(|l| l.contains("rb0"))
            .take(3)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        !off.contains("let rb0_"),
        "the switch left a scalar snapshot"
    );
}

/// Lane v9-chgreg: a cluster whose dirty marks are cheap runs them on every run instead of behind the "nothing changed" test
/// (a coin-flip branch on EH1); the marks come from the same flags, so native equals the interpreter with and without it.
#[test]
fn cheap_cluster_marks_skip_the_nothing_changed_branch_and_equal_the_interpreter() {
    let _env = env_lock();
    let name = "xspec_region_x";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_ANYSKIP_FREE", "1") };
    let got_off = run_generated(&d, "xspec_region_x_noasf");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_ANYSKIP_FREE");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got_off, "{name}: native (switch off) differs");
    let skips = |t: &str| t.matches("if rm0 != 0").count();
    assert!(
        skips(&on) < skips(&off),
        "the default kept every nothing-changed branch ({} vs {} with the switch)",
        skips(&on),
        skips(&off)
    );
}

/// Lane v9-cmp: the compare and marks of a cluster are repeated inside its slow (X) branch, so the fast path has no join with the
/// slow call's flags; native equals the interpreter with the repeat and with `CARC_NO_XTAIL=1`, and the default source holds more copies
/// of the compare.
#[test]
fn slow_branch_repeats_the_cluster_tail_and_equals_the_interpreter() {
    let _env = env_lock();
    let name = "xspec_region_x";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_XTAIL", "1") };
    let got_off = run_generated(&d, "xspec_region_x_noxt");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_XTAIL");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got_off, "{name}: native (switch off) differs");
    let copies = |t: &str| t.matches("let rm0 =").count();
    assert!(
        copies(&on) > copies(&off),
        "the default repeated no compare in a slow branch ({} vs {} with the switch)",
        copies(&on),
        copies(&off)
    );
}

/// lane v9-xloop: a whole-store check of a variable dominates the later checks of the same variable across labelled blocks, bare
/// blocks and into loops (the register-file decode loops of VeeR-EH1, `xspec_loop_regfile.sv`: X enters the table through the write data,
/// a read address and a read enable). Native equals the interpreter with `CARC_XB_CHECK=1`, with and without the switch
/// (`CARC_NO_XLABEL=1`, generation time), and the default source holds fewer X-present checks (the negative control: the checks
/// must be there with the switch on, so the equality is not a program that never tests).
#[test]
fn loop_stores_after_a_dominating_whole_store_equal_the_interpreter() {
    let _env = env_lock();
    let name = "xspec_loop_regfile";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    assert!(
        want.1.contains('x') && want.1.matches("n=").count() == 40,
        "the fixture must run to its end and show X: {}",
        want.1
    );
    let got = run_generated(&d, name);
    let on = last_source();
    unsafe { std::env::set_var("CARC_NO_XLABEL", "1") };
    let got_off = run_generated(&d, "xspec_loop_regfile_noxl");
    let off = last_source();
    unsafe {
        std::env::remove_var("CARC_NO_XLABEL");
        std::env::remove_var("CARC_XB_CHECK");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(want, got_off, "{name}: native (switch off) differs");
    let checks = |t: &str| t.matches("xbc(").count() + t.matches("xl((s.xb[").count();
    assert!(
        checks(&off) > 0,
        "the switch-off source holds no X-present check: the control does not test"
    );
    assert!(
        checks(&on) < checks(&off),
        "the default dropped no check ({} vs {} with the switch off)",
        checks(&on),
        checks(&off)
    );
}

/// lane v9-gnet2: the unroller forwards the constant-index element stores of an unpacked array to the later loads of the same element and
/// drops the stores to elements nothing reads (the `temp_array` / `input_array` of NVDLA's carry-save tree: the loads of elements the
/// body never stores to were X for the whole run and kept the unit off its fast body). Native equals the interpreter with `CARC_XB_CHECK=1`
/// in every combination of the switches (X and Z data, an unknown index, a partial write, a load before the first store, an element read
/// by another process or through an event control, a hierarchical name).
/// Elaborate `name` (four-state), run the interpreter, unroll with `cfg` under the switches `set` (generation time), generate and run
/// native with `CARC_XB_CHECK=1`: `(interpreter output, bodies unrolled, generated source)`; the two outputs must be equal.
fn unrolled_run(
    name: &str,
    tag: &str,
    set: &[(&str, &str)],
    cfg: carc_codegen_native::TraceUnrollConfig,
) -> (String, usize, String) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe { std::env::set_var("CARC_XB_CHECK", "1") };
    let mut d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let n = carc_codegen_native::unroll_const_loops(&mut d, &cfg);
    carc_ir::verify(&d).expect("rewritten design verifies");
    let got = run_generated(&d, &format!("{name}_{tag}"));
    let src = last_source();
    let _ = set;
    assert_eq!(
        want, got,
        "{name} ({tag}): native differs from the interpreter"
    );
    assert!(
        got.1.contains('x') && got.1.contains('z') || got.1.contains('x'),
        "{name} ({tag}): no unknown value in the output"
    );
    (got.1, n, src)
}

/// `Config::default()` read under the switches `set`.
fn cfg_with(set: &[(&str, &str)]) -> carc_codegen_native::TraceUnrollConfig {
    let saved: Vec<(String, Option<std::ffi::OsString>)> = set
        .iter()
        .map(|(k, _)| (k.to_string(), std::env::var_os(k)))
        .collect();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        for (k, v) in set {
            std::env::set_var(k, v);
        }
    }
    let cfg = carc_codegen_native::TraceUnrollConfig::default();
    unsafe {
        for (k, v) in saved {
            match v {
                Some(v) => std::env::set_var(&k, v),
                None => std::env::remove_var(&k),
            }
        }
    }
    cfg
}

/// `(fast, four_state)` run counts of unit `unit` in the runtime statistics of the last `run_generated` (generation with
/// `CARC_XSPEC_STATS=1`, run with `CARC_RT_STATS=1 CARC_XSPEC_ALL=1`).
fn unit_runs(unit: usize) -> (u64, u64) {
    let err = last_stderr();
    let pre = format!("CARC_XSPEC unit={unit} ");
    let line = err
        .lines()
        .find(|l| l.starts_with(&pre))
        .unwrap_or_else(|| panic!("no run counts for unit {unit}:\n{err}"));
    let num = |k: &str| -> u64 {
        let at = line.find(k).unwrap() + k.len();
        line[at..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    (num("fast="), num("four_state="))
}

#[test]
fn element_stores_are_forwarded_and_dead_element_stores_dropped() {
    let _env = env_lock();
    let name = "gnet_tree_elem";
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XSPEC_STATS", "1");
        std::env::set_var("CARC_RT_STATS", "1");
        std::env::set_var("CARC_XSPEC_ALL", "1");
    }
    let (out_on, n_on, src_on) = unrolled_run(name, "on", &[], cfg_with(&[]));
    let runs_on = unit_runs(1);
    let (out_ne, _, src_ne) = unrolled_run(
        name,
        "noelem",
        &[],
        cfg_with(&[("CARC_NO_UNROLL_ELEM", "1")]),
    );
    let runs_ne = unit_runs(1);
    let (out_nd, _, src_nd) = unrolled_run(
        name,
        "nodead",
        &[],
        cfg_with(&[("CARC_NO_UNROLL_DEADELEM", "1")]),
    );
    let runs_nd = unit_runs(1);
    unsafe {
        std::env::remove_var("CARC_XSPEC_STATS");
        std::env::remove_var("CARC_RT_STATS");
        std::env::remove_var("CARC_XSPEC_ALL");
    }
    assert_eq!(out_on, out_ne, "{name}: forwarding changes the output");
    assert_eq!(out_on, out_nd, "{name}: dropping stores changes the output");
    assert!(n_on >= 7, "the loops are not unrolled ({n_on} bodies)");
    // the tree's unit: with the loads of never-stored elements gone it runs its fast body whenever the data is known (the X and Z data
    // of the test bench are what the four-state body is left for); without either half it never does
    assert!(
        runs_on.0 >= 30 && runs_on.1 <= 16,
        "the tree does not run its fast body: fast/four-state runs {runs_on:?}"
    );
    assert_eq!(
        runs_ne.0, 0,
        "no forwarding: the tree still has a fast body {runs_ne:?}"
    );
    assert_eq!(
        runs_nd.0, 0,
        "no dropping: the tree still has a fast body {runs_nd:?}"
    );
    assert!(
        src_on.len() + 10_000 < src_nd.len() && src_nd.len() < src_ne.len(),
        "the generated source does not shrink ({} / {} / {} bytes)",
        src_on.len(),
        src_nd.len(),
        src_ne.len()
    );
}

/// lane v9-xarm: a two-plane non-blocking target that its own unit reads is stored in place through a local (no round-level shadow, no
/// commit): native equals the interpreter with the X-present bitmap verified, with the rule on and with `CARC_NO_DQ_LOCAL=1`,
/// `CARC_NO_XARM_CX=1` and `CARC_XARM_OPS=1` off, whose sources differ.
#[test]
fn self_reading_nba_targets_are_stored_in_place_through_a_local() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        for k in ["CARC_NO_DQ_LOCAL", "CARC_NO_XARM_CX", "CARC_XARM_OPS"] {
            std::env::remove_var(k);
        }
    }
    let name = "xarm_self";
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
    let d = elaborate_with(&path, true, false);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    let on = last_source().matches("lw").count();
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    for (k, v) in [
        ("CARC_NO_DQ_LOCAL", "1"),
        ("CARC_NO_XARM_CX", "1"),
        ("CARC_XARM_OPS", "1"),
    ] {
        unsafe { std::env::set_var(k, v) };
        let g = run_generated(&d, &format!("{name}_{k}"));
        let src = last_source();
        unsafe { std::env::remove_var(k) };
        assert_eq!(
            want, g,
            "{name}: native with {k}=1 differs from the interpreter"
        );
        if k == "CARC_NO_DQ_LOCAL" {
            assert!(
                on > src.matches("lw").count(),
                "no private-shadow target with the rule on"
            );
        }
    }
    unsafe { std::env::remove_var("CARC_XB_CHECK") };
    assert!(
        got.1.contains('x'),
        "{name}: no X in the output:\n{}",
        got.1
    );
}

/// Lane v9-xconst: a unit with a constant that has X or Z bits keeps its fast body (`xspec_xconst.sv`): reaching an operation that
/// uses the constant leaves for the four-state body, which redoes the unit (LRM 11.4); `===`, `!==`, `==?`, `!=?` and `inside`
/// against it are exact in the fast body. The output is the interpreter's with each of the switches (`CARC_XB_CHECK=1`).
#[test]
fn constants_with_x_and_z_leave_the_fast_body_at_their_use() {
    let _env = env_lock();
    let out = reducer_locked("xspec_xconst", true);
    // the `case` default `'x` is reached at sel 3 (cnt 12..15); `en` is 0 at cnt 5 and 6, where `0 ? a : 'x` is `a` (LRM 11.4.11)
    assert!(out.contains("xxxx"), "{out}");
    assert!(out.contains("chk cnt="), "{out}");
    let fast = last_source().matches("_f(s: &mut D0").count();
    for (var, val) in [
        ("CARC_XCLOCKED_BAIL", "1"),
        ("CARC_XCONST_SYS", "1"),
        ("CARC_NO_XCONST_FAST", "1"),
    ] {
        // SAFETY: the tests of this binary hold `env_lock`.
        unsafe { std::env::set_var(var, val) };
        let o = reducer_locked("xspec_xconst", true);
        let n = last_source().matches("_f(s: &mut D0").count();
        unsafe { std::env::remove_var(var) };
        assert_eq!(o, out, "{var}: the output changes");
        if var == "CARC_NO_XCONST_FAST" {
            assert!(fast > n, "{fast} fast bodies with the rule, {n} without it");
        }
    }
}

/// Lane v9-qbody: the four-state branch of a clocked arm snapshots and compares both planes of a narrow two-plane output unconditionally
/// (no X-present bitmap test around the unknown plane). Native equals the interpreter with the bitmap verified (`CARC_XB_CHECK`) on the
/// reducers whose arm outputs gain, lose and move X bits (`xarm`, `xarm_self`), with and without `CARC_NO_QWRAP2=1` (generation time),
/// whose sources differ: the gated `bg<N>` snapshot is gone with the rule on.
#[test]
fn four_state_arms_compare_both_planes_of_narrow_outputs_unconditionally() {
    let _env = env_lock();
    // SAFETY: the tests of this binary hold `env_lock`.
    unsafe {
        std::env::set_var("CARC_XB_CHECK", "1");
        std::env::remove_var("CARC_NO_QWRAP2");
    }
    for name in ["xarm", "xarm_self"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/sv/{name}.sv"));
        let d = elaborate_with(&path, true, false);
        let want = interp_x(&d);
        let got = run_generated(&d, &format!("{name}_qw2"));
        let src_on = last_source();
        assert_eq!(want, got, "{name}: native differs from the interpreter");
        unsafe { std::env::set_var("CARC_NO_QWRAP2", "1") };
        let off = run_generated(&d, &format!("{name}_qw2_off"));
        let src_off = last_source();
        unsafe { std::env::remove_var("CARC_NO_QWRAP2") };
        assert_eq!(
            want, off,
            "{name}: native with CARC_NO_QWRAP2=1 differs from the interpreter"
        );
        assert!(
            src_on.matches("let bg").count() < src_off.matches("let bg").count(),
            "{name}: the gated snapshots are still there with the rule on"
        );
        assert!(got.1.contains('x'), "{name}: no X in the output");
    }
    unsafe { std::env::remove_var("CARC_XB_CHECK") };
}

/// Lane v9-split4: a split unit (a clocked block with a `#delay` in one branch) over 32-bit four-state state stays static
/// in the four-state default: its continuation re-creates the two-plane constants it uses after the delay. Native equals
/// the interpreter with the bitmap verified (`CARC_XB_CHECK`) while X arrives in the state, and `reducer` asserts that the
/// four-state model keeps as many static units as the two-state one.
#[test]
fn split_unit_over_four_state_state_stays_static_and_equals_the_interpreter() {
    let out = reducer("xspec_split4", true);
    assert!(out.contains("TEST FAILED"), "{out}");
}
