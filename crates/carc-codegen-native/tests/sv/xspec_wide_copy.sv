// A wide four-state variable that is only copied or cut into constant parts (the four-state body
// moves limbs, it builds no BitVec): X and Z bits in several limbs must survive the copy and the
// selects, including selects that straddle limb boundaries.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg [199:0] src;
  reg [199:0] zsrc;
  wire [199:0] cp = src;
  wire [199:0] zcp = zsrc;
  reg [99:0] p1;
  reg [127:0] p2;
  reg [69:0] p3;
  reg [63:0] p4;
  reg [199:0] c1, c2;
  reg [103:0] m104;
  wire [103:0] cp104 = m104;
  reg [103:0] q1;
  reg [39:0] q2;
  reg [7:0] q3;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd7;
    if (cnt[2]) src[63:0] <= {8{cnt}};
    if (cnt[3]) src[199:128] <= {9{cnt}} ^ 72'h0;
    zsrc <= {25{cnt}} | 200'bz;
    p1 <= cp[160:61];
    p2 <= cp[190:63];
    p3 <= zcp[199:130];
    p4 <= cp[127:64];
    c1 <= cp;
    if (cnt[1]) m104[63:0] <= {8{cnt}};
    q1 <= cp104;
    q2 <= cp104[90:51];
    q3 <= cp104[cnt[2:0] * 8 +: 8];
    c2 <= zcp;
  end
  initial begin
    repeat (7) begin
      #10 $display("t=%0t p1=%h p2=%h p3=%h p4=%h c1=%h c2=%h q=%h %h %h", $time, p1, p2, p3, p4, c1, c2, q1, q2, q3);
    end
    $finish;
  end
endmodule
