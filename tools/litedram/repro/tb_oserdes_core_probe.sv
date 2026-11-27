// F3 size probe: N copies of OUR compact OSERDES core only (no Xilinx wrapper), for the 23 KB/instance figure.
//   size_probe.sh tb_oserdes_core_probe os2_16 16 ../models/sip_serdes.v
`timescale 1ns/1ps
module tb #(parameter N = 1);
  reg clk = 0; always #5 clk = ~clk;
  reg clk4 = 0; always #1.25 clk4 = ~clk4;
  reg [7:0] d = 8'h5a; always @(posedge clk) d <= d + 1;
  wire [N-1:0] q;
  genvar i;
  generate for (i = 0; i < N; i = i + 1) begin : g
    litedram_osersim u (.DATA_WIDTH(4'd8), .T_BYPASS(1'b0), .INIT(1'b0), .CLK(clk4), .CLKDIV(clk), .D(d), .RST(1'b0), .T(1'b0), .OQ(q[i]), .T_OUT());
  end endgenerate
  initial begin #1000 $display("q=%b", q); $finish; end
endmodule
