// Wide (65..400 bit) four-state values through every operation of the four-state and fast bodies:
// known data takes the fast body, an X in one limb the four-state one.
module tb;
  reg clk = 0;
  reg rst_n = 0;
  reg [99:0] a;
  reg [199:0] b;
  reg [299:0] c;
  reg [127:0] m;
  reg [64:0] n;
  reg [99:0] d;
  reg [199:0] e;
  reg [7:0] sel;
  reg x_en = 0;
  reg r1, r2, r3, r4, r5, r6;
  reg [99:0] sh1, sh2;
  reg [199:0] cat1, rep1, mux1, add1, ext1;
  reg [7:0] pick;
  reg [127:0] mm;
  wire [199:0] comb1 = {a, d} ^ b;
  wire [99:0] comb2 = c[250:151] | a;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (!rst_n) begin
      a <= 100'h123456789abcdef0123456789;
      b <= {2{a}};
      c <= 300'd0;
      m <= 128'h1;
      n <= 65'h1_0000_0000_0000_0001;
      d <= 100'd3;
      e <= 200'd9;
      sel <= 8'd0;
    end else begin
      a <= {a[98:0], a[99]} + 100'd7;
      b <= {b[198:0], b[199]} ^ {a, a};
      c <= {c[298:0], ^b} + {b, a};
      m <= m * 128'd3 + {120'd0, sel};
      n <= n + {n[63:0], 1'b0};
      d <= (x_en ? {100{1'bx}} : d) + 100'd1;
      e[sel[2:0]*8 +: 8] <= sel;
      e[199:190] <= a[9:0];
      sel <= sel + 8'd5;
    end
  end
  always @(posedge clk) begin
    r1 <= (a == b[99:0]);
    r2 <= (c > {100'd0, b});
    r3 <= |c;
    r4 <= &a;
    r5 <= ^b;
    r6 <= (a != d) || (c == 300'd0);
    sh1 <= a << sel[3:0];
    sh2 <= a >> sel[5:0];
    cat1 <= {a, d};
    rep1 <= {2{d}};
    mux1 <= sel[0] ? b : {c[99:0], a};
    add1 <= b + {100'd0, a};
    ext1 <= e;
    pick <= b[sel +: 8];
    mm <= $signed(m) >>> sel[3:0];
  end
  reg [199:0] tbw;
  reg [199:0] tbr;
  reg [150:0] tbs;
  always @(posedge clk) begin
    tbr <= tbw ^ b;
    tbs <= tbw[180:30];
  end
  reg [199:0] seq;
  always @(*) seq = comb1 & {comb2, comb2};
  initial begin
    tbw = 200'hdeadbeef_0123456789abcdef_fedcba9876543210_cafebabe_55aa55aa55;
    #12 rst_n = 1;
    #3 tbw[150:100] = 51'h7_ffff_ffff_ffff;
    #10 tbw[10] = 1'bx;
    $display("tb: tbw=%h tbr=%h tbs=%h", tbw, tbr, tbs);
    #10 tbw[199:128] = 72'h123;
    $display("tb: tbw=%h tbr=%h tbs=%h", tbw, tbr, tbs);
    repeat (4) begin
      #10 $display("t=%0t a=%h b=%h c=%h m=%h n=%h d=%h e=%h", $time, a, b, c, m, n, d, e);
      $display("   tbr=%h tbs=%h r=%b%b%b%b%b%b sh=%h %h cat=%h rep=%h mux=%h add=%h pick=%b mm=%h seq=%h", tbr, tbs, r1, r2, r3, r4, r5, r6, sh1, sh2, cat1, rep1, mux1, add1, pick, mm, seq);
    end
    x_en = 1;
    repeat (3) begin
      #10 $display("t=%0t d=%h d2=%h r=%b%b%b%b%b%b sh=%h cat=%h mux=%h", $time, d, e, r1, r2, r3, r4, r5, r6, sh1, cat1, mux1);
    end
    #10 x_en = 0;
    repeat (3) begin
      #10 $display("t=%0t a=%h d=%h r6=%b seq=%h", $time, a, d, r6, seq);
    end
    $finish;
  end
endmodule
