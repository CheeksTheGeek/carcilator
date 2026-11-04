// A bus-model slave with `output reg` ports: `initial rdy = 1` at time zero and `rdy <= ..` on the
// clock drive the one net the testbench sees. The net takes both procedural writers (they share one
// driver, last write wins), so the clocked body stays in the static evaluation.
module slave (input logic clk, input logic req, output reg rdy, output reg [3:0] cnt);
  initial begin
    rdy = 1;
    cnt = 4'd9;
  end
  always @(posedge clk) begin
    rdy <= ~req;
    cnt <= cnt + 4'd1;
  end
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic req = 0;
  wire rdy;
  wire [3:0] cnt;
  int cyc = 0;
  slave s (.clk(clk), .req(req), .rdy(rdy), .cnt(cnt));
  always @(posedge clk) begin
    cyc <= cyc + 1;
    req <= (cyc % 3) == 1;
  end
  always @(negedge clk) begin
    $display("%0t: cyc=%0d req=%b rdy=%b cnt=%0d", $time, cyc, req, rdy, cnt);
    if (cyc == 10) $finish;
  end
endmodule
