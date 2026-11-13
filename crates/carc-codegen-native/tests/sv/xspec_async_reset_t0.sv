// X -> 0 on an asynchronous reset at time 0, four ways
module tb;
  logic clk = 0;
  always #5 clk = ~clk;
  // (a) net driven by a continuous assignment of a known 0
  logic zero_v = 0;
  wire rst_a = zero_v;
  // (b) variable written by an initial block at time 0
  logic rst_b;
  initial rst_b = 1'b0;
  // (c) variable 1 at time 0, 0 later
  logic rst_c = 1;
  initial begin #12 rst_c = 0; #20 rst_c = 1; end
  // (d) reset released by a later event, never 1 -> 0
  logic rst_d;
  initial #12 rst_d = 1;
  logic [3:0] qa, qb, qc, qd;
  always_ff @(posedge clk or negedge rst_a) if (!rst_a) qa <= 4'd7; else qa <= qa + 1;
  always_ff @(posedge clk or negedge rst_b) if (!rst_b) qb <= 4'd7; else qb <= qb + 1;
  always_ff @(posedge clk or negedge rst_c) if (!rst_c) qc <= 4'd7; else qc <= qc + 1;
  always_ff @(posedge clk or negedge rst_d) if (!rst_d) qd <= 4'd7; else qd <= qd + 1;
  initial begin
    #1 $display("t=%0t a=%b b=%b c=%b d=%b", $time, qa, qb, qc, qd);
    #14 $display("t=%0t a=%b b=%b c=%b d=%b", $time, qa, qb, qc, qd);
    #60 $display("t=%0t a=%b b=%b c=%b d=%b", $time, qa, qb, qc, qd);
    $finish;
  end
endmodule
