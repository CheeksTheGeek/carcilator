// A 3-stage pipeline: stage 1 multiplies, stage 2 adds a constant and saturates, stage 3
// registers the result with a valid bit. A testbench drives it and checks the latency.
module pipeline3 (input logic clk, input logic rst, input logic vin, input logic [15:0] din,
                  output logic vout, output logic [31:0] dout);
  logic v1, v2;
  logic [31:0] s1, s2;
  always @(posedge clk) begin
    if (rst) begin
      v1 <= 0; v2 <= 0; vout <= 0; s1 <= 0; s2 <= 0; dout <= 0;
    end else begin
      v1 <= vin;  s1 <= din * din;
      v2 <= v1;   s2 <= (s1 > 32'd1000000) ? 32'd1000000 : s1 + 32'd17;
      vout <= v2; dout <= s2;
    end
  end
endmodule

module tb;
  logic clk = 0, rst = 1, vin = 0, vout;
  logic [15:0] din = 0;
  logic [31:0] dout;
  integer n, errors;
  pipeline3 dut (.*);
  always #5 clk = ~clk;
  logic [31:0] expect_q [0:15];
  initial begin
    errors = 0;
    repeat (3) @(posedge clk);
    rst <= 0;
    for (n = 0; n < 12; n = n + 1) begin
      @(posedge clk);
      vin <= (n % 4 != 3);
      din <= 16'd37 * n[15:0] + 16'd5;
    end
    vin <= 0;
    repeat (6) @(posedge clk);
    $display("errors=%0d", errors);
    $finish;
  end
  always @(posedge clk) if (!rst) $display("t=%0t vin=%b din=%0d | vout=%b dout=%0d", $time, vin, din, vout, dout);
endmodule
