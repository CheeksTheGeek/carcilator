// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Front-end constructs that stopped RTLMeter designs (HummingbirdV2, BlackParrot, Caliptra,
//! OpenTitan), each run through `--interp --binary`. The expected outputs are the reference
//! Verilator's on the same source.
use std::path::{Path, PathBuf};
use std::process::Command;

fn workdir(name: &str) -> PathBuf {
    let d = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("carc-rtlm-fe-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Build `src` (top module `top`) and return (build output, simulation stdout without the `- `
/// statistics lines, simulation exit status).
fn run(name: &str, src: &str) -> (String, String, Option<i32>) {
    let dir = workdir(name);
    std::fs::write(dir.join("t.sv"), src).unwrap();
    let b = Command::new(env!("CARGO_BIN_EXE_carcilator"))
        .current_dir(&dir)
        .args([
            "--interp",
            "--binary",
            "--two-state",
            // these tests expect Verilator's `$stop` after `$error` (LRM 20.10 does not stop)
            "--stop-fail",
            "-Wno-fatal",
            "--Mdir",
            "o",
            "--top-module",
            "top",
            "t.sv",
        ])
        .output()
        .unwrap();
    let build =
        String::from_utf8_lossy(&b.stderr).into_owned() + &String::from_utf8_lossy(&b.stdout);
    let exe = dir.join("o/Vtop");
    if !Path::new(&exe).exists() {
        let _ = std::fs::remove_dir_all(&dir);
        return (build, String::new(), None);
    }
    let r = Command::new(&exe).current_dir(&dir).output().unwrap();
    let out: String = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    (build, out, r.status.code())
}

#[test]
fn labelled_concurrent_assertion() {
    // HummingbirdV2-E203: `LABEL: assert property (...) else $fatal(...)` at module level.
    let (build, out, _) = run(
        "lbl",
        "module sub(input clk);\n  reg [3:0] c = 0;\n  \
         always @(posedge clk) begin c <= c + 1; if (c == 8) $finish; end\n\
         LBL: assert property (@(posedge clk) c < 4) else $error(\"too big %0d\", c);\n\
         endmodule\nmodule top;\n  reg clk = 0; always #5 clk = ~clk;\n  sub u(.clk(clk));\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(
        out,
        // The action block of a concurrent assertion runs in the Reactive region (IEEE 1800-2023
        // 16.14.1), after the nonblocking update of the tick that failed it: `c` is 5, the
        // assertion saw the sampled 4.
        "[45] %Error: t.sv:4: Assertion failed in top.u.LBL: too big 5\n\
         %Error: t.sv:4: Verilog $stop\nAborting...\n"
    );
}

#[test]
fn percent_m_names_blocks_and_subroutines() {
    let (build, out, _) = run(
        "m",
        "package p; function void pf; $display(\"pf %m\"); endfunction endpackage\n\
         class K; function void km; $display(\"km %m\"); endfunction endclass\n\
         module sub; task st; begin : SB $display(\"st %m\"); end endtask initial st; endmodule\n\
         module top;\n  sub u();\n  task tk; $display(\"tk %m\"); endtask\n  \
         function void fn1; $display(\"fn %m\"); endfunction\n  \
         initial begin : B\n    K k = new;\n    $display(\"%m %%m\");\n    \
         begin : C $display(\"%m\"); $display(\"%s\", $sformatf(\"s %m\")); end\n    \
         fork begin : D $display(\"%m\"); end join\n    tk; fn1(); p::pf(); k.km();\n  end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    let mut lines: Vec<&str> = out.lines().collect();
    lines.sort_unstable();
    let mut want = vec![
        "top.B %m",
        "top.B.C",
        "s top.B.C",
        "top.B.D",
        "tk top.tk",
        "fn top.fn1",
        "pf p.pf",
        "km $unit.K.km",
        "st top.u.st.SB",
    ];
    want.sort_unstable();
    assert_eq!(lines, want);
}

#[test]
fn pattern_default_unbased_unsized() {
    // BlackParrot: `'{field: x, default: '0}` in a continuous assignment.
    let (build, out, _) = run(
        "pat",
        "module top;\n  typedef struct packed { logic [3:0] a; logic [7:0] b; logic c; } s_t;\n  \
         s_t x, z, w; logic [3:0] r = 4'h5;\n  assign x = '{a: r, default: '0};\n  \
         assign z = '{a: r, default: '1};\n  always_comb w = '{b: {r, r}, default: 'x};\n  \
         s_t y = '{default: '1};\n  initial #1 $display(\"%h %h %h %b\", x, y, z, w);\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "0a00 1fff 0bff 0000010101010\n");
}

#[test]
fn unpacked_slices_and_equivalent_arrays() {
    // Caliptra: `.r0(r0_c0_delayed[WIDTH-1:0])`, a slice of an unpacked array on a port; and
    // assignments between unpacked arrays with different index ranges (LRM 7.6).
    let (build, out, _) = run(
        "slice",
        "module sub #(parameter W=3) (input logic [1:0] a [W-1:0], output logic [7:0] o);\n  \
         always_comb begin o = 0; for (int i = 0; i < W; i++) o = o * 4 + a[i]; end\nendmodule\n\
         module top;\n  localparam W = 3;\n  logic [1:0] d [W:0];\n  logic [1:0] e [0:W];\n  \
         logic [1:0] q [0:2];\n  logic [1:0] s [2:0];\n  logic [7:0] o1, o2, o3;\n  \
         sub #(.W(W)) u1(.a(d[W-1:0]), .o(o1));\n  sub #(.W(W)) u2(.a(d[W:1]), .o(o2));\n  \
         sub #(.W(W)) u3(.a(e[1:3]), .o(o3));\n  initial begin\n    \
         for (int i = 0; i <= W; i++) begin d[i] = 2'(i); e[i] = 2'(3 - i); end\n    \
         q = d[3:1]; s = q;\n    \
         #1 $display(\"%h %h %h | %h %h %h | %h %h %h\", o1, o2, o3, q[0], q[1], q[2], s[2], s[1], s[0]);\n  \
         end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "06 1b 06 | 3 2 1 | 3 2 1\n");
}

#[test]
fn enum_port_accepts_integral_but_assignment_does_not() {
    // OpenTitan: a `logic [3:0]` connected to a `mubi4_t` (enum) input port.
    let decl = "typedef enum logic [3:0] {A = 4'h6, B = 4'h9} e_t;\n\
                module sub(input e_t i, output logic [3:0] o); assign o = i; endmodule\n";
    let (build, out, _) = run(
        "enum-pin",
        &format!(
            "{decl}module top;\n  logic [3:0] j = 4'h9; logic [3:0] o;\n  sub u(.i(j), .o(o));\n  \
             initial #1 $display(\"%h\", o);\nendmodule\n"
        ),
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "9\n");
    let (build, _, _) = run(
        "enum-assign",
        &format!(
            "{decl}module top;\n  logic [3:0] j = 4'h9; logic [3:0] o; e_t q;\n  \
             sub u(.i(j), .o(o));\n  initial begin q = j; #1 $display(\"%h\", o); end\nendmodule\n"
        ),
    );
    assert!(build.contains("%Error-ENUMVALUE: t.sv:6:"), "{build}");
    assert_eq!(build.matches("%Error-ENUMVALUE").count(), 1, "{build}");
}

#[test]
fn aggregate_parameter_and_concatenated_plusargs_format() {
    // OpenTitan `PartInfo[k].offset` (package localparam array of structs, run-time index);
    // BlackParrot `$value$plusargs({mem_str_p, "=%s"}, f)` with an untyped string parameter.
    let src = "package pk;\n  typedef struct packed { logic [7:0] offset; logic [3:0] size; logic flag; } info_t;\n  \
               localparam int N = 3;\n  localparam info_t Info [N] = '{\n    \
               '{offset: 8'h10, size: 4'h2, flag: 1'b0},\n    '{offset: 8'h20, size: 4'h4, flag: 1'b1},\n    \
               '{offset: 8'h40, size: 4'h8, flag: 1'b1}\n  };\n  \
               localparam logic [31:0] Tab [4] = '{32'h11, 32'h22, 32'h33, 32'h44};\nendpackage\n\
               module top #(parameter mem_str_p = \"mem\");\n  string f; int s;\n  initial begin\n    s = 0;\n    \
               for (int k = 0; k < pk::N; k++) if (pk::Info[k].flag) s += pk::Info[k].offset + pk::Info[k].size;\n    \
               for (int k = 0; k < 4; k++) s += pk::Tab[k];\n    \
               if ($value$plusargs({mem_str_p, \"=%s\"}, f)) $display(\"file %s\", f); else $display(\"none\");\n    \
               $display(\"s=%0d\", s);\n  end\nendmodule\n";
    let (build, out, _) = run("param", src);
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "none\ns=278\n");
}

#[test]
fn packed_foreach_and_system() {
    // Caliptra: `foreach (hw2reg.data_out[idx])` over a packed array of packed structs, and
    // `$system(cmd)` returning the exit status.
    let (build, out, _) = run(
        "foreach-system",
        "module top;\n  typedef struct packed { logic [3:0] a; logic b; } e_t;\n  e_t [3:0] arr;\n  \
         logic [1:0][2:0] m;\n  int r, n;\n  initial begin\n    \
         foreach (arr[i]) arr[i] = '{a: 4'(i), b: i[0]};\n    n = 0; foreach (m[i, j]) n += i * 10 + j;\n    \
         r = $system(\"exit 3\");\n    $display(\"r=%0d arr=%h n=%0d\", r, arr, n);\n  end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "r=3 arr=39060 n=36\n");
}

#[test]
fn sampled_functions_under_a_hierarchical_clock() {
    // Caliptra caliptra_top_sva.sv: `@(posedge `SVA_RDC_CLK)` names a clock in another module.
    let (build, out, _) = run(
        "hier-clock",
        "module dut(input clk);\n  reg [3:0] c = 0; reg done = 0;\n  \
         always @(posedge clk) begin c <= c + 1; done <= (c == 3); end\nendmodule\n\
         module sva;\n  P0: assert property (@(posedge top.u.clk) top.u.c != 8) else $display(\"FAILP0 %0t\", $time);\n  \
         P1: assert property (@(posedge top.u.clk) $rose(top.u.done) |-> top.u.c == 9) else $display(\"FAILP1 %0t\", $time);\n\
         endmodule\nmodule top;\n  reg clk = 0; always #5 clk = ~clk;\n  dut u(.clk(clk));\n  sva s();\n  \
         initial #200 $finish;\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "FAILP1 45\nFAILP0 85\n");
}

#[test]
fn always_star_reading_nothing_never_runs() {
    // LRM 9.4.2.2: the implicit event list of a body that reads no variable is empty, so the
    // process never wakes (Verilator ALWNEVER). A system task alone reads nothing. And LRM
    // 9.2.2.2.2: `D` does not run at time 0 either (its `q` never changes; the declaration's
    // initialiser is no event), so nothing is printed (Verilator prints `d 4`: `--legacy-star-init`).
    let (build, out, _) = run(
        "alwnever",
        "module top;\n  reg [3:0] q = 4;\n  always @* begin : C $display(\"c %m\"); end\n  \
         always @* begin : D $display(\"d %0d\", q); end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "");
}

#[test]
fn enum_methods_and_enum_formatting() {
    // OpenTitan sw_test_status_if.sv `sw_test_status.name()`; Verilator's tables: a value that
    // is no member names "" and steps to 0, `%p`/`%s` print the name (or the decimal value).
    let (build, out, _) = run(
        "enum-methods",
        "module top;\n  typedef enum {E01 = 1, E03 = 3, E04 = 4} e_t;\n  e_t e = E04; e_t u; string s;\n  \
         initial begin\n    u = e_t'(17);\n    \
         $display(\"%s %s [%s] %0d %0d %0d %0d\", e.name(), e.next().name(), u.name(), e.next(2), e.prev(), u.next(), e.num());\n    \
         $display(\"%0d %0d\", e.first(), e.last());\n    \
         s = $sformatf(\"%s\", E03); $display(\"[%s] %p %p %s\", s, e, u, E01);\n  end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "E04 E01 [] 3 3 3 3\n1 4\n[E03] E04 17 E01\n");
}

#[test]
fn export_in_uninstantiated_generate_branch_is_ignored() {
    // OpenTitan ibex_if_stage: the DPI exports of `gen_prefetch_buffer` with ICache=1.
    let (build, out, _) = run(
        "export-uninst",
        "module sub #(parameter bit ICache = 1);\n  if (ICache) begin : gen_icache\n  \
         end else begin : gen_prefetch_buffer\n    export \"DPI-C\" function get_key;\n    \
         function automatic int get_key(output bit [127:0] val); val = 0; return 0; endfunction\n  \
         end\nendmodule\nmodule top;\n  sub u();\n  initial $display(\"ok\");\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "ok\n");
}

#[test]
fn enum_method_argument_is_still_enumvalue() {
    // `obj.m(0)` looks like a port connection `.m(0)` in text but is a call: still ENUMVALUE
    // (t_class_param_enum_bad).
    let (build, _, _) = run(
        "enum-call",
        "typedef enum bit {A = 0, B = 1} enum_t;\nclass C;\n  function int toInt(enum_t t); return int'(t); endfunction\n\
         endclass\nmodule top;\n  initial begin\n    automatic C c = new;\n    void'(c.toInt(0));\n  end\nendmodule\n",
    );
    assert!(build.contains("%Error-ENUMVALUE"), "{build}");
}

#[test]
fn partial_force_and_release() {
    // Caliptra tb services: `force a.b[g].c = 1` of a member select of a variable (slang demotes
    // it to an invalid statement with BadProceduralForce; Verilator forces just those bits).
    let (build, out, _) = run(
        "force-partial",
        "module top;\n  typedef struct packed { logic we; logic [3:0] next; } f_t;\n  f_t [3:0] ctl;\n  \
         logic [7:0] v; wire [7:0] w; reg [7:0] d = 8'h00; assign w = d;\n  \
         for (genvar g = 1; g < 3; g++) begin : gl\n    initial begin\n      #(g*2) force ctl[g].we = 1'b1;\n      \
         force ctl[g].next = 4'h8 + g;\n    end\n  end\n  initial begin\n    ctl = '0; v = 0;\n    \
         force v[3:2] = 2'b11; force w[1] = 1'b1;\n    #5 $display(\"%h %h %h\", ctl, v, w);\n    \
         ctl = '1; v = 8'hf0; d = 8'h40;\n    #1 $display(\"%h %h %h\", ctl, v, w);\n    \
         release ctl[1].next; release v[2]; release w[1];\n    ctl = '0;\n    #1 $display(\"%h %h %h\", ctl, v, w);\n    \
         v = 8'h00; d = 8'h00;\n    #1 $display(\"%h %h\", v, w);\n  end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "06b20 0c 02\nfeb3f fc 42\n06a00 fc 40\n08 00\n");
}

#[test]
fn run_keeps_the_build_timing_mode() {
    // BlackParrot bsg_nonsynth_clock_gen picks its implementation with `ifdef VERILATOR_TIMING`,
    // which `--binary` defines (it implies --timing); the interpreter run elaborates again.
    let (build, out, _) = run(
        "timing-define",
        "module top;\n`ifdef VERILATOR_TIMING\n  initial $display(\"timing\");\n`else\n  missing_module m();\n`endif\n\
         endmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "timing\n");
}

#[test]
fn readmem_and_writemem_of_multi_dimensional_memories() {
    // Caliptra: `$readmemh("program.hex", ram, 0, BYTES-1)` into `logic [7:0] ram [DEPTH][N-1:0]`.
    // Verilator flattens every unpacked dimension (each walked from its lowest index, the
    // rightmost fastest) and counts addresses from the outer dimension's lowest index.
    let (build, out, _) = run(
        "rm2d",
        "module top;\n  logic [7:0] lin [16]; logic [7:0] ram [4][3:0]; logic [7:0] r2 [1:2][0:2];\n  \
         logic [7:0] back [3];\n  initial begin\n    \
         foreach (lin[k]) lin[k] = 8'(k);\n    $writememh(\"m.hex\", lin);\n    \
         $readmemh(\"m.hex\", ram, 0, 15);\n    \
         $display(\"%h %h %h %h\", ram[0][0], ram[0][3], ram[1][0], ram[3][2]);\n    \
         foreach (r2[i,j]) r2[i][j] = 8'(i*16+j);\n    $writememh(\"r.hex\", r2, 2, 4);\n    \
         $readmemh(\"r.hex\", back);\n    $display(\"%h %h %h\", back[0], back[1], back[2]);\n    \
         $finish;\n  end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "00 03 04 0e\n11 12 20\n", "{build}");
}

#[test]
fn assertion_control_off_kill_and_actions() {
    // HammerBlade: `$assertoff` until reset completes, then `$asserton`. `$assertoff` keeps
    // in-flight concurrent attempts (their failure is reported once back on); `$assertkill`
    // drops them. `$assertcontrol(9)` turns fail actions off, `(8)` back on, `(7)` turns pass
    // actions off. Expected outputs are Verilator's (`--assert`).
    let src = |ctl: &str| {
        format!(
            "module top;\n  reg clk = 0; always #5 clk = ~clk;\n  reg a = 0, b = 0;\n  \
             int fails = 0, passes = 0;\n  \
             assert property (@(posedge clk) a |-> ##2 b) passes++; else begin fails++; \
             $display(\"fail %0t\", $time); end\n  \
             always @(posedge clk) assert (b) else $display(\"imm %0t\", $time);\n  \
             initial begin\n    #22 a = 1;\n    #10 a = 0;\n    {ctl};\n    #8 $asserton;\n    \
             #30 $assertcontrol(9);\n    a = 1; #10 a = 0;\n    \
             #30 $assertcontrol(8); $assertcontrol(7);\n    a = 1; #10 a = 0; b = 1;\n    \
             #30 $display(\"fails=%0d passes=%0d\", fails, passes);\n    $finish;\n  end\nendmodule\n"
        )
    };
    let imm = "imm 5\nimm 15\nimm 25\nimm 45\n";
    let tail = "imm 55\nimm 65\nimm 115\n";
    let (build, out, _) = run("actl-off", &src("$assertoff"));
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, format!("{imm}fail 45\n{tail}fails=1 passes=6\n"));
    let (build, out, _) = run("actl-kill", &src("$assertkill"));
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, format!("{imm}{tail}fails=0 passes=7\n"));
}

#[test]
fn class_in_a_module_uses_module_variables_and_functions() {
    // A class declared in a module reads, writes and calls the module's members; with the
    // module not the first definition, these used to resolve against the wrong definition and
    // silently became method locals (t_assert_ctl_pass_actions). Expected output is
    // Verilator's.
    let (build, out, _) = run(
        "cls-mod",
        "module sub;\n  int hits = 0;\n  function int twice(int n); return 2*n; endfunction\n  \
         function void add(int n); hits += n; endfunction\n  \
         class K;\n    function void bump(int n); add(twice(n)); hits++; endfunction\n  endclass\n  \
         K k;\n  initial begin k = new; k.bump(3); k.bump(4); end\n  \
         final $display(\"%m hits=%0d\", hits);\nendmodule\n\
         module top;\n  int fails = 0;\n  class C;\n    function void f(); fails++; endfunction\n  \
         endclass\n  C c;\n  sub u();\n  \
         initial begin c = new; c.f(); c.f(); #1 $display(\"fails=%0d\", fails); $finish; end\n\
         endmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(out, "fails=2\ntop.u hits=16\n");
}

#[test]
fn virtual_interface_calls_dispatch_on_the_handle() {
    // A class drives `vif.a.f()` / `vif.b.f()` with `vif` holding one of two `outer_if`
    // instances: the call runs in the sub-interface instance of the interface the handle holds
    // at that moment (slang folds `.a` into the member; it is read back from the source).
    // `$error` at the default error limit then stops at once. Expected output is Verilator's.
    let (build, out, code) = run(
        "vif-dispatch",
        "interface inner_if; logic [7:0] cnt = 0;\n  \
         function automatic void bump(int n); cnt = cnt + 8'(n); endfunction\n  \
         function automatic logic [7:0] get(); return cnt; endfunction\nendinterface\n\
         interface outer_if; inner_if a (); inner_if b (); endinterface\n\
         class D; virtual outer_if vif;\n  \
         task run(); vif.a.bump(1); vif.b.bump(2); vif.b.bump(3); endtask\n  \
         function logic [7:0] sum(); return vif.a.get() + vif.b.get(); endfunction\nendclass\n\
         module top;\n  outer_if o1 (); outer_if o2 ();\n  D d;\n  initial begin\n    d = new;\n    \
         d.vif = o1; d.run();\n    d.vif = o2; d.run(); d.run();\n    \
         $display(\"%0d %0d %0d %0d %0d\", o1.a.cnt, o1.b.cnt, o2.a.cnt, o2.b.cnt, d.sum());\n    \
         $error(\"first\");\n    $display(\"not reached\");\n  end\nendmodule\n",
    );
    assert!(!build.contains("%Error"), "{build}");
    assert_eq!(
        out,
        "1 5 2 10 12\n[0] %Error: t.sv:18: Assertion failed in top: first\n\
         %Error: t.sv:18: Verilog $stop\nAborting...\n"
    );
    assert_eq!(code, Some(1));
}
