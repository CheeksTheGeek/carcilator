// `force` and `release` of parts of four-state variables in clocked testbench blocks (`always @(negedge clk)` in a
// generate loop: the 384 force blocks of Caliptra's testbench) run as static units on the force mask of a native
// two-plane field, with X and Z in the forced value, a narrow variable and one above 64 bits; before, every such
// block was an event-driven thread woken at each negedge.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] drv;
  logic [3:0] cmd;
  logic [7:0] a, ra;
  logic [99:0] w, rw;
  logic [15:0] acc;
  always_comb a = drv + 8'd1;
  always_comb w = {{12{drv}}, drv[3:0]};
  always_comb ra = a ^ 8'h55;
  always_comb rw = w ^ {w[49:0], w[99:50]};
  always @(posedge clk) begin
    cmd <= cmd + 4'd1;
    drv <= drv + 8'd3;
    acc <= acc + ra + rw[7:0];
  end
  genvar i;
  for (i = 0; i < 3; i++) begin : g
    always @(negedge clk) begin
      if (cmd == 4 + i) force a[i*2 +: 2] = drv[1:0] ^ 2'b01;
      if (cmd == 9 + i) release a[i*2 +: 2];
      if (cmd == 5) force w[10*i +: 10] = {drv[7:0], 2'bxz};
      if (cmd == 12) release w[10*i +: 10];
    end
  end
  initial begin
    drv = 8'd0;
    cmd = 4'd0;
    acc = 16'd0;
    repeat (34) @(posedge clk) $display("t=%0t cmd=%h drv=%h a=%b ra=%b w=%h rw=%h acc=%h", $time, cmd, drv, a, ra, w, rw, acc);
    $finish;
  end
endmodule
