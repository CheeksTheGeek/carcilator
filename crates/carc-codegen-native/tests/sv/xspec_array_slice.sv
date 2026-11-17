// A part select of one element of a wide four-state memory (lane v9-vx3, the dcache `ram_n[i*8 +: 8] = wren[i] ? wdata : ram[waddr][i*8 +: 8]`
// shape): only the limbs the select covers are read, never the whole element. Words 8..15 are never written (X), word 5 has unknown bits,
// the index rb runs past the array (X) and the bit offset ro runs past the element (X). Constant offsets (straddling a limb, at the top,
// partly outside the element) and a run-time offset are selected from `wide` (200 bits) and `big` (512 bits).
module tb;
  reg clk = 0;
  reg [3:0] wa = 0;
  reg [3:0] ra = 0;
  reg [4:0] rb = 0;
  reg [6:0] ro = 0;
  reg [199:0] wide [0:15];
  reg [511:0] big [0:15];
  reg [7:0] a0, a1, a2, a3, a4, a5;
  reg [15:0] b0, b1;
  reg [7:0] m0;
  reg [7:0] cnt = 0;
  reg sel = 0;
  wire [7:0] r0 = wide[ra][16 +: 8];
  wire [7:0] r1 = wide[ra][60 +: 8];
  wire [7:0] r2 = wide[ra][192 +: 8];
  wire [15:0] r3 = wide[ra][190 +: 16];
  wire [7:0] r4 = wide[rb][130 +: 8];
  wire [7:0] r5 = big[ra][ro +: 8];
  wire [7:0] r6 = big[ra][504 +: 8];
  wire [15:0] r7 = big[ra][120 +: 16];
  wire [7:0] r8 = sel ? wide[ra][8 +: 8] : big[rb][ro +: 8];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    if (wa < 8) begin
      wide[wa] <= (wa == 5) ? {{184{1'b1}}, 8'hxx, 8'h0f} : {8{25'h1234567 + {21'd0, wa}}};
      big[wa] <= {16{32'h9e3779b9 + {28'd0, wa} * 32'h101}};
      if (wa == 3) big[wa][127:120] <= 8'bx1x0z1x0;
    end
    wa <= wa + 1;
    ra <= (cnt < 20) ? cnt[3:0] : cnt[2:0];
    rb <= cnt[4:0];
    ro <= cnt[6:0] * 7'd3;
    sel <= cnt[2];
    a0 <= r0; a1 <= r1; a2 <= r2; a3 <= r4; a4 <= r5; a5 <= r6; m0 <= r8;
    b0 <= r3; b1 <= r7;
  end
  initial begin
    repeat (60) begin
      #10 $display("t=%0t ra=%0d rb=%0d ro=%0d %h %h %h %h %h %h %h %h %h", $time, ra, rb, ro, a0, a1, a2, a3, a4, a5, m0, b0, b1);
    end
    $finish;
  end
endmodule
