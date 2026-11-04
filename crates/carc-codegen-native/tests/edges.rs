// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Edges on a bit-select of a variable (`@(posedge sel[20])`): the edge must be seen whoever writes
//! the variable (a static unit, an event-driven `initial`, a non-blocking assignment, a
//! continuous assignment) and in whatever storage it lives (a native field of any width, a
//! kernel net, an element of an unpacked array). The interpreter is the oracle.
//!
//! `edge_select_sweep` generates one design per (width, storage, writer style) and compares native
//! with the interpreter; `EDGES_FULL=1` runs every width and writer (a few minutes of rustc).
mod common;
use common::*;
use std::fmt::Write as _;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-edges");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

/// Native output equals the interpreter's; returns a description of the mismatch.
fn compare(name: &str, src: &str) -> Result<(), String> {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    if want == got {
        Ok(())
    } else {
        Err(format!(
            "{name}: native differs from the interpreter\n--- interp ---\n{}\n--- native ---\n{}",
            want.1, got.1
        ))
    }
}

/// The repro of the lane brief: a delayed `initial` toggles bit 20 of a 64-bit variable; a clocked
/// block counts the rising edges of that bit.
#[test]
fn posedge_of_a_bit_of_a_variable_written_by_an_initial() {
    let src = r#"
module top;
  bit clk = 0;
  always #5 clk = ~clk;
  bit [63:0] sel = 64'h0;
  integer n = 0;
  always_ff @(posedge sel[20]) n <= n + 1;
  initial begin
    repeat (3) begin
      sel[20] = ~sel[20];
      #3;
    end
    repeat (4) @(posedge clk);
    $display("n=%0d", n);
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("edges_repro", src);
    let want = interp(&d);
    assert!(want.1.contains("n=2"), "interpreter: {}", want.1);
    let got = run_generated(&d, "edges_repro");
    assert_eq!(want, got, "native differs from the interpreter");
}

// ---------------------------------------------------------------------------------------------
// the generator
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Store {
    /// `logic [W-1:0] sel`
    Var,
    /// `logic [W-1:0] sel [2]`, element 1
    Arr,
    /// `wire [W-1:0] sel`, a continuous assignment of the written variable `drv`
    Net,
    /// `tri [W-1:0] sel` with two drivers (`drv` and high impedance): a kernel net
    Tri,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Writer {
    /// delayed `initial`, blocking bit and vector stores
    Initial,
    /// delayed `initial`, non-blocking stores
    InitialNba,
    /// clocked block (`always_ff`) with non-blocking stores selected by a step counter
    Clocked,
    /// `always_comb` computing the variable from the step counter
    Comb,
    /// both sides write the variable: a clocked block stores another bit while an `initial`
    /// toggles the watched one
    Both,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }
}

/// Hex literal of `w` bits whose bit `t` is `tb` and whose other bits come from `rng`.
fn vec_lit(w: u32, t: u32, tb: bool, rng: &mut Rng) -> String {
    let mut bits = vec![false; w as usize];
    for b in bits.iter_mut() {
        *b = rng.next() & 1 == 1;
    }
    bits[t as usize] = tb;
    let mut s = String::new();
    for b in bits.iter().rev() {
        s.push(if *b { '1' } else { '0' });
    }
    format!("{w}'b{s}")
}

/// One design: observers of `sel[T]` (constant index) and `sel[ix]` (run-time index) for every
/// edge kind, as a static clocked block and as an event-driven block, driven by `writer`.
fn gen_design(w: u32, store: Store, writer: Writer, seed: u64) -> String {
    let t = w / 3;
    let o = if w > 1 { (t + 1) % w } else { 0 };
    let steps = 12usize;
    // bit T pattern: changes at some steps, holds at others
    let pat = [1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0];
    let mut rng = Rng(seed);
    let sel = match store {
        Store::Var | Store::Net | Store::Tri => "sel",
        Store::Arr => "sel[1]",
    };
    // what the writer stores into
    let tgt = match store {
        Store::Var => "sel",
        Store::Arr => "sel[1]",
        Store::Net | Store::Tri => "drv",
    };
    let mut s = String::new();
    let _ = writeln!(s, "module top;");
    let _ = writeln!(s, "  bit clk = 0;\n  always #5 clk = ~clk;");
    let _ = writeln!(s, "  int step = 0;\n  int ix = {t};");
    match store {
        Store::Var => {
            if writer == Writer::Comb {
                let _ = writeln!(s, "  logic [{}:0] sel;", w - 1);
            } else {
                let _ = writeln!(s, "  logic [{}:0] sel = '0;", w - 1);
            }
        }
        Store::Arr => {
            let _ = writeln!(s, "  logic [{}:0] sel [2];", w - 1);
            if writer != Writer::Comb {
                let _ = writeln!(s, "  initial begin sel[0] = '0; sel[1] = '0; end");
            }
        }
        Store::Net | Store::Tri => {
            if writer == Writer::Comb {
                let _ = writeln!(s, "  logic [{}:0] drv;", w - 1);
            } else {
                let _ = writeln!(s, "  logic [{}:0] drv = '0;", w - 1);
            }
            let kind = if store == Store::Net { "wire" } else { "tri" };
            let _ = writeln!(s, "  {kind} [{}:0] sel;\n  assign sel = drv;", w - 1);
            if store == Store::Tri {
                let _ = writeln!(s, "  assign sel = {w}'bz;");
            }
        }
    }
    for (k, edge) in ["posedge", "negedge", "edge"].iter().enumerate() {
        let _ = writeln!(s, "  int cs{k} = 0, cv{k} = 0, ds{k} = 0, dv{k} = 0;");
        let _ = writeln!(s, "  always_ff @({edge} {sel}[{t}]) cs{k} <= cs{k} + 1;");
        let _ = writeln!(s, "  always_ff @({edge} {sel}[ix]) cv{k} <= cv{k} + 1;");
        let _ = writeln!(s, "  always @({edge} {sel}[{t}]) ds{k} = ds{k} + 1;");
        let _ = writeln!(s, "  always @({edge} {sel}[ix]) dv{k} = dv{k} + 1;");
    }
    // the step program: (kind, text)
    let mut prog: Vec<String> = Vec::new();
    for (i, p) in pat.iter().enumerate().take(steps) {
        let tb = *p == 1;
        // alternate: vector store, bit-T store, other-bit store
        match i % 3 {
            0 => prog.push(format!("{tgt} = {};", vec_lit(w, t, tb, &mut rng))),
            1 => prog.push(format!("{tgt}[{t}] = 1'b{};", u8::from(tb))),
            _ => prog.push(format!("{tgt}[{o}] = 1'b{};", rng.next() & 1)),
        }
    }
    match writer {
        Writer::Initial | Writer::InitialNba => {
            let _ = writeln!(s, "  initial begin\n    #1;");
            for p in &prog {
                let p = if writer == Writer::InitialNba {
                    p.replacen(" = ", " <= ", 1)
                } else {
                    p.clone()
                };
                let _ = writeln!(s, "    {p} #3;");
            }
            let _ = writeln!(s, "    #20;");
        }
        Writer::Clocked => {
            let _ = writeln!(
                s,
                "  always_ff @(posedge clk) begin\n    step <= step + 1;\n    case (step)"
            );
            for (i, p) in prog.iter().enumerate() {
                let _ = writeln!(
                    s,
                    "      {i}: {};",
                    p.replacen(" = ", " <= ", 1).trim_end_matches(';')
                );
            }
            let _ = writeln!(s, "      default: ;\n    endcase\n  end");
            let _ = writeln!(s, "  initial begin\n    #1;");
            let _ = writeln!(s, "    #{};", steps * 10 + 20);
        }
        Writer::Both => {
            let _ = writeln!(
                s,
                "  always @(posedge clk) begin\n    step <= step + 1;\n    case (step)"
            );
            for i in 0..steps {
                let _ = writeln!(s, "      {i}: {tgt}[{o}] <= 1'b{};", rng.next() & 1);
            }
            let _ = writeln!(s, "      default: ;\n    endcase\n  end");
            let _ = writeln!(s, "  initial begin\n    #3;");
            for (i, tb) in pat.iter().enumerate().take(steps) {
                let _ = writeln!(s, "    {tgt}[{t}] = 1'b{tb}; #10; // {i}");
            }
            let _ = writeln!(s, "    #20;");
        }
        Writer::Comb => {
            let _ = writeln!(s, "  always_ff @(posedge clk) step <= step + 1;");
            let _ = writeln!(s, "  always_comb begin");
            let _ = writeln!(s, "    case (step)");
            // the comb block recomputes the whole variable: vector literal per step. Step 0 is
            // all zero: an edge made by the time-0 settle is a different matter (`dfr` in the
            // generated `static_eval`; Verilator, the interpreter and native differ on a net).
            let _ = writeln!(s, "      0: {tgt} = '0;");
            let mut rng2 = Rng(seed ^ 0x55);
            for (i, tb) in pat.iter().enumerate().take(steps) {
                let _ = writeln!(
                    s,
                    "      {}: {tgt} = {};",
                    i + 1,
                    vec_lit(w, t, *tb == 1, &mut rng2)
                );
            }
            // (no store ahead of the `case`: an intermediate value would be an event of its own)
            let _ = writeln!(s, "      default: {tgt} = '0;\n    endcase\n  end");
            let _ = writeln!(s, "  initial begin\n    #1;");
            let _ = writeln!(s, "    #{};", steps * 10 + 20);
        }
    }
    let mut disp = String::from("    $display(\"w={w} ");
    for k in 0..3 {
        let _ = write!(disp, "cs{k}=%0d cv{k}=%0d ds{k}=%0d dv{k}=%0d ");
    }
    disp.push('"');
    for k in 0..3 {
        let _ = write!(disp, ", cs{k}, cv{k}, ds{k}, dv{k}");
    }
    disp.push_str(");");
    let _ = writeln!(s, "{}", disp.replace("{w}", &w.to_string()));
    let _ = writeln!(s, "    $finish;\n  end\nendmodule");
    s
}

fn sweep(widths: &[u32], stores: &[Store], writers: &[Writer]) {
    let mut fails = Vec::new();
    let mut n = 0;
    for &w in widths {
        for &st in stores {
            for &wr in writers {
                n += 1;
                let name = format!("edges_{w}_{st:?}_{wr:?}");
                if std::env::var("EDGES_ONLY").is_ok_and(|o| !name.contains(&o)) {
                    continue;
                }
                let src = gen_design(w, st, wr, 7 + u64::from(w));
                if let Err(e) = compare(&name, &src) {
                    fails.push(format!("{e}\n--- source ---\n{src}"));
                }
            }
        }
    }
    if std::env::var_os("EDGES_BRIEF").is_some() {
        for f in &fails {
            eprintln!("{}", f.lines().take(1).collect::<String>());
        }
    }
    assert!(
        fails.is_empty(),
        "{} of {n} mismatches:\n{}",
        fails.len(),
        fails.join("\n====\n")
    );
}

#[test]
fn edge_select_sweep() {
    use Store::*;
    use Writer::*;
    if std::env::var_os("EDGES_FULL").is_some() {
        sweep(
            &[1, 32, 63, 64, 65, 128, 200],
            &[Var, Arr, Net, Tri],
            &[Initial, InitialNba, Clocked, Comb, Both],
        );
    } else {
        sweep(
            &[1, 64, 200],
            &[Var, Arr, Net, Tri],
            &[Initial, Clocked, Both],
        );
    }
}

/// `@(edge flag[1])` on an element of a 1-bit unpacked array (v8-arrwake saw nf=0 against 1) and
/// on a four-state array; the element is written by an initial, a clocked block or a comb block.
#[test]
fn edge_of_a_one_bit_array_element() {
    let mut fails = Vec::new();
    for (ty, wr) in [
        ("bit", "init"),
        ("bit", "nba"),
        ("bit", "clocked"),
        ("bit", "comb"),
        ("logic", "init"),
        ("logic", "clocked"),
        ("logic", "comb"),
    ] {
        let writer = match wr {
            "init" => "initial begin #1; flag[1] = 1; #3; flag[1] = 0; #3; flag[1] = 1; #3; flag[1] = 1; #3; flag[1] = 0; end".to_string(),
            "nba" => "initial begin #1; flag[1] <= 1; #3; flag[1] <= 0; #3; flag[1] <= 1; #3; flag[1] <= 1; #3; flag[1] <= 0; end".to_string(),
            "clocked" => "always_ff @(posedge clk) begin step <= step + 1; flag[1] <= (step == 0 || step == 2 || step == 3); end".to_string(),
            _ => "always_comb flag[1] = (step == 1 || step == 3 || step == 4);".to_string(),
        };
        let init = if wr == "comb" {
            ""
        } else {
            "initial flag[0] = 0;"
        };
        let src = format!(
            r#"
module top;
  bit clk = 0;
  always #5 clk = ~clk;
  int step = 0;
  int ix = 1;
  {ty} flag [2];
  {init}
  {}
  int p = 0, n = 0, e = 0, pv = 0, dp = 0, dn = 0, de = 0;
  always_ff @(posedge flag[1]) p <= p + 1;
  always_ff @(negedge flag[1]) n <= n + 1;
  always_ff @(edge flag[1]) e <= e + 1;
  always_ff @(posedge flag[ix]) pv <= pv + 1;
  always @(posedge flag[1]) dp = dp + 1;
  always @(negedge flag[1]) dn = dn + 1;
  always @(edge flag[1]) de = de + 1;
  initial begin
    #80;
    $display("p=%0d n=%0d e=%0d pv=%0d dp=%0d dn=%0d de=%0d", p, n, e, pv, dp, dn, de);
    $finish;
  end
endmodule
"#,
            if wr == "comb" || wr == "clocked" {
                "always_ff @(posedge clk) step <= step + 1;".to_string()
            } else {
                String::new()
            } + &writer
        );
        let src = if wr == "clocked" {
            src.replacen(
                "always_ff @(posedge clk) step <= step + 1;always_ff",
                "always_ff",
                1,
            )
        } else {
            src
        };
        if let Err(e) = compare(&format!("edges_flag_{ty}_{wr}"), &src) {
            fails.push(e);
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n===\n"));
}

/// A variable written by a static unit (a clocked non-blocking store) and by an `initial`, watched
/// through a run-time select by event-driven code: the static part's copy of what it told the
/// kernel must follow the `initial`'s stores, or the clocked store back to the old value is not
/// reported and the next edge is lost.
#[test]
fn select_waiter_on_a_variable_written_by_static_and_event_driven_code() {
    let src = r#"
module top;
  bit clk = 0;
  always #5 clk = ~clk;
  int step = 0;
  int ix = 0;
  logic [0:0] sel = 0;
  int a = 0, b = 0;
  always @(posedge sel[ix]) a = a + 1;
  always @(negedge sel[ix]) b = b + 1;
  always @(posedge clk) begin step <= step + 1; if (step == 0) sel <= 0; end
  initial begin
    #3 sel = 1;
    #10 sel = 1;
    #20 $display("a=%0d b=%0d", a, b);
    $finish;
  end
endmodule
"#;
    let d = elaborate_src("edges_np", src);
    let want = interp(&d);
    assert!(want.1.contains("a=2 b=1"), "interpreter: {}", want.1);
    assert_eq!(want, run_generated(&d, "edges_np"));
}
