// A testbench `initial` block stores into wide and narrow four-state arrays that static comb units read (lane v8-xarr):
// known data, then X into one element, then known data again. LRM 6.8, 7.4.6, 9.2.1.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [99:0] m [0:3];
  reg [7:0] n [0:3];
  reg [1:0] ra;
  wire [99:0] rm = m[ra];
  wire [7:0] rn = n[ra];
  wire [99:0] r1 = m[1];
  reg [99:0] s1;
  reg [7:0] s2;
  always @(posedge clk) begin s1 <= rm; s2 <= rn; end
  integer i;
  initial begin
    for (i = 0; i < 4; i = i + 1) begin m[i] = {20{5'd7}}; n[i] = 8'h11 * i; end
    ra = 1;
    repeat (12) begin #10 ra = ra + 1; end
    #10 $display("e0 rm=%h rn=%h r1=%h s1=%h s2=%h", rm, rn, r1, s1, s2);
    m[1] = {100{1'bx}};
    n[2] = 8'hx5;
    ra = 1;
    #12 $display("e1 rm=%h rn=%h r1=%h s1=%h s2=%h", rm, rn, r1, s1, s2);
    ra = 2;
    #12 $display("e2 rm=%h rn=%h r1=%h s1=%h s2=%h", rm, rn, r1, s1, s2);
    m[1] = {20{5'd9}};
    n[2] = 8'h22;
    ra = 1;
    repeat (12) begin #10 ra = ra + 1; end
    #10 $display("e3 rm=%h rn=%h r1=%h s1=%h s2=%h", rm, rn, r1, s1, s2);
    $finish;
  end
endmodule
