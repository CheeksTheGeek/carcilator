// Copies of more than 64 bits and of packed structs: `b = a` chains of 130 and 200 bits and a packed
// struct copy, read through slices, a struct member and a whole-value compare; the readers must see
// what the source holds at every cycle (the copies are forwarded and leave the schedule).
module t;
  typedef struct packed {
    logic [70:0] x;
    logic [20:0] y;
    logic [3:0]  z;
  } s_t;
  reg clk = 0;
  reg [199:0] lfsr = 200'hace1_5a5a_1234_9876_0fed_cba9_8765_4321_dead_beef_0102;
  integer cyc = 0;
  wire [129:0] a1 = lfsr[129:0] ^ {lfsr[199:70]};
  wire [129:0] b1 = a1;
  wire [129:0] c1 = b1;
  wire [199:0] a2 = {lfsr[99:0], lfsr[199:100]};
  wire [199:0] b2 = a2;
  s_t p, q;
  assign p = s_t'(lfsr[95:0] + 96'd7);
  assign q = p;
  wire [63:0] r1 = c1[100:37] + b1[63:0];
  wire [70:0] r2 = q.x ^ {50'd0, q.y};
  wire        r3 = (b2 == a2) & (c1 != 130'd0);
  wire [127:0] r4 = b2[190:63] + c1[127:0];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    lfsr <= {lfsr[198:0], lfsr[199] ^ lfsr[163] ^ lfsr[3] ^ lfsr[0]};
    cyc <= cyc + 1;
    if (cyc % 7 == 0) $display("cyc=%0d r1=%h r2=%h r3=%b r4=%h z=%h", cyc, r1, r2, r3, r4, q.z);
    if (cyc == 300) $finish;
  end
endmodule
