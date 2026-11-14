// Vector sampling of the edge triggers of a dense round (lane v9-trig): 48 gated clocks, each its own one-bit variable
// with a posedge or a negedge sensitive process, driven by a clock that also walks through X and Z (the round with an
// unknown source takes the general text) while the enables toggle.
module gate #(parameter NEG = 0) (input clk, input en, output g, output reg [7:0] q);
  assign g = clk & en;
  initial q = 0;
  generate
    if (NEG) begin : n
      always @(negedge g) q <= q + 8'd3;
    end else begin : p
      always @(posedge g) q <= q + 8'd1;
    end
  endgenerate
endmodule

module tb;
  reg clk = 0;
  reg [47:0] en = 48'h5a5a_a5a5_33cc;
  wire [47:0] g;
  wire [47:0][7:0] q;
  genvar i;
  generate
    for (i = 0; i < 48; i = i + 1) begin : u
      gate #(.NEG(i % 3 == 0)) d (.clk(clk), .en(en[i]), .g(g[i]), .q(q[i]));
    end
  endgenerate
  integer k;
  reg [31:0] h;
  task tick;
    begin #1 clk = 1'b1; #1 clk = 1'b0; end
  endtask
  initial begin
    repeat (6) tick;
    en = ~en;
    repeat (5) tick;
    // an unknown clock: the table 9-2 edges
    #1 clk = 1'bx;
    #1 clk = 1'b1;
    #1 clk = 1'bz;
    #1 clk = 1'b0;
    en[7:0] = 8'hx;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    en = 48'h0f0f_f0f0_1234;
    repeat (7) tick;
    #1;
    h = 0;
    for (k = 0; k < 48; k = k + 1) h = h * 31 + q[k];
    $display("h=%0d q0=%0d q1=%0d q47=%0d", h, q[0], q[1], q[47]);
    $finish;
  end
endmodule
