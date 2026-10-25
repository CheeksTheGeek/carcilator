// Wide shifts, selects, concatenation and replication on 65/96/128-bit values with
// variable amounts, including amounts at and beyond the width.
module wide_shift;
  logic [127:0] w;
  logic [95:0] m;
  logic [64:0] n;
  logic signed [127:0] sw;
  logic [127:0] r;
  logic [95:0] rm;
  logic [64:0] rn;
  logic [7:0] amt;
  logic [31:0] samt;
  integer i;
  logic clk = 0;
  always #5 clk = ~clk;
  initial begin
    i = 0;
    w = 128'h0123456789abcdef_fedcba9876543210;
    m = 96'h8000_0000_dead_beef_0000_0001;
    n = 65'h1_8000_0000_0000_0001;
    sw = 128'h8000_0000_0000_0000_0000_0000_0000_0001;
  end
  always @(posedge clk) begin
    begin
      amt = (i * 23) % 140;
      samt = i * 11;
      r = w << amt;       $display("shl128 amt=%0d %h", amt, r);
      r = w >> amt;       $display("shr128 amt=%0d %h", amt, r);
      r = sw >>> amt;     $display("sra128 amt=%0d %h", amt, r);
      rm = m << amt;      $display("shl96  amt=%0d %h", amt, rm);
      rm = m >> amt;      $display("shr96  amt=%0d %h", amt, rm);
      rn = n << amt;      $display("shl65  amt=%0d %h", amt, rn);
      rn = n >> amt;      $display("shr65  amt=%0d %h", amt, rn);
      r = w << samt;      $display("shl128v %h", r);
      r = {w[63:0], w[127:64]} >> (amt % 64); $display("rot %h", r);
      r = {4{w[31:0]}};   $display("rep4 %h", r);
      rm = {3{m[31:0]}};  $display("rep3 %h", rm);
      r = {m, w[31:0]};   $display("cat %h", r);
      r = w[amt[6:0] +: 8]; $display("psel %h", r[7:0]);
      r[amt[6:0]] = 1'b1; $display("bitset %h", r);
      w = {w[126:0], w[127] ^ w[0] ^ w[63]};
      m = {m[94:0], m[95] ^ m[40]};
      n = {n[63:0], n[64] ^ n[1]};
      sw = {sw[126:0], sw[127] ^ sw[5]};
    end
    i = i + 1;
    if (i == 12) begin
      $display("%h %h %h %h", w, m, n, sw);
      $finish;
    end
  end
endmodule
