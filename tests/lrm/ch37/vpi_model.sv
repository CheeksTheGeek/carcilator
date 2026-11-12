module sub #(parameter int N = 3) (input logic [N-1:0] a, output wire [N-1:0] y);
  assign y = ~a;
endmodule
module t;
  reg [7:0] r8 = 8'h5a; logic [3:0] l4 = 4'h9; bit [1:0] b2 = 2'd2; int i32 = -5; integer ig = 12;
  byte by = -3; shortint si = 300; longint li = 64'sh1_0000_0001; time tm = 77; real rl = 2.5; string str = "hello";
  typedef enum logic [1:0] {A, B, C} e_t;
  e_t en = C;
  wire [3:0] w4 = 4'h6;
  typedef struct { logic [3:0] a; int b; } us_t;
  us_t us = '{4'h9, 32'd77};
  logic [7:0] mem [0:3];
  logic [4:0] a5 = 5'b10101;
  wire [4:0] y5;
  parameter int P = 7;
  localparam string LS = "hi";
  sub #(.N(5)) u1 (.a(a5), .y(y5));
  for (genvar g = 0; g < 3; g++) begin : gen
    logic [1:0] gv = g[1:0] + 2'd1;
  end
  if (1) begin : cond
    logic cq = 1'b1;
  end
  initial begin
    mem[0] = 8'h10; mem[1] = 8'h11; mem[2] = 8'h12; mem[3] = 8'h13;
    #10 $finish;
  end
endmodule
