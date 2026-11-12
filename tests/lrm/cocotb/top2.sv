module sub #(parameter int N = 3, parameter string S = "hi") (input logic [N-1:0] a, output logic [N-1:0] y);
  assign y = ~a;
endmodule
module top (input logic clk, input logic rst_n, input logic [7:0] d, output logic [7:0] q,
            input logic signed [15:0] sd, output logic [3:0] oh, inout wire iw);
  typedef enum logic [1:0] {A=0, B=1, C=2} st_t;
  st_t st;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } ps_t;
  ps_t ps;
  logic [7:0] mem [0:3];
  logic [3:0][7:0] pa;
  real r;
  int i32; bit [63:0] b64; logic [127:0] w128; byte sb;
  string str;
  wire [2:0] sy;
  logic [2:0] sa = 3'b101;
  sub #(.N(3)) u_sub (.a(sa), .y(sy));
  for (genvar g = 0; g < 2; g++) begin : gen
    logic [1:0] gv;
    assign gv = g[1:0] + 2'd1;
  end
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) begin q <= 0; st <= A; end
    else begin q <= d; st <= st_t'((st == C) ? 0 : st + 1); end
  always_comb oh = 4'b0001 << d[1:0];
  initial begin r = 1.5; i32 = -5; b64 = 64'hdead_beef_cafe_f00d; w128 = {4{32'h1234_5678}}; sb = -3; str = "hello";
    ps = 8'hA5; pa = 32'h04030201; mem[0]=1; mem[1]=2; mem[2]=3; mem[3]=4; end
endmodule
