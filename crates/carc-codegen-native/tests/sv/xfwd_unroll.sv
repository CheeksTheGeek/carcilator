// Constant-control loops in always_comb bodies of a four-state design are unrolled (lane v8-xfwd): the positions of the selects and
// stores become constants. Data, selects and indexes hold X and Z; a loop whose branch depends on data stays a loop.
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  logic [31:0] d;
  logic [3:0] sel;
  logic [7:0] r1, r2;
  logic [15:0] acc;
  logic [7:0] r3;
  integer cyc = 0;
  always_comb begin
    r1 = '0;
    for (int i = 0; i < 4; i++) r1[i*2 +: 2] = d[i*8 +: 2] ^ sel[1:0];
  end
  always_comb begin
    acc = 0;
    for (int i = 0; i < 4; i++)
      for (int j = 0; j < 2; j++)
        if (sel[j]) acc = acc + d[(i*2+j)*4 +: 4];
  end
  always_comb begin
    r2 = 0;
    for (int i = 0; i < 2; i++) r2[i*4 +: 4] = d[sel*4 +: 4] + 4'(i);
  end
  always_comb begin
    r3 = 8'hff;
    for (int i = 0; i < 3; i++) begin
      r3[i +: 2] = r3[i +: 2] & d[(i+1)*3 +: 2];
      r3[7 - i] = d[i] | sel[i];
    end
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    case (cyc % 10)
      0: begin d <= 32'h12345678; sel <= 4'd3; end
      1: begin d <= 32'hx2345678; sel <= 4'd1; end
      2: begin d <= 32'h12z45678; sel <= 4'bx001; end
      3: begin d <= 32'hffffffff; sel <= 4'd2; end
      4: begin d <= 32'h0; sel <= 4'bzzzz; end
      5: begin d <= 32'hdeadbeef; sel <= 4'd7; end
      default: begin d <= d * 32'd5 + 32'd1; sel <= sel + 4'd1; end
    endcase
    $display("%0d d=%h sel=%b r1=%b r2=%b acc=%h r3=%b", cyc, d, sel, r1, r2, acc, r3);
    if (cyc == 30) $finish;
  end
endmodule
