`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// LRM 24.3.1 / 24.5: program code runs in the Reactive region set; Re-NBA for its nonblocking assignments.
program p(output pw2, input pw1);
  assign pw2 = pw1;                       // a program continuous assignment: Reactive region
endprogram
program q(input clk, input int dnb, output int lastv);
  int seen_new;
  initial begin
    @(posedge clk);
    // the design's always block for this edge (Active + NBA) has finished: nb is already updated
    `CHK("24.3.1.program-after-design-nba", dnb == 1)
    forever @(posedge clk) lastv = dnb;
  end
endprogram
module t;
  logic r;
  wire dw1, dw2;
  int order_active = 0, order_prog = 0, ctr = 0;
  initial begin r = 0; #10 r = 1; end
  assign dw1 = r;
  p p_i(dw2, dw1);
  string log = "";
  always @(dw2) log = {log, dw2 === 1'b1 ? "1" : (dw2 === 1'b0 ? "0" : "x")};
  // the design sees dw2 follow r only after the program's continuous assign ran (extra scheduling iteration)
  initial begin #20 `CHK("24.3.2.program-assign-delivers", log == "x01" || log == "01") end
  // ordering of same-time events: design always before program statement
  bit clk = 0; always #5 clk = ~clk;
  int dnb = 0; always @(posedge clk) dnb <= dnb + 1;
  int lv;
  q q_i(clk, dnb, lv);
  // 24.5: a module task called from a program: statements run in the Reactive region, its NBA in Re-NBA
  int a = 0, b = 0, c0 = 0;
  task automatic T();
    a = 1;
    #5;
    b <= 1;
    c0 = b;                               // b is updated by the NBA after this statement
  endtask
  program caller;
    initial begin #3 T(); #1 `CHK("24.5.task-nba-delays-update", c0 == 0 && b == 1) end
  endprogram
  initial #50 $finish;
endmodule
