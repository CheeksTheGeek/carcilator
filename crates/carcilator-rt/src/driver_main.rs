// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The regression driver's generated `main` (`test_regress/driver.py` `_make_main`, lines
//! 2157-2420), natively.
//!
//! The driver writes `<obj_dir>/<prefix>__main.cpp` for every test that has no `.cpp` of its
//! own and passes it to the compiler as `--exe`. Carcilator never compiles C++, so it
//! recognises that file and runs the same program as Rust:
//!
//! 1. [`DriverMain::parse`] reads the parameters out of the file text and accepts it only if
//!    [`DriverMain::render`] (a port of `_make_main`) reproduces the text byte for byte, so
//!    the file cannot be a hand-written one that merely resembles the template;
//! 2. [`run_driver_main`] executes it over any [`VerilatedModel`] + [`PortAccess`], i.e. the
//!    native `V<top>` and the interpreter-backed model alike.
//!
//! Parameters that need machinery Carcilator does not have are parsed (so the file is still
//! recognised) and reported by [`DriverMain::unsupported`]: SystemC (`sc_main`), savable
//! models. Tracing, coverage and `verilated_debug` are accepted and have no effect here.
//!
//! Departures from the C++: the `srand48(5)` seed is not modelled (nothing in Carcilator reads
//! `drand48`); `contextp->randReset(n)` sets the context policy only (the interpreter always
//! starts from zero); `contextp->internalsDump()` is a no-op.

use crate::context::FileLine;
use crate::model::{PortAccess, VerilatedModel};
use carcilator_trace::{Backend, Tracer};

/// Trace format of the generated main (`self.trace_format`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverTrace {
    /// `fst-c`, `vcd-c`, `saif-c`.
    pub format: String,
    /// `self.trace_filename`.
    pub filename: String,
}

/// The parameters of a driver-generated main.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverMain {
    /// `self.main_time_multiplier` (`MAIN_TIME_MULTIPLIER`).
    pub time_multiplier: u64,
    /// `self.sim_time`.
    pub sim_time: u64,
    /// `self.context_threads`.
    pub threads: u32,
    /// `self.verilated_debug`.
    pub debug: bool,
    /// `self.verilated_randReset`, when set.
    pub rand_reset: Option<String>,
    /// `self.vm_prefix`, e.g. `Vt_foo`.
    pub prefix: String,
    /// `main_top_name`, the instance name given to the model (default `top`).
    pub top_name: String,
    /// The design has a `fastclk` input.
    pub fastclk: bool,
    /// The design has a `clk` input.
    pub clk: bool,
    /// `timing_loop`: jump to `nextTimeSlot()` instead of five fixed steps.
    pub timing_loop: bool,
    /// `self.trace`.
    pub trace: Option<DriverTrace>,
    /// `self.savable`: `obj_dir` for `saved.vltsv`.
    pub savable: Option<String>,
    /// `self.coverage`: the coverage file name.
    pub coverage: Option<String>,
    /// `self.benchmark`: print `statsPrintSummary()` at the end.
    pub benchmark: bool,
    /// `self.sc_time_resolution_multiplier` (per-step `timeInc` factor).
    pub step: u64,
}

fn between<'a>(text: &'a str, pre: &str, post: &str) -> Option<&'a str> {
    let s = text.find(pre)? + pre.len();
    let e = s + text[s..].find(post)?;
    Some(&text[s..e])
}

impl DriverMain {
    /// Parse `text`; `Some` only if it is exactly what the driver generates for the parameters
    /// found in it.
    pub fn parse(text: &str) -> Option<DriverMain> {
        if !text.starts_with("// Test defines\n#define MAIN_TIME_MULTIPLIER ") {
            return None;
        }
        if text.contains("sc_main") {
            return None;
        }
        let time_multiplier = between(text, "#define MAIN_TIME_MULTIPLIER ", "\n")?
            .parse()
            .ok()?;
        let sim_time = between(text, "    uint64_t sim_time = ", ";\n")?
            .parse()
            .ok()?;
        let threads = between(text, "    contextp->threads(", ")")?.parse().ok()?;
        let debug = match between(text, "    contextp->debug(", ")")? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let rand_reset = between(text, "    contextp->randReset(", ");\n").map(str::to_owned);
        let new = between(text, "    topp.reset(new ", "});\n")?;
        let (prefix, top) = new.split_once("{\"")?;
        let top_name = top.strip_suffix('"')?.to_owned();
        let trace = text.contains("    contextp->traceEverOn(true);").then(|| {
            let format = ["fst-c", "vcd-c", "saif-c"]
                .into_iter()
                .zip(["VerilatedFstC", "VerilatedVcdC", "VerilatedSaifC"])
                .find(|(_, c)| text.contains(&format!("std::unique_ptr<{c}> tfp{{new {c}}};")))
                .map_or("", |(f, _)| f);
            DriverTrace {
                format: format.to_owned(),
                filename: between(text, "    tfp->open(\"", "\");\n")
                    .unwrap_or("")
                    .to_owned(),
            }
        });
        let savable = between(text, "    restore_model(\"", "/saved.vltsv\");\n")
            .filter(|_| text.contains("void save_model("))
            .map(str::to_owned);
        let coverage =
            between(text, "    contextp->coveragep()->write(\"", "\");\n").map(str::to_owned);
        let timing_loop = text.contains("topp->nextTimeSlot()");
        // The initial advance is `10 * step`; a timing loop has none.
        let step = if timing_loop {
            1
        } else {
            let init = between(
                text,
                "        contextp->timeInc(",
                " * MAIN_TIME_MULTIPLIER);",
            )?
            .parse::<u64>()
            .ok()?;
            init / 10
        };
        let dm = DriverMain {
            time_multiplier,
            sim_time,
            threads,
            debug,
            rand_reset,
            prefix: prefix.to_owned(),
            top_name,
            fastclk: text.contains("topp->fastclk = false;\n"),
            clk: text.contains("topp->clk = false;\n"),
            timing_loop,
            trace,
            savable,
            coverage,
            benchmark: text.contains("    contextp->statsPrintSummary();\n"),
            step,
        };
        (dm.render() == text).then_some(dm)
    }

    /// `_make_main` for a non-SystemC run, byte for byte.
    pub fn render(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::new();
        let p = &self.prefix;
        let _ = write!(
            s,
            "// Test defines\n#define MAIN_TIME_MULTIPLIER {}\n#include <memory>\n// OS header\n#include \"verilatedos.h\"\n// Generated header\n#include \"{p}.h\"\n// General headers\n#include \"verilated.h\"\n",
            self.time_multiplier
        );
        if let Some(t) = &self.trace {
            match t.format.as_str() {
                "fst-c" => s.push_str("#include \"verilated_fst_c.h\"\n"),
                "vcd-c" => s.push_str("#include \"verilated_vcd_c.h\"\n"),
                "saif-c" => s.push_str("#include \"verilated_saif_c.h\"\n"),
                _ => {}
            }
        }
        if self.savable.is_some() {
            s.push_str("#include \"verilated_save.h\"\n");
        }
        let _ = writeln!(s, "std::unique_ptr<{p}> topp;");
        if self.savable.is_some() {
            s.push_str(concat!(
                "\nvoid save_model(const char* filenamep) {\n",
                "    VL_PRINTF(\"Saving model to '%s'\\n\", filenamep);\n",
                "    VerilatedSave os;\n    os.open(filenamep);\n    os << *topp;\n    os.close();\n}\n",
                "\nvoid restore_model(const char* filenamep) {\n",
                "    VL_PRINTF(\"Restoring model from '%s'\\n\", filenamep);\n",
                "    VerilatedRestore os;\n    os.open(filenamep);\n    os >> *topp;\n    os.close();\n}\n",
            ));
        }
        let _ = write!(
            s,
            "int main(int argc, char** argv) {{\n    uint64_t sim_time = {};\n    const std::unique_ptr<VerilatedContext> contextp{{new VerilatedContext}};\n",
            self.sim_time
        );
        if self.trace.is_some() {
            s.push_str("\n#if VM_TRACE\n    contextp->traceEverOn(true);\n#endif\n");
        }
        let _ = write!(
            s,
            "    contextp->threads({});\n    contextp->commandArgs(argc, argv);\n    contextp->debug({});\n    srand48(5);\n",
            self.threads,
            u8::from(self.debug)
        );
        if let Some(r) = &self.rand_reset {
            let _ = writeln!(s, "    contextp->randReset({r});");
        }
        let _ = writeln!(s, "    topp.reset(new {p}{{\"{}\"}});", self.top_name);
        if self.debug {
            s.push_str("    contextp->internalsDump()\n;");
        }
        if let Some(t) = &self.trace {
            let class = match t.format.as_str() {
                "fst-c" => "VerilatedFstC",
                "vcd-c" => "VerilatedVcdC",
                _ => "VerilatedSaifC",
            };
            let _ = write!(
                s,
                "\n#if VM_TRACE\n    std::unique_ptr<{class}> tfp{{new {class}}};\n    topp->trace(tfp.get(), 99);\n    tfp->open(\"{}\");\n#endif\n",
                t.filename
            );
        }
        s.push_str("    topp->eval();\n");
        if self.trace.is_some() {
            s.push_str("#if VM_TRACE\n    if (tfp) tfp->dump(contextp->time());\n#endif\n");
        }
        if self.savable.is_some() {
            s.push_str(concat!(
                "    const char* save_time_strp = contextp->commandArgsPlusMatch(\"save_time=\");\n",
                "    unsigned int save_time = !save_time_strp[0] ? 0 : std::atoi(save_time_strp + std::strlen(\"+save_time=\"));\n",
                "    const char* save_restore_strp = contextp->commandArgsPlusMatch(\"save_restore=\");\n",
                "    unsigned int save_restore = !save_restore_strp[0] ? 0 : 1;\n",
            ));
        }
        match &self.savable {
            Some(dir) => {
                let _ = write!(
                    s,
                    "    if (save_restore) {{\n        restore_model(\"{dir}/saved.vltsv\");\n    }} else {{\n"
                );
            }
            None => s.push_str("    {\n"),
        }
        if self.fastclk {
            s.push_str("        topp->fastclk = false;\n");
        }
        if self.clk {
            s.push_str("        topp->clk = false;\n");
        }
        let advance = |s: &mut String, inc: u64, action: bool, trace: bool| {
            if action {
                s.push_str("        topp->eval();\n");
                if trace {
                    s.push_str(
                        "#if VM_TRACE\n        if (tfp) tfp->dump(contextp->time());\n#endif  // VM_TRACE\n",
                    );
                }
            }
            let _ = writeln!(
                s,
                "        contextp->timeInc({inc} * MAIN_TIME_MULTIPLIER);"
            );
        };
        let tr = self.trace.is_some();
        if !self.timing_loop {
            advance(&mut s, 10 * self.step, false, tr);
        }
        s.push_str("    }\n    while (");
        if !self.timing_loop || self.clk {
            s.push_str("(contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && ");
        }
        s.push_str("!contextp->gotFinish()) {\n");
        if self.timing_loop {
            s.push_str("        topp->eval();\n");
            if tr {
                s.push_str(
                    "#if VM_TRACE\n        if (tfp) tfp->dump(contextp->time());\n#endif  // VM_TRACE\n",
                );
            }
            if self.clk {
                s.push_str(concat!(
                    "        const uint64_t cycles = contextp->time() / MAIN_TIME_MULTIPLIER;\n",
                    "        uint64_t new_time = (cycles + 1) * MAIN_TIME_MULTIPLIER;\n",
                    "        if (topp->eventsPending() &&\n",
                    "            topp->nextTimeSlot() / MAIN_TIME_MULTIPLIER <= cycles) {\n",
                    "            new_time = topp->nextTimeSlot();\n",
                    "        } else {\n",
                    "            topp->clk = !topp->clk;\n",
                    "        }\n",
                    "        contextp->time(new_time);\n",
                ));
            } else {
                s.push_str(
                    "        if (!topp->eventsPending()) break;\n        contextp->time(topp->nextTimeSlot());\n",
                );
            }
        } else {
            for i in 0..5 {
                let mut action = false;
                if self.fastclk {
                    s.push_str("        topp->fastclk = !topp->fastclk;\n");
                    action = true;
                }
                if i == 0 && self.clk {
                    s.push_str("        topp->clk = !topp->clk;\n");
                    action = true;
                }
                if let Some(dir) = &self.savable {
                    let _ = write!(
                        s,
                        "        if (save_time && contextp->time() == save_time) {{\n            save_model(\"{dir}/saved.vltsv\");\n            printf(\"Exiting after save_model\\n\");\n            topp.reset(nullptr);\n            return 0;\n        }}\n"
                    );
                }
                advance(&mut s, self.step, action, tr);
            }
        }
        s.push_str("    }\n    if (!contextp->gotFinish()) {\n        vl_fatal(__FILE__, __LINE__, \"main\", \"%Error: Timeout; never got a $finish\");\n    }\n    topp->final();\n\n");
        if let Some(c) = &self.coverage {
            let _ = write!(
                s,
                "#if VM_COVERAGE\n    contextp->coveragep()->write(\"{c}\");\n#endif  // VM_COVERAGE\n"
            );
        }
        if tr {
            s.push_str(
                "#if VM_TRACE\n    if (tfp) tfp->close();\n    tfp.reset();\n#endif  // VM_TRACE\n",
            );
        }
        if self.benchmark {
            s.push_str("    contextp->statsPrintSummary();\n");
        }
        s.push_str("    topp.reset();\n    return 0;\n}\n");
        s
    }

    /// Why this main cannot run here, if it cannot.
    pub fn unsupported(&self) -> Option<&'static str> {
        if self.savable.is_some() {
            Some("save/restore of the model (savable) is not implemented")
        } else {
            None
        }
    }
}

/// Run the generated main on `top`, which must already be constructed with
/// `DriverMain::top_name` under a context set up by [`apply_context`]. Returns the exit code.
pub fn run_driver_main<M: VerilatedModel + PortAccess>(top: &mut M, dm: &DriverMain) -> i32 {
    use carcilator_trace::{fst::FstWriter, saif::SaifWriter, vcd::VcdWriter};
    use std::io::BufWriter;
    let Some(t) = &dm.trace else {
        return run_traced(top, dm, None::<&mut Tracer<VcdWriter<std::io::Sink>>>);
    };
    let file = match std::fs::File::create(&t.filename) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("%Error: Can't write '{}': {e}", t.filename);
            return 1;
        }
    };
    match t.format.as_str() {
        "fst-c" => run_traced(top, dm, Some(&mut Tracer::new(FstWriter::new(file)))),
        "saif-c" => run_traced(
            top,
            dm,
            Some(&mut Tracer::new(SaifWriter::new(BufWriter::new(file)))),
        ),
        _ => run_traced(
            top,
            dm,
            Some(&mut Tracer::new(VcdWriter::new(BufWriter::new(file)))),
        ),
    }
}

/// The body of the generated main with an optional open tracer
/// (`topp->trace(tfp, 99); tfp->open(...)`, a `tfp->dump(time)` after every `eval()`,
/// `tfp->close()` at the end).
fn run_traced<M: VerilatedModel + PortAccess, B: Backend>(
    top: &mut M,
    dm: &DriverMain,
    mut tr: Option<&mut Tracer<B>>,
) -> i32 {
    let ctx = top.context().clone();
    let mult = dm.time_multiplier;
    if let Some(t) = tr.as_deref_mut() {
        t.set_time_unit(&ctx.timeunit_string());
        t.set_time_resolution(&ctx.timeprecision_string());
        t.open();
        top.trace(t, 99);
    }
    let eval = |top: &mut M, tr: &mut Option<&mut Tracer<B>>| {
        top.eval();
        if let Some(t) = tr.as_deref_mut() {
            t.set_time(ctx.time());
            top.trace_dump(t);
        }
    };
    // `topp->eval();` before the first clock edge.
    eval(top, &mut tr);
    if dm.fastclk {
        top.set_bool("fastclk", false);
    }
    if dm.clk {
        top.set_bool("clk", false);
    }
    if !dm.timing_loop {
        ctx.time_inc(10 * dm.step * mult);
    }
    let limit = dm.sim_time * mult;
    while (!(!dm.timing_loop || dm.clk) || ctx.time() < limit) && !ctx.got_finish() {
        if dm.timing_loop {
            eval(top, &mut tr);
            if dm.clk {
                let cycles = ctx.time() / mult;
                let mut new_time = (cycles + 1) * mult;
                if top.events_pending() && top.next_time_slot() / mult <= cycles {
                    new_time = top.next_time_slot();
                } else {
                    let v = top.get_bool("clk");
                    top.set_bool("clk", !v);
                }
                ctx.set_time(new_time);
            } else {
                // Verilator's `eventsPending()` is false once `$finish` ran: the time stays.
                if !top.events_pending() || ctx.got_finish() {
                    break;
                }
                ctx.set_time(top.next_time_slot());
            }
        } else {
            for i in 0..5 {
                let mut action = false;
                if dm.fastclk {
                    let v = top.get_bool("fastclk");
                    top.set_bool("fastclk", !v);
                    action = true;
                }
                if i == 0 && dm.clk {
                    let v = top.get_bool("clk");
                    top.set_bool("clk", !v);
                    action = true;
                }
                if action {
                    eval(top, &mut tr);
                }
                ctx.time_inc(dm.step * mult);
            }
        }
    }
    if !ctx.got_finish() {
        ctx.with(|c| {
            c.fatal(
                FileLine::new("main.cpp", 0),
                "%Error: Timeout; never got a $finish",
            )
        });
    }
    top.final_();
    if let Some(path) = &dm.coverage {
        ctx.with(|c| c.write_coverage_to(Some(path)));
    }
    if let Some(t) = tr
        && let Err(e) = t.close()
    {
        eprintln!("%Error: trace write failed: {e}");
    }
    if dm.benchmark {
        ctx.stats_print_summary();
    }
    i32::from(ctx.got_error())
}

/// The context set-up of the generated main, before the model is built:
/// `threads`, `commandArgs`, `randReset`, `traceEverOn`.
pub fn apply_context(ctx: &crate::model::ContextRef, dm: &DriverMain, args: &[String]) {
    if dm.trace.is_some() {
        ctx.trace_ever_on(true);
    }
    ctx.set_threads(dm.threads);
    ctx.command_args(args);
    if let Some(r) = dm.rand_reset.as_deref().and_then(|r| r.parse().ok()) {
        ctx.set_rand_reset(r);
    }
}
