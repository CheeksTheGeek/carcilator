// Readers of single elements of long four-state arrays and of single elements of a flat wide
// array: the entry of a unit tests only the parts it reads, so a reader of a known element takes
// the fast body although another element of the same array is X or Z.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  wire [31:0] d [0:199];
  wire [79:0] w [0:39];
  reg [31:0] r0, r1, r2, r3;
  reg [79:0] s0, s1, s2, s3;
  reg [31:0] ux;
  genvar i;
  generate
    for (i = 0; i < 200; i = i + 1) begin : g
      if (i == 77) begin : x
        assign d[i] = ux;
      end else begin : k
        assign d[i] = {24'h0, cnt} + i;
      end
    end
    for (i = 0; i < 40; i = i + 1) begin : h
      if (i == 9) begin : x
        assign w[i] = {ux, ux, ux[15:0]};
      end else begin : k
        assign w[i] = {10{cnt}} ^ i;
      end
    end
  endgenerate
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd3;
    r0 <= d[3] + d[150];
    r1 <= d[77];
    r2 <= d[199] ^ d[0];
    r3 <= d[78] - d[76];
    s0 <= w[1] + w[2];
    s1 <= w[9];
    s2 <= w[39] | w[0];
    s3 <= w[8] ^ w[10];
  end
  initial begin
    repeat (6) begin
      #10 $display("t=%0t r=%h %h %h %h s=%h %h %h %h", $time, r0, r1, r2, r3, s0, s1, s2, s3);
    end
    $finish;
  end
endmodule
