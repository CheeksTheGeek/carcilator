module t(input logic [7:0] a, b, input logic [31:0] w, input logic [63:0] q, output logic [15:0] y1, output logic [31:0] y2,
         output logic [7:0] y3, output logic [0:0] y4, output logic [63:0] y5, output logic [3:0] y6, output logic [95:0] y7);
  assign y1 = {a, b};
  assign y2 = {{8'h00, a}, {16{1'b0}}};
  assign y3 = {a[3:0], a[7:4]} >> 2;
  assign y4 = {1'b0, a[0]}[0];
  assign y5 = {2{w}} >> 3;
  assign y6 = w[7:4] & {4{1'b1}};
  assign y7 = {w, q} >> 32;
  wire [15:0] cc = {a, 8'd0};
  wire [7:0] ee = cc[15:8];
  wire [7:0] ff = {3'b101, 5'b11010};
  wire [3:0] gg = {2{2'b10}};
  wire [7:0] hh = 8'hf0 >> 4;
  wire [7:0] ii = {w[3:0], w[7:4]};
endmodule
