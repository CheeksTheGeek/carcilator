# Model API (`carcilator-rt`)

The Rust counterpart of what a C++ testbench sees of Verilator: `VerilatedContext`,
`Vtop`, and the generated top ports. Names follow Verilator; idioms are Rust.

| Verilator | Carcilator |
|---|---|
| `VerilatedContext*` | `ContextRef` (shared handle, `Rc<RefCell<Context>>`); `Context` is the state |
| `VerilatedModel` / `Vtop` | `trait VerilatedModel` (`new`, `with_name`, `name`, `model_name`, `eval`, `eval_step`, `eval_end_step`, `final_`, `events_pending`, `next_time_slot`, `trace`) |
| `top->clk = 1` | `top.set_bool("clk", true)` / `set_u64` / `set_u128` / `port_mut(..)` for wide ports (`PortAccess`) |
| `contextp->time()` | `ctx.time()`, `ctx.time_inc(n)`, `ctx.set_time(t)` |
| `contextp->gotFinish()` | `ctx.got_finish()`, `ctx.got_error()` |
| `contextp->commandArgs(argc, argv)` | `ctx.command_args(&args)` (program name excluded) |
| `contextp->randReset/randSeed/threads/traceEverOn` | `set_rand_reset`, `set_rand_seed`/`rand_seed`, `set_threads`, `trace_ever_on` |
| `contextp->timeunit()/timeprecision()` | `timeunit()`/`timeprecision()` (powers of ten), `timeunit_string()` |
| `statsPrintSummary()` | `ctx.stats_print_summary()` |

Deliberate differences: there is no global "current context" (the context is a handle you
pass to the model); `eval_loop::Model` (region hooks, what `carc-emit` generates) is a
separate, lower-level trait and `model::run_eval_step` turns one into `eval_step`;
`trace` is generic over the waveform backend (`carcilator_trace::Backend`); port values
are little-endian `u64` limbs.

## Mock model

A hand-written counter, shaped like generated code (it implements both traits). The
same text is compiled and run by `crates/carcilator-rt/tests/model_api.rs`.

<!-- BEGIN mock -->
```rust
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
```
<!-- END mock -->

## Testbench (the `example_cc` equivalent)

<!-- BEGIN tb -->
```rust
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
```
<!-- END tb -->

Both blocks are checked against the tested source by `docs_embed_current_example`
(`BLESS=1 cargo test -p carcilator-rt --test model_api` refreshes them).

## Generated main

See `carcilator_rt::main_support` (`run_main`): the time loop, `$finish` handling, exit codes
and the `- file:line: Verilog $finish` message, mirroring `V3EmitCMain.cpp`.

## System functions

Methods on `Context` (generated code calls them; a testbench may too). Each is a port of the
`verilated.cpp` function named in the module docs, tested against a recorded reference run
(`crates/carcilator-rt/tests/sysfuncs.rs`, fixtures in `tests/fixtures/sys/`).

| SystemVerilog | Carcilator |
|---|---|
| `$fopen(name, mode)` / `$fopen(name)` (MCD) | `fopen`, `fopen_mcd` (descriptors are Verilator's: first file `0x8000002c`, first MCD `1 << 30`) |
| `$fclose`, `$fflush`, `$fseek`, `$ftell` | `fclose`, `fflush`/`fflush_all`, `fseek`, `ftell` |
| `$fwrite`/`$fdisplay` | `fwrite` (bytes) / `fwritef` (format + args) |
| `$fgetc`, `$ungetc`, `$feof`, `$ferror` | `fgetc`, `ungetc`, `feof`, `ferror` |
| `$fgets`, `$fread` | `fgets_bits`, `fgets_string`, `fread` |
| `$fscanf`, `$sscanf` | `fscanf`, `sscanf_bits`, `sscanf_str` with `scanf::ScanArg` targets |
| `$test$plusargs`, `$value$plusargs` | `test_plusargs`, `value_plusargs`, `value_plusargs_str` |
| `$readmemh/b`, `$writememh/b` | `readmem`, `writemem` (rows of `limbs(bits)` `u64`s) |
| `$system` | `system` |

Descriptor operations on closed or unknown descriptors return the failure value; Verilator
dereferences a null `FILE*` for `$feof`/`$fgetc` there.
