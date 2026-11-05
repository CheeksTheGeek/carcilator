// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! NVDLA's testbench memory (`axi_memory.v`): `logic [31:0] memory [SIZE]` with SIZE = 2^27 words,
//! read and written by an event-driven (queue-using) `always` block. The element limit of native
//! arrays was 2^26, so the array stayed a `Vec<BitVec>` of 134 217 728 entries: 13 % of NVDLA's
//! hello run was `vec![BitVec::zero(32); N]` and the clone of each element, plus the page faults of
//! ~6 GB (lane v8-nvdla). A native `Vec<u32>` is one zeroed allocation whose pages are touched
//! lazily.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-bigmem");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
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

fn src(size: u64) -> String {
    format!(
        r#"
module mem #(parameter logic [63:0] SIZE) (input clk, input we, input [63:0] addr,
                                          input [31:0] wd);
  logic [31:0] rd;
  logic [31:0] memory [SIZE];
  typedef struct packed {{ logic [7:0] id; logic [63:0] addr; }} e_t;
  e_t q [$];
  always @(posedge clk) begin
    e_t e;
    if (we) begin
      e.id = wd[7:0]; e.addr = addr;
      q.push_back(e);
      memory[addr][15:8] = wd[15:8];
      memory[addr][7:0] = wd[7:0];
      memory[addr][31:16] = wd[31:16];
    end
    rd <= memory[addr + 1] ^ 32'(q.size());
  end
endmodule
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic we; logic [63:0] addr; logic [31:0] wd;
  mem #(.SIZE(64'd{size})) m(.clk(clk), .we(we), .addr(addr), .wd(wd));
  logic [31:0] cnt = 0; always @(posedge clk) cnt <= cnt + wd;
  wire [31:0] y = cnt ^ addr[31:0];
  integer i;
  initial begin
    we = 0; addr = 0; wd = 0;
    for (i = 0; i < 8; i = i + 1) begin
      @(negedge clk); we = i[0]; addr = (64'd{last}) - i; wd = 32'h01020304 * (i + 1);
      @(posedge clk); #1 $display("%0t rd=%h y=%h", $time, m.rd, y);
    end
    $finish;
  end
endmodule
"#,
        last = size - 2
    )
}

/// 2^27 words: native (a `Vec<u32>`), not a `Vec<BitVec>`.
#[test]
fn a_128m_word_memory_is_a_native_array() {
    let d = elaborate_src("bm_big", &src(1 << 27));
    let got = run_generated(&d, "bm_big");
    assert!(got.1.contains("rd="), "{got:?}");
    let s = last_source();
    if let Some(t) = std::env::var_os("BM_DUMP") {
        std::fs::write(t, &s).unwrap();
    }
    assert!(
        !s.contains("vec![BitVec::zero(32); 134217728]"),
        "the memory is a Vec<BitVec>"
    );
    assert!(s.contains("vec![0; 134217728]"), "no native memory");
}

/// A small one equals the interpreter (same program).
#[test]
fn a_small_memory_equals_the_interpreter() {
    let d = elaborate_src("bm_small", &src(1 << 10));
    let want = interp(&d);
    assert!(want.1.contains("rd="), "{want:?}");
    assert_eq!(want, run_generated(&d, "bm_small"));
}

/// NVDLA's testbench loads and dumps the memory by hierarchical `$readmemh` / `$writememh` from an
/// event-driven process (`csb_master_seq.v`). That access used to take the array out of the native
/// fields ("event kernel access to a native unpacked array"), so it stayed a `Vec<BitVec>`.
fn rw_src(size: u64) -> String {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-bigmem");
    std::fs::create_dir_all(&dir).unwrap();
    let inp = dir.join(format!("in{size}.hex"));
    std::fs::write(&inp, "01020304\n0a0b0c0d\n@5\ndeadbeef\n12345678\n").unwrap();
    let out = dir.join(format!("out{size}.hex"));
    format!(
        r#"
module mem #(parameter logic [63:0] SIZE) (input clk, input [63:0] addr);
  logic [31:0] memory [SIZE];
  logic [31:0] rd;
  logic [63:0] q [$];
  always @(posedge clk) begin
    q.push_back(addr);
    if (q.size() > 3) void'(q.pop_front());
    rd <= memory[addr] + memory[addr + 1] + 32'(q.size());
  end
endmodule
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [63:0] addr = 0;
  mem #(.SIZE(64'd{size})) m(.clk(clk), .addr(addr));
  logic [31:0] cnt = 0; always @(posedge clk) cnt <= cnt + 1;
  wire [31:0] y = cnt ^ addr[31:0];
  integer i;
  initial begin
    $readmemh("{inp}", top.m.memory, 0, 7);
    for (i = 0; i < 8; i = i + 1) begin
      addr = i;
      @(posedge clk); #1 $display("%0t rd=%h y=%h", $time, m.rd, y);
    end
    $writememh("{out}", top.m.memory, 2, 6);
    $finish;
  end
endmodule
"#,
        inp = inp.display(),
        out = out.display()
    )
}

#[test]
fn readmem_and_writemem_keep_a_big_memory_native() {
    let d = elaborate_src("bm_rw_big", &rw_src(1 << 27));
    let got = run_generated(&d, "bm_rw_big");
    assert!(got.1.contains("rd="), "{got:?}");
    let s = last_source();
    if let Some(t) = std::env::var_os("BM_DUMP") {
        std::fs::write(t, &s).unwrap();
    }
    assert!(
        !s.contains("vec![BitVec::zero(32); 134217728]"),
        "the memory is a Vec<BitVec>"
    );
    let out = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-bigmem")
        .join(format!("out{}.hex", 1u64 << 27));
    assert_eq!(
        std::fs::read_to_string(out).unwrap(),
        "00000000\n00000000\n00000000\ndeadbeef\n12345678\n"
    );
}

#[test]
fn readmem_and_writemem_equal_the_interpreter() {
    let d = elaborate_src("bm_rw_small", &rw_src(1 << 10));
    let want = interp(&d);
    assert!(want.1.contains("rd="), "{want:?}");
    assert_eq!(want, run_generated(&d, "bm_rw_small"));
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-bigmem");
    assert_eq!(
        std::fs::read_to_string(dir.join("out1024.hex")).unwrap(),
        "00000000\n00000000\n00000000\ndeadbeef\n12345678\n"
    );
}
