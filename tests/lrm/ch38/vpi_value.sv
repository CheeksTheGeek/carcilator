module t;
  reg [7:0] v8 = 8'hA5; reg [3:0] xv = 4'bx1z0; logic [11:0] allx = 12'hxxx;
  logic [7:0] hx1 = 8'b1x01_zzzz; logic [7:0] hx2 = 8'b0z10_xxxx; logic [8:0] oc = 9'b1xx_zzz_010;
  logic [69:0] w70 = 70'h3_AAAA_BBBB_CCCC_DDDD;
  logic s1 = 1'bz; logic s2 = 1'bx; logic s3 = 1'b1;
  real rl = -2.5; int i32 = -5; string str = "hello"; logic [15:0] txt = "AB"; time tm = 64'h1_0000_0002;
  reg [7:0] d1; reg [7:0] d2; reg [7:0] d3; reg [7:0] d4; reg [7:0] d5; reg [69:0] d6; logic d7; real dr; int di; string ds; reg [7:0] d8; reg [7:0] d9;
  initial begin
    d1 = 0; d2 = 0; d3 = 0; d4 = 0; d5 = 0; d6 = 0; d7 = 0; dr = 0.0; di = 0; ds = ""; d8 = 0; d9 = 0;
    #10 $finish;
  end
endmodule
