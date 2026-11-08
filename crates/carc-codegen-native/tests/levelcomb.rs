// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `always @(a or b)` blocks Verilator turns into combinational logic (lane v8-nvdla5).
//!
//! A level-sensitive unit keeps a memo of its event terms (`lvi<N>` / `lp<N>_<K>`: 129 loads, 129
//! compares and 258 stores for NVDLA's CMAC blocks, seven times the code of the 64 copies they guard)
//! so that it runs only when a term changed. Verilator (`V3Active`, `m_canBeComb`) makes a block
//! combinational when every term is a plain change, nothing in it waits or schedules and everything
//! it reads before writing is in the event list; such a block is a function of the bits it reads and
//! needs no memo (`carc-analyze` `promote_level_latches`). It promoted only bodies of at most 24 IR
//! values; v8-nvdla5 promoted a body with many event terms whatever its size; v8-memo promotes any
//! size that is not on a combinational loop. `Some("0")` below is the v8-nvdla5 cap-32 rule
//! (`CARC_LATCH_MAX=32 CARC_LATCH_TERMS=0`, the old 24-value rule plus eight).
mod common;
use common::*;
use std::path::PathBuf;

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("level_comb");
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
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

/// Runs native and interpreter, returns the generated source and the common output.
fn check(name: &str, src: &str, terms: Option<&str>) -> (String, String) {
    check_env(name, src, terms, None)
}

/// `check` with one more generation-time switch set (`CARC_NO_MEMO_ONCE`).
fn check_env(name: &str, src: &str, terms: Option<&str>, extra: Option<&str>) -> (String, String) {
    let _env = env_lock();
    unsafe {
        match extra {
            Some(k) => std::env::set_var(k, "1"),
            None => std::env::remove_var("CARC_NO_MEMO_ONCE"),
        }
        // `terms` given: the v8-nvdla5 rule (cap 32, then the term ratio `terms`)
        match terms {
            Some(v) => {
                std::env::set_var("CARC_LATCH_MAX", "32");
                std::env::set_var("CARC_LATCH_TERMS", v)
            }
            None => {
                std::env::remove_var("CARC_LATCH_MAX");
                std::env::remove_var("CARC_LATCH_TERMS")
            }
        }
    }
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    let text = last_source();
    if let Some(p) = std::env::var_os("CARC_DUMP_SRC") {
        std::fs::write(PathBuf::from(p).join(format!("{name}.rs")), &text).unwrap();
    }
    unsafe {
        std::env::remove_var("CARC_LATCH_MAX");
        std::env::remove_var("CARC_LATCH_TERMS");
        std::env::remove_var("CARC_NO_MEMO_ONCE");
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit stayed on the event kernel"
    );
    (text, got.1)
}

/// `check` with the given generation-time switches set (and cleared afterwards).
fn check_sets(name: &str, src: &str, sets: &[(&str, &str)]) -> (String, String) {
    let _env = env_lock();
    for (k, v) in sets {
        unsafe { std::env::set_var(k, v) };
    }
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    let text = last_source();
    for (k, _) in sets {
        unsafe { std::env::remove_var(k) };
    }
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    (text, got.1)
}

fn memos(text: &str) -> usize {
    text.matches("pub lvi").count()
}

/// `n` copies out of an `always @(w0 or .. or w<n-1> or x0 .. or x<extra-1>)` block (the CMAC shape:
/// more terms than the body reads), a block with few terms and a long body (the FSM shape), and
/// blocks that must keep the memo whatever the size.
fn src(n: usize, extra: usize) -> String {
    let terms: Vec<String> = (0..n)
        .map(|i| format!("w{i}"))
        .chain((0..extra).map(|i| format!("x{i}")))
        .collect();
    let decl: String = (0..n)
        .map(|i| format!("  logic [15:0] w{i}, o{i};\n"))
        .chain((0..extra).map(|i| format!("  logic [15:0] x{i};\n")))
        .collect();
    let copies: String = (0..n).map(|i| format!("    o{i} = w{i};\n")).collect();
    let drive: String = (0..n)
        .map(|i| {
            format!(
                "    if (k % {} == {}) w{i} <= 16'(k * {} + {i});\n",
                2 + i % 3,
                i % 2,
                3 + i
            )
        })
        .chain((0..extra).map(|i| format!("    if (k % 5 == {}) x{i} <= 16'(k + {i});\n", i % 5)))
        .collect();
    // every copy is observed (an unobserved output is dead code and the body shrinks)
    let fold: String = (0..n)
        .map(|i| format!("o{i}"))
        .collect::<Vec<_>>()
        .join(" ^ ");
    let weighted: String = (0..n)
        .map(|i| format!("(o{i} + {i})"))
        .collect::<Vec<_>>()
        .join(" ^ ");
    format!(
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
{decl}  logic [15:0] s0, s1, s2, f;
  logic [15:0] a, b, y_part, y_self;
  // many terms, short body: no memo
  always @({terms}) begin
{copies}  end
  // few terms, long body: the memo stays
  always @(s0 or s1 or s2) begin
    f = ((s0 + s1) * s2) ^ (s0 - s2);
    f = (f + s1) ^ (f >> 3) ^ (s0 * 3);
    f = (f ^ (s2 << 2)) + (f & s1) + (s0 | s2);
    f = (f ^ (f >> 5)) + (s1 * s2) - (s0 & 16'h0f0f);
    f = (f ^ (f << 1)) + (s0 ^ s1 ^ s2) + 16'h1234;
  end
  // incomplete list: `b` is read but not an event term
  always @(a) y_part = a & b;
  // reads its own output
  always @(a) y_self = y_self + a;
  integer k = 0;
  initial #305 $finish;
  always @(posedge clk) begin
    k <= k + 1;
{drive}    if (k % 3 == 0) a <= 16'(k * 7 + 1);
    if (k % 3 == 1) b <= 16'(k * 11 + 3);
    s0 <= 16'(k * 3); s1 <= 16'(k ^ 16'h55); if (k % 4 != 0) s2 <= 16'(k + 9);
    $display("%0d f=%h p=%h s=%h x=%h y=%h", k, f, y_part, y_self, {fold}, {weighted});
  end
endmodule
"#,
        terms = terms.join(" or "),
    )
}

#[test]
fn many_terms_lose_the_memo() {
    let (text, out) = check("lc_many", &src(32, 16), None);
    assert!(out.contains("f="), "{out}");
    // the few-term long block, the incomplete list and the self-reading one keep it
    assert_eq!(memos(&text), 3, "memos: {}", memos(&text));
}

#[test]
fn the_switch_restores_the_memo() {
    let (text, out) = check("lc_off_many", &src(32, 16), Some("0"));
    assert!(out.contains("f="), "{out}");
    assert_eq!(memos(&text), 4, "memos: {}", memos(&text));
}

/// A block that reads a variable outside its list must not run when only that variable moves.
#[test]
fn an_incomplete_list_still_ignores_the_unlisted_variable() {
    let (_text, out) = check(
        "lc_part",
        r#"
module top;
  logic [7:0] a = 1, b = 2, y;
  initial begin
    #1 a = 8'd5;
    #1 $display("y=%0d", y);
    #1 b = 8'd7;
    #1 $display("y=%0d", y);
    #1 a = 8'd6;
    #1 $display("y=%0d", y);
    $finish;
  end
  always @(a) y = a + b;
endmodule
"#,
        None,
    );
    // the second print must still show the sum from before `b` moved (Verilator: not combinational,
    // runs on a change of `a` only)
    let ys: Vec<&str> = out.lines().filter(|l| l.starts_with("y=")).collect();
    assert_eq!(ys.len(), 3, "{out}");
    assert_eq!(ys[0], ys[1], "{out}");
    assert_ne!(ys[1], ys[2], "{out}");
}

/// The memo stores its terms once: the first call and a changed call share the store (v8-memo).
/// Red first: with `CARC_NO_MEMO_ONCE=1` (the old text) every memo holds two copies.
#[test]
fn the_memo_stores_each_term_once() {
    let (text, out) = check("lc_once", &src(32, 16), Some("0"));
    assert!(out.contains("f="), "{out}");
    let n = memos(&text);
    assert_eq!(n, 4, "memos: {n}");
    // the 48-term memo stores once, the three memos of 1 to 3 terms keep both copies
    assert_eq!(
        text.matches(" = c0;").count(),
        3 * 2 + 1,
        "stores of term 0"
    );
}

#[test]
fn the_once_switch_restores_two_stores() {
    let (text, out) = check_env(
        "lc_off_once",
        &src(32, 16),
        Some("0"),
        Some("CARC_NO_MEMO_ONCE"),
    );
    assert!(out.contains("f="), "{out}");
    let n = memos(&text);
    assert_eq!(text.matches(" = c0;").count(), 2 * n, "two stores per memo");
}

/// Two long blocks that read only their terms (the cap is lifted so size does not decide): `p`/`q`
/// close a combinational loop (an SR latch built of two `always @(..)` blocks), `r` does not.
/// The loop members keep the memo (a promoted member runs its whole body on every settle pass);
/// `CARC_LATCH_ON_LOOPS=1` promotes them (v8-memo; XuanTie-E902).
fn loop_src() -> String {
    let long = |o: &str, a: &str, b: &str| {
        format!(
            r#"  always @({a} or {b}) begin
    {o} = (((16'({a}) + 16'({b})) * 16'({a})) ^ (16'({a}) - 16'({b}))) + (((16'({b}) ^ (16'({a}) << 2)) + (16'({a}) & 16'({b})) + (16'({a}) | 16'({b}))) ^ ((16'({a}) ^ (16'({a}) >> 5)) + (16'({b}) * 16'({a})) - (16'({a}) & 16'h0f0f)))
        + (((16'({a}) ^ 16'({b})) + 16'h1234) ^ ((16'({b}) << 1) + (16'({a}) >> 3) + (16'({a}) * 3)) ^ (((16'({a}) + 7) * (16'({b}) + 9)) - (16'({b}) ^ 16'h5a5a)));
  end
"#
        )
    };
    format!(
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [15:0] s0, s1, s2, p, q, r;
{}{}{}  integer k = 0;
  initial #105 $finish;
  always @(posedge clk) begin
    k <= k + 1;
    s0 <= 16'(k * 3); s1 <= 16'(k ^ 16'h55); s2 <= 16'(k + 9);
    $display("%0d p=%h q=%h r=%h", k, p, q, r);
  end
endmodule
"#,
        long("p", "s0", "q"),
        long("q", "s1", "p"),
        long("r", "s0", "s2")
    )
}

#[test]
fn big_blocks_on_a_comb_loop_keep_the_memo() {
    let mx = ("CARC_LATCH_MAX", "100000");
    let (t, out) = check_sets("lc_loop", &loop_src(), &[mx]);
    assert!(out.contains("p="), "{out}");
    // `r` was promoted; `p` and `q` close a loop and stay
    assert_eq!(memos(&t), 2, "memos: {}", memos(&t));
    let (t, _) = check_sets(
        "lc_on_loop",
        &loop_src(),
        &[mx, ("CARC_LATCH_ON_LOOPS", "1")],
    );
    assert_eq!(memos(&t), 0, "memos: {}", memos(&t));
}
