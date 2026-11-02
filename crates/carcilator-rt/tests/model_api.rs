// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The model API against a hand-written mock model (a counter with synchronous active-low
//! reset), and the testbench example embedded in `docs/model-api.md`.

use carcilator_rt::eval_loop::Model as RegionModel;
use carcilator_rt::model::{
    PortAccess, PortDir, PortInfo, get_bits, mask_to_width, set_bits, to_hex,
};
use carcilator_rt::{Context, ContextRef, FileLine, VerilatedModel};

// ANCHOR: mock
/// `module counter(input clk, input rst_n, output [7:0] count, output [69:0] wide);`
/// with `$finish` once `count` reaches 12 (what a generated `Vcounter` would look like).
pub struct Vcounter {
    ctx: ContextRef,
    name: String,
    did_init: bool,
    clk: u64,
    rst_n: u64,
    count: u64,
    wide: [u64; 2],
    prev_clk: u64,
}

const PORTS: [PortInfo; 4] = [
    PortInfo {
        name: "clk",
        width: 1,
        dir: PortDir::Input,
        signed: false,
    },
    PortInfo {
        name: "rst_n",
        width: 1,
        dir: PortDir::Input,
        signed: false,
    },
    PortInfo {
        name: "count",
        width: 8,
        dir: PortDir::Output,
        signed: false,
    },
    PortInfo {
        name: "wide",
        width: 70,
        dir: PortDir::Output,
        signed: false,
    },
];

impl VerilatedModel for Vcounter {
    const MODEL_NAME: &'static str = "TOP";
    fn with_name(ctx: &ContextRef, name: &str) -> Self {
        Self {
            ctx: ctx.clone(),
            name: name.to_owned(),
            did_init: false,
            clk: 0,
            rst_n: 1,
            count: 0,
            wide: [0; 2],
            prev_clk: 0,
        }
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn model_name(&self) -> &str {
        "Vcounter"
    }
    fn context(&self) -> &ContextRef {
        &self.ctx
    }
    fn eval_step(&mut self) {
        let ctx = self.ctx.clone();
        carcilator_rt::model::run_eval_step(self, &ctx);
    }
    fn final_(&mut self) {
        let ctx = self.ctx.clone();
        carcilator_rt::model::run_final(self, &ctx);
    }
}

impl RegionModel for Vcounter {
    fn did_init(&self) -> bool {
        self.did_init
    }
    fn set_did_init(&mut self, v: bool) {
        self.did_init = v;
    }
    fn eval_act(&mut self, _ctx: &mut Context) -> bool {
        false
    }
    fn eval_nba(&mut self, ctx: &mut Context) -> bool {
        let posedge = self.clk == 1 && self.prev_clk == 0;
        self.prev_clk = self.clk;
        if posedge {
            self.count = if self.rst_n == 0 {
                0
            } else {
                (self.count + 1) & 0xff
            };
            self.wide = [
                self.count.wrapping_mul(0x0101_0101_0101_0101),
                self.count & 0x3f,
            ];
            if self.count == 12 {
                ctx.finish(FileLine::new("counter.sv", 9));
            }
        }
        false
    }
    fn eval_final(&mut self, ctx: &mut Context) {
        ctx.print(b"final block ran\n");
    }
}

impl PortAccess for Vcounter {
    fn ports() -> &'static [PortInfo] {
        &PORTS
    }
    fn port(&self, name: &str) -> Option<&[u64]> {
        Some(match name {
            "clk" => std::slice::from_ref(&self.clk),
            "rst_n" => std::slice::from_ref(&self.rst_n),
            "count" => std::slice::from_ref(&self.count),
            "wide" => &self.wide,
            _ => return None,
        })
    }
    fn port_mut(&mut self, name: &str) -> Option<&mut [u64]> {
        Some(match name {
            "clk" => std::slice::from_mut(&mut self.clk),
            "rst_n" => std::slice::from_mut(&mut self.rst_n),
            "count" => std::slice::from_mut(&mut self.count),
            "wide" => &mut self.wide,
            _ => return None,
        })
    }
    fn port_width(&self, name: &str) -> Option<u32> {
        PORTS.iter().find(|p| p.name == name).map(|p| p.width)
    }
}
// ANCHOR_END: mock

// ANCHOR: tb
/// The Rust equivalent of `examples/make_tracing_c/sim_main.cpp`: clock loop, reset, output
/// checks, `$finish` handling. Returns the process exit code.
fn testbench(ctx: &ContextRef) -> i32 {
    ctx.set_rand_reset(2); // Randomization reset policy
    ctx.trace_ever_on(true); // Verilator must compute traced signals
    ctx.command_args(&["+some=arg"]); // before creating any model

    let mut top = Vcounter::with_name(ctx, "TOP");
    top.set_bool("clk", false);
    top.set_bool("rst_n", true);

    let mut seen = Vec::new();
    while !ctx.got_finish() {
        ctx.time_inc(1); // one timeprecision period passes
        let clk = !top.get_bool("clk");
        top.set_bool("clk", clk); // toggle a fast clock
        if !clk {
            // Change the reset on the falling edge, where it is not sampled.
            top.set_bool("rst_n", !(ctx.time() > 1 && ctx.time() < 6));
        }
        top.eval();
        ctx.with(|c| {
            let line = format!(
                "[{}] clk={:x} rst_n={:x} count={:02x}\n",
                c.time,
                top.get_u64("clk"),
                top.get_u64("rst_n"),
                top.get_u64("count")
            );
            c.print(line.as_bytes());
        });
        seen.push(top.get_u64("count"));
        assert!(ctx.time() < 100, "never finished");
    }
    top.final_();
    ctx.stats_print_summary();
    // Reset held count at 0, then it counts 1..=12.
    assert_eq!(seen.last(), Some(&12));
    if ctx.got_error() { 1 } else { 0 }
}
// ANCHOR_END: tb

#[test]
fn testbench_runs_to_finish() {
    let ctx = ContextRef::for_test();
    ctx.with(|c| c.quiet = true);
    assert_eq!(testbench(&ctx), 0);
    let out = String::from_utf8(ctx.take_captured()).unwrap();
    assert!(out.contains("[1] clk=1 rst_n=1 count=01\n"), "{out}");
    assert!(out.contains("- counter.sv:9: Verilog $finish\n"), "{out}");
    assert!(out.ends_with("final block ran\n"), "{out}");
    assert!(ctx.got_finish());
    assert_eq!(ctx.with(|c| c.command_args.clone()), ["+some=arg"]);
    assert_eq!(ctx.with(|c| (c.rand_reset, c.trace_ever_on)), (2, true));
}

#[test]
fn eval_is_step_then_end_step_and_defaults() {
    let ctx = ContextRef::for_test();
    let mut top = Vcounter::new(&ctx);
    assert_eq!(top.model_name(), "Vcounter");
    assert_eq!(top.name(), "TOP");
    assert!(top.context().ptr_eq(&ctx));
    assert!(!top.events_pending());
    assert_eq!(Vcounter::ports().len(), 4);
    top.eval();
    assert!(top.did_init());
}

#[test]
fn context_accessors() {
    let ctx = ContextRef::for_test();
    assert_eq!(ctx.timeunit_string(), "1ps");
    assert_eq!(ctx.timeprecision_string(), "1ps");
    ctx.set_timeunit(-9);
    ctx.set_timeprecision(-11);
    assert_eq!(
        (ctx.timeunit_string(), ctx.timeprecision_string()),
        ("1ns".into(), "10ps".into())
    );
    ctx.set_time(5);
    ctx.time_inc(7);
    assert_eq!(ctx.time(), 12);
    assert_eq!(ctx.threads(), 1);
    ctx.set_threads(4);
    assert_eq!(ctx.threads(), 4);
    let r = std::panic::catch_unwind(|| ContextRef::for_test().set_threads(0));
    assert!(r.is_err(), "threads(0) must be fatal");
    ctx.set_rand_seed(42);
    assert_eq!(ctx.rand_seed(), 42);
    let c2 = ctx.clone();
    c2.set_got_finish(true);
    assert!(ctx.got_finish(), "clones share state");
}

#[test]
fn port_helpers() {
    let ctx = ContextRef::for_test();
    let mut top = Vcounter::new(&ctx);
    top.set_u128("wide", u128::MAX);
    assert_eq!(top.port("wide").unwrap(), [!0u64, 0x3f]); // masked to 70 bits
    assert_eq!(top.get_u128("wide"), (1u128 << 70) - 1);
    top.set_u64("count", 0x1ff);
    assert_eq!(top.get_u64("count"), 0xff);
    assert!(top.port("nope").is_none());

    let mut w = [0u64; 3];
    set_bits(&mut w, 60, 10, 0x3ff);
    assert_eq!(w, [0xf000_0000_0000_0000, 0x3f, 0]);
    assert_eq!(get_bits(&w, 60, 10), 0x3ff);
    assert_eq!(get_bits(&w, 62, 64), 0x3ff >> 2);
    let mut m = [!0u64; 3];
    mask_to_width(&mut m, 70);
    assert_eq!(m, [!0, 0x3f, 0]);
    assert_eq!(to_hex(&[0xabc], 12), "abc");
    assert_eq!(to_hex(&[0x5], 3), "5");
}

/// Text between `// ANCHOR: <name>` and `// ANCHOR_END: <name>` in this file.
fn anchor(name: &str) -> String {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/model_api.rs"))
        .unwrap();
    let begin = format!("// ANCHOR: {name}\n");
    let end = format!("// ANCHOR_END: {name}\n");
    let a = src.find(&begin).unwrap() + begin.len();
    let b = src[a..].find(&end).unwrap() + a;
    src[a..b].to_owned()
}

/// `docs/model-api.md` embeds the mock model and the testbench verbatim. Run with
/// `BLESS=1` to rewrite the embedded blocks.
#[test]
fn docs_embed_current_example() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/model-api.md");
    let mut doc = std::fs::read_to_string(path).unwrap();
    let mut matches = 0;
    for name in ["mock", "tb"] {
        let open = format!("<!-- BEGIN {name} -->\n```rust\n");
        let close = "```\n<!-- END ".to_owned() + name + " -->";
        let a = doc
            .find(&open)
            .unwrap_or_else(|| panic!("doc lacks BEGIN {name}"))
            + open.len();
        let b = doc[a..].find(&close).unwrap() + a;
        let want = anchor(name);
        if doc[a..b] == *want {
            matches += 1;
        } else if std::env::var_os("BLESS").is_some() {
            doc.replace_range(a..b, &want);
            std::fs::write(path, &doc).unwrap();
            matches += 1;
        }
    }
    println!("doc blocks matching the tested source: {matches}/2");
    assert_eq!(matches, 2, "docs/model-api.md is stale; run with BLESS=1");
}

/// Every `VerilatedContext` control a C++ testbench reaches through the shim has a getter and a
/// setter on `ContextRef` (docs/rust-api.md rows 4-12, 17).
#[test]
fn context_controls_round_trip() {
    use carcilator_rt::assertctl::AssertQuery;
    let ctx = ContextRef::for_test();
    // randReset / fatalOnError / errorLimit / errorCount / quiet
    assert_eq!(ctx.rand_reset(), 0);
    ctx.set_rand_reset(2);
    assert_eq!(ctx.rand_reset(), 2);
    assert!(ctx.fatal_on_error());
    ctx.set_fatal_on_error(false);
    assert!(!ctx.fatal_on_error());
    ctx.set_error_limit(7);
    assert_eq!(ctx.error_limit(), 7);
    ctx.set_error_count(3);
    assert_eq!(ctx.error_count(), 3);
    assert!(!ctx.quiet());
    ctx.set_quiet(true);
    assert!(ctx.quiet());
    // assertOn(flag) / assertOn(), and the per-type query agrees
    assert!(ctx.assert_on());
    ctx.set_assert_on(false);
    assert!(!ctx.assert_on());
    assert_eq!(ctx.assert_ctl_get(AssertQuery::On, 1, 1), 0);
    ctx.set_assert_on(true);
    assert!(ctx.assert_on());
    assert_eq!(ctx.assert_ctl_get(AssertQuery::On, 1, 1), 1);
    ctx.assert_ctl(4, 15, 7); // $assertoff
    assert!(ctx.assert_ctl_get(AssertQuery::On, 2, 1) == 0);
    // coveragep()->write(): nothing collected, nothing written
    let cov = std::env::temp_dir().join(format!("carc_cov_none_{}.dat", std::process::id()));
    ctx.write_coverage_to(Some(cov.to_str().unwrap()));
    ctx.write_coverage();
    assert!(!cov.exists());
    // commandArgsPlusMatch / $test$plusargs / $value$plusargs
    ctx.command_args(&["+foo=12", "+bar"]);
    assert_eq!(ctx.plus_match("fo"), "+foo=12");
    assert_eq!(ctx.plus_match("zzz"), "");
    assert!(ctx.test_plusargs("bar"));
    let mut v = [0u64; 1];
    assert!(ctx.value_plusargs(32, "foo=%d", &mut v));
    assert_eq!(v[0], 12);
    // vl_stop / vl_finish / VL_PRINTF
    ctx.print("hello\n");
    ctx.finish("x.sv", 3);
    assert!(ctx.got_finish());
    let out = String::from_utf8(ctx.take_captured()).unwrap();
    assert!(out.starts_with("hello\n"), "{out}");
    assert!(out.contains("x.sv:3: Verilog $finish"), "{out}");
}

/// `assertOn(false)` clears the state the generated assertions read (`AssertQuery::On/AnyOn`)
/// on that context only, and `+verilator+assert+lock` makes it a no-op (t_assert_ctl_arg).
#[test]
fn assert_on_is_per_context_and_lockable() {
    use carcilator_rt::assertctl::AssertQuery;
    let (a, b) = (ContextRef::for_test(), ContextRef::for_test());
    a.set_assert_on(false);
    assert!(!a.assert_on());
    for q in [AssertQuery::On, AssertQuery::AnyOn, AssertQuery::FailOn] {
        let expect = u32::from(q != AssertQuery::On && q != AssertQuery::AnyOn);
        assert_eq!(a.assert_ctl_get(q, 1, 1), expect, "{q:?}");
    }
    assert!(b.assert_on(), "another context keeps its own state");
    b.command_args(&["+verilator+assert+lock"]);
    b.set_assert_on(false);
    assert!(b.assert_on(), "locked: assertOn(false) is ignored");
}

/// `set_time_unit` / `set_time_resolution` / `rolloverSize` made before `open` reach the file
/// (`TraceOptions`): the `$timescale` is the requested resolution, and a rollover keeps the
/// header alone in `_cat0000`.
#[test]
fn trace_options_apply_before_open() {
    use carcilator_rt::model::{TraceFile, TraceOptions};
    let ctx = ContextRef::for_test();
    let mut top = Vcounter::new(&ctx);
    let dir = std::env::temp_dir().join(format!("carc_trace_opts_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("w.vcd");
    let opts = TraceOptions {
        time_resolution: Some("1ns".into()),
        ..TraceOptions::default()
    };
    TraceFile::vcd_with(&mut top, &path, &opts)
        .unwrap()
        .close()
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("$timescale 1ns $end"), "{text}");
    let opts = TraceOptions {
        rollover_size: 1000,
        ..TraceOptions::default()
    };
    // A generated model's `trace` ends its declarations; this one declares nothing.
    let mut tfp = TraceFile::vcd_with(&mut top, &path, &opts).unwrap();
    tfp.tracer().end_decls();
    tfp.close().unwrap();
    let head = std::fs::read_to_string(dir.join("w_cat0000.vcd")).unwrap();
    assert!(head.contains("$enddefinitions $end"), "{head}");
    assert!(dir.join("w_cat0001.vcd").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
