// v9-t0e: the same edge for event-kernel threads (two waits in one body keep the process out of the static partition), through a
// module port and a gate cell, plus a block that real events woke first (one trigger, one run).
module src0(output y); assign y = 1'b0; endmodule
module tb;
  logic clk = 1'b0;
  logic never = 1'b0;
  wire s0, r_cell; src0 u0(.y(s0));
  and ga(r_cell, s0, 1'b1);
  wire p1 = 1'b1;
  integer runs_n, runs_p;
  logic qn, qp;
  initial begin runs_n = 0; runs_p = 0; end
  always @(posedge never or negedge r_cell) begin runs_n = runs_n + 1; qn = 1'b1; @(posedge clk); end
  always @(posedge p1) begin runs_p = runs_p + 1; qp = 1'b1; @(posedge clk); end
  initial begin
    #1 $display("t=1 qn=%b qp=%b runs_n=%0d runs_p=%0d", qn, qp, runs_n, runs_p);
    #5 clk = 1;
    #1 $display("t=7 qn=%b qp=%b runs_n=%0d runs_p=%0d", qn, qp, runs_n, runs_p);
    $finish;
  end
endmodule
