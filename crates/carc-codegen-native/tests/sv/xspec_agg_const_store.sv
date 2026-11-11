// Constant aggregates stored into whole arrays of four-state elements: the literals are two-plane storage
// values (value plane, zero unknown plane) of the array's physical element type, for elements of 12, 40 and
// 100 bits, written blocking (a `fill` when all elements are equal) and non-blocking, with an X source so the
// design stays four-state and the arrays stay two-plane fields.
module tb;
  reg clk = 0;
  reg [2:0] n = 0;
  reg [1:0] sel = 0;
  reg [11:0] xs;  // never written: X
  logic [11:0] a12 [0:3];
  logic [39:0] a40 [0:3];
  logic [39:0] b40 [0:2];
  logic [99:0] a100 [0:2];
  logic [99:0] b100 [0:1];
  logic [39:0] n40 [0:3];
  logic [99:0] n100 [0:1];
  logic [39:0] c40 [0:3];
  logic [39:0] d40 [0:3];
  logic [99:0] c100 [0:1];
  logic [99:0] d100 [0:1];
  reg [11:0] r12;
  reg [39:0] r40, s40, t40;
  reg [99:0] r100, s100;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 3'd1;
    if (n == 3'd0) begin
      a12 = '{12'h0, 12'h0, 12'h0, 12'h0};
      a40 = '{default: 40'h0};
      b40 = '{40'h12_3456_789a, 40'h1, 40'hff_ffff_ffff};
      a100 = '{default: 100'h0};
      b100 = '{100'h1_2345_6789_abcd_ef01_2345_6789, 100'h5};
      n40 <= '{40'h0, 40'h0, 40'h0, 40'h0};
      n100 <= '{100'h7, 100'h7};
    end
    if (n == 3'd4) begin
      a12 = '{12'h1, 12'h2, 12'h3, 12'h4};
      n40 <= '{40'h12_3456_789a, 40'h1, 40'h2, 40'h3};
    end
    if (n == 3'd5) begin c40 = n40; c100 = b100; d40 <= a40; d100 <= n100; end
    r12 <= a12[sel] ^ xs;
    r40 <= a40[sel] + b40[sel[0]];
    s40 <= n40[sel];
    t40 <= a40[0] ^ b40[2] ^ c40[sel] ^ d40[sel];
    r100 <= a100[sel[0]] | b100[sel[0]];
    s100 <= n100[sel[0]] + c100[sel[0]] + d100[sel[0]];
    sel <= sel + 2'd1;
  end
  initial begin
    repeat (14) begin
      #10 $display("t=%0t n=%0d r12=%b r40=%h s40=%h t40=%h r100=%h s100=%h", $time, n, r12, r40, s40, t40, r100, s100);
    end
    $finish;
  end
endmodule
