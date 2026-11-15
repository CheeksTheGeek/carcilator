// Flops with an intra-assignment delay whose value holds X/Z (HummingbirdV2-E203 default: the
// flops of the X-live cone are two-plane variables). The value is sampled at the edge, both planes
// land `D` later in the NBA region: X before the reset, partly unknown literals, a delay equal to
// the period (the landing coincides with the next edge, which must read the old value), a delay
// longer than a period (two updates pending), a load enable, an async reset and a 1-bit flop.
module tb;
  reg clk = 0;
  reg rst_n = 0;
  reg en = 0;
  reg [7:0] r, s;
  reg [7:0] q1, q2, q3, q4, q5, acc;
  reg f, g;
  wire [7:0] sum = r + s;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (!rst_n) begin
      r <= 8'd3;
    end else begin
      r <= r + 8'd1;
      s <= s ^ r;
    end
    en <= ~en;
  end
  // plain delayed flop of an X-able sum
  always @(posedge clk) q1 <= #1 sum;
  // async reset + load enable, delayed
  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) q2 <= #1 8'd0;
    else if (en) q2 <= #1 q1 ^ r;
  end
  // delay = period: the landing is at the next posedge
  always @(posedge clk) q3 <= #10 r;
  // delay longer than a period
  always @(posedge clk) q4 <= #12 q2;
  // a literal with unknown bits
  always @(posedge clk) q5 <= #2 {r[3:0], 4'bzx01};
  // one-bit flops
  always @(posedge clk) f <= #1 ~f;
  always @(posedge clk or negedge rst_n) if (!rst_n) g <= #1 1'b0; else g <= #1 f ^ en;
  // an undelayed reader of the delayed values
  always @(posedge clk) acc <= acc + q1 + q3;
  initial begin
    #2 $display("t=%0t r=%b s=%b q1=%b q2=%b q3=%b q4=%b q5=%b f=%b g=%b acc=%b", $time, r, s, q1, q2, q3, q4, q5, f, g, acc);
    #10 rst_n = 1;
    s = 8'd9;
    repeat (14) begin
      #5 $display("t=%0t r=%b s=%b q1=%b q2=%b q3=%b q4=%b q5=%b f=%b g=%b acc=%b", $time, r, s, q1, q2, q3, q4, q5, f, g, acc);
    end
    #3 rst_n = 0;
    #12 $display("t=%0t r=%b q2=%b g=%b", $time, r, q2, g);
    $finish;
  end
endmodule
