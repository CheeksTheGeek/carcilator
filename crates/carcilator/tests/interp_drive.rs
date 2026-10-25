// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Stepping mode of the interpreter: an external driver owns time and the top-level inputs.
use carc_interp::{BitVec, ExitStatus, Interp, RtOptions};
use carcilator_rt::context::Context;

fn design(file: &str) -> &'static carc_ir::Design {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sv")
        .join(file);
    let opts = carc_options::options::Options::parse(&[
        "--interp".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    Box::leak(Box::new(d))
}

fn bv(w: u32, v: u64) -> BitVec {
    BitVec::from_u64(w, v)
}

#[test]
fn driver_toggles_clock_and_reads_outputs() {
    let d = design("drive_counter.sv");
    let mut it = Interp::new(d, RtOptions::default(), Context::for_test());
    let ports = it.top_ports();
    assert_eq!(
        ports
            .iter()
            .map(|p| (p.name.as_str(), p.width))
            .collect::<Vec<_>>(),
        [("clk", 1), ("inc", 4), ("count", 8)]
    );
    it.eval().unwrap();
    it.set_input("inc", &bv(4, 3)).unwrap();
    let mut seen = vec![];
    for _ in 0..10 {
        for clk in [1, 0] {
            it.set_input("clk", &bv(1, clk)).unwrap();
            it.eval().unwrap();
            it.ctx.time_inc(5);
        }
        seen.push(it.get_top("count").unwrap().to_u64().unwrap());
        if it.ctx.got_finish {
            break;
        }
    }
    // inc=3: count after each rising edge is the value before the edge plus 3; the edge that
    // sees count >= 9 finishes.
    assert_eq!(seen, [3, 6, 9, 12]);
    assert_eq!(it.exit_status(), ExitStatus::Finish);
    it.finish_run().unwrap();
    let out = String::from_utf8(it.ctx.take_captured()).unwrap();
    assert!(out.contains("final count=12"), "{out}");
}

#[test]
fn a_set_without_a_change_does_not_trigger() {
    let d = design("drive_counter.sv");
    let mut it = Interp::new(d, RtOptions::default(), Context::for_test());
    it.set_input("inc", &bv(4, 1)).unwrap();
    it.set_input("clk", &bv(1, 1)).unwrap();
    it.eval().unwrap();
    assert_eq!(it.get_top("count").unwrap().to_u64(), Some(1));
    it.set_input("clk", &bv(1, 1)).unwrap();
    it.eval().unwrap();
    assert_eq!(it.get_top("count").unwrap().to_u64(), Some(1), "no edge");
    assert!(it.set_input("nope", &bv(1, 1)).is_err());
}

#[test]
fn delays_fire_when_the_driver_moves_time_past_them() {
    let d = design("drive_delay.sv");
    let mut it = Interp::new(d, RtOptions::default(), Context::for_test());
    it.eval().unwrap();
    assert!(it.events_pending());
    assert_eq!(it.next_time_slot(), Some(7));
    assert_eq!(it.get_top("x").unwrap().to_u64(), Some(0));
    it.ctx.time = 6;
    it.eval().unwrap();
    assert_eq!(it.get_top("x").unwrap().to_u64(), Some(0));
    it.ctx.time = 7;
    it.eval().unwrap();
    assert_eq!(it.get_top("x").unwrap().to_u64(), Some(1));
    assert_eq!(it.next_time_slot(), Some(10));
    it.ctx.time = 100;
    it.eval().unwrap();
    assert_eq!(it.get_top("x").unwrap().to_u64(), Some(2));
    // the last `#5` was scheduled at the driver's time of release
    assert!(it.events_pending());
    it.ctx.time = 200;
    it.eval().unwrap();
    assert_eq!(it.exit_status(), ExitStatus::Finish);
}
