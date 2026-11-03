// Clocks routed through bits (the gate cells and replications of the XuanTie clock networks): a
// gate cell drives an element of an unpacked array of vectors, a replication fans a clock out to
// a vector, a flop takes one bit, a wire takes a bit of that. Every one of those bits is the root
// clock at the sampling points, so the flops are one clocked group; the really gated clock
// (`clk & en`) is not a copy and stays its own trigger. The output must equal the interpreter's.
module t;
  reg clk = 0;
  reg rst_b = 0;
  reg [3:0] en = 4'b0101;
  reg [7:0] d = 8'h01;
  wire [3:0] gc [1:0];
  wire [3:0] rep = {4{clk}};
  wire gated = clk & en[0];
  wire [3:0] rep2;
  reg [7:0] q [11:0];
  reg [7:0] g = 0;
  reg [31:0] sum = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  genvar i, j;
  generate for (i = 0; i < 2; i = i + 1) begin : gi
    for (j = 0; j < 4; j = j + 1) begin : gj
      assign gc[i][j] = clk;
      wire c = gc[i][j];
      always @(posedge c or negedge rst_b)
        if (!rst_b) q[i*4+j] <= 8'h00;
        else q[i*4+j] <= q[i*4+j] + d + i[7:0] + j[7:0];
    end
  end endgenerate
  generate for (j = 0; j < 4; j = j + 1) begin : gr
    assign rep2[j] = rep[j];
    always @(posedge rep2[j] or negedge rst_b)
      if (!rst_b) q[8+j] <= 8'h00;
      else q[8+j] <= q[8+j] + (d ^ j[7:0]);
  end endgenerate
  always @(posedge gated) g <= g + d;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    d <= d + 8'd3;
    en <= {en[2:0], en[3]};
    if (cyc == 4) rst_b <= 1;
    sum <= sum * 31 + {q[0], q[3], q[5], q[7]} + {q[8], q[11], g, d};
    if (cyc == 40) begin
      $display("sum=%h g=%h q=%h %h %h", sum, g, q[2], q[6], q[9]);
      $finish;
    end
  end
endmodule
