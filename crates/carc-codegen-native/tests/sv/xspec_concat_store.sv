// Lvalue concatenations over four-state variables of several widths (continuous and procedural).
module tb;
  reg clk = 0;
  reg [3:0] sel = 0;
  reg [7:0] src8;
  reg [99:0] src100;
  wire [2:0] a;
  wire [4:0] b;
  wire [69:0] c;
  wire [29:0] d;
  reg [11:0] e1, e2;
  reg [3:0] f1;
  reg [159:0] g;
  reg [9:0] h1;
  reg [149:0] h2;
  assign {a, b} = src8;
  assign {c, d} = src100;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    {e1, e2[7:0], f1} <= {src100[23:0], src8[3:0]} ^ {sel, 20'd0};
    {h1, h2} <= {src100, g[59:0]};
    src8 <= src8 + 8'd37;
    src100 <= {src100[98:0], ^src100};
    g <= {g[158:0], ~g[0]};
    sel <= sel + 1;
  end
  initial begin
    src8 = 8'hxa; src100 = 100'h5555aaaa_1234_ffff_00ff_f; g = 160'h0;
    #52 src8 = 8'h5a; src100[3:0] = 4'bz1x0;
    #40 src100 = 100'h0;
    repeat (4) begin
      #10 $display("t=%0t a=%b b=%b c=%h d=%h e1=%b e2=%b f1=%b h1=%h h2=%h", $time, a, b, c, d, e1, e2, f1, h1, h2);
    end
    $finish;
  end
endmodule
