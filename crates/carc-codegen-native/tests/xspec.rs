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
    assert!(
        units4 >= units2 && dyn4 <= dyn2,
        "{name}: four-state has {units4} static / {dyn4} dynamic units, two-state {units2} / {dyn2}"
    );
    got.1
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
        src.contains("qsel::<") || src.contains("::from_field(&"),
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
    // the fast bodies run in sequence, without their own tests, behind one combined test
    assert!(
        src.contains("_f(s); u0_") && src.contains("} else {"),
        "no cluster function with a fast sequence"
    );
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
        src.contains(") != 0 {"),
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
