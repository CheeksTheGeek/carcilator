// Unpacked arrays in loops: a 2-D wire array chained against the data flow, a wide-element
// array chained against the flow, two always_comb blocks that read the array the other writes
// (a loop at unit level, acyclic at bit level) with a dynamic-index store and a dynamic-index
// reader outside the loop.
module t;
  reg clk = 0;
  reg [7:0] x = 8'd1;
  reg [1:0] sel = 0;
  reg [63:0] sum = 0;
  integer cyc = 0;
  // 2-D chain, written against the data flow
  wire [7:0] m [0:1][0:2];
  assign m[1][2] = m[1][1] + 8'd5;
  assign m[1][1] = m[1][0] ^ 8'h33;
  assign m[1][0] = m[0][2] + 8'd1;
  assign m[0][2] = m[0][1] + 8'd2;
  assign m[0][1] = m[0][0] + 8'd3;
  assign m[0][0] = x;
  // wide elements, each depends on the previous one through a constant index, against the flow
  wire [191:0] w [0:3];
  assign w[3] = {w[2][127:0], w[2][191:128]} ^ 192'h1234;
  assign w[2] = w[1] + 192'd77;
  assign w[1] = {w[0][63:0], w[0][191:64]};
  assign w[0] = {24{x}};
  
  logic [7:0] p [0:3];
  logic [7:0] q [0:3];
  always_comb begin
    p[0] = x + 8'd2;
    p[1] = q[0] + 8'd1;
    p[2] = p[1] ^ 8'h0f;
    p[3] = p[2] + p[0];
  end
  always_comb begin
    q[0] = p[0] ^ 8'h21;
    q[1] = p[3] + 8'd4;
    q[2] = q[0] + q[1];
    q[3] = 8'd0;
    q[sel] = q[sel] ^ p[sel];
  end
  wire [7:0] r = p[sel];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x <= x + 8'd7;
    sel <= sel + 2'd1;
    cyc <= cyc + 1;
    sum <= sum * 31 + {56'b0, m[1][2]} + {56'b0, p[3]} + {56'b0, q[2]} + {56'b0, r} + w[3][63:0];
    if (cyc == 60) begin
      $display("sum=%h m=%h p=%h q=%h w=%h", sum, m[1][2], p[3], q[2], w[3]);
      $finish;
    end
  end
endmodule
