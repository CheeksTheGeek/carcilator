// lane v10-eh1t: tier S is entered while a cold variable holds an unknown bit for good (`dead` is never written: a profile miss).
// `w` -> `y` read it (their twins are demoted for the whole run), `a` -> `b` and the registers `p`, `s` never see it (their twins run),
// `m` merges both worlds (reads `y` and `b`).
module tiers_entry;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd1;
  reg [7:0] dead = 8'bx;
  wire [7:0] w = dead ^ cnt;
  wire [7:0] y = w + 8'd3;
  wire [7:0] a = cnt * 8'd5;
  wire [7:0] b = a + {cnt[1:0], 6'd1};
  wire [7:0] m = (cnt[2] ? y : b) & 8'hf7;
  reg [7:0] p = 0;
  always @(posedge clk) p <= b + p;
  reg [7:0] s = 0;
  always @(posedge clk) s <= y;
  initial begin
    repeat (40) begin
      @(negedge clk);
      $display("%0d w=%b y=%b a=%b b=%b m=%b p=%b s=%b", cnt, w, y, a, b, m, p, s);
    end
    $finish;
  end
endmodule
