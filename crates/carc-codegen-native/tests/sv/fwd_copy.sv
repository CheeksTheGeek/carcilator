// Copy forwarding: static readers of `assign b = a;` read `a`; a copy a dynamic process reads stays.
module fwd_copy;
  logic clk = 0;
  logic [7:0] cnt = 0, q = 0, r = 0;
  wire [7:0] cnt_c1, cnt_c2, x1, x2, y, r_c;
  wire cko, clk2;
  assign cnt_c1 = cnt;
  assign cnt_c2 = cnt_c1;
  assign x1 = cnt_c2;
  assign x2 = x1;
  assign y = x2 ^ 8'h5a;
  assign r_c = r;              // its reader also writes r: never forwarded
  assign cko = clk;
  assign clk2 = cko;
  always #5 clk = ~clk;
  always @(posedge clk2) begin
    cnt <= cnt + 1;
    q <= cnt_c2 + y;
    r <= r_c + 3;
    $display("cnt=%0d q=%0d y=%0d r=%0d", cnt, q, y, r);
    if (cnt == 20) $finish;
  end
  // a process that waits reads a forwarded copy: it sees the settled value
  initial begin
    #33 $display("dyn cnt_c1=%0d", cnt_c1);
    #20 $display("dyn cnt_c1=%0d", cnt_c1);
  end
endmodule
