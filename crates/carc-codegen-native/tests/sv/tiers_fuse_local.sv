// lane v10-div: a variable that lives in one cluster only (a fused local: the guarded fast branch keeps it in a register and never
// stores its planes) must not keep the unknown bit that the slow sequence set while its inputs were X. The shape is the PIC of
// VeeR-EH2 (`eh2_pic_ctrl`): a compare-and-select tree over slices of wide packed arrays, registers behind it with an enable
// `en = |(din ^ dout)` (`rvdffie` -> `rvdffs` -> `rvdff`). The sources are registers that a reset clears on the first clock, so the
// whole tree is X at the start and known afterwards; `din` and `en` of the registers that sit wholly inside one cluster are read by
// nothing else. Their bitmap bits must be clear again once the inputs are known, or tier S is never entered
// (`CARC_CLUSTER=32` puts the tree and the registers in one cluster).
module tiers_fuse_local;
  localparam N = 16;
  localparam NL = 4;
  reg clk = 0;
  always #5 clk = ~clk;
  reg rst_l;
  initial begin
    rst_l = 0;
    #47 rst_l = 1;
  end
  // sources: gate registers and priority registers, reset by `rst_l`, never written afterwards
  reg [N-1:0] ena, req;
  reg [N-1:0][3:0] prio;
  always @(posedge clk or negedge rst_l)
    if (!rst_l) begin
      ena <= '0;
      req <= '0;
      prio <= '0;
    end else begin
      ena <= ena;
      req <= req;
      prio <= prio;
    end
  logic [N-1:0][3:0] pw;
  logic [N-1:0][7:0] pid;
  genvar i;
  for (i = 0; i < N; i++) begin : SRC
    assign pw[i] = {4{ena[i] & req[i]}} & prio[i];
    assign pid[i] = i;
  end
  logic [NL/2:0][N+2:0][3:0] lw;
  logic [NL/2:0][N+2:0][7:0] lid;
  assign lw[0][N+2:0] = {4'b0, 4'b0, 4'b0, pw[N-1:0]};
  assign lid[0][N+2:0] = {8'b0, 8'b0, 8'b0, pid[N-1:0]};
  for (i = 0; i < NL / 2; i++) begin : TOP
    for (genvar m = 0; m <= N / (2 ** (i + 1)); m++) begin : CMP
      if (m == N / (2 ** (i + 1))) begin
        assign lw[i+1][m+1] = '0;
        assign lid[i+1][m+1] = '0;
      end
      tfl_cmp c (.a_id(lid[i][2*m]), .a_p(lw[i][2*m]), .b_id(lid[i][2*m+1]), .b_p(lw[i][2*m+1]), .o_id(lid[i+1][m]), .o_p(lw[i+1][m]));
    end
  end
  logic [N/(2**(NL/2)):0][3:0] ffw;
  logic [N/(2**(NL/2)):0][7:0] ffid;
  for (i = 0; i <= N / (2 ** (NL / 2)); i++) begin : FLOPS
    tfl_dffie #(12) r (.clk(clk), .rst_l(rst_l), .din({lw[NL/2][i], lid[NL/2][i]}), .dout({ffw[i], ffid[i]}));
  end
  wire [3:0] xx = 4'bx;
  integer n = 0;
  initial begin
    repeat (80) begin
      @(negedge clk);
      n = n + 1;
      if (n % 20 == 1) $display("%0d w=%h id=%h x=%b", n, ffw, ffid, xx);
    end
    $finish;
  end
endmodule

module tfl_cmp (
  input [7:0] a_id, input [3:0] a_p, input [7:0] b_id, input [3:0] b_p,
  output [7:0] o_id, output [3:0] o_p);
  wire lt = a_p < b_p;
  assign o_id = lt ? b_id : a_id;
  assign o_p = lt ? b_p : a_p;
endmodule

module tfl_dff #(W = 12) (input [W-1:0] din, input clk, input rst_l, output reg [W-1:0] dout);
  always @(posedge clk or negedge rst_l) if (!rst_l) dout <= '0; else dout <= din;
endmodule

module tfl_dffs #(W = 12) (input [W-1:0] din, input en, input clk, input rst_l, output [W-1:0] dout);
  tfl_dff #(W) dffs (.din(en ? din : dout), .clk(clk), .rst_l(rst_l), .dout(dout));
endmodule

module tfl_dffie #(W = 12) (input [W-1:0] din, input clk, input rst_l, output [W-1:0] dout);
  wire en = |(din ^ dout);
  tfl_dffs #(W) dff (.din(din), .en(en), .clk(clk), .rst_l(rst_l), .dout(dout));
endmodule
