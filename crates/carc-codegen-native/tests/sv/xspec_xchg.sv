// Change of an unknown plane that leaves every value plane alone (lane v9-xslow). The pattern of BlackParrot's priority encoders: a wide
// variable (256 bits) of which every unit stores a few bits (`qput_pl`), stage after stage, and whose other bits are never written (X for
// good, so the clusters that hold the stages take their guarded slow sequence in every run). `d` moves between known zero bits and X bits
// (the value plane of X is 0): the only change a stage's readers can see is the unknown plane of the stage before it. The planes-only
// bodies of the units flag the change they make; a reader that is not woken keeps printing the old unknown plane.
module wide (
    input [15:0] d,
    output [15:0] y
);
  reg [1023:0] w1, w2, w3, w4, w5, w6, w7, w8;
  genvar i;
  for (i = 0; i < 8; i = i + 1) begin : g1
    always @* w1[128+i] = d[i] ^ d[i+8];
  end
  for (i = 0; i < 8; i = i + 1) begin : g2
    always @* w2[128+i] = w1[128+((i+1)%8)] | w1[128+i];
  end
  for (i = 0; i < 8; i = i + 1) begin : g3
    always @* w3[128+i] = w2[128+((i+3)%8)] & ~w2[128+i];
  end
  for (i = 0; i < 8; i = i + 1) begin : g4
    always @* w4[128+i] = w3[128+((i+1)%8)] ^ w3[128+i];
  end
  for (i = 0; i < 8; i = i + 1) begin : g5
    always @* w5[128+i] = w4[128+((i+2)%8)] | w4[128+i];
  end
  for (i = 0; i < 8; i = i + 1) begin : g6
    always @* w6[128+i] = w5[128+((i+1)%8)] ^ w5[128+i];
  end
  for (i = 0; i < 8; i = i + 1) begin : g7
    always @* w7[128+i] = w6[128+((i+5)%8)] | w6[128+i];
  end
  for (i = 0; i < 8; i = i + 1) begin : g8
    always @* w8[128+i] = w7[128+((i+1)%8)] ^ w7[128+i];
  end
  assign y = {w8[135:128], w7[135:128]};
endmodule

module tb;
  reg clk = 0;
  reg [15:0] d = 16'h0000;
  reg [7:0] ph = 0;
  wire [15:0] y;
  wide c (.d(d), .y(y));
  always #5 clk = ~clk;
  always @(posedge clk) begin
    ph <= ph + 8'd1;
    // phases of 8 cycles: known; X in bit 3; known again; X in bits 7 and 3; X in bit 7 only; X in bits 3 and 7; known; Z in bit 5; X in bit 3
    case (ph[6:3])
      4'd0: d <= 16'h0000;
      4'd1: d <= {12'b0, 1'bx, 3'b000};
      4'd2: d <= 16'h0000;
      4'd3: d <= {8'h00, 1'bx, 3'b000, 1'bx, 3'b000};
      4'd4: d <= {8'h00, 1'bx, 7'b0000000};
      4'd5: d <= {8'h00, 1'bx, 3'b000, 1'bx, 3'b000};
      4'd6: d <= 16'h0000;
      4'd7: d <= {10'b0, 1'bz, 5'b00000};
      4'd8: d <= {12'b0, 1'bx, 3'b000};
      default: d <= 16'h0000;
    endcase
  end
  initial begin
    repeat (9) begin
      repeat (8) @(posedge clk);
      #2 $display("ph=%0d d=%b y=%b", ph, d, y);
    end
    $finish;
  end
endmodule
