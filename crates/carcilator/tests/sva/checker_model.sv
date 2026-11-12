// Checkers (IEEE 1800-2023 clause 17) against hand-computed expectations. Each module checks one
// rule and prints `FAIL <rule>` when it does not hold; the top prints PASS at the end.
function automatic void chk(string id, bit ok); if (!ok) $display("FAIL %s", id); endfunction

// 17.2, 17.3: default inputs, initial value of an output, output formal as a Reactive assignment.
module m_out;
  bit clk = 0; always #5 clk = ~clk;
  bit inp = 1; int ctr_out; bit res, scan = 0;  /* res: driven by the checker output, no initializer (LRM 6.5) */ logic [3:0] bus = 4'b0011;
  checker my_check4 (input logic in, en = 1'b1, event clock, output int ctr = 0);
    default clocking @clock; endclocking
    always_ff @clock if (en && in) ctr <= ctr + 1;
  endchecker
  checker mutex (logic [3:0] sig, event clock, output bit failure);
    assert property (@clock $onehot0(sig)) failure = 1'b0; else failure = 1'b1;
  endchecker
  my_check4 c(inp, , posedge clk, ctr_out);
  mutex check_bus(bus, posedge clk, res);
  always @(posedge clk) scan <= res;
  initial begin
    #1 chk("output-init", ctr_out == 0);
    #6 chk("res-reactive", res == 1);
    chk("scan-old", scan == 0);
    #10 chk("scan-next", scan == 1);
    #35 chk("default-input-used", ctr_out == 5);
  end
endmodule

// 17.3: a checker instantiated in procedural code checks only in the time steps that reach it;
// 17.4: $inferred_clock is the clock of the always procedure, $inferred_disable the default disable.
module m_proc;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk; always #7 clk2 = ~clk2;
  bit en = 0, a = 1, b = 0, rst = 0; int f1 = 0, f2 = 0;
  default clocking @(posedge clk2); endclocking
  default disable iff rst;
  checker c1 (event clk, logic a);
    default clocking @clk; endclocking
    p2: assert property (a == 0) else f1++;
  endchecker
  checker cic(logic sig, event clock = $inferred_clock, logic reset = $inferred_disable);
    a1: assert property (@clock disable iff (reset) sig) else f2++;
  endchecker
  always @(posedge clk) begin
    if (en) c1 inside_chk(posedge clk, a);
  end
  always @(posedge clk) begin
    cic u(b);
  end
  // `en` is set at 12: reached at 15, 25, 35, 45; the default disable (rst, 28..40) drops tick 35:
  // 3 failures. cic: ticks 5, 15, 25 fail, 35 is disabled, 45 fails.
  initial begin #12 en = 1; #16 rst = 1; #12 rst = 0; #13 chk("procedural", f1 == 3); chk("inferred", f2 == 4); end
endmodule

// 17.5: always_ff reads sampled values, always_comb current ones, final per instance.
module m_proc2;
  bit clk = 0; bit b = 0; bit z0, v0;
  checker cs(logic b, event clk, output bit z, output bit v);
    always_ff @clk z <= b;
    always_comb v = b;
    final $display("FIN %m");
  endchecker
  cs c(b, posedge clk, z0, v0);
  initial begin
    #5 clk = 1; b = 1;
    #1 chk("ff-sampled", z0 == 0);
    chk("comb-current", v0 == 1);
    #4 clk = 0; #5 clk = 1;
    #1 chk("ff-sampled-next", z0 == 1);
  end
endmodule

// 17.7: free variables.
module m_free;
  bit clk = 0; always #5 clk = ~clk; bit o; bit s0, s1; logic [3:0] k1, u1, u2;
  checker ct(event clk, output bit q, output bit saw0, saw1, output logic [3:0] kk, uu);
    rand bit a = 1'b0;
    always_ff @clk a <= !a;
    assign q = a;
    rand bit r;
    always_ff @clk begin if (r) saw1 <= 1; else saw0 <= 1; end
    rand const bit [3:0] k = 4'd5;
    rand const bit [3:0] u;
    always_ff @clk begin kk <= k; uu <= u; end
  endchecker
  ct c(posedge clk, o, s0, s1, k1, u1);
  initial begin
    #1 chk("free-initial", o == 0);
    #5 chk("free-toggle-1", o == 1);
    #6 u2 = u1;
    #10 chk("free-toggle-0", o == 0);
    #400 chk("free-random", s0 && s1);
    chk("const-init", k1 == 5);
    chk("const-uninit", u1 == u2);
  end
endmodule

// 17.2: the default disable and clocking of the declaration scope are inherited, a checker may
// redefine them; checkers in packages, generate blocks and $unit.
package pk;
  checker pc(logic x, event clk, output bit bad);
    assert property (@clk x) bad = 1'b0; else bad = 1'b1;
  endchecker
endpackage
module m_scope;
  bit clk = 0, clk2 = 0; always #5 clk = ~clk; always #10 clk2 = ~clk2;
  bit a = 0, rst = 0, pbad; int f = 0, g = 0;
  default clocking @(posedge clk); endclocking
  default disable iff rst;
  checker c1(logic x);
    assert property (x) else f++;
  endchecker
  checker c2(logic x);
    default clocking @(posedge clk2); endclocking
    assert property (x) else g++;
  endchecker
  c1 u1(a);
  c2 u2(a);
  pk::pc u3(a, posedge clk, pbad);
  initial begin
    #20 rst = 1; #20 rst = 0; #20 chk("inherit-defaults", f == 4);
    // clk2 rises at 10, 30, 50; c2 inherits the default disable, which drops 30
    chk("redefine-clocking", g == 2);
    chk("package-checker", pbad == 1);
  end
endmodule

// 17.2, 17.3: nested checkers pass outputs up, actuals may be expressions, instances may be arrays.
module m_nest;
  bit clk = 0; always #5 clk = ~clk; bit [3:0] x = 3; bit y, a = 0;  /* y: driven by the checker output, no initializer (LRM 6.5) */ int f = 0;
  checker inner(logic [3:0] v, event ck, output bit hit);
    assert property (@ck v == 4'd4) hit = 1; else hit = 0;
  endchecker
  checker outer(logic [3:0] w, event ck, output bit h2);
    bit hh;
    inner i1(w + 4'd1, ck, hh);
    always_comb h2 = hh;
  endchecker
  checker cf(logic x, event ck);
    assert property (@ck x) else f++;
  endchecker
  outer o(x, posedge clk, y);
  cf arr[2](a, posedge clk);
  initial begin
    #12 chk("nested-output-1", y == 1);
    x = 4; #10 chk("nested-output-0", y == 0);
    // ticks 5, 15 fail in both elements of the array
    chk("instance-array", f == 4);
  end
endmodule

module t;
  m_nest n();
  m_out o(); m_proc p(); m_proc2 q(); m_free f(); m_scope s();
  initial begin #600 $display("PASS"); $finish; end
endmodule
