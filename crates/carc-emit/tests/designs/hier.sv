// A small hierarchy: parameterised submodules instantiated several times (all inlined),
// ports of several widths, and a generate loop.
module adder #(parameter W = 8) (input logic [W-1:0] a, input logic [W-1:0] b,
                                  output logic [W:0] sum);
  assign sum = a + b;
endmodule

module acc #(parameter W = 16) (input logic clk, input logic rst, input logic [W-1:0] d,
                                output logic [W-1:0] q);
  logic [W:0] s;
  adder #(.W(W)) u_add (.a(q), .b(d), .sum(s));
  always @(posedge clk) if (rst) q <= '0; else q <= s[W-1:0];
endmodule

module hier;
  logic clk = 0, rst = 1;
  logic [7:0] d8;
  logic [15:0] q16;
  logic [7:0] q8;
  logic [39:0] q40;
  acc #(.W(16)) u16 (.clk(clk), .rst(rst), .d(16'd3 * {8'd0, d8}), .q(q16));
  acc #(.W(8)) u8 (.clk(clk), .rst(rst), .d(d8), .q(q8));
  acc #(.W(40)) u40 (.clk(clk), .rst(rst), .d({32'd0, d8}), .q(q40));
  genvar g;
  logic [3:0] gv [0:3];
  generate for (g = 0; g < 4; g = g + 1) begin : gen
    logic [3:0] t;
    always @(posedge clk) t <= d8[3:0] + g[3:0];
    assign gv[g] = t;
  end endgenerate

  always #5 clk = ~clk;
  initial begin
    d8 = 8'd7;
    #12 rst = 0;
    repeat (10) begin
      @(posedge clk);
      #1 $display("t=%0t q16=%0d q8=%0d q40=%0d gv=%h%h%h%h", $time, q16, q8, q40,
                  gv[0], gv[1], gv[2], gv[3]);
      d8 = d8 + 8'd29;
    end
    $finish;
  end
endmodule
