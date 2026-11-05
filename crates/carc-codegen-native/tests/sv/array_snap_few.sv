// A combinational loop through two unpacked arrays (a loop only at unit level, acyclic per element)
// in which each unit writes a few of the 16 elements, one of them through a dynamic index: the
// change tracking of the cluster snapshots and compares only the elements it can write.
module t;
  reg clk = 0;
  reg [63:0] x = 64'd1;
  reg [3:0] sel = 4'd2;
  reg [63:0] sum = 0;
  integer cyc = 0;
  logic [63:0] a [0:15];
  logic [63:0] b [0:15];
  logic [63:0] c [0:15];
  always_comb begin
    a[0] = x;
    a[5] = b[0] + 64'd3;
    a[11] = a[5] ^ 64'h5a5a;
  end
  always_comb begin
    b[0] = a[0] + 64'd1;
    b[3] = a[11] + 64'd9;
    b[9] = b[0] ^ b[3];
  end
  // a dynamic index: the whole array is the written set
  always_comb begin
    for (int i = 0; i < 16; i++) c[i] = 64'd0;
    c[sel] = b[9] + a[5];
    c[15] = b[3];
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x <= x * 64'd3 + 64'd7;
    sel <= sel + 4'd5;
    cyc <= cyc + 1;
    sum <= sum * 31 + b[9] + a[11] + c[sel] + c[15] + c[4];
    if (cyc == 80) begin
      $display("sum=%h a=%h %h %h b=%h %h %h", sum, a[0], a[5], a[11], b[0], b[3], b[9]);
      $finish;
    end
  end
endmodule
