// lane v9-split4: a clocked block with a `#delay` in one branch (a split unit, the watchdog of the XuanTie testbenches) over
// 32-bit four-state state that X arrives in. The delayed branch is reached late (the state stops moving) and finishes.
module t;
  reg clk = 0, rst_b = 0;
  reg [31:0] cyc = 1;
  reg [31:0] ret;
  reg retire;
  reg [31:0] noise;
  always #5 clk = ~clk;
  always @(posedge clk or negedge rst_b)
    if (!rst_b) cyc <= 32'b1; else cyc <= cyc + 1'b1;
  always @(posedge clk) begin
    retire <= (cyc == 20 || cyc == 21) ? 1'bx : (cyc < 40 && (cyc[1] | (cyc > 25)));
    noise <= (cyc == 24) ? 32'h00ff_xx00 : 32'h1;
  end
  always @(posedge clk or negedge rst_b) begin
    if (!rst_b) ret <= 32'b0;
    else if ((cyc % 7) == 0) begin
      if (ret == 0) begin
        $display("watchdog cyc=%0d", cyc);
        #10;
        $display("TEST FAILED ret=%b", ret);
        $finish;
      end
      ret <= 32'b0;
    end else if (retire) ret <= ret + noise;
  end
  always @(posedge clk) if (cyc % 5 == 0) $display("cyc=%0d ret=%b retire=%b", cyc, ret, retire);
  initial begin
    #12 rst_b = 1;
    #2000 $display("end cyc=%0d ret=%b", cyc, ret);
    $finish;
  end
endmodule
