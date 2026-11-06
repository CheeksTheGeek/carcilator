// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A design that calls DPI imports is cut into library crates like any other (v8-split): the
//! binary crate keeps `main`, the `#[no_mangle]` exports and the `build.rs` that links the user's
//! archive; the libraries reach C through `dpi_c`'s `extern "C"` declarations. Forced small
//! (`CARCILATOR_SPLIT_MIN=1`, a few KB per crate) the native build must have several library
//! crates and print what the interpreter prints.
use std::process::Command;

const SV_H: &str = r#"
import "DPI-C" function int dpi_add(input int a, input int b);
import "DPI-C" function void dpi_store(input longint unsigned addr, input longint unsigned d);
import "DPI-C" function longint unsigned dpi_load(input longint unsigned addr);
import "DPI-C" context function int dpic_ctx(input int a);
export "DPI-C" function dpix_set;
int stored;
function void dpix_set(input int v); stored = v; endfunction

module leaf #(parameter int ID = 0) (input logic clk, input logic [31:0] x, output logic [31:0] y);
  logic [31:0] acc;
  always_ff @(posedge clk) begin
    acc <= dpi_add(acc, x + ID);
    if (acc[3:0] == 4'd5) dpi_store(64'(ID), 64'(acc));
  end
  assign y = acc ^ dpi_add(x, ID);
endmodule

module t;
  logic clk = 0;
  logic [31:0] x = 1;
  logic [31:0] y [4];
  genvar i;
  for (i = 0; i < 4; i++) begin : g
    leaf #(i) u (.clk(clk), .x(x + i), .y(y[i]));
  end
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x <= x + 3;
    n <= n + 1;
    if (n % 7 == 0) $display("n=%0d y=%0d %0d %0d %0d ld=%0d ctx=%0d", n, y[0], y[1], y[2], y[3], dpi_load(64'(n % 4)), dpic_ctx(n));
  end
  initial begin
    #200 $display("stored=%0d", stored);
    $finish;
  end
endmodule
"#;

const C_H: &str = r#"
#include <stdio.h>
#include "svdpi.h"
extern void dpix_set(int v);
static unsigned long long mem[8];
int dpi_add(int a, int b) { return a + b * 3; }
void dpi_store(unsigned long long a, unsigned long long d) { mem[a & 7] = d; }
unsigned long long dpi_load(unsigned long long a) { return mem[a & 7]; }
int dpic_ctx(int a) { dpix_set(a * 2); return a + 1; }
"#;

/// A flat design (one module, no context import, no export): the static-schedule emitter.
const SV_F: &str = r#"
import "DPI-C" function int dpi_add(input int a, input int b);
import "DPI-C" function void dpi_store(input longint unsigned addr, input longint unsigned d);
import "DPI-C" function longint unsigned dpi_load(input longint unsigned addr);
module t;
  logic clk = 0;
  logic [31:0] a0, a1, a2, a3, x = 1;
  logic [31:0] c0, c1;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin x <= x + 3; a0 <= dpi_add(a0, x); end
  always_ff @(posedge clk) a1 <= dpi_add(a1, x + 1);
  always_ff @(posedge clk) a2 <= a0 ^ a1 + 2;
  always_ff @(posedge clk) begin a3 <= a2 + a0; if (a3[2:0] == 3'd1) dpi_store(64'(a3[5:3]), 64'(a3)); end
  always_comb c0 = a0 + a1;
  always_comb c1 = dpi_add(c0, 5);
  int n = 0;
  always @(posedge clk) begin
    n <= n + 1;
    if (n % 5 == 0) $display("n=%0d %0d %0d %0d %0d c1=%0d ld=%0d", n, a0, a1, a2, a3, c1, dpi_load(64'(n % 8)));
    if (n == 40) $finish;
  end
endmodule
"#;

const C_F: &str = r#"
#include <stdio.h>
#include "svdpi.h"
static unsigned long long mem[8];
int dpi_add(int a, int b) { return a + b * 3; }
void dpi_store(unsigned long long a, unsigned long long d) { mem[a & 7] = d; }
unsigned long long dpi_load(unsigned long long a) { return mem[a & 7]; }
"#;

fn run(native: bool, split: bool, flat: bool) -> (String, usize) {
    let tmp = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "carc-dpisplit-{}-{native}-{split}-{flat}",
            std::process::id()
        ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let (sv, c) = if flat { (SV_F, C_F) } else { (SV_H, C_H) };
    std::fs::write(tmp.join("t.sv"), sv).unwrap();
    std::fs::write(tmp.join("d.c"), c).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_carcilator"));
    cmd.current_dir(&tmp);
    if native {
        cmd.env("CARCILATOR_CODEGEN", "native");
    }
    if split {
        cmd.env("CARCILATOR_SPLIT_MIN", "1")
            .env("CARCILATOR_CRATE_BYTES", "3000");
    }
    let mut args = vec![
        "--binary", "--build", "--prefix", "Vt", "-Mdir", "obj", "t.sv", "d.c",
    ];
    if !native {
        args.push("--interp");
    }
    let b = cmd.args(args).output().unwrap();
    let log = String::from_utf8_lossy(&b.stdout).into_owned() + &String::from_utf8_lossy(&b.stderr);
    assert!(b.status.success(), "{log}");
    assert!(!log.contains("using the hybrid"), "{log}");
    let libs = std::fs::read_dir(tmp.join("obj/.Vt_rsn/c"))
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("n_c"))
                .count()
        })
        .unwrap_or(0);
    let r = Command::new(tmp.join("obj/Vt")).output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&tmp);
    let out = out
        .lines()
        .filter(|l| !l.starts_with("- "))
        .collect::<Vec<_>>()
        .join("\n");
    (out, libs)
}

fn check(flat: bool) {
    let (want, _) = run(false, false, flat);
    assert!(want.contains("c1=") || want.contains("ctx="), "{want}");
    let (single, l0) = run(true, false, flat);
    assert_eq!(l0, 0);
    assert_eq!(single, want);
    let (split, libs) = run(true, true, flat);
    assert!(libs >= 2, "expected several library crates, got {libs}");
    assert_eq!(split, want);
}

#[test]
fn split_dpi_hierarchy_matches_the_interpreter() {
    check(false);
}

#[test]
fn split_dpi_flat_design_matches_the_interpreter() {
    check(true);
}
