// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Random differential for DPI on the static schedule: each seed makes a small random design with
//! `pure` imports (in continuous assignments, `always_comb` and clocked code), a stateful
//! non-context import and a `context` import that calls two exports, all in clocked processes on
//! different edges. The design is built with native code and the C implementation, with native code
//! and the Rust module (every `RUST_EVERY`-th seed), and with the interpreter; all outputs must be
//! identical.
//!
//! `CARC_DPI_FUZZ_N` sets the number of designs (default 40), `CARC_DPI_FUZZ_J` the parallelism.
//! A summary line counts the designs whose DPI calls were all static (`dynamic=0`).
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const RUST_EVERY: u64 = 3;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const C_FILE: &str = r#"
extern int note(int);
extern int mix(int);
int padd(int a, int b) { return (int)((unsigned)a * 3u + (unsigned)b); }
long long pl(long long a) { return (long long)((unsigned long long)a * 31ull + 7ull); }
signed char pby(signed char a) { return (signed char)((unsigned)a * 5u + 1u); }
short psh(short a) { return (short)((unsigned)a * 77u - 3u); }
int nctr(int a) {
  static unsigned s = 1;
  s = s * 5u + (unsigned)a;
  return (int)s;
}
int bump(int a) { return (int)((unsigned)note(a & 7) + (unsigned)mix(a & 3)); }
"#;

const RS_FILE: &str = r#"
pub fn padd(a: i32, b: i32) -> i32 { a.wrapping_mul(3).wrapping_add(b) }
pub fn pl(a: i64) -> i64 { a.wrapping_mul(31).wrapping_add(7) }
pub fn pby(a: i8) -> i8 { a.wrapping_mul(5).wrapping_add(1) }
pub fn psh(a: i16) -> i16 { a.wrapping_mul(77).wrapping_sub(3) }
static S: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
pub fn nctr(a: i32) -> i32 {
    use std::sync::atomic::Ordering::Relaxed;
    let s = S.load(Relaxed).wrapping_mul(5).wrapping_add(a as u32);
    S.store(s, Relaxed);
    s as i32
}
pub fn bump(cx: &mut crate::DpiCx<'_>, a: i32) -> i32 {
    cx.note(a & 7).wrapping_add(cx.mix(a & 3))
}
"#;

fn expr(r: &mut Rng, vars: &[String], depth: u32) -> String {
    if depth == 0 || r.below(5) == 0 {
        return if r.below(4) == 0 {
            format!("{}", r.below(50))
        } else {
            vars[r.below(vars.len() as u64) as usize].clone()
        };
    }
    let a = expr(r, vars, depth - 1);
    let b = expr(r, vars, depth - 1);
    match r.below(9) {
        0 => format!("({a} + {b})"),
        1 => format!("({a} - {b})"),
        2 => format!("({a} ^ {b})"),
        3 => format!("({a} & {b})"),
        4 => format!("padd({a}, {b})"),
        5 => format!("int'(pl(longint'({a})))"),
        6 => format!("int'(pby(byte'({a})))"),
        7 => format!("int'(psh(shortint'({a})))"),
        _ => format!("(({a} > {b}) ? {a} : {b})"),
    }
}

fn design(seed: u64) -> String {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let mut s = String::new();
    s.push_str(
        "module t;\n  reg clk = 0;\n  always #5 clk = ~clk;\n\
  import \"DPI-C\" pure function int padd(input int a, input int b);\n\
  import \"DPI-C\" pure function longint pl(input longint a);\n\
  import \"DPI-C\" pure function byte pby(input byte a);\n\
  import \"DPI-C\" pure function shortint psh(input shortint a);\n\
  import \"DPI-C\" function int nctr(input int a);\n\
  import \"DPI-C\" context function int bump(input int a);\n\
  export \"DPI-C\" function note;\n  export \"DPI-C\" function mix;\n\
  int a0 = 1, a1 = 2, a2 = 3, a3 = 4, cnt = 0, seen = 0, k = 0;\n\
  function int note(input int a);\n    seen = seen + a;\n    return seen;\n  endfunction\n\
  function int mix(input int a);\n    k = k ^ a;\n    return k;\n  endfunction\n\
  int w0, w1, c0, c1;\n",
    );
    let base: Vec<String> = ["a0", "a1", "a2", "a3", "cnt"].map(String::from).to_vec();
    let mut withw = base.clone();
    withw.push("w0".into());
    withw.push("w1".into());
    // combinational
    let _ = writeln!(s, "  assign w0 = {};", expr(&mut r, &base, 2));
    let _ = writeln!(s, "  assign w1 = {};", expr(&mut r, &withw[..6], 2));
    let _ = writeln!(s, "  always_comb c0 = {};", expr(&mut r, &withw, 2));
    let _ = writeln!(s, "  always_comb c1 = {};", expr(&mut r, &withw, 2));
    let mut all = withw.clone();
    all.push("c0".into());
    all.push("c1".into());
    // posedge process: counts, assigns, may call the stateful and the context import
    let _ = writeln!(s, "  always @(posedge clk) begin\n    cnt <= cnt + 1;");
    for v in ["a0", "a1", "a2"] {
        let e = expr(&mut r, &all, 2);
        match r.below(6) {
            0 => {
                let _ = writeln!(s, "    {v} <= nctr({e});");
            }
            1 => {
                let _ = writeln!(s, "    {v} <= bump({e});");
            }
            _ => {
                let _ = writeln!(s, "    {v} <= {e};");
            }
        }
    }
    let _ = writeln!(
        s,
        "    if (cnt % {} == 0) $display(\"p cnt=%0d a=%0d %0d %0d %0d w=%0d %0d c=%0d %0d seen=%0d k=%0d\", cnt, a0, a1, a2, a3, w0, w1, c0, c1, seen, k);",
        1 + r.below(4)
    );
    let _ = writeln!(
        s,
        "    if (cnt == {}) begin\n      $display(\"end a=%0d %0d %0d %0d seen=%0d k=%0d\", a0, a1, a2, a3, seen, k);\n      $finish;\n    end\n  end",
        20 + r.below(30)
    );
    // negedge process: mode 0 plain (pure calls only, so the posedge process is the only unit with
    // effects and everything can stay static), mode 1 with effects (calls, `$display`; the
    // schedule orders two effectful clocked units dynamically), mode 2 none. Half of the plain
    // ones read what the exports wrote (a blocking-write race against the caller: dynamic).
    let mode = r.below(3);
    if mode != 2 {
        let _ = writeln!(s, "  always @(negedge clk) begin");
        let e = expr(&mut r, &all, 2);
        if mode == 1 {
            match r.below(3) {
                0 => {
                    let _ = writeln!(s, "    a3 <= nctr({e});");
                }
                1 => {
                    let _ = writeln!(s, "    a3 <= bump({e});");
                }
                _ => {
                    let _ = writeln!(s, "    a3 <= {e};");
                }
            }
            let _ = writeln!(
                s,
                "    if (cnt % {} == 1) $display(\"n cnt=%0d a3=%0d seen=%0d k=%0d c0=%0d\", cnt, a3, seen, k, c0);",
                2 + r.below(3)
            );
        } else if r.below(2) == 0 {
            let _ = writeln!(s, "    a3 <= {e} + seen - k;");
        } else {
            let _ = writeln!(s, "    a3 <= {e};");
        }
        let _ = writeln!(s, "  end");
    }
    s.push_str("endmodule\n");
    s
}

fn build_run(
    work: &Path,
    tag: &str,
    interp: bool,
    src: &Path,
    dpi: &Path,
) -> Result<(String, String), String> {
    let out = work.join(format!("o_{tag}"));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(work);
    if interp {
        cmd.arg("--interp");
    } else {
        cmd.env("CARCILATOR_CODEGEN", "native");
        cmd.env("CARC_SCHED_DPI_REPORT", work.join(format!("rep_{tag}.txt")));
    }
    cmd.args([
        "--binary",
        "--build",
        "-Wno-fatal",
        "--prefix",
        "Vt",
        "-Mdir",
    ])
    .arg(&out)
    .arg(src)
    .arg(dpi);
    let b = cmd.output().map_err(|e| e.to_string())?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    if !b.status.success() {
        return Err(format!("{tag} build failed:\n{log}"));
    }
    let r = Command::new(out.join("Vt"))
        .output()
        .map_err(|e| e.to_string())?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let text = text
        .lines()
        .filter(|l| !l.starts_with("- Verilator") && !l.starts_with("- S i m"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok((
        format!("exit={}\n{text}", r.status.code().unwrap_or(-1)),
        log,
    ))
}

#[test]
fn random_dpi_native_equals_interp() {
    let n: u64 = std::env::var("CARC_DPI_FUZZ_N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(40);
    let jobs: usize = std::env::var("CARC_DPI_FUZZ_J")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);
    let tmp: PathBuf = std::env::temp_dir().join(format!("carc-dpi-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let next = AtomicUsize::new(0);
    let all_static = AtomicUsize::new(0);
    let compared = AtomicUsize::new(0);
    let bad = std::sync::Mutex::new(Vec::<String>::new());
    let reasons = std::sync::Mutex::new(std::collections::BTreeMap::<String, usize>::new());
    std::thread::scope(|sc| {
        for _ in 0..jobs {
            sc.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::SeqCst) as u64;
                    if seed >= n {
                        break;
                    }
                    let work = tmp.join(format!("s{seed}"));
                    std::fs::create_dir_all(&work).unwrap();
                    let src = work.join("design.v");
                    let text = design(seed);
                    std::fs::write(&src, &text).unwrap();
                    std::fs::write(work.join("dpi.c"), C_FILE).unwrap();
                    std::fs::write(work.join("dpi.rs"), RS_FILE).unwrap();
                    let res = (|| {
                        let ic = build_run(&work, "ic", true, &src, &work.join("dpi.c"))?;
                        let nc = build_run(&work, "nc", false, &src, &work.join("dpi.c"))?;
                        let nr = if seed.is_multiple_of(RUST_EVERY) {
                            Some(build_run(&work, "nr", false, &src, &work.join("dpi.rs"))?)
                        } else {
                            None
                        };
                        Ok::<_, String>((ic, nc, nr))
                    })();
                    match res {
                        Err(e) => bad.lock().unwrap().push(format!("seed {seed}: {e}")),
                        Ok((ic, nc, nr)) => {
                            compared.fetch_add(1, Ordering::SeqCst);
                            if nc.0 != ic.0 || nr.as_ref().is_some_and(|x| x.0 != ic.0) {
                                bad.lock().unwrap().push(format!(
                                    "seed {seed}: outputs differ\n--interp--\n{}\n--native c--\n{}\n--native rs--\n{}\n--design--\n{text}",
                                    ic.0,
                                    nc.0,
                                    nr.map(|x| x.0).unwrap_or_default()
                                ));
                            } else if ic.0.lines().count() < 3 {
                                bad.lock()
                                    .unwrap()
                                    .push(format!("seed {seed}: trivial output {:?}", ic.0));
                            }
                            if nc.1.contains("using the hybrid") {
                                bad.lock().unwrap().push(format!("seed {seed}: hybrid fallback"));
                            }
                            let rep = std::fs::read_to_string(work.join("rep_nc.txt"))
                                .unwrap_or_default();
                            *reasons
                                .lock()
                                .unwrap()
                                .entry(rep.trim().to_string())
                                .or_default() += 1;
                            if rep.contains("dynamic=0") {
                                all_static.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                    }
                    let _ = std::fs::remove_dir_all(&work);
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&tmp);
    let bad = bad.into_inner().unwrap();
    for (k, v) in reasons.into_inner().unwrap() {
        eprintln!("  {v:5} x {k}");
    }
    eprintln!(
        "random DPI differential: {} designs compared, {} with every DPI call static, {} mismatches/failures",
        compared.load(Ordering::SeqCst),
        all_static.load(Ordering::SeqCst),
        bad.len()
    );
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
