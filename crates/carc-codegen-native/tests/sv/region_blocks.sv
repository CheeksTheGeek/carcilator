// Contiguous output blocks (`region.rs`): comb outputs of mixed widths (1, 3, 9, 17, 33, 65 and 100
// bits) that clocked units read are compared by vector, and every reader must still see every
// change (a missed mark freezes a register).
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [63:0] x = 64'h0123456789abcdef;
  reg [31:0] h = 0;
  integer cyc = 0;
  wire        o1 = x[3] ^ x[17];
  wire [2:0]  o3 = x[7:5] + x[20:18];
  wire [8:0]  o9 = {x[11:4], o1} ^ 9'h0a5;
  wire [16:0] o17 = {x[30:14]} + {o3, 14'd1};
  wire [32:0] o33 = {x[40:8]} ^ {16'h0, o17};
  wire [64:0] o65 = {x, o1} + {32'd0, o33};
  wire [99:0] o100 = {o65, x[34:0]} ^ {55'd0, o9, 36'd7};
  wire [3:0] p0 = x[0+:4] ^ x[60+:4];
  wire [3:0] p1 = x[1+:4] ^ x[59+:4];
  wire [3:0] p2 = x[2+:4] ^ x[58+:4];
  wire [3:0] p3 = x[3+:4] ^ x[57+:4];
  wire [3:0] p4 = x[4+:4] ^ x[56+:4];
  wire [3:0] p5 = x[5+:4] ^ x[55+:4];
  wire [3:0] p6 = x[6+:4] ^ x[54+:4];
  wire [3:0] p7 = x[7+:4] ^ x[53+:4];
  wire [3:0] p8 = x[8+:4] ^ x[52+:4];
  wire [3:0] p9 = x[9+:4] ^ x[51+:4];
  wire [3:0] p10 = x[10+:4] ^ x[50+:4];
  wire [3:0] p11 = x[11+:4] ^ x[49+:4];
  wire [3:0] p12 = x[12+:4] ^ x[48+:4];
  wire [3:0] p13 = x[13+:4] ^ x[47+:4];
  wire [3:0] p14 = x[14+:4] ^ x[46+:4];
  wire [3:0] p15 = x[15+:4] ^ x[45+:4];
  wire [3:0] p16 = x[16+:4] ^ x[44+:4];
  wire [3:0] p17 = x[17+:4] ^ x[43+:4];
  wire [3:0] p18 = x[18+:4] ^ x[42+:4];
  wire [3:0] p19 = x[19+:4] ^ x[41+:4];
  wire [3:0] p20 = x[20+:4] ^ x[40+:4];
  wire [3:0] p21 = x[21+:4] ^ x[39+:4];
  wire [3:0] p22 = x[22+:4] ^ x[38+:4];
  wire [3:0] p23 = x[23+:4] ^ x[37+:4];
  wire [3:0] p24 = x[24+:4] ^ x[36+:4];
  wire [3:0] p25 = x[25+:4] ^ x[35+:4];
  wire [3:0] p26 = x[26+:4] ^ x[34+:4];
  wire [3:0] p27 = x[27+:4] ^ x[33+:4];
  wire [3:0] p28 = x[28+:4] ^ x[32+:4];
  wire [3:0] p29 = x[29+:4] ^ x[31+:4];
  wire [3:0] p30 = x[30+:4] ^ x[30+:4];
  wire [3:0] p31 = x[31+:4] ^ x[29+:4];
  wire [3:0] p32 = x[32+:4] ^ x[28+:4];
  wire [3:0] p33 = x[33+:4] ^ x[27+:4];
  wire [3:0] p34 = x[34+:4] ^ x[26+:4];
  wire [3:0] p35 = x[35+:4] ^ x[25+:4];
  wire [3:0] p36 = x[36+:4] ^ x[24+:4];
  wire [3:0] p37 = x[37+:4] ^ x[23+:4];
  wire [3:0] p38 = x[38+:4] ^ x[22+:4];
  wire [3:0] p39 = x[39+:4] ^ x[21+:4];
  wire [3:0] pp = p0 ^ p1 ^ p2 ^ p3 ^ p4 ^ p5 ^ p6 ^ p7 ^ p8 ^ p9 ^ p10 ^ p11 ^ p12 ^ p13 ^ p14 ^ p15 ^ p16 ^ p17 ^ p18 ^ p19 ^ p20 ^ p21 ^ p22 ^ p23 ^ p24 ^ p25 ^ p26 ^ p27 ^ p28 ^ p29 ^ p30 ^ p31 ^ p32 ^ p33 ^ p34 ^ p35 ^ p36 ^ p37 ^ p38 ^ p39;
  wire        d1 = o1 ^ pp[0];
  wire [2:0]  d3 = o3 + pp[2:0];
  wire [8:0]  d9 = o9 ^ {5'd0, pp};
  wire [16:0] d17 = o17 + {13'd0, pp};
  wire [32:0] d33 = o33 ^ {29'd0, pp};
  wire [64:0] d65 = o65 + {61'd0, pp};
  wire [99:0] d100 = o100 ^ {96'd0, pp};
  reg [7:0] s1, s3, s9, s17, s33, s65, s100;
  always @(posedge clk) begin
    x <= {x[62:0], x[63] ^ x[60]} + {63'd0, o1};
    s1 <= s1 + {7'd0, d1};
    s3 <= s3 + {5'd0, d3};
    s9 <= s9 ^ d9[7:0] ^ {7'd0, d9[8]};
    s17 <= s17 + d17[7:0] + d17[16:9];
    s33 <= s33 ^ d33[7:0] ^ d33[32:25];
    s65 <= s65 + d65[7:0] + d65[64:57];
    s100 <= s100 ^ d100[7:0] ^ d100[99:92];
    h <= h * 33 + {24'd0, s1 ^ s3 ^ s9 ^ s17 ^ s33 ^ s65 ^ s100};
    cyc <= cyc + 1;
    if (cyc == 300) begin
      $display("h=%h s=%h %h %h %h %h %h %h", h, s1, s3, s9, s17, s33, s65, s100);
      $finish;
    end
  end
  initial begin s1 = 0; s3 = 0; s9 = 0; s17 = 0; s33 = 0; s65 = 0; s100 = 0; end
endmodule
